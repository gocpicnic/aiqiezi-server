/*
  crates/aiqiezi-server/src/cli_commands/mod.rs
  Copyright 2026 aiqiezi. All rights reserved.
  Use of this source code is governed by the AGPL-3.0
  license that can be found in the LICENSE file.
*/

mod dispatch;
pub mod healthcheck;
pub mod media_list;
mod media_render;
pub mod media_status;
pub mod migrate;
pub mod migrate_status;
pub mod set_password;
mod shared;
pub mod shutdown;
pub mod start;
pub mod status;
pub mod vfs_count;
pub mod vfs_ls;
mod vfs_render;
pub mod vfs_stat;
pub mod vfs_tree;
pub mod whoami;

pub(crate) use dispatch::run;
pub(crate) use shared::{print_local_response, response_data};
