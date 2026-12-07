/*
  crates/aiqiezi-server/src/downloads/mod.rs
  Copyright 2026 aiqiezi. All rights reserved.
  Use of this source code is governed by the AGPL-3.0
  license that can be found in the LICENSE file.
*/

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Duration;

use chrono::{Duration as ChronoDuration, Utc};
use iroh::{Endpoint, EndpointId};
use iroh_blobs::api::downloader::Downloader;
use iroh_blobs::Hash;
use rand::seq::SliceRandom;
use tokio::sync::{mpsc, Notify};
use tokio::task::JoinSet;
use tracing::{info, warn};
use uuid::Uuid;

use crate::auth::AuthState;
use crate::db::assets::AssetRecord;
use crate::db::Database;
use crate::media::MediaStore;
use crate::shutdown::Shutdown;

const CLAIM_BATCH_SIZE: usize = 1024;
const COMPLETION_BATCH_SIZE: usize = 128;
const COMPLETION_CHANNEL_CAPACITY: usize = 1024;
const COMPLETION_FLUSH_INTERVAL: Duration = Duration::from_secs(5);
const POLL_INTERVAL: Duration = Duration::from_secs(5);
const BASE_RETRY_SECS: u64 = 30;
const MAX_RETRY_SECS: u64 = 3600;

/// Poll PostgreSQL for queued assets and download them from whitelisted clients.
pub async fn run(
    db: Database,
    media: MediaStore,
    endpoint: Endpoint,
    auth: AuthState,
    notify: Arc<Notify>,
    concurrency: usize,
    shutdown: Shutdown,
) {
    let concurrency = concurrency.max(1);
    info!(concurrency, "asset download manager starting");

    match db.reset_downloading_assets().await {
        Ok(0) => {}
        Ok(count) => info!(count, "reset interrupted asset downloads to pending"),
        Err(error) => warn!("reset interrupted asset downloads failed: {error:#}"),
    }

    let (completion_tx, completion_rx) = mpsc::channel::<Uuid>(COMPLETION_CHANNEL_CAPACITY);
    let completion_task = tokio::spawn(completion_writer(
        db.clone(),
        completion_rx,
        shutdown.clone(),
    ));
    let context = DownloadContext {
        db: db.clone(),
        media: media.clone(),
        downloader: media.downloader(&endpoint),
        auth,
        completion_tx,
    };

    let mut queue = VecDeque::new();
    let mut tasks = JoinSet::new();
    loop {
        fill_queue(&db, &mut queue, concurrency).await;
        spawn_downloads(&context, &mut tasks, &mut queue, concurrency);

        let notified = notify.notified();
        tokio::select! {
            _ = shutdown.wait() => break,
            Some(result) = tasks.join_next(), if !tasks.is_empty() => {
                if let Err(error) = result {
                    warn!("asset download task failed: {error}");
                }
            }
            _ = notified => {}
            _ = tokio::time::sleep(POLL_INTERVAL) => {}
        }
    }

    tasks.abort_all();
    while tasks.join_next().await.is_some() {}
    drop(context);
    if let Err(error) = completion_task.await {
        warn!("asset completion writer task failed: {error}");
    }
    info!(buffered = queue.len(), "asset download manager stopped");
}

#[derive(Clone)]
struct DownloadContext {
    db: Database,
    media: MediaStore,
    downloader: Downloader,
    auth: AuthState,
    completion_tx: mpsc::Sender<Uuid>,
}

async fn fill_queue(db: &Database, queue: &mut VecDeque<AssetRecord>, concurrency: usize) {
    if queue.len() >= concurrency {
        return;
    }
    match db.claim_download_candidates(CLAIM_BATCH_SIZE as i64).await {
        Ok(candidates) if !candidates.is_empty() => {
            info!(
                claimed = candidates.len(),
                buffered = queue.len() + candidates.len(),
                "claimed asset downloads"
            );
            queue.extend(candidates);
        }
        Ok(_) => {}
        Err(error) => warn!("claim asset downloads failed: {error:#}"),
    }
}

fn spawn_downloads(
    context: &DownloadContext,
    tasks: &mut JoinSet<()>,
    queue: &mut VecDeque<AssetRecord>,
    concurrency: usize,
) {
    while tasks.len() < concurrency {
        let Some(asset) = queue.pop_front() else {
            break;
        };
        let context = context.clone();
        tasks.spawn(async move {
            download_asset(context, asset).await;
        });
    }
}

async fn download_asset(context: DownloadContext, asset: AssetRecord) {
    let hash = match TryInto::<[u8; 32]>::try_into(asset.content_hash.as_slice()) {
        Ok(bytes) => Hash::from_bytes(bytes),
        Err(_) => {
            fail_asset(
                &context.db,
                &asset,
                anyhow::anyhow!("invalid content hash length"),
            )
            .await;
            return;
        }
    };
    let size = match u64::try_from(asset.size_bytes) {
        Ok(size) => size,
        Err(_) => {
            fail_asset(&context.db, &asset, anyhow::anyhow!("invalid asset size")).await;
            return;
        }
    };

    let providers = providers_for(context.auth.client_ids(), &asset.created_by);
    if providers.is_empty() {
        fail_asset(
            &context.db,
            &asset,
            anyhow::anyhow!("no whitelisted clients"),
        )
        .await;
        return;
    }

    info!(
        asset = %asset.id,
        hash = %hash,
        providers = providers.len(),
        attempts = asset.download_attempts,
        "downloading queued asset"
    );

    if let Err(error) = context
        .media
        .download_with(&context.downloader, hash, providers)
        .await
    {
        fail_asset(&context.db, &asset, error).await;
        return;
    }
    if let Err(error) = context.media.verify_blob(hash, size).await {
        fail_asset(&context.db, &asset, error).await;
        return;
    }
    if let Err(error) = context.media.ensure_tag(hash).await {
        fail_asset(&context.db, &asset, error).await;
        return;
    }

    if let Err(error) = context.completion_tx.send(asset.id).await {
        warn!(
            asset = %asset.id,
            hash = %hash,
            "asset completion writer stopped: {error}"
        );
        return;
    }
    info!(asset = %asset.id, hash = %hash, "asset download complete");
}

