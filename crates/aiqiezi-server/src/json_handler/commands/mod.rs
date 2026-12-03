/*
  crates/aiqiezi-server/src/json_handler/commands/mod.rs
  Copyright 2026 aiqiezi. All rights reserved.
  Use of this source code is governed by the AGPL-3.0
  license that can be found in the LICENSE file.
*/

use aiqiezi_proto::{error_codes, Request, Response};
use iroh::EndpointId;

use super::JsonState;

mod import;
mod ping;
mod server_check;
mod server_info;
mod status;

pub(super) async fn dispatch(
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
