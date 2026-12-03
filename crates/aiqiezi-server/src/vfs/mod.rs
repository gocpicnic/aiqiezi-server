/*
  crates/aiqiezi-server/src/vfs/mod.rs
  Copyright 2026 aiqiezi. All rights reserved.
  Use of this source code is governed by the AGPL-3.0
  license that can be found in the LICENSE file.
*/

use aiqiezi_proto::{
    error_codes, Response, VfsAssetInfo, VfsCountParams, VfsCountResult, VfsEntry, VfsListParams,
    VfsListResult, VfsStatParams, VfsTreeEntry, VfsTreeParams, VfsTreeResult,
};
use iroh_blobs::Hash;

use crate::db::vfs::{VfsEntryRecord, VfsPathResolution};
use crate::db::Database;

const DEFAULT_LIST_LIMIT: u32 = 200;
const MAX_LIST_LIMIT: u32 = 1000;
const DEFAULT_TREE_DEPTH: u32 = 3;
const MAX_TREE_DEPTH: u32 = 32;
const DEFAULT_TREE_NODES: u32 = 5_000;
const MAX_TREE_NODES: u32 = 50_000;

#[derive(Debug)]
pub enum VfsError {
    Invalid(String),
    NotFound(String),
    Internal(anyhow::Error),
}

impl From<anyhow::Error> for VfsError {
    fn from(error: anyhow::Error) -> Self {
        Self::Internal(error)
    }
}

pub fn error_response(request_id: Option<String>, error: VfsError) -> Response {
    match error {
        VfsError::Invalid(message) => {
            Response::error(request_id, error_codes::INVALID_REQUEST, message)
        }
        VfsError::NotFound(message) => Response::error(request_id, error_codes::NOT_FOUND, message),
        VfsError::Internal(error) => {
            tracing::warn!("vfs query failed: {error:#}");
            Response::error(
                request_id,
                error_codes::INTERNAL,
                format!("vfs query failed: {error:#}"),
            )
        }
    }
}

pub async fn list(db: &Database, params: &VfsListParams) -> Result<VfsListResult, VfsError> {
    let (path, components) = parse_path(&params.path)?;
    let limit = params
        .limit
        .unwrap_or(DEFAULT_LIST_LIMIT)
        .clamp(1, MAX_LIST_LIMIT);
    let cursor = params.cursor.as_deref().filter(|cursor| !cursor.is_empty());

    let (parent_id, base_path) = match db.resolve_vfs_path(&components).await? {
        VfsPathResolution::Root => (None, path.clone()),
        VfsPathResolution::Found(node) if node.kind == "folder" => (Some(node.id), path.clone()),
        VfsPathResolution::Found(node) => {
            return Ok(VfsListResult {
                path: path.clone(),
                entries: vec![entry_from_record(&node, path)?],
                next_cursor: None,
                truncated: false,
            });
        }
        VfsPathResolution::Missing => {
            return Err(VfsError::NotFound(format!(
                "path not found: {}",
                params.path
            )));
        }
        VfsPathResolution::NotFolder => {
            return Err(VfsError::NotFound(
                "a path component is not a folder".to_string(),
            ));
        }
    };

    let mut children = db
        .list_vfs_children(parent_id, cursor, i64::from(limit) + 1)
        .await?;
    let truncated = children.len() > limit as usize;
    if truncated {
        children.truncate(limit as usize);
    }
    let next_cursor = if truncated {
        children.last().map(|child| child.name.clone())
    } else {
        None
    };

    let entries = children
        .iter()
        .map(|child| entry_from_record(child, join_path(&base_path, &child.name)))
        .collect::<Result<Vec<_>, _>>()?;

    Ok(VfsListResult {
        path,
        entries,
        next_cursor,
        truncated,
    })
}

pub async fn stat(db: &Database, params: &VfsStatParams) -> Result<VfsEntry, VfsError> {
    let (path, components) = parse_path(&params.path)?;
    match db.resolve_vfs_path(&components).await? {
        VfsPathResolution::Root => Ok(root_entry()),
        VfsPathResolution::Found(node) => entry_from_record(&node, path),
        VfsPathResolution::Missing => Err(VfsError::NotFound(format!(
            "path not found: {}",
            params.path
        ))),
        VfsPathResolution::NotFolder => Err(VfsError::NotFound(
            "a path component is not a folder".to_string(),
        )),
    }
}

