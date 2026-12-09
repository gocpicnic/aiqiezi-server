/*
  crates/aiqiezi-server/src/db/vfs.rs
  Copyright 2026 aiqiezi. All rights reserved.
  Use of this source code is governed by the AGPL-3.0
  license that can be found in the LICENSE file.
*/

use anyhow::Context;
use sqlx::types::chrono::{DateTime, Utc};
use uuid::Uuid;

use super::Database;

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct VfsEntryRecord {
    pub id: Uuid,
    pub parent_id: Option<Uuid>,
    pub name: String,
    pub kind: String,
    pub asset_id: Option<Uuid>,
    pub content_hash: Option<Vec<u8>>,
    pub size_bytes: Option<i64>,
    pub mime_type: Option<String>,
    pub storage_status: Option<String>,
    pub downloaded_at: Option<DateTime<Utc>>,
    pub captured_at: Option<DateTime<Utc>>,
    pub captured_at_source: Option<String>,
    pub captured_at_offset_minutes: Option<i16>,
    pub source_created_at: Option<DateTime<Utc>>,
    pub source_modified_at: Option<DateTime<Utc>>,
    pub search_time: Option<DateTime<Utc>>,
    pub time_source: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct VfsTreeRecord {
    pub path: String,
    pub kind: String,
    pub depth: i32,
    pub size_bytes: Option<i64>,
    pub storage_status: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct VfsCountRecord {
    pub folders: i64,
    pub files: i64,
    pub total_bytes: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VfsPathResolution {
    Root,
    Found(Box<VfsEntryRecord>),
    Missing,
    NotFolder,
}

impl Database {
    pub async fn resolve_vfs_path(
        &self,
        components: &[String],
    ) -> anyhow::Result<VfsPathResolution> {
        let mut parent = None;
        for (index, component) in components.iter().enumerate() {
            let node = match self.find_vfs_entry(parent, component).await? {
                Some(node) => node,
                None => return Ok(VfsPathResolution::Missing),
            };
            if index == components.len() - 1 {
                return Ok(VfsPathResolution::Found(Box::new(node)));
            }
            if node.kind != "folder" {
                return Ok(VfsPathResolution::NotFolder);
            }
            parent = Some(node.id);
        }
        Ok(VfsPathResolution::Root)
    }

    pub async fn find_vfs_entry(
        &self,
        parent_id: Option<Uuid>,
        name: &str,
    ) -> anyhow::Result<Option<VfsEntryRecord>> {
        sqlx::query_as::<_, VfsEntryRecord>(
            "select n.id, n.parent_id, n.name, n.kind, n.asset_id,
                    a.content_hash, a.size_bytes, a.mime_type,
                    a.storage_status, a.downloaded_at,
                    a.captured_at, a.captured_at_source,
                    a.captured_at_offset_minutes,
                    a.source_created_at, a.source_modified_at,
                    a.search_time, a.time_source
             from vfs_nodes n
             left join assets a on a.id = n.asset_id
             where n.parent_id is not distinct from $1
               and n.name = $2
               and not n.deleted
             limit 1",
        )
        .bind(parent_id)
        .bind(name)
        .fetch_optional(&self.pool)
        .await
        .context("find VFS entry")
    }

    pub async fn list_vfs_children(
        &self,
        parent_id: Option<Uuid>,
        after: Option<&str>,
        limit: i64,
    ) -> anyhow::Result<Vec<VfsEntryRecord>> {
        sqlx::query_as::<_, VfsEntryRecord>(
            "select n.id, n.parent_id, n.name, n.kind, n.asset_id,
                    a.content_hash, a.size_bytes, a.mime_type,
                    a.storage_status, a.downloaded_at,
                    a.captured_at, a.captured_at_source,
                    a.captured_at_offset_minutes,
                    a.source_created_at, a.source_modified_at,
                    a.search_time, a.time_source
             from vfs_nodes n
             left join assets a on a.id = n.asset_id
             where n.parent_id is not distinct from $1
               and not n.deleted
               and ($2::text is null or n.name > $2)
             order by n.name
             limit $3",
        )
        .bind(parent_id)
        .bind(after)
        .bind(limit)
        .fetch_all(&self.pool)
        .await
        .context("list VFS children")
    }

    pub async fn list_vfs_tree(
        &self,
        root_id: Option<Uuid>,
        max_depth: i64,
        dirs_only: bool,
        limit: i64,
    ) -> anyhow::Result<Vec<VfsTreeRecord>> {
        sqlx::query_as::<_, VfsTreeRecord>(
            "with recursive tree as (
                 select n.id, n.asset_id, n.name, n.kind,
                        1::integer as depth, n.name::text as rel_path
                 from vfs_nodes n
                 where n.parent_id is not distinct from $1
                   and not n.deleted
                   and (not $2 or n.kind = 'folder')
                 union all
                 select c.id, c.asset_id, c.name, c.kind,
                        t.depth + 1,
                        t.rel_path || '/' || c.name
                 from vfs_nodes c
                 join tree t on c.parent_id = t.id
                 where not c.deleted
                   and t.depth < $3
                   and (not $2 or c.kind = 'folder')
             )
             select t.rel_path as path, t.kind, t.depth,
                    a.size_bytes, a.storage_status
             from tree t
             left join assets a on a.id = t.asset_id
             order by t.rel_path
             limit $4",
        )
        .bind(root_id)
        .bind(dirs_only)
        .bind(max_depth)
        .bind(limit)
        .fetch_all(&self.pool)
        .await
        .context("walk VFS tree")
    }

    pub async fn count_vfs_descendants(
        &self,
        root_id: Option<Uuid>,
    ) -> anyhow::Result<VfsCountRecord> {
        sqlx::query_as::<_, VfsCountRecord>(
            "with recursive tree as (
                 select n.id, n.kind, n.asset_id
                 from vfs_nodes n
                 where n.parent_id is not distinct from $1
                   and not n.deleted
                 union all
                 select c.id, c.kind, c.asset_id
                 from vfs_nodes c
                 join tree t on c.parent_id = t.id
                 where not c.deleted
             )
             select
                 count(*) filter (where t.kind = 'folder') as folders,
                 count(*) filter (where t.kind = 'file') as files,
                 coalesce(
                     (sum(a.size_bytes) filter (where t.kind = 'file'))::bigint,
                     0::bigint
                 ) as total_bytes
             from tree t
             left join assets a on a.id = t.asset_id",
        )
        .bind(root_id)
        .fetch_one(&self.pool)
        .await
        .context("count VFS subtree")
    }
}

#[cfg(test)]
mod tests {
    use super::{Database, VfsPathResolution};
    use sqlx::PgPool;

    #[sqlx::test(migrations = "../../migrations")]
    #[ignore = "requires PostgreSQL; run `make test-db`"]
    async fn lists_and_counts_a_small_tree(pool: PgPool) {
        let db = Database::from_pool(pool);
        let root = db.insert_folder(None, "2024").await.unwrap().unwrap();
        let trip = db
            .insert_folder(Some(root.id), "trip")
            .await
            .unwrap()
            .unwrap();
        let asset = db
            .upsert_asset(&[7_u8; 32], 5, Some("image/jpeg"), &[1_u8; 32])
            .await
            .unwrap()
            .0;
        db.insert_file(Some(trip.id), "photo.jpg", asset.id)
            .await
            .unwrap()
            .unwrap();

        let children = db.list_vfs_children(None, None, 10).await.unwrap();
        assert_eq!(children.len(), 1);
        assert_eq!(children[0].name, "2024");

        let resolved = db
            .resolve_vfs_path(&["2024".to_string(), "trip".to_string()])
            .await
            .unwrap();
        assert!(matches!(resolved, VfsPathResolution::Found(_)));

        let tree = db.list_vfs_tree(None, 3, false, 100).await.unwrap();
        assert_eq!(tree.len(), 3);
        assert_eq!(tree[0].path, "2024");
        assert_eq!(tree[2].path, "2024/trip/photo.jpg");
        assert_eq!(tree[2].size_bytes, Some(5));

        let count = db.count_vfs_descendants(None).await.unwrap();
        assert_eq!(count.folders, 2);
        assert_eq!(count.files, 1);
        assert_eq!(count.total_bytes, 5);
    }

    #[sqlx::test(migrations = "../../migrations")]
    #[ignore = "requires PostgreSQL; run `make test-db`"]
    async fn missing_and_non_folder_paths_are_reported(pool: PgPool) {
        let db = Database::from_pool(pool);
        let asset = db
            .upsert_asset(&[8_u8; 32], 1, None, &[1_u8; 32])
            .await
            .unwrap()
            .0;
        db.insert_file(None, "file.bin", asset.id)
            .await
            .unwrap()
            .unwrap();

        assert!(matches!(
            db.resolve_vfs_path(&["missing".to_string()]).await.unwrap(),
            VfsPathResolution::Missing
        ));
        assert!(matches!(
            db.resolve_vfs_path(&["file.bin".to_string(), "child".to_string()])
                .await
                .unwrap(),
            VfsPathResolution::NotFolder
        ));
    }
}
