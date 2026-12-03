/*
  crates/aiqiezi-server/src/local_control/commands/media_list.rs
  Copyright 2026 aiqiezi. All rights reserved.
  Use of this source code is governed by the AGPL-3.0
  license that can be found in the LICENSE file.
*/

use aiqiezi_proto::{error_codes, Response};
use serde_json::Value;

use crate::diagnostics::{self, MediaListReport};
use crate::local_control::LocalState;

const DEFAULT_LIMIT: usize = 50;

pub(super) async fn handle(
    state: &LocalState,
    request_id: Option<String>,
    params: &Value,
) -> Response {
    let limit = params
        .get("limit")
        .and_then(Value::as_u64)
        .map(|limit| limit as usize)
        .unwrap_or(DEFAULT_LIMIT);
    let prefix = params
        .get("prefix")
        .and_then(Value::as_str)
        .or(Some("blob:"));

    let Some(media) = state.media.as_ref() else {
        return Response::error(
            request_id,
            error_codes::STORAGE_UNAVAILABLE,
            "media storage is not available",
        );
    };

    let list = match diagnostics::list_tags(media, state.db.as_ref(), prefix, limit).await {
        Ok(list) => list,
        Err(error) => {
            return Response::error(
                request_id,
                error_codes::INTERNAL,
                format!("list media tags: {error:#}"),
            );
        }
    };

    super::success_json(
        request_id,
        MediaListReport {
            media_dir: media.dir().display().to_string(),
            prefix: prefix.map(str::to_string),
            limit: limit.clamp(1, 1000),
            total_matched: list.total_matched,
            returned: list.returned,
            truncated: list.truncated,
            tags: list.tags,
        },
    )
}

#[cfg(test)]
mod tests {
    use super::handle;
    use crate::local_control::test_support::state;
    use crate::media::MediaStore;
    use aiqiezi_proto::error_codes;
    use serde_json::json;

    #[tokio::test]
    async fn media_list_requires_media_storage() {
        let response = handle(&state(), Some("test".to_string()), &json!({})).await;
        assert!(!response.ok);
        assert_eq!(
            response.error.unwrap().code,
            error_codes::STORAGE_UNAVAILABLE
        );
    }

    #[tokio::test]
    async fn media_list_returns_limited_tag_details() {
        let (mut state, _dir) = crate::local_control::test_support::state_with_dir();
        let media_dir = tempfile::tempdir().unwrap();
        state.media = Some(MediaStore::load(media_dir.path()).await.unwrap());
        let media = state.media.as_ref().unwrap();
        let first = media.store().blobs().add_slice(b"hello").await.unwrap();
        media.ensure_tag(first.hash).await.unwrap();
        let second = media.store().blobs().add_slice(b"world").await.unwrap();
        media.ensure_tag(second.hash).await.unwrap();

        let response = handle(&state, Some("test".to_string()), &json!({"limit": 1})).await;
        assert!(response.ok);
        let data = response.data.unwrap();
        assert_eq!(data["prefix"], "blob:");
        assert_eq!(data["total_matched"], 2);
        assert_eq!(data["returned"], 1);
        assert_eq!(data["truncated"], true);
        assert_eq!(data["tags"][0]["blob_status"], "complete");
        assert!(data["tags"][0]["size_bytes"].is_u64());
    }
}
