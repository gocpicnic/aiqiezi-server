/*
  crates/aiqiezi-server/src/logging.rs
  Copyright 2026 aiqiezi. All rights reserved.
  Use of this source code is governed by the AGPL-3.0
  license that can be found in the LICENSE file.
*/

use std::io::IsTerminal;
use std::path::Path;

use tracing_appender::rolling::{RollingFileAppender, Rotation};
use tracing_subscriber::fmt::Layer;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::EnvFilter;

use crate::config::Config;

const DEFAULT_LOG_MAX_FILES: usize = 10;
const MAX_LOG_FILES_LIMIT: usize = 365;

/// Initialize structured logging to stderr and a daily rolling file.
pub fn init(config: &Config) -> Result<(), String> {
    let filter = EnvFilter::try_new(&config.log_level)
        .map_err(|error| format!("invalid log filter {:?}: {error}", config.log_level))?;
    let log_dir = config.data_dir.join("logs");
    let appender = match create_log_dir(&log_dir) {
        Ok(()) => match RollingFileAppender::builder()
            .rotation(Rotation::DAILY)
            .filename_prefix("aiqiezi-server")
            .filename_suffix("log")
            .max_log_files(log_max_files())
            .build(&log_dir)
        {
            Ok(appender) => Some(appender),
            Err(error) => {
                eprintln!(
                    "warning: failed to create log file in {}: {error}; logging to stderr only",
                    log_dir.display()
                );
                None
            }
        },
        Err(error) => {
            eprintln!(
                "warning: failed to create log directory {}: {error}; logging to stderr only",
                log_dir.display()
            );
            None
        }
    };

    match appender {
        Some(appender) => {
            let stderr_layer = Layer::new()
                .with_writer(std::io::stderr)
                .with_ansi(std::io::stderr().is_terminal());
            let file_layer = Layer::new().with_writer(appender).with_ansi(false);
            tracing_subscriber::registry()
                .with(filter)
                .with(stderr_layer)
                .with(file_layer)
                .try_init()
                .map_err(|error| format!("failed to install tracing subscriber: {error}"))
        }
        None => tracing_subscriber::fmt()
            .with_env_filter(filter)
            .with_writer(std::io::stderr)
            .with_ansi(std::io::stderr().is_terminal())
            .try_init()
            .map_err(|error| format!("failed to install tracing subscriber: {error}")),
    }
}

fn create_log_dir(path: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

fn log_max_files() -> usize {
    let Ok(value) = std::env::var("AIQIEZI_LOG_MAX_FILES") else {
        return DEFAULT_LOG_MAX_FILES;
    };
    match value.parse::<usize>() {
        Ok(value) if value > 0 => value.min(MAX_LOG_FILES_LIMIT),
        _ => {
            eprintln!(
                "warning: invalid AIQIEZI_LOG_MAX_FILES={value:?}; using {DEFAULT_LOG_MAX_FILES}"
            );
            DEFAULT_LOG_MAX_FILES
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{log_max_files, DEFAULT_LOG_MAX_FILES};

    #[test]
    fn parses_and_caps_log_max_files() {
        std::env::set_var("AIQIEZI_LOG_MAX_FILES", "not-a-number");
        assert_eq!(log_max_files(), DEFAULT_LOG_MAX_FILES);

        std::env::set_var("AIQIEZI_LOG_MAX_FILES", "10000");
        assert_eq!(log_max_files(), 365);

        std::env::remove_var("AIQIEZI_LOG_MAX_FILES");
    }
}
