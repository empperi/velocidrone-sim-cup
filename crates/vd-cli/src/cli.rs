//! `clap` CLI definitions, default capture path generation, and notification formatters.

use std::path::{Path, PathBuf};

use chrono::DateTime;
use clap::{Args, Parser, Subcommand};
use vd_protocol::{CaptureNotification, format_elapsed_mm_ss_mmm, truncate_preview};
use vd_types::time::{ElapsedMicros, UnixMicros};

const DEFAULT_PREVIEW_MAX_CHARS: usize = 120;

/// Effective CLI version string stamped at compile time (`VD_CLI_BUILD_VERSION` or `CARGO_PKG_VERSION`).
pub const CLI_VERSION: &str = match option_env!("VD_CLI_BUILD_VERSION") {
    Some(version) => version,
    None => env!("CARGO_PKG_VERSION"),
};

/// Top-level `vd-cli` command-line parser.
#[derive(Debug, Parser)]
#[command(
    name = "vd-cli",
    version = CLI_VERSION,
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
    /// Orchestrate a live Velocidrone tournament event with TUI and live sinks.
    Run(RunArgs),
    /// Replay a recorded `.jsonl` capture through the live tournament engine and sinks.
    Replay(ReplayArgs),
    /// Resume an interrupted event from a `session_checkpoint.json` file.
    Resume(ResumeArgs),
    /// Manage season cup configurations and race results in Firebase RTDB.
    Cup(CupArgs),
    /// Manage Race Director Firebase Authentication credentials.
    Auth(AuthArgs),
    /// Manage ephemeral `/live` telemetry state in Firebase RTDB.
    Live(LiveArgs),
    /// Scaffold starter `vd-cli.toml` and `cup-config.json` files.
    Init(InitArgs),
}

/// Arguments for the `vd-cli init` subcommand.
#[derive(Debug, Clone, PartialEq, Eq, Args)]
pub struct InitArgs {
    /// Target directory where starter configuration files will be written.
    #[arg(long, default_value = ".")]
    pub dir: PathBuf,
    /// Cup season slug to place in the generated `cup-config.json`.
    #[arg(long = "cup-id", default_value = "2027-season")]
    pub cup_id: String,
    /// Human-readable cup season title to place in the generated `cup-config.json`.
    #[arg(long = "cup-title", default_value = "2027 Season Cup")]
    pub cup_title: String,
    /// Overwrite existing `vd-cli.toml` or `cup-config.json` files.
    #[arg(long)]
    pub force: bool,
}

/// Arguments for the `vd-cli run` subcommand.
#[derive(Debug, Clone, PartialEq, Eq, Args)]
pub struct RunArgs {
    /// Optional TOML configuration file path (`vd-cli.toml`).
    #[arg(long)]
    pub config: Option<PathBuf>,
    /// Stable event identifier slug override.
    #[arg(long = "event-id")]
    pub event_id: Option<String>,
    /// Human-readable event title override.
    #[arg(long)]
    pub title: Option<String>,
    /// Track name override.
    #[arg(long)]
    pub track: Option<String>,
    /// Explicit `WebSocket` URL (`ws://...` or `wss://...`); conflicts with `--port`.
    #[arg(long, conflicts_with = "port")]
    pub url: Option<String>,
    /// Port used with the auto-detected outbound LAN IPv4 address when `--url` is omitted.
    #[arg(long)]
    pub port: Option<u16>,
    /// Delay in milliseconds before reconnecting after a failed attempt or disconnect.
    #[arg(long = "retry-ms")]
    pub retry_ms: Option<u64>,
    /// Interval in milliseconds between outgoing keep-alive pings (`0` disables).
    #[arg(long = "keepalive-ms")]
    pub keepalive_ms: Option<u64>,
    /// Destination `.jsonl` capture path (defaults to `captures/capture-YYYYMMDD-HHMMSS.jsonl`).
    #[arg(long = "capture-out")]
    pub capture_out: Option<PathBuf>,
    /// Atomic checkpoint file path override.
    #[arg(long)]
    pub checkpoint: Option<PathBuf>,
    /// Final `EventResult` JSON export path override.
    #[arg(long)]
    pub export: Option<PathBuf>,
    /// Local `WebSocket` and HTTP snapshot server bind address override.
    #[arg(long = "local-ws")]
    pub local_ws: Option<String>,
    /// Optional Firebase RTDB base URL override.
    #[arg(long = "firebase-url")]
    pub firebase_url: Option<String>,
    /// Disable Firebase RTDB publishing, overriding config and stored `databaseURL`.
    #[arg(long = "no-firebase", conflicts_with = "firebase_url")]
    pub no_firebase: bool,
    /// Optional override path for the stored Firebase Auth credential JSON file.
    #[arg(long = "auth-file")]
    pub auth_file: Option<PathBuf>,
    /// Optional cup season slug (`/cups/<cupId>`) for auto-publishing finalized race results.
    #[arg(long = "cup-id")]
    pub cup_id: Option<String>,
    /// Run without the interactive terminal UI.
    #[arg(long)]
    pub headless: bool,
}

