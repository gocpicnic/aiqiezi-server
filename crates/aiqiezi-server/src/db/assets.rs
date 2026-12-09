/*
  crates/aiqiezi-server/src/db/assets.rs
  Copyright 2026 aiqiezi. All rights reserved.
  Use of this source code is governed by the AGPL-3.0
  license that can be found in the LICENSE file.
*/

use anyhow::{bail, Context};
use serde::{Deserialize, Serialize};
use sqlx::types::chrono::{DateTime, Utc};
use uuid::Uuid;

use super::Database;

#[allow(dead_code)]
pub const STORAGE_STATUS_PENDING: &str = "pending";
pub const STORAGE_STATUS_DOWNLOADING: &str = "downloading";
pub const STORAGE_STATUS_COMPLETE: &str = "complete";
#[allow(dead_code)]
pub const STORAGE_STATUS_FAILED: &str = "failed";
#[allow(dead_code)]
pub const STORAGE_STATUS_MISSING: &str = "missing";

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, sqlx::FromRow)]
pub struct AssetStatusCounts {
    pub total: i64,
    pub pending: i64,
    pub downloading: i64,
    pub complete: i64,
    pub failed: i64,
    pub missing: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, sqlx::FromRow)]
pub struct DownloadQueueSummary {
    pub pending: i64,
    pub failed: i64,
    pub missing: i64,
    pub due: i64,
    #[serde(skip)]
    pub oldest_next_attempt_at: Option<DateTime<Utc>>,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct AssetBlobInfo {
    pub content_hash: Vec<u8>,
    pub size_bytes: i64,
    pub storage_status: String,
}

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct AssetStatusInfo {
    pub content_hash: Vec<u8>,
    pub storage_status: String,
}

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct AssetRecord {
    pub id: Uuid,
    pub content_hash: Vec<u8>,
    pub size_bytes: i64,
    pub mime_type: Option<String>,
    pub created_by: Vec<u8>,
    pub created_at: DateTime<Utc>,
    pub storage_status: String,
    pub downloaded_at: Option<DateTime<Utc>>,
    pub download_attempts: i32,
    pub next_attempt_at: Option<DateTime<Utc>>,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct VfsNodeRecord {
    pub id: Uuid,
    pub parent_id: Option<Uuid>,
    pub name: String,
    pub kind: String,
    pub asset_id: Option<Uuid>,
    pub deleted: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[cfg(test)]
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct AssetTimesRecord {
    pub captured_at: Option<DateTime<Utc>>,
    pub captured_at_source: Option<String>,
    pub source_created_at: Option<DateTime<Utc>>,
    pub source_modified_at: Option<DateTime<Utc>>,
    pub search_time: DateTime<Utc>,
    pub time_source: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FolderResolution {
    Found(Option<Uuid>),
    Missing,
    NotFolder,
}

impl Database {
    pub async fn find_asset_by_hash(&self, hash: &[u8]) -> anyhow::Result<Option<AssetRecord>> {
        sqlx::query_as::<_, AssetRecord>(
            "select id, content_hash, size_bytes, mime_type, created_by, created_at,
                    storage_status, downloaded_at, download_attempts,
                    next_attempt_at, last_error
             from assets
             where content_hash = $1",
        )
        .bind(hash)
        .fetch_optional(&self.pool)
        .await
        .context("find asset by content hash")
    }

    pub async fn find_asset_by_id(&self, id: Uuid) -> anyhow::Result<Option<AssetRecord>> {
        sqlx::query_as::<_, AssetRecord>(
            "select id, content_hash, size_bytes, mime_type, created_by, created_at,
                    storage_status, downloaded_at, download_attempts,
                    next_attempt_at, last_error
             from assets
             where id = $1",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await
        .context("find asset by id")
    }

    pub async fn asset_status_counts(&self) -> anyhow::Result<AssetStatusCounts> {
        sqlx::query_as::<_, AssetStatusCounts>(
            "select
                 count(*) as total,
                 count(*) filter (where storage_status = 'pending') as pending,
                 count(*) filter (where storage_status = 'downloading') as downloading,
                 count(*) filter (where storage_status = 'complete') as complete,
                 count(*) filter (where storage_status = 'failed') as failed,
                 count(*) filter (where storage_status = 'missing') as missing
             from assets",
        )
        .fetch_one(&self.pool)
        .await
        .context("summarize asset storage status")
    }

    pub async fn download_queue_summary(&self) -> anyhow::Result<DownloadQueueSummary> {
        sqlx::query_as::<_, DownloadQueueSummary>(
            "select
                 count(*) filter (where storage_status = 'pending') as pending,
                 count(*) filter (where storage_status = 'failed') as failed,
                 count(*) filter (where storage_status = 'missing') as missing,
                 count(*) filter (
                     where storage_status in ('pending', 'failed')
                       and (next_attempt_at is null or next_attempt_at <= now())
                 ) as due,
                 min(next_attempt_at) filter (
                     where storage_status in ('pending', 'failed')
                 ) as oldest_next_attempt_at,
                 (
                     select last_error
                     from assets
                     where storage_status = 'failed'
                       and last_error is not null
                     order by created_at desc
                     limit 1
                 ) as last_error
             from assets",
        )
        .fetch_one(&self.pool)
        .await
        .context("summarize asset download queue")
    }

    pub async fn asset_blob_info(&self) -> anyhow::Result<Vec<AssetBlobInfo>> {
        sqlx::query_as::<_, AssetBlobInfo>(
            "select content_hash, size_bytes, storage_status
             from assets
             order by created_at",
        )
        .fetch_all(&self.pool)
        .await
        .context("list asset blob metadata")
    }

    pub async fn asset_status_info(&self) -> anyhow::Result<Vec<AssetStatusInfo>> {
        sqlx::query_as::<_, AssetStatusInfo>(
            "select content_hash, storage_status
             from assets
             order by created_at",
        )
        .fetch_all(&self.pool)
        .await
        .context("list asset statuses")
    }

    pub async fn find_vfs_child(
        &self,
        parent_id: Option<Uuid>,
        name: &str,
    ) -> anyhow::Result<Option<VfsNodeRecord>> {
        sqlx::query_as::<_, VfsNodeRecord>(
            "select id, parent_id, name, kind, asset_id, deleted,
                    created_at, updated_at
             from vfs_nodes
             where parent_id is not distinct from $1
               and name = $2
               and not deleted
             order by created_at desc
             limit 1",
        )
        .bind(parent_id)
        .bind(name)
        .fetch_optional(&self.pool)
        .await
        .context("find VFS child")
    }

    pub async fn resolve_folder_path(
        &self,
        components: &[String],
    ) -> anyhow::Result<FolderResolution> {
        let mut parent = None;
        for component in components {
            match self.find_vfs_child(parent, component).await? {
                Some(node) if node.kind == "folder" => parent = Some(node.id),
                Some(_) => return Ok(FolderResolution::NotFolder),
                None => return Ok(FolderResolution::Missing),
            }
        }
        Ok(FolderResolution::Found(parent))
    }

    /// Test helper: insert an asset marked `complete`, or return the existing
    /// asset with the same content hash.
    ///
    /// The returned boolean is `true` when a new asset row was inserted.
    #[cfg(test)]
    pub async fn upsert_asset(
        &self,
        content_hash: &[u8],
        size_bytes: i64,
        mime_type: Option<&str>,
        created_by: &[u8],
    ) -> anyhow::Result<(AssetRecord, bool)> {
        let inserted = sqlx::query_as::<_, AssetRecord>(
            "insert into assets (
                id, content_hash, size_bytes, mime_type, created_by,
                storage_status, downloaded_at
             )
             values ($1, $2, $3, $4, $5, 'complete', now())
             on conflict (content_hash) do nothing
             returning id, content_hash, size_bytes, mime_type, created_by, created_at,
                       storage_status, downloaded_at, download_attempts,
                       next_attempt_at, last_error",
        )
        .bind(Uuid::new_v4())
        .bind(content_hash)
        .bind(size_bytes)
        .bind(mime_type)
        .bind(created_by)
        .fetch_optional(&self.pool)
        .await
        .context("insert asset")?;

        if let Some(asset) = inserted {
            return Ok((asset, true));
        }

        let existing = self
            .find_asset_by_hash(content_hash)
            .await?
            .context("asset disappeared after conflict")?;
        if existing.size_bytes != size_bytes {
            bail!(
                "asset size mismatch for content hash: existing {} != {}",
                existing.size_bytes,
                size_bytes
            );
        }

        if existing.storage_status == STORAGE_STATUS_COMPLETE {
            Ok((existing, false))
        } else {
            let asset = self.mark_asset_complete(existing.id).await?;
            Ok((asset, false))
        }
    }

    /// Queue a content hash for background download.
    ///
    /// Existing complete assets are returned unchanged. Existing pending,
    /// failed, or missing assets are re-queued. An asset already downloading
    /// is left to the manager.
    pub async fn queue_asset(
        &self,
        content_hash: &[u8],
        size_bytes: i64,
        mime_type: Option<&str>,
        created_by: &[u8],
    ) -> anyhow::Result<(AssetRecord, bool)> {
        let inserted = sqlx::query_as::<_, AssetRecord>(
            "insert into assets (
                id, content_hash, size_bytes, mime_type, created_by,
                storage_status, next_attempt_at
             )
             values ($1, $2, $3, $4, $5, 'pending', now())
             on conflict (content_hash) do nothing
             returning id, content_hash, size_bytes, mime_type, created_by, created_at,
                       storage_status, downloaded_at, download_attempts,
                       next_attempt_at, last_error",
        )
        .bind(Uuid::new_v4())
        .bind(content_hash)
        .bind(size_bytes)
        .bind(mime_type)
        .bind(created_by)
        .fetch_optional(&self.pool)
        .await
        .context("queue asset")?;

        if let Some(asset) = inserted {
            return Ok((asset, true));
        }

        let existing = self
            .find_asset_by_hash(content_hash)
            .await?
            .context("asset disappeared after conflict")?;
        if existing.size_bytes != size_bytes {
            bail!(
                "asset size mismatch for content hash: existing {} != {}",
                existing.size_bytes,
                size_bytes
            );
        }
        if existing.storage_status == STORAGE_STATUS_COMPLETE
            || existing.storage_status == STORAGE_STATUS_DOWNLOADING
        {
            return Ok((existing, false));
        }

        let asset = self.requeue_asset(existing.id).await?;
        Ok((asset, false))
    }

    pub async fn requeue_asset(&self, id: Uuid) -> anyhow::Result<AssetRecord> {
        sqlx::query_as::<_, AssetRecord>(
            "update assets
             set storage_status = 'pending',
                 next_attempt_at = now(),
                 last_error = null
             where id = $1
             returning id, content_hash, size_bytes, mime_type, created_by, created_at,
                       storage_status, downloaded_at, download_attempts,
                       next_attempt_at, last_error",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await
        .context("requeue asset")?
        .context("asset disappeared while requeueing")
    }

    /// Atomically claim up to `limit` assets for background download.
    pub async fn claim_download_candidates(&self, limit: i64) -> anyhow::Result<Vec<AssetRecord>> {
        sqlx::query_as::<_, AssetRecord>(
            "update assets
             set storage_status = 'downloading',
                 download_attempts = download_attempts + 1
             where id in (
                 select id
                 from assets
                 where storage_status in ('pending', 'failed')
                   and (next_attempt_at is null or next_attempt_at <= now())
                 order by created_at
                 limit $1
                 for update skip locked
             )
             returning id, content_hash, size_bytes, mime_type, created_by, created_at,
                       storage_status, downloaded_at, download_attempts,
                       next_attempt_at, last_error",
        )
        .bind(limit)
        .fetch_all(&self.pool)
        .await
        .context("claim assets for download")
    }

    pub async fn reset_downloading_assets(&self) -> anyhow::Result<u64> {
        let result = sqlx::query(
            "update assets
             set storage_status = 'pending',
                 next_attempt_at = now()
             where storage_status = 'downloading'",
        )
        .execute(&self.pool)
        .await
        .context("reset downloading assets")?;
        Ok(result.rows_affected())
    }

    pub async fn mark_asset_download_failed(
        &self,
        id: Uuid,
        error: &str,
        next_attempt_at: DateTime<Utc>,
    ) -> anyhow::Result<AssetRecord> {
        sqlx::query_as::<_, AssetRecord>(
            "update assets
             set storage_status = 'failed',
                 last_error = $2,
                 next_attempt_at = $3
             where id = $1
             returning id, content_hash, size_bytes, mime_type, created_by, created_at,
                       storage_status, downloaded_at, download_attempts,
                       next_attempt_at, last_error",
        )
        .bind(id)
        .bind(error)
        .bind(next_attempt_at)
        .fetch_optional(&self.pool)
        .await
        .context("mark asset download failed")?
        .context("asset disappeared while marking download failed")
    }

    /// Mark an existing asset as present in the media store.
    #[cfg(test)]
    pub async fn mark_asset_complete(&self, id: Uuid) -> anyhow::Result<AssetRecord> {
        sqlx::query_as::<_, AssetRecord>(
            "update assets
             set storage_status = 'complete',
                 downloaded_at = now(),
                 next_attempt_at = null,
                 last_error = null
             where id = $1
             returning id, content_hash, size_bytes, mime_type, created_by, created_at,
                       storage_status, downloaded_at, download_attempts,
                       next_attempt_at, last_error",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await
        .context("mark asset complete")?
        .context("asset disappeared while marking complete")
    }

    /// Mark a batch of claimed assets complete in one transaction.
    pub async fn mark_assets_complete(&self, ids: &[Uuid]) -> anyhow::Result<u64> {
        if ids.is_empty() {
            return Ok(0);
        }
        let result = sqlx::query(
            "update assets
             set storage_status = 'complete',
                 downloaded_at = now(),
                 next_attempt_at = null,
                 last_error = null
             where id = any($1)
               and storage_status = 'downloading'",
        )
        .bind(ids)
        .execute(&self.pool)
        .await
        .context("mark assets complete")?;
        Ok(result.rows_affected())
    }

    #[cfg(test)]
    pub async fn set_asset_storage_status(
        &self,
        id: Uuid,
        status: &str,
    ) -> anyhow::Result<AssetRecord> {
        sqlx::query_as::<_, AssetRecord>(
            "update assets
             set storage_status = $2
             where id = $1
             returning id, content_hash, size_bytes, mime_type, created_by, created_at,
                       storage_status, downloaded_at, download_attempts,
                       next_attempt_at, last_error",
        )
        .bind(id)
        .bind(status)
        .fetch_optional(&self.pool)
        .await
        .context("set asset storage status")?
        .context("asset disappeared while setting storage status")
    }

    /// Insert a folder node. Returns `None` when the active path already exists.
    pub async fn insert_folder(
        &self,
        parent_id: Option<Uuid>,
        name: &str,
    ) -> anyhow::Result<Option<VfsNodeRecord>> {
        sqlx::query_as::<_, VfsNodeRecord>(
            "insert into vfs_nodes (
                id, parent_id, name, kind, asset_id
             )
             values ($1, $2, $3, 'folder', null)
             on conflict do nothing
             returning id, parent_id, name, kind, asset_id, deleted,
                       created_at, updated_at",
        )
        .bind(Uuid::new_v4())
        .bind(parent_id)
        .bind(name)
        .fetch_optional(&self.pool)
        .await
        .context("insert folder node")
    }

    /// Insert a file node. Returns `None` when the active path already exists.
    pub async fn insert_file(
        &self,
        parent_id: Option<Uuid>,
        name: &str,
        asset_id: Uuid,
    ) -> anyhow::Result<Option<VfsNodeRecord>> {
        sqlx::query_as::<_, VfsNodeRecord>(
            "insert into vfs_nodes (
                id, parent_id, name, kind, asset_id
             )
             values ($1, $2, $3, 'file', $4)
             on conflict do nothing
             returning id, parent_id, name, kind, asset_id, deleted,
                       created_at, updated_at",
        )
        .bind(Uuid::new_v4())
        .bind(parent_id)
        .bind(name)
        .bind(asset_id)
        .fetch_optional(&self.pool)
        .await
        .context("insert file node")
    }

    /// Update canonical asset times from one import.
    ///
    /// Create/modify times keep the earliest known value. Captured time keeps
    /// the earliest non-null value and its source/offset.
    pub async fn update_asset_times(
        &self,
        content_hash: &[u8],
        captured_at: Option<DateTime<Utc>>,
        captured_at_source: Option<&str>,
        captured_at_offset_minutes: Option<i16>,
        source_created_at: Option<DateTime<Utc>>,
        source_modified_at: Option<DateTime<Utc>>,
    ) -> anyhow::Result<()> {
        sqlx::query(
            "update assets
             set captured_at = case
                     when $2::timestamptz is null then captured_at
                     when captured_at is null or $2 < captured_at then $2
                     else captured_at
                 end,
                 captured_at_source = case
                     when $2::timestamptz is null then captured_at_source
                     when captured_at is null or $2 <= captured_at then $3
                     else captured_at_source
                 end,
                 captured_at_offset_minutes = case
                     when $2::timestamptz is null then captured_at_offset_minutes
                     when captured_at is null or $2 <= captured_at then $4
                     else captured_at_offset_minutes
                 end,
                 source_created_at = least(source_created_at, $5),
                 source_modified_at = least(source_modified_at, $6)
             where content_hash = $1",
        )
        .bind(content_hash)
        .bind(captured_at)
        .bind(captured_at_source)
        .bind(captured_at_offset_minutes)
        .bind(source_created_at)
        .bind(source_modified_at)
        .execute(&self.pool)
        .await
        .context("update asset times")?;
        Ok(())
    }

    /// Read the canonical asset times and the derived search time.
    #[cfg(test)]
    pub async fn find_asset_times(
        &self,
        content_hash: &[u8],
    ) -> anyhow::Result<Option<AssetTimesRecord>> {
        sqlx::query_as::<_, AssetTimesRecord>(
            "select captured_at, captured_at_source,
                    source_created_at, source_modified_at,
                    search_time, time_source
             from assets
             where content_hash = $1",
        )
        .bind(content_hash)
        .fetch_optional(&self.pool)
        .await
        .context("find asset times")
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Database, FolderResolution, STORAGE_STATUS_COMPLETE, STORAGE_STATUS_DOWNLOADING,
        STORAGE_STATUS_FAILED, STORAGE_STATUS_MISSING, STORAGE_STATUS_PENDING,
    };
    use chrono::{Duration, Utc};
    use sqlx::PgPool;
    use uuid::Uuid;

    fn hash(byte: u8) -> [u8; 32] {
        [byte; 32]
    }

    #[sqlx::test(migrations = "../../migrations")]
    #[ignore = "requires PostgreSQL; run `make test-db`"]
    async fn folders_files_and_deduplication(pool: PgPool) {
        let db = Database::from_pool(pool);
        let owner = [1_u8; 32];

        let folder = db.insert_folder(None, "2024").await.unwrap().unwrap();
        assert_eq!(folder.kind, "folder");
        assert_eq!(
            db.resolve_folder_path(&["2024".to_string()]).await.unwrap(),
            FolderResolution::Found(Some(folder.id))
        );

        let (asset, created) = db
            .upsert_asset(&hash(7), 123, Some("image/jpeg"), &owner)
            .await
            .unwrap();
        assert!(created);
        assert_eq!(asset.storage_status, STORAGE_STATUS_COMPLETE);
        assert!(asset.downloaded_at.is_some());

        let file = db
            .insert_file(Some(folder.id), "photo.jpg", asset.id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(file.kind, "file");
        assert_eq!(file.asset_id, Some(asset.id));

        // Same content, different path: one asset row.
        let (same_asset, created) = db
            .upsert_asset(&hash(7), 123, Some("image/jpeg"), &owner)
            .await
            .unwrap();
        assert!(!created);
        assert_eq!(same_asset.id, asset.id);

        // Same path again: the partial unique index wins.
        let duplicate = db
            .insert_file(Some(folder.id), "photo.jpg", asset.id)
            .await
            .unwrap();
        assert!(duplicate.is_none());

        // A file blocks folder resolution through its path.
        assert_eq!(
            db.resolve_folder_path(&["2024".to_string(), "photo.jpg".to_string()])
                .await
                .unwrap(),
            FolderResolution::NotFolder
        );
    }

    #[sqlx::test(migrations = "../../migrations")]
    #[ignore = "requires PostgreSQL; run `make test-db`"]
    async fn asset_size_mismatch_is_rejected(pool: PgPool) {
        let db = Database::from_pool(pool);
        let owner = [1_u8; 32];

        let (_, created) = db.upsert_asset(&hash(9), 10, None, &owner).await.unwrap();
        assert!(created);

        let error = db
            .upsert_asset(&hash(9), 11, None, &owner)
            .await
            .unwrap_err();
        assert!(error.to_string().contains("size mismatch"));
    }

    #[sqlx::test(migrations = "../../migrations")]
    #[ignore = "requires PostgreSQL; run `make test-db`"]
    async fn asset_times_keep_earliest_and_fallback(pool: PgPool) {
        let db = Database::from_pool(pool);
        let owner = [1_u8; 32];
        let t = |seconds: i64| chrono::DateTime::<chrono::Utc>::from_timestamp(seconds, 0).unwrap();

        db.upsert_asset(&hash(21), 10, None, &owner).await.unwrap();
        db.update_asset_times(
            &hash(21),
            Some(t(300)),
            Some("exif"),
            Some(60),
            Some(t(200)),
            Some(t(400)),
        )
        .await
        .unwrap();

        let times = db.find_asset_times(&hash(21)).await.unwrap().unwrap();
        assert_eq!(times.captured_at, Some(t(300)));
        assert_eq!(times.captured_at_source.as_deref(), Some("exif"));
        assert_eq!(times.source_created_at, Some(t(200)));
        assert_eq!(times.source_modified_at, Some(t(400)));
        assert_eq!(times.search_time, t(300));
        assert_eq!(times.time_source, "captured_at");

        // A later duplicate with smaller filesystem times lowers both minima
        // and an earlier captured time wins.
        db.update_asset_times(
            &hash(21),
            Some(t(250)),
            Some("video"),
            Some(0),
            Some(t(150)),
            Some(t(350)),
        )
        .await
        .unwrap();

        let times = db.find_asset_times(&hash(21)).await.unwrap().unwrap();
        assert_eq!(times.captured_at, Some(t(250)));
        assert_eq!(times.captured_at_source.as_deref(), Some("video"));
        assert_eq!(times.source_created_at, Some(t(150)));
        assert_eq!(times.source_modified_at, Some(t(350)));
        assert_eq!(times.search_time, t(250));
        assert_eq!(times.time_source, "captured_at");

        // Missing or larger values never replace the canonical minimum.
        db.update_asset_times(&hash(21), None, None, None, Some(t(180)), Some(t(500)))
            .await
            .unwrap();

        let times = db.find_asset_times(&hash(21)).await.unwrap().unwrap();
        assert_eq!(times.captured_at, Some(t(250)));
        assert_eq!(times.captured_at_source.as_deref(), Some("video"));
        assert_eq!(times.source_created_at, Some(t(150)));
        assert_eq!(times.source_modified_at, Some(t(350)));
        assert_eq!(times.search_time, t(250));
        assert_eq!(times.time_source, "captured_at");

        // Without captured_at, search falls back to source_created_at.
        let (_asset, _) = db.upsert_asset(&hash(22), 10, None, &owner).await.unwrap();
        db.update_asset_times(&hash(22), None, None, None, Some(t(100)), Some(t(200)))
            .await
            .unwrap();

        let times = db.find_asset_times(&hash(22)).await.unwrap().unwrap();
        assert_eq!(times.captured_at, None);
        assert_eq!(times.source_created_at, Some(t(100)));
        assert_eq!(times.source_modified_at, Some(t(200)));
        assert_eq!(times.search_time, t(100));
        assert_eq!(times.time_source, "source_created_at");

        // With no file or capture times, the server import time is the fallback.
        let (asset, _) = db.upsert_asset(&hash(23), 10, None, &owner).await.unwrap();
        let times = db.find_asset_times(&hash(23)).await.unwrap().unwrap();
        assert_eq!(times.captured_at, None);
        assert_eq!(times.source_created_at, None);
        assert_eq!(times.source_modified_at, None);
        assert_eq!(times.search_time, asset.created_at);
        assert_eq!(times.time_source, "created_at");
    }

    #[sqlx::test(migrations = "../../migrations")]
    #[ignore = "requires PostgreSQL; run `make test-db`"]
    async fn missing_and_non_folder_paths_are_reported(pool: PgPool) {
        let db = Database::from_pool(pool);
        let owner = [1_u8; 32];
        let (asset, _) = db.upsert_asset(&hash(3), 1, None, &owner).await.unwrap();
        db.insert_file(None, "file", asset.id)
            .await
            .unwrap()
            .unwrap();

        assert_eq!(
            db.resolve_folder_path(&["missing".to_string()])
                .await
                .unwrap(),
            FolderResolution::Missing
        );
        assert_eq!(
            db.resolve_folder_path(&["file".to_string()]).await.unwrap(),
            FolderResolution::NotFolder
        );

        // The root is represented by an empty component list.
        assert_eq!(
            db.resolve_folder_path(&[]).await.unwrap(),
            FolderResolution::Found(None)
        );
    }

    #[sqlx::test(migrations = "../../migrations")]
    #[ignore = "requires PostgreSQL; run `make test-db`"]
    async fn asset_id_is_stable(pool: PgPool) {
        let db = Database::from_pool(pool);
        let owner = [1_u8; 32];
        let (asset, _) = db.upsert_asset(&hash(4), 1, None, &owner).await.unwrap();

        let found = db.find_asset_by_id(asset.id).await.unwrap().unwrap();
        assert_eq!(found, asset);
        assert!(db.find_asset_by_id(Uuid::new_v4()).await.unwrap().is_none());
    }

    #[sqlx::test(migrations = "../../migrations")]
    #[ignore = "requires PostgreSQL; run `make test-db`"]
    async fn missing_assets_are_marked_complete_on_upsert(pool: PgPool) {
        let db = Database::from_pool(pool);
        let owner = [1_u8; 32];
        let (asset, _) = db.upsert_asset(&hash(12), 10, None, &owner).await.unwrap();
        assert_eq!(asset.storage_status, STORAGE_STATUS_COMPLETE);

        let missing = db
            .set_asset_storage_status(asset.id, STORAGE_STATUS_MISSING)
            .await
            .unwrap();
        assert_eq!(missing.storage_status, STORAGE_STATUS_MISSING);

        let (complete, created) = db.upsert_asset(&hash(12), 10, None, &owner).await.unwrap();
        assert!(!created);
        assert_eq!(complete.id, asset.id);
        assert_eq!(complete.storage_status, STORAGE_STATUS_COMPLETE);
        assert!(complete.downloaded_at.is_some());
    }

    #[sqlx::test(migrations = "../../migrations")]
    #[ignore = "requires PostgreSQL; run `make test-db`"]
    async fn queue_claim_fail_and_reset(pool: PgPool) {
        let db = Database::from_pool(pool);
        let owner = [1_u8; 32];

        let (asset, created) = db.queue_asset(&hash(20), 10, None, &owner).await.unwrap();
        assert!(created);
        assert_eq!(asset.storage_status, STORAGE_STATUS_PENDING);
        assert_eq!(asset.download_attempts, 0);
        assert!(asset.next_attempt_at.is_some());

        let claimed = db.claim_download_candidates(10).await.unwrap();
        assert_eq!(claimed.len(), 1);
        assert_eq!(claimed[0].id, asset.id);
        assert_eq!(claimed[0].storage_status, STORAGE_STATUS_DOWNLOADING);
        assert_eq!(claimed[0].download_attempts, 1);

        // A claimed asset is not claimed again.
        assert!(db.claim_download_candidates(10).await.unwrap().is_empty());

        let failed = db
            .mark_asset_download_failed(
                asset.id,
                "provider unavailable",
                Utc::now() + Duration::seconds(30),
            )
            .await
            .unwrap();
        assert_eq!(failed.storage_status, STORAGE_STATUS_FAILED);
        assert_eq!(failed.last_error.as_deref(), Some("provider unavailable"));

        // Backoff: not yet due.
        assert!(db.claim_download_candidates(10).await.unwrap().is_empty());

        let requeued = db.requeue_asset(asset.id).await.unwrap();
        assert_eq!(requeued.storage_status, STORAGE_STATUS_PENDING);
        assert!(requeued.last_error.is_none());

        let claimed = db.claim_download_candidates(1).await.unwrap();
        assert_eq!(claimed.len(), 1);

        let reset = db.reset_downloading_assets().await.unwrap();
        assert_eq!(reset, 1);
        let pending = db.find_asset_by_id(asset.id).await.unwrap().unwrap();
        assert_eq!(pending.storage_status, STORAGE_STATUS_PENDING);

        let claimed = db.claim_download_candidates(1).await.unwrap();
        assert_eq!(claimed.len(), 1);
        let complete = db.mark_asset_complete(asset.id).await.unwrap();
        assert_eq!(complete.storage_status, STORAGE_STATUS_COMPLETE);
        assert!(complete.next_attempt_at.is_none());
        assert!(complete.last_error.is_none());
        assert!(complete.downloaded_at.is_some());
    }

    #[sqlx::test(migrations = "../../migrations")]
    #[ignore = "requires PostgreSQL; run `make test-db`"]
    async fn batch_marking_assets_complete_is_atomic(pool: PgPool) {
        let db = Database::from_pool(pool);
        let owner = [1_u8; 32];
        let (first, _) = db.queue_asset(&hash(30), 10, None, &owner).await.unwrap();
        let (second, _) = db.queue_asset(&hash(31), 11, None, &owner).await.unwrap();
        let claimed = db.claim_download_candidates(10).await.unwrap();
        assert_eq!(claimed.len(), 2);

        let updated = db
            .mark_assets_complete(&[first.id, second.id])
            .await
            .unwrap();
        assert_eq!(updated, 2);

        for id in [first.id, second.id] {
            let found = db.find_asset_by_id(id).await.unwrap().unwrap();
            assert_eq!(found.storage_status, STORAGE_STATUS_COMPLETE);
            assert!(found.downloaded_at.is_some());
            assert!(found.next_attempt_at.is_none());
            assert!(found.last_error.is_none());
        }

        // Already-complete assets are not updated again.
        assert_eq!(db.mark_assets_complete(&[first.id]).await.unwrap(), 0);
    }

    #[sqlx::test(migrations = "../../migrations")]
    #[ignore = "requires PostgreSQL; run `make test-db`"]
    async fn complete_assets_are_not_queued(pool: PgPool) {
        let db = Database::from_pool(pool);
        let owner = [1_u8; 32];
        let (complete, _) = db.upsert_asset(&hash(21), 10, None, &owner).await.unwrap();

        let (asset, created) = db.queue_asset(&hash(21), 10, None, &owner).await.unwrap();
        assert!(!created);
        assert_eq!(asset.id, complete.id);
        assert_eq!(asset.storage_status, STORAGE_STATUS_COMPLETE);
        assert!(db.claim_download_candidates(10).await.unwrap().is_empty());
    }
}
