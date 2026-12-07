/*
  crates/aiqiezi-server/src/local_control/commands/set_password.rs
  Copyright 2026 aiqiezi. All rights reserved.
  Use of this source code is governed by the AGPL-3.0
  license that can be found in the LICENSE file.
*/

use aiqiezi_proto::{error_codes, Response};
use serde_json::{json, Value};
use tracing::info;

use crate::auth;
use crate::local_control::LocalState;

pub(super) async fn handle(
    state: &LocalState,
    request_id: Option<String>,
    params: &Value,
) -> Response {
    let old_password = match string_param(params, "old_password") {
        Some(password) if password_input_is_bounded(password) => password.to_string(),
        _ => {
            return Response::error(
                request_id,
                error_codes::INVALID_REQUEST,
                "set-password requires a non-empty old_password within the length limit",
            );
        }
    };
    let new_password = match string_param(params, "new_password") {
        Some(password) if password_input_is_bounded(password) => password.to_string(),
        _ => {
            return Response::error(
                request_id,
                error_codes::INVALID_REQUEST,
                "set-password requires a non-empty new_password within the length limit",
            );
        }
    };
    let keep_clients = match params.get("keep_clients") {
        None => false,
        Some(Value::Bool(value)) => *value,
        Some(_) => {
            return Response::error(
                request_id,
                error_codes::INVALID_REQUEST,
                "keep_clients must be a boolean",
            );
        }
    };

    let verified = match state.auth.verify_password(old_password.clone()).await {
        Ok(verified) => verified,
        Err(message) => {
            return Response::error(request_id, error_codes::INTERNAL, message);
        }
    };

    if !verified {
        return Response::error(
            request_id,
            error_codes::INVALID_CREDENTIALS,
            "invalid current password",
        );
    }

    if old_password == new_password {
        return Response::error(
            request_id,
            error_codes::PASSWORD_UNCHANGED,
            "new password must differ from the current password",
        );
    }

    if let Err(message) = auth::validate_password_strength(&new_password) {
        return Response::error(request_id, error_codes::WEAK_PASSWORD, message);
    }

    let new_hash = match state.auth.hash_password(new_password).await {
        Ok(hash) => hash,
        Err(message) => {
            return Response::error(
                request_id,
                error_codes::INTERNAL,
                format!("failed to hash password: {message}"),
            );
        }
    };

    if let Err(error) = state.auth.reset_password(new_hash, keep_clients).await {
        return Response::error(
            request_id,
            error_codes::INTERNAL,
            format!("failed to store new password: {error}"),
        );
    }

    state.auth.clear_all_login_failures();
    info!(
        keep_clients,
        "server password changed via local control socket"
    );
    Response::success(
        request_id,
        json!({
            "message": if keep_clients {
                "password changed; existing clients remain authorized"
            } else {
                "password changed; all clients must authenticate again"
            },
            "password_changed": true,
            "keep_clients": keep_clients,
            "enabled_clients": state.auth.client_count(),
            "password_change_required": false,
        }),
    )
}

fn string_param<'a>(params: &'a Value, name: &str) -> Option<&'a str> {
    params.get(name).and_then(Value::as_str)
}

fn password_input_is_bounded(password: &str) -> bool {
    !password.is_empty() && password.chars().count() <= auth::PASSWORD_MAX_LEN
}

#[cfg(test)]
mod tests {
    use super::handle;
    use crate::auth::{verify_password_hash, BOOTSTRAP_TEST_PASSWORD};
    use crate::local_control::test_support::state_with_dir;
    use aiqiezi_proto::error_codes;
    use serde_json::json;

    const NEW_PASSWORD: &str = "NewPass-456!";

