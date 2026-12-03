/*
  crates/aiqiezi-server/src/local_control/commands/shutdown.rs
  Copyright 2026 aiqiezi. All rights reserved.
  Use of this source code is governed by the AGPL-3.0
  license that can be found in the LICENSE file.
*/

use aiqiezi_proto::Response;
use serde_json::json;

pub(super) fn handle(request_id: Option<String>) -> (Response, bool) {
    (
        Response::success(request_id, json!({"message": "shutting down"})),
        true,
    )
}

#[cfg(test)]
mod tests {
    use super::handle;

    #[test]
    fn shutdown_requests_shutdown_after_response() {
        let (response, shutdown) = handle(Some("test".to_string()));
        assert!(response.ok);
        assert!(shutdown);
    }
}
