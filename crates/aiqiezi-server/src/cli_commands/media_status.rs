/*
  crates/aiqiezi-server/src/cli_commands/media_status.rs
  Copyright 2026 aiqiezi. All rights reserved.
  Use of this source code is governed by the AGPL-3.0
  license that can be found in the LICENSE file.
*/

use serde_json::json;

use crate::config::Config;
use crate::error::AppError;
use crate::local_control::client;

pub async fn run(config: &Config, deep: bool) -> Result<(), AppError> {
    let response = client::request_with_params(config, "media-status", json!({"deep": deep}))
        .await
        .map_err(AppError::Runtime)?;
    super::print_local_response(response)
}
