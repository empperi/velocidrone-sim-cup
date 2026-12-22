//! Pure 4 Hz coalescing planner and async Firebase Realtime Database REST `PATCH` sink.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::sync::{mpsc, watch};
use url::Url;
use vd_types::time::{Clock, SystemClock, UnixMicros};
use vd_types::{CupConfig, EventResult, LiveActiveHeat, LiveBracketState, LiveEventMeta};

use crate::error::SinkError;
use crate::firebase_auth::{FirebaseAuthSource, FirebaseTokenManager, ResolvedAuthToken};

/// Default minimum interval between `/live/active_heat.json` writes (`250ms` = 4 Hz max).
pub const DEFAULT_MIN_ACTIVE_HEAT_INTERVAL: Duration = Duration::from_millis(250);

const HTTP_REQUEST_TIMEOUT: Duration = Duration::from_secs(10);

/// Target Firebase Realtime Database `/live/*` subtree.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RtdbSubtree {
    /// Event metadata subtree (`/live/meta.json`).
    Meta,
    /// Time Trials and Finals bracket subtree (`/live/standings_and_bracket.json`).
    StandingsAndBracket,
    /// High-frequency active heat subtree (`/live/active_heat.json`).
    ActiveHeat,
}

impl RtdbSubtree {
    /// Returns the RTDB REST JSON path suffix for this subtree.
    pub const fn path_suffix(self) -> &'static str {
        match self {
            Self::Meta => "/live/meta.json",
            Self::StandingsAndBracket => "/live/standings_and_bracket.json",
            Self::ActiveHeat => "/live/active_heat.json",
        }
    }
}

/// Planned `PATCH` operation targeting a single RTDB subtree.
#[derive(Debug, Clone, PartialEq)]
pub struct RtdbPatch {
    /// Target RTDB subtree.
    pub subtree: RtdbSubtree,
    /// JSON body payload for the `PATCH` request.
    pub payload: serde_json::Value,
}

/// Coalesced pending RTDB subtree updates awaiting flush.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PendingPatches {
    /// Pending `/live/meta.json` update, if any.
    pub meta: Option<LiveEventMeta>,
    /// Pending `/live/standings_and_bracket.json` update, if any.
    pub bracket: Option<LiveBracketState>,
    /// Pending `/live/active_heat.json` update (`Some(None)` clears the active heat).
    pub active_heat: Option<Option<LiveActiveHeat>>,
}

impl PendingPatches {
    /// Returns `true` when no subtrees have pending updates.
    pub const fn is_empty(&self) -> bool {
        self.meta.is_none() && self.bracket.is_none() && self.active_heat.is_none()
    }

    /// Merges `newer` updates into `self`, overwriting stale values for the same subtree.
    pub fn apply_update(&mut self, update: FirebaseSinkUpdate) {
        match update {
            FirebaseSinkUpdate::Meta(meta) => self.meta = Some(meta),
            FirebaseSinkUpdate::Bracket(bracket) => self.bracket = Some(bracket),
            FirebaseSinkUpdate::ActiveHeat(heat) => self.active_heat = Some(heat),
        }
    }
}

/// Incremental subtree update sent to the background Firebase RTDB publisher loop.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FirebaseSinkUpdate {
    /// Updated event metadata subtree.
    Meta(LiveEventMeta),
    /// Updated Time Trials and Finals bracket subtree.
    Bracket(LiveBracketState),
    /// Updated active heat subtree (`None` clears `/live/active_heat.json`).
    ActiveHeat(Option<LiveActiveHeat>),
}

/// Plans which pending RTDB subtrees may flush at `now`, enforcing `min_active_heat_interval`
/// on `/live/active_heat.json` while flushing `meta` and `standings_and_bracket` immediately.
pub fn plan_rtdb_flush(
    pending: PendingPatches,
    last_active_heat_sent_at: Option<UnixMicros>,
    now: UnixMicros,
    min_active_heat_interval: Duration,
) -> (PendingPatches, Option<UnixMicros>, Vec<RtdbPatch>) {
    let mut patches = Vec::new();
    if let Some(meta) = &pending.meta
        && let Some(patch) = build_patch(RtdbSubtree::Meta, meta)
    {
        patches.push(patch);
    }
    if let Some(bracket) = &pending.bracket
        && let Some(patch) = build_patch(RtdbSubtree::StandingsAndBracket, bracket)
    {
        patches.push(patch);
    }
    let heat_plan = match pending.active_heat {
        Some(heat) => plan_active_heat_patch(
            heat,
            last_active_heat_sent_at,
            now,
            min_active_heat_interval,
        ),
        None => HeatFlushPlan::Idle,
    };
    let (remaining, next_sent_at) =
        apply_heat_plan(heat_plan, last_active_heat_sent_at, now, &mut patches);
    (remaining, next_sent_at, patches)
}

