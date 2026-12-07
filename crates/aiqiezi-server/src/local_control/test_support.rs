/*
  crates/aiqiezi-server/src/local_control/test_support.rs
  Copyright 2026 aiqiezi. All rights reserved.
  Use of this source code is governed by the AGPL-3.0
  license that can be found in the LICENSE file.
*/

use std::time::Instant;

use super::LocalState;
use crate::auth::{AuthState, BOOTSTRAP_TEST_PASSWORD};
use crate::shutdown::Shutdown;
use aiqiezi_proto::PROTOCOL_VERSION;

pub fn state_with_dir() -> (LocalState, tempfile::TempDir) {
    let key = iroh::SecretKey::generate();
    let auth_dir = tempfile::tempdir().unwrap();
    let auth =
        AuthState::load_or_initialize(auth_dir.path(), Some(BOOTSTRAP_TEST_PASSWORD)).unwrap();
    (
        LocalState {
            endpoint_id: key.public(),
            started: Instant::now(),
            shutdown: Shutdown::new(),
            auth,
            db: None,
            media: None,
        },
        auth_dir,
    )
}

pub fn state() -> LocalState {
    state_with_dir().0
}

pub fn request(command: &str) -> String {
    format!(r#"{{"version":{PROTOCOL_VERSION},"command":"{command}"}}"#)
}
