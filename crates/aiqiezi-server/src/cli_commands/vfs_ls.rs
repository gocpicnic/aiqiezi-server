/*
  crates/aiqiezi-server/src/cli_commands/vfs_ls.rs
  Copyright 2026 aiqiezi. All rights reserved.
  Use of this source code is governed by the AGPL-3.0
  license that can be found in the LICENSE file.
*/

use aiqiezi_proto::{VfsListParams, VfsListResult};
use serde_json::json;

use crate::config::Config;
use crate::error::AppError;
use crate::local_control::client;

use super::vfs_render;

pub async fn run(
    config: &Config,
    path: Option<String>,
    limit: u32,
    cursor: Option<String>,
    human: bool,
) -> Result<(), AppError> {
    let params = VfsListParams {
        path: path.unwrap_or_else(|| "/".to_string()),
        limit: Some(limit),
        cursor,
    };
    let response = client::request_with_params(config, "vfs-ls", json!(params))
        .await
        .map_err(AppError::Runtime)?;
    if !human || !response.ok {
        return super::print_local_response(response);
    }

    let result: VfsListResult = super::response_data(&response)?;
    print!("{}", vfs_render::format_ls(&result));
    Ok(())
}