enum HeatFlushPlan {
    Idle,
    Throttled(Option<LiveActiveHeat>),
    Ready(Option<RtdbPatch>),
}

fn plan_active_heat_patch(
    heat: Option<LiveActiveHeat>,
    last_sent_at: Option<UnixMicros>,
    now: UnixMicros,
    min_interval: Duration,
) -> HeatFlushPlan {
    let allowed =
        last_sent_at.is_none_or(|prev| now.elapsed_since(prev).as_duration() >= min_interval);
    if !allowed {
        return HeatFlushPlan::Throttled(heat);
    }
    HeatFlushPlan::Ready(build_patch(RtdbSubtree::ActiveHeat, &heat))
}

fn apply_heat_plan(
    plan: HeatFlushPlan,
    last_sent_at: Option<UnixMicros>,
    now: UnixMicros,
    patches: &mut Vec<RtdbPatch>,
) -> (PendingPatches, Option<UnixMicros>) {
    match plan {
        HeatFlushPlan::Idle => (PendingPatches::default(), last_sent_at),
        HeatFlushPlan::Throttled(heat) => (
            PendingPatches {
                meta: None,
                bracket: None,
                active_heat: Some(heat),
            },
            last_sent_at,
        ),
        HeatFlushPlan::Ready(patch) => {
            if let Some(p) = patch {
                patches.push(p);
            }
            (PendingPatches::default(), Some(now))
        }
    }
}

fn build_patch<T: Serialize>(subtree: RtdbSubtree, value: &T) -> Option<RtdbPatch> {
    serde_json::to_value(value)
        .ok()
        .map(|payload| RtdbPatch { subtree, payload })
}

/// Configuration for [`FirebaseRtdbPublisher`].
#[derive(Clone, PartialEq, Eq)]
pub struct FirebaseRtdbConfig {
    /// Base Firebase Realtime Database URL (must begin with `http://` or `https://`).
    pub database_url: String,
    /// Authentication strategy for outbound RTDB requests (redacted in `Debug` output).
    pub auth_source: FirebaseAuthSource,
    /// Minimum interval between `/live/active_heat.json` writes (default `250ms`).
    pub min_active_heat_interval: Duration,
}

impl fmt::Debug for FirebaseRtdbConfig {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("FirebaseRtdbConfig")
            .field("database_url", &self.database_url)
            .field("auth_source", &self.auth_source)
            .field("min_active_heat_interval", &self.min_active_heat_interval)
            .finish()
    }
}

impl FirebaseRtdbConfig {
    /// Constructs and validates a [`FirebaseRtdbConfig`] with an optional static token and the
    /// default 4 Hz active-heat cap.
    pub fn new(
        database_url: impl Into<String>,
        auth_token: Option<String>,
    ) -> Result<Self, SinkError> {
        let auth_source = match auth_token {
            Some(token) => FirebaseAuthSource::StaticToken(token),
            None => FirebaseAuthSource::None,
        };
        Self::with_auth_source(database_url, auth_source)
    }

    /// Constructs and validates a [`FirebaseRtdbConfig`] with an explicit [`FirebaseAuthSource`]
    /// and the default 4 Hz active-heat cap.
    pub fn with_auth_source(
        database_url: impl Into<String>,
        auth_source: FirebaseAuthSource,
    ) -> Result<Self, SinkError> {
        let config = Self {
            database_url: database_url.into(),
            auth_source,
            min_active_heat_interval: DEFAULT_MIN_ACTIVE_HEAT_INTERVAL,
        };
        config.validate()?;
        Ok(config)
    }

    /// Validates that `database_url` is a well-formed `http://` or `https://` URL.
    pub fn validate(&self) -> Result<(), SinkError> {
        let _ = parse_http_base_url(&self.database_url, "database_url")?;
        Ok(())
    }

