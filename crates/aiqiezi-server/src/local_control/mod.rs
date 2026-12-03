/*
  crates/aiqiezi-server/src/local_control/mod.rs
  Copyright 2026 aiqiezi. All rights reserved.
  Use of this source code is governed by the AGPL-3.0
  license that can be found in the LICENSE file.
*/

use std::path::{Path, PathBuf};
use std::time::Instant;

use aiqiezi_proto::{error_codes, Request, Response, PROTOCOL_VERSION};
use anyhow::Context;
use iroh::EndpointId;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{UnixListener, UnixStream};
use tracing::{info, warn};

use crate::auth::AuthState;
use crate::db::Database;
use crate::lock::create_runtime_dir;
use crate::media::MediaStore;
use crate::shutdown::Shutdown;

pub mod client;
mod commands;

#[derive(Clone)]
pub struct LocalState {
    pub endpoint_id: EndpointId,
    pub started: Instant,
    pub shutdown: Shutdown,
    pub auth: AuthState,
    pub db: Option<Database>,
    pub media: Option<MediaStore>,
}

impl LocalState {
    pub fn new(
        endpoint_id: EndpointId,
        shutdown: Shutdown,
        auth: AuthState,
        db: Option<Database>,
        media: Option<MediaStore>,
    ) -> Self {
        Self {
            endpoint_id,
            started: Instant::now(),
            shutdown,
            auth,
            db,
            media,
        }
    }
}

pub struct LocalServer {
    listener: UnixListener,
    path: PathBuf,
    state: LocalState,
}

impl LocalServer {
    pub fn bind(path: PathBuf, state: LocalState) -> anyhow::Result<Self> {
        if let Some(parent) = path.parent() {
            create_runtime_dir(parent)?;
        }
        if path.exists() {
            std::fs::remove_file(&path)
                .with_context(|| format!("remove stale local control socket {}", path.display()))?;
        }

        let listener = UnixListener::bind(&path)
            .with_context(|| format!("bind local control socket {}", path.display()))?;
        set_socket_permissions(&path)?;

        Ok(Self {
            listener,
            path,
            state,
        })
    }

    pub async fn serve(self) -> anyhow::Result<()> {
        loop {
            tokio::select! {
                _ = self.state.shutdown.wait() => {
                    info!("local control socket stopping");
                    return Ok(());
                }
                accepted = self.listener.accept() => {
                    match accepted {
                        Ok((stream, _addr)) => {
                            let state = self.state.clone();
                            tokio::spawn(async move {
                                if let Err(error) = handle_connection(stream, state).await {
                                    warn!("local control connection error: {error}");
                                }
                            });
                        }
                        Err(error) => {
                            return Err(error).context("accept local control connection");
                        }
                    }
                }
            }
        }
    }
}

impl Drop for LocalServer {
    fn drop(&mut self) {
        if let Err(error) = std::fs::remove_file(&self.path) {
            if error.kind() != std::io::ErrorKind::NotFound {
                warn!(
                    "failed to remove local control socket {}: {error}",
                    self.path.display()
                );
            }
        }
    }
}

fn set_socket_permissions(path: &Path) -> anyhow::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o660)).with_context(
            || format!("set permissions on local control socket {}", path.display()),
        )?;
    }
    Ok(())
}

async fn handle_connection(stream: UnixStream, state: LocalState) -> anyhow::Result<()> {
    let (read_half, mut write_half) = stream.into_split();
    let mut reader = BufReader::new(read_half);
    let mut line = String::new();
    let bytes = reader
        .read_line(&mut line)
        .await
        .context("read local control request")?;
    if bytes == 0 {
        return Ok(());
    }

    let (response, shutdown_after_response) = handle_line(&state, &line).await;
    let mut encoded = serde_json::to_vec(&response)
        .map_err(|error| anyhow::anyhow!("encode local control response: {error}"))?;
    encoded.push(b'\n');
    write_half
        .write_all(&encoded)
        .await
        .context("write local control response")?;
    write_half
        .flush()
        .await
        .context("flush local control response")?;

    if shutdown_after_response {
        state.shutdown.trigger();
    }

    Ok(())
}

