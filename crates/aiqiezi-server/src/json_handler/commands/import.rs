/*
  crates/aiqiezi-server/src/json_handler/commands/import.rs
  Copyright 2026 aiqiezi. All rights reserved.
  Use of this source code is governed by the AGPL-3.0
  license that can be found in the LICENSE file.
*/

use std::str::FromStr;

use aiqiezi_proto::{
    error_codes, ConflictPolicy, ImportAction, ImportKind, ImportParams, ImportResult, Response,
};
use iroh::EndpointId;
use iroh_blobs::Hash;
use serde_json::Value;
use sqlx::types::chrono::{DateTime, Utc};
use tokio::sync::Notify;
use tracing::{info, warn};
use uuid::Uuid;

use crate::db::assets::{AssetRecord, FolderResolution, VfsNodeRecord, STORAGE_STATUS_COMPLETE};
use crate::db::Database;
use crate::json_handler::JsonState;

pub(super) async fn handle(
    state: &JsonState,
    remote_id: EndpointId,
    request_id: Option<String>,
    params: &Value,
) -> Response {
    let params: ImportParams = match serde_json::from_value(params.clone()) {
        Ok(params) => params,
        Err(error) => return invalid(request_id, format!("invalid import parameters: {error}")),
    };

    let Some(db) = state.db.as_ref() else {
        return Response::error(
            request_id,
            error_codes::DATABASE_UNAVAILABLE,
            "database is not available",
        );
    };

    let (parent_components, name) = match split_path(&params.path, params.kind) {
        Ok(parts) => parts,
        Err(message) => return invalid(request_id, message),
    };
    let normalized_path = if parent_components.is_empty() {
        format!("/{name}")
    } else {
        format!("/{}/{}", parent_components.join("/"), name)
    };

    let parent_id = match db.resolve_folder_path(&parent_components).await {
        Ok(FolderResolution::Found(parent)) => parent,
        Ok(FolderResolution::Missing) => {
            let import_result = ImportResult {
                action: ImportAction::ParentMissing,
                executed: false,
                transferred: false,
                path: normalized_path,
                asset_id: None,
                vfs_node_id: None,
                content_hash: None,
                size_bytes: None,
                existing_content_hash: None,
                message: Some("parent folder does not exist".to_string()),
            };
            log_import_result(&import_result);
            return result(request_id, import_result);
        }
        Ok(FolderResolution::NotFolder) => {
            let import_result = ImportResult {
                action: ImportAction::Conflict,
                executed: false,
                transferred: false,
                path: normalized_path,
                asset_id: None,
                vfs_node_id: None,
                content_hash: None,
                size_bytes: None,
                existing_content_hash: None,
                message: Some("a path component is not a folder".to_string()),
            };
            log_import_result(&import_result);
            return result(request_id, import_result);
        }
        Err(error) => return internal(request_id, error),
    };

    let existing = match db.find_vfs_child(parent_id, &name).await {
        Ok(existing) => existing,
        Err(error) => return internal(request_id, error),
    };

    let response = match params.kind {
        ImportKind::Folder => {
            import_folder(
                db,
                parent_id,
                &name,
                normalized_path,
                existing,
                &params,
                request_id,
            )
            .await
        }
        ImportKind::File => {
            import_file(
                db,
                &state.download_notify,
                remote_id,
                parent_id,
                &name,
                normalized_path,
                existing,
                &params,
                request_id,
            )
            .await
        }
    };
    log_import_response(&response);
    response
}

fn log_import_response(response: &Response) {
    let Some(data) = response.data.as_ref() else {
        return;
    };
    if let Ok(result) = serde_json::from_value::<ImportResult>(data.clone()) {
        log_import_result(&result);
    }
}

fn log_import_result(result: &ImportResult) {
    let action = import_action_name(result.action);
    let detail = result.message.as_deref().unwrap_or("");
    match result.action {
        ImportAction::Conflict | ImportAction::ParentMissing => {
            warn!(
                action,
                path = %result.path,
                hash = ?result.content_hash,
                existing_hash = ?result.existing_content_hash,
                executed = result.executed,
                size_bytes = ?result.size_bytes,
                detail,
                "import result"
            );
        }
        _ => {
            info!(
                action,
                path = %result.path,
                hash = ?result.content_hash,
                existing_hash = ?result.existing_content_hash,
                executed = result.executed,
                size_bytes = ?result.size_bytes,
                detail,
                "import result"
            );
        }
    }
}

fn import_action_name(action: ImportAction) -> &'static str {
    match action {
        ImportAction::Skip => "skip",
        ImportAction::Register => "register",
        ImportAction::Upload => "upload",
        ImportAction::Queued => "queued",
        ImportAction::Create => "create",
        ImportAction::Conflict => "conflict",
        ImportAction::ParentMissing => "parent_missing",
    }
}

