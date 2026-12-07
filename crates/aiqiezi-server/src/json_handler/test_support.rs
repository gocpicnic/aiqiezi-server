/*
  crates/aiqiezi-server/src/json_handler/test_support.rs
  Copyright 2026 aiqiezi. All rights reserved.
  Use of this source code is governed by the AGPL-3.0
  license that can be found in the LICENSE file.
*/

use std::time::Instant;

use super::JsonState;

pub fn state() -> JsonState {
    JsonState {
        endpoint_id: iroh::SecretKey::generate().public(),
        started: Instant::now(),
        db: None,
        media: None,
        endpoint: None,
        download_notify: std::sync::Arc::new(tokio::sync::Notify::new()),
    }
}
