/*
  crates/aiqiezi-server/src/cli_commands/set_password.rs
  Copyright 2026 aiqiezi. All rights reserved.
  Use of this source code is governed by the AGPL-3.0
  license that can be found in the LICENSE file.
*/

use serde_json::json;

use crate::auth;
use crate::config::Config;
use crate::db::Database;
use crate::error::AppError;
use crate::local_control::client;
use crate::lock::InstanceLock;

pub async fn run(config: &Config, offline: bool, keep_clients: bool) -> Result<(), AppError> {
    let old_password = rpassword::prompt_password("current password (leave empty if not set): ")
        .map_err(|error| AppError::Runtime(anyhow::Error::from(error)))?;
    let old_password = if old_password.is_empty() {
        None
    } else {
        Some(old_password)
    };
    let new_password = rpassword::prompt_password("new password: ")
        .map_err(|error| AppError::Runtime(anyhow::Error::from(error)))?;
    let confirmation = rpassword::prompt_password("confirm new password: ")
        .map_err(|error| AppError::Runtime(anyhow::Error::from(error)))?;

    if new_password != confirmation {
        return Err(AppError::Runtime(anyhow::anyhow!("passwords do not match")));
    }

    if !offline {
        let response = client::request_with_params(
            config,
            "set-password",
            json!({
                "old_password": old_password.clone().unwrap_or_default(),
                "new_password": new_password,
                "keep_clients": keep_clients,
            }),
        )
        .await
        .map_err(|error| {
            AppError::Runtime(error.context(
                "set-password requires the running daemon; use --offline only when it is stopped",
            ))
        })?;

        if let Some(error) = response.error {
            return Err(AppError::LocalControl {
                code: error.code,
                message: error.message,
            });
        }

        if let Some(message) = response
            .data
            .as_ref()
            .and_then(|data| data.get("message"))
            .and_then(|value| value.as_str())
        {
            println!("{message}");
        } else {
            println!("password changed");
        }
        return Ok(());
    }

    let _lock = InstanceLock::acquire(&config.runtime_dir).map_err(AppError::Runtime)?;
    let db = Database::connect(&config.database_url)
        .await
        .map_err(AppError::Runtime)?;
    let result =
        auth::set_password_offline(&db, old_password.as_deref(), &new_password, keep_clients).await;
    db.close().await;
    result.map_err(AppError::Runtime)?;

    if keep_clients {
        println!("password changed; existing clients remain authorized");
    } else {
        println!("password changed; all clients must authenticate again");
    }
    Ok(())
}