pub async fn tree(db: &Database, params: &VfsTreeParams) -> Result<VfsTreeResult, VfsError> {
    let (path, components) = parse_path(&params.path)?;
    let max_depth = params
        .max_depth
        .unwrap_or(DEFAULT_TREE_DEPTH)
        .min(MAX_TREE_DEPTH);
    let max_nodes = params
        .max_nodes
        .unwrap_or(DEFAULT_TREE_NODES)
        .clamp(1, MAX_TREE_NODES);

    let (root_id, base_path) = match db.resolve_vfs_path(&components).await? {
        VfsPathResolution::Root => (None, path.clone()),
        VfsPathResolution::Found(node) if node.kind == "folder" => (Some(node.id), path.clone()),
        VfsPathResolution::Found(node) => {
            let entries = if params.dirs_only {
                Vec::new()
            } else {
                vec![tree_entry_from_file(&node, path.clone())?]
            };
            return Ok(VfsTreeResult {
                path,
                max_depth,
                dirs_only: params.dirs_only,
                entries,
                truncated: false,
            });
        }
        VfsPathResolution::Missing => {
            return Err(VfsError::NotFound(format!(
                "path not found: {}",
                params.path
            )));
        }
        VfsPathResolution::NotFolder => {
            return Err(VfsError::NotFound(
                "a path component is not a folder".to_string(),
            ));
        }
    };

    if max_depth == 0 {
        return Ok(VfsTreeResult {
            path,
            max_depth,
            dirs_only: params.dirs_only,
            entries: Vec::new(),
            truncated: false,
        });
    }

    let mut records = db
        .list_vfs_tree(
            root_id,
            i64::from(max_depth),
            params.dirs_only,
            i64::from(max_nodes) + 1,
        )
        .await?;
    let truncated = records.len() > max_nodes as usize;
    if truncated {
        records.truncate(max_nodes as usize);
    }

    let entries = records
        .iter()
        .map(|record| {
            Ok(VfsTreeEntry {
                path: join_path(&base_path, &record.path),
                kind: record.kind.clone(),
                depth: u32::try_from(record.depth).unwrap_or(0),
                size_bytes: record.size_bytes.and_then(|size| u64::try_from(size).ok()),
                storage_status: record.storage_status.clone(),
            })
        })
        .collect::<Result<Vec<_>, VfsError>>()?;

    Ok(VfsTreeResult {
        path,
        max_depth,
        dirs_only: params.dirs_only,
        entries,
        truncated,
    })
}

pub async fn count(db: &Database, params: &VfsCountParams) -> Result<VfsCountResult, VfsError> {
    let (path, components) = parse_path(&params.path)?;
    let root_id = match db.resolve_vfs_path(&components).await? {
        VfsPathResolution::Root => None,
        VfsPathResolution::Found(node) if node.kind == "folder" => Some(node.id),
        VfsPathResolution::Found(node) => {
            return Ok(VfsCountResult {
                path,
                folders: 0,
                files: 1,
                total_bytes: node
                    .size_bytes
                    .and_then(|size| u64::try_from(size).ok())
                    .unwrap_or(0),
            });
        }
        VfsPathResolution::Missing => {
            return Err(VfsError::NotFound(format!(
                "path not found: {}",
                params.path
            )));
        }
        VfsPathResolution::NotFolder => {
            return Err(VfsError::NotFound(
                "a path component is not a folder".to_string(),
            ));
        }
    };

    let count = db.count_vfs_descendants(root_id).await?;
    Ok(VfsCountResult {
        path,
        folders: u64::try_from(count.folders).unwrap_or(0),
        files: u64::try_from(count.files).unwrap_or(0),
        total_bytes: u64::try_from(count.total_bytes).unwrap_or(0),
    })
}

pub fn parse_path(path: &str) -> Result<(String, Vec<String>), VfsError> {
    if !path.starts_with('/') {
        return Err(VfsError::Invalid("path must start with /".to_string()));
    }
    let trimmed = path.trim_end_matches('/');
    if trimmed.is_empty() {
        return Ok(("/".to_string(), Vec::new()));
    }

    let mut components = Vec::new();
    for component in trimmed.split('/').skip(1) {
        validate_component(component)?;
        components.push(component.to_string());
    }
    let normalized = format!("/{}", components.join("/"));
    Ok((normalized, components))
}

