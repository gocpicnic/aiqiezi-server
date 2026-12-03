/*
  crates/aiqiezi-server/src/json_handler/mod.rs
  Copyright 2026 aiqiezi. All rights reserved.
  Use of this source code is governed by the AGPL-3.0
  license that can be found in the LICENSE file.
*/

use std::fmt;
use std::sync::Arc;
use std::time::Instant;

use aiqiezi_proto::{error_codes, Request, Response, PROTOCOL_VERSION};
use iroh::endpoint::Connection;
use iroh::protocol::{AcceptError, ProtocolHandler};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::Notify;
use tracing::{debug, warn};

use crate::db::Database;
use crate::media::MediaStore;

mod commands;

#[derive(Clone)]
pub(crate) struct JsonState {
    pub(crate) endpoint_id: iroh::EndpointId,
    pub(crate) started: Instant,
    pub(crate) db: Option<Database>,
    pub(crate) media: Option<MediaStore>,
    pub(crate) endpoint: Option<iroh::Endpoint>,
    pub(crate) download_notify: Arc<Notify>,
}

impl JsonState {
    pub(crate) fn with_download_notify(
        endpoint: iroh::Endpoint,
        db: Option<Database>,
        media: Option<MediaStore>,
        download_notify: Arc<Notify>,
    ) -> Self {
        Self {
            endpoint_id: endpoint.id(),
            started: Instant::now(),
            db,
            media,
            endpoint: Some(endpoint),
            download_notify,
        }
    }
}

impl fmt::Debug for JsonState {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("JsonState")
            .field("endpoint_id", &self.endpoint_id)
            .field("started", &self.started)
            .field("db", &self.db.is_some())
            .field("media", &self.media.is_some())
            .field("endpoint", &self.endpoint.as_ref().map(iroh::Endpoint::id))
            .finish()
    }
}

#[derive(Debug, Clone)]
pub struct JsonHandler {
    state: JsonState,
}

impl JsonHandler {
    #[cfg(test)]
    pub fn new(endpoint: iroh::Endpoint, db: Option<Database>, media: Option<MediaStore>) -> Self {
        Self::with_download_notify(endpoint, db, media, Arc::new(Notify::new()))
    }

    pub fn with_download_notify(
        endpoint: iroh::Endpoint,
        db: Option<Database>,
        media: Option<MediaStore>,
        download_notify: Arc<Notify>,
    ) -> Self {
        Self {
            state: JsonState::with_download_notify(endpoint, db, media, download_notify),
        }
    }

    async fn handle_line(&self, remote_id: iroh::EndpointId, line: &str) -> Response {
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

        commands::dispatch(&self.state, remote_id, request).await
    }

    async fn serve(&self, conn: Connection, remote_id: iroh::EndpointId) -> anyhow::Result<()> {
        loop {
            let (mut send, recv) = match conn.accept_bi().await {
                Ok(stream) => stream,
                Err(error) => {
                    debug!("JSON connection closed: {error}");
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
                        warn!("failed to read JSON request: {error}");
                        break;
                    }
                }

                let response = self.handle_line(remote_id, &line).await;
                let mut encoded = serde_json::to_vec(&response)
                    .map_err(|error| anyhow::anyhow!("encode JSON response: {error}"))?;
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
}

impl ProtocolHandler for JsonHandler {
    async fn accept(&self, conn: Connection) -> Result<(), AcceptError> {
        let handler = self.clone();
        let remote_id = conn.remote_id();
        tokio::spawn(async move {
            if let Err(error) = handler.serve(conn, remote_id).await {
                warn!("JSON handler error: {error}");
            }
        });
        Ok(())
    }
}

#[cfg(test)]
pub(crate) mod test_support {
    use super::JsonState;
    use std::time::Instant;

    pub fn state() -> JsonState {
        JsonState {
            endpoint_id: iroh::SecretKey::generate().public(),
            started: Instant::now(),
            db: None,
            media: None,
            endpoint: None,
            download_notify: std::sync::Arc::new(tokio::sync::Notify::new()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::state;
    use super::JsonHandler;
    use aiqiezi_proto::{error_codes, Response, ALPN_JSON, PROTOCOL_VERSION};
    use iroh::endpoint::presets;
    use iroh::protocol::Router;
    use iroh::{Endpoint, RelayMode};
    use std::net::SocketAddr;
    use std::time::Duration;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    fn handler() -> JsonHandler {
        JsonHandler { state: state() }
    }

    fn remote_id() -> iroh::EndpointId {
        iroh::SecretKey::generate().public()
    }

    fn request(command: &str) -> String {
        format!(r#"{{"version":{PROTOCOL_VERSION},"command":"{command}"}}"#)
    }

    #[tokio::test]
    async fn unknown_command_is_rejected() {
        let response = handler()
            .handle_line(remote_id(), &request("unknown"))
            .await;
        assert!(!response.ok);
        assert_eq!(response.error.unwrap().code, error_codes::UNKNOWN_COMMAND);
    }

    #[tokio::test]
    async fn malformed_json_is_rejected() {
        let response = handler().handle_line(remote_id(), "not-json").await;
        assert!(!response.ok);
        assert_eq!(response.error.unwrap().code, error_codes::INVALID_JSON);
    }

    #[tokio::test]
    async fn unsupported_version_is_rejected() {
        let response = handler()
            .handle_line(remote_id(), r#"{"version":999,"command":"server-info"}"#)
            .await;
        assert!(!response.ok);
        assert_eq!(
            response.error.unwrap().code,
            error_codes::UNSUPPORTED_PROTOCOL
        );
    }

    async fn test_endpoint() -> Endpoint {
        Endpoint::builder(presets::Minimal)
            .relay_mode(RelayMode::Disabled)
            .bind_addr("127.0.0.1:0".parse::<SocketAddr>().unwrap())
            .unwrap()
            .bind()
            .await
            .unwrap()
    }

    #[test]
    fn json_lines_work_over_iroh() {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .unwrap();

        runtime.block_on(async {
            let server_endpoint = test_endpoint().await;
            let router = Router::builder(server_endpoint.clone())
                .accept(
                    ALPN_JSON,
                    JsonHandler::new(server_endpoint.clone(), None, None),
                )
                .spawn();

            let client = test_endpoint().await;
            let response = tokio::time::timeout(Duration::from_secs(10), async {
                let conn = client
                    .connect(server_endpoint.addr(), ALPN_JSON)
                    .await
                    .unwrap();

                let (mut send, recv) = conn.open_bi().await.unwrap();
                send.write_all(request("server-info").as_bytes())
                    .await
                    .unwrap();
                send.write_all(b"\n").await.unwrap();
                send.flush().await.unwrap();

                let mut reader = BufReader::new(recv);
                let mut line = String::new();
                reader.read_line(&mut line).await.unwrap();
                serde_json::from_str::<Response>(&line).unwrap()
            })
            .await
            .expect("JSON request timed out");

            assert!(response.ok);
            assert_eq!(
                response.data.unwrap()["endpoint_id"],
                server_endpoint.id().to_string()
            );

            client.close().await;
            router.shutdown().await.unwrap();
            server_endpoint.close().await;
        });
    }
}
