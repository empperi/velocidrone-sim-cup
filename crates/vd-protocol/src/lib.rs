//! Wire protocol envelopes, serialization, and replay primitives for Velocidrone telemetry.

pub mod capture;
pub mod envelope;
pub mod error;
pub mod inspect;
pub mod net;
pub mod parser;
pub mod rate_monitor;
pub mod replay;
pub mod storage;

pub use capture::{
    CaptureConfig, CaptureNotification, CaptureSummary, DEFAULT_KEEPALIVE_INTERVAL,
    VELOCIDRONE_PING_COMMAND, build_keepalive_message, effective_keepalive_interval,
    run_capture_session, run_capture_session_with_tap, truncate_preview,
};
pub use envelope::{
    CAPTURE_SCHEMA_VERSION, CaptureEvent, CaptureRecord, build_record, parse_capture_record,
    validate_record_version,
};
pub use error::ProtocolError;
pub use inspect::{
    InspectionAccumulator, InspectionReport, JsonShapeSummary, MarkerEntry, finalize_inspection,
    fingerprint_json_shape, fold_record_into_stats, format_elapsed_mm_ss_mmm, inspect_capture_file,
    inspect_capture_reader, render_markdown_report,
};
pub use net::{
    DEFAULT_WS_PATH, detect_outbound_lan_ipv4, resolve_target_url, resolve_target_url_with,
};
pub use parser::{parse_capture_event, parse_velocidrone_json};
pub use rate_monitor::{RateMonitorConfig, RateWindow, evaluate_frame_rate};
pub use replay::{ReplaySpeed, ReplayStream, compute_replay_delay};
pub use storage::{CaptureReadItem, CaptureReader, CaptureWriter};
