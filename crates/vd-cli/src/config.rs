//! TOML configuration schema, pure defaults, and CLI flag merging for `vd-cli`.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::Context;
use serde::{Deserialize, Serialize};
use vd_protocol::ReplaySpeed;
use vd_types::{EventConfig, FinalsConfig};

use crate::cli::{ReplayArgs, ResumeArgs, RunArgs};

/// Top-level `vd-cli.toml` configuration document.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct CliConfig {
    /// Tournament event identity and Finals scoring configuration.
    pub event: EventSection,
    /// Velocidrone `WebSocket` connection settings.
    pub velocidrone: VelocidroneSection,
    /// Local live server, checkpoint, export, and Firebase sink settings.
    pub sinks: SinksSection,
}

/// `[event]` TOML section mapping to [`EventConfig`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct EventSection {
    /// Stable slug/identifier for the event (default `"live-event"`).
    pub event_id: String,
    /// Human-readable event title (default `"Velocidrone Sim Cup"`).
    pub title: String,
    /// Track name for the event (default `"TBD"`).
    pub track_name: String,
    /// Target number of pilots per Final (`4..=6`, default `4`).
    pub target_group_size: u8,
    /// Number of heats run in each Final (`1..=5`, default `5`).
    pub heats_per_final: u8,
    /// Points awarded by finishing position (`0`-indexed, default `[10, 8, 6, 4, 2]`).
    pub points_table: Vec<u32>,
    /// Whether ties in total Final points break by `time_trial_rank` ascending.
    pub tie_break_by_time_trial_rank: bool,
}

impl Default for EventSection {
    fn default() -> Self {
        Self {
            event_id: "live-event".to_owned(),
            title: "Velocidrone Sim Cup".to_owned(),
            track_name: "TBD".to_owned(),
            target_group_size: 4,
            heats_per_final: 5,
            points_table: vec![10, 8, 6, 4, 2],
            tie_break_by_time_trial_rank: true,
        }
    }
}

/// `[velocidrone]` TOML section configuring upstream telemetry connection settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct VelocidroneSection {
    /// Optional explicit `WebSocket` URL (`ws://...` or `wss://...`).
    pub url: Option<String>,
    /// Port paired with outbound LAN IPv4 auto-detection when `url` is `None` (default `60003`).
    pub port: u16,
    /// Delay in milliseconds before reconnecting after an error or disconnect (default `2000`).
    pub retry_ms: u64,
}

impl Default for VelocidroneSection {
    fn default() -> Self {
        Self {
            url: None,
            port: 60003,
            retry_ms: 2000,
        }
    }
}

/// `[sinks]` TOML section configuring local live broadcast, persistence, and Firebase RTDB.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SinksSection {
    /// Bind address for the local `axum` `WebSocket` and HTTP snapshot server.
    pub local_ws_addr: String,
    /// Atomic checkpoint JSON path (default `"session_checkpoint.json"`).
    pub checkpoint_path: PathBuf,
    /// Optional final `EventResult` JSON export path.
    pub export_path: Option<PathBuf>,
    /// Optional Firebase RTDB base URL.
    pub firebase_url: Option<String>,
    /// Environment variable name carrying the Firebase RTDB auth secret (default `"VD_FIREBASE_AUTH"`).
    pub firebase_auth_env: String,
    /// Optional cup season slug (`/cups/<cupId>`) for auto-publishing finalized race results.
    pub cup_id: Option<String>,
}

impl Default for SinksSection {
    fn default() -> Self {
        Self {
            local_ws_addr: "127.0.0.1:9000".to_owned(),
            checkpoint_path: PathBuf::from("session_checkpoint.json"),
            export_path: None,
            firebase_url: None,
            firebase_auth_env: "VD_FIREBASE_AUTH".to_owned(),
            cup_id: None,
        }
    }
}

