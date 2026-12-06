//! Versioned `.jsonl` capture envelope types and pure builders/validators.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde::{Deserialize, Serialize};
use vd_types::time::{ElapsedMicros, UnixMicros};

use crate::error::ProtocolError;

/// Current `.jsonl` capture envelope schema version (`"v": 1`).
pub const CAPTURE_SCHEMA_VERSION: u8 = 1;

/// Single line-delimited record persisted in a `.jsonl` capture file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CaptureRecord {
    /// Schema version number (must equal [`CAPTURE_SCHEMA_VERSION`]).
    pub v: u8,
    /// Monotonically increasing 0-based sequence number within a capture session.
    pub seq: u64,
    /// Wall-clock timestamp sampled when the event was recorded.
    pub ts_unix_us: UnixMicros,
    /// Elapsed microseconds since the capture session began.
    pub elapsed_us: ElapsedMicros,
    /// Recorded session lifecycle, marker, or `WebSocket` frame payload.
    pub event: CaptureEvent,
}

/// Internally tagged event payload stored inside [`CaptureRecord::event`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CaptureEvent {
    /// Capture session initialized before dialing the target `WebSocket`.
    SessionStarted {
        /// Target `WebSocket` URL being captured.
        target_url: String,
        /// CLI version string recording the session.
        cli_version: String,
    },
    /// `WebSocket` handshake succeeded against `remote_addr`.
    Connected {
        /// Resolved peer address or endpoint identifier.
        remote_addr: String,
    },
    /// Raw UTF-8 text `WebSocket` frame preserved byte-for-byte without parsing.
    WsText {
        /// Verbatim unparsed text payload.
        raw: String,
    },
    /// Binary `WebSocket` frame encoded losslessly as standard base64.
    WsBinary {
        /// Standard base64-encoded frame payload.
        base64: String,
    },
    /// Operator-injected timestamped annotation.
    Marker {
        /// Free-form note entered by the operator.
        note: String,
    },
    /// `WebSocket` connection closed or dropped.
    Disconnected {
        /// Human-readable reason for disconnection.
        reason: String,
    },
    /// Capture session finished cleanly.
    SessionEnded {
        /// Total `WebSocket` frames (`WsText` + `WsBinary`) captured in the session.
        total_frames: u64,
    },
}

impl CaptureEvent {
    /// Constructs a [`CaptureEvent::WsBinary`] variant from raw frame bytes using standard base64.
    pub fn from_bytes(bytes: &[u8]) -> Self {
        Self::WsBinary {
            base64: STANDARD.encode(bytes),
        }
    }

    /// Decodes the base64 payload if this event is [`CaptureEvent::WsBinary`].
    ///
    /// Returns `Ok(None)` for all non-binary event variants.
    pub fn decode_bytes(&self) -> Result<Option<Vec<u8>>, ProtocolError> {
        match self {
            Self::WsBinary { base64 } => STANDARD.decode(base64).map(Some).map_err(Into::into),
            _ => Ok(None),
        }
    }
}

/// Builds a versioned [`CaptureRecord`] from pure timestamp inputs.
pub fn build_record(
    seq: u64,
    session_start: UnixMicros,
    now: UnixMicros,
    event: CaptureEvent,
) -> CaptureRecord {
    CaptureRecord {
        v: CAPTURE_SCHEMA_VERSION,
        seq,
        ts_unix_us: now,
        elapsed_us: now.elapsed_since(session_start),
        event,
    }
}

/// Validates that `record.v` matches [`CAPTURE_SCHEMA_VERSION`].
pub fn validate_record_version(record: CaptureRecord) -> Result<CaptureRecord, ProtocolError> {
    if record.v != CAPTURE_SCHEMA_VERSION {
        return Err(ProtocolError::UnsupportedSchemaVersion {
            found: record.v,
            expected: CAPTURE_SCHEMA_VERSION,
        });
    }
    Ok(record)
}

/// Parses a single `.jsonl` line into a validated [`CaptureRecord`].
pub fn parse_capture_record(line: &str) -> Result<CaptureRecord, ProtocolError> {
    let record: CaptureRecord = serde_json::from_str(line)?;
    validate_record_version(record)
}
