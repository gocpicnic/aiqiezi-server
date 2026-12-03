/*
  crates/aiqiezi-server/src/local_control/commands/status.rs
  Copyright 2026 aiqiezi. All rights reserved.
  Use of this source code is governed by the AGPL-3.0
  license that can be found in the LICENSE file.
*/

use aiqiezi_proto::Response;
use serde_json::json;

use crate::local_control::LocalState;
use crate::version;

pub(super) fn handle(state: &LocalState, request_id: Option<String>) -> Response {
    Response::success(
        request_id,
        json!({
            "name": "aiqiezi-server",
            "version": version::VERSION,
            "build_date": version::BUILD_DATE,
            "endpoint_id": state.endpoint_id.to_string(),
            "uptime_secs": state.started.elapsed().as_secs(),
            "database": {"status": "not_configured"},
            "migrations": {"status": "not_configured"},
            "media_storage": {"status": "not_configured"},
            "auth": {
                "mode": "password",
                "password_change_required": state.auth.must_change_password(),
                "enabled_clients": state.auth.client_count(),
            },
            "enabled_clients": state.auth.client_count(),
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::handle;
    use crate::local_control::test_support::state;

    #[test]
    fn status_returns_safe_fields() {
        let state = state();
        let response = handle(&state, Some("test".to_string()));
        assert!(response.ok);
        let data = response.data.unwrap();
        assert_eq!(data["endpoint_id"], state.endpoint_id.to_string());
        assert_eq!(data["database"]["status"], "not_configured");
        assert_eq!(data["auth"]["mode"], "password");
        assert_eq!(data["auth"]["password_change_required"], true);
        assert_eq!(data["auth"]["enabled_clients"], 0);
        assert!(data.get("database_url").is_none());
        assert!(data.get("relay_token").is_none());
        assert!(data.get("password_hash").is_none());
    }
}
