/*
  crates/aiqiezi-server/src/auth_handler/commands/mod.rs
  Copyright 2026 aiqiezi. All rights reserved.
  Use of this source code is governed by the AGPL-3.0
  license that can be found in the LICENSE file.
*/

use aiqiezi_proto::{error_codes, Request, Response};
use iroh::EndpointId;
use serde_json::Value;

use crate::auth::{self, AuthState};

mod change_password;
mod login;

pub(super) async fn dispatch(
    state: &AuthState,
    remote_id: EndpointId,
    request: Request,
) -> Response {
    let request_id = request.request_id;
    match request.command.as_str() {
        "login" => login::handle(state, remote_id, request_id, &request.params).await,
        "change-password" => {
            change_password::handle(state, remote_id, request_id, &request.params).await
        }
        _ => Response::error(
            request_id,
            error_codes::UNKNOWN_COMMAND,
            format!("unknown auth command: {}", request.command),
        ),
    }
}

pub(super) fn string_param<'a>(params: &'a Value, name: &str) -> Option<&'a str> {
    params.get(name).and_then(Value::as_str)
}

pub(super) fn password_input_is_bounded(password: &str) -> bool {
    !password.is_empty() && password.chars().count() <= auth::PASSWORD_MAX_LEN
}