fn validate_component(component: &str) -> Result<(), VfsError> {
    if component.is_empty() {
        return Err(VfsError::Invalid(
            "path contains an empty component".to_string(),
        ));
    }
    if component == "." || component == ".." {
        return Err(VfsError::Invalid("path contains . or ..".to_string()));
    }
    if component.contains('\\') {
        return Err(VfsError::Invalid(
            "path component contains a separator".to_string(),
        ));
    }
    if component.chars().any(char::is_control) {
        return Err(VfsError::Invalid(
            "path component contains a control character".to_string(),
        ));
    }
    if component.len() > 255 {
        return Err(VfsError::Invalid(
            "path component is longer than 255 bytes".to_string(),
        ));
    }
    Ok(())
}

fn root_entry() -> VfsEntry {
    VfsEntry {
        id: "root".to_string(),
        parent_id: None,
        name: String::new(),
        path: "/".to_string(),
        kind: "folder".to_string(),
        asset: None,
        virtual_root: true,
        source_created_at: None,
        source_modified_at: None,
        created_at: None,
        updated_at: None,
    }
}

fn entry_from_record(record: &VfsEntryRecord, path: String) -> Result<VfsEntry, VfsError> {
    Ok(VfsEntry {
        id: record.id.to_string(),
        parent_id: record.parent_id.map(|parent| parent.to_string()),
        name: record.name.clone(),
        path,
        kind: record.kind.clone(),
        asset: asset_from_record(record)?,
        virtual_root: false,
        source_created_at: record.source_created_at.map(|value| value.to_rfc3339()),
        source_modified_at: record.source_modified_at.map(|value| value.to_rfc3339()),
        created_at: Some(record.created_at.to_rfc3339()),
        updated_at: Some(record.updated_at.to_rfc3339()),
    })
}

fn asset_from_record(record: &VfsEntryRecord) -> Result<Option<VfsAssetInfo>, VfsError> {
    let Some(asset_id) = record.asset_id else {
        return Ok(None);
    };
    let Some(content_hash) = record.content_hash.as_ref() else {
        return Err(VfsError::Internal(anyhow::anyhow!(
            "file node {asset_id} has no asset metadata"
        )));
    };
    let hash: [u8; 32] = content_hash.as_slice().try_into().map_err(|_| {
        VfsError::Internal(anyhow::anyhow!(
            "asset {asset_id} has an invalid content hash"
        ))
    })?;
    let size_bytes = record
        .size_bytes
        .and_then(|size| u64::try_from(size).ok())
        .unwrap_or(0);
    Ok(Some(VfsAssetInfo {
        id: asset_id.to_string(),
        content_hash: Hash::from_bytes(hash).to_hex(),
        size_bytes,
        mime_type: record.mime_type.clone(),
        storage_status: record.storage_status.clone().unwrap_or_default(),
        downloaded_at: record.downloaded_at.map(|value| value.to_rfc3339()),
    }))
}

fn tree_entry_from_file(record: &VfsEntryRecord, path: String) -> Result<VfsTreeEntry, VfsError> {
    Ok(VfsTreeEntry {
        path,
        kind: record.kind.clone(),
        depth: 0,
        size_bytes: record.size_bytes.and_then(|size| u64::try_from(size).ok()),
        storage_status: record.storage_status.clone(),
    })
}

fn join_path(base: &str, name: &str) -> String {
    if base == "/" {
        format!("/{name}")
    } else {
        format!("{base}/{name}")
    }
}

#[cfg(test)]
mod tests {
    use super::{count, list, parse_path, stat, tree};
    use crate::db::Database;
    use aiqiezi_proto::{VfsCountParams, VfsListParams, VfsStatParams, VfsTreeParams};
    use sqlx::PgPool;

