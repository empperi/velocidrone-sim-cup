//! Async session orchestration (`run`, `replay`, `resume`) and `vd-sinks` dispatching.

use std::collections::VecDeque;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use anyhow::Context;
use tokio::sync::{mpsc, oneshot, watch};
use tokio::task::JoinHandle;
use url::Url;
use vd_core::{
    DirectorCommand, EngineOutput, EventState, StateDiff, apply_command, apply_protocol_event,
};
use vd_protocol::{
    CaptureConfig, CaptureEvent, CaptureNotification, CaptureReadItem, CaptureReader,
    CaptureRecord, CaptureSummary, ProtocolError, RateMonitorConfig, ReplaySpeed, ReplayStream,
    parse_capture_event, resolve_target_url, run_capture_session_with_tap,
};
use vd_sinks::{
    FirebaseAuthSource, FirebaseRtdbConfig, FirebaseRtdbPublisher, FirebaseSinkUpdate,
    LocalLiveHub, SinkError, bind_local_live, load_json_checkpoint, run_firebase_publisher,
    serve_local_live, validate_rtdb_slug, write_event_result, write_json_atomic,
};
use vd_types::time::{Clock, UnixMicros};
use vd_types::{DirectorAlert, EventConfig, EventPhase, EventResult, VelocidroneEvent};

use crate::cli::default_capture_path;
use crate::config::{
    ResolvedReplayOptions, ResolvedResumeOptions, ResolvedRunOptions, default_export_path,
};

const COMMAND_CHANNEL_CAPACITY: usize = 32;
const FIREBASE_CHANNEL_CAPACITY: usize = 256;
const LOCAL_HUB_CAPACITY: usize = 128;
const MAX_RECENT_LOGS: usize = 50;
const MAX_ALERTS: usize = 20;
const LOCAL_WS_SHUTDOWN_DRAIN: Duration = Duration::from_millis(500);

/// Default interval between periodic `/live/meta` heartbeat refreshes during live sessions (`60s`).
pub const DEFAULT_LIVE_HEARTBEAT_INTERVAL: Duration = Duration::from_secs(60);

/// Live telemetry source or replay connection status exposed to the TUI and tests.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConnectionStatus {
    /// Upstream `WebSocket` is disconnected with a reason or initial description.
    Disconnected(String),
    /// Actively dialing the upstream Velocidrone `WebSocket` endpoint.
    Connecting,
    /// Connected to the upstream Velocidrone `WebSocket` endpoint.
    Connected(String),
    /// Replaying a recorded `.jsonl` capture file.
    Replaying,
}

/// Lock-free live snapshot of session state published over `tokio::sync::watch`.
#[derive(Debug, Clone, PartialEq)]
pub struct SessionSnapshot {
    /// Current tournament state from the `vd-core` engine.
    pub state: EventState,
    /// Current upstream connection or replay status.
    pub connection: ConnectionStatus,
    /// Active Race Director alerts surfaced by engine transitions or transport warnings.
    pub alerts: Vec<DirectorAlert>,
    /// Bounded ring of recent human-readable session log lines.
    pub recent_logs: Vec<String>,
    /// Bound socket address of the local `axum` HTTP/WebSocket server.
    pub local_ws_addr: SocketAddr,
    /// Whether Firebase RTDB publishing is enabled for this session.
    pub firebase_enabled: bool,
}

impl SessionSnapshot {
    /// Builds an initial placeholder [`SessionSnapshot`] prior to session startup.
    pub fn placeholder(local_ws_addr: SocketAddr, firebase_enabled: bool) -> Self {
        Self {
            state: EventState::new(EventConfig::default(), UnixMicros::from_micros(0)),
            connection: ConnectionStatus::Disconnected("starting".to_owned()),
            alerts: Vec::new(),
            recent_logs: Vec::new(),
            local_ws_addr,
            firebase_enabled,
        }
    }
}

/// Caller-side handles for observing snapshots, sending commands, and stopping a session.
#[derive(Debug)]
pub struct SessionHandles {
    /// Configured local HTTP/WebSocket bind address.
    pub local_ws_addr: SocketAddr,
    /// Live [`SessionSnapshot`] receiver updated without locking.
    pub snapshot_rx: watch::Receiver<SessionSnapshot>,
    /// Channel for sending [`DirectorCommand`] actions into the running session.
    pub cmd_tx: mpsc::Sender<DirectorCommand>,
    /// Shutdown signal sender; sending `true` stops the session cleanly.
    pub shutdown_tx: watch::Sender<bool>,
}

/// Server-side channels consumed by [`run_replay_session`], [`run_live_session`], and [`run_resume_session`].
#[derive(Debug)]
pub struct SessionChannels {
    /// Incoming [`DirectorCommand`] receiver from the TUI or test harness.
    pub cmd_rx: mpsc::Receiver<DirectorCommand>,
    /// Shutdown watch receiver (`true` requests graceful exit).
    pub shutdown_rx: watch::Receiver<bool>,
    /// Snapshot publisher updated after every state or status change.
    pub snapshot_tx: watch::Sender<SessionSnapshot>,
    /// Optional oneshot notified immediately after binding the local HTTP/WS listener.
    pub bound_addr_tx: Option<oneshot::Sender<SocketAddr>>,
}

/// Creates a paired [`SessionHandles`] and [`SessionChannels`] for driving a session.
pub fn session_channel_pair(
    local_ws_addr: SocketAddr,
    firebase_enabled: bool,
    bound_addr_tx: Option<oneshot::Sender<SocketAddr>>,
) -> (SessionHandles, SessionChannels) {
    let (cmd_tx, cmd_rx) = mpsc::channel(COMMAND_CHANNEL_CAPACITY);
    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let (snapshot_tx, snapshot_rx) = watch::channel(SessionSnapshot::placeholder(
        local_ws_addr,
        firebase_enabled,
    ));

    let handles = SessionHandles {
        local_ws_addr,
        snapshot_rx,
        cmd_tx,
        shutdown_tx,
    };
    let channels = SessionChannels {
        cmd_rx,
        shutdown_rx,
        snapshot_tx,
        bound_addr_tx,
    };
    (handles, channels)
}