async fn handle_line(state: &LocalState, line: &str) -> (Response, bool) {
    let request = match serde_json::from_str::<Request>(line.trim()) {
        Ok(request) => request,
        Err(error) => {
            return (
                Response::error(
                    None,
                    error_codes::INVALID_REQUEST,
                    format!("invalid JSON request: {error}"),
                ),
                false,
            );
        }
    };

    if request.version != PROTOCOL_VERSION {
        return (
            Response::error(
                request.request_id,
                error_codes::UNSUPPORTED_PROTOCOL,
                format!(
                    "unsupported protocol version {}, expected {}",
                    request.version, PROTOCOL_VERSION
                ),
            ),
            false,
        );
    }

    commands::dispatch(state, request).await
}

#[cfg(test)]
pub(crate) mod test_support {
    use super::LocalState;
    use crate::auth::{AuthState, BOOTSTRAP_TEST_PASSWORD};
    use crate::shutdown::Shutdown;
    use aiqiezi_proto::PROTOCOL_VERSION;
    use std::time::Instant;

    pub fn state_with_dir() -> (LocalState, tempfile::TempDir) {
        let key = iroh::SecretKey::generate();
        let auth_dir = tempfile::tempdir().unwrap();
        let auth =
            AuthState::load_or_initialize(auth_dir.path(), Some(BOOTSTRAP_TEST_PASSWORD)).unwrap();
        (
            LocalState {
                endpoint_id: key.public(),
                started: Instant::now(),
                shutdown: Shutdown::new(),
                auth,
                db: None,
                media: None,
            },
            auth_dir,
        )
    }

    pub fn state() -> LocalState {
        state_with_dir().0
    }

    pub fn request(command: &str) -> String {
        format!(r#"{{"version":{PROTOCOL_VERSION},"command":"{command}"}}"#)
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::{request, state};
    use super::{handle_line, LocalServer};
    use aiqiezi_proto::{error_codes, Response};
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    #[tokio::test]
    async fn malformed_json_is_invalid_request() {
        let (response, _) = handle_line(&state(), "not-json").await;
        assert!(!response.ok);
        assert_eq!(response.error.unwrap().code, error_codes::INVALID_REQUEST);
    }

    #[tokio::test]
    async fn unknown_command_is_invalid_request() {
        let (response, _) = handle_line(&state(), &request("unknown")).await;
        assert!(!response.ok);
        assert_eq!(response.error.unwrap().code, error_codes::INVALID_REQUEST);
    }

    #[tokio::test]
    async fn stale_socket_is_replaced() {
        use crate::lock::create_runtime_dir;
        use std::os::unix::fs::FileTypeExt;

        let root = tempfile::tempdir().unwrap();
        create_runtime_dir(root.path()).unwrap();
        let socket_path = root.path().join("local.sock");
        std::fs::write(&socket_path, b"stale").unwrap();

        let server = LocalServer::bind(socket_path.clone(), state()).unwrap();
        let file_type = std::fs::metadata(&socket_path).unwrap().file_type();
        assert!(file_type.is_socket());

        drop(server);
        assert!(!socket_path.exists());
    }

    #[tokio::test]
    async fn socket_serves_a_request_and_has_secure_permissions() {
        use std::os::unix::fs::PermissionsExt;

        let root = tempfile::tempdir().unwrap();
        let socket_path = root.path().join("local.sock");
        let state = state();
        let endpoint_id = state.endpoint_id;
        let shutdown = state.shutdown.clone();
        let server = LocalServer::bind(socket_path.clone(), state).unwrap();

        let mode = std::fs::metadata(&socket_path)
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o660);

        let task = tokio::spawn(server.serve());
        let stream = tokio::net::UnixStream::connect(&socket_path).await.unwrap();
        let (read_half, mut write_half) = stream.into_split();
        write_half
            .write_all(request("status").as_bytes())
            .await
            .unwrap();
        write_half.write_all(b"\n").await.unwrap();
        write_half.flush().await.unwrap();

        let mut reader = BufReader::new(read_half);
        let mut line = String::new();
        reader.read_line(&mut line).await.unwrap();
        let response: Response = serde_json::from_str(&line).unwrap();
        assert!(response.ok);
        assert_eq!(
            response.data.unwrap()["endpoint_id"],
            endpoint_id.to_string()
        );

        shutdown.trigger();
        task.await.unwrap().unwrap();
        assert!(!socket_path.exists());
    }
}
