//! Offline capture statistics aggregation, file inspection, and Markdown rendering.

use std::collections::{HashMap, VecDeque};
use std::fmt::Write as _;
use std::io::BufRead;
use std::path::Path;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use chrono::DateTime;
use serde_json::Value;
use vd_types::time::{ElapsedMicros, UnixMicros};

use crate::envelope::{CaptureEvent, CaptureRecord};
use crate::error::ProtocolError;
use crate::inspect::shape::fingerprint_json_shape;
use crate::storage::{CaptureReadItem, CaptureReader};

const ONE_SECOND_MICROS: u64 = 1_000_000;

/// Timestamped operator annotation recorded during a capture session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MarkerEntry {
    /// Elapsed time since session start when the marker was recorded.
    pub elapsed: ElapsedMicros,
    /// Relative timestamp formatted as `+MM:SS.mmm`.
    pub timestamp_formatted: String,
    /// Free-form note entered by the operator.
    pub note: String,
}

/// Summary of a distinct JSON message shape observed across `ws_text` frames.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JsonShapeSummary {
    /// Canonical recursive structural signature produced by [`fingerprint_json_shape`].
    pub shape: String,
    /// Number of `ws_text` frames matching this structural shape.
    pub count: u64,
    /// Pretty-printed JSON payload from the first frame observed with this shape.
    pub sample_pretty: String,
}

/// Complete offline protocol discovery summary for a `.jsonl` capture session.
#[derive(Debug, Clone, PartialEq)]
pub struct InspectionReport {
    /// Target `WebSocket` URL recorded in `session_started`, if present.
    pub target_url: Option<String>,
    /// CLI version string recorded in `session_started`, if present.
    pub cli_version: Option<String>,
    /// Wall-clock session start timestamp from `session_started`, if present.
    pub session_start: Option<UnixMicros>,
    /// Session start formatted as an ISO-8601 UTC timestamp (`YYYY-MM-DDTHH:MM:SSZ`).
    pub session_start_utc: Option<String>,
    /// Total session duration (maximum observed `elapsed_us`).
    pub duration: ElapsedMicros,
    /// Number of `connected` events observed.
    pub connect_count: u64,
    /// Number of `disconnected` events observed.
    pub disconnect_count: u64,
    /// Total `ws_text` frames observed (valid JSON plus non-JSON).
    pub total_text_frames: u64,
    /// Number of `ws_text` frames that parsed as valid JSON.
    pub valid_json_frames: u64,
    /// Number of `ws_text` frames that failed JSON parsing.
    pub non_json_frames: u64,
    /// Total `ws_binary` frames observed.
    pub binary_frames: u64,
    /// Average frame rate in hertz across `duration` (`0.0` when `duration` is zero).
    pub avg_frame_rate_hz: f64,
    /// Maximum frame count observed inside any 1-second sliding window.
    pub peak_1s_frame_rate: u64,
    /// 1-based line number of a crash-truncated trailing line, if one was encountered.
    pub truncated_trailing_line: Option<usize>,
    /// Chronological list of operator markers recorded during the session.
    pub markers: Vec<MarkerEntry>,
    /// Distinct JSON shapes sorted by descending `count`, tie-broken lexicographically by `shape`.
    pub shapes: Vec<JsonShapeSummary>,
}

#[derive(Debug, Clone)]
struct ShapeBucket {
    count: u64,
    sample_pretty: String,
}

/// Incremental accumulator state consumed by [`fold_record_into_stats`] and [`finalize_inspection`].
#[derive(Debug, Clone, Default)]
pub struct InspectionAccumulator {
    target_url: Option<String>,
    cli_version: Option<String>,
    session_start: Option<UnixMicros>,
    duration: ElapsedMicros,
    connect_count: u64,
    disconnect_count: u64,
    total_text_frames: u64,
    valid_json_frames: u64,
    non_json_frames: u64,
    binary_frames: u64,
    frame_window: VecDeque<ElapsedMicros>,
    peak_1s_frame_rate: u64,
    truncated_trailing_line: Option<usize>,
    markers: Vec<MarkerEntry>,
    shapes: HashMap<String, ShapeBucket>,
}

/// Formats an [`ElapsedMicros`] offset as `+MM:SS.mmm` for timelines and reports.
pub fn format_elapsed_mm_ss_mmm(elapsed: ElapsedMicros) -> String {
    let total_millis = elapsed.as_micros() / 1_000;
    let millis = total_millis % 1_000;
    let total_secs = total_millis / 1_000;
    let secs = total_secs % 60;
    let mins = total_secs / 60;
    format!("+{mins:02}:{secs:02}.{millis:03}")
}

/// Folds a single [`CaptureReadItem`] into `acc` without mutating external state.
pub fn fold_record_into_stats(
    mut acc: InspectionAccumulator,
    item: CaptureReadItem,
) -> InspectionAccumulator {
    match item {
        CaptureReadItem::Record(record) => fold_valid_record(acc, record),
        CaptureReadItem::TruncatedTrailingLine { line, .. } => {
            acc.truncated_trailing_line = Some(line);
            acc
        }
    }
}

