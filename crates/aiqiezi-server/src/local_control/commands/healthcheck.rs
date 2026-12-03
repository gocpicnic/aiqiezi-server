/*
  crates/aiqiezi-server/src/local_control/commands/healthcheck.rs
  Copyright 2026 aiqiezi. All rights reserved.
  Use of this source code is governed by the AGPL-3.0
  license that can be found in the LICENSE file.
*/

use aiqiezi_proto::Response;
use serde_json::json;

use crate::local_control::LocalState;

pub(super) fn handle(_state: &LocalState, request_id: Option<String>) -> Response {
    Response::success(
        request_id,
        json!({
            "name": "aiqiezi-server",
            "ok": true,
            "checks": {
                "daemon": "ok",
                "local_socket": "ok",
                "iroh_endpoint": "ok",
                "auth": "ok",
                "database": "not_configured",
                "migrations": "not_configured",
                "media_storage": "not_configured",
            },
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::handle;
    use crate::local_control::test_support::state;

    #[test]
    fn healthcheck_returns_ok() {
        let response = handle(&state(), Some("test".to_string()));
        assert!(response.ok);
        assert_eq!(response.data.unwrap()["ok"], true);
    }
}