async fn import_folder(
    db: &Database,
    parent_id: Option<Uuid>,
    name: &str,
    path: String,
    existing: Option<VfsNodeRecord>,
    params: &ImportParams,
    request_id: Option<String>,
) -> Response {
    if let Some(node) = existing {
        return if node.kind == "folder" {
            result(
                request_id,
                ImportResult {
                    action: ImportAction::Skip,
                    executed: false,
                    transferred: false,
                    path,
                    asset_id: None,
                    vfs_node_id: Some(node.id.to_string()),
                    content_hash: None,
                    size_bytes: None,
                    existing_content_hash: None,
                    message: None,
                },
            )
        } else {
            folder_conflict(request_id, path, &node)
        };
    }

    if params.check_only {
        return result(
            request_id,
            ImportResult {
                action: ImportAction::Create,
                executed: false,
                transferred: false,
                path,
                asset_id: None,
                vfs_node_id: None,
                content_hash: None,
                size_bytes: None,
                existing_content_hash: None,
                message: None,
            },
        );
    }

    match db.insert_folder(parent_id, name).await {
        Ok(Some(node)) => result(
            request_id,
            ImportResult {
                action: ImportAction::Create,
                executed: true,
                transferred: false,
                path,
                asset_id: None,
                vfs_node_id: Some(node.id.to_string()),
                content_hash: None,
                size_bytes: None,
                existing_content_hash: None,
                message: None,
            },
        ),
        Ok(None) => match db.find_vfs_child(parent_id, name).await {
            Ok(Some(node)) if node.kind == "folder" => result(
                request_id,
                ImportResult {
                    action: ImportAction::Skip,
                    executed: false,
                    transferred: false,
                    path,
                    asset_id: None,
                    vfs_node_id: Some(node.id.to_string()),
                    content_hash: None,
                    size_bytes: None,
                    existing_content_hash: None,
                    message: Some("folder was created concurrently".to_string()),
                },
            ),
            Ok(Some(node)) => folder_conflict(request_id, path, &node),
            Ok(None) => internal_message(request_id, "folder disappeared after conflict"),
            Err(error) => internal(request_id, error),
        },
        Err(error) => internal(request_id, error),
    }
}

