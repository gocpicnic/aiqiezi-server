/*
  crates/aiqiezi-server/src/json_handler/commands/vfs_ls.rs
  Copyright 2026 aiqiezi. All rights reserved.
  Use of this source code is governed by the AGPL-3.0
  license that can be found in the LICENSE file.
*/

use aiqiezi_proto::{error_codes, Response, VfsListParams};
use serde_json::Value;

use crate::json_handler::JsonState;
use crate::vfs;

pub(super) async fn handle(
    state: &JsonState,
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
    let params = match serde_json::from_value::<VfsListParams>(params.clone()) {
        Ok(params) => params,
        Err(error) => {
            return Response::error(
                request_id,
                error_codes::INVALID_REQUEST,
                format!("invalid vfs-ls parameters: {error}"),
            );
        }
    };

    match vfs::list(db, &params).await {
        Ok(result) => super::success_json(request_id, result),
        Err(error) => vfs::error_response(request_id, error),
    }
}

#[cfg(test)]
mod tests {
    use super::handle;
    use crate::db::Database;
    use crate::json_handler::JsonState;
    use iroh::SecretKey;
    use serde_json::json;
    use sqlx::PgPool;
    use std::sync::Arc;
    use std::time::Instant;

    #[sqlx::test(migrations = "../../migrations")]
    #[ignore = "requires PostgreSQL; run `make test-db`"]
    async fn returns_root_entries(pool: PgPool) {
        let db = Database::from_pool(pool);
        db.insert_folder(None, "2024", None, None)
            .await
            .unwrap()
            .unwrap();
        let state = JsonState {
            endpoint_id: SecretKey::generate().public(),
            started: Instant::now(),
            db: Some(db),
            media: None,
            endpoint: None,
            download_notify: Arc::new(tokio::sync::Notify::new()),
        };

        let response = handle(&state, Some("test".to_string()), &json!({"path": "/"})).await;
        assert!(response.ok, "{:?}", response.error);
        let data = response.data.unwrap();
        assert_eq!(data["entries"][0]["name"], "2024");
        assert_eq!(data["entries"][0]["kind"], "folder");
    }
}
