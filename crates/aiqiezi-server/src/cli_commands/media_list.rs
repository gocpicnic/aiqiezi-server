/*
  crates/aiqiezi-server/src/cli_commands/media_list.rs
  Copyright 2026 aiqiezi. All rights reserved.
  Use of this source code is governed by the AGPL-3.0
  license that can be found in the LICENSE file.
*/

use serde_json::json;

use crate::config::Config;
use crate::diagnostics::MediaListReport;
use crate::error::AppError;
use crate::local_control::client;

use super::media_render;

pub async fn run(
    config: &Config,
    limit: usize,
    prefix: Option<&str>,
    human: bool,
) -> Result<(), AppError> {
    let response = client::request_with_params(
        config,
        "media-list",
        json!({"limit": limit, "prefix": prefix}),
    )
    .await
    .map_err(AppError::Runtime)?;
    if !human || !response.ok {
        return super::print_local_response(response);
    }

    let report: MediaListReport = super::response_data(&response)?;
    print!("{}", media_render::format_media_list(&report));
    Ok(())
}
