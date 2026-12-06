//! `clap` CLI definitions, default capture path generation, and notification formatters.

use std::path::{Path, PathBuf};

use chrono::DateTime;
use clap::{Args, Parser, Subcommand};
use vd_protocol::{CaptureNotification, format_elapsed_mm_ss_mmm, truncate_preview};
use vd_types::time::{ElapsedMicros, UnixMicros};

const DEFAULT_PREVIEW_MAX_CHARS: usize = 120;

/// Top-level `vd-cli` command-line parser.
#[derive(Debug, Parser)]
#[command(
    name = "vd-cli",
    version,
    about = "Velocidrone simulator racing cup telemetry capture and protocol inspector"
)]
pub struct Cli {
    /// Subcommand to execute.
    #[command(subcommand)]
    pub command: Commands,
}

/// Supported `vd-cli` subcommands.
#[derive(Debug, Subcommand)]
pub enum Commands {
    /// Record live `WebSocket` telemetry from Velocidrone into a `.jsonl` capture file.
    Capture(CaptureArgs),
    /// Analyze a recorded `.jsonl` capture file and summarize observed JSON shapes.
    Inspect(InspectArgs),
}

/// Arguments for the `vd-cli capture` subcommand.
#[derive(Debug, Args)]
pub struct CaptureArgs {
    /// Explicit `WebSocket` URL (`ws://...` or `wss://...`); conflicts with `--port`.
    #[arg(long, conflicts_with = "port")]
    pub url: Option<String>,
    /// Port used with the auto-detected outbound LAN IPv4 address when `--url` is omitted.
    #[arg(long, default_value_t = 60003)]
    pub port: u16,
    /// Destination `.jsonl` file path (defaults to `captures/capture-YYYYMMDD-HHMMSS.jsonl`).
    #[arg(long)]
    pub output: Option<PathBuf>,
    /// Delay in milliseconds before reconnecting after a failed attempt or disconnect.
    #[arg(long = "retry-ms", default_value_t = 2000)]
    pub retry_ms: u64,
    /// Optional initial marker note recorded at the start of the session.
    #[arg(long)]
    pub note: Option<String>,
    /// Print every connection attempt and full untruncated frame previews.
    #[arg(long)]
    pub verbose: bool,
}

/// Arguments for the `vd-cli inspect` subcommand.
#[derive(Debug, Args)]
pub struct InspectArgs {
    /// Path to the `.jsonl` capture file to inspect.
    pub path: PathBuf,
    /// Optional output path where the rendered Markdown report will also be saved.
    #[arg(long = "dump-report")]
    pub dump_report: Option<PathBuf>,
}

/// Computes the default UTC-timestamped capture path `captures/capture-YYYYMMDD-HHMMSS.jsonl`.
pub fn default_capture_path(now: UnixMicros) -> PathBuf {
    let micros = i64::try_from(now.as_micros()).unwrap_or(i64::MAX);
    let dt = DateTime::from_timestamp_micros(micros).unwrap_or(DateTime::UNIX_EPOCH);
    let filename = dt.format("capture-%Y%m%d-%H%M%S.jsonl").to_string();
    PathBuf::from("captures").join(filename)
}

/// Formats a [`CaptureNotification`] into a human-readable terminal line, if it should be shown.
pub fn format_notification(notification: &CaptureNotification, verbose: bool) -> Option<String> {
    match notification {
        CaptureNotification::SessionStarted {
            target_url,
            output_path,
        } => Some(format_session_started(target_url, output_path)),
        CaptureNotification::Connecting {
            target_url,
            attempt,
        } => format_connecting(target_url, *attempt, verbose),
        CaptureNotification::Connected { remote_addr } => {
            Some(format!("[CONNECTED] {remote_addr}"))
        }
        CaptureNotification::ConnectFailed {
            target_url,
            attempt,
            consecutive_failures,
            reason,
        } => format_connect_failed(target_url, *attempt, *consecutive_failures, reason, verbose),
        CaptureNotification::FrameCaptured {
            frame_index,
            elapsed,
            byte_len,
            is_binary,
            preview,
        } => Some(format_frame_captured(
            *frame_index,
            *elapsed,
            *byte_len,
            *is_binary,
            preview,
            verbose,
        )),
        CaptureNotification::MarkerRecorded {
            marker_index,
            elapsed,
            note,
        } => Some(format!(
            "{} [MARKER #{marker_index} recorded] {note}",
            format_elapsed_mm_ss_mmm(*elapsed)
        )),
        CaptureNotification::HighFrameRateWarning { measured_hz } => Some(format!(
            "[WARNING] High frame rate detected ({measured_hz:.1} msg/s > 25 msg/s). \
             Check Velocidrone Options -> Main Settings and ensure 'Websocket IMU' is disabled."
        )),
        CaptureNotification::Disconnected { reason } => Some(format!("[DISCONNECTED] {reason}")),
        CaptureNotification::SessionEnded { summary } => Some(format_session_ended(summary)),
    }
}

fn format_session_ended(summary: &vd_protocol::CaptureSummary) -> String {
    format!(
        "[SESSION ENDED] elapsed={} frames={} markers={} output={}",
        format_elapsed_mm_ss_mmm(summary.total_elapsed),
        summary.total_frames,
        summary.total_markers,
        summary.output_path.display()
    )
}

fn format_session_started(target_url: &str, output_path: &Path) -> String {
    format!(
        "Recording Velocidrone WebSocket telemetry\n  Target: {target_url}\n  Output: {}\n\
         Type any note + Enter at any time to insert a timestamped marker into the capture.\n\
         Press Ctrl+C to stop recording cleanly.",
        output_path.display()
    )
}

fn format_connecting(target_url: &str, attempt: u32, verbose: bool) -> Option<String> {
    (verbose || attempt == 1).then(|| format!("[CONNECTING #{attempt}] {target_url}"))
}

fn format_connect_failed(
    target_url: &str,
    attempt: u32,
    consecutive_failures: u32,
    reason: &str,
    verbose: bool,
) -> Option<String> {
    if consecutive_failures == 3 {
        return Some(format!(
            "[CONNECT FAILED #{attempt}] {target_url}: {reason}\n\
             [HINT] Check Velocidrone Options -> Main Settings -> enable 'Websocket Communication', \
             act as Race Manager, and verify LAN IP/port."
        ));
    }
    (consecutive_failures <= 2 || verbose)
        .then(|| format!("[CONNECT FAILED #{attempt}] {target_url}: {reason}"))
}

fn format_frame_captured(
    frame_index: u64,
    elapsed: ElapsedMicros,
    byte_len: usize,
    is_binary: bool,
    preview: &str,
    verbose: bool,
) -> String {
    let ts = format_elapsed_mm_ss_mmm(elapsed);
    let tag = if is_binary { "BIN" } else { "TEXT" };
    let shown = if verbose {
        preview.to_owned()
    } else {
        truncate_preview(preview, DEFAULT_PREVIEW_MAX_CHARS)
    };
    format!("{ts} [{tag} #{frame_index} {byte_len}B] {shown}")
}
