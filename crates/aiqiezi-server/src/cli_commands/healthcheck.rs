/*
  crates/aiqiezi-server/src/cli_commands/healthcheck.rs
  Copyright 2026 aiqiezi. All rights reserved.
  Use of this source code is governed by the AGPL-3.0
  license that can be found in the LICENSE file.
*/

use crate::config::Config;
use crate::error::AppError;
use crate::local_control::client;

pub async fn run(config: &Config) -> Result<(), AppError> {
    let response = client::request(config, "healthcheck")
        .await
        .map_err(AppError::Runtime)?;
    let healthy = response
        .data
        .as_ref()
        .and_then(|data| data.get("ok"))
        .and_then(|value| value.as_bool())
        .unwrap_or(true);

    super::print_local_response(response)?;

    if !healthy {
        return Err(AppError::Runtime(anyhow::anyhow!(
            "healthcheck reported an unhealthy server"
        )));
    }
    Ok(())
}