#[allow(clippy::too_many_arguments)]
async fn import_file(
    db: &Database,
    download_notify: &Notify,
    remote_id: EndpointId,
    parent_id: Option<Uuid>,
    name: &str,
    path: String,
    existing: Option<VfsNodeRecord>,
    params: &ImportParams,
    request_id: Option<String>,
) -> Response {
    let hash = match params
        .content_hash
        .as_deref()
        .ok_or_else(|| "file import requires content_hash".to_string())
        .and_then(|value| Hash::from_str(value).map_err(|_| "invalid content_hash".to_string()))
    {
        Ok(hash) => hash,
        Err(message) => return invalid(request_id, message),
    };
    let size = match params
        .size_bytes
        .ok_or_else(|| "file import requires size_bytes".to_string())
    {
        Ok(size) => size,
        Err(message) => return invalid(request_id, message),
    };
    let size_i64 = match i64::try_from(size) {
        Ok(size) => size,
        Err(_) => return invalid(request_id, "size_bytes is too large"),
    };
    let mime_type = match validated_mime(params.mime_type.as_deref()) {
        Ok(mime) => mime,
        Err(message) => return invalid(request_id, message),
    };
    let source_created_at = timestamp_ms(params.source_created_at_ms);
    let source_modified_at = timestamp_ms(params.source_modified_at_ms);
    let captured_at = timestamp_ms(params.captured_at_ms);
    let captured_at_source = match params.captured_at_source.as_deref() {
        None => None,
        Some("exif" | "video" | "unknown") => params.captured_at_source.clone(),
        Some(_) => {
            return invalid(
                request_id,
                "captured_at_source must be exif, video, or unknown",
            )
        }
    };
    let captured_at_offset_minutes = params.captured_at_offset_minutes;
    if let Some(offset) = captured_at_offset_minutes {
        if !(-840..=840).contains(&offset) {
            return invalid(request_id, "captured_at_offset_minutes is out of range");
        }
    }
    let hash_bytes = hash.as_bytes();

    if let Some(node) = existing {
        if node.kind != "file" {
            return folder_conflict(request_id, path, &node);
        }
        let Some(asset_id) = node.asset_id else {
            return internal_message(request_id, "file node has no asset");
        };
        let asset = match db.find_asset_by_id(asset_id).await {
            Ok(Some(asset)) => asset,
            Ok(None) => {
                return internal_message(request_id, "file node references a missing asset")
            }
            Err(error) => return internal(request_id, error),
        };
        if asset.content_hash.as_slice() != hash_bytes || asset.size_bytes != size_i64 {
            return handle_file_conflict(
                db,
                download_notify,
                remote_id,
                parent_id,
                name,
                path,
                &node,
                &asset,
                &hash,
                size,
                params,
                request_id,
            )
            .await;
        }

        if asset.storage_status == STORAGE_STATUS_COMPLETE {
            if !params.check_only {
                if let Err(error) = db
                    .update_asset_times(
                        hash_bytes,
                        captured_at,
                        captured_at_source.as_deref(),
                        captured_at_offset_minutes,
                        source_created_at,
                        source_modified_at,
                    )
                    .await
                {
                    return internal(request_id, error);
                }
            }
            return result(
                request_id,
                ImportResult {
                    action: ImportAction::Skip,
                    executed: false,
                    transferred: false,
                    path,
                    asset_id: Some(asset.id.to_string()),
                    vfs_node_id: Some(node.id.to_string()),
                    content_hash: Some(hash.to_hex()),
                    size_bytes: Some(size),
                    existing_content_hash: Some(hash.to_hex()),
                    message: None,
                },
            );
        }

        if params.check_only {
            return queued_result(
                request_id,
                path,
                &hash,
                size,
                Some(&asset),
                Some(&node),
                false,
            );
        }

        let asset = match db
            .queue_asset(hash_bytes, size_i64, mime_type, remote_id.as_bytes())
            .await
        {
            Ok((asset, _)) => asset,
            Err(error) => return conflict(request_id, path, error.to_string()),
        };

        if let Err(error) = db
            .update_asset_times(
                hash_bytes,
                captured_at,
                captured_at_source.as_deref(),
                captured_at_offset_minutes,
                source_created_at,
                source_modified_at,
            )
            .await
        {
            return internal(request_id, error);
        }

        if asset.storage_status == STORAGE_STATUS_COMPLETE {
            return result(
                request_id,
                ImportResult {
                    action: ImportAction::Skip,
                    executed: false,
                    transferred: false,
                    path,
                    asset_id: Some(asset.id.to_string()),
                    vfs_node_id: Some(node.id.to_string()),
                    content_hash: Some(hash.to_hex()),
                    size_bytes: Some(size),
                    existing_content_hash: Some(hash.to_hex()),
                    message: Some("content completed while queueing".to_string()),
                },
            );
        }

        download_notify.notify_one();
        return queued_result(
            request_id,
            path,
            &hash,
            size,
            Some(&asset),
            Some(&node),
            true,
        );
    }

    let asset = match db.find_asset_by_hash(hash_bytes).await {
        Ok(asset) => asset,
        Err(error) => return internal(request_id, error),
    };
    if let Some(asset) = asset.as_ref() {
        if asset.size_bytes != size_i64 {
            return invalid(
                request_id,
                format!(
                    "size_bytes does not match the existing asset: expected {}, got {size}",
                    asset.size_bytes
                ),
            );
        }
    }

    let complete = asset
        .as_ref()
        .is_some_and(|asset| asset.storage_status == STORAGE_STATUS_COMPLETE);
    if params.check_only {
        return result(
            request_id,
            ImportResult {
                action: if complete {
                    ImportAction::Register
                } else {
                    ImportAction::Queued
                },
                executed: false,
                transferred: false,
                path,
                asset_id: asset.as_ref().map(|asset| asset.id.to_string()),
                vfs_node_id: None,
                content_hash: Some(hash.to_hex()),
                size_bytes: Some(size),
                existing_content_hash: asset.as_ref().map(|_| hash.to_hex()),
                message: Some(if complete {
                    "content is already complete; register the path".to_string()
                } else {
                    "content will be queued for background download".to_string()
                }),
            },
        );
    }

    if complete {
        let asset = asset.expect("complete asset");
        if let Err(error) = db
            .update_asset_times(
                hash_bytes,
                captured_at,
                captured_at_source.as_deref(),
                captured_at_offset_minutes,
                source_created_at,
                source_modified_at,
            )
            .await
        {
            return internal(request_id, error);
        }
        return insert_file_result(
            db,
            parent_id,
            name,
            path,
            asset,
            ImportAction::Register,
            false,
            request_id,
        )
        .await;
    }

    let asset = match db
        .queue_asset(hash_bytes, size_i64, mime_type, remote_id.as_bytes())
        .await
    {
        Ok((asset, _)) => asset,
        Err(error) => return conflict(request_id, path, error.to_string()),
    };

    if let Err(error) = db
        .update_asset_times(
            hash_bytes,
            captured_at,
            captured_at_source.as_deref(),
            captured_at_offset_minutes,
            source_created_at,
            source_modified_at,
        )
        .await
    {
        return internal(request_id, error);
    }

    let action = if asset.storage_status == STORAGE_STATUS_COMPLETE {
        ImportAction::Register
    } else {
        download_notify.notify_one();
        ImportAction::Queued
    };
    insert_file_result(db, parent_id, name, path, asset, action, false, request_id).await
}

#[allow(clippy::too_many_arguments)]
async fn handle_file_conflict(
    db: &Database,
    download_notify: &Notify,
    remote_id: EndpointId,
    parent_id: Option<Uuid>,
    name: &str,
    path: String,
    node: &VfsNodeRecord,
    asset: &AssetRecord,
    attempted_hash: &Hash,
    size: u64,
    params: &ImportParams,
    request_id: Option<String>,
) -> Response {
    match params.conflict_policy {
        ConflictPolicy::Skip => result(
            request_id,
            ImportResult {
                action: ImportAction::Skip,
                executed: false,
                transferred: false,
                path,
                asset_id: Some(asset.id.to_string()),
                vfs_node_id: Some(node.id.to_string()),
                content_hash: Some(attempted_hash.to_hex()),
                size_bytes: Some(size),
                existing_content_hash: Some(hash_hex(&asset.content_hash)),
                message: Some("kept existing content because of conflict policy".to_string()),
            },
        ),
        ConflictPolicy::Rename if params.check_only => conflict_with_asset(
            request_id,
            path,
            node,
            asset,
            attempted_hash,
            "path conflict; run without --check and use --on-conflict rename",
        ),
        ConflictPolicy::Rename => {
            rename_conflicting_file(
                db,
                download_notify,
                remote_id,
                parent_id,
                name,
                &path,
                asset,
                attempted_hash,
                size,
                params,
                request_id,
            )
            .await
        }
        ConflictPolicy::Error => conflict_with_asset(
            request_id,
            path,
            node,
            asset,
            attempted_hash,
            "path already contains different content",
        ),
    }
}

