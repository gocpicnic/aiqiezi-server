/*
  crates/aiqiezi-server/src/json_handler/commands/server_check.rs
  Copyright 2026 aiqiezi. All rights reserved.
  Use of this source code is governed by the AGPL-3.0
  license that can be found in the LICENSE file.
*/

use aiqiezi_proto::{error_codes, Response, PROTOCOL_VERSION};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::db::Health;
use crate::diagnostics;
use crate::json_handler::JsonState;
use crate::version;

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Params {
    #[serde(default)]
    deep: bool,
}

pub(super) async fn handle(
    state: &JsonState,
    request_id: Option<String>,
    params: &Value,
) -> Response {
    let params = match serde_json::from_value::<Params>(params.clone()) {
        Ok(params) => params,
        Err(error) => {
            return Response::error(
                request_id,
                error_codes::INVALID_REQUEST,
                format!("invalid server-check parameters: {error}"),
            );
        }
    };
    let Some(db) = state.db.as_ref() else {
        return Response::error(
            request_id,
            error_codes::DATABASE_UNAVAILABLE,
            "database is not available",
        );
    };
    let Some(media) = state.media.as_ref() else {
        return Response::error(
            request_id,
            error_codes::STORAGE_UNAVAILABLE,
            "media storage is not available",
        );
    };

    let mut report = match diagnostics::collect(media, Some(db), params.deep).await {
        Ok(report) => report,
        Err(error) => {
            return Response::error(
                request_id,
                error_codes::INTERNAL,
                format!("collect server diagnostics: {error:#}"),
            );
        }
    };
    // Raw download errors can contain provider identifiers and local paths.
    // Keep the detailed text on the server-local media-status command.
    if let Some(queue) = report.queue.as_mut() {
        queue.last_error = None;
    }
    let database = db.check().await;
    let migrations = database
        .migrations
        .as_ref()
        .map(|migrations| {
            json!({
                "status": migrations.as_str(),
                "applied": migrations.applied,
                "pending": migrations.pending,
            })
        })
        .unwrap_or_else(|| json!({"status": "unavailable"}));
    let migrations_current = database
        .migrations
        .as_ref()
        .is_some_and(|migrations| migrations.is_current());
    let media_health = media.check().await;
    let ok = database.health == Health::Ok && migrations_current;

    Response::success(
        request_id,
        json!({
            "name": "aiqiezi-server",
            "version": version::VERSION,
            "build_date": version::BUILD_DATE,
            "protocol_version": PROTOCOL_VERSION,
            "endpoint_id": state.endpoint_id.to_string(),
            "uptime_secs": state.started.elapsed().as_secs(),
            "ok": ok && media_health == crate::media::MediaHealth::Ok,
            "deep": params.deep,
            "checks": {
                "database": database.health.as_str(),
                "migrations": database
                    .migrations
                    .as_ref()
                    .map(|migrations| migrations.as_str())
                    .unwrap_or("unavailable"),
                "media_storage": media_health.as_str(),
            },
            "database": {
                "status": database.health.as_str(),
                "migrations": migrations,
            },
            "media": {
                "status": media_health.as_str(),
            },
            "assets": report.assets,
            "queue": report.queue,
            "store": report.store,
            "consistency": report.consistency,
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::handle;
    use crate::db::{Database, MIGRATOR};
    use crate::json_handler::test_support::state;
    use crate::json_handler::JsonState;
    use crate::media::MediaStore;
    use aiqiezi_proto::error_codes;
    use iroh::SecretKey;
    use serde_json::json;
    use std::sync::Arc;
    use std::time::Instant;

    #[sqlx::test(migrations = "../../migrations")]
    #[ignore = "requires PostgreSQL; run `make test-db`"]
    async fn server_check_returns_a_deep_summary(pool: sqlx::PgPool) {
        let media_dir = tempfile::tempdir().unwrap();
        let state = JsonState {
            endpoint_id: SecretKey::generate().public(),
            started: Instant::now(),
            db: Some(Database::from_pool(pool)),
            media: Some(MediaStore::load(media_dir.path()).await.unwrap()),
            endpoint: None,
            download_notify: Arc::new(tokio::sync::Notify::new()),
        };

        let response = handle(&state, Some("test".to_string()), &json!({"deep": true})).await;
        assert!(response.ok);
        let data = response.data.unwrap();
        assert_eq!(data["deep"], true);
        assert_eq!(data["checks"]["database"], "ok");
        assert_eq!(data["checks"]["migrations"], "current");
        assert_eq!(data["database"]["status"], "ok");
        assert_eq!(
            data["database"]["migrations"]["applied"].as_u64(),
            Some(MIGRATOR.iter().count() as u64)
        );
        assert_eq!(data["database"]["migrations"]["pending"], 0);
        assert_eq!(data["media"]["status"], "ok");
        assert_eq!(data["assets"]["total"], 0);
        assert_eq!(data["store"]["tags"], 0);
        assert_eq!(data["consistency"]["consistent"], true);
    }

    #[tokio::test]
    async fn server_check_requires_database_and_media() {
        let response = handle(&state(), Some("test".to_string()), &json!({})).await;
        assert!(!response.ok);
        assert_eq!(
            response.error.unwrap().code,
            error_codes::DATABASE_UNAVAILABLE
        );
    }

    #[tokio::test]
    async fn server_check_rejects_invalid_parameters() {
        let response = handle(
            &state(),
            Some("test".to_string()),
            &json!({"backend": "not-a-bool"}),
        )
        .await;
        assert!(!response.ok);
        assert_eq!(response.error.unwrap().code, error_codes::INVALID_REQUEST);
    }
}