fn fold_valid_record(
    mut acc: InspectionAccumulator,
    record: CaptureRecord,
) -> InspectionAccumulator {
    let max_elapsed = acc.duration.as_micros().max(record.elapsed_us.as_micros());
    acc.duration = ElapsedMicros::from_micros(max_elapsed);

    match record.event {
        CaptureEvent::SessionStarted {
            target_url,
            cli_version,
        } => {
            acc.target_url = Some(target_url);
            acc.cli_version = Some(cli_version);
            acc.session_start = Some(record.ts_unix_us);
        }
        CaptureEvent::Connected { .. } => {
            acc.connect_count = acc.connect_count.saturating_add(1);
        }
        CaptureEvent::Disconnected { .. } => {
            acc.disconnect_count = acc.disconnect_count.saturating_add(1);
        }
        CaptureEvent::Marker { note } => {
            acc.markers.push(MarkerEntry {
                elapsed: record.elapsed_us,
                timestamp_formatted: format_elapsed_mm_ss_mmm(record.elapsed_us),
                note,
            });
        }
        CaptureEvent::WsText { raw } => record_text_frame(&mut acc, record.elapsed_us, &raw),
        CaptureEvent::WsBinary { base64 } => {
            record_binary_frame(&mut acc, record.elapsed_us, &base64);
        }
        CaptureEvent::SessionEnded { .. } => {}
    }

    acc
}

fn record_json_shape(acc: &mut InspectionAccumulator, value: &Value, raw: &str) {
    acc.valid_json_frames = acc.valid_json_frames.saturating_add(1);
    let shape = fingerprint_json_shape(value);
    acc.shapes
        .entry(shape)
        .and_modify(|bucket| bucket.count = bucket.count.saturating_add(1))
        .or_insert_with(|| ShapeBucket {
            count: 1,
            sample_pretty: serde_json::to_string_pretty(value).unwrap_or_else(|_| raw.to_owned()),
        });
}

fn record_text_frame(acc: &mut InspectionAccumulator, elapsed: ElapsedMicros, raw: &str) {
    acc.total_text_frames = acc.total_text_frames.saturating_add(1);
    record_frame_timestamp(acc, elapsed);

    match serde_json::from_str::<Value>(raw) {
        Ok(value) => record_json_shape(acc, &value, raw),
        Err(_) => {
            acc.non_json_frames = acc.non_json_frames.saturating_add(1);
        }
    }
}

fn record_binary_frame(acc: &mut InspectionAccumulator, elapsed: ElapsedMicros, encoded: &str) {
    acc.binary_frames = acc.binary_frames.saturating_add(1);
    record_frame_timestamp(acc, elapsed);

    let Ok(bytes) = STANDARD.decode(encoded) else {
        return;
    };
    let Ok(text) = std::str::from_utf8(&bytes) else {
        return;
    };
    if let Ok(value) = serde_json::from_str::<Value>(text) {
        record_json_shape(acc, &value, text);
    }
}

fn record_frame_timestamp(acc: &mut InspectionAccumulator, elapsed: ElapsedMicros) {
    // Keep strictly < 1s old frames so steady 1 Hz streams report a peak of 1 msg/s.
    while acc.frame_window.front().is_some_and(|front| {
        elapsed.as_micros().saturating_sub(front.as_micros()) >= ONE_SECOND_MICROS
    }) {
        acc.frame_window.pop_front();
    }
    acc.frame_window.push_back(elapsed);
    let current_rate = u64::try_from(acc.frame_window.len()).unwrap_or(u64::MAX);
    acc.peak_1s_frame_rate = acc.peak_1s_frame_rate.max(current_rate);
}

/// Finalizes an [`InspectionAccumulator`] into a sorted [`InspectionReport`].
pub fn finalize_inspection(acc: InspectionAccumulator) -> InspectionReport {
    let total_frames = acc.total_text_frames.saturating_add(acc.binary_frames);
    let avg_frame_rate_hz = compute_avg_frame_rate_hz(total_frames, acc.duration);
    let session_start_utc = acc.session_start.and_then(format_utc_timestamp);

    let mut shapes: Vec<JsonShapeSummary> = acc
        .shapes
        .into_iter()
        .map(|(shape, bucket)| JsonShapeSummary {
            shape,
            count: bucket.count,
            sample_pretty: bucket.sample_pretty,
        })
        .collect();
    shapes.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.shape.cmp(&b.shape)));

    InspectionReport {
        target_url: acc.target_url,
        cli_version: acc.cli_version,
        session_start: acc.session_start,
        session_start_utc,
        duration: acc.duration,
        connect_count: acc.connect_count,
        disconnect_count: acc.disconnect_count,
        total_text_frames: acc.total_text_frames,
        valid_json_frames: acc.valid_json_frames,
        non_json_frames: acc.non_json_frames,
        binary_frames: acc.binary_frames,
        avg_frame_rate_hz,
        peak_1s_frame_rate: acc.peak_1s_frame_rate,
        truncated_trailing_line: acc.truncated_trailing_line,
        markers: acc.markers,
        shapes,
    }
}

