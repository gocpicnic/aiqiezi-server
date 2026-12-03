/*
  crates/aiqiezi-server/src/cli_commands/mod.rs
  Copyright 2026 aiqiezi. All rights reserved.
  Use of this source code is governed by the AGPL-3.0
  license that can be found in the LICENSE file.
*/

pub mod healthcheck;
pub mod media_list;
pub mod media_status;
pub mod migrate;
pub mod migrate_status;
pub mod set_password;
pub mod shutdown;
pub mod start;
pub mod status;
pub mod whoami;

use aiqiezi_proto::Response;

use crate::config::Config;
use crate::error::AppError;
use crate::Command;

pub async fn run(command: Command, config: &Config) -> Result<(), AppError> {
    match command {
        Command::Start => start::run(config).await,
        Command::Whoami => whoami::run(config),
        Command::SetPassword {
            offline,
            keep_clients,
        } => set_password::run(config, offline, keep_clients).await,
        Command::Migrate => migrate::run(config).await,
        Command::MigrateStatus => migrate_status::run(config).await,
        Command::Status => status::run(config).await,
        Command::Healthcheck => healthcheck::run(config).await,
        Command::MediaStatus { deep } => media_status::run(config, deep).await,
        Command::MediaList { limit, prefix } => {
            media_list::run(config, limit, prefix.as_deref()).await
        }
        Command::Shutdown => shutdown::run(config).await,
    }
}

fn print_local_response(response: Response) -> Result<(), AppError> {
    println!(
        "{}",
        serde_json::to_string(&response)
            .map_err(|error| AppError::Runtime(anyhow::Error::from(error)))?
    );

    if let Some(error) = response.error {
        return Err(AppError::LocalControl {
            code: error.code,
            message: error.message,
        });
    }
    Ok(())
}