#[allow(clippy::too_many_arguments)]
async fn rename_conflicting_file(
    db: &Database,
    download_notify: &Notify,
    remote_id: EndpointId,
    parent_id: Option<Uuid>,
    name: &str,
    original_path: &str,
    existing_asset: &AssetRecord,
    attempted_hash: &Hash,
    size: u64,
    params: &ImportParams,
    request_id: Option<String>,
) -> Response {
    for index in 1..=1000 {
        let candidate = renamed_name(name, index);
        let candidate_path = renamed_path(original_path, &candidate);
        let response = Box::pin(import_file(
            db,
            download_notify,
            remote_id,
            parent_id,
            &candidate,
            candidate_path,
            None,
            params,
            request_id.clone(),
        ))
        .await;
        if !response.ok {
            return response;
        }
        let Some(mut import_result) = response_result(&response) else {
            return response;
        };
        if import_result.action == ImportAction::Conflict {
            continue;
        }
        import_result.existing_content_hash = Some(hash_hex(&existing_asset.content_hash));
        import_result.message = Some(format!("renamed from {original_path}"));
        return result(request_id, import_result);
    }

    result(
        request_id,
        ImportResult {
            action: ImportAction::Conflict,
            executed: false,
            transferred: false,
            path: original_path.to_string(),
            asset_id: Some(existing_asset.id.to_string()),
            vfs_node_id: None,
            content_hash: Some(attempted_hash.to_hex()),
            size_bytes: Some(size),
            existing_content_hash: Some(hash_hex(&existing_asset.content_hash)),
            message: Some("could not find a free renamed path".to_string()),
        },
    )
}

fn renamed_name(name: &str, index: u32) -> String {
    match name.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() && !extension.is_empty() => {
            format!("{stem} ({index}).{extension}")
        }
        _ => format!("{name} ({index})"),
    }
}

fn renamed_path(original_path: &str, candidate: &str) -> String {
    match original_path.rsplit_once('/') {
        Some((parent, _)) if !parent.is_empty() => format!("{parent}/{candidate}"),
        _ => format!("/{candidate}"),
    }
}

fn response_result(response: &Response) -> Option<ImportResult> {
    response
        .data
        .as_ref()
        .and_then(|data| serde_json::from_value(data.clone()).ok())
}

fn queued_result(
    request_id: Option<String>,
    path: String,
    hash: &Hash,
    size: u64,
    asset: Option<&AssetRecord>,
    node: Option<&VfsNodeRecord>,
    executed: bool,
) -> Response {
    result(
        request_id,
        ImportResult {
            action: ImportAction::Queued,
            executed,
            transferred: false,
            path,
            asset_id: asset.map(|asset| asset.id.to_string()),
            vfs_node_id: node.map(|node| node.id.to_string()),
            content_hash: Some(hash.to_hex()),
            size_bytes: Some(size),
            existing_content_hash: asset.map(|_| hash.to_hex()),
            message: Some("content is queued for background download".to_string()),
        },
    )
}

#[allow(clippy::too_many_arguments)]
async fn insert_file_result(
    db: &Database,
    parent_id: Option<Uuid>,
    name: &str,
    path: String,
    asset: AssetRecord,
    action: ImportAction,
    transferred: bool,
    request_id: Option<String>,
) -> Response {
    match db.insert_file(parent_id, name, asset.id).await {
        Ok(Some(node)) => result(
            request_id,
            ImportResult {
                action,
                executed: true,
                transferred,
                path,
                asset_id: Some(asset.id.to_string()),
                vfs_node_id: Some(node.id.to_string()),
                content_hash: Some(hash_hex(&asset.content_hash)),
                size_bytes: u64::try_from(asset.size_bytes).ok(),
                existing_content_hash: Some(hash_hex(&asset.content_hash)),
                message: None,
            },
        ),
        Ok(None) => match db.find_vfs_child(parent_id, name).await {
            Ok(Some(node)) if node.kind == "file" && node.asset_id == Some(asset.id) => {
                let queued = action == ImportAction::Queued;
                result(
                    request_id,
                    ImportResult {
                        action: if queued {
                            ImportAction::Queued
                        } else {
                            ImportAction::Skip
                        },
                        executed: false,
                        transferred,
                        path,
                        asset_id: Some(asset.id.to_string()),
                        vfs_node_id: Some(node.id.to_string()),
                        content_hash: Some(hash_hex(&asset.content_hash)),
                        size_bytes: u64::try_from(asset.size_bytes).ok(),
                        existing_content_hash: Some(hash_hex(&asset.content_hash)),
                        message: Some(if queued {
                            "path was created concurrently and content is queued".to_string()
                        } else {
                            "path was created concurrently".to_string()
                        }),
                    },
                )
            }
            Ok(Some(node)) => folder_conflict(request_id, path, &node),
            Ok(None) => internal_message(request_id, "file path disappeared after conflict"),
            Err(error) => internal(request_id, error),
        },
        Err(error) => internal(request_id, error),
    }
}

