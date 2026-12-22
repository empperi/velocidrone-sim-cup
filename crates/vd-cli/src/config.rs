//! TOML configuration schema, pure defaults, and CLI flag merging for `vd-cli`.

use std::fmt;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::Context;
use serde::{Deserialize, Serialize};
use url::{Host, Url};
use vd_protocol::ReplaySpeed;
use vd_sinks::{
    CachedIdToken, DEFAULT_SECURE_TOKEN_BASE, DEFAULT_TOKEN_REFRESH_MARGIN, FirebaseAuthSource,
    FirebaseRefreshAuthConfig, StoredFirebaseAuth, default_auth_store_path_from_env,
    load_stored_auth, resolve_stored_database_url,
};
use vd_types::{EventConfig, FinalsConfig};

use crate::cli::{ReplayArgs, ResumeArgs, RunArgs};

/// Environment variable name carrying a Firebase Auth refresh token.
pub const FIREBASE_REFRESH_TOKEN_ENV: &str = "VD_FIREBASE_REFRESH_TOKEN";

/// Environment variable name carrying a Firebase Web API key.
pub const FIREBASE_API_KEY_ENV: &str = "VD_FIREBASE_API_KEY";

/// Environment variable name overriding the persisted Firebase Auth credential file path.
pub const FIREBASE_AUTH_FILE_ENV: &str = "VD_FIREBASE_AUTH_FILE";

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

/// Default interval in milliseconds between outgoing Velocidrone keep-alive pings (`5000`).
pub const DEFAULT_KEEPALIVE_MS: u64 = 5000;

/// Converts a millisecond keep-alive setting into an optional [`Duration`]; `0` disables pings.
pub fn resolve_keepalive_interval(keepalive_ms: u64) -> Option<Duration> {
    (keepalive_ms > 0).then(|| Duration::from_millis(keepalive_ms))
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
    /// Interval in milliseconds between outgoing keep-alive pings (`0` disables, default `5000`).
    pub keepalive_ms: u64,
}