/// Optional Firebase RTDB target for auto-publishing finalized race results under `/cups/<cupId>`.
#[derive(Debug, Clone)]
pub struct CupPublishTarget {
    /// Configured Firebase RTDB REST client.
    pub publisher: FirebaseRtdbPublisher,
    /// Validated target cup slug (`/cups/<cupId>`).
    pub cup_id: String,
}

/// Sinks dispatcher routing `vd-core` [`StateDiff`] updates to `LocalLiveHub`,
/// atomic checkpoints, final [`vd_types::EventResult`] exports, and optional Firebase RTDB updates.
#[derive(Debug, Clone)]
pub struct SessionOutputs {
    /// Local HTTP/WebSocket live snapshot and broadcast hub.
    pub hub: LocalLiveHub,
    /// Atomic `session_checkpoint.json` destination path.
    pub checkpoint_path: PathBuf,
    /// Atomic final [`vd_types::EventResult`] JSON export path.
    pub export_path: PathBuf,
    /// Optional bounded queue feeding `vd_sinks::run_firebase_publisher`.
    pub firebase_tx: Option<mpsc::Sender<FirebaseSinkUpdate>>,
    /// Optional Firebase RTDB cup target for auto-publishing finalized results.
    pub cup_target: Option<CupPublishTarget>,
}

impl SessionOutputs {
    /// Publishes initial `meta`, `bracket`, and `active_heat` snapshots to the local hub and Firebase.
    pub async fn publish_initial(&self, state: &EventState) {
        let meta = state.to_live_meta();
        let bracket = state.to_live_bracket();
        let active_heat = state.to_live_active_heat();

        self.hub.update_meta(meta.clone()).await;
        self.hub.update_bracket(bracket.clone()).await;
        self.hub.update_active_heat(active_heat.clone()).await;

        self.send_firebase(FirebaseSinkUpdate::Meta(meta));
        self.send_firebase(FirebaseSinkUpdate::Bracket(bracket));
        self.send_firebase(FirebaseSinkUpdate::ActiveHeat(active_heat));
    }

    /// Dispatches all [`StateDiff`] values from an [`EngineOutput`] to configured sinks,
    /// returning any non-fatal sink alerts (such as best-effort Firebase cup publish errors).
    pub async fn dispatch_output(
        &self,
        state: &EventState,
        output: EngineOutput,
    ) -> anyhow::Result<Vec<DirectorAlert>> {
        let mut sink_alerts = Vec::new();
        for diff in &output.diffs {
            if let Some(alert) = self.dispatch_single_diff(state, diff).await? {
                sink_alerts.push(alert);
            }
        }
        Ok(sink_alerts)
    }

    /// Atomically persists `state` to [`Self::checkpoint_path`].
    pub fn write_checkpoint(&self, state: &EventState) -> anyhow::Result<()> {
        write_json_atomic(&self.checkpoint_path, state).with_context(|| {
            format!(
                "failed to write checkpoint {}",
                self.checkpoint_path.display()
            )
        })
    }

    async fn dispatch_single_diff(
        &self,
        state: &EventState,
        diff: &StateDiff,
    ) -> anyhow::Result<Option<DirectorAlert>> {
        match diff {
            StateDiff::MetaUpdated => {
                let meta = state.to_live_meta();
                self.hub.update_meta(meta.clone()).await;
                self.send_firebase(FirebaseSinkUpdate::Meta(meta));
            }
            StateDiff::BracketUpdated => {
                let bracket = state.to_live_bracket();
                self.hub.update_bracket(bracket.clone()).await;
                self.send_firebase(FirebaseSinkUpdate::Bracket(bracket));
            }
            StateDiff::ActiveHeatUpdated(heat) => {
                self.hub.update_active_heat(heat.clone()).await;
                self.send_firebase(FirebaseSinkUpdate::ActiveHeat(heat.clone()));
            }
            StateDiff::CheckpointRequired => self.write_checkpoint(state)?,
            StateDiff::EventFinalized(result) => {
                write_event_result(&self.export_path, result).with_context(|| {
                    format!(
                        "failed to export event result {}",
                        self.export_path.display()
                    )
                })?;
                return Ok(self.publish_cup_race_best_effort(result).await);
            }
        }
        Ok(None)
    }

    async fn publish_cup_race_best_effort(&self, result: &EventResult) -> Option<DirectorAlert> {
        let target = self.cup_target.as_ref()?;
        let Err(err) = target
            .publisher
            .put_cup_race(&target.cup_id, &result.event.event_id, result)
            .await
        else {
            return None;
        };
        tracing::warn!(
            cup_id = %target.cup_id,
            event_id = %result.event.event_id,
            error = %err,
            "failed to publish finalized event result to Firebase cup subtree"
        );
        Some(DirectorAlert::SinkError {
            sink: "firebase-cup".to_owned(),
            message: err.to_string(),
        })
    }

