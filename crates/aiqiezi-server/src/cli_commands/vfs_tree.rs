/*
  crates/aiqiezi-server/src/cli_commands/vfs_tree.rs
  Copyright 2026 aiqiezi. All rights reserved.
  Use of this source code is governed by the AGPL-3.0
  license that can be found in the LICENSE file.
*/

use aiqiezi_proto::{VfsTreeParams, VfsTreeResult};
use serde_json::json;

use crate::config::Config;
use crate::error::AppError;
use crate::local_control::client;

use super::vfs_render;

#[allow(clippy::too_many_arguments)]
pub async fn run(
    config: &Config,
    path: Option<String>,
    depth: u32,
    dirs_only: bool,
    max_nodes: u32,
    human: bool,
    ascii: bool,
) -> Result<(), AppError> {
    let params = VfsTreeParams {
        path: path.unwrap_or_else(|| "/".to_string()),
        max_depth: Some(depth),
        dirs_only,
        max_nodes: Some(max_nodes),
    };
    let response = client::request_with_params(config, "vfs-tree", json!(params))
        .await
        .map_err(AppError::Runtime)?;
    if !human || !response.ok {
        return super::print_local_response(response);
    }

    let result: VfsTreeResult = super::response_data(&response)?;
    print!("{}", vfs_render::format_tree(&result, ascii));
    Ok(())
}