/// Arguments for the `vd-cli replay` subcommand.
#[derive(Debug, Clone, PartialEq, Args)]
pub struct ReplayArgs {
    /// Path to the `.jsonl` capture file to replay.
    pub path: PathBuf,
    /// Playback speed multiplier (`> 0.0`, default `1.0`); conflicts with `--instant`.
    #[arg(long, conflicts_with = "instant")]
    pub speed: Option<f64>,
    /// Replay all records immediately with zero inter-record delay; conflicts with `--speed`.
    #[arg(long)]
    pub instant: bool,
    /// Optional TOML configuration file path (`vd-cli.toml`).
    #[arg(long)]
    pub config: Option<PathBuf>,
    /// Stable event identifier slug override.
    #[arg(long = "event-id")]
    pub event_id: Option<String>,
    /// Human-readable event title override.
    #[arg(long)]
    pub title: Option<String>,
    /// Track name override.
    #[arg(long)]
    pub track: Option<String>,
    /// Atomic checkpoint file path override.
    #[arg(long)]
    pub checkpoint: Option<PathBuf>,
    /// Final `EventResult` JSON export path override.
    #[arg(long)]
    pub export: Option<PathBuf>,
    /// Local `WebSocket` and HTTP snapshot server bind address override.
    #[arg(long = "local-ws")]
    pub local_ws: Option<String>,
    /// Optional Firebase RTDB base URL override.
    #[arg(long = "firebase-url")]
    pub firebase_url: Option<String>,
    /// Enable Firebase RTDB publishing using the configured or stored `databaseURL`.
    #[arg(long = "firebase", conflicts_with = "firebase_url")]
    pub firebase: bool,
    /// Optional override path for the stored Firebase Auth credential JSON file.
    #[arg(long = "auth-file")]
    pub auth_file: Option<PathBuf>,
    /// Optional cup season slug (`/cups/<cupId>`) for auto-publishing finalized race results.
    #[arg(long = "cup-id")]
    pub cup_id: Option<String>,
    /// Run without the interactive terminal UI.
    #[arg(long)]
    pub headless: bool,
}

/// Arguments for the `vd-cli resume` subcommand.
#[derive(Debug, Clone, PartialEq, Eq, Args)]
pub struct ResumeArgs {
    /// Path to the `session_checkpoint.json` file to restore.
    pub checkpoint: PathBuf,
    /// Optional TOML configuration file path (`vd-cli.toml`).
    #[arg(long)]
    pub config: Option<PathBuf>,
    /// Explicit `WebSocket` URL (`ws://...` or `wss://...`); conflicts with `--port`.
    #[arg(long, conflicts_with = "port")]
    pub url: Option<String>,
    /// Port used with the auto-detected outbound LAN IPv4 address when `--url` is omitted.
    #[arg(long)]
    pub port: Option<u16>,
    /// Delay in milliseconds before reconnecting after a failed attempt or disconnect.
    #[arg(long = "retry-ms")]
    pub retry_ms: Option<u64>,
    /// Interval in milliseconds between outgoing keep-alive pings (`0` disables).
    #[arg(long = "keepalive-ms")]
    pub keepalive_ms: Option<u64>,
    /// Destination `.jsonl` capture path (defaults to `captures/capture-YYYYMMDD-HHMMSS.jsonl`).
    #[arg(long = "capture-out")]
    pub capture_out: Option<PathBuf>,
    /// Final `EventResult` JSON export path override.
    #[arg(long)]
    pub export: Option<PathBuf>,
    /// Local `WebSocket` and HTTP snapshot server bind address override.
    #[arg(long = "local-ws")]
    pub local_ws: Option<String>,
    /// Optional Firebase RTDB base URL override.
    #[arg(long = "firebase-url")]
    pub firebase_url: Option<String>,
    /// Disable Firebase RTDB publishing, overriding config and stored `databaseURL`.
    #[arg(long = "no-firebase", conflicts_with = "firebase_url")]
    pub no_firebase: bool,
    /// Optional override path for the stored Firebase Auth credential JSON file.
    #[arg(long = "auth-file")]
    pub auth_file: Option<PathBuf>,
    /// Optional cup season slug (`/cups/<cupId>`) for auto-publishing finalized race results.
    #[arg(long = "cup-id")]
    pub cup_id: Option<String>,
    /// Run without the interactive terminal UI.
    #[arg(long)]
    pub headless: bool,
}