    #[tokio::test]
    async fn set_password_clears_clients_and_updates_hash() {
        let (state, _dir) = state_with_dir();
        let client = iroh::SecretKey::generate().public();
        state
            .auth
            .enroll_client_if_revision(client, state.auth.password_revision())
            .await
            .unwrap();
        assert_eq!(state.auth.client_count(), 1);

        let response = handle(
            &state,
            Some("test".to_string()),
            &json!({
                "old_password": BOOTSTRAP_TEST_PASSWORD,
                "new_password": NEW_PASSWORD,
            }),
        )
        .await;

        assert!(response.ok, "{:?}", response.error);
        let encoded = serde_json::to_string(&response).unwrap();
        assert!(!encoded.contains(NEW_PASSWORD));
        assert!(!encoded.contains(BOOTSTRAP_TEST_PASSWORD));
        let data = response.data.unwrap();
        assert_eq!(data["password_changed"], true);
        assert_eq!(data["keep_clients"], false);
        assert_eq!(data["enabled_clients"], 0);
        assert_eq!(data["password_change_required"], false);
        assert!(data.get("password_hash").is_none());
        assert!(!state.auth.must_change_password());
        assert_eq!(state.auth.client_count(), 0);
        assert!(verify_password_hash(
            &state.auth.password_hash(),
            NEW_PASSWORD
        ));
        assert!(!verify_password_hash(
            &state.auth.password_hash(),
            BOOTSTRAP_TEST_PASSWORD
        ));
    }

    #[tokio::test]
    async fn set_password_can_keep_clients() {
        let (state, _dir) = state_with_dir();
        let client = iroh::SecretKey::generate().public();
        state
            .auth
            .enroll_client_if_revision(client, state.auth.password_revision())
            .await
            .unwrap();

        let response = handle(
            &state,
            Some("test".to_string()),
            &json!({
                "old_password": BOOTSTRAP_TEST_PASSWORD,
                "new_password": NEW_PASSWORD,
                "keep_clients": true,
            }),
        )
        .await;

        assert!(response.ok, "{:?}", response.error);
        assert_eq!(response.data.unwrap()["enabled_clients"], 1);
        assert!(state.auth.is_client_allowed(&client));
        assert_eq!(state.auth.client_count(), 1);
    }

    #[tokio::test]
    async fn set_password_rejects_wrong_current_password() {
        let (state, _dir) = state_with_dir();

        let response = handle(
            &state,
            Some("test".to_string()),
            &json!({
                "old_password": "WrongPass-123!",
                "new_password": NEW_PASSWORD,
            }),
        )
        .await;

        assert!(!response.ok);
        assert_eq!(
            response.error.unwrap().code,
            error_codes::INVALID_CREDENTIALS
        );
        assert!(verify_password_hash(
            &state.auth.password_hash(),
            BOOTSTRAP_TEST_PASSWORD
        ));
    }

    #[tokio::test]
    async fn set_password_rejects_unchanged_password() {
        let (state, _dir) = state_with_dir();

        let response = handle(
            &state,
            Some("test".to_string()),
            &json!({
                "old_password": BOOTSTRAP_TEST_PASSWORD,
                "new_password": BOOTSTRAP_TEST_PASSWORD,
            }),
        )
        .await;

        assert!(!response.ok);
        assert_eq!(
            response.error.unwrap().code,
            error_codes::PASSWORD_UNCHANGED
        );
    }

    #[tokio::test]
    async fn set_password_rejects_weak_password_and_missing_params() {
        let (state, _dir) = state_with_dir();

        let response = handle(
            &state,
            Some("test".to_string()),
            &json!({
                "old_password": BOOTSTRAP_TEST_PASSWORD,
                "new_password": "short",
            }),
        )
        .await;
        assert!(!response.ok);
        assert_eq!(response.error.unwrap().code, error_codes::WEAK_PASSWORD);

        let response = handle(
            &state,
            Some("test".to_string()),
            &json!({"old_password": BOOTSTRAP_TEST_PASSWORD}),
        )
        .await;
        assert!(!response.ok);
        assert_eq!(response.error.unwrap().code, error_codes::INVALID_REQUEST);
    }
}
