/*
  crates/aiqiezi-server/src/json_handler/commands/status.rs
  Copyright 2026 aiqiezi. All rights reserved.
  Use of this source code is governed by the AGPL-3.0
  license that can be found in the LICENSE file.
*/

use aiqiezi_proto::{Response, PROTOCOL_VERSION};
use serde_json::json;

use crate::json_handler::JsonState;
use crate::version;

pub(super) fn handle(state: &JsonState, request_id: Option<String>) -> Response {
    Response::success(
        request_id,
        json!({
            "name": "aiqiezi-server",
            "version": version::VERSION,
            "build_date": version::BUILD_DATE,
            "protocol_version": PROTOCOL_VERSION,
            "endpoint_id": state.endpoint_id.to_string(),
            "uptime_secs": state.started.elapsed().as_secs(),
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::handle;
    use crate::json_handler::test_support::state;

    #[test]
    fn status_succeeds() {
        let response = handle(&state(), Some("test".to_string()));
        assert!(response.ok);
        assert!(response.data.unwrap()["uptime_secs"].is_u64());
    }
}
