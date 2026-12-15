//! Session and account status types.

use std::io::Read;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use flate2::read::ZlibDecoder;
use serde_json::Value;

use crate::client::ScratchClient;
use crate::error::{Result, ScapiError};

/// Decoded information embedded in a Scratch `scratchsessionsid` cookie.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DecodedSession {
    /// X-token used for authenticated API requests, when present.
    pub token: Option<String>,
    /// Username embedded in the session payload, when present.
    pub username: Option<String>,
    /// Numeric Scratch user id embedded in the payload, when present.
    pub user_id: Option<u64>,
}

/// Decodes the first (base64 + zlib) component of a Scratch session id.
///
/// Fails only when the session id cannot be decoded or does not contain JSON.
pub fn decode_session_id(session_id: &str) -> Result<DecodedSession> {
    let first = session_id
        .trim()
        .trim_matches(|c| c == '"' || c == '.')
        .split(':')
        .next()
        .ok_or_else(|| ScapiError::InvalidSession("empty session id".into()))?;
    let trimmed = first.trim_end_matches('=');
    let compressed = URL_SAFE_NO_PAD
        .decode(trimmed)
        .map_err(|e| ScapiError::InvalidSession(format!("invalid base64 in session id: {e}")))?;
    let mut decoder = ZlibDecoder::new(compressed.as_slice());
    let mut decompressed = Vec::new();
    decoder
        .read_to_end(&mut decompressed)
        .map_err(|e| ScapiError::InvalidSession(format!("invalid zlib in session id: {e}")))?;
    let value: Value = serde_json::from_slice(&decompressed)
        .map_err(|e| ScapiError::InvalidSession(format!("invalid JSON in session id: {e}")))?;
    let obj = value
        .as_object()
        .ok_or_else(|| ScapiError::InvalidSession("session payload is not an object".into()))?;
    Ok(DecodedSession {
        token: opt_string(obj.get("token")),
        username: opt_string(obj.get("username")),
        user_id: obj.get("_auth_user_id").and_then(value_to_u64),
    })
}

/// Account information returned by `GET /session/`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SessionInfo {
    /// Numeric Scratch user id.
    pub user_id: u64,
    /// Scratch username.
    pub username: String,
    /// X-token returned by the session endpoint, if any.
    pub token: Option<String>,
    /// Account email address, if exposed.
    pub email: Option<String>,
    /// Whether the account is a Scratch Team member.
    pub scratchteam: bool,
    /// Whether the account is banned.
    pub banned: bool,
}

impl SessionInfo {
    /// Parses a `GET /session/` JSON payload.
    pub(crate) fn from_json(value: &Value) -> Result<Self> {
        let root = value.as_object().ok_or_else(|| {
            ScapiError::InvalidSession("session response is not an object".into())
        })?;
        let user = root
            .get("user")
            .and_then(Value::as_object)
            .ok_or_else(|| ScapiError::InvalidSession("session response has no user".into()))?;
        let permissions = root.get("permissions").and_then(Value::as_object);
        Ok(Self {
            user_id: user.get("id").and_then(value_to_u64).unwrap_or(0),
            username: user
                .get("username")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            token: opt_string(user.get("token")),
            email: opt_string(user.get("email")),
            scratchteam: permissions
                .and_then(|p| p.get("scratchteam"))
                .and_then(value_to_bool)
                .unwrap_or(false),
            banned: user
                .get("banned")
                .and_then(value_to_bool)
                .or_else(|| root.get("banned").and_then(value_to_bool))
                .unwrap_or(false),
        })
    }
}

/// A validated account session returned by login or session lookup.
#[derive(Clone, Debug)]
pub struct AccountSession {
    /// Configured client carrying the session cookie.
    pub client: ScratchClient,
    /// Raw `scratchsessionsid` cookie value.
    pub session_id: String,
    /// Account details from `GET /session/`.
    pub info: SessionInfo,
}

fn opt_string(value: Option<&Value>) -> Option<String> {
    match value {
        Some(Value::String(s)) if !s.is_empty() => Some(s.clone()),
        Some(Value::Number(n)) => Some(n.to_string()),
        _ => None,
    }
}

fn value_to_u64(value: &Value) -> Option<u64> {
    match value {
        Value::Number(n) => n
            .as_u64()
            .or_else(|| n.as_f64().filter(|f| *f >= 0.0).map(|f| f as u64)),
        Value::String(s) => s.trim().parse::<u64>().ok(),
        _ => None,
    }
}

fn value_to_bool(value: &Value) -> Option<bool> {
    match value {
        Value::Bool(b) => Some(*b),
        Value::Number(n) => Some(n.as_i64().unwrap_or(0) != 0),
        Value::String(s) => match s.trim().to_ascii_lowercase().as_str() {
            "true" | "1" => Some(true),
            "false" | "0" | "" => Some(false),
            _ => None,
        },
        _ => None,
    }
}
