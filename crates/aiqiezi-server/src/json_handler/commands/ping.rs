/*
  crates/aiqiezi-server/src/json_handler/commands/ping.rs
  Copyright 2026 aiqiezi. All rights reserved.
  Use of this source code is governed by the AGPL-3.0
  license that can be found in the LICENSE file.
*/

use aiqiezi_proto::Response;
use serde_json::json;

pub(super) fn handle(request_id: Option<String>) -> Response {
    Response::success(request_id, json!({"pong": true}))
}

#[cfg(test)]
mod tests {
    use super::handle;

    #[test]
    fn ping_succeeds() {
        let response = handle(Some("test".to_string()));
        assert!(response.ok);
        assert_eq!(response.data.unwrap()["pong"], true);
    }
}
