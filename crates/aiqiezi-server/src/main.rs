/*
  crates/aiqiezi-server/src/main.rs
  Copyright 2026 aiqiezi. All rights reserved.
  Use of this source code is governed by the AGPL-3.0
  license that can be found in the LICENSE file.
*/

mod auth;
mod auth_handler;
mod cli_commands;
mod config;
mod daemon;
mod db;
mod diagnostics;
mod downloads;
mod endpoint;
mod error;
mod firewall;
mod json_handler;
mod local_control;
mod lock;
mod logging;
mod media;
mod shutdown;
mod version;

use clap::{Parser, Subcommand};
use std::process::ExitCode;

use crate::config::Config;
use crate::error::AppError;

#[derive(Debug, Parser)]
#[command(
    name = "aiqiezi-server",
    version = crate::version::DISPLAY_VERSION,
    about = "aiqiezi photo/video archive server"
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Debug, Subcommand)]
pub(crate) enum Command {
    /// Start the server process in the foreground
    #[command(visible_alias = "run")]
    Start,
    /// Print the server's persistent EndpointId
    Whoami,
    /// Set or change the server password through the running daemon
    SetPassword {
        /// Use the offline path; the daemon must be stopped
        #[arg(long)]
        offline: bool,
        /// Keep existing enrolled clients
        #[arg(long)]
        keep_clients: bool,
    },
    /// Apply pending database migrations; the daemon must be stopped
    Migrate,
    /// Show database migration status; the daemon must be stopped
    MigrateStatus,
    /// Query the running daemon status
    Status,
    /// Check daemon health
    Healthcheck,
    /// Show media store and asset diagnostics
    MediaStatus {
        /// Probe every tagged/stored blob and cross-check completed assets
        #[arg(long)]
        deep: bool,
    },
    /// List media tags and blob status
    MediaList {
        /// Maximum number of tags to return (1-1000)
        #[arg(long, default_value_t = 50)]
        limit: usize,
        /// Only list tags with this prefix
        #[arg(long)]
        prefix: Option<String>,
    },
    /// Ask the running daemon to shut down
    Shutdown,
}

fn main() -> ExitCode {
    let cli = Cli::parse();

    match run(cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run(cli: Cli) -> Result<(), AppError> {
    let config = Config::from_env()?;
    logging::init(&config.log_level).map_err(AppError::Logging)?;

    tracing::info!(
        data_dir = %config.data_dir.display(),
        auto_migrate = config.auto_migrate,
        "configuration loaded"
    );

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|error| AppError::Runtime(anyhow::Error::from(error)))?;

    runtime
        .block_on(async { cli_commands::run(cli.command.unwrap_or(Command::Start), &config).await })
}