/// Fully resolved runtime options for `vd-cli run`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedRunOptions {
    /// Tournament configuration passed to the `vd-core` engine.
    pub event_config: EventConfig,
    /// Explicit `WebSocket` URL override, if provided.
    pub velocidrone_url: Option<String>,
    /// Port used with LAN IPv4 discovery when `velocidrone_url` is `None`.
    pub velocidrone_port: u16,
    /// Reconnect delay between failed attempts or disconnects.
    pub retry_interval: Duration,
    /// Optional explicit `.jsonl` capture path; `None` selects timestamped default.
    pub capture_output: Option<PathBuf>,
    /// Atomic checkpoint JSON file path.
    pub checkpoint_path: PathBuf,
    /// Optional explicit final `EventResult` JSON export path.
    pub export_path: Option<PathBuf>,
    /// Parsed bind address for the local live `WebSocket` / HTTP server.
    pub local_ws_addr: SocketAddr,
    /// Optional Firebase RTDB base URL.
    pub firebase_url: Option<String>,
    /// Environment variable name used to look up the Firebase auth token.
    pub firebase_auth_env: String,
    /// Optional Firebase auth token (populated outside pure merge logic).
    pub firebase_auth_token: Option<String>,
    /// Optional cup season slug (`/cups/<cupId>`) for auto-publishing finalized race results.
    pub cup_id: Option<String>,
    /// Whether to disable the interactive TUI.
    pub headless: bool,
}

/// Fully resolved runtime options for `vd-cli replay`.
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedReplayOptions {
    /// Path to the `.jsonl` capture file to replay.
    pub capture_path: PathBuf,
    /// Resolved replay pacing mode.
    pub speed: ReplaySpeed,
    /// Tournament configuration passed to the `vd-core` engine.
    pub event_config: EventConfig,
    /// Atomic checkpoint JSON file path.
    pub checkpoint_path: PathBuf,
    /// Optional explicit final `EventResult` JSON export path.
    pub export_path: Option<PathBuf>,
    /// Parsed bind address for the local live `WebSocket` / HTTP server.
    pub local_ws_addr: SocketAddr,
    /// Optional Firebase RTDB base URL.
    pub firebase_url: Option<String>,
    /// Environment variable name used to look up the Firebase auth token.
    pub firebase_auth_env: String,
    /// Optional Firebase auth token (populated outside pure merge logic).
    pub firebase_auth_token: Option<String>,
    /// Optional cup season slug (`/cups/<cupId>`) for auto-publishing finalized race results.
    pub cup_id: Option<String>,
    /// Whether to disable the interactive TUI.
    pub headless: bool,
}

/// Fully resolved runtime options for `vd-cli resume`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedResumeOptions {
    /// Checkpoint JSON file path to restore and continue updating.
    pub checkpoint_path: PathBuf,
    /// Explicit `WebSocket` URL override, if provided.
    pub velocidrone_url: Option<String>,
    /// Port used with LAN IPv4 discovery when `velocidrone_url` is `None`.
    pub velocidrone_port: u16,
    /// Reconnect delay between failed attempts or disconnects.
    pub retry_interval: Duration,
    /// Optional explicit `.jsonl` capture path; `None` selects timestamped default.
    pub capture_output: Option<PathBuf>,
    /// Optional explicit final `EventResult` JSON export path.
    pub export_path: Option<PathBuf>,
    /// Parsed bind address for the local live `WebSocket` / HTTP server.
    pub local_ws_addr: SocketAddr,
    /// Optional Firebase RTDB base URL.
    pub firebase_url: Option<String>,
    /// Environment variable name used to look up the Firebase auth token.
    pub firebase_auth_env: String,
    /// Optional Firebase auth token (populated outside pure merge logic).
    pub firebase_auth_token: Option<String>,
    /// Optional cup season slug (`/cups/<cupId>`) for auto-publishing finalized race results.
    pub cup_id: Option<String>,
    /// Whether to disable the interactive TUI.
    pub headless: bool,
}

