/*
  crates/aiqiezi-server/src/cli_commands/migrate_status.rs
  Copyright 2026 aiqiezi. All rights reserved.
  Use of this source code is governed by the AGPL-3.0
  license that can be found in the LICENSE file.
*/

use aiqiezi_proto::Response;
use serde_json::json;

use crate::config::Config;
use crate::db::Database;
use crate::error::AppError;
use crate::lock::InstanceLock;

pub async fn run(config: &Config) -> Result<(), AppError> {
    let _lock = InstanceLock::acquire(&config.runtime_dir).map_err(AppError::Runtime)?;
    let db = Database::connect(&config.database_url)
        .await
        .map_err(AppError::Runtime)?;
    let status = db.migration_status().await.map_err(AppError::Runtime)?;
    db.close().await;

    super::print_local_response(Response::success(
        None,
        json!({
            "status": status.as_str(),
            "applied": status.applied,
            "pending": status.pending,
            "applied_versions": status.applied_versions,
            "pending_versions": status.pending_versions,
        }),
    ))
}
