/*
  crates/aiqiezi-server/src/cli_commands/whoami.rs
  Copyright 2026 aiqiezi. All rights reserved.
  Use of this source code is governed by the AGPL-3.0
  license that can be found in the LICENSE file.
*/

use crate::config::Config;
use crate::endpoint;
use crate::error::AppError;

pub fn run(config: &Config) -> Result<(), AppError> {
    let key = endpoint::load_key(config).map_err(AppError::Runtime)?;
    println!("{}", key.public());
    Ok(())
}