/// Parses a TOML string into a [`CliConfig`], applying defaults for omitted keys.
pub fn parse_cli_config_toml(raw: &str) -> anyhow::Result<CliConfig> {
    toml::from_str(raw).context("failed to parse CLI TOML configuration")
}

/// Reads and parses a [`CliConfig`] from a TOML file on disk.
pub fn load_cli_config_file(path: &Path) -> anyhow::Result<CliConfig> {
    let raw = std::fs::read_to_string(path)
        .with_context(|| format!("failed to read config file {}", path.display()))?;
    parse_cli_config_toml(&raw)
}

/// Loads a [`CliConfig`] from `path` when provided, or returns [`CliConfig::default()`].
pub fn load_or_default_cli_config(path: Option<&Path>) -> anyhow::Result<CliConfig> {
    match path {
        Some(cfg_path) => load_cli_config_file(cfg_path),
        None => Ok(CliConfig::default()),
    }
}

/// Converts an [`EventSection`] into a `vd_types` [`EventConfig`].
pub fn to_event_config(section: &EventSection) -> EventConfig {
    EventConfig {
        event_id: section.event_id.clone(),
        title: section.title.clone(),
        track_name: section.track_name.clone(),
        finals: FinalsConfig {
            target_group_size: section.target_group_size,
            heats_per_final: section.heats_per_final,
            points_table: section.points_table.clone(),
            tie_break_by_time_trial_rank: section.tie_break_by_time_trial_rank,
        },
    }
}

/// Resolves `--speed` and `--instant` CLI flags into a validated [`ReplaySpeed`].
pub fn resolve_replay_speed(speed: Option<f64>, instant: bool) -> anyhow::Result<ReplaySpeed> {
    if instant && speed.is_some() {
        anyhow::bail!("--speed and --instant cannot be used together");
    }
    if instant {
        return Ok(ReplaySpeed::Instant);
    }
    let factor = speed.unwrap_or(1.0);
    ReplaySpeed::from_factor(factor).map_err(anyhow::Error::from)
}

/// Computes the default `EventResult` export path `event-result-<event_id>.json`.
pub fn default_export_path(event_id: &str) -> PathBuf {
    PathBuf::from(format!("event-result-{event_id}.json"))
}

/// Reads a non-empty Firebase auth secret from the named environment variable.
pub fn read_firebase_auth_env(env_name: &str) -> Option<String> {
    std::env::var(env_name)
        .ok()
        .map(|val| val.trim().to_owned())
        .filter(|val| !val.is_empty())
}

/// Merges [`RunArgs`] CLI overrides onto a base [`CliConfig`] purely without reading env vars.
pub fn merge_run_config(base: CliConfig, args: &RunArgs) -> anyhow::Result<ResolvedRunOptions> {
    let event = apply_event_overrides(
        base.event,
        args.event_id.as_deref(),
        args.title.as_deref(),
        args.track.as_deref(),
    );
    let (velocidrone_url, velocidrone_port) =
        resolve_velocidrone_endpoint(&base.velocidrone, args.url.as_deref(), args.port);
    let retry_ms = args.retry_ms.unwrap_or(base.velocidrone.retry_ms);
    let local_ws_addr = parse_local_ws_addr(&base.sinks.local_ws_addr, args.local_ws.as_deref())?;

    Ok(ResolvedRunOptions {
        event_config: to_event_config(&event),
        velocidrone_url,
        velocidrone_port,
        retry_interval: Duration::from_millis(retry_ms),
        capture_output: args.capture_out.clone(),
        checkpoint_path: args
            .checkpoint
            .clone()
            .unwrap_or(base.sinks.checkpoint_path),
        export_path: args.export.clone().or(base.sinks.export_path),
        local_ws_addr,
        firebase_url: args.firebase_url.clone().or(base.sinks.firebase_url),
        firebase_auth_env: base.sinks.firebase_auth_env,
        firebase_auth_token: None,
        cup_id: args.cup_id.clone().or(base.sinks.cup_id),
        headless: args.headless,
    })
}

