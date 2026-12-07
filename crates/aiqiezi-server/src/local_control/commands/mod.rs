/*
  crates/aiqiezi-server/src/local_control/commands/mod.rs
  Copyright 2026 aiqiezi. All rights reserved.
  Use of this source code is governed by the AGPL-3.0
  license that can be found in the LICENSE file.
*/

mod dispatch;
mod healthcheck;
mod media_list;
mod media_status;
mod reload_whitelist;
mod set_password;
mod shutdown;
mod status;
mod vfs_count;
mod vfs_ls;
mod vfs_stat;
mod vfs_tree;

pub(super) use dispatch::{dispatch, success_json};
