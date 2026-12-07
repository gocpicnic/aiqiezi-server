/*
  crates/aiqiezi-server/src/json_handler/commands/dispatch.rs
  Copyright 2026 aiqiezi. All rights reserved.
  Use of this source code is governed by the AGPL-3.0
  license that can be found in the LICENSE file.
*/

use aiqiezi_proto::{error_codes, Request, Response};
use iroh::EndpointId;

use super::{
    import, ping, server_check, server_info, status, vfs_count, vfs_ls, vfs_stat, vfs_tree,
};
use crate::json_handler::JsonState;

pub(crate) fn success_json<T: serde::Serialize>(request_id: Option<String>, value: T) -> Response {
    match serde_json::to_value(value) {
        Ok(data) => Response::success(request_id, data),
        Err(error) => Response::error(
            request_id,
            error_codes::INTERNAL,
            format!("encode response: {error}"),
        ),
    }
}

pub(crate) async fn dispatch(
    state: &JsonState,
    remote_id: EndpointId,
    request: Request,
) -> Response {
    let request_id = request.request_id;
    match request.command.as_str() {
        "ping" => ping::handle(request_id),
        "server-info" => server_info::handle(state, request_id),
        "status" => status::handle(state, request_id),
        aiqiezi_proto::COMMAND_SERVER_CHECK => {
            server_check::handle(state, request_id, &request.params).await
        }
        aiqiezi_proto::COMMAND_VFS_LS => vfs_ls::handle(state, request_id, &request.params).await,
        aiqiezi_proto::COMMAND_VFS_TREE => {
            vfs_tree::handle(state, request_id, &request.params).await
        }
        aiqiezi_proto::COMMAND_VFS_STAT => {
            vfs_stat::handle(state, request_id, &request.params).await
        }
        aiqiezi_proto::COMMAND_VFS_COUNT => {
            vfs_count::handle(state, request_id, &request.params).await
        }
        aiqiezi_proto::COMMAND_IMPORT => {
            import::handle(state, remote_id, request_id, &request.params).await
        }
        _ => Response::error(
            request_id,
            error_codes::UNKNOWN_COMMAND,
            format!("unknown command: {}", request.command),
        ),
    }
}
