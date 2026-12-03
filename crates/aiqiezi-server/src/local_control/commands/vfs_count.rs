/*
  crates/aiqiezi-server/src/local_control/commands/vfs_count.rs
  Copyright 2026 aiqiezi. All rights reserved.
  Use of this source code is governed by the AGPL-3.0
  license that can be found in the LICENSE file.
*/

use aiqiezi_proto::{error_codes, Response, VfsCountParams};
use serde_json::Value;

use crate::local_control::LocalState;
use crate::vfs;

pub(super) async fn handle(
    state: &LocalState,
    request_id: Option<String>,
    params: &Value,
) -> Response {
    let Some(db) = state.db.as_ref() else {
        return Response::error(
            request_id,
            error_codes::DATABASE_UNAVAILABLE,
            "database is not available",
        );
    };
    let params = match serde_json::from_value::<VfsCountParams>(params.clone()) {
        Ok(params) => params,
        Err(error) => {
            return Response::error(
                request_id,
                error_codes::INVALID_REQUEST,
                format!("invalid vfs-count parameters: {error}"),
            );
        }
    };

    match vfs::count(db, &params).await {
        Ok(result) => super::success_json(request_id, result),
        Err(error) => vfs::error_response(request_id, error),
    }
}
