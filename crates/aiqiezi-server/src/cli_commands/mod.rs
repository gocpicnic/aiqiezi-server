/*
  crates/aiqiezi-server/src/cli_commands/mod.rs
  Copyright 2026 aiqiezi. All rights reserved.
  Use of this source code is governed by the AGPL-3.0
  license that can be found in the LICENSE file.
*/

pub mod healthcheck;
pub mod media_list;
mod media_render;
pub mod media_status;
pub mod migrate;
pub mod migrate_status;
pub mod set_password;
pub mod shutdown;
pub mod start;
pub mod status;
pub mod vfs_count;
pub mod vfs_ls;
mod vfs_render;
pub mod vfs_stat;
pub mod vfs_tree;
pub mod whoami;

use aiqiezi_proto::Response;
use serde::de::DeserializeOwned;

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
        Command::MediaStatus { deep, human } => media_status::run(config, deep, human).await,
        Command::MediaList {
            limit,
            prefix,
            human,
        } => media_list::run(config, limit, prefix.as_deref(), human).await,
        Command::VfsLs {
            path,
            limit,
            cursor,
            human,
        } => vfs_ls::run(config, path, limit, cursor, human).await,
        Command::VfsTree {
            path,
            depth,
            dirs_only,
            max_nodes,
            human,
            ascii,
        } => vfs_tree::run(config, path, depth, dirs_only, max_nodes, human, ascii).await,
        Command::VfsStat { path, human } => vfs_stat::run(config, path, human).await,
        Command::VfsCount { path, human } => vfs_count::run(config, path, human).await,
        Command::Shutdown => shutdown::run(config).await,
    }
}

pub(super) fn response_data<T: DeserializeOwned>(response: &Response) -> Result<T, AppError> {
    let data = response
        .data
        .as_ref()
        .ok_or_else(|| AppError::Runtime(anyhow::anyhow!("response has no data")))?;
    serde_json::from_value(data.clone())
        .map_err(|error| AppError::Runtime(anyhow::Error::from(error)))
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