    fn send_firebase(&self, update: FirebaseSinkUpdate) {
        let Some(tx) = &self.firebase_tx else {
            return;
        };
        if let Err(err) = tx.try_send(update) {
            tracing::warn!(error = %err, "dropping Firebase RTDB update because queue is closed or full");
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LoopStep {
    Continue,
    Stop,
}

struct SessionRunner {
    state: EventState,
    outputs: SessionOutputs,
    snapshot_tx: watch::Sender<SessionSnapshot>,
    connection: ConnectionStatus,
    alerts: Vec<DirectorAlert>,
    recent_logs: VecDeque<String>,
    local_ws_addr: SocketAddr,
    firebase_enabled: bool,
    auto_commit_time_trials: bool,
}

impl SessionRunner {
    fn new(
        state: EventState,
        outputs: SessionOutputs,
        snapshot_tx: watch::Sender<SessionSnapshot>,
        connection: ConnectionStatus,
        local_ws_addr: SocketAddr,
        firebase_enabled: bool,
        auto_commit_time_trials: bool,
    ) -> Self {
        Self {
            state,
            outputs,
            snapshot_tx,
            connection,
            alerts: Vec::new(),
            recent_logs: VecDeque::with_capacity(MAX_RECENT_LOGS),
            local_ws_addr,
            firebase_enabled,
            auto_commit_time_trials,
        }
    }

    fn push_log(&mut self, line: String) {
        if self.recent_logs.len() >= MAX_RECENT_LOGS {
            let _ = self.recent_logs.pop_front();
        }
        self.recent_logs.push_back(line);
    }

    fn push_alerts(&mut self, incoming: &[DirectorAlert]) {
        for alert in incoming {
            self.push_single_alert(alert.clone());
        }
    }

    fn push_single_alert(&mut self, alert: DirectorAlert) {
        self.push_log(format!("Alert: {}", format_alert(&alert)));
        if self.alerts.len() >= MAX_ALERTS {
            let _ = self.alerts.remove(0);
        }
        self.alerts.push(alert);
    }

    fn clear_heat_alerts(&mut self) {
        self.alerts.retain(|alert| {
            !matches!(
                alert,
                DirectorAlert::HeatReadyToCommit { .. }
                    | DirectorAlert::UncommittedHeatPending { .. }
                    | DirectorAlert::HeatAborted
                    | DirectorAlert::RosterMismatch { .. }
            )
        });
    }

    async fn dispatch_output_resilient(&mut self, output: EngineOutput) {
        match self.outputs.dispatch_output(&self.state, output).await {
            Ok(nonfatal_alerts) => self.push_alerts(&nonfatal_alerts),
            Err(err) => {
                tracing::warn!(error = %err, "sink output failed");
                self.push_log(format!("Sink output failed: {err}"));
                self.push_single_alert(DirectorAlert::SinkError {
                    sink: "session_output".to_owned(),
                    message: err.to_string(),
                });
            }
        }
    }

    fn write_final_checkpoint(&mut self) {
        if let Err(err) = self.outputs.write_checkpoint(&self.state) {
            tracing::warn!(error = %err, "final checkpoint write failed");
            self.push_log(format!("Sink output failed: {err}"));
            self.push_single_alert(DirectorAlert::SinkError {
                sink: "session_output".to_owned(),
                message: err.to_string(),
            });
            self.publish_snapshot();
        }
    }

    async fn emit_heartbeat(&mut self, now: UnixMicros) {
        if !self.state.active {
            return;
        }
        self.state.updated_at = now;
        let meta = self.state.to_live_meta();
        self.outputs.hub.update_meta(meta.clone()).await;
        self.outputs.send_firebase(FirebaseSinkUpdate::Meta(meta));
    }

    async fn publish_offline_meta(&self, now: UnixMicros) {
        let mut meta = self.state.to_live_meta();
        meta.active = false;
        meta.updated_at = now;
        self.outputs.hub.update_meta(meta.clone()).await;
        self.outputs.send_firebase(FirebaseSinkUpdate::Meta(meta));
    }

    fn set_connected(&mut self, remote_addr: &str) {
        self.connection = ConnectionStatus::Connected(remote_addr.to_owned());
        self.alerts
            .retain(|a| !matches!(a, DirectorAlert::VelocidroneDisconnected { .. }));
        self.push_log(format!("Connected to Velocidrone ({remote_addr})"));
        self.publish_snapshot();
    }

    fn set_disconnected(&mut self, reason: String) {
        self.connection = ConnectionStatus::Disconnected(reason.clone());
        self.push_single_alert(DirectorAlert::VelocidroneDisconnected { reason });
        self.publish_snapshot();
    }

    fn publish_snapshot(&self) {
        let _ = self.snapshot_tx.send(SessionSnapshot {
            state: self.state.clone(),
            connection: self.connection.clone(),
            alerts: self.alerts.clone(),
            recent_logs: self.recent_logs.iter().cloned().collect(),
            local_ws_addr: self.local_ws_addr,
            firebase_enabled: self.firebase_enabled,
        });
    }

    async fn handle_capture_record(&mut self, record: CaptureRecord, is_live: bool) {
        if let Some(event) = parse_capture_event(&record.event) {
            self.handle_protocol_event(record.ts_unix_us, &event).await;
            return;
        }
        self.handle_non_frame_event(&record.event, is_live);
    }

    fn handle_non_frame_event(&mut self, event: &CaptureEvent, is_live: bool) {
        match event {
            CaptureEvent::Connected { remote_addr } if is_live => {
                self.set_connected(remote_addr);
            }
            CaptureEvent::Disconnected { reason } if is_live => {
                self.set_disconnected(reason.clone());
            }
            CaptureEvent::Marker { note } => {
                self.push_log(format!("Marker: {note}"));
                self.publish_snapshot();
            }
            CaptureEvent::SessionStarted { target_url, .. } => {
                self.push_log(format!("Capture started ({target_url})"));
                self.publish_snapshot();
            }
            CaptureEvent::SessionEnded { total_frames } => {
                self.push_log(format!("Capture ended ({total_frames} frames)"));
                self.publish_snapshot();
            }
            _ => {}
        }
    }

    async fn handle_protocol_event(&mut self, ts: UnixMicros, event: &VelocidroneEvent) {
        let (next_state, output) = apply_protocol_event(self.state.clone(), ts, event);
        self.state = next_state;
        let should_auto_commit = self.should_auto_commit_tt(&output.alerts);
        self.push_alerts(&output.alerts);
        self.dispatch_output_resilient(output).await;
        self.publish_snapshot();

        if should_auto_commit {
            self.handle_command(ts, DirectorCommand::CommitHeat).await;
        }
    }

    fn should_auto_commit_tt(&self, alerts: &[DirectorAlert]) -> bool {
        self.auto_commit_time_trials
            && self.state.phase == EventPhase::TimeTrials
            && alerts
                .iter()
                .any(|a| matches!(a, DirectorAlert::HeatReadyToCommit { .. }))
    }

    async fn handle_command(&mut self, ts: UnixMicros, cmd: DirectorCommand) {
        let label = format!("{cmd:?}");
        match apply_command(self.state.clone(), ts, cmd) {
            Ok((next_state, output)) => {
                self.state = next_state;
                self.clear_heat_alerts();
                self.push_alerts(&output.alerts);
                self.push_log(format!("Applied command: {label}"));
                self.dispatch_output_resilient(output).await;
            }
            Err(err) => {
                self.push_log(format!("Command {label} rejected: {err}"));
                tracing::warn!(command = %label, error = %err, "director command rejected");
            }
        }
        self.publish_snapshot();
    }

    fn handle_capture_notification(&mut self, notif: CaptureNotification) {
        match notif {
            CaptureNotification::Connecting {
                target_url,
                attempt,
            } => {
                self.connection = ConnectionStatus::Connecting;
                self.push_log(format!("Connecting #{attempt} to {target_url}"));
                self.publish_snapshot();
            }
            CaptureNotification::ConnectFailed {
                attempt, reason, ..
            } => {
                self.connection = ConnectionStatus::Disconnected(reason.clone());
                self.push_log(format!("Connect failed #{attempt}: {reason}"));
                self.publish_snapshot();
            }
            CaptureNotification::HighFrameRateWarning { measured_hz } => {
                self.push_single_alert(DirectorAlert::HighFrameRateSuspectedImu { measured_hz });
                self.publish_snapshot();
            }
            _ => {}
        }
    }
}

/// Replays a `.jsonl` capture file through `vd-core` and `LocalLiveHub`, writing checkpoints on exit.
pub async fn run_replay_session<C: Clock + 'static>(
    options: ResolvedReplayOptions,
    clock: C,
    initial_state: Option<EventState>,
    wait_on_eof: bool,
    channels: SessionChannels,
) -> anyhow::Result<EventState> {
    let (records, truncated_line) = load_replay_records(&options.capture_path)?;
    let initial_ts = replay_initial_timestamp(&records, &clock);
    let state = initialize_event_state(initial_state, options.event_config.clone(), initial_ts)?;
    let (outputs, bound_addr, aux_shutdown_tx, ws_handle, fb_handle) =
        setup_replay_sinks(&options, &state, Arc::new(clock), channels.bound_addr_tx).await?;
    outputs.publish_initial(&state).await;

    let mut runner = build_replay_runner(
        state,
        outputs,
        bound_addr,
        &options,
        channels.snapshot_tx,
        truncated_line,
    );
    drive_replay_loop(
        &mut runner,
        ReplayStream::new(records, options.speed),
        initial_ts,
        wait_on_eof,
        channels.cmd_rx,
        channels.shutdown_rx,
    )
    .await;

    stop_replay_sinks(aux_shutdown_tx, ws_handle, fb_handle).await;
    runner.write_final_checkpoint();
    Ok(runner.state)
}

type ReplaySinksSetup = (
    SessionOutputs,
    SocketAddr,
    watch::Sender<bool>,
    JoinHandle<Result<(), SinkError>>,
    Option<JoinHandle<()>>,
);

async fn setup_replay_sinks(
    options: &ResolvedReplayOptions,
    state: &EventState,
    clock: Arc<dyn Clock>,
    bound_addr_tx: Option<oneshot::Sender<SocketAddr>>,
) -> anyhow::Result<ReplaySinksSetup> {
    let cup_target = build_cup_publish_target(
        options.firebase_url.as_deref(),
        options.firebase_auth_source.clone(),
        options.cup_id.as_deref(),
        clock.clone(),
    )?;
    let (aux_shutdown_tx, aux_shutdown_rx) = watch::channel(false);
    let (firebase_tx, fb_handle) = spawn_firebase_if_configured(
        options.firebase_url.as_deref(),
        options.firebase_auth_source.clone(),
        clock,
        aux_shutdown_rx.clone(),
    )?;
    let (hub, bound_addr, ws_handle) =
        start_local_ws_server(options.local_ws_addr, bound_addr_tx, aux_shutdown_rx).await?;
    let outputs = SessionOutputs {
        hub,
        checkpoint_path: options.checkpoint_path.clone(),
        export_path: resolve_export_path(options.export_path.clone(), state),
        firebase_tx,
        cup_target,
    };
    Ok((outputs, bound_addr, aux_shutdown_tx, ws_handle, fb_handle))
}

async fn stop_replay_sinks(
    aux_shutdown_tx: watch::Sender<bool>,
    ws_handle: JoinHandle<Result<(), SinkError>>,
    fb_handle: Option<JoinHandle<()>>,
) {
    let _ = aux_shutdown_tx.send(true);
    let _ = ws_handle.await;
    if let Some(handle) = fb_handle {
        let _ = handle.await;
    }
}

fn replay_initial_timestamp(records: &[CaptureRecord], clock: &impl Clock) -> UnixMicros {
    records
        .first()
        .map_or_else(|| clock.now(), |record| record.ts_unix_us)
}

fn build_replay_runner(
    state: EventState,
    outputs: SessionOutputs,
    bound_addr: SocketAddr,
    options: &ResolvedReplayOptions,
    snapshot_tx: watch::Sender<SessionSnapshot>,
    truncated_line: Option<usize>,
) -> SessionRunner {
    let firebase_enabled = outputs.firebase_tx.is_some();
    let mut runner = SessionRunner::new(
        state,
        outputs,
        snapshot_tx,
        ConnectionStatus::Replaying,
        bound_addr,
        firebase_enabled,
        options.headless,
    );
    log_replay_startup(
        &mut runner,
        &options.capture_path,
        options.speed,
        truncated_line,
    );
    warn_missing_firebase_auth(
        &mut runner,
        options.firebase_url.as_deref(),
        &options.firebase_auth_source,
        &options.firebase_auth_env,
    );
    runner.publish_snapshot();
    runner
}

fn warn_missing_firebase_auth(
    runner: &mut SessionRunner,
    firebase_url: Option<&str>,
    auth_source: &FirebaseAuthSource,
    auth_env: &str,
) {
    if firebase_url.is_none() || auth_source.is_configured() {
        return;
    }
    runner.push_single_alert(DirectorAlert::SinkError {
        sink: "firebase-auth".to_owned(),
        message: format!(
            "No Firebase auth configured; run `vd-cli auth login` or set {auth_env} (set {auth_env}=owner for local emulator)"
        ),
    });
}

async fn warn_missing_cup_config(runner: &mut SessionRunner) {
    let Some(target) = runner.outputs.cup_target.clone() else {
        return;
    };
    match target.publisher.has_cup_config(&target.cup_id).await {
        Ok(true) => {}
        Ok(false) => {
            let cup_id = target.cup_id;
            runner.push_single_alert(DirectorAlert::SinkError {
                sink: "cup_config".to_owned(),
                message: format!(
                    "Cup config missing at /cups/{cup_id}/config — results will not appear on Cup Standings until you run: vd-cli cup upsert-config <cup-config.json>"
                ),
            });
        }
        Err(err) => {
            tracing::warn!(
                error = %err,
                cup_id = %target.cup_id,
                "failed to verify cup config presence"
            );
        }
    }
}

/// Orchestrates a live Velocidrone tournament session (`WebSocket` capture + `vd-core` + sinks)
/// using [`DEFAULT_LIVE_HEARTBEAT_INTERVAL`] for `/live/meta` heartbeats.
pub async fn run_live_session<C: Clock + Clone + 'static>(
    options: ResolvedRunOptions,
    clock: C,
    initial_state: Option<EventState>,
    channels: SessionChannels,
) -> anyhow::Result<EventState> {
    run_live_session_with_heartbeat(
        options,
        clock,
        initial_state,
        channels,
        DEFAULT_LIVE_HEARTBEAT_INTERVAL,
    )
    .await
}

/// Orchestrates a live Velocidrone tournament session (`WebSocket` capture + `vd-core` + sinks)
/// with an explicit interval for periodic `/live/meta` heartbeat refreshes.
pub async fn run_live_session_with_heartbeat<C: Clock + Clone + 'static>(
    options: ResolvedRunOptions,
    clock: C,
    initial_state: Option<EventState>,
    channels: SessionChannels,
    heartbeat_interval: Duration,
) -> anyhow::Result<EventState> {
    let target_url =
        resolve_target_url(options.velocidrone_url.as_deref(), options.velocidrone_port)?;
    let capture_path = options
        .capture_output
        .clone()
        .unwrap_or_else(|| default_capture_path(clock.now()));
    let state = initialize_event_state(initial_state, options.event_config.clone(), clock.now())?;
    let (outputs, bound_addr, live_ctx) = setup_live_sinks(
        &options,
        &state,
        target_url,
        capture_path,
        Arc::new(clock.clone()),
        channels.bound_addr_tx,
    )
    .await?;
    outputs.publish_initial(&state).await;

    let mut runner = SessionRunner::new(
        state,
        outputs.clone(),
        channels.snapshot_tx,
        ConnectionStatus::Connecting,
        bound_addr,
        outputs.firebase_tx.is_some(),
        options.headless,
    );
    warn_missing_firebase_auth(
        &mut runner,
        options.firebase_url.as_deref(),
        &options.firebase_auth_source,
        &options.firebase_auth_env,
    );
    warn_missing_cup_config(&mut runner).await;
    runner.publish_snapshot();
    run_live_runner(
        runner,
        &clock,
        live_ctx,
        channels.cmd_rx,
        channels.shutdown_rx,
        heartbeat_interval,
    )
    .await
}

