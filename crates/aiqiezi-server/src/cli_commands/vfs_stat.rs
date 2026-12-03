/*
  crates/aiqiezi-server/src/cli_commands/vfs_stat.rs
  Copyright 2026 aiqiezi. All rights reserved.
  Use of this source code is governed by the AGPL-3.0
  license that can be found in the LICENSE file.
*/

use aiqiezi_proto::{VfsEntry, VfsStatParams};
use serde_json::json;

use crate::config::Config;
use crate::error::AppError;
use crate::local_control::client;

use super::vfs_render;

pub async fn run(config: &Config, path: String, human: bool) -> Result<(), AppError> {
    let params = VfsStatParams { path };
    let response = client::request_with_params(config, "vfs-stat", json!(params))
        .await
        .map_err(AppError::Runtime)?;
    if !human || !response.ok {
        return super::print_local_response(response);
    }

    let entry: VfsEntry = super::response_data(&response)?;
    print!("{}", vfs_render::format_stat(&entry));
    Ok(())
}
