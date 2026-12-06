//! Error types for `vd-protocol` serialization, storage, networking, and replay.

use thiserror::Error;

/// Errors returned by protocol capture, storage, network resolution, and replay operations.
#[derive(Debug, Error)]
pub enum ProtocolError {
    /// Underlying filesystem or stream I/O failure.
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    /// JSON serialization or deserialization error outside line-numbered capture reading.
    #[error("JSON serialization error: {0}")]
    Serde(#[from] serde_json::Error),

    /// JSON parse error on a specific 1-based line inside a `.jsonl` capture file.
    #[error("failed to parse capture record on line {line}: {source}")]
    ParseLine {
        /// 1-based line number where parsing failed.
        line: usize,
        /// Underlying `serde_json` parse error.
        #[source]
        source: serde_json::Error,
    },

    /// Capture record had an unsupported schema version `v`.
    #[error("unsupported capture schema version {found} (expected {expected})")]
    UnsupportedSchemaVersion {
        /// Schema version found in the record.
        found: u8,
        /// Expected schema version supported by this build.
        expected: u8,
    },

    /// Explicit `WebSocket` target URL failed validation.
    #[error("invalid WebSocket URL `{url}`: {reason}")]
    InvalidWebSocketUrl {
        /// Original URL string supplied by the caller.
        url: String,
        /// Human-readable validation failure reason.
        reason: String,
    },

    /// Failed to determine a usable outbound LAN IPv4 address.
    #[error("failed to detect LAN IPv4 address: {0}")]
    LanIpDetectionFailed(String),

    /// Replay speed factor was non-positive, `NaN`, or infinite.
    #[error("invalid replay speed factor {0}; expected a finite value > 0.0")]
    InvalidReplaySpeed(f64),

    /// Base64 payload inside a `ws_binary` record could not be decoded.
    #[error("base64 decode error: {0}")]
    Base64Decode(#[from] base64::DecodeError),

    /// `WebSocket` client transport or handshake failure.
    #[error("WebSocket error: {0}")]
    WebSocket(String),
}
