/*
  crates/aiqiezi-server/src/auth_handler/commands/change_password.rs
  Copyright 2026 aiqiezi. All rights reserved.
  Use of this source code is governed by the AGPL-3.0
  license that can be found in the LICENSE file.
*/

use aiqiezi_proto::{error_codes, Response};
use iroh::EndpointId;
use serde_json::{json, Value};
use tracing::info;

use crate::auth::{self, AuthState};

use super::{password_input_is_bounded, string_param};

pub(super) async fn handle(
    state: &AuthState,
    remote_id: EndpointId,
    request_id: Option<String>,
    params: &Value,
) -> Response {
    let old_password = match string_param(params, "old_password") {
        Some(password) if password_input_is_bounded(password) => password.to_string(),
        _ => {
            return Response::error(
                request_id,
                error_codes::INVALID_REQUEST,
                "change-password requires a non-empty old_password within the length limit",
            );
        }
    };
    let new_password = match string_param(params, "new_password") {
        Some(password) if password_input_is_bounded(password) => password.to_string(),
        _ => {
            return Response::error(
                request_id,
                error_codes::INVALID_REQUEST,
                "change-password requires a non-empty new_password within the length limit",
            );
        }
    };

    if let Some(retry_after) = state.login_retry_after(&remote_id) {
        return Response::error(
            request_id,
            error_codes::RATE_LIMITED,
            format!("too many failed authentication attempts; retry in {retry_after}s"),
        );
    }

    let verified = match state.verify_password(old_password.clone()).await {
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
            "invalid old password",
        );
    }

    if old_password == new_password {
        return Response::error(
            request_id,
            error_codes::PASSWORD_UNCHANGED,
            "new password must differ from the old password",
        );
    }

    if let Err(message) = auth::validate_password_strength(&new_password) {
        return Response::error(request_id, error_codes::WEAK_PASSWORD, message);
    }

    let new_hash = match state.hash_password(new_password).await {
        Ok(hash) => hash,
        Err(message) => {
            return Response::error(
                request_id,
                error_codes::INTERNAL,
                format!("failed to hash password: {message}"),
            );
        }
    };

    if let Err(error) = state.change_password(new_hash, remote_id).await {
        return Response::error(
            request_id,
            error_codes::INTERNAL,
            format!("failed to store new password: {error}"),
        );
    }

    state.clear_login_failures(&remote_id);
    info!("password changed and client enrolled: {remote_id}");
    Response::success(
        request_id,
        json!({
            "authenticated": true,
            "endpoint_id": remote_id.to_string(),
            "password_changed": true,
            "password_change_required": false,
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::handle;
    use crate::auth::BOOTSTRAP_TEST_PASSWORD;
    use crate::auth_handler::test_support::{endpoint_id, state_with_dir};
    use aiqiezi_proto::error_codes;
    use serde_json::json;

    use super::super::login;

    const NEW_PASSWORD: &str = "NewPass-456!";

    #[tokio::test]
    async fn change_password_enrolls_and_allows_login() {
        let (state, _dir) = state_with_dir();
        let caller = endpoint_id();

        let response = handle(
            &state,
            caller,
            Some("test".to_string()),
            &json!({
                "old_password": BOOTSTRAP_TEST_PASSWORD,
                "new_password": NEW_PASSWORD,
            }),
        )
        .await;
        assert!(response.ok, "{:?}", response.error);
        assert!(state.is_client_allowed(&caller));
        assert!(!state.must_change_password());

        let response = login::handle(
            &state,
            caller,
            Some("test".to_string()),
            &json!({"password": NEW_PASSWORD}),
        )
        .await;
        assert!(response.ok, "{:?}", response.error);
        assert_eq!(response.data.unwrap()["authenticated"], true)
    }

    #[tokio::test]
    async fn weak_new_password_is_rejected() {
        let (state, _dir) = state_with_dir();
        let caller = endpoint_id();

        let response = handle(
            &state,
            caller,
            Some("test".to_string()),
            &json!({
                "old_password": BOOTSTRAP_TEST_PASSWORD,
                "new_password": "short",
            }),
        )
        .await;

        assert!(!response.ok);
        assert_eq!(response.error.unwrap().code, error_codes::WEAK_PASSWORD);
    }
}