/// Merges [`ReplayArgs`] CLI overrides onto a base [`CliConfig`] purely without reading env vars.
pub fn merge_replay_config(
    base: CliConfig,
    args: &ReplayArgs,
) -> anyhow::Result<ResolvedReplayOptions> {
    let speed = resolve_replay_speed(args.speed, args.instant)?;
    let event = apply_event_overrides(
        base.event,
        args.event_id.as_deref(),
        args.title.as_deref(),
        args.track.as_deref(),
    );
    let local_ws_addr = parse_local_ws_addr(&base.sinks.local_ws_addr, args.local_ws.as_deref())?;

    Ok(ResolvedReplayOptions {
        capture_path: args.path.clone(),
        speed,
        event_config: to_event_config(&event),
        checkpoint_path: args
            .checkpoint
            .clone()
            .unwrap_or(base.sinks.checkpoint_path),
        export_path: args.export.clone().or(base.sinks.export_path),
        local_ws_addr,
        firebase_url: args.firebase_url.clone().or(base.sinks.firebase_url),
        firebase_auth_env: base.sinks.firebase_auth_env,
        firebase_auth_token: None,
        cup_id: args.cup_id.clone().or(base.sinks.cup_id),
        headless: args.headless,
    })
}

/// Merges [`ResumeArgs`] CLI overrides onto a base [`CliConfig`] purely without reading env vars.
pub fn merge_resume_config(
    base: CliConfig,
    args: &ResumeArgs,
) -> anyhow::Result<ResolvedResumeOptions> {
    let (velocidrone_url, velocidrone_port) =
        resolve_velocidrone_endpoint(&base.velocidrone, args.url.as_deref(), args.port);
    let retry_ms = args.retry_ms.unwrap_or(base.velocidrone.retry_ms);
    let local_ws_addr = parse_local_ws_addr(&base.sinks.local_ws_addr, args.local_ws.as_deref())?;

    Ok(ResolvedResumeOptions {
        checkpoint_path: args.checkpoint.clone(),
        velocidrone_url,
        velocidrone_port,
        retry_interval: Duration::from_millis(retry_ms),
        capture_output: args.capture_out.clone(),
        export_path: args.export.clone().or(base.sinks.export_path),
        local_ws_addr,
        firebase_url: args.firebase_url.clone().or(base.sinks.firebase_url),
        firebase_auth_env: base.sinks.firebase_auth_env,
        firebase_auth_token: None,
        cup_id: args.cup_id.clone().or(base.sinks.cup_id),
        headless: args.headless,
    })
}

fn apply_event_overrides(
    section: EventSection,
    event_id: Option<&str>,
    title: Option<&str>,
    track: Option<&str>,
) -> EventSection {
    EventSection {
        event_id: event_id.map_or(section.event_id, str::to_owned),
        title: title.map_or(section.title, str::to_owned),
        track_name: track.map_or(section.track_name, str::to_owned),
        ..section
    }
}

fn resolve_velocidrone_endpoint(
    base: &VelocidroneSection,
    cli_url: Option<&str>,
    cli_port: Option<u16>,
) -> (Option<String>, u16) {
    if let Some(url) = cli_url {
        return (Some(url.to_owned()), base.port);
    }
    if let Some(port) = cli_port {
        // Explicit --port overrides a TOML url so LAN discovery uses the requested port.
        return (None, port);
    }
    (base.url.clone(), base.port)
}

fn parse_local_ws_addr(base_addr: &str, cli_addr: Option<&str>) -> anyhow::Result<SocketAddr> {
    let raw = cli_addr.unwrap_or(base_addr);
    raw.parse::<SocketAddr>()
        .with_context(|| format!("invalid local-ws socket address `{raw}`"))
}
