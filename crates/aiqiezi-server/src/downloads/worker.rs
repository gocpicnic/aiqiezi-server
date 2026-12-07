/*
  crates/aiqiezi-server/src/downloads/worker.rs
  Copyright 2026 aiqiezi. All rights reserved.
  Use of this source code is governed by the AGPL-3.0
  license that can be found in the LICENSE file.
*/

use std::collections::VecDeque;
use std::time::Duration;

use chrono::{Duration as ChronoDuration, Utc};
use iroh::EndpointId;
use iroh_blobs::Hash;
use rand::seq::SliceRandom;
use tokio::task::JoinSet;
use tracing::{info, warn};

use super::manager::DownloadContext;
use crate::db::assets::AssetRecord;
use crate::db::Database;

const BASE_RETRY_SECS: u64 = 30;
const MAX_RETRY_SECS: u64 = 3600;

pub(super) fn spawn_downloads(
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