fn split_path(path: &str, kind: ImportKind) -> Result<(Vec<String>, String), String> {
    if !path.starts_with('/') {
        return Err("path must start with /".to_string());
    }
    let trimmed = path.trim_end_matches('/');
    if trimmed.is_empty() {
        return Err("the VFS root cannot be imported".to_string());
    }
    let mut components = Vec::new();
    for component in trimmed.split('/').skip(1) {
        validate_component(component)?;
        components.push(component.to_string());
    }
    if components.is_empty() {
        return Err("path has no components".to_string());
    }
    let name = components.pop().expect("non-empty components");
    if kind == ImportKind::Folder && name.is_empty() {
        return Err("folder name is empty".to_string());
    }
    Ok((components, name))
}

fn validate_component(component: &str) -> Result<(), String> {
    if component.is_empty() {
        return Err("path contains an empty component".to_string());
    }
    if component == "." || component == ".." {
        return Err("path contains . or ..".to_string());
    }
    if component.contains('/') || component.contains('\\') {
        return Err("path component contains a separator".to_string());
    }
    if component.chars().any(|c| c.is_control()) {
        return Err("path component contains a control character".to_string());
    }
    if component.len() > 255 {
        return Err("path component is longer than 255 bytes".to_string());
    }
    Ok(())
}

fn validated_mime(mime: Option<&str>) -> Result<Option<&str>, String> {
    let Some(mime) = mime.map(str::trim).filter(|mime| !mime.is_empty()) else {
        return Ok(None);
    };
    if mime.len() > 255 {
        return Err("mime_type is longer than 255 bytes".to_string());
    }
    if mime.chars().any(|c| c.is_control()) {
        return Err("mime_type contains a control character".to_string());
    }
    Ok(Some(mime))
}

fn timestamp_ms(value: Option<i64>) -> Option<DateTime<Utc>> {
    value.and_then(DateTime::<Utc>::from_timestamp_millis)
}

fn hash_hex(bytes: &[u8]) -> String {
    let array: [u8; 32] = bytes
        .try_into()
        .expect("database hash columns are constrained to 32 bytes");
    Hash::from_bytes(array).to_hex()
}

fn folder_conflict(request_id: Option<String>, path: String, node: &VfsNodeRecord) -> Response {
    result(
        request_id,
        ImportResult {
            action: ImportAction::Conflict,
            executed: false,
            transferred: false,
            path,
            asset_id: None,
            vfs_node_id: Some(node.id.to_string()),
            content_hash: None,
            size_bytes: None,
            existing_content_hash: None,
            message: Some(format!("path exists as a {}", node.kind)),
        },
    )
}

fn conflict_with_asset(
    request_id: Option<String>,
    path: String,
    node: &VfsNodeRecord,
    asset: &AssetRecord,
    attempted_hash: &Hash,
    message: &str,
) -> Response {
    result(
        request_id,
        ImportResult {
            action: ImportAction::Conflict,
            executed: false,
            transferred: false,
            path,
            asset_id: Some(asset.id.to_string()),
            vfs_node_id: Some(node.id.to_string()),
            content_hash: Some(attempted_hash.to_hex()),
            size_bytes: None,
            existing_content_hash: Some(hash_hex(&asset.content_hash)),
            message: Some(message.to_string()),
        },
    )
}

fn conflict(request_id: Option<String>, path: String, message: String) -> Response {
    result(
        request_id,
        ImportResult {
            action: ImportAction::Conflict,
            executed: false,
            transferred: false,
            path,
            asset_id: None,
            vfs_node_id: None,
            content_hash: None,
            size_bytes: None,
            existing_content_hash: None,
            message: Some(message),
        },
    )
}

fn result(request_id: Option<String>, result: ImportResult) -> Response {
    match serde_json::to_value(result) {
        Ok(data) => Response::success(request_id, data),
        Err(error) => internal_message(request_id, format!("encode import result: {error}")),
    }
}

fn invalid(request_id: Option<String>, message: impl Into<String>) -> Response {
    Response::error(request_id, error_codes::INVALID_REQUEST, message)
}

fn internal(request_id: Option<String>, error: anyhow::Error) -> Response {
    tracing::warn!("import failed: {error:#}");
    Response::error(
        request_id,
        error_codes::INTERNAL,
        format!("import failed: {error:#}"),
    )
}

fn internal_message(request_id: Option<String>, message: impl Into<String>) -> Response {
    let message = message.into();
    tracing::warn!("import failed: {message}");
    Response::error(request_id, error_codes::INTERNAL, message)
}

#[cfg(test)]
mod tests {
    use super::handle;
    use crate::db::assets::{STORAGE_STATUS_MISSING, STORAGE_STATUS_PENDING};
    use crate::db::Database;
    use crate::json_handler::JsonState;
    use crate::media::MediaStore;
    use aiqiezi_proto::{
        error_codes, ConflictPolicy, ImportAction, ImportKind, ImportParams, ImportResult,
    };
    use iroh::SecretKey;
    use iroh_blobs::Hash;
    use serde_json::Value;
    use sqlx::PgPool;
    use std::time::Instant;

