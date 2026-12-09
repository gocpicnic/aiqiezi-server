/*
  crates/aiqiezi-server/src/diagnostics.rs
  Copyright 2026 aiqiezi. All rights reserved.
  Use of this source code is governed by the AGPL-3.0
  license that can be found in the LICENSE file.
*/

use std::collections::{HashMap, HashSet};

use iroh_blobs::api::blobs::BlobStatus;
use iroh_blobs::api::tags::TagInfo;
use iroh_blobs::Hash;
use serde::{Deserialize, Serialize};

use crate::db::assets::{AssetBlobInfo, AssetStatusCounts, AssetStatusInfo, DownloadQueueSummary};
use crate::db::Database;
use crate::media::MediaStore;

const MAX_MEDIA_LIST_LIMIT: usize = 1000;

#[derive(Debug, Clone, Serialize)]
pub struct Diagnostics {
    pub assets: Option<AssetStatusCounts>,
    pub queue: Option<QueueSummary>,
    pub store: StoreSummary,
    pub consistency: Option<ConsistencySummary>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MediaStatusReport {
    pub name: String,
    pub version: String,
    pub build_date: String,
    pub uptime_secs: u64,
    pub media_dir: String,
    pub deep: bool,
    pub media: HealthStatus,
    pub database: DatabaseStatusView,
    pub assets: Option<AssetStatusCounts>,
    pub queue: Option<QueueSummary>,
    pub store: StoreSummary,
    pub consistency: Option<ConsistencySummary>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MediaListReport {
    pub media_dir: String,
    pub prefix: Option<String>,
    pub limit: usize,
    pub total_matched: usize,
    pub returned: usize,
    pub truncated: bool,
    pub tags: Vec<MediaTagEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HealthStatus {
    pub status: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DatabaseStatusView {
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub migrations: Option<MigrationsView>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MigrationsView {
    pub status: String,
    pub applied: usize,
    pub pending: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QueueSummary {
    pub pending: i64,
    pub failed: i64,
    pub missing: i64,
    pub due: i64,
    pub oldest_next_attempt_at: Option<String>,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StoreSummary {
    pub tags: usize,
    pub blob_tags: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stored_blobs: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub complete_blobs: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub incomplete_blobs: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total_bytes: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConsistencySummary {
    pub database_checked: bool,
    pub complete_assets: usize,
    pub complete_assets_missing_from_store: usize,
    pub complete_assets_without_blob_tag: usize,
    pub size_mismatches: usize,
    pub blob_tags_missing_from_store: usize,
    pub blob_tags_without_asset: usize,
    pub stored_blobs_without_blob_tag: usize,
    pub consistent: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct MediaTagList {
    pub total_matched: usize,
    pub returned: usize,
    pub truncated: bool,
    pub tags: Vec<MediaTagEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MediaTagEntry {
    pub name: String,
    pub hash: String,
    pub format: String,
    pub size_bytes: Option<u64>,
    pub blob_status: String,
    pub asset_status: Option<String>,
}

/// Build a read-only summary of PostgreSQL asset state and the iroh-blobs store.
///
/// The fast path lists tag metadata only. `deep` additionally probes every
/// tagged/stored blob and cross-checks completed assets against the database.
pub async fn collect(
    media: &MediaStore,
    db: Option<&Database>,
    deep: bool,
) -> anyhow::Result<Diagnostics> {
    let tags = media.tags().await?;
    let blob_tags = blob_tags(&tags);
    let tag_hashes = hashes(&tags.iter().map(|tag| tag.hash).collect::<Vec<_>>());
    let blob_tag_hashes = hashes(&blob_tags.iter().map(|tag| tag.hash).collect::<Vec<_>>());

    let assets = match db {
        Some(db) => Some(db.asset_status_counts().await?),
        None => None,
    };
    let queue = match db {
        Some(db) => Some(queue_summary(db.download_queue_summary().await?)),
        None => None,
    };

    let mut store = StoreSummary {
        tags: tags.len(),
        blob_tags: blob_tags.len(),
        stored_blobs: None,
        complete_blobs: None,
        incomplete_blobs: None,
        total_bytes: None,
    };

    if !deep {
        return Ok(Diagnostics {
            assets,
            queue,
            store,
            consistency: None,
        });
    }

    let stored_hashes = media.stored_blob_hashes().await?;
    let mut stored_hashes = hashes(&stored_hashes);
    // iroh-blobs lists the implicit empty blob even when no asset references
    // it. Ignore it unless a persistent blob tag protects it.
    if !blob_tag_hashes.contains(&hash_key(Hash::EMPTY)) {
        stored_hashes.remove(&hash_key(Hash::EMPTY));
    }

    let mut probe_hashes = stored_hashes.clone();
    probe_hashes.extend(tag_hashes.iter().copied());

    let mut statuses = HashMap::with_capacity(probe_hashes.len());
    for hash in &probe_hashes {
        statuses.insert(*hash, media.blob_status(Hash::from_bytes(*hash)).await?);
    }

    let (stored_blobs, complete_blobs, incomplete_blobs, total_bytes) =
        stored_blob_stats(&stored_hashes, &statuses);
    store.stored_blobs = Some(stored_blobs);
    store.complete_blobs = Some(complete_blobs);
    store.incomplete_blobs = Some(incomplete_blobs);
    store.total_bytes = Some(total_bytes);

    let mut consistency = ConsistencySummary {
        database_checked: db.is_some(),
        complete_assets: 0,
        complete_assets_missing_from_store: 0,
        complete_assets_without_blob_tag: 0,
        size_mismatches: 0,
        blob_tags_missing_from_store: 0,
        blob_tags_without_asset: 0,
        stored_blobs_without_blob_tag: stored_hashes
            .iter()
            .filter(|hash| !blob_tag_hashes.contains(*hash))
            .count(),
        consistent: false,
    };

    for tag in &blob_tags {
        let key = hash_key(tag.hash);
        if !matches!(statuses.get(&key), Some(BlobStatus::Complete { .. })) {
            consistency.blob_tags_missing_from_store += 1;
        }
    }

    if let Some(db) = db {
        let asset_info = db.asset_blob_info().await?;
        consistency.complete_assets = asset_info
            .iter()
            .filter(|asset| asset.storage_status == crate::db::assets::STORAGE_STATUS_COMPLETE)
            .count();

        let asset_hashes = asset_blob_hashes(&asset_info);
        for tag in &blob_tags {
            if !asset_hashes.contains(&hash_key(tag.hash)) {
                consistency.blob_tags_without_asset += 1;
            }
        }

        check_complete_assets(&asset_info, &blob_tag_hashes, &statuses, &mut consistency);
    }

    consistency.consistent = consistency.complete_assets_missing_from_store == 0
        && consistency.complete_assets_without_blob_tag == 0
        && consistency.size_mismatches == 0
        && consistency.blob_tags_missing_from_store == 0
        && consistency.blob_tags_without_asset == 0
        && consistency.stored_blobs_without_blob_tag == 0;

    Ok(Diagnostics {
        assets,
        queue,
        store,
        consistency: Some(consistency),
    })
}

/// List tag metadata for local operator inspection.
pub async fn list_tags(
    media: &MediaStore,
    db: Option<&Database>,
    prefix: Option<&str>,
    limit: usize,
) -> anyhow::Result<MediaTagList> {
    let limit = limit.clamp(1, MAX_MEDIA_LIST_LIMIT);
    let tags = media.tags().await?;
    let matching = tags
        .iter()
        .filter(|tag| {
            prefix
                .map(|prefix| tag.name.0.starts_with(prefix.as_bytes()))
                .unwrap_or(true)
        })
        .collect::<Vec<_>>();
    let total_matched = matching.len();
    let returned = matching.len().min(limit);

    let asset_statuses = match db {
        Some(db) => Some(asset_statuses(db.asset_status_info().await?)),
        None => None,
    };

    let mut entries = Vec::with_capacity(returned);
    for tag in matching.into_iter().take(limit) {
        let status = media.blob_status(tag.hash).await?;
        let (blob_status, size_bytes) = blob_status_fields(status);
        entries.push(MediaTagEntry {
            name: String::from_utf8_lossy(&tag.name.0).into_owned(),
            hash: tag.hash.to_hex(),
            format: tag.format.to_string(),
            size_bytes,
            blob_status: blob_status.to_string(),
            asset_status: asset_statuses
                .as_ref()
                .and_then(|statuses| statuses.get(&hash_key(tag.hash)).cloned()),
        });
    }

    Ok(MediaTagList {
        total_matched,
        returned: entries.len(),
        truncated: total_matched > entries.len(),
        tags: entries,
    })
}

fn queue_summary(queue: DownloadQueueSummary) -> QueueSummary {
    QueueSummary {
        pending: queue.pending,
        failed: queue.failed,
        missing: queue.missing,
        due: queue.due,
        oldest_next_attempt_at: queue.oldest_next_attempt_at.map(|value| value.to_rfc3339()),
        last_error: queue.last_error,
    }
}

fn blob_tags(tags: &[TagInfo]) -> Vec<&TagInfo> {
    tags.iter()
        .filter(|tag| tag.name.0.starts_with(b"blob:"))
        .collect()
}

fn hashes(hashes: &[Hash]) -> HashSet<[u8; 32]> {
    hashes.iter().map(|hash| hash_key(*hash)).collect()
}

fn hash_key(hash: Hash) -> [u8; 32] {
    *hash.as_bytes()
}

fn asset_blob_hashes(assets: &[AssetBlobInfo]) -> HashSet<[u8; 32]> {
    assets
        .iter()
        .filter_map(|asset| asset.content_hash.as_slice().try_into().ok())
        .collect()
}

fn asset_statuses(assets: Vec<AssetStatusInfo>) -> HashMap<[u8; 32], String> {
    assets
        .into_iter()
        .filter_map(|asset| {
            let hash: [u8; 32] = asset.content_hash.as_slice().try_into().ok()?;
            Some((hash, asset.storage_status))
        })
        .collect()
}

fn stored_blob_stats(
    stored_hashes: &HashSet<[u8; 32]>,
    statuses: &HashMap<[u8; 32], BlobStatus>,
) -> (usize, usize, usize, u64) {
    let mut complete = 0usize;
    let mut incomplete = 0usize;
    let mut total_bytes = 0u64;
    for hash in stored_hashes {
        match statuses.get(hash) {
            Some(BlobStatus::Complete { size }) => {
                complete += 1;
                total_bytes = total_bytes.saturating_add(*size);
            }
            _ => incomplete += 1,
        }
    }
    (stored_hashes.len(), complete, incomplete, total_bytes)
}

fn check_complete_assets(
    asset_info: &[AssetBlobInfo],
    blob_tag_hashes: &HashSet<[u8; 32]>,
    statuses: &HashMap<[u8; 32], BlobStatus>,
    consistency: &mut ConsistencySummary,
) {
    for asset in asset_info
        .iter()
        .filter(|asset| asset.storage_status == crate::db::assets::STORAGE_STATUS_COMPLETE)
    {
        let Ok(key) = <[u8; 32]>::try_from(asset.content_hash.as_slice()) else {
            continue;
        };
        if !blob_tag_hashes.contains(&key) {
            consistency.complete_assets_without_blob_tag += 1;
        }
        match statuses.get(&key) {
            Some(BlobStatus::Complete { size }) => {
                if i64::try_from(*size).ok() != Some(asset.size_bytes) {
                    consistency.size_mismatches += 1;
                }
            }
            _ => consistency.complete_assets_missing_from_store += 1,
        }
    }
}

fn blob_status_fields(status: BlobStatus) -> (&'static str, Option<u64>) {
    match status {
        BlobStatus::Complete { size } => ("complete", Some(size)),
        BlobStatus::Partial { size } => ("partial", size),
        BlobStatus::NotFound => ("missing", None),
    }
}

#[cfg(test)]
mod tests {
    use super::collect;
    use crate::db::assets::{STORAGE_STATUS_COMPLETE, STORAGE_STATUS_MISSING};
    use crate::db::Database;
    use crate::media::MediaStore;
    use sqlx::PgPool;

    fn hash(byte: u8) -> [u8; 32] {
        [byte; 32]
    }

    #[sqlx::test(migrations = "../../migrations")]
    #[ignore = "requires PostgreSQL; run `make test-db`"]
    async fn deep_check_reports_a_consistent_store(pool: PgPool) {
        let db = Database::from_pool(pool);
        let media_dir = tempfile::tempdir().unwrap();
        let media = MediaStore::load(media_dir.path()).await.unwrap();
        let tag = media.store().blobs().add_slice(b"hello").await.unwrap();
        media.ensure_tag(tag.hash).await.unwrap();
        db.upsert_asset(tag.hash.as_bytes(), 5, None, &[1; 32])
            .await
            .unwrap();

        let report = collect(&media, Some(&db), true).await.unwrap();
        let consistency = report.consistency.unwrap();
        assert!(consistency.database_checked);
        assert_eq!(consistency.complete_assets, 1);
        assert_eq!(consistency.complete_assets_missing_from_store, 0);
        assert_eq!(consistency.complete_assets_without_blob_tag, 0);
        assert_eq!(consistency.size_mismatches, 0);
        assert_eq!(consistency.blob_tags_missing_from_store, 0);
        assert_eq!(consistency.blob_tags_without_asset, 0);
        assert_eq!(consistency.stored_blobs_without_blob_tag, 0);
        assert!(consistency.consistent);
    }

    #[sqlx::test(migrations = "../../migrations")]
    #[ignore = "requires PostgreSQL; run `make test-db`"]
    async fn summary_reports_assets_and_the_download_queue(pool: PgPool) {
        let db = Database::from_pool(pool);
        let media_dir = tempfile::tempdir().unwrap();
        let media = MediaStore::load(media_dir.path()).await.unwrap();
        db.queue_asset(&hash(11), 4, None, &[1; 32]).await.unwrap();

        let report = collect(&media, Some(&db), false).await.unwrap();
        let assets = report.assets.unwrap();
        assert_eq!(assets.total, 1);
        assert_eq!(assets.pending, 1);
        let queue = report.queue.unwrap();
        assert_eq!(queue.pending, 1);
        assert_eq!(queue.due, 1);
        assert!(report.consistency.is_none());
    }

    #[sqlx::test(migrations = "../../migrations")]
    #[ignore = "requires PostgreSQL; run `make test-db`"]
    async fn deep_check_reports_a_size_mismatch(pool: PgPool) {
        let db = Database::from_pool(pool);
        let media_dir = tempfile::tempdir().unwrap();
        let media = MediaStore::load(media_dir.path()).await.unwrap();
        let tag = media.store().blobs().add_slice(b"hello").await.unwrap();
        media.ensure_tag(tag.hash).await.unwrap();
        db.upsert_asset(tag.hash.as_bytes(), 6, None, &[1; 32])
            .await
            .unwrap();

        let report = collect(&media, Some(&db), true).await.unwrap();
        let consistency = report.consistency.unwrap();
        assert_eq!(consistency.complete_assets, 1);
        assert_eq!(consistency.size_mismatches, 1);
        assert_eq!(consistency.complete_assets_missing_from_store, 0);
        assert!(!consistency.consistent);
    }

    #[sqlx::test(migrations = "../../migrations")]
    #[ignore = "requires PostgreSQL; run `make test-db`"]
    async fn deep_check_reports_missing_blobs_and_orphans(pool: PgPool) {
        let db = Database::from_pool(pool);
        let media_dir = tempfile::tempdir().unwrap();
        let media = MediaStore::load(media_dir.path()).await.unwrap();

        let missing = db
            .upsert_asset(&hash(9), 5, None, &[1; 32])
            .await
            .unwrap()
            .0;
        assert_eq!(missing.storage_status, STORAGE_STATUS_COMPLETE);

        let mismatched = db
            .upsert_asset(&hash(10), 6, None, &[1; 32])
            .await
            .unwrap()
            .0;
        let tag = media.store().blobs().add_slice(b"hello").await.unwrap();
        db.upsert_asset(tag.hash.as_bytes(), 5, None, &[1; 32])
            .await
            .unwrap();
        media.ensure_tag(tag.hash).await.unwrap();
        assert_eq!(mismatched.storage_status, STORAGE_STATUS_COMPLETE);

        let orphan = media.store().blobs().add_slice(b"orphan").await.unwrap();
        media.ensure_tag(orphan.hash).await.unwrap();
        let untagged = media.store().blobs().add_slice(b"untagged").await.unwrap();
        let _ = untagged;

        db.set_asset_storage_status(mismatched.id, STORAGE_STATUS_MISSING)
            .await
            .unwrap();

        let report = collect(&media, Some(&db), true).await.unwrap();
        let consistency = report.consistency.unwrap();
        assert!(consistency.complete_assets_missing_from_store >= 1);
        assert!(consistency.blob_tags_without_asset >= 1);
        assert!(consistency.stored_blobs_without_blob_tag >= 1);
    }
}