fn compute_avg_frame_rate_hz(total_frames: u64, duration: ElapsedMicros) -> f64 {
    let duration_secs = duration.as_duration().as_secs_f64();
    if duration_secs <= 0.0 || total_frames == 0 {
        return 0.0;
    }
    let frames_f64 = u32::try_from(total_frames).map_or(f64::from(u32::MAX), f64::from);
    frames_f64 / duration_secs
}

fn format_utc_timestamp(ts: UnixMicros) -> Option<String> {
    let micros = i64::try_from(ts.as_micros()).ok()?;
    DateTime::from_timestamp_micros(micros).map(|dt| dt.format("%Y-%m-%dT%H:%M:%SZ").to_string())
}

/// Streams all records from `reader` and returns an aggregated [`InspectionReport`].
pub fn inspect_capture_reader<R: BufRead>(
    mut reader: CaptureReader<R>,
) -> Result<InspectionReport, ProtocolError> {
    let acc = reader.try_fold(InspectionAccumulator::default(), |acc, item| {
        item.map(|read_item| fold_record_into_stats(acc, read_item))
    })?;
    Ok(finalize_inspection(acc))
}

/// Opens the `.jsonl` capture file at `path` and returns an aggregated [`InspectionReport`].
pub fn inspect_capture_file(path: &Path) -> Result<InspectionReport, ProtocolError> {
    let reader = CaptureReader::open_file(path)?;
    inspect_capture_reader(reader)
}

/// Renders an [`InspectionReport`] into a human-readable Markdown discovery report.
pub fn render_markdown_report(report: &InspectionReport) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "# Velocidrone Protocol Inspection Report\n");
    render_overview_section(&mut out, report);
    render_markers_section(&mut out, &report.markers);
    render_shapes_section(&mut out, &report.shapes);
    out
}

fn render_overview_section(out: &mut String, report: &InspectionReport) {
    let start_utc = report.session_start_utc.as_deref().unwrap_or("unknown");
    let target_url = report.target_url.as_deref().unwrap_or("unknown");
    let cli_version = report.cli_version.as_deref().unwrap_or("unknown");
    let duration_fmt = format_elapsed_mm_ss_mmm(report.duration);
    let duration_secs = report.duration.as_duration().as_secs_f64();

    let _ = writeln!(out, "## Session Overview\n");
    let _ = writeln!(out, "- **Session Start (UTC):** `{start_utc}`");
    let _ = writeln!(
        out,
        "- **Duration:** `{duration_fmt}` ({duration_secs:.3}s)"
    );
    let _ = writeln!(out, "- **Target URL:** `{target_url}`");
    let _ = writeln!(out, "- **CLI Version:** `{cli_version}`");
    let _ = writeln!(
        out,
        "- **Connections:** {} connected, {} disconnected",
        report.connect_count, report.disconnect_count
    );
    let _ = writeln!(
        out,
        "- **Text Frames (`ws_text`):** {} total ({} valid JSON, {} non-JSON)",
        report.total_text_frames, report.valid_json_frames, report.non_json_frames
    );
    let _ = writeln!(
        out,
        "- **Binary Frames (`ws_binary`):** {}",
        report.binary_frames
    );
    let _ = writeln!(
        out,
        "- **Valid JSON Payloads (text + binary):** {}",
        report.valid_json_frames
    );
    let _ = writeln!(
        out,
        "- **Average Frame Rate:** {:.2} Hz",
        report.avg_frame_rate_hz
    );
    let _ = writeln!(
        out,
        "- **Peak 1s Frame Rate:** {} msg/s",
        report.peak_1s_frame_rate
    );
    if let Some(line) = report.truncated_trailing_line {
        let _ = writeln!(
            out,
            "- **Warning:** Capture ended with a truncated trailing line at line {line} (preceding records preserved)."
        );
    }
    let _ = writeln!(out);
}

fn render_markers_section(out: &mut String, markers: &[MarkerEntry]) {
    let _ = writeln!(out, "## Operator Markers\n");
    if markers.is_empty() {
        let _ = writeln!(out, "_None recorded._\n");
        return;
    }
    for marker in markers {
        let ts = &marker.timestamp_formatted;
        let note = &marker.note;
        let _ = writeln!(out, "- `{ts}` — {note}");
    }
    let _ = writeln!(out);
}

fn render_shapes_section(out: &mut String, shapes: &[JsonShapeSummary]) {
    let _ = writeln!(out, "## JSON Message Shapes\n");
    if shapes.is_empty() {
        let _ = writeln!(out, "_None recorded._");
        return;
    }
    for (idx, summary) in shapes.iter().enumerate() {
        let number = idx.saturating_add(1);
        let count = summary.count;
        let shape = &summary.shape;
        let sample = &summary.sample_pretty;
        let _ = writeln!(out, "### Shape {number} (`count: {count}`)\n");
        let _ = writeln!(out, "- **Signature:** `{shape}`\n");
        let _ = writeln!(out, "```json\n{sample}\n```\n");
    }
}
