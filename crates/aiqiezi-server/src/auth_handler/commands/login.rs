/*
  crates/aiqiezi-server/src/auth_handler/commands/login.rs
  Copyright 2026 aiqiezi. All rights reserved.
  Use of this source code is governed by the AGPL-3.0
  license that can be found in the LICENSE file.
*/

use aiqiezi_proto::{error_codes, Response};
use iroh::EndpointId;
use serde_json::{json, Value};
use tracing::info;

use crate::auth::AuthState;

use super::{password_input_is_bounded, string_param};

pub(super) async fn handle(
    state: &AuthState,
    remote_id: EndpointId,
    request_id: Option<String>,
    params: &Value,
) -> Response {
    let password = match string_param(params, "password") {
        Some(password) if password_input_is_bounded(password) => password.to_string(),
        _ => {
            return Response::error(
                request_id,
                error_codes::INVALID_REQUEST,
                "login requires a non-empty password within the length limit",
            );
        }
    };

    if let Some(retry_after) = state.login_retry_after(&remote_id) {
        return Response::error(
            request_id,
            error_codes::RATE_LIMITED,
            format!("too many failed login attempts; retry in {retry_after}s"),
        );
    }

    let password_revision = state.password_revision();
    let verified = match state.verify_password(password).await {
        Ok(verified) => verified,
        Err(message) => {
            return Response::error(request_id, error_codes::INTERNAL, message);
        }
    };

    if !verified {
        state.record_login_failure(remote_id);
        return Response::error(
            request_id,
            error_codes::INVALID_CREDENTIALS,
            "invalid password",
        );
    }

    state.clear_login_failures(&remote_id);

    if state.must_change_password() {
        return Response::error(
            request_id,
            error_codes::PASSWORD_CHANGE_REQUIRED,
            "change the bootstrap password before using the server",
        );
    }

    match state
        .enroll_client_if_revision(remote_id, password_revision)
        .await
    {
        Ok(true) => {}
        Ok(false) => {
            return Response::error(
                request_id,
                error_codes::INVALID_CREDENTIALS,
                "password changed during authentication; log in again",
            );
        }
        Err(error) => {
            return Response::error(
                request_id,
                error_codes::INTERNAL,
                format!("failed to enroll client: {error}"),
            );
        }
    }

    info!("client authenticated: {remote_id}");
    Response::success(
        request_id,
        json!({
            "authenticated": true,
            "endpoint_id": remote_id.to_string(),
            "password_change_required": false,
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::handle;
    use crate::auth::{self, BOOTSTRAP_TEST_PASSWORD};
    use crate::auth_handler::test_support::{endpoint_id, state_with_dir};
    use aiqiezi_proto::error_codes;
    use serde_json::json;

    #[tokio::test]
    async fn bootstrap_login_requires_password_change() {
        let (state, _dir) = state_with_dir();
        let caller = endpoint_id();

        let response = handle(
            &state,
            caller,
            Some("test".to_string()),
            &json!({"password": BOOTSTRAP_TEST_PASSWORD}),
        )
        .await;

        assert!(!response.ok);
        assert_eq!(
            response.error.unwrap().code,
            error_codes::PASSWORD_CHANGE_REQUIRED
        );
        assert!(!state.is_client_allowed(&caller));
    }

    #[tokio::test]
    async fn wrong_password_is_rejected() {
        let (state, _dir) = state_with_dir();
        let caller = endpoint_id();

        let response = handle(
            &state,
            caller,
            Some("test".to_string()),
            &json!({"password": "WrongPass-123!"}),
        )
        .await;

        assert!(!response.ok);
        assert_eq!(
            response.error.unwrap().code,
            error_codes::INVALID_CREDENTIALS
        );
    }

    #[tokio::test]
    async fn oversized_password_is_rejected() {
        let (state, _dir) = state_with_dir();
        let caller = endpoint_id();
        let password = "A".repeat(auth::PASSWORD_MAX_LEN + 1);

        let response = handle(
            &state,
            caller,
            Some("test".to_string()),
            &json!({"password": password}),
        )
        .await;

        assert!(!response.ok);
        assert_eq!(response.error.unwrap().code, error_codes::INVALID_REQUEST);
    }

    #[tokio::test]
    async fn failed_logins_are_rate_limited() {
        let (state, _dir) = state_with_dir();
        let caller = endpoint_id();

        for _ in 0..auth::MAX_LOGIN_FAILURES {
            let _ = handle(
                &state,
                caller,
                Some("test".to_string()),
                &json!({"password": "WrongPass-123!"}),
            )
            .await;
        }

        let response = handle(
            &state,
            caller,
            Some("test".to_string()),
            &json!({"password": BOOTSTRAP_TEST_PASSWORD}),
        )
        .await;

        assert!(!response.ok);
        assert_eq!(response.error.unwrap().code, error_codes::RATE_LIMITED);
    }
}