impl Default for VelocidroneSection {
    fn default() -> Self {
        Self {
            url: None,
            port: 60003,
            retry_ms: 2000,
            keepalive_ms: DEFAULT_KEEPALIVE_MS,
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
    /// Optional Firebase Web API key used with refresh-token authentication.
    pub firebase_api_key: Option<String>,
    /// Optional override path for the persisted Firebase Auth credential store JSON file.
    pub firebase_auth_file: Option<PathBuf>,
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
            firebase_api_key: None,
            firebase_auth_file: None,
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
    /// Optional interval between outgoing Velocidrone keep-alive pings (`None` disables).
    pub keepalive_interval: Option<Duration>,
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
    /// Environment variable name used to look up the static Firebase auth token.
    pub firebase_auth_env: String,
    /// Optional Firebase Web API key from `[sinks].firebase_api_key`.
    pub firebase_api_key: Option<String>,
    /// Optional explicit Firebase Auth credential file path override.
    pub firebase_auth_file: Option<PathBuf>,
    /// Resolved Firebase Auth source (populated outside pure merge logic).
    pub firebase_auth_source: FirebaseAuthSource,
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
    /// Environment variable name used to look up the static Firebase auth token.
    pub firebase_auth_env: String,
    /// Optional Firebase Web API key from `[sinks].firebase_api_key`.
    pub firebase_api_key: Option<String>,
    /// Optional explicit Firebase Auth credential file path override.
    pub firebase_auth_file: Option<PathBuf>,
    /// Resolved Firebase Auth source (populated outside pure merge logic).
    pub firebase_auth_source: FirebaseAuthSource,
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
    /// Optional interval between outgoing Velocidrone keep-alive pings (`None` disables).
    pub keepalive_interval: Option<Duration>,
    /// Optional explicit `.jsonl` capture path; `None` selects timestamped default.
    pub capture_output: Option<PathBuf>,
    /// Optional explicit final `EventResult` JSON export path.
    pub export_path: Option<PathBuf>,
    /// Parsed bind address for the local live `WebSocket` / HTTP server.
    pub local_ws_addr: SocketAddr,
    /// Optional Firebase RTDB base URL.
    pub firebase_url: Option<String>,
    /// Environment variable name used to look up the static Firebase auth token.
    pub firebase_auth_env: String,
    /// Optional Firebase Web API key from `[sinks].firebase_api_key`.
    pub firebase_api_key: Option<String>,
    /// Optional explicit Firebase Auth credential file path override.
    pub firebase_auth_file: Option<PathBuf>,
    /// Resolved Firebase Auth source (populated outside pure merge logic).
    pub firebase_auth_source: FirebaseAuthSource,
    /// Optional cup season slug (`/cups/<cupId>`) for auto-publishing finalized race results.
    pub cup_id: Option<String>,
    /// Whether to disable the interactive TUI.
    pub headless: bool,
}

/// Pure inputs for [`resolve_firebase_auth_source`] precedence resolution.
#[derive(Clone, Default)]
pub struct AuthResolutionInputs {
    /// Target Firebase RTDB URL, if configured.
    pub firebase_url: Option<String>,
    /// Whether `--auth-file` was explicitly passed on the CLI.
    pub explicit_cli_auth_file: bool,
    /// Static token from `VD_FIREBASE_AUTH` (or configured `firebase_auth_env`).
    pub static_token: Option<String>,
    /// Refresh token from `VD_FIREBASE_REFRESH_TOKEN`.
    pub refresh_token: Option<String>,
    /// Firebase Web API key from `VD_FIREBASE_API_KEY` or `[sinks].firebase_api_key`.
    pub api_key: Option<String>,
    /// Loaded stored credential file contents, if present.
    pub stored_auth: Option<StoredFirebaseAuth>,
    /// Credential file path associated with `stored_auth` for persisting rotated tokens.
    pub auth_file_path: Option<PathBuf>,
}

impl fmt::Debug for AuthResolutionInputs {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AuthResolutionInputs")
            .field("firebase_url", &self.firebase_url)
            .field("explicit_cli_auth_file", &self.explicit_cli_auth_file)
            .field(
                "static_token",
                &self.static_token.as_ref().map(|_| "[REDACTED]"),
            )
            .field(
                "refresh_token",
                &self.refresh_token.as_ref().map(|_| "[REDACTED]"),
            )
            .field("api_key", &self.api_key.as_ref().map(|_| "[REDACTED]"))
            .field("stored_auth", &self.stored_auth)
            .field("auth_file_path", &self.auth_file_path)
            .finish()
    }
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

/// Returns `true` when `raw` parses as an HTTP/HTTPS URL targeting a loopback host
/// (`localhost`, `127.0.0.1`/IPv4 loopback, or `[::1]`/IPv6 loopback).
pub fn is_loopback_firebase_url(raw: &str) -> bool {
    let Ok(parsed) = Url::parse(raw) else {
        return false;
    };
    match parsed.host() {
        Some(Host::Domain(domain)) => domain.eq_ignore_ascii_case("localhost"),
        Some(Host::Ipv4(ip)) => ip.is_loopback(),
        Some(Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    }
}

/// Resolves the credential store path with precedence:
/// `--auth-file` > `VD_FIREBASE_AUTH_FILE` > `[sinks].firebase_auth_file` > OS default path.
pub fn resolve_auth_file_path(
    cli_auth_file: Option<&Path>,
    env_auth_file: Option<&str>,
    toml_auth_file: Option<&Path>,
    default_path: Option<PathBuf>,
) -> Option<PathBuf> {
    if let Some(path) = cli_auth_file {
        return Some(path.to_path_buf());
    }
    if let Some(path) = non_empty_trimmed(env_auth_file) {
        return Some(PathBuf::from(path));
    }
    if let Some(path) = toml_auth_file {
        return Some(path.to_path_buf());
    }
    default_path
}

/// Computes the OS-appropriate default credential store path from process environment variables.
pub fn default_auth_store_path() -> Option<PathBuf> {
    let appdata = read_firebase_auth_env("APPDATA");
    let xdg_config_home = read_firebase_auth_env("XDG_CONFIG_HOME");
    let home = read_firebase_auth_env("HOME");
    default_auth_store_path_from_env(
        appdata.as_deref(),
        xdg_config_home.as_deref(),
        home.as_deref(),
    )
}

/// Purely resolves the active [`FirebaseAuthSource`] from [`AuthResolutionInputs`].
///
/// Precedence:
/// 1. Non-empty `static_token` (`VD_FIREBASE_AUTH` or `firebase_auth_env`)
/// 2. Non-empty `refresh_token` + `api_key` (`VD_FIREBASE_REFRESH_TOKEN` + `VD_FIREBASE_API_KEY` or TOML)
/// 3. Loaded `stored_auth` (skipped for loopback URLs unless `explicit_cli_auth_file` is `true`)
/// 4. [`FirebaseAuthSource::None`]
pub fn resolve_firebase_auth_source(inputs: &AuthResolutionInputs) -> FirebaseAuthSource {
    if let Some(token) = non_empty_trimmed(inputs.static_token.as_deref()) {
        return FirebaseAuthSource::StaticToken(token.to_owned());
    }
    if let Some(refresh_cfg) = build_env_refresh_config(inputs) {
        return FirebaseAuthSource::RefreshToken(refresh_cfg);
    }
    if let Some(stored_cfg) = build_stored_refresh_config(inputs) {
        return FirebaseAuthSource::RefreshToken(stored_cfg);
    }
    FirebaseAuthSource::None
}

/// Loads environment variables and optional stored credentials to resolve a [`FirebaseAuthSource`].
pub fn load_firebase_auth_source(
    firebase_url: Option<&str>,
    auth_env: &str,
    toml_api_key: Option<&str>,
    cli_auth_file: Option<&Path>,
    toml_auth_file: Option<&Path>,
) -> anyhow::Result<FirebaseAuthSource> {
    let static_token = read_firebase_auth_env(auth_env);
    let refresh_token = read_firebase_auth_env(FIREBASE_REFRESH_TOKEN_ENV);
    let api_key =
        read_firebase_auth_env(FIREBASE_API_KEY_ENV).or_else(|| non_empty_owned(toml_api_key));
    let env_auth_file = read_firebase_auth_env(FIREBASE_AUTH_FILE_ENV);
    let auth_file_path = resolve_auth_file_path(
        cli_auth_file,
        env_auth_file.as_deref(),
        toml_auth_file,
        default_auth_store_path(),
    );
    let explicit_cli_auth_file = cli_auth_file.is_some();
    let needs_stored = static_token.is_none()
        && !(refresh_token.is_some() && api_key.is_some())
        && should_read_stored_auth(firebase_url, explicit_cli_auth_file);
    let stored_auth = load_optional_stored_auth(needs_stored, auth_file_path.as_deref())?;

    Ok(resolve_firebase_auth_source(&AuthResolutionInputs {
        firebase_url: firebase_url.map(str::to_owned),
        explicit_cli_auth_file,
        static_token,
        refresh_token,
        api_key,
        stored_auth,
        auth_file_path,
    }))
}

fn should_read_stored_auth(firebase_url: Option<&str>, explicit_cli_auth_file: bool) -> bool {
    explicit_cli_auth_file || !firebase_url.is_some_and(is_loopback_firebase_url)
}

fn load_optional_stored_auth(
    should_load: bool,
    auth_file_path: Option<&Path>,
) -> anyhow::Result<Option<StoredFirebaseAuth>> {
    let Some(path) = auth_file_path.filter(|_| should_load) else {
        return Ok(None);
    };
    load_stored_auth(path)
        .with_context(|| format!("failed to load Firebase auth file {}", path.display()))
}

fn build_env_refresh_config(inputs: &AuthResolutionInputs) -> Option<FirebaseRefreshAuthConfig> {
    let refresh_token = non_empty_trimmed(inputs.refresh_token.as_deref())?;
    let api_key = non_empty_trimmed(inputs.api_key.as_deref())?;
    Some(FirebaseRefreshAuthConfig {
        api_key: api_key.to_owned(),
        refresh_token: refresh_token.to_owned(),
        email: None,
        cached_id_token: None,
        secure_token_base_url: DEFAULT_SECURE_TOKEN_BASE.to_owned(),
        persist_path: None,
        refresh_margin: DEFAULT_TOKEN_REFRESH_MARGIN,
    })
}

fn build_stored_refresh_config(inputs: &AuthResolutionInputs) -> Option<FirebaseRefreshAuthConfig> {
    if !should_read_stored_auth(
        inputs.firebase_url.as_deref(),
        inputs.explicit_cli_auth_file,
    ) {
        return None;
    }
    let stored = inputs.stored_auth.as_ref()?;
    let cached_id_token = build_cached_id_token(stored);
    Some(FirebaseRefreshAuthConfig {
        api_key: stored.api_key.clone(),
        refresh_token: stored.refresh_token.clone(),
        email: non_empty_owned(Some(stored.email.as_str())),
        cached_id_token,
        secure_token_base_url: DEFAULT_SECURE_TOKEN_BASE.to_owned(),
        persist_path: inputs.auth_file_path.clone(),
        refresh_margin: DEFAULT_TOKEN_REFRESH_MARGIN,
    })
}

fn build_cached_id_token(stored: &StoredFirebaseAuth) -> Option<CachedIdToken> {
    let id_token = non_empty_trimmed(stored.id_token.as_deref())?;
    let expires_at = stored.expires_at_micros?;
    Some(CachedIdToken {
        id_token: id_token.to_owned(),
        expires_at,
    })
}

fn non_empty_trimmed(raw: Option<&str>) -> Option<&str> {
    raw.map(str::trim).filter(|text| !text.is_empty())
}

fn non_empty_owned(raw: Option<&str>) -> Option<String> {
    non_empty_trimmed(raw).map(str::to_owned)
}

/// Selects the effective Firebase RTDB URL from explicit config, stored auth discovery, and mode flags.
pub fn select_effective_firebase_url(
    explicit_url: Option<&str>,
    stored_database_url: Option<&str>,
    disable_firebase: bool,
    auto_from_stored: bool,
) -> Option<String> {
    if disable_firebase {
        return None;
    }
    if let Some(url) = non_empty_owned(explicit_url) {
        return Some(url);
    }
    if auto_from_stored {
        return non_empty_owned(stored_database_url);
    }
    None
}

/// Resolves a Firebase RTDB URL from stored auth credentials, lazily discovering it from
/// `hosting_url` when `database_url` is not yet persisted.
pub async fn resolve_firebase_url_from_auth_store(
    cli_auth_file: Option<&Path>,
    toml_auth_file: Option<&Path>,
) -> anyhow::Result<Option<String>> {
    let env_auth_file = read_firebase_auth_env(FIREBASE_AUTH_FILE_ENV);
    let Some(auth_file_path) = resolve_auth_file_path(
        cli_auth_file,
        env_auth_file.as_deref(),
        toml_auth_file,
        default_auth_store_path(),
    ) else {
        return Ok(None);
    };
    let Some(stored) = load_stored_auth(&auth_file_path).with_context(|| {
        format!(
            "failed to load Firebase auth file {}",
            auth_file_path.display()
        )
    })?
    else {
        return Ok(None);
    };
    let discovered = resolve_stored_database_url(&stored, Some(&auth_file_path)).await?;
    Ok(non_empty_owned(discovered.as_deref()))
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
    let keepalive_ms = args.keepalive_ms.unwrap_or(base.velocidrone.keepalive_ms);
    let local_ws_addr = parse_local_ws_addr(&base.sinks.local_ws_addr, args.local_ws.as_deref())?;

    Ok(ResolvedRunOptions {
        event_config: to_event_config(&event),
        velocidrone_url,
        velocidrone_port,
        retry_interval: Duration::from_millis(retry_ms),
        keepalive_interval: resolve_keepalive_interval(keepalive_ms),
        capture_output: args.capture_out.clone(),
        checkpoint_path: args
            .checkpoint
            .clone()
            .unwrap_or(base.sinks.checkpoint_path),
        export_path: args.export.clone().or(base.sinks.export_path),
        local_ws_addr,
        firebase_url: select_effective_firebase_url(
            args.firebase_url
                .as_deref()
                .or(base.sinks.firebase_url.as_deref()),
            None,
            args.no_firebase,
            false,
        ),
        firebase_auth_env: base.sinks.firebase_auth_env,
        firebase_api_key: base.sinks.firebase_api_key,
        firebase_auth_file: args.auth_file.clone().or(base.sinks.firebase_auth_file),
        firebase_auth_source: FirebaseAuthSource::None,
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
        firebase_api_key: base.sinks.firebase_api_key,
        firebase_auth_file: args.auth_file.clone().or(base.sinks.firebase_auth_file),
        firebase_auth_source: FirebaseAuthSource::None,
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
    let keepalive_ms = args.keepalive_ms.unwrap_or(base.velocidrone.keepalive_ms);
    let local_ws_addr = parse_local_ws_addr(&base.sinks.local_ws_addr, args.local_ws.as_deref())?;

    Ok(ResolvedResumeOptions {
        checkpoint_path: args.checkpoint.clone(),
        velocidrone_url,
        velocidrone_port,
        retry_interval: Duration::from_millis(retry_ms),
        keepalive_interval: resolve_keepalive_interval(keepalive_ms),
        capture_output: args.capture_out.clone(),
        export_path: args.export.clone().or(base.sinks.export_path),
        local_ws_addr,
        firebase_url: select_effective_firebase_url(
            args.firebase_url
                .as_deref()
                .or(base.sinks.firebase_url.as_deref()),
            None,
            args.no_firebase,
            false,
        ),
        firebase_auth_env: base.sinks.firebase_auth_env,
        firebase_api_key: base.sinks.firebase_api_key,
        firebase_auth_file: args.auth_file.clone().or(base.sinks.firebase_auth_file),
        firebase_auth_source: FirebaseAuthSource::None,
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
