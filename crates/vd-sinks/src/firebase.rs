//! Pure 4 Hz coalescing planner and async Firebase Realtime Database REST `PATCH` sink.

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use serde::Serialize;
use tokio::sync::{mpsc, watch};
use vd_types::time::{Clock, UnixMicros};
use vd_types::{LiveActiveHeat, LiveBracketState, LiveEventMeta};

use crate::error::SinkError;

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
    /// Optional Firebase database secret or auth token (redacted in `Debug` output).
    pub auth_token: Option<String>,
    /// Minimum interval between `/live/active_heat.json` writes (default `250ms`).
    pub min_active_heat_interval: Duration,
}

impl fmt::Debug for FirebaseRtdbConfig {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("FirebaseRtdbConfig")
            .field("database_url", &self.database_url)
            .field(
                "auth_token",
                &self.auth_token.as_ref().map(|_| "[REDACTED]"),
            )
            .field("min_active_heat_interval", &self.min_active_heat_interval)
            .finish()
    }
}

impl FirebaseRtdbConfig {
    /// Constructs and validates a [`FirebaseRtdbConfig`] with the default 4 Hz active-heat cap.
    pub fn new(
        database_url: impl Into<String>,
        auth_token: Option<String>,
    ) -> Result<Self, SinkError> {
        let config = Self {
            database_url: database_url.into(),
            auth_token,
            min_active_heat_interval: DEFAULT_MIN_ACTIVE_HEAT_INTERVAL,
        };
        config.validate()?;
        Ok(config)
    }

    /// Validates that `database_url` is a well-formed `http://` or `https://` URL.
    pub fn validate(&self) -> Result<(), SinkError> {
        let _ = normalize_base_url(&self.database_url)?;
        Ok(())
    }

    /// Builds the full target URL for `subtree`.
    pub fn subtree_url(&self, subtree: RtdbSubtree) -> Result<String, SinkError> {
        let base = normalize_base_url(&self.database_url)?;
        Ok(format!("{base}{}", subtree.path_suffix()))
    }
}

/// Builds the full target URL for `database_url` and `subtree`.
pub fn build_subtree_url(database_url: &str, subtree: RtdbSubtree) -> Result<String, SinkError> {
    let base = normalize_base_url(database_url)?;
    Ok(format!("{base}{}", subtree.path_suffix()))
}

fn normalize_base_url(raw: &str) -> Result<&str, SinkError> {
    let trimmed = raw.trim().trim_end_matches('/');
    let rest = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .ok_or_else(|| {
            SinkError::InvalidConfig("database_url must start with http:// or https://".to_owned())
        })?;
    if rest.is_empty() || rest.chars().any(char::is_whitespace) {
        return Err(SinkError::InvalidConfig(
            "database_url must include a valid host without whitespace".to_owned(),
        ));
    }
    Ok(trimmed)
}

fn is_loopback_url(raw: &str) -> bool {
    let trimmed = raw.trim();
    let authority = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .unwrap_or(trimmed);
    let host_port = authority.split('/').next().unwrap_or_default();
    host_port.starts_with("127.0.0.1")
        || host_port.starts_with("localhost")
        || host_port.starts_with("[::1]")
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

/// Async Firebase Realtime Database REST `PATCH` / `DELETE` publisher backed by `reqwest`
/// (`rustls-tls`).
#[derive(Debug, Clone)]
pub struct FirebaseRtdbPublisher {
    client: reqwest::Client,
    config: FirebaseRtdbConfig,
}

impl FirebaseRtdbPublisher {
    /// Creates a new [`FirebaseRtdbPublisher`] after validating `config`.
    pub fn new(config: FirebaseRtdbConfig) -> Result<Self, SinkError> {
        config.validate()?;
        let builder = reqwest::Client::builder().timeout(HTTP_REQUEST_TIMEOUT);
        let builder = if is_loopback_url(&config.database_url) {
            builder.no_proxy()
        } else {
            builder
        };
        let client = builder.build()?;
        Ok(Self { client, config })
    }

    /// Returns a reference to the publisher's [`FirebaseRtdbConfig`].
    pub const fn config(&self) -> &FirebaseRtdbConfig {
        &self.config
    }

    fn build_request(
        &self,
        method: reqwest::Method,
        subtree: RtdbSubtree,
    ) -> Result<reqwest::RequestBuilder, SinkError> {
        let url = self.config.subtree_url(subtree)?;
        let request = self.client.request(method, url);
        let request = match &self.config.auth_token {
            Some(token) => request.query(&[("auth", token)]),
            None => request,
        };
        Ok(request)
    }

    async fn send_request(&self, request: reqwest::RequestBuilder) -> Result<(), SinkError> {
        let response = request
            .send()
            .await
            .map_err(|err| SinkError::Http(err.without_url()))?;
        let status = response.status();
        if status.is_success() {
            return Ok(());
        }
        let body = response.text().await.unwrap_or_default();
        Err(SinkError::HttpStatus {
            status: status.as_u16(),
            body,
        })
    }

    /// Sends a single `PATCH` request to `<database_url><subtree.path_suffix()>`.
    pub async fn patch_subtree(
        &self,
        subtree: RtdbSubtree,
        payload: &serde_json::Value,
    ) -> Result<(), SinkError> {
        let request = self
            .build_request(reqwest::Method::PATCH, subtree)?
            .json(payload);
        self.send_request(request).await
    }

    /// Sends a single `DELETE` request to `<database_url><subtree.path_suffix()>`.
    pub async fn delete_subtree(&self, subtree: RtdbSubtree) -> Result<(), SinkError> {
        let request = self.build_request(reqwest::Method::DELETE, subtree)?;
        self.send_request(request).await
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
        () = wait_for_shutdown_signal(shutdown_rx) => flush_and_stop(publisher, clock, state).await,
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
    state: &mut PublisherLoopState,
) -> PublisherStep {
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
