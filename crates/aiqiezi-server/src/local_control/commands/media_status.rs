/*
  crates/aiqiezi-server/src/local_control/commands/media_status.rs
  Copyright 2026 aiqiezi. All rights reserved.
  Use of this source code is governed by the AGPL-3.0
  license that can be found in the LICENSE file.
*/

use aiqiezi_proto::{error_codes, Response};
use serde::Deserialize;
use serde_json::Value;

use crate::diagnostics::{
    self, DatabaseStatusView, HealthStatus, MediaStatusReport, MigrationsView,
};
use crate::local_control::LocalState;
use crate::version;

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Params {
    #[serde(default)]
    deep: bool,
}

pub(super) async fn handle(
    state: &LocalState,
    request_id: Option<String>,
    params: &Value,
) -> Response {
    let params = match serde_json::from_value::<Params>(params.clone()) {
        Ok(params) => params,
        Err(error) => {
            return Response::error(
                request_id,
                error_codes::INVALID_REQUEST,
                format!("invalid media-status parameters: {error}"),
            );
        }
    };
    let Some(media) = state.media.as_ref() else {
        return Response::error(
            request_id,
            error_codes::STORAGE_UNAVAILABLE,
            "media storage is not available",
        );
    };

    let report = match diagnostics::collect(media, state.db.as_ref(), params.deep).await {
        Ok(report) => report,
        Err(error) => {
            return Response::error(
                request_id,
                error_codes::INTERNAL,
                format!("collect media diagnostics: {error:#}"),
            );
        }
    };
    let media_health = media.check().await;
    let database = match state.db.as_ref() {
        Some(db) => {
            let status = db.check().await;
            DatabaseStatusView {
                status: status.health.as_str().to_string(),
                migrations: status.migrations.as_ref().map(|migrations| MigrationsView {
                    status: migrations.as_str().to_string(),
                    applied: migrations.applied,
                    pending: migrations.pending,
                }),
            }
        }
        None => DatabaseStatusView {
            status: "not_configured".to_string(),
            migrations: None,
        },
    };
    let report = MediaStatusReport {
        name: "aiqiezi-server".to_string(),
        version: version::VERSION.to_string(),
        build_date: version::BUILD_DATE.to_string(),
        uptime_secs: state.started.elapsed().as_secs(),
        media_dir: media.dir().display().to_string(),
        deep: params.deep,
        media: HealthStatus {
            status: media_health.as_str().to_string(),
        },
        database,
        assets: report.assets,
        queue: report.queue,
        store: report.store,
        consistency: report.consistency,
    };

    super::success_json(request_id, report)
}

#[cfg(test)]
mod tests {
    use super::handle;
    use crate::local_control::test_support::state;
    use crate::media::MediaStore;
    use aiqiezi_proto::error_codes;
    use serde_json::json;

    #[tokio::test]
    async fn media_status_requires_media_storage() {
        let response = handle(&state(), Some("test".to_string()), &json!({})).await;
        assert!(!response.ok);
        assert_eq!(
            response.error.unwrap().code,
            error_codes::STORAGE_UNAVAILABLE
        );
    }

    #[tokio::test]
    async fn media_status_returns_store_summary_without_a_database() {
        let (mut state, _dir) = crate::local_control::test_support::state_with_dir();
        let media_dir = tempfile::tempdir().unwrap();
        state.media = Some(MediaStore::load(media_dir.path()).await.unwrap());
        let tag = state
            .media
            .as_ref()
            .unwrap()
            .store()
            .blobs()
            .add_slice(b"hello")
            .await
            .unwrap();
        state
            .media
            .as_ref()
            .unwrap()
            .ensure_tag(tag.hash)
            .await
            .unwrap();

        let response = handle(&state, Some("test".to_string()), &json!({"deep": true})).await;
        assert!(response.ok);
        let data = response.data.unwrap();
        assert_eq!(data["deep"], true);
        assert_eq!(data["database"]["status"], "not_configured");
        assert_eq!(data["store"]["blob_tags"], 1);
        assert_eq!(data["store"]["complete_blobs"], 1);
        assert_eq!(data["store"]["total_bytes"], 5);
        assert_eq!(data["consistency"]["database_checked"], false);
    }
}