async fn setup_live_sinks(
    options: &ResolvedRunOptions,
    state: &EventState,
    target_url: Url,
    capture_path: PathBuf,
    clock: Arc<dyn Clock>,
    bound_addr_tx: Option<oneshot::Sender<SocketAddr>>,
) -> anyhow::Result<(SessionOutputs, SocketAddr, LiveTaskContext)> {
    let cup_target = build_cup_publish_target(
        options.firebase_url.as_deref(),
        options.firebase_auth_source.clone(),
        options.cup_id.as_deref(),
        clock.clone(),
    )?;
    let export_path = resolve_export_path(options.export_path.clone(), state);
    let (aux_shutdown_tx, aux_shutdown_rx) = watch::channel(false);
    let (hub, bound_addr, ws_handle) = start_local_ws_server(
        options.local_ws_addr,
        bound_addr_tx,
        aux_shutdown_rx.clone(),
    )
    .await?;
    let (firebase_tx, fb_handle) = spawn_firebase_if_configured(
        options.firebase_url.as_deref(),
        options.firebase_auth_source.clone(),
        clock,
        aux_shutdown_rx.clone(),
    )?;
    let outputs = SessionOutputs {
        hub,
        checkpoint_path: options.checkpoint_path.clone(),
        export_path,
        firebase_tx,
        cup_target,
    };
    let ctx = LiveTaskContext {
        target_url,
        capture_path,
        retry_interval: options.retry_interval,
        keepalive_interval: options.keepalive_interval,
        aux_shutdown_tx,
        aux_shutdown_rx,
        ws_handle,
        fb_handle,
    };
    Ok((outputs, bound_addr, ctx))
}