    async fn state(pool: PgPool) -> (JsonState, Database, tempfile::TempDir) {
        let media_dir = tempfile::tempdir().unwrap();
        let media = MediaStore::load(media_dir.path()).await.unwrap();
        let db = Database::from_pool(pool);
        let state = JsonState {
            endpoint_id: SecretKey::generate().public(),
            started: Instant::now(),
            db: Some(db.clone()),
            media: Some(media),
            endpoint: None,
            download_notify: std::sync::Arc::new(tokio::sync::Notify::new()),
        };
        (state, db, media_dir)
    }

    fn file_params(hash: &Hash, size: u64, path: &str, check: bool) -> Value {
        file_params_with_policy(hash, size, path, check, ConflictPolicy::Error)
    }

    fn file_params_with_policy(
        hash: &Hash,
        size: u64,
        path: &str,
        check: bool,
        conflict_policy: ConflictPolicy,
    ) -> Value {
        serde_json::to_value(ImportParams {
            kind: ImportKind::File,
            path: path.to_string(),
            content_hash: Some(hash.to_hex()),
            size_bytes: Some(size),
            mime_type: Some("text/plain".to_string()),
            source_created_at_ms: None,
            source_modified_at_ms: None,
            captured_at_ms: None,
            captured_at_source: None,
            captured_at_offset_minutes: None,
            check_only: check,
            conflict_policy,
        })
        .unwrap()
    }

    fn folder_params(path: &str, check: bool) -> Value {
        serde_json::to_value(ImportParams {
            kind: ImportKind::Folder,
            path: path.to_string(),
            content_hash: None,
            size_bytes: None,
            mime_type: None,
            source_created_at_ms: None,
            source_modified_at_ms: None,
            captured_at_ms: None,
            captured_at_source: None,
            captured_at_offset_minutes: None,
            check_only: check,
            conflict_policy: aiqiezi_proto::ConflictPolicy::Error,
        })
        .unwrap()
    }

    fn owner() -> iroh::EndpointId {
        SecretKey::generate().public()
    }

    fn result(response: aiqiezi_proto::Response) -> ImportResult {
        assert!(response.ok, "{:?}", response.error);
        serde_json::from_value(response.data.unwrap()).unwrap()
    }

    #[sqlx::test(migrations = "../../migrations")]
    #[ignore = "requires PostgreSQL; run `make test-db`"]
    async fn registers_existing_blob_then_skips(pool: PgPool) {
        let (state, db, _dir) = state(pool).await;
        let media = state.media.as_ref().unwrap();
        let tag = media.store().blobs().add_slice(b"hello").await.unwrap();
        let remote = owner();
        db.upsert_asset(
            tag.hash.as_bytes(),
            5,
            Some("text/plain"),
            remote.as_bytes(),
        )
        .await
        .unwrap();
        let params = file_params(&tag.hash, 5, "/photo.txt", false);

        let first = result(handle(&state, remote, Some("1".to_string()), &params).await);
        assert_eq!(first.action, ImportAction::Register);
        assert!(first.executed);
        assert!(!first.transferred);
        assert!(first.asset_id.is_some());
        assert!(first.vfs_node_id.is_some());

        let node = db.find_vfs_child(None, "photo.txt").await.unwrap().unwrap();
        assert_eq!(node.kind, "file");

        let second = result(handle(&state, remote, Some("2".to_string()), &params).await);
        assert_eq!(second.action, ImportAction::Skip);
        assert!(!second.executed);
    }

    #[sqlx::test(migrations = "../../migrations")]
    #[ignore = "requires PostgreSQL; run `make test-db`"]
    async fn check_only_does_not_write(pool: PgPool) {
        let (state, db, _dir) = state(pool).await;
        let media = state.media.as_ref().unwrap();
        let tag = media.store().blobs().add_slice(b"hello").await.unwrap();
        let params = file_params(&tag.hash, 5, "/photo.txt", true);

        let checked = result(handle(&state, owner(), Some("1".to_string()), &params).await);
        assert_eq!(checked.action, ImportAction::Queued);
        assert!(!checked.executed);
        assert!(db
            .find_vfs_child(None, "photo.txt")
            .await
            .unwrap()
            .is_none());
        assert!(db
            .find_asset_by_hash(tag.hash.as_bytes())
            .await
            .unwrap()
            .is_none());
    }

    #[sqlx::test(migrations = "../../migrations")]
    #[ignore = "requires PostgreSQL; run `make test-db`"]
    async fn reports_queued_when_blob_is_absent(pool: PgPool) {
        let (state, _db, _dir) = state(pool).await;
        let hash = Hash::new(b"not on the server");
        let params = file_params(&hash, 18, "/photo.txt", true);

        let checked = result(handle(&state, owner(), Some("1".to_string()), &params).await);
        assert_eq!(checked.action, ImportAction::Queued);
        assert!(!checked.executed);
    }

