/*
  crates/aiqiezi-server/src/local_control/commands/healthcheck.rs
  Copyright 2026 aiqiezi. All rights reserved.
  Use of this source code is governed by the AGPL-3.0
  license that can be found in the LICENSE file.
*/

use aiqiezi_proto::Response;
use serde_json::json;

use crate::db::Health;
use crate::local_control::LocalState;
use crate::media::MediaHealth;

pub(super) async fn handle(state: &LocalState, request_id: Option<String>) -> Response {
    let (database, migrations, database_ok) = match state.db.as_ref() {
        Some(db) => {
            let status = db.check().await;
            let database = status.health.as_str();
            let migrations = match status.migrations.as_ref() {
                Some(migrations) => migrations.as_str(),
                None => "unavailable",
            };
            let ok = status.health == Health::Ok
                && status
                    .migrations
                    .as_ref()
                    .is_some_and(|migrations| migrations.is_current());
            (database, migrations, Some(ok))
        }
        None => ("not_configured", "not_configured", None),
    };

    let (media_storage, media_ok) = match state.media.as_ref() {
        Some(media) => {
            let health = media.check().await;
            (health.as_str(), Some(health == MediaHealth::Ok))
        }
        None => ("not_configured", None),
    };

    Response::success(
        request_id,
        json!({
            "name": "aiqiezi-server",
            "ok": database_ok.unwrap_or(true) && media_ok.unwrap_or(true),
            "checks": {
                "daemon": "ok",
                "local_socket": "ok",
                "iroh_endpoint": "ok",
                "auth": "ok",
                "database": database,
                "migrations": migrations,
                "media_storage": media_storage,
            },
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::handle;
    use crate::local_control::test_support::state;

    #[tokio::test]
    async fn healthcheck_returns_ok_without_a_database_handle() {
        let response = handle(&state(), Some("test".to_string())).await;
        assert!(response.ok);
        let data = response.data.unwrap();
        assert_eq!(data["ok"], true);
        assert_eq!(data["checks"]["database"], "not_configured");
    }
}
