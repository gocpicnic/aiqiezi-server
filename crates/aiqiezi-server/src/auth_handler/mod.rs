/*
  crates/aiqiezi-server/src/auth_handler/mod.rs
  Copyright 2026 aiqiezi. All rights reserved.
  Use of this source code is governed by the AGPL-3.0
  license that can be found in the LICENSE file.
*/

use aiqiezi_proto::{error_codes, Request, Response, PROTOCOL_VERSION};
use iroh::endpoint::Connection;
use iroh::protocol::{AcceptError, ProtocolHandler};
use iroh::EndpointId;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tracing::warn;

use crate::auth::AuthState;

mod commands;

#[derive(Debug, Clone)]
pub struct AuthHandler {
    state: AuthState,
}

impl AuthHandler {
    pub fn new(state: AuthState) -> Self {
        Self { state }
    }
}

impl ProtocolHandler for AuthHandler {
    async fn accept(&self, conn: Connection) -> Result<(), AcceptError> {
        let state = self.state.clone();
        tokio::spawn(async move {
            if let Err(error) = handle_connection(conn, state).await {
                warn!("auth connection error: {error}");
            }
        });
        Ok(())
    }
}

async fn handle_connection(conn: Connection, state: AuthState) -> anyhow::Result<()> {
    let remote_id = conn.remote_id();

    loop {
        let (mut send, recv) = match conn.accept_bi().await {
            Ok(stream) => stream,
            Err(error) => {
                tracing::debug!("auth connection closed: {error}");
                break;
            }
        };

        let mut reader = BufReader::new(recv);
        let mut line = String::new();

        loop {
            line.clear();
            match reader.read_line(&mut line).await {
                Ok(0) => break,
                Ok(_) => {}
                Err(error) => {
                    warn!("failed to read auth request: {error}");
                    break;
                }
            }

            if line.trim().is_empty() {
                continue;
            }

            let response = handle_line(&state, remote_id, &line).await;
            let mut encoded = serde_json::to_vec(&response)
                .map_err(|error| anyhow::anyhow!("encode auth response: {error}"))?;
            encoded.push(b'\n');

            if send.write_all(&encoded).await.is_err() {
                break;
            }
            if send.flush().await.is_err() {
                break;
            }
        }
    }

    Ok(())
}

async fn handle_line(state: &AuthState, remote_id: EndpointId, line: &str) -> Response {
    let request = match serde_json::from_str::<Request>(line.trim()) {
        Ok(request) => request,
        Err(error) => {
            return Response::error(
                None,
                error_codes::INVALID_JSON,
                format!("invalid JSON request: {error}"),
            );
        }
    };

    if request.version != PROTOCOL_VERSION {
        return Response::error(
            request.request_id,
            error_codes::UNSUPPORTED_PROTOCOL,
            format!(
                "unsupported protocol version {}, expected {}",
                request.version, PROTOCOL_VERSION
            ),
        );
    }

    commands::dispatch(state, remote_id, request).await
}

#[cfg(test)]
pub(crate) mod test_support {
    use crate::auth::{AuthState, BOOTSTRAP_TEST_PASSWORD};
    use iroh::{EndpointId, SecretKey};

    pub fn state_with_dir() -> (AuthState, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let state =
            AuthState::load_or_initialize(dir.path(), Some(BOOTSTRAP_TEST_PASSWORD)).unwrap();
        (state, dir)
    }

    pub fn endpoint_id() -> EndpointId {
        SecretKey::generate().public()
    }
}

#[cfg(test)]
mod tests {
    use super::handle_line;
    use super::test_support::{endpoint_id, state_with_dir};
    use aiqiezi_proto::error_codes;

    #[tokio::test]
    async fn malformed_json_is_rejected() {
        let (state, _dir) = state_with_dir();
        let response = handle_line(&state, endpoint_id(), "not-json").await;
        assert!(!response.ok);
        assert_eq!(response.error.unwrap().code, error_codes::INVALID_JSON);
    }

    #[tokio::test]
    async fn unsupported_version_is_rejected() {
        let (state, _dir) = state_with_dir();
        let response = handle_line(
            &state,
            endpoint_id(),
            r#"{"version":999,"command":"login","params":{}}"#,
        )
        .await;
        assert!(!response.ok);
        assert_eq!(
            response.error.unwrap().code,
            error_codes::UNSUPPORTED_PROTOCOL
        );
    }
}
