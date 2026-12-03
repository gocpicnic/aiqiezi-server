/*
  crates/aiqiezi-server/src/local_control/commands/reload_whitelist.rs
  Copyright 2026 aiqiezi. All rights reserved.
  Use of this source code is governed by the AGPL-3.0
  license that can be found in the LICENSE file.
*/

use aiqiezi_proto::{error_codes, Response};

pub(super) fn handle(request_id: Option<String>) -> Response {
    Response::error(
        request_id,
        error_codes::DATABASE_UNAVAILABLE,
        "client whitelist administration is not available until Phase 3",
    )
}

#[cfg(test)]
mod tests {
    use super::handle;
    use aiqiezi_proto::error_codes;

    #[test]
    fn reload_whitelist_requires_database() {
        let response = handle(Some("test".to_string()));
        assert!(!response.ok);
        assert_eq!(
            response.error.unwrap().code,
            error_codes::DATABASE_UNAVAILABLE
        );
    }
}