    /// Builds the full target URL for `subtree`, preserving any base query parameters.
    pub fn subtree_url(&self, subtree: RtdbSubtree) -> Result<String, SinkError> {
        build_rtdb_path_url(&self.database_url, subtree.path_suffix())
    }
}

/// Single cup season entry stored under `/cups/<cupId>` in Firebase Realtime Database.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RtdbCupRecord {
    /// Cup scoring and metadata configuration (`/cups/<cupId>/config`).
    pub config: CupConfig,
    /// Finalized race results keyed by race slug (`/cups/<cupId>/races/<raceSlug>`).
    #[serde(default)]
    pub races: BTreeMap<String, EventResult>,
}

/// Validates that an RTDB cup or race slug is 1..=64 ASCII `[A-Za-z0-9_-]` characters.
pub fn validate_rtdb_slug(slug: &str) -> Result<(), SinkError> {
    if slug.is_empty() || slug.len() > 64 {
        return Err(SinkError::InvalidConfig(format!(
            "RTDB slug `{slug}` must be 1..=64 ASCII characters"
        )));
    }
    if !slug
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return Err(SinkError::InvalidConfig(format!(
            "RTDB slug `{slug}` may only contain ASCII letters, digits, `_`, and `-`"
        )));
    }
    Ok(())
}

/// Appends `json_path` cleanly onto `database_url`'s path before any existing query string
/// (preserving emulator `?ns=...` query parameters) without introducing double slashes.
pub fn build_rtdb_path_url(database_url: &str, json_path: &str) -> Result<String, SinkError> {
    let mut parsed = parse_http_base_url(database_url, "database_url")?;
    let joined = join_rtdb_path(parsed.path(), json_path);
    parsed.set_path(&joined);
    Ok(parsed.to_string())
}

/// Builds the full target URL for `database_url` and `subtree`.
pub fn build_subtree_url(database_url: &str, subtree: RtdbSubtree) -> Result<String, SinkError> {
    build_rtdb_path_url(database_url, subtree.path_suffix())
}

/// Builds the validated RTDB URL for `/cups/<cup_id>/config.json`.
pub fn build_cup_config_url(database_url: &str, cup_id: &str) -> Result<String, SinkError> {
    validate_rtdb_slug(cup_id)?;
    build_rtdb_path_url(database_url, &format!("/cups/{cup_id}/config.json"))
}

/// Builds the validated RTDB URL for `/cups/<cup_id>/races/<race_slug>.json`.
pub fn build_cup_race_url(
    database_url: &str,
    cup_id: &str,
    race_slug: &str,
) -> Result<String, SinkError> {
    validate_rtdb_slug(cup_id)?;
    validate_rtdb_slug(race_slug)?;
    build_rtdb_path_url(
        database_url,
        &format!("/cups/{cup_id}/races/{race_slug}.json"),
    )
}

/// Builds the RTDB URL for `/cups.json`.
pub fn build_cups_root_url(database_url: &str) -> Result<String, SinkError> {
    build_rtdb_path_url(database_url, "/cups.json")
}

/// Builds a `reqwest::Client` with the standard sink timeout, disabling HTTP proxies for
/// loopback targets.
pub fn build_http_client_for_url(url: &str) -> Result<reqwest::Client, SinkError> {
    let builder = reqwest::Client::builder().timeout(HTTP_REQUEST_TIMEOUT);
    let builder = if is_loopback_url(url) {
        builder.no_proxy()
    } else {
        builder
    };
    Ok(builder.build()?)
}

pub(crate) fn parse_http_base_url(raw: &str, label: &str) -> Result<Url, SinkError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_whitespace) {
        return Err(SinkError::InvalidConfig(format!(
            "{label} must include a valid host without whitespace"
        )));
    }
    let parsed = Url::parse(trimmed)
        .map_err(|err| SinkError::InvalidConfig(format!("invalid {label} `{trimmed}`: {err}")))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(SinkError::InvalidConfig(format!(
            "{label} must start with http:// or https://"
        )));
    }
    if parsed.host_str().is_none_or(str::is_empty) {
        return Err(SinkError::InvalidConfig(format!(
            "{label} must include a valid host without whitespace"
        )));
    }
    Ok(parsed)
}

