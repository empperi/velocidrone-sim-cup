//! Typed error variants returned by persistence and transport sinks.

use thiserror::Error;

/// Error returned by persistence checkpoints, the local live server, or Firebase RTDB sync.
#[derive(Debug, Error)]
pub enum SinkError {
    /// Filesystem or socket I/O failure.
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    /// JSON serialization or deserialization failure.
    #[error("JSON serialization error: {0}")]
    Json(#[from] serde_json::Error),

    /// Outbound HTTP client or transport failure.
    #[error("HTTP request failed: {0}")]
    Http(#[from] reqwest::Error),

    /// Invalid sink configuration (such as a malformed Firebase database URL).
    #[error("invalid sink configuration: {0}")]
    InvalidConfig(String),

    /// Non-success HTTP response returned by a remote endpoint.
    #[error("HTTP request returned status {status}: {body}")]
    HttpStatus {
        /// HTTP status code returned by the server.
        status: u16,
        /// Response body text returned by the server.
        body: String,
    },

    /// Failure binding or inspecting the local HTTP/WebSocket server listener.
    #[error("failed to bind local server: {0}")]
    ServerBind(String),
}
