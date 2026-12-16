//! Error types for the Scratch API client.

use thiserror::Error;

/// Errors returned by the Scratch API client.
#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum ScapiError {
    /// The request could not be sent or the response body could not be read.
    #[error("network error: {0}")]
    Network(String),
    /// An unexpected HTTP status code.
    #[error("HTTP {status}: {message}")]
    Http {
        /// HTTP status code.
        status: u16,
        /// Short snippet of the response body.
        message: String,
    },
    /// The session is missing or expired. Only reported when Scratch says so plainly (a 401, a
    /// redirect to the login page, or a `/session/` answer without a user).
    #[error("unauthorized: {0}")]
    Unauthorized(String),
    /// The server answered 403. This is *not* proof of an expired session: Scratch sends the
    /// same empty 403 when an account creates projects too quickly. Use
    /// [`ScratchClient::check_auth_error`](crate::ScratchClient::check_auth_error) to find out.
    #[error("forbidden: {0}")]
    Forbidden(String),
    /// The requested resource does not exist.
    #[error("not found: {0}")]
    NotFound(String),
    /// The server rate-limited the request (HTTP 429).
    #[error("rate limited: {0}")]
    RateLimited(String),
    /// The username/password or login response was rejected.
    #[error("login failed: {0}")]
    LoginFailed(String),
    /// The session response or session id is invalid.
    #[error("invalid session: {0}")]
    InvalidSession(String),
    /// The server returned a response with an unexpected shape.
    #[error("invalid response: {0}")]
    InvalidResponse(String),
    /// A project file or `project.json` is malformed or unsupported.
    #[error("invalid project: {0}")]
    InvalidProject(String),
    /// A local I/O error occurred.
    #[error("I/O error: {0}")]
    Io(String),
    /// The transfer was cancelled before it finished.
    #[error("cancelled")]
    Cancelled,
}

impl ScapiError {
    /// Returns `true` when the session is known to be missing or expired, so signing in again
    /// is the fix. A 403 alone doesn't count; see [`Forbidden`](Self::Forbidden).
    pub fn is_auth_error(&self) -> bool {
        matches!(self, Self::Unauthorized(_) | Self::InvalidSession(_))
    }
}

/// Convenience result alias used throughout the crate.
pub type Result<T> = std::result::Result<T, ScapiError>;