    #[sqlx::test(migrations = "../../migrations")]
    #[ignore = "requires PostgreSQL; run `make test-db`"]
    async fn import_queues_missing_content_and_registers_the_path(pool: PgPool) {
        let (state, db, _dir) = state(pool).await;
        let hash = Hash::new(b"queued content");
        let params = file_params(&hash, 14, "/photo.txt", false);

        let queued = result(handle(&state, owner(), Some("1".to_string()), &params).await);
        assert_eq!(queued.action, ImportAction::Queued);
        assert!(queued.executed);

        let asset = db
            .find_asset_by_hash(hash.as_bytes())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(asset.storage_status, STORAGE_STATUS_PENDING);
        assert_eq!(asset.download_attempts, 0);
        assert!(asset.next_attempt_at.is_some());
        assert!(asset.downloaded_at.is_none());

        let node = db.find_vfs_child(None, "photo.txt").await.unwrap().unwrap();
        assert_eq!(node.kind, "file");
        assert_eq!(node.asset_id, Some(asset.id));

        let checked = result(
            handle(
                &state,
                owner(),
                Some("2".to_string()),
                &file_params(&hash, 14, "/photo.txt", true),
            )
            .await,
        );
        assert_eq!(checked.action, ImportAction::Queued);
        assert!(!checked.executed);
    }

    #[sqlx::test(migrations = "../../migrations")]
    #[ignore = "requires PostgreSQL; run `make test-db`"]
    async fn conflicts_on_different_content_at_the_same_path(pool: PgPool) {
        let (state, db, _dir) = state(pool).await;
        let remote = owner();
        let first_hash = Hash::new(b"first");
        let second_hash = Hash::new(b"second");
        let (asset, _) = db
            .upsert_asset(
                first_hash.as_bytes(),
                5,
                Some("text/plain"),
                remote.as_bytes(),
            )
            .await
            .unwrap();
        db.insert_file(None, "photo.txt", asset.id)
            .await
            .unwrap()
            .unwrap();

        let conflict = result(
            handle(
                &state,
                remote,
                Some("2".to_string()),
                &file_params(&second_hash, 6, "/photo.txt", true),
            )
            .await,
        );
        assert_eq!(conflict.action, ImportAction::Conflict);
        assert_eq!(
            conflict.content_hash.as_deref(),
            Some(second_hash.to_hex().as_str())
        );
        assert_eq!(
            conflict.existing_content_hash.as_deref(),
            Some(first_hash.to_hex().as_str())
        );
    }

    #[sqlx::test(migrations = "../../migrations")]
    #[ignore = "requires PostgreSQL; run `make test-db`"]
    async fn renames_a_conflicting_file(pool: PgPool) {
        let (state, db, _dir) = state(pool).await;
        let remote = owner();
        let first_hash = Hash::new(b"first");
        let second_hash = Hash::new(b"second");
        let (asset, _) = db
            .upsert_asset(
                first_hash.as_bytes(),
                5,
                Some("text/plain"),
                remote.as_bytes(),
            )
            .await
            .unwrap();
        db.insert_file(None, "photo.txt", asset.id)
            .await
            .unwrap()
            .unwrap();

        let renamed = result(
            handle(
                &state,
                remote,
                Some("2".to_string()),
                &file_params_with_policy(
                    &second_hash,
                    6,
                    "/photo.txt",
                    false,
                    ConflictPolicy::Rename,
                ),
            )
            .await,
        );
        assert_eq!(renamed.action, ImportAction::Queued);
        assert_eq!(renamed.path, "/photo (1).txt");
        assert_eq!(
            renamed.content_hash.as_deref(),
            Some(second_hash.to_hex().as_str())
        );
        assert_eq!(
            renamed.existing_content_hash.as_deref(),
            Some(first_hash.to_hex().as_str())
        );
        assert_eq!(renamed.message.as_deref(), Some("renamed from /photo.txt"));

        let old = db.find_vfs_child(None, "photo.txt").await.unwrap().unwrap();
        assert_eq!(old.asset_id, Some(asset.id));
        let new = db
            .find_vfs_child(None, "photo (1).txt")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(new.kind, "file");
    }

    #[sqlx::test(migrations = "../../migrations")]
    #[ignore = "requires PostgreSQL; run `make test-db`"]
    async fn skips_a_conflicting_file_when_requested(pool: PgPool) {
        let (state, db, _dir) = state(pool).await;
        let remote = owner();
        let first_hash = Hash::new(b"first");
        let second_hash = Hash::new(b"second");
        let (asset, _) = db
            .upsert_asset(
                first_hash.as_bytes(),
                5,
                Some("text/plain"),
                remote.as_bytes(),
            )
            .await
            .unwrap();
        db.insert_file(None, "photo.txt", asset.id)
            .await
            .unwrap()
            .unwrap();

        let skipped = result(
            handle(
                &state,
                remote,
                Some("2".to_string()),
                &file_params_with_policy(
                    &second_hash,
                    6,
                    "/photo.txt",
                    false,
                    ConflictPolicy::Skip,
                ),
            )
            .await,
        );
        assert_eq!(skipped.action, ImportAction::Skip);
        assert_eq!(skipped.path, "/photo.txt");
        assert_eq!(
            skipped.existing_content_hash.as_deref(),
            Some(first_hash.to_hex().as_str())
        );
        assert!(db
            .find_vfs_child(None, "photo (1).txt")
            .await
            .unwrap()
            .is_none());
    }