struct LiveTaskContext {
    target_url: Url,
    capture_path: PathBuf,
    retry_interval: Duration,
    keepalive_interval: Option<Duration>,
    aux_shutdown_tx: watch::Sender<bool>,
    aux_shutdown_rx: watch::Receiver<bool>,
    ws_handle: JoinHandle<Result<(), SinkError>>,
    fb_handle: Option<JoinHandle<()>>,
}

async fn run_live_runner<C: Clock + Clone + 'static>(
    mut runner: SessionRunner,
    clock: &C,
    ctx: LiveTaskContext,
    cmd_rx: mpsc::Receiver<DirectorCommand>,
    shutdown_rx: watch::Receiver<bool>,
    heartbeat_interval: Duration,
) -> anyhow::Result<EventState> {
    runner.push_log(format!(
        "Live session started (target: {}, capture: {})",
        ctx.target_url,
        ctx.capture_path.display()
    ));
    runner.publish_snapshot();

    let (capture_handle, _marker_tx, notify_rx, tap_rx) = spawn_live_capture(
        ctx.target_url,
        ctx.capture_path,
        ctx.retry_interval,
        ctx.keepalive_interval,
        clock.clone(),
        ctx.aux_shutdown_rx,
    );
    drive_live_loop(
        &mut runner,
        clock,
        tap_rx,
        notify_rx,
        cmd_rx,
        shutdown_rx,
        heartbeat_interval,
    )
    .await;
    runner.publish_offline_meta(clock.now()).await;
    let capture_res = finish_live_tasks(
        ctx.aux_shutdown_tx,
        capture_handle,
        ctx.ws_handle,
        ctx.fb_handle,
    )
    .await;
    let _summary = capture_res?;
    runner.write_final_checkpoint();
    Ok(runner.state)
}

