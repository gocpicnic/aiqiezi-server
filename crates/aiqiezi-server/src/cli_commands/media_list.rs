/*
  crates/aiqiezi-server/src/cli_commands/media_list.rs
  Copyright 2026 aiqiezi. All rights reserved.
  Use of this source code is governed by the AGPL-3.0
  license that can be found in the LICENSE file.
*/

use serde_json::json;

use crate::config::Config;
use crate::error::AppError;
use crate::local_control::client;

pub async fn run(config: &Config, limit: usize, prefix: Option<&str>) -> Result<(), AppError> {
    let response = client::request_with_params(
        config,
        "media-list",
        json!({"limit": limit, "prefix": prefix}),
    )
    .await
    .map_err(AppError::Runtime)?;
    super::print_local_response(response)
}