fn join_rtdb_path(base_path: &str, json_path: &str) -> String {
    let prefix = base_path.trim_end_matches('/');
    let suffix = json_path.trim_start_matches('/');
    if suffix.is_empty() && prefix.is_empty() {
        return "/".to_owned();
    }
    if suffix.is_empty() {
        return prefix.to_owned();
    }
    format!("{prefix}/{suffix}")
}

pub(crate) fn collapse_whitespace(raw: &str) -> String {
    raw.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn is_loopback_url(raw: &str) -> bool {
    let Ok(parsed) = parse_http_base_url(raw, "url") else {
        return false;
    };
    matches!(parsed.host_str(), Some("127.0.0.1" | "localhost" | "[::1]"))
}

fn build_auth_client(
    auth_source: &FirebaseAuthSource,
    rtdb_client: &reqwest::Client,
) -> Result<reqwest::Client, SinkError> {
    match auth_source {
        FirebaseAuthSource::RefreshToken(cfg) => {
            build_http_client_for_url(&cfg.secure_token_base_url)
        }
        FirebaseAuthSource::None | FirebaseAuthSource::StaticToken(_) => Ok(rtdb_client.clone()),
    }
}

fn apply_resolved_auth(
    request: reqwest::RequestBuilder,
    token: Option<&ResolvedAuthToken>,
) -> reqwest::RequestBuilder {
    match token {
        Some(ResolvedAuthToken::Bearer(value)) => request.bearer_auth(value),
        Some(ResolvedAuthToken::QueryAuth(value)) => request.query(&[("auth", value)]),
        None => request,
    }
}

async fn send_with_token(
    request: reqwest::RequestBuilder,
    token: Option<&ResolvedAuthToken>,
) -> Result<reqwest::Response, SinkError> {
    apply_resolved_auth(request, token)
        .send()
        .await
        .map_err(|err| SinkError::Http(err.without_url()))
}

async fn ensure_success(response: reqwest::Response) -> Result<reqwest::Response, SinkError> {
    let status = response.status();
    if status.is_success() {
        return Ok(response);
    }
    let body = collapse_whitespace(&response.text().await.unwrap_or_default());
    Err(SinkError::HttpStatus {
        status: status.as_u16(),
        body,
    })
}

/// Returns the bounded retry backoff delay (`1s -> 2s -> 5s` cap) for a consecutive failure
/// step.
pub const fn retry_backoff_delay(failure_step: u32) -> Duration {
    match failure_step {
        0 => Duration::from_secs(1),
        1 => Duration::from_secs(2),
        _ => Duration::from_secs(5),
    }
}

/// Async Firebase Realtime Database REST `PATCH` / `PUT` / `GET` / `DELETE` publisher backed by
/// `reqwest` (`rustls-tls`) and [`FirebaseTokenManager`].
#[derive(Debug, Clone)]
pub struct FirebaseRtdbPublisher {
    client: reqwest::Client,
    config: FirebaseRtdbConfig,
    token_manager: FirebaseTokenManager,
}

impl FirebaseRtdbPublisher {
    /// Creates a new [`FirebaseRtdbPublisher`] using [`SystemClock`] after validating `config`.
    pub fn new(config: FirebaseRtdbConfig) -> Result<Self, SinkError> {
        Self::with_clock(config, Arc::new(SystemClock))
    }

    /// Creates a new [`FirebaseRtdbPublisher`] using an injected [`Clock`] for token refresh
    /// expiry checks.
    pub fn with_clock(
        config: FirebaseRtdbConfig,
        clock: Arc<dyn Clock>,
    ) -> Result<Self, SinkError> {
        config.validate()?;
        let client = build_http_client_for_url(&config.database_url)?;
        let auth_client = build_auth_client(&config.auth_source, &client)?;
        let token_manager =
            FirebaseTokenManager::new(config.auth_source.clone(), auth_client, clock);
        Ok(Self {
            client,
            config,
            token_manager,
        })
    }

    /// Returns a reference to the publisher's [`FirebaseRtdbConfig`].
    pub const fn config(&self) -> &FirebaseRtdbConfig {
        &self.config
    }

    async fn execute_with_auth<F>(&self, build: F) -> Result<reqwest::Response, SinkError>
    where
        F: Fn() -> reqwest::RequestBuilder,
    {
        let token = self.token_manager.resolve_auth_token().await?;
        let response = send_with_token(build(), token.as_ref()).await?;
        if response.status() != reqwest::StatusCode::UNAUTHORIZED
            || !self.token_manager.is_refreshable()
        {
            return Ok(response);
        }
        let refreshed = self.token_manager.force_refresh_auth_token().await?;
        send_with_token(build(), refreshed.as_ref()).await
    }

    async fn send_unit_request<F>(&self, build: F) -> Result<(), SinkError>
    where
        F: Fn() -> reqwest::RequestBuilder,
    {
        let response = self.execute_with_auth(build).await?;
        let _ = ensure_success(response).await?;
        Ok(())
    }

    async fn send_json_request<T, F>(&self, build: F) -> Result<T, SinkError>
    where
        T: serde::de::DeserializeOwned,
        F: Fn() -> reqwest::RequestBuilder,
    {
        let response = self.execute_with_auth(build).await?;
        let ok_response = ensure_success(response).await?;
        ok_response
            .json::<T>()
            .await
            .map_err(|err| SinkError::Http(err.without_url()))
    }

    /// Uploads or replaces a cup season configuration at `/cups/<cupId>/config.json`.
    pub async fn put_cup_config(&self, config: &CupConfig) -> Result<(), SinkError> {
        let url = build_cup_config_url(&self.config.database_url, &config.cup_id)?;
        self.send_unit_request(|| self.client.put(&url).json(config))
            .await
    }

    /// Returns `true` when a non-`null` cup configuration exists at `/cups/<cupId>/config.json`.
    pub async fn has_cup_config(&self, cup_id: &str) -> Result<bool, SinkError> {
        let url = build_cup_config_url(&self.config.database_url, cup_id)?;
        let raw: serde_json::Value = self.send_json_request(|| self.client.get(&url)).await?;
        Ok(!raw.is_null())
    }

    /// Uploads or replaces a finalized race result at `/cups/<cupId>/races/<raceSlug>.json`.
    pub async fn put_cup_race(
        &self,
        cup_id: &str,
        race_slug: &str,
        result: &EventResult,
    ) -> Result<(), SinkError> {
        let url = build_cup_race_url(&self.config.database_url, cup_id, race_slug)?;
        self.send_unit_request(|| self.client.put(&url).json(result))
            .await
    }

    /// Deletes a single race result at `/cups/<cupId>/races/<raceSlug>.json`.
    pub async fn delete_cup_race(&self, cup_id: &str, race_slug: &str) -> Result<(), SinkError> {
        let url = build_cup_race_url(&self.config.database_url, cup_id, race_slug)?;
        self.send_unit_request(|| self.client.delete(&url)).await
    }

    /// Deletes an entire cup season record at `/cups/<cupId>.json`.
    pub async fn delete_cup(&self, cup_id: &str) -> Result<(), SinkError> {
        validate_rtdb_slug(cup_id)?;
        let url = build_rtdb_path_url(&self.config.database_url, &format!("/cups/{cup_id}.json"))?;
        self.send_unit_request(|| self.client.delete(&url)).await
    }

    /// Fetches `/cups.json`, returning an empty map when RTDB stores `null`.
    pub async fn fetch_cups_snapshot(&self) -> Result<BTreeMap<String, RtdbCupRecord>, SinkError> {
        let url = build_cups_root_url(&self.config.database_url)?;
        let raw: serde_json::Value = self.send_json_request(|| self.client.get(&url)).await?;
        if raw.is_null() {
            return Ok(BTreeMap::new());
        }
        let normalized = normalize_rtdb_cups_value(raw);
        Ok(serde_json::from_value(normalized)?)
    }

    /// Sends a single `PATCH` request to `<database_url><subtree.path_suffix()>`.
    pub async fn patch_subtree(
        &self,
        subtree: RtdbSubtree,
        payload: &serde_json::Value,
    ) -> Result<(), SinkError> {
        let url = self.config.subtree_url(subtree)?;
        self.send_unit_request(|| self.client.patch(&url).json(payload))
            .await
    }

    /// Sends a single `DELETE` request to `<database_url><subtree.path_suffix()>`.
    pub async fn delete_subtree(&self, subtree: RtdbSubtree) -> Result<(), SinkError> {
        let url = self.config.subtree_url(subtree)?;
        self.send_unit_request(|| self.client.delete(&url)).await
    }

    /// Sends a `DELETE` request to `/live.json` to clear the live broadcast subtree.
    pub async fn delete_live_root(&self) -> Result<(), SinkError> {
        let url = build_rtdb_path_url(&self.config.database_url, "/live.json")?;
        self.send_unit_request(|| self.client.delete(&url)).await
    }

    /// Dispatches an [`RtdbPatch`] as `DELETE` when `patch.payload` is JSON `null`, or `PATCH`
    /// otherwise.
    pub async fn send_subtree_update(&self, patch: &RtdbPatch) -> Result<(), SinkError> {
        if patch.payload.is_null() {
            self.delete_subtree(patch.subtree).await
        } else {
            self.patch_subtree(patch.subtree, &patch.payload).await
        }
    }

    /// Sends a slice of [`RtdbPatch`] updates sequentially.
    pub async fn send_patches(&self, patches: &[RtdbPatch]) -> Result<(), SinkError> {
        for patch in patches {
            self.send_subtree_update(patch).await?;
        }
        Ok(())
    }

    /// Plans coalesced updates at `now` and dispatches any ready patches to Firebase RTDB.
    pub async fn flush_pending(
        &self,
        pending: PendingPatches,
        last_active_heat_sent_at: Option<UnixMicros>,
        now: UnixMicros,
    ) -> Result<(PendingPatches, Option<UnixMicros>), SinkError> {
        let (remaining, next_sent_at, patches) = plan_rtdb_flush(
            pending,
            last_active_heat_sent_at,
            now,
            self.config.min_active_heat_interval,
        );
        self.send_patches(&patches).await?;
        Ok((remaining, next_sent_at))
    }
}

struct PublisherLoopState {
    pending: PendingPatches,
    last_active_heat_sent_at: Option<UnixMicros>,
    retry_after: Option<UnixMicros>,
    backoff_step: u32,
}

#[derive(Default)]
struct AttemptedReliablePatches {
    meta: Option<LiveEventMeta>,
    bracket: Option<LiveBracketState>,
}

#[derive(Default, Clone, Copy)]
struct FlushOutcome {
    reliable_attempted: bool,
    reliable_failed: bool,
}

enum PublisherStep {
    Continue,
    Stop,
}

/// Runs a non-blocking background Firebase RTDB coalescing loop until `rx` closes or
/// `shutdown_rx` signals `true`. Errors are logged as warnings without leaking auth tokens.
pub async fn run_firebase_publisher(
    publisher: FirebaseRtdbPublisher,
    clock: Arc<dyn Clock>,
    mut rx: mpsc::Receiver<FirebaseSinkUpdate>,
    mut shutdown_rx: watch::Receiver<bool>,
) {
    let mut state = PublisherLoopState {
        pending: PendingPatches::default(),
        last_active_heat_sent_at: None,
        retry_after: None,
        backoff_step: 0,
    };
    let mut interval = tokio::time::interval(publisher.config().min_active_heat_interval);
    let mut step = PublisherStep::Continue;
    while matches!(step, PublisherStep::Continue) {
        step = step_publisher_loop(
            &publisher,
            clock.as_ref(),
            &mut rx,
            &mut shutdown_rx,
            &mut interval,
            &mut state,
        )
        .await;
    }
}

async fn step_publisher_loop(
    publisher: &FirebaseRtdbPublisher,
    clock: &dyn Clock,
    rx: &mut mpsc::Receiver<FirebaseSinkUpdate>,
    shutdown_rx: &mut watch::Receiver<bool>,
    interval: &mut tokio::time::Interval,
    state: &mut PublisherLoopState,
) -> PublisherStep {
    tokio::select! {
        maybe_update = rx.recv() => handle_incoming_update(publisher, clock, state, maybe_update).await,
        () = wait_for_next_flush(interval, state.retry_after, clock.now()) => {
            flush_and_continue(publisher, clock, state).await
        }
        () = wait_for_shutdown_signal(shutdown_rx) => flush_and_stop(publisher, clock, rx, state).await,
    }
}

async fn wait_for_next_flush(
    interval: &mut tokio::time::Interval,
    retry_after: Option<UnixMicros>,
    now: UnixMicros,
) {
    tokio::select! {
        _ = interval.tick() => {}
        () = wait_for_retry(retry_after, now) => {}
    }
}

async fn flush_and_continue(
    publisher: &FirebaseRtdbPublisher,
    clock: &dyn Clock,
    state: &mut PublisherLoopState,
) -> PublisherStep {
    flush_best_effort(publisher, clock.now(), state).await;
    PublisherStep::Continue
}

async fn flush_and_stop(
    publisher: &FirebaseRtdbPublisher,
    clock: &dyn Clock,
    rx: &mut mpsc::Receiver<FirebaseSinkUpdate>,
    state: &mut PublisherLoopState,
) -> PublisherStep {
    while let Ok(update) = rx.try_recv() {
        state.pending.apply_update(update);
    }
    flush_best_effort(publisher, clock.now(), state).await;
    PublisherStep::Stop
}

async fn wait_for_retry(retry_after: Option<UnixMicros>, now: UnixMicros) {
    let Some(deadline) = retry_after else {
        std::future::pending::<()>().await;
        return;
    };
    let delay = deadline.elapsed_since(now).as_duration();
    tokio::time::sleep(delay).await;
}

async fn wait_for_shutdown_signal(shutdown_rx: &mut watch::Receiver<bool>) {
    let _ = shutdown_rx.wait_for(|stop| *stop).await;
}

async fn handle_incoming_update(
    publisher: &FirebaseRtdbPublisher,
    clock: &dyn Clock,
    state: &mut PublisherLoopState,
    maybe_update: Option<FirebaseSinkUpdate>,
) -> PublisherStep {
    let Some(update) = maybe_update else {
        flush_best_effort(publisher, clock.now(), state).await;
        return PublisherStep::Stop;
    };
    state.pending.apply_update(update);
    flush_best_effort(publisher, clock.now(), state).await;
    PublisherStep::Continue
}

fn take_eligible_pending(state: &mut PublisherLoopState, now: UnixMicros) -> PendingPatches {
    let retry_ready = state.retry_after.is_none_or(|deadline| now >= deadline);
    if retry_ready {
        return std::mem::take(&mut state.pending);
    }
    PendingPatches {
        meta: None,
        bracket: None,
        active_heat: state.pending.active_heat.take(),
    }
}

fn merge_remaining_pending(pending: &mut PendingPatches, remaining: PendingPatches) {
    if pending.meta.is_none() {
        pending.meta = remaining.meta;
    }
    if pending.bracket.is_none() {
        pending.bracket = remaining.bracket;
    }
    if pending.active_heat.is_none() {
        pending.active_heat = remaining.active_heat;
    }
}

async fn flush_best_effort(
    publisher: &FirebaseRtdbPublisher,
    now: UnixMicros,
    state: &mut PublisherLoopState,
) {
    let eligible = take_eligible_pending(state, now);
    if eligible.is_empty() {
        return;
    }
    let attempted = AttemptedReliablePatches {
        meta: eligible.meta.clone(),
        bracket: eligible.bracket.clone(),
    };
    let (remaining, next_sent_at, patches) = plan_rtdb_flush(
        eligible,
        state.last_active_heat_sent_at,
        now,
        publisher.config().min_active_heat_interval,
    );
    merge_remaining_pending(&mut state.pending, remaining);
    state.last_active_heat_sent_at = next_sent_at;
    let mut outcome = FlushOutcome::default();
    for patch in &patches {
        send_patch_best_effort(publisher, patch, &attempted, state, &mut outcome).await;
    }
    update_retry_backoff(state, now, outcome);
}

async fn send_patch_best_effort(
    publisher: &FirebaseRtdbPublisher,
    patch: &RtdbPatch,
    attempted: &AttemptedReliablePatches,
    state: &mut PublisherLoopState,
    outcome: &mut FlushOutcome,
) {
    mark_reliable_attempted(patch.subtree, outcome);
    if let Err(err) = publisher.send_subtree_update(patch).await {
        log_and_requeue_patch_failure(patch.subtree, &err, attempted, state, outcome);
    }
}

const fn mark_reliable_attempted(subtree: RtdbSubtree, outcome: &mut FlushOutcome) {
    if matches!(
        subtree,
        RtdbSubtree::Meta | RtdbSubtree::StandingsAndBracket
    ) {
        outcome.reliable_attempted = true;
    }
}

fn log_and_requeue_patch_failure(
    subtree: RtdbSubtree,
    err: &SinkError,
    attempted: &AttemptedReliablePatches,
    state: &mut PublisherLoopState,
    outcome: &mut FlushOutcome,
) {
    tracing::warn!(subtree = ?subtree, error = %err, "firebase RTDB patch failed");
    requeue_failed_reliable_patch(subtree, attempted, state, outcome);
}

fn requeue_failed_reliable_patch(
    subtree: RtdbSubtree,
    attempted: &AttemptedReliablePatches,
    state: &mut PublisherLoopState,
    outcome: &mut FlushOutcome,
) {
    match subtree {
        RtdbSubtree::Meta => {
            requeue_if_empty(&mut state.pending.meta, attempted.meta.clone());
            outcome.reliable_failed = true;
        }
        RtdbSubtree::StandingsAndBracket => {
            requeue_if_empty(&mut state.pending.bracket, attempted.bracket.clone());
            outcome.reliable_failed = true;
        }
        RtdbSubtree::ActiveHeat => {}
    }
}

fn requeue_if_empty<T>(slot: &mut Option<T>, value: Option<T>) {
    if slot.is_none() {
        *slot = value;
    }
}

fn update_retry_backoff(state: &mut PublisherLoopState, now: UnixMicros, outcome: FlushOutcome) {
    if outcome.reliable_failed {
        let delay = retry_backoff_delay(state.backoff_step);
        state.retry_after = Some(now.saturating_add(delay));
        state.backoff_step = state.backoff_step.saturating_add(1);
        return;
    }
    if outcome.reliable_attempted {
        state.retry_after = None;
        state.backoff_step = 0;
    }
}

fn normalize_rtdb_cups_value(value: serde_json::Value) -> serde_json::Value {
    let serde_json::Value::Object(root) = value else {
        return value;
    };
    let normalized = root
        .into_iter()
        .map(|(cup_id, entry)| (cup_id, normalize_cup_entry(entry)))
        .collect();
    serde_json::Value::Object(normalized)
}

fn normalize_cup_entry(value: serde_json::Value) -> serde_json::Value {
    let serde_json::Value::Object(mut obj) = value else {
        return value;
    };
    if let Some(config) = obj.get_mut("config") {
        ensure_array_field(config, "pointsByOverallRank");
    }
    if let Some(races) = obj.get_mut("races") {
        *races = normalize_races_map(races.take());
    }
    serde_json::Value::Object(obj)
}

fn normalize_races_map(value: serde_json::Value) -> serde_json::Value {
    let serde_json::Value::Object(map) = value else {
        return value;
    };
    let normalized = map
        .into_iter()
        .map(|(slug, race)| (slug, normalize_event_result_value(race)))
        .collect();
    serde_json::Value::Object(normalized)
}

fn normalize_event_result_value(mut value: serde_json::Value) -> serde_json::Value {
    ensure_array_field(&mut value, "timeTrials");
    ensure_array_field(&mut value, "finals");
    ensure_array_field(&mut value, "overallStandings");
    if let Some(event) = value.get_mut("event")
        && let Some(finals) = event.get_mut("finals")
    {
        ensure_array_field(finals, "pointsTable");
    }
    if let Some(finals) = value
        .get_mut("finals")
        .and_then(serde_json::Value::as_array_mut)
    {
        for node in finals {
            normalize_final_node_value(node);
        }
    }
    value
}

fn normalize_final_node_value(node: &mut serde_json::Value) {
    ensure_array_field(node, "standings");
    if let Some(standings) = node
        .get_mut("standings")
        .and_then(serde_json::Value::as_array_mut)
    {
        for row in standings {
            ensure_array_field(row, "heatResults");
        }
    }
}

fn ensure_array_field(value: &mut serde_json::Value, key: &str) {
    let Some(obj) = value.as_object_mut() else {
        return;
    };
    if obj.get(key).is_none_or(serde_json::Value::is_null) {
        obj.insert(key.to_owned(), serde_json::Value::Array(Vec::new()));
    }
}