/// Restores an interrupted [`EventState`] from `checkpoint_path` and continues via [`run_live_session`].
pub async fn run_resume_session<C: Clock + Clone + 'static>(
    options: ResolvedResumeOptions,
    clock: C,
    channels: SessionChannels,
) -> anyhow::Result<EventState> {
    let loaded_state: EventState =
        load_json_checkpoint(&options.checkpoint_path).with_context(|| {
            format!(
                "failed to load checkpoint {}",
                options.checkpoint_path.display()
            )
        })?;
    let run_options = resume_to_run_options(options, &loaded_state);
    run_live_session(run_options, clock, Some(loaded_state), channels).await
}

fn resume_to_run_options(
    options: ResolvedResumeOptions,
    loaded_state: &EventState,
) -> ResolvedRunOptions {
    ResolvedRunOptions {
        event_config: loaded_state.config.clone(),
        velocidrone_url: options.velocidrone_url,
        velocidrone_port: options.velocidrone_port,
        retry_interval: options.retry_interval,
        keepalive_interval: options.keepalive_interval,
        capture_output: options.capture_output,
        checkpoint_path: options.checkpoint_path,
        export_path: options.export_path,
        local_ws_addr: options.local_ws_addr,
        firebase_url: options.firebase_url,
        firebase_auth_env: options.firebase_auth_env,
        firebase_api_key: options.firebase_api_key,
        firebase_auth_file: options.firebase_auth_file,
        firebase_auth_source: options.firebase_auth_source,
        cup_id: options.cup_id,
        headless: options.headless,
    }
}

fn initialize_event_state(
    initial_state: Option<EventState>,
    event_config: EventConfig,
    now: UnixMicros,
) -> anyhow::Result<EventState> {
    if let Some(state) = initial_state {
        return Ok(state);
    }
    let initial = EventState::new(event_config, now);
    // Auto-enter TimeTrials so live and replay telemetry are tracked without an extra setup step.
    let (started, _) = apply_command(initial, now, DirectorCommand::StartTimeTrials)?;
    Ok(started)
}

fn load_replay_records(path: &Path) -> anyhow::Result<(Vec<CaptureRecord>, Option<usize>)> {
    let mut reader = CaptureReader::open_file(path)
        .with_context(|| format!("failed to open capture file {}", path.display()))?;
    reader.try_fold((Vec::new(), None), |mut acc, item| {
        let parsed =
            item.with_context(|| format!("failed to read capture record in {}", path.display()))?;
        match parsed {
            CaptureReadItem::Record(record) => acc.0.push(record),
            CaptureReadItem::TruncatedTrailingLine { line, .. } => acc.1 = Some(line),
        }
        Ok(acc)
    })
}

fn log_replay_startup(
    runner: &mut SessionRunner,
    capture_path: &Path,
    speed: ReplaySpeed,
    truncated_line: Option<usize>,
) {
    runner.push_log(format!("Replaying {} ({speed:?})", capture_path.display()));
    if let Some(line) = truncated_line {
        tracing::warn!(line, path = %capture_path.display(), "ignored truncated trailing capture line");
        runner.push_log(format!(
            "Warning: ignored truncated trailing JSONL line {line}"
        ));
    }
}

fn resolve_export_path(explicit: Option<PathBuf>, state: &EventState) -> PathBuf {
    explicit.unwrap_or_else(|| default_export_path(&state.config.event_id))
}

async fn start_local_ws_server(
    addr: SocketAddr,
    bound_addr_tx: Option<oneshot::Sender<SocketAddr>>,
    shutdown_rx: watch::Receiver<bool>,
) -> anyhow::Result<(LocalLiveHub, SocketAddr, JoinHandle<Result<(), SinkError>>)> {
    let hub = LocalLiveHub::new(LOCAL_HUB_CAPACITY);
    let (bound_addr, listener, router) = bind_local_live(addr, hub.clone()).await?;
    if let Some(sender) = bound_addr_tx {
        let _ = sender.send(bound_addr);
    }
    let handle = tokio::spawn(serve_local_live(listener, router, shutdown_rx));
    Ok((hub, bound_addr, handle))
}

type LiveCaptureSpawn = (
    JoinHandle<Result<CaptureSummary, ProtocolError>>,
    mpsc::Sender<String>,
    mpsc::UnboundedReceiver<CaptureNotification>,
    mpsc::UnboundedReceiver<CaptureRecord>,
);

