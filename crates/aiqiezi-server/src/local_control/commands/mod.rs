/*
  crates/aiqiezi-server/src/local_control/commands/mod.rs
  Copyright 2026 aiqiezi. All rights reserved.
  Use of this source code is governed by the AGPL-3.0
  license that can be found in the LICENSE file.
*/

use aiqiezi_proto::{error_codes, Request, Response};

use super::LocalState;

mod healthcheck;
mod media_list;
mod media_status;
mod reload_whitelist;
mod set_password;
mod shutdown;
mod status;

pub(super) async fn dispatch(state: &LocalState, request: Request) -> (Response, bool) {
    let request_id = request.request_id;
    match request.command.as_str() {
        "status" => (status::handle(state, request_id).await, false),
        "healthcheck" => (healthcheck::handle(state, request_id).await, false),
        "media-status" => (
            media_status::handle(state, request_id, &request.params).await,
            false,
        ),
        "media-list" => (
            media_list::handle(state, request_id, &request.params).await,
            false,
        ),
        "shutdown" => shutdown::handle(request_id),
        "set-password" => (
            set_password::handle(state, request_id, &request.params).await,
            false,
        ),
        "reload-whitelist" => (reload_whitelist::handle(request_id), false),
        _ => (
            Response::error(
                request_id,
                error_codes::INVALID_REQUEST,
                format!("unknown local command: {}", request.command),
            ),
            false,
        ),
    }
}
