/*
  crates/aiqiezi-server/src/downloads/mod.rs
  Copyright 2026 aiqiezi. All rights reserved.
  Use of this source code is governed by the AGPL-3.0
  license that can be found in the LICENSE file.
*/

use std::sync::Arc;
use std::time::Duration;

use chrono::{Duration as ChronoDuration, Utc};
use iroh::{Endpoint, EndpointId};
use iroh_blobs::api::downloader::Downloader;
use iroh_blobs::Hash;
use rand::seq::SliceRandom;
use tokio::sync::Notify;
use tokio::task::JoinSet;
use tracing::{info, warn};

use crate::auth::AuthState;
use crate::db::assets::AssetRecord;
use crate::db::Database;
use crate::media::MediaStore;
use crate::shutdown::Shutdown;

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

    let downloader = media.downloader(&endpoint);
    let mut tasks = JoinSet::new();
    loop {
        fill_tasks(&db, &media, &downloader, &auth, &mut tasks, concurrency).await;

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
    info!("asset download manager stopped");
}

async fn fill_tasks(
    db: &Database,
    media: &MediaStore,
    downloader: &Downloader,
    auth: &AuthState,
    tasks: &mut JoinSet<()>,
    concurrency: usize,
) {
    while tasks.len() < concurrency {
        let slots = concurrency - tasks.len();
        let candidates = match db.claim_download_candidates(slots as i64).await {
            Ok(candidates) => candidates,
            Err(error) => {
                warn!("claim asset downloads failed: {error:#}");
                return;
            }
        };
        if candidates.is_empty() {
            return;
        }

        for asset in candidates {
            let db = db.clone();
            let media = media.clone();
            let downloader = downloader.clone();
            let auth = auth.clone();
            tasks.spawn(async move {
                download_asset(db, media, downloader, auth, asset).await;
            });
        }
    }
}

async fn download_asset(
    db: Database,
    media: MediaStore,
    downloader: Downloader,
    auth: AuthState,
    asset: AssetRecord,
) {
    let hash = match TryInto::<[u8; 32]>::try_into(asset.content_hash.as_slice()) {
        Ok(bytes) => Hash::from_bytes(bytes),
        Err(_) => {
            fail_asset(&db, &asset, anyhow::anyhow!("invalid content hash length")).await;
            return;
        }
    };
    let size = match u64::try_from(asset.size_bytes) {
        Ok(size) => size,
        Err(_) => {
            fail_asset(&db, &asset, anyhow::anyhow!("invalid asset size")).await;
            return;
        }
    };

    let providers = providers_for(auth.client_ids(), &asset.created_by);
    if providers.is_empty() {
        fail_asset(&db, &asset, anyhow::anyhow!("no whitelisted clients")).await;
        return;
    }

    info!(
        asset = %asset.id,
        hash = %hash,
        providers = providers.len(),
        attempts = asset.download_attempts,
        "downloading queued asset"
    );

    if let Err(error) = media.download_with(&downloader, hash, providers).await {
        fail_asset(&db, &asset, error).await;
        return;
    }
    if let Err(error) = media.verify_blob(hash, size).await {
        fail_asset(&db, &asset, error).await;
        return;
    }
    if let Err(error) = media.ensure_tag(hash).await {
        fail_asset(&db, &asset, error).await;
        return;
    }

    match db.mark_asset_complete(asset.id).await {
        Ok(_) => info!(asset = %asset.id, hash = %hash, "asset download complete"),
        Err(error) => warn!(
            asset = %asset.id,
            hash = %hash,
            "blob downloaded but marking asset complete failed: {error:#}"
        ),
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
