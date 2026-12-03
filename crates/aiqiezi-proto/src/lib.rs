/*
  crates/aiqiezi-proto/src/lib.rs
  Copyright 2026 aiqiezi. All rights reserved.
  Use of this source code is governed by the AGPL-3.0
  license that can be found in the LICENSE file.
*/

//! Shared protocol types for aiqiezi clients and the server.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The wire protocol version.
pub const PROTOCOL_VERSION: u16 = 2;

/// ALPN used for JSON control and metadata requests.
pub const ALPN_JSON: &[u8] = b"/aiqiezi-json/1";

/// ALPN used for bootstrap login and password changes.
pub const ALPN_AUTH: &[u8] = b"/aiqiezi-auth/1";

/// JSON command used to import a file or folder.
pub const COMMAND_IMPORT: &str = "import";

/// JSON command used to request server health and storage diagnostics.
pub const COMMAND_SERVER_CHECK: &str = "server-check";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImportKind {
    File,
    Folder,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImportAction {
    Skip,
    Register,
    Upload,
    Queued,
    Create,
    Conflict,
    ParentMissing,
}

/// Parameters for one `import` request.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ImportParams {
    pub kind: ImportKind,
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_hash: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size_bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mime_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_created_at_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_modified_at_ms: Option<i64>,
    #[serde(default)]
    pub check_only: bool,
}

/// Result of one `import` request.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ImportResult {
    pub action: ImportAction,
    pub executed: bool,
    pub transferred: bool,
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asset_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vfs_node_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_hash: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size_bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub existing_content_hash: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

pub mod error_codes {
    pub const INVALID_REQUEST: &str = "invalid_request";
    pub const INVALID_JSON: &str = "invalid_json";
    pub const UNSUPPORTED_PROTOCOL: &str = "unsupported_protocol";
    pub const UNKNOWN_COMMAND: &str = "unknown_command";
    pub const NOT_FOUND: &str = "not_found";
    pub const CONFLICT: &str = "conflict";
    pub const DATABASE_UNAVAILABLE: &str = "database_unavailable";
    pub const MIGRATIONS_PENDING: &str = "migrations_pending";
    pub const STORAGE_UNAVAILABLE: &str = "storage_unavailable";
    pub const ENDPOINT_UNAVAILABLE: &str = "endpoint_unavailable";
    pub const SHUTTING_DOWN: &str = "shutting_down";
    pub const INTERNAL: &str = "internal";
    pub const INVALID_CREDENTIALS: &str = "invalid_credentials";
    pub const PASSWORD_CHANGE_REQUIRED: &str = "password_change_required";
    pub const WEAK_PASSWORD: &str = "weak_password";
    pub const PASSWORD_UNCHANGED: &str = "password_unchanged";
    pub const RATE_LIMITED: &str = "rate_limited";
    pub const AUTH_UNAVAILABLE: &str = "auth_unavailable";
}

/// One JSON Lines request.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Request {
    #[serde(default)]
    pub version: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
    pub command: String,
    #[serde(default)]
    pub params: Value,
}

/// One JSON Lines response.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Response {
    pub version: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<ErrorInfo>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrorInfo {
    pub code: String,
    pub message: String,
}

impl Response {
    pub fn success(request_id: Option<String>, data: Value) -> Self {
        Self {
            version: PROTOCOL_VERSION,
            request_id,
            ok: true,
            data: Some(data),
            error: None,
        }
    }

    pub fn error(request_id: Option<String>, code: &str, message: impl Into<String>) -> Self {
        Self {
            version: PROTOCOL_VERSION,
            request_id,
            ok: false,
            data: None,
            error: Some(ErrorInfo {
                code: code.to_string(),
                message: message.into(),
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{error_codes, Request, Response, PROTOCOL_VERSION};
    use serde_json::json;

    #[test]
    fn request_round_trip() {
        let request = Request {
            version: PROTOCOL_VERSION,
            request_id: Some("req-1".to_string()),
            command: "server-info".to_string(),
            params: json!({"value": 1}),
        };

        let encoded = serde_json::to_string(&request).unwrap();
        let decoded: Request = serde_json::from_str(&encoded).unwrap();

        assert_eq!(decoded, request);
    }

    #[test]
    fn success_response_round_trip() {
        let response = Response::success(Some("req-1".to_string()), json!({"ok": true}));
        let encoded = serde_json::to_string(&response).unwrap();
        let decoded: Response = serde_json::from_str(&encoded).unwrap();

        assert_eq!(decoded, response);
        assert!(decoded.ok);
        assert!(decoded.error.is_none());
    }

    #[test]
    fn error_response_round_trip() {
        let response = Response::error(
            Some("req-1".to_string()),
            error_codes::UNKNOWN_COMMAND,
            "unknown command",
        );
        let encoded = serde_json::to_string(&response).unwrap();
        let decoded: Response = serde_json::from_str(&encoded).unwrap();

        assert_eq!(decoded, response);
        assert!(!decoded.ok);
        assert_eq!(decoded.error.unwrap().code, error_codes::UNKNOWN_COMMAND);
    }

    #[test]
    fn request_params_default_to_null() {
        let request: Request = serde_json::from_str(&format!(
            r#"{{"version":{},"command":"status"}}"#,
            PROTOCOL_VERSION
        ))
        .unwrap();

        assert_eq!(request.version, PROTOCOL_VERSION);
        assert_eq!(request.request_id, None);
        assert_eq!(request.params, serde_json::Value::Null);
    }

    #[test]
    fn import_params_round_trip() {
        let params = super::ImportParams {
            kind: super::ImportKind::File,
            path: "/2024/photo.jpg".to_string(),
            content_hash: Some("a".repeat(64)),
            size_bytes: Some(123),
            mime_type: Some("image/jpeg".to_string()),
            source_created_at_ms: Some(1),
            source_modified_at_ms: Some(2),
            check_only: false,
        };

        let encoded = serde_json::to_string(&params).unwrap();
        let decoded: super::ImportParams = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded, params);
    }

    #[test]
    fn import_result_round_trip() {
        let result = super::ImportResult {
            action: super::ImportAction::Upload,
            executed: true,
            transferred: true,
            path: "/2024/photo.jpg".to_string(),
            asset_id: Some("asset".to_string()),
            vfs_node_id: Some("node".to_string()),
            content_hash: Some("hash".to_string()),
            size_bytes: Some(123),
            existing_content_hash: None,
            message: None,
        };

        let encoded = serde_json::to_string(&result).unwrap();
        let decoded: super::ImportResult = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded, result);
    }
}