/// Arguments for the `vd-cli cup` subcommand group.
#[derive(Debug, Clone, PartialEq, Eq, Args)]
pub struct CupArgs {
    /// Cup management operation to execute.
    #[command(subcommand)]
    pub command: CupCommand,
}

/// Nested subcommands under `vd-cli cup`.
#[derive(Debug, Clone, PartialEq, Eq, Subcommand)]
pub enum CupCommand {
    /// Upload or replace a `cup-config.json` document at `/cups/<cupId>/config`.
    UpsertConfig {
        /// Path to the `cup-config.json` file.
        file: PathBuf,
        /// Optional Firebase RTDB base URL override.
        #[arg(long = "firebase-url")]
        firebase_url: Option<String>,
        /// Optional override path for the stored Firebase Auth credential JSON file.
        #[arg(long = "auth-file")]
        auth_file: Option<PathBuf>,
        /// Optional TOML configuration file path (`vd-cli.toml`).
        #[arg(long)]
        config: Option<PathBuf>,
    },
    /// Publish an exported `EventResult` JSON file to `/cups/<cupId>/races/<raceSlug>`.
    PublishRace {
        /// Path to the exported `EventResult` JSON file.
        file: PathBuf,
        /// Target cup slug (`/cups/<cupId>`).
        #[arg(long = "cup-id")]
        cup_id: String,
        /// Target race slug override (defaults to `event.eventId` from the JSON file).
        #[arg(long = "race-slug")]
        race_slug: Option<String>,
        /// Optional Firebase RTDB base URL override.
        #[arg(long = "firebase-url")]
        firebase_url: Option<String>,
        /// Optional override path for the stored Firebase Auth credential JSON file.
        #[arg(long = "auth-file")]
        auth_file: Option<PathBuf>,
        /// Optional TOML configuration file path (`vd-cli.toml`).
        #[arg(long)]
        config: Option<PathBuf>,
    },
    /// Seed all cups and races under `<CUPS_DIR>` into Firebase RTDB.
    Seed {
        /// Directory containing `<cupId>/cup-config.json` and `races/*.json`.
        cups_dir: PathBuf,
        /// Optional Firebase RTDB base URL override.
        #[arg(long = "firebase-url")]
        firebase_url: Option<String>,
        /// Optional override path for the stored Firebase Auth credential JSON file.
        #[arg(long = "auth-file")]
        auth_file: Option<PathBuf>,
        /// Optional TOML configuration file path (`vd-cli.toml`).
        #[arg(long)]
        config: Option<PathBuf>,
    },
    /// List cups and races currently stored under `/cups` in Firebase RTDB.
    List {
        /// Optional Firebase RTDB base URL override.
        #[arg(long = "firebase-url")]
        firebase_url: Option<String>,
        /// Optional override path for the stored Firebase Auth credential JSON file.
        #[arg(long = "auth-file")]
        auth_file: Option<PathBuf>,
        /// Optional TOML configuration file path (`vd-cli.toml`).
        #[arg(long)]
        config: Option<PathBuf>,
    },
    /// Delete a single race result at `/cups/<cupId>/races/<raceSlug>`.
    DeleteRace {
        /// Race slug to delete.
        race_slug: String,
        /// Cup slug containing the race (`/cups/<cupId>`).
        #[arg(long = "cup-id")]
        cup_id: String,
        /// Skip interactive confirmation prompt.
        #[arg(long)]
        yes: bool,
        /// Optional Firebase RTDB base URL override.
        #[arg(long = "firebase-url")]
        firebase_url: Option<String>,
        /// Optional override path for the stored Firebase Auth credential JSON file.
        #[arg(long = "auth-file")]
        auth_file: Option<PathBuf>,
        /// Optional TOML configuration file path (`vd-cli.toml`).
        #[arg(long)]
        config: Option<PathBuf>,
    },
    /// Delete an entire cup season record at `/cups/<cupId>`.
    DeleteCup {
        /// Cup slug to delete.
        cup_id: String,
        /// Skip interactive confirmation prompt.
        #[arg(long)]
        yes: bool,
        /// Optional Firebase RTDB base URL override.
        #[arg(long = "firebase-url")]
        firebase_url: Option<String>,
        /// Optional override path for the stored Firebase Auth credential JSON file.
        #[arg(long = "auth-file")]
        auth_file: Option<PathBuf>,
        /// Optional TOML configuration file path (`vd-cli.toml`).
        #[arg(long)]
        config: Option<PathBuf>,
    },
}