async fn completion_writer(db: Database, mut rx: mpsc::Receiver<Uuid>, shutdown: Shutdown) {
    let mut pending = Vec::with_capacity(COMPLETION_BATCH_SIZE);
    let mut ticker = tokio::time::interval(COMPLETION_FLUSH_INTERVAL);
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

    loop {
        tokio::select! {
            _ = shutdown.wait() => {
                flush_completions(&db, &mut pending).await;
                break;
            }
            received = rx.recv() => {
                match received {
                    Some(id) => {
                        pending.push(id);
                        if pending.len() >= COMPLETION_BATCH_SIZE {
                            flush_completions(&db, &mut pending).await;
                        }
                    }
                    None => {
                        flush_completions(&db, &mut pending).await;
                        break;
                    }
                }
            }
            _ = ticker.tick() => {
                if !pending.is_empty() {
                    flush_completions(&db, &mut pending).await;
                }
            }
        }
    }
}

async fn flush_completions(db: &Database, pending: &mut Vec<Uuid>) {
    if pending.is_empty() {
        return;
    }
    let count = pending.len();
    for attempt in 1..=3 {
        match db.mark_assets_complete(pending).await {
            Ok(updated) if updated as usize == count => {
                info!(count, "asset completion batch recorded");
                pending.clear();
                return;
            }
            Ok(updated) => {
                warn!(count, updated, "asset completion batch partially recorded");
                pending.clear();
                return;
            }
            Err(error) if attempt < 3 => {
                warn!(
                    attempt,
                    count, "record asset completion batch failed: {error:#}; retrying"
                );
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
            Err(error) => {
                warn!(
                    count,
                    "record asset completion batch failed: {error:#}; assets remain claimed"
                );
                pending.clear();
                return;
            }
        }
    }
}

fn providers_for(mut providers: Vec<EndpointId>, created_by: &[u8]) -> Vec<EndpointId> {
    if let Some(index) = providers
        .iter()
        .position(|client| client.as_bytes() == created_by)
    {
        let created_by = providers.remove(index);
        providers.shuffle(&mut rand::thread_rng());
        providers.insert(0, created_by);
    } else {
        providers.shuffle(&mut rand::thread_rng());
    }
    providers
}

async fn fail_asset(db: &Database, asset: &AssetRecord, error: anyhow::Error) {
    let delay = retry_delay(asset.download_attempts);
    let next_attempt = Utc::now()
        + ChronoDuration::from_std(delay).unwrap_or_else(|_| ChronoDuration::seconds(60));
    let message = format!("{error:#}");
    warn!(
        asset = %asset.id,
        attempts = asset.download_attempts,
        retry_in_secs = delay.as_secs(),
        "asset download failed: {message}"
    );
    if let Err(error) = db
        .mark_asset_download_failed(asset.id, &message, next_attempt)
        .await
    {
        warn!(asset = %asset.id, "mark asset download failed: {error:#}");
    }
}

fn retry_delay(attempts: i32) -> Duration {
    let exponent = attempts.saturating_sub(1).clamp(0, 7) as u32;
    let seconds = BASE_RETRY_SECS
        .saturating_mul(2u64.saturating_pow(exponent))
        .min(MAX_RETRY_SECS);
    Duration::from_secs(seconds)
}

#[cfg(test)]
mod tests {
    use super::{providers_for, retry_delay};
    use iroh::SecretKey;

    #[test]
    fn retry_delay_backs_off_and_caps() {
        assert_eq!(retry_delay(1).as_secs(), 30);
        assert_eq!(retry_delay(2).as_secs(), 60);
        assert_eq!(retry_delay(3).as_secs(), 120);
        assert_eq!(retry_delay(8).as_secs(), 3600);
        assert_eq!(retry_delay(99).as_secs(), 3600);
    }

    #[test]
    fn providers_prefer_the_creator_and_keep_every_client() {
        let creator = SecretKey::generate().public();
        let other = SecretKey::generate().public();
        let providers = providers_for(vec![other, creator], creator.as_bytes());

        assert_eq!(providers.len(), 2);
        assert_eq!(providers[0], creator);
        assert!(providers.contains(&other));
    }

    #[test]
    fn providers_use_the_whole_whitelist_without_the_creator() {
        let creator = SecretKey::generate().public();
        let first = SecretKey::generate().public();
        let second = SecretKey::generate().public();
        let providers = providers_for(vec![first, second], creator.as_bytes());

        assert_eq!(providers.len(), 2);
        assert!(providers.contains(&first));
        assert!(providers.contains(&second));
    }
}
