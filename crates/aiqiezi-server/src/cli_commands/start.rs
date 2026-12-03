/*
  crates/aiqiezi-server/src/cli_commands/start.rs
  Copyright 2026 aiqiezi. All rights reserved.
  Use of this source code is governed by the AGPL-3.0
  license that can be found in the LICENSE file.
*/

use crate::config::Config;
use crate::daemon;
use crate::error::AppError;

pub async fn run(config: &Config) -> Result<(), AppError> {
    daemon::run(config).await.map_err(AppError::Runtime)
}