/// Arguments for the `vd-cli auth` subcommand group.
#[derive(Debug, Clone, PartialEq, Eq, Args)]
pub struct AuthArgs {
    /// Firebase authentication operation to execute.
    #[command(subcommand)]
    pub command: AuthCommand,
}

/// Nested subcommands under `vd-cli auth`.
#[derive(Debug, Clone, PartialEq, Eq, Subcommand)]
pub enum AuthCommand {
    /// Sign in with Firebase Auth email/password and persist a refreshable session.
    Login {
        /// Firebase Hosting URL used to discover project `apiKey` via `/__/firebase/init.json`.
        #[arg(long = "hosting-url", conflicts_with = "api_key")]
        hosting_url: Option<String>,
        /// Explicit Firebase Web API key; conflicts with `--hosting-url`.
        #[arg(long = "api-key")]
        api_key: Option<String>,
        /// Race Director account email address (prompted interactively when omitted).
        #[arg(long)]
        email: Option<String>,
        /// Environment variable name holding the password (masked prompt when omitted).
        #[arg(long = "password-env")]
        password_env: Option<String>,
        /// Optional override path for the stored credentials JSON file.
        #[arg(long = "auth-file")]
        auth_file: Option<PathBuf>,
        /// Optional TOML configuration file path (`vd-cli.toml`).
        #[arg(long)]
        config: Option<PathBuf>,
    },
    /// Display the active Firebase Auth source, account email, and cached token status.
    Status {
        /// Optional override path for the stored credentials JSON file.
        #[arg(long = "auth-file")]
        auth_file: Option<PathBuf>,
        /// Optional TOML configuration file path (`vd-cli.toml`).
        #[arg(long)]
        config: Option<PathBuf>,
    },
    /// Remove the stored Firebase Auth credential file idempotently.
    Logout {
        /// Optional override path for the stored credentials JSON file.
        #[arg(long = "auth-file")]
        auth_file: Option<PathBuf>,
        /// Optional TOML configuration file path (`vd-cli.toml`).
        #[arg(long)]
        config: Option<PathBuf>,
    },
}

/// Arguments for the `vd-cli live` subcommand group.
#[derive(Debug, Clone, PartialEq, Eq, Args)]
pub struct LiveArgs {
    /// Live RTDB operation to execute.
    #[command(subcommand)]
    pub command: LiveCommand,
}

/// Nested subcommands under `vd-cli live`.
#[derive(Debug, Clone, PartialEq, Eq, Subcommand)]
pub enum LiveCommand {
    /// Delete the `/live` subtree from Firebase RTDB after a rehearsal or cancelled event.
    Clear {
        /// Optional Firebase RTDB base URL override.
        #[arg(long = "firebase-url")]
        firebase_url: Option<String>,
        /// Optional override path for the stored Firebase Auth credential JSON file.
        #[arg(long = "auth-file")]
        auth_file: Option<PathBuf>,
        /// Optional TOML configuration file path (`vd-cli.toml`).
        #[arg(long)]
        config: Option<PathBuf>,
    },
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
    /// Interval in milliseconds between outgoing keep-alive pings (`0` disables).
    #[arg(long = "keepalive-ms", default_value_t = 5000)]
    pub keepalive_ms: u64,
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
