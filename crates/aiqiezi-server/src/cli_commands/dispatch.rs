/*
  crates/aiqiezi-server/src/cli_commands/dispatch.rs
  Copyright 2026 aiqiezi. All rights reserved.
  Use of this source code is governed by the AGPL-3.0
  license that can be found in the LICENSE file.
*/

use super::{
    healthcheck, media_list, media_status, migrate, migrate_status, set_password, shutdown, start,
    status, vfs_count, vfs_ls, vfs_stat, vfs_tree, whoami,
};
use crate::config::Config;
use crate::error::AppError;
use crate::Command;

pub(crate) async fn run(command: Command, config: &Config) -> Result<(), AppError> {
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