    #[sqlx::test(migrations = "../../migrations")]
    #[ignore = "requires PostgreSQL; run `make test-db`"]
    async fn lists_stats_trees_and_counts(pool: PgPool) {
        let db = Database::from_pool(pool);
        let folder = db
            .insert_folder(None, "2024", None, None)
            .await
            .unwrap()
            .unwrap();
        let asset = db
            .upsert_asset(&[7_u8; 32], 5, Some("image/jpeg"), &[1_u8; 32])
            .await
            .unwrap()
            .0;
        db.insert_file(Some(folder.id), "photo.jpg", asset.id, None, None)
            .await
            .unwrap()
            .unwrap();

        let root = list(
            &db,
            &VfsListParams {
                path: "/".to_string(),
                limit: None,
                cursor: None,
            },
        )
        .await
        .unwrap();
        assert_eq!(root.entries.len(), 1);
        assert_eq!(root.entries[0].path, "/2024");
        assert_eq!(root.entries[0].kind, "folder");

        let folder_list = list(
            &db,
            &VfsListParams {
                path: "/2024".to_string(),
                limit: None,
                cursor: None,
            },
        )
        .await
        .unwrap();
        assert_eq!(folder_list.entries[0].path, "/2024/photo.jpg");
        let file_asset = folder_list.entries[0].asset.as_ref().unwrap();
        assert_eq!(file_asset.content_hash, "07".repeat(32));
        assert_eq!(file_asset.size_bytes, 5);

        let file = stat(
            &db,
            &VfsStatParams {
                path: "/2024/photo.jpg".to_string(),
            },
        )
        .await
        .unwrap();
        assert_eq!(file.kind, "file");
        assert_eq!(file.asset.unwrap().storage_status, "complete");

        let walk = tree(
            &db,
            &VfsTreeParams {
                path: "/".to_string(),
                max_depth: Some(3),
                dirs_only: false,
                max_nodes: Some(100),
            },
        )
        .await
        .unwrap();
        assert_eq!(walk.entries.len(), 2);
        assert_eq!(walk.entries[1].path, "/2024/photo.jpg");

        let counted = count(
            &db,
            &VfsCountParams {
                path: "/".to_string(),
            },
        )
        .await
        .unwrap();
        assert_eq!(counted.folders, 1);
        assert_eq!(counted.files, 1);
        assert_eq!(counted.total_bytes, 5);
    }

    #[sqlx::test(migrations = "../../migrations")]
    #[ignore = "requires PostgreSQL; run `make test-db`"]
    async fn list_paginates_with_a_name_cursor(pool: PgPool) {
        let db = Database::from_pool(pool);
        let asset = db
            .upsert_asset(&[8_u8; 32], 1, None, &[1_u8; 32])
            .await
            .unwrap()
            .0;
        db.insert_file(None, "a.bin", asset.id, None, None)
            .await
            .unwrap()
            .unwrap();
        db.insert_file(None, "b.bin", asset.id, None, None)
            .await
            .unwrap()
            .unwrap();

        let first = list(
            &db,
            &VfsListParams {
                path: "/".to_string(),
                limit: Some(1),
                cursor: None,
            },
        )
        .await
        .unwrap();
        assert_eq!(first.entries.len(), 1);
        assert_eq!(first.entries[0].name, "a.bin");
        assert_eq!(first.next_cursor.as_deref(), Some("a.bin"));
        assert!(first.truncated);

        let second = list(
            &db,
            &VfsListParams {
                path: "/".to_string(),
                limit: Some(1),
                cursor: first.next_cursor,
            },
        )
        .await
        .unwrap();
        assert_eq!(second.entries[0].name, "b.bin");
        assert!(!second.truncated);

        let dirs = tree(
            &db,
            &VfsTreeParams {
                path: "/".to_string(),
                max_depth: Some(3),
                dirs_only: true,
                max_nodes: Some(100),
            },
        )
        .await
        .unwrap();
        assert!(dirs.entries.is_empty());
    }

    #[test]
    fn parses_root_and_nested_paths() {
        assert_eq!(parse_path("/").unwrap(), ("/".to_string(), Vec::new()));
        assert_eq!(
            parse_path("/2024/trip/").unwrap(),
            (
                "/2024/trip".to_string(),
                vec!["2024".to_string(), "trip".to_string()]
            )
        );
    }

    #[test]
    fn rejects_bad_paths() {
        assert!(parse_path("photo.jpg").is_err());
        assert!(parse_path("/a//b").is_err());
        assert!(parse_path("/a/../b").is_err());
        assert!(parse_path("/a\\b").is_err());
    }
}