fn spawn_live_capture<C: Clock + 'static>(
    target_url: Url,
    output_path: PathBuf,
    retry_interval: Duration,
    keepalive_interval: Option<Duration>,
    clock: C,
    shutdown_rx: watch::Receiver<bool>,
) -> LiveCaptureSpawn {
    let capture_config = CaptureConfig {
        target_url,
        output_path,
        retry_interval,
        keepalive_interval,
        initial_note: None,
        cli_version: env!("CARGO_PKG_VERSION").to_owned(),
        rate_config: RateMonitorConfig::default(),
    };
    let (marker_tx, marker_rx) = mpsc::channel(1);
    let (notify_tx, notify_rx) = mpsc::unbounded_channel();
    let (tap_tx, tap_rx) = mpsc::unbounded_channel();
    let handle = tokio::spawn(run_capture_session_with_tap(
        capture_config,
        clock,
        marker_rx,
        shutdown_rx,
        notify_tx,
        Some(tap_tx),
    ));
    (handle, marker_tx, notify_rx, tap_rx)
}

type FirebaseSpawn = (
    Option<mpsc::Sender<FirebaseSinkUpdate>>,
    Option<JoinHandle<()>>,
);

fn build_cup_publish_target(
    firebase_url: Option<&str>,
    auth_source: FirebaseAuthSource,
    cup_id: Option<&str>,
    clock: Arc<dyn Clock>,
) -> anyhow::Result<Option<CupPublishTarget>> {
    let (Some(url), Some(cup_id)) = (firebase_url, cup_id) else {
        return Ok(None);
    };
    validate_rtdb_slug(cup_id)?;
    let config = FirebaseRtdbConfig::with_auth_source(url, auth_source)?;
    let publisher = FirebaseRtdbPublisher::with_clock(config, clock)?;
    Ok(Some(CupPublishTarget {
        publisher,
        cup_id: cup_id.to_owned(),
    }))
}

fn spawn_firebase_if_configured(
    firebase_url: Option<&str>,
    auth_source: FirebaseAuthSource,
    clock: Arc<dyn Clock>,
    shutdown_rx: watch::Receiver<bool>,
) -> anyhow::Result<FirebaseSpawn> {
    let Some(url) = firebase_url else {
        return Ok((None, None));
    };
    let config = FirebaseRtdbConfig::with_auth_source(url, auth_source)?;
    let publisher = FirebaseRtdbPublisher::with_clock(config, clock.clone())?;
    let (tx, rx) = mpsc::channel(FIREBASE_CHANNEL_CAPACITY);
    let handle = tokio::spawn(run_firebase_publisher(publisher, clock, rx, shutdown_rx));
    Ok((Some(tx), Some(handle)))
}

async fn finish_live_tasks(
    aux_shutdown_tx: watch::Sender<bool>,
    capture_handle: JoinHandle<Result<CaptureSummary, ProtocolError>>,
    mut ws_handle: JoinHandle<Result<(), vd_sinks::SinkError>>,
    fb_handle: Option<JoinHandle<()>>,
) -> anyhow::Result<CaptureSummary> {
    let _ = aux_shutdown_tx.send(true);
    let capture_res = capture_handle.await.context("capture task panicked")?;
    if tokio::time::timeout(LOCAL_WS_SHUTDOWN_DRAIN, &mut ws_handle)
        .await
        .is_err()
    {
        ws_handle.abort();
        let _ = ws_handle.await;
    }
    if let Some(handle) = fb_handle {
        let _ = handle.await;
    }
    capture_res.map_err(anyhow::Error::from)
}

async fn drive_replay_loop(
    runner: &mut SessionRunner,
    mut stream: ReplayStream,
    initial_ts: UnixMicros,
    wait_on_eof: bool,
    cmd_rx: mpsc::Receiver<DirectorCommand>,
    mut shutdown_rx: watch::Receiver<bool>,
) {
    let mut cmd_opt = Some(cmd_rx);
    let mut replay_done = false;
    let mut last_record_ts = initial_ts;
    let mut step = initial_loop_step(&mut shutdown_rx);

    while matches!(step, LoopStep::Continue) {
        step = step_replay(
            runner,
            &mut stream,
            &mut last_record_ts,
            &mut replay_done,
            wait_on_eof,
            &mut cmd_opt,
            &mut shutdown_rx,
        )
        .await;
    }
}

async fn step_replay(
    runner: &mut SessionRunner,
    stream: &mut ReplayStream,
    last_record_ts: &mut UnixMicros,
    replay_done: &mut bool,
    wait_on_eof: bool,
    cmd_opt: &mut Option<mpsc::Receiver<DirectorCommand>>,
    shutdown_rx: &mut watch::Receiver<bool>,
) -> LoopStep {
    tokio::select! {
        maybe_record = next_replay_record(stream, *replay_done) => {
            handle_replay_record(runner, maybe_record, last_record_ts, replay_done, wait_on_eof).await
        }
        cmd = recv_cmd_opt(cmd_opt) => {
            runner.handle_command(*last_record_ts, cmd).await;
            LoopStep::Continue
        }
        () = wait_for_shutdown(shutdown_rx) => LoopStep::Stop,
    }
}

async fn next_replay_record(stream: &mut ReplayStream, replay_done: bool) -> Option<CaptureRecord> {
    if replay_done {
        return std::future::pending().await;
    }
    stream.next_record().await
}

async fn handle_replay_record(
    runner: &mut SessionRunner,
    maybe_record: Option<CaptureRecord>,
    last_record_ts: &mut UnixMicros,
    replay_done: &mut bool,
    wait_on_eof: bool,
) -> LoopStep {
    let Some(record) = maybe_record else {
        *replay_done = true;
        runner.push_log("Replay reached EOF.".to_owned());
        runner.publish_snapshot();
        return if wait_on_eof {
            LoopStep::Continue
        } else {
            LoopStep::Stop
        };
    };
    *last_record_ts = record.ts_unix_us;
    runner.handle_capture_record(record, false).await;
    LoopStep::Continue
}

