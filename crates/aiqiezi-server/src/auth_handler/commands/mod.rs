/*
  crates/aiqiezi-server/src/auth_handler/commands/mod.rs
  Copyright 2026 aiqiezi. All rights reserved.
  Use of this source code is governed by the AGPL-3.0
  license that can be found in the LICENSE file.
*/

mod change_password;
mod dispatch;
mod login;

pub(super) use dispatch::{dispatch, password_input_is_bounded, string_param};
