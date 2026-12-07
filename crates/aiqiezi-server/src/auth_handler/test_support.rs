/*
  crates/aiqiezi-server/src/auth_handler/test_support.rs
  Copyright 2026 aiqiezi. All rights reserved.
  Use of this source code is governed by the AGPL-3.0
  license that can be found in the LICENSE file.
*/

use crate::auth::{AuthState, BOOTSTRAP_TEST_PASSWORD};
use iroh::{EndpointId, SecretKey};

pub fn state_with_dir() -> (AuthState, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let state = AuthState::load_or_initialize(dir.path(), Some(BOOTSTRAP_TEST_PASSWORD)).unwrap();
    (state, dir)
}

pub fn endpoint_id() -> EndpointId {
    SecretKey::generate().public()
}