    #[sqlx::test(migrations = "../../migrations")]
    #[ignore = "requires PostgreSQL; run `make test-db`"]
    async fn folder_create_skip_and_conflict(pool: PgPool) {
        let (state, _db, _dir) = state(pool).await;
        let remote = owner();

        let created = result(
            handle(
                &state,
                remote,
                Some("1".to_string()),
                &folder_params("/2024", false),
            )
            .await,
        );
        assert_eq!(created.action, ImportAction::Create);
        assert!(created.executed);

        let skipped = result(
            handle(
                &state,
                remote,
                Some("2".to_string()),
                &folder_params("/2024", false),
            )
            .await,
        );
        assert_eq!(skipped.action, ImportAction::Skip);

        let conflict = result(
            handle(
                &state,
                remote,
                Some("3".to_string()),
                &file_params(&Hash::new(b"x"), 1, "/2024", true),
            )
            .await,
        );
        assert_eq!(conflict.action, ImportAction::Conflict);
    }

    #[sqlx::test(migrations = "../../migrations")]
    #[ignore = "requires PostgreSQL; run `make test-db`"]
    async fn reports_missing_parent(pool: PgPool) {
        let (state, _db, _dir) = state(pool).await;
        let hash = Hash::new(b"content");
        let response = handle(
            &state,
            owner(),
            Some("1".to_string()),
            &file_params(&hash, 7, "/missing/photo.txt", true),
        )
        .await;
        let result = result(response);
        assert_eq!(result.action, ImportAction::ParentMissing);
        assert!(!result.executed);
    }

    #[sqlx::test(migrations = "../../migrations")]
    #[ignore = "requires PostgreSQL; run `make test-db`"]
    async fn size_mismatch_is_invalid(pool: PgPool) {
        let (state, db, _dir) = state(pool).await;
        let remote = owner();
        let hash = Hash::new(b"hello");
        db.upsert_asset(hash.as_bytes(), 5, Some("text/plain"), remote.as_bytes())
            .await
            .unwrap();

        let response = handle(
            &state,
            remote,
            Some("1".to_string()),
            &file_params(&hash, 6, "/photo.txt", false),
        )
        .await;
        assert!(!response.ok);
        assert_eq!(response.error.unwrap().code, error_codes::INVALID_REQUEST);
    }

    #[sqlx::test(migrations = "../../migrations")]
    #[ignore = "requires PostgreSQL; run `make test-db`"]
    async fn complete_status_skips_without_media_access(pool: PgPool) {
        let (state, db, _dir) = state(pool).await;
        let remote = owner();
        let hash = Hash::new(b"hello");
        let (asset, _) = db
            .upsert_asset(hash.as_bytes(), 5, Some("text/plain"), remote.as_bytes())
            .await
            .unwrap();
        db.insert_file(None, "photo.txt", asset.id)
            .await
            .unwrap()
            .unwrap();

        state.media.as_ref().unwrap().shutdown().await;
        let skipped = result(
            handle(
                &state,
                remote,
                Some("1".to_string()),
                &file_params(&hash, 5, "/photo.txt", false),
            )
            .await,
        );
        assert_eq!(skipped.action, ImportAction::Skip);
        assert!(!skipped.executed);
    }

    #[sqlx::test(migrations = "../../migrations")]
    #[ignore = "requires PostgreSQL; run `make test-db`"]
    async fn missing_status_queues_download(pool: PgPool) {
        let (state, db, _dir) = state(pool).await;
        let remote = owner();
        let hash = Hash::new(b"hello");
        let (asset, _) = db
            .upsert_asset(hash.as_bytes(), 5, Some("text/plain"), remote.as_bytes())
            .await
            .unwrap();
        db.insert_file(None, "photo.txt", asset.id)
            .await
            .unwrap()
            .unwrap();
        db.set_asset_storage_status(asset.id, STORAGE_STATUS_MISSING)
            .await
            .unwrap();

        let checked = result(
            handle(
                &state,
                remote,
                Some("1".to_string()),
                &file_params(&hash, 5, "/photo.txt", true),
            )
            .await,
        );
        assert_eq!(checked.action, ImportAction::Queued);
        assert!(!checked.executed);
    }

    #[test]
    fn splits_root_file() {
        let (parent, name) = super::split_path("/photo.jpg", ImportKind::File).unwrap();
        assert!(parent.is_empty());
        assert_eq!(name, "photo.jpg");
    }

    #[test]
    fn splits_nested_folder() {
        let (parent, name) = super::split_path("/2024/trip/", ImportKind::Folder).unwrap();
        assert_eq!(parent, vec!["2024".to_string()]);
        assert_eq!(name, "trip");
    }

    #[test]
    fn rejects_bad_paths() {
        assert!(super::split_path("photo.jpg", ImportKind::File).is_err());
        assert!(super::split_path("/", ImportKind::Folder).is_err());
        assert!(super::split_path("/a//b", ImportKind::File).is_err());
        assert!(super::split_path("/a/../b", ImportKind::File).is_err());
        assert!(super::split_path("/a/./b", ImportKind::File).is_err());
        assert!(super::split_path("/a\\b", ImportKind::File).is_err());
    }

    #[test]
    fn component_validation() {
        assert!(super::validate_component("photo.jpg").is_ok());
        assert!(super::validate_component("").is_err());
        assert!(super::validate_component(".").is_err());
        assert!(super::validate_component("..").is_err());
        assert!(super::validate_component("a/b").is_err());
        assert!(super::validate_component("a\nb").is_err());
        assert!(super::validate_component(&"a".repeat(256)).is_err());
    }
}