async fn drive_live_loop<C: Clock>(
    runner: &mut SessionRunner,
    clock: &C,
    mut tap_rx: mpsc::UnboundedReceiver<CaptureRecord>,
    notify_rx: mpsc::UnboundedReceiver<CaptureNotification>,
    cmd_rx: mpsc::Receiver<DirectorCommand>,
    mut shutdown_rx: watch::Receiver<bool>,
    heartbeat_interval: Duration,
) {
    let mut notify_opt = Some(notify_rx);
    let mut cmd_opt = Some(cmd_rx);
    let period = heartbeat_interval.max(Duration::from_millis(1));
    let mut heartbeat = tokio::time::interval(period);
    heartbeat.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    heartbeat.reset();
    let mut step = initial_loop_step(&mut shutdown_rx);

    while matches!(step, LoopStep::Continue) {
        step = step_live(
            runner,
            clock,
            &mut tap_rx,
            &mut notify_opt,
            &mut cmd_opt,
            &mut shutdown_rx,
            &mut heartbeat,
        )
        .await;
    }
}

enum LiveControl {
    Notification(CaptureNotification),
    Command(DirectorCommand),
}

async fn step_live<C: Clock>(
    runner: &mut SessionRunner,
    clock: &C,
    tap_rx: &mut mpsc::UnboundedReceiver<CaptureRecord>,
    notify_opt: &mut Option<mpsc::UnboundedReceiver<CaptureNotification>>,
    cmd_opt: &mut Option<mpsc::Receiver<DirectorCommand>>,
    shutdown_rx: &mut watch::Receiver<bool>,
    heartbeat: &mut tokio::time::Interval,
) -> LoopStep {
    tokio::select! {
        maybe_record = tap_rx.recv() => handle_live_record(runner, maybe_record).await,
        control = next_live_control(notify_opt, cmd_opt) => {
            handle_live_control(runner, clock.now(), control).await
        }
        _ = heartbeat.tick() => handle_live_heartbeat(runner, clock.now()).await,
        () = wait_for_shutdown(shutdown_rx) => LoopStep::Stop,
    }
}

async fn next_live_control(
    notify_opt: &mut Option<mpsc::UnboundedReceiver<CaptureNotification>>,
    cmd_opt: &mut Option<mpsc::Receiver<DirectorCommand>>,
) -> LiveControl {
    tokio::select! {
        notif = recv_unbounded_opt(notify_opt) => LiveControl::Notification(notif),
        cmd = recv_cmd_opt(cmd_opt) => LiveControl::Command(cmd),
    }
}

async fn handle_live_control(
    runner: &mut SessionRunner,
    now: UnixMicros,
    control: LiveControl,
) -> LoopStep {
    match control {
        LiveControl::Notification(notif) => runner.handle_capture_notification(notif),
        LiveControl::Command(cmd) => runner.handle_command(now, cmd).await,
    }
    LoopStep::Continue
}

async fn handle_live_heartbeat(runner: &mut SessionRunner, now: UnixMicros) -> LoopStep {
    runner.emit_heartbeat(now).await;
    LoopStep::Continue
}

async fn handle_live_record(
    runner: &mut SessionRunner,
    maybe_record: Option<CaptureRecord>,
) -> LoopStep {
    let Some(record) = maybe_record else {
        return LoopStep::Stop;
    };
    runner.handle_capture_record(record, true).await;
    LoopStep::Continue
}

fn initial_loop_step(shutdown_rx: &mut watch::Receiver<bool>) -> LoopStep {
    if *shutdown_rx.borrow_and_update() {
        LoopStep::Stop
    } else {
        LoopStep::Continue
    }
}

async fn recv_cmd_opt(cmd_rx: &mut Option<mpsc::Receiver<DirectorCommand>>) -> DirectorCommand {
    let Some(rx) = cmd_rx.as_mut() else {
        return std::future::pending().await;
    };
    if let Some(cmd) = rx.recv().await {
        return cmd;
    }
    *cmd_rx = None;
    std::future::pending().await
}

async fn recv_unbounded_opt<T>(rx_opt: &mut Option<mpsc::UnboundedReceiver<T>>) -> T {
    let Some(rx) = rx_opt.as_mut() else {
        return std::future::pending().await;
    };
    if let Some(item) = rx.recv().await {
        return item;
    }
    *rx_opt = None;
    std::future::pending().await
}

async fn wait_for_shutdown(shutdown_rx: &mut watch::Receiver<bool>) {
    let _ = shutdown_rx.wait_for(|&stopped| stopped).await;
}

fn format_alert(alert: &DirectorAlert) -> String {
    match alert {
        DirectorAlert::RosterMismatch {
            expected_missing,
            unexpected_active,
        } => format!(
            "Roster mismatch (missing: {}, unexpected: {})",
            expected_missing.join(", "),
            unexpected_active.join(", ")
        ),
        DirectorAlert::HeatReadyToCommit { heat_number } => {
            format!("Heat #{heat_number} ready to commit")
        }
        DirectorAlert::UncommittedHeatPending { heat_number } => {
            format!("Heat #{heat_number} uncommitted pending")
        }
        DirectorAlert::HeatAborted => "Heat aborted".to_owned(),
        DirectorAlert::VelocidroneDisconnected { reason } => {
            format!("Velocidrone disconnected: {reason}")
        }
        DirectorAlert::HighFrameRateSuspectedImu { measured_hz } => {
            format!("High frame rate ({measured_hz:.1} Hz): disable Websocket IMU")
        }
        DirectorAlert::SinkError { sink, message } => {
            format!("Sink error ({sink}): {message}")
        }
    }
}
