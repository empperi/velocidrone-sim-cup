#![allow(missing_docs, clippy::indexing_slicing)]

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::extract::{Path as AxumPath, Query, State};
use axum::http::{HeaderMap, StatusCode, header::AUTHORIZATION};
use axum::routing::{get, patch, put};
use futures_util::{SinkExt, StreamExt};
use serde_json::Value;
use tempfile::tempdir;
use tokio::net::TcpListener;
use tokio::sync::{Mutex, mpsc, oneshot, watch};
use tokio_tungstenite::tungstenite::Message;
use vd_cli::{
    ConnectionStatus, CupPublishTarget, ResolvedReplayOptions, ResolvedResumeOptions,
    ResolvedRunOptions, SessionOutputs, SessionSnapshot, run_live_session, run_replay_session,
    run_resume_session, session_channel_pair,
};
use vd_core::{
    DirectorCommand, EngineOutput, EventState, StateDiff, apply_command, apply_protocol_event,
};
use vd_protocol::{CaptureReader, parse_capture_event};
use vd_sinks::{
    FirebaseAuthSource, FirebaseRtdbConfig, FirebaseRtdbPublisher, FirebaseSinkUpdate,
    LiveStateSnapshot, LocalLiveHub, load_json_checkpoint,
};
use vd_types::time::{Clock, FakeClock, SystemClock, UnixMicros};
use vd_types::{
    DirectorAlert, EventConfig, EventPhase, EventResult, FinalsConfig, RaceTimeMs, TimeTrialMetric,
};

const MULTIPLAYER_HOST_FIXTURE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../testdata/captures/multiplayer_race_manager_2finishes_1abort.jsonl"
);

#[derive(Clone)]
struct SharedClock(Arc<FakeClock>);

impl Clock for SharedClock {
    fn now(&self) -> UnixMicros {
        self.0.now()
    }
}

fn loopback_ephemeral() -> SocketAddr {
    SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0)
}

fn sample_event_config() -> EventConfig {
    EventConfig {
        event_id: "test-cup-round-1".to_owned(),
        title: "Test Cup Round 1".to_owned(),
        track_name: "TBD".to_owned(),
        finals: FinalsConfig {
            target_group_size: 4,
            heats_per_final: 1,
            points_table: vec![10, 8, 6, 4],
            tie_break_by_time_trial_rank: true,
        },
    }
}

fn replay_options(
    capture_path: PathBuf,
    checkpoint_path: PathBuf,
    export_path: Option<PathBuf>,
) -> ResolvedReplayOptions {
    ResolvedReplayOptions {
        capture_path,
        speed: vd_protocol::ReplaySpeed::Instant,
        event_config: sample_event_config(),
        checkpoint_path,
        export_path,
        local_ws_addr: loopback_ephemeral(),
        firebase_url: None,
        firebase_auth_env: "VD_FIREBASE_AUTH".to_owned(),
        firebase_api_key: None,
        firebase_auth_file: None,
        firebase_auth_source: FirebaseAuthSource::None,
        cup_id: None,
        headless: true,
    }
}

async fn wait_for_snapshot<F>(
    snapshot_rx: &mut watch::Receiver<SessionSnapshot>,
    mut predicate: F,
    label: &str,
) -> anyhow::Result<SessionSnapshot>
where
    F: FnMut(&SessionSnapshot) -> bool,
{
    tokio::time::timeout(Duration::from_secs(5), async {
        let mut current = snapshot_rx.borrow_and_update().clone();
        while !predicate(&current) {
            snapshot_rx.changed().await.map_err(|err| {
                anyhow::anyhow!("snapshot channel closed waiting for {label}: {err}")
            })?;
            current = snapshot_rx.borrow_and_update().clone();
        }
        Ok::<SessionSnapshot, anyhow::Error>(current)
    })
    .await
    .map_err(|_| anyhow::anyhow!("timed out waiting for snapshot condition: {label}"))?
}

async fn accept_until_stopped(
    listener: TcpListener,
    stop_rx: &mut watch::Receiver<bool>,
) -> Option<tokio::net::TcpStream> {
    let accepted = tokio::select! {
        res = listener.accept() => res.ok(),
        _ = stop_rx.wait_for(|stop| *stop) => None,
    };
    accepted.map(|(stream, _)| stream)
}

async fn spawn_mock_ws_server(
    frames: Vec<String>,
    gate_rx: Option<oneshot::Receiver<()>>,
) -> anyhow::Result<(SocketAddr, watch::Sender<bool>, tokio::task::JoinHandle<()>)> {
    let listener = TcpListener::bind(loopback_ephemeral()).await?;
    let addr = listener.local_addr()?;
    let (stop_tx, mut stop_rx) = watch::channel(false);

    let handle = tokio::spawn(async move {
        let Some(stream) = accept_until_stopped(listener, &mut stop_rx).await else {
            return;
        };
        let Ok(mut ws) = tokio_tungstenite::accept_async(stream).await else {
            return;
        };
        if let Some(gate) = gate_rx {
            let _ = gate.await;
        }
        for frame in frames {
            if ws.send(Message::Text(frame.into())).await.is_err() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let _ = stop_rx.wait_for(|stop| *stop).await;
        let _ = ws.close(None).await;
    });

    Ok((addr, stop_tx, handle))
}

fn pilot_frame(
    name: &str,
    pos: u32,
    lap: u32,
    gate: u32,
    time_s: &str,
    finished: &str,
    uid: u64,
) -> String {
    format!(
        r#"{{"racedata":{{"{name}":{{"position":"{pos}","lap":"{lap}","gate":"{gate}","time":"{time_s}","finished":"{finished}","colour":"FFA300","uid":{uid}}}}}}}"#
    )
}

#[tokio::test]
async fn replay_instant_wait_on_eof_false_writes_checkpoint_and_reloads() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let checkpoint_path = dir.path().join("session_checkpoint.json");
    let export_path = dir.path().join("event-result.json");
    let options = replay_options(
        PathBuf::from(MULTIPLAYER_HOST_FIXTURE),
        checkpoint_path.clone(),
        Some(export_path),
    );
    let clock = FakeClock::new(UnixMicros::from_micros(1_796_566_331_000_000));
    let (bound_addr_tx, bound_addr_rx) = oneshot::channel();
    let (_handles, channels) =
        session_channel_pair(options.local_ws_addr, false, Some(bound_addr_tx));

    let state = run_replay_session(options, clock, None, false, channels).await?;
    let bound_addr = bound_addr_rx.await?;
    assert_ne!(bound_addr.port(), 0);

    assert_eq!(state.config.track_name, "2025 The World Games");
    assert_eq!(state.phase, EventPhase::TimeTrials);
    assert_eq!(state.time_trials.len(), 1);
    assert_eq!(state.time_trials[0].pilot_name, "Empperi");
    assert_eq!(state.time_trials[0].runs_count, 2);
    assert_eq!(
        state.time_trials[0].metric,
        TimeTrialMetric::ThreeConsecutive {
            total_ms: RaceTimeMs::from_millis(128_717),
        }
    );

    assert!(checkpoint_path.exists());
    let reloaded: EventState = load_json_checkpoint(&checkpoint_path)?;
    assert_eq!(reloaded, state);
    Ok(())
}

async fn fetch_http_snapshot(addr: SocketAddr) -> anyhow::Result<LiveStateSnapshot> {
    let client = reqwest::Client::builder().no_proxy().build()?;
    let snap = client
        .get(format!("http://{addr}/api/snapshot"))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    Ok(snap)
}

async fn send_cmd_and_wait<F>(
    handles: &mut vd_cli::SessionHandles,
    cmd: DirectorCommand,
    predicate: F,
    label: &str,
) -> anyhow::Result<SessionSnapshot>
where
    F: FnMut(&SessionSnapshot) -> bool,
{
    handles.cmd_tx.send(cmd).await?;
    wait_for_snapshot(&mut handles.snapshot_rx, predicate, label).await
}

#[tokio::test]
async fn replay_wait_on_eof_true_serves_http_snapshot_and_handles_commands() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let checkpoint_path = dir.path().join("session_checkpoint.json");
    let options = replay_options(
        PathBuf::from(MULTIPLAYER_HOST_FIXTURE),
        checkpoint_path.clone(),
        Some(dir.path().join("event-result.json")),
    );
    let clock = FakeClock::new(UnixMicros::from_micros(1_796_566_331_000_000));
    let (bound_tx, bound_rx) = oneshot::channel();
    let (mut handles, channels) =
        session_channel_pair(options.local_ws_addr, false, Some(bound_tx));

    let session_task = tokio::spawn(run_replay_session(options, clock, None, true, channels));
    let bound_addr = bound_rx.await?;
    let snapshot = wait_for_snapshot(
        &mut handles.snapshot_rx,
        |s| s.state.time_trials.len() == 1 && s.recent_logs.iter().any(|l| l.contains("EOF")),
        "replay EOF with Empperi",
    )
    .await?;
    assert_eq!(snapshot.connection, ConnectionStatus::Replaying);
    assert_eq!(snapshot.local_ws_addr, bound_addr);

    let http_snap = fetch_http_snapshot(bound_addr).await?;
    let meta = http_snap
        .meta
        .ok_or_else(|| anyhow::anyhow!("missing meta"))?;
    let bracket = http_snap
        .bracket
        .ok_or_else(|| anyhow::anyhow!("missing bracket"))?;
    assert_eq!(meta.track_name, "2025 The World Games");
    assert_eq!(bracket.time_trials[0].pilot_name, "Empperi");

    send_cmd_and_wait(
        &mut handles,
        DirectorCommand::CloseTimeTrials,
        |s| s.state.phase == EventPhase::BracketPreview,
        "BracketPreview",
    )
    .await?;
    send_cmd_and_wait(
        &mut handles,
        DirectorCommand::ConfirmBracket,
        |s| s.state.phase == EventPhase::FinalsRunning,
        "FinalsRunning",
    )
    .await?;

    let _ = handles.shutdown_tx.send(true);
    let final_state = session_task.await??;
    assert_eq!(final_state.phase, EventPhase::FinalsRunning);
    let persisted: EventState = load_json_checkpoint(&checkpoint_path)?;
    assert_eq!(persisted.time_trials[0].pilot_name, "Empperi");
    Ok(())
}

#[tokio::test]
async fn replay_truncated_trailing_line_logs_warning_without_crashing() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let capture_path = dir.path().join("truncated.jsonl");
    let checkpoint_path = dir.path().join("cp.json");
    let raw_content = concat!(
        r#"{"v":1,"seq":0,"ts_unix_us":1700000000000000,"elapsed_us":0,"event":{"kind":"session_started","target_url":"ws://127.0.0.1:60003","cli_version":"0.1.0"}}"#,
        "\n",
        r#"{"v":1,"seq":1,"ts_unix_us":1700000001000000,"elapsed_us":1000000,"event":{"kind":"ws_text","raw":"{\"session\":{\"playerName\":\"P1\",\"sessionName\":\"S1\",\"sceneryTitle\":\"Stadium\",\"trackName\":\"Neon+Loop\",\"raceLength\":\"3\",\"RaceMode\":\"Single\",\"quadType\":\"AUTO\",\"quadSize\":\"5inch\"}}"}}"#,
        "\n",
        r#"{"v":1,"seq":2,"ts_un"#,
    );
    std::fs::write(&capture_path, raw_content)?;

    let options = replay_options(capture_path, checkpoint_path, None);
    let clock = FakeClock::new(UnixMicros::from_micros(1_700_000_000_000_000));
    let (handles, channels) = session_channel_pair(options.local_ws_addr, false, None);

    let state = run_replay_session(options, clock, None, false, channels).await?;
    assert_eq!(state.config.track_name, "Neon Loop");

    let snap = handles.snapshot_rx.borrow().clone();
    assert!(
        snap.recent_logs
            .iter()
            .any(|line| line.to_ascii_lowercase().contains("truncated"))
    );
    Ok(())
}

async fn run_initial_live_capture_phase(
    dir: &Path,
    checkpoint_path: &Path,
    export_path: &Path,
    clock: SharedClock,
) -> anyhow::Result<()> {
    let capture_path = dir.join("live.jsonl");
    let frames = vec![
        r#"{"session":{"playerName":"PilotA","sessionName":"Heat","sceneryTitle":"Field","trackName":"Meadow+Run","raceLength":"3","RaceMode":"Single","quadType":"AUTO","quadSize":"5inch"}}"#.to_owned(),
        r#"{"racestatus":{"raceAction":"start"}}"#.to_owned(),
        pilot_frame("PilotA", 1, 1, 1, "10.000", "False", 101),
        pilot_frame("PilotA", 1, 2, 1, "20.000", "False", 101),
        pilot_frame("PilotA", 1, 3, 57, "30.000", "True", 101),
        r#"{"racestatus":{"raceAction":"race finished"}}"#.to_owned(),
    ];
    let (ws_addr, ws_stop_tx, ws_task) = spawn_mock_ws_server(frames, None).await?;
    let run_options = ResolvedRunOptions {
        event_config: sample_event_config(),
        velocidrone_url: Some(format!("ws://{ws_addr}")),
        velocidrone_port: ws_addr.port(),
        retry_interval: Duration::from_millis(50),
        keepalive_interval: None,
        capture_output: Some(capture_path.clone()),
        checkpoint_path: checkpoint_path.to_path_buf(),
        export_path: Some(export_path.to_path_buf()),
        local_ws_addr: loopback_ephemeral(),
        firebase_url: None,
        firebase_auth_env: "VD_FIREBASE_AUTH".to_owned(),
        firebase_api_key: None,
        firebase_auth_file: None,
        firebase_auth_source: FirebaseAuthSource::None,
        cup_id: None,
        headless: true,
    };
    let (mut handles, channels) = session_channel_pair(run_options.local_ws_addr, false, None);
    let live_task = tokio::spawn(run_live_session(run_options, clock, None, channels));

    let snap = wait_for_snapshot(
        &mut handles.snapshot_rx,
        |s| {
            s.state.time_trials.len() == 1 && matches!(s.connection, ConnectionStatus::Connected(_))
        },
        "PilotA committed in live TimeTrials",
    )
    .await?;
    assert_eq!(snap.state.config.track_name, "Meadow Run");
    let _ = handles.shutdown_tx.send(true);
    let _ = ws_stop_tx.send(true);
    let live_state = live_task.await??;
    let _ = ws_task.await;
    assert!(capture_path.exists());
    assert_eq!(live_state.time_trials[0].pilot_name, "PilotA");
    Ok(())
}

async fn run_resumed_finals_phase(
    dir: &Path,
    checkpoint_path: &Path,
    export_path: &Path,
    clock: SharedClock,
) -> anyhow::Result<EventState> {
    let final_frames = vec![
        r#"{"racestatus":{"raceAction":"start"}}"#.to_owned(),
        pilot_frame("PilotA", 1, 3, 57, "28.500", "True", 101),
        r#"{"racestatus":{"raceAction":"race finished"}}"#.to_owned(),
    ];
    let (gate_tx, gate_rx) = oneshot::channel();
    let (ws_addr, ws_stop_tx, ws_task) = spawn_mock_ws_server(final_frames, Some(gate_rx)).await?;
    let resume_options = ResolvedResumeOptions {
        checkpoint_path: checkpoint_path.to_path_buf(),
        velocidrone_url: Some(format!("ws://{ws_addr}")),
        velocidrone_port: ws_addr.port(),
        retry_interval: Duration::from_millis(50),
        keepalive_interval: None,
        capture_output: Some(dir.join("resumed.jsonl")),
        export_path: Some(export_path.to_path_buf()),
        local_ws_addr: loopback_ephemeral(),
        firebase_url: None,
        firebase_auth_env: "VD_FIREBASE_AUTH".to_owned(),
        firebase_api_key: None,
        firebase_auth_file: None,
        firebase_auth_source: FirebaseAuthSource::None,
        cup_id: None,
        headless: true,
    };
    let (bound_tx, bound_rx) = oneshot::channel();
    let (mut handles, channels) =
        session_channel_pair(resume_options.local_ws_addr, false, Some(bound_tx));
    let resume_task = tokio::spawn(run_resume_session(resume_options, clock, channels));
    let http_snap = fetch_http_snapshot(bound_rx.await?).await?;
    assert_eq!(
        http_snap
            .bracket
            .as_ref()
            .and_then(|b| b.time_trials.first())
            .map(|t| t.pilot_name.as_str()),
        Some("PilotA")
    );
    advance_resumed_event(&mut handles, gate_tx).await?;
    let _ = handles.shutdown_tx.send(true);
    let _ = ws_stop_tx.send(true);
    let final_state = resume_task.await??;
    let _ = ws_task.await;
    Ok(final_state)
}

async fn advance_resumed_event(
    handles: &mut vd_cli::SessionHandles,
    gate_tx: oneshot::Sender<()>,
) -> anyhow::Result<()> {
    send_cmd_and_wait(
        handles,
        DirectorCommand::CloseTimeTrials,
        |s| s.state.phase == EventPhase::BracketPreview,
        "resumed BracketPreview",
    )
    .await?;
    send_cmd_and_wait(
        handles,
        DirectorCommand::ConfirmBracket,
        |s| s.state.phase == EventPhase::FinalsRunning,
        "FinalsRunning",
    )
    .await?;
    let _ = gate_tx.send(());
    wait_for_snapshot(
        &mut handles.snapshot_rx,
        |s| {
            s.alerts
                .iter()
                .any(|a| matches!(a, DirectorAlert::HeatReadyToCommit { .. }))
        },
        "A-Final heat ready",
    )
    .await?;
    send_cmd_and_wait(
        handles,
        DirectorCommand::CommitHeat,
        |s| s.state.finals.first().is_some_and(|n| n.completed),
        "A-Final completed",
    )
    .await?;
    send_cmd_and_wait(
        handles,
        DirectorCommand::FinalizeEvent,
        |s| s.state.phase == EventPhase::EventCompleted,
        "EventCompleted",
    )
    .await?;
    Ok(())
}

#[tokio::test]
async fn live_session_captures_finalizes_exports_and_resumes_cleanly() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let checkpoint_path = dir.path().join("session_checkpoint.json");
    let export_path = dir.path().join("event-result.json");
    let clock = SharedClock(Arc::new(FakeClock::new(UnixMicros::from_micros(
        1_750_000_000_000_000,
    ))));

    run_initial_live_capture_phase(dir.path(), &checkpoint_path, &export_path, clock.clone())
        .await?;
    let final_state =
        run_resumed_finals_phase(dir.path(), &checkpoint_path, &export_path, clock).await?;

    assert_eq!(final_state.phase, EventPhase::EventCompleted);
    assert!(export_path.exists());
    let exported: EventResult = serde_json::from_slice(&std::fs::read(&export_path)?)?;
    assert_eq!(exported.overall_standings.len(), 1);
    assert_eq!(exported.overall_standings[0].pilot_name, "PilotA");
    assert_eq!(exported.overall_standings[0].overall_rank, 1);
    Ok(())
}

fn empty_event_result(completed_at: UnixMicros) -> EventResult {
    EventResult {
        schema_version: 1,
        event: sample_event_config(),
        completed_at,
        time_trials: Vec::new(),
        finals: Vec::new(),
        overall_standings: Vec::new(),
    }
}

#[tokio::test]
async fn session_outputs_routes_diffs_to_hub_firebase_checkpoint_and_export() -> anyhow::Result<()>
{
    let dir = tempdir()?;
    let (checkpoint_path, export_path) =
        (dir.path().join("cp.json"), dir.path().join("export.json"));
    let hub = LocalLiveHub::new(16);
    let (fb_tx, mut fb_rx) = mpsc::channel(16);
    let outputs = SessionOutputs {
        hub: hub.clone(),
        checkpoint_path: checkpoint_path.clone(),
        export_path: export_path.clone(),
        firebase_tx: Some(fb_tx),
        cup_target: None,
    };

    let t0 = UnixMicros::from_micros(1_700_000_000_000_000);
    let state = EventState::new(sample_event_config(), t0);
    outputs.publish_initial(&state).await;
    let snap = hub.snapshot().await;
    assert!(snap.meta.is_some() && snap.bracket.is_some());
    assert!(matches!(
        fb_rx.recv().await,
        Some(FirebaseSinkUpdate::Meta(_))
    ));
    assert!(matches!(
        fb_rx.recv().await,
        Some(FirebaseSinkUpdate::Bracket(_))
    ));
    assert!(matches!(
        fb_rx.recv().await,
        Some(FirebaseSinkUpdate::ActiveHeat(None))
    ));

    let output = EngineOutput {
        diffs: vec![
            StateDiff::MetaUpdated,
            StateDiff::CheckpointRequired,
            StateDiff::EventFinalized(empty_event_result(t0)),
        ],
        alerts: Vec::new(),
    };
    outputs.dispatch_output(&state, output).await?;
    assert!(checkpoint_path.exists() && Path::new(&export_path).exists());
    assert!(matches!(
        fb_rx.recv().await,
        Some(FirebaseSinkUpdate::Meta(_))
    ));
    Ok(())
}

#[tokio::test]
async fn replay_continues_and_emits_sink_error_alert_when_checkpoint_write_fails()
-> anyhow::Result<()> {
    let dir = tempdir()?;
    let bad_checkpoint_path = dir.path().join("checkpoint_dir");
    std::fs::create_dir(&bad_checkpoint_path)?;
    let options = replay_options(
        PathBuf::from(MULTIPLAYER_HOST_FIXTURE),
        bad_checkpoint_path,
        Some(dir.path().join("event-result.json")),
    );
    let clock = FakeClock::new(UnixMicros::from_micros(1_796_566_331_000_000));
    let (mut handles, channels) = session_channel_pair(options.local_ws_addr, false, None);

    let session_task = tokio::spawn(run_replay_session(options, clock, None, true, channels));

    let eof_snap = wait_for_snapshot(
        &mut handles.snapshot_rx,
        |s| {
            s.recent_logs.iter().any(|l| l.contains("EOF"))
                && s.alerts
                    .iter()
                    .any(|a| matches!(a, DirectorAlert::SinkError { .. }))
        },
        "replay EOF with SinkError alert",
    )
    .await?;

    assert_eq!(eof_snap.state.time_trials.len(), 1);
    assert_eq!(eof_snap.state.time_trials[0].runs_count, 2);
    assert!(
        eof_snap
            .recent_logs
            .iter()
            .any(|l| l.starts_with("Sink output failed:"))
    );
    assert!(eof_snap.alerts.iter().any(|a| matches!(
        a,
        DirectorAlert::SinkError { sink, .. } if sink == "session_output"
    )));

    send_cmd_and_wait(
        &mut handles,
        DirectorCommand::CloseTimeTrials,
        |s| s.state.phase == EventPhase::BracketPreview,
        "BracketPreview after SinkError",
    )
    .await?;

    let _ = handles.shutdown_tx.send(true);
    let final_state = session_task.await??;
    assert_eq!(final_state.phase, EventPhase::BracketPreview);
    assert_eq!(final_state.time_trials[0].runs_count, 2);
    Ok(())
}

fn ws_record_line(seq: u64, ts_unix_us: u64, elapsed_us: u64, raw: &str) -> String {
    serde_json::json!({
        "v": 1,
        "seq": seq,
        "ts_unix_us": ts_unix_us,
        "elapsed_us": elapsed_us,
        "event": {
            "kind": "ws_text",
            "raw": raw,
        }
    })
    .to_string()
}

fn heat_record_lines(start_seq: u64, base_ts: u64, t0: u64, name: &str, uid: u64) -> [String; 5] {
    [
        ws_record_line(
            start_seq,
            base_ts,
            base_ts - t0,
            r#"{"racestatus":{"raceAction":"start"}}"#,
        ),
        ws_record_line(
            start_seq + 1,
            base_ts + 9_000_000,
            base_ts + 9_000_000 - t0,
            &pilot_frame(name, 1, 1, 1, "10.000", "False", uid),
        ),
        ws_record_line(
            start_seq + 2,
            base_ts + 19_000_000,
            base_ts + 19_000_000 - t0,
            &pilot_frame(name, 1, 2, 1, "20.000", "False", uid),
        ),
        ws_record_line(
            start_seq + 3,
            base_ts + 29_000_000,
            base_ts + 29_000_000 - t0,
            &pilot_frame(name, 1, 3, 57, "30.000", "True", uid),
        ),
        ws_record_line(
            start_seq + 4,
            base_ts + 30_000_000,
            base_ts + 30_000_000 - t0,
            r#"{"racestatus":{"raceAction":"race finished"}}"#,
        ),
    ]
}

fn write_two_heat_tiebreak_capture(capture_path: &Path, t0: u64) -> anyhow::Result<()> {
    let session = ws_record_line(
        0,
        t0,
        0,
        r#"{"session":{"playerName":"Alpha","sessionName":"TT","sceneryTitle":"Stadium","trackName":"Neon+Loop","raceLength":"3","RaceMode":"Single","quadType":"AUTO","quadSize":"5inch"}}"#,
    );
    let mut lines = vec![session];
    lines.extend(heat_record_lines(1, t0 + 1_000_000, t0, "Alpha", 101));
    lines.extend(heat_record_lines(6, t0 + 40_000_000, t0, "Bravo", 202));
    std::fs::write(capture_path, lines.join("\n"))?;
    Ok(())
}

#[tokio::test]
async fn replay_uses_capture_timestamps_for_non_zero_achieved_at_with_system_clock()
-> anyhow::Result<()> {
    let dir = tempdir()?;
    let capture_path = dir.path().join("two_heats_tiebreak.jsonl");
    let checkpoint_path = dir.path().join("cp.json");
    let t0 = 1_700_000_000_000_000_u64;
    write_two_heat_tiebreak_capture(&capture_path, t0)?;

    let mut options = replay_options(capture_path, checkpoint_path, None);
    options.headless = false;
    let (mut handles, channels) = session_channel_pair(options.local_ws_addr, false, None);

    let session_task = tokio::spawn(run_replay_session(
        options,
        SystemClock,
        None,
        true,
        channels,
    ));

    wait_for_snapshot(
        &mut handles.snapshot_rx,
        |s| s.recent_logs.iter().any(|l| l.contains("EOF")),
        "replay EOF before manual CommitHeat",
    )
    .await?;

    let committed_snap = send_cmd_and_wait(
        &mut handles,
        DirectorCommand::CommitHeat,
        |s| s.state.time_trials.len() == 2,
        "both pilots committed via manual CommitHeat",
    )
    .await?;

    assert_eq!(committed_snap.state.time_trials[0].pilot_name, "Alpha");
    assert_eq!(committed_snap.state.time_trials[1].pilot_name, "Bravo");
    assert!(committed_snap.state.time_trials[0].achieved_at.as_micros() > 0);
    assert!(
        committed_snap.state.time_trials[1].achieved_at
            > committed_snap.state.time_trials[0].achieved_at
    );
    assert_eq!(
        committed_snap.state.updated_at,
        UnixMicros::from_micros(t0 + 70_000_000)
    );

    let _ = handles.shutdown_tx.send(true);
    let _final_state = session_task.await??;
    Ok(())
}

#[derive(Debug, Clone)]
struct MockRtdbCall {
    method: String,
    path: String,
    ns: Option<String>,
    auth: Option<String>,
    body: Value,
}

#[derive(Clone, Default)]
struct MockSessionRtdbState {
    calls: Arc<Mutex<Vec<MockRtdbCall>>>,
    fail_cup_put: Arc<Mutex<Option<(StatusCode, String)>>>,
    cup_config_response: Arc<Mutex<(StatusCode, Value)>>,
}

fn extract_auth(headers: &HeaderMap, query: &HashMap<String, String>) -> Option<String> {
    headers
        .get(AUTHORIZATION)
        .and_then(|val| val.to_str().ok())
        .and_then(|text| text.strip_prefix("Bearer "))
        .map(str::to_owned)
        .or_else(|| query.get("auth").cloned())
}

async fn mock_live_patch(
    State(state): State<MockSessionRtdbState>,
    AxumPath(file): AxumPath<String>,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
    axum::Json(body): axum::Json<Value>,
) -> (StatusCode, String) {
    state.calls.lock().await.push(MockRtdbCall {
        method: "PATCH".to_owned(),
        path: format!("/live/{file}"),
        ns: query.get("ns").cloned(),
        auth: extract_auth(&headers, &query),
        body,
    });
    (StatusCode::OK, "null".to_owned())
}

async fn mock_live_delete(
    State(state): State<MockSessionRtdbState>,
    AxumPath(file): AxumPath<String>,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
) -> (StatusCode, String) {
    state.calls.lock().await.push(MockRtdbCall {
        method: "DELETE".to_owned(),
        path: format!("/live/{file}"),
        ns: query.get("ns").cloned(),
        auth: extract_auth(&headers, &query),
        body: Value::Null,
    });
    (StatusCode::OK, "null".to_owned())
}

async fn mock_cup_config_get(
    State(state): State<MockSessionRtdbState>,
    AxumPath((cup_id, file)): AxumPath<(String, String)>,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
) -> (StatusCode, String) {
    state.calls.lock().await.push(MockRtdbCall {
        method: "GET".to_owned(),
        path: format!("/cups/{cup_id}/{file}"),
        ns: query.get("ns").cloned(),
        auth: extract_auth(&headers, &query),
        body: Value::Null,
    });
    let (status, body) = state.cup_config_response.lock().await.clone();
    (status, body.to_string())
}

async fn mock_cup_race_put(
    State(state): State<MockSessionRtdbState>,
    AxumPath((cup_id, race_file)): AxumPath<(String, String)>,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
    axum::Json(body): axum::Json<Value>,
) -> (StatusCode, String) {
    if let Some((status, msg)) = state.fail_cup_put.lock().await.clone() {
        return (status, msg);
    }
    state.calls.lock().await.push(MockRtdbCall {
        method: "PUT".to_owned(),
        path: format!("/cups/{cup_id}/races/{race_file}"),
        ns: query.get("ns").cloned(),
        auth: extract_auth(&headers, &query),
        body,
    });
    (StatusCode::OK, "null".to_owned())
}

async fn spawn_mock_session_rtdb(
    fail_cup_put: Option<(StatusCode, String)>,
) -> anyhow::Result<(
    SocketAddr,
    MockSessionRtdbState,
    watch::Sender<bool>,
    tokio::task::JoinHandle<()>,
)> {
    let state = MockSessionRtdbState {
        calls: Arc::new(Mutex::new(Vec::new())),
        fail_cup_put: Arc::new(Mutex::new(fail_cup_put)),
        cup_config_response: Arc::new(Mutex::new((StatusCode::OK, Value::Null))),
    };
    let app = Router::new()
        .route(
            "/live/{file}",
            patch(mock_live_patch).delete(mock_live_delete),
        )
        .route("/cups/{cup_id}/{file}", get(mock_cup_config_get))
        .route("/cups/{cup_id}/races/{race_file}", put(mock_cup_race_put))
        .with_state(state.clone());
    let listener = TcpListener::bind(loopback_ephemeral()).await?;
    let addr = listener.local_addr()?;
    let (shutdown_tx, mut shutdown_rx) = watch::channel(false);
    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app)
            .with_graceful_shutdown(async move {
                let _ = shutdown_rx.wait_for(|stop| *stop).await;
            })
            .await;
    });
    Ok((addr, state, shutdown_tx, handle))
}

#[tokio::test]
async fn session_outputs_publishes_cup_race_on_finalize_and_alerts_nonfatally_on_failure()
-> anyhow::Result<()> {
    let dir = tempdir()?;
    let (bound, mock_state, rtdb_stop, rtdb_handle) = spawn_mock_session_rtdb(None).await?;
    let fb_cfg =
        FirebaseRtdbConfig::new(format!("http://{bound}?ns=demo"), Some("owner".to_owned()))?;
    let publisher = FirebaseRtdbPublisher::new(fb_cfg)?;
    let outputs = SessionOutputs {
        hub: LocalLiveHub::new(16),
        checkpoint_path: dir.path().join("cp.json"),
        export_path: dir.path().join("event-result.json"),
        firebase_tx: None,
        cup_target: Some(CupPublishTarget {
            publisher,
            cup_id: "2026-demo".to_owned(),
        }),
    };
    let t0 = UnixMicros::from_micros(1_700_000_000_000_000);
    let state = EventState::new(sample_event_config(), t0);
    let output = EngineOutput {
        diffs: vec![StateDiff::EventFinalized(empty_event_result(t0))],
        alerts: Vec::new(),
    };
    let alerts = outputs.dispatch_output(&state, output.clone()).await?;
    assert_eq!(alerts, Vec::new());
    assert!(outputs.export_path.exists());
    let calls = mock_state.calls.lock().await.clone();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].method, "PUT");
    assert_eq!(calls[0].path, "/cups/2026-demo/races/test-cup-round-1.json");
    assert_eq!(calls[0].ns.as_deref(), Some("demo"));
    assert_eq!(calls[0].auth.as_deref(), Some("owner"));

    *mock_state.fail_cup_put.lock().await =
        Some((StatusCode::INTERNAL_SERVER_ERROR, "rtdb down".to_owned()));
    let export_second = dir.path().join("event-result-2.json");
    let outputs_fail = SessionOutputs {
        export_path: export_second.clone(),
        ..outputs
    };
    let fail_alerts = outputs_fail.dispatch_output(&state, output).await?;
    assert!(export_second.exists());
    assert!(fail_alerts.iter().any(|alert| matches!(
        alert,
        DirectorAlert::SinkError { sink, message } if sink == "firebase-cup" && message.contains("500")
    )));

    let _ = rtdb_stop.send(true);
    let _ = rtdb_handle.await;
    Ok(())
}

fn write_single_pilot_capture(capture_path: &Path, t0: u64) -> anyhow::Result<()> {
    let mut lines = vec![ws_record_line(
        0,
        t0,
        0,
        r#"{"session":{"playerName":"Alpha","sessionName":"TT","sceneryTitle":"Stadium","trackName":"Neon+Loop","raceLength":"3","RaceMode":"Single","quadType":"AUTO","quadSize":"5inch"}}"#,
    )];
    lines.extend(heat_record_lines(1, t0 + 1_000_000, t0, "Alpha", 101));
    std::fs::write(capture_path, lines.join("\n"))?;
    Ok(())
}

fn build_finals_ready_state(capture_path: &Path, t0: UnixMicros) -> anyhow::Result<EventState> {
    let initial = EventState::new(sample_event_config(), t0);
    let (mut state, _) = apply_command(initial, t0, DirectorCommand::StartTimeTrials)?;
    let reader = CaptureReader::open_file(capture_path)?;
    for item in reader {
        if let vd_protocol::CaptureReadItem::Record(rec) = item?
            && let Some(ev) = parse_capture_event(&rec.event)
        {
            (state, _) = apply_protocol_event(state, rec.ts_unix_us, &ev);
        }
    }
    let (state, _) = apply_command(state, t0, DirectorCommand::CommitHeat)?;
    let (state, _) = apply_command(state, t0, DirectorCommand::CloseTimeTrials)?;
    let (state, _) = apply_command(state, t0, DirectorCommand::ConfirmBracket)?;
    Ok(state)
}

async fn advance_replay_to_finalize(handles: &mut vd_cli::SessionHandles) -> anyhow::Result<()> {
    wait_for_snapshot(
        &mut handles.snapshot_rx,
        |s| {
            s.recent_logs.iter().any(|l| l.contains("EOF"))
                && s.alerts
                    .iter()
                    .any(|a| matches!(a, DirectorAlert::HeatReadyToCommit { .. }))
        },
        "replay EOF with Finals heat ready",
    )
    .await?;
    send_cmd_and_wait(
        handles,
        DirectorCommand::CommitHeat,
        |s| s.state.finals.first().is_some_and(|n| n.completed),
        "A-Final completed",
    )
    .await?;
    send_cmd_and_wait(
        handles,
        DirectorCommand::FinalizeEvent,
        |s| s.state.phase == EventPhase::EventCompleted,
        "EventCompleted",
    )
    .await?;
    Ok(())
}

#[tokio::test]
async fn replay_with_firebase_url_and_cup_id_streams_live_and_publishes_cup_race()
-> anyhow::Result<()> {
    let dir = tempdir()?;
    let (bound, mock_state, rtdb_stop, rtdb_handle) = spawn_mock_session_rtdb(None).await?;
    let capture_path = dir.path().join("single_pilot.jsonl");
    let t0 = 1_700_000_000_000_000_u64;
    write_single_pilot_capture(&capture_path, t0)?;
    let finals_state = build_finals_ready_state(&capture_path, UnixMicros::from_micros(t0))?;

    let export_path = dir.path().join("final-export.json");
    let mut options = replay_options(
        capture_path,
        dir.path().join("cp.json"),
        Some(export_path.clone()),
    );
    options.firebase_url = Some(format!("http://{bound}?ns=demo-rtdb"));
    options.firebase_auth_source = FirebaseAuthSource::StaticToken("owner".to_owned());
    options.cup_id = Some("2026-demo".to_owned());

    let clock = SharedClock(Arc::new(FakeClock::new(UnixMicros::from_micros(t0))));
    let (mut handles, channels) = session_channel_pair(options.local_ws_addr, true, None);
    let task = tokio::spawn(run_replay_session(
        options,
        clock,
        Some(finals_state),
        true,
        channels,
    ));
    advance_replay_to_finalize(&mut handles).await?;

    let _ = handles.shutdown_tx.send(true);
    assert_eq!(task.await??.phase, EventPhase::EventCompleted);
    assert!(export_path.exists());

    let calls = mock_state.calls.lock().await.clone();
    assert!(calls.iter().any(|c| {
        c.method == "PATCH"
            && c.path == "/live/meta.json"
            && c.ns.as_deref() == Some("demo-rtdb")
            && c.auth.as_deref() == Some("owner")
    }));
    assert!(calls.iter().any(|c| {
        c.method == "PUT"
            && c.path == "/cups/2026-demo/races/test-cup-round-1.json"
            && c.ns.as_deref() == Some("demo-rtdb")
            && c.body["event"]["eventId"] == "test-cup-round-1"
    }));

    let _ = rtdb_stop.send(true);
    let _ = rtdb_handle.await;
    Ok(())
}

#[tokio::test]
async fn replay_rejects_invalid_cup_id_on_startup_when_firebase_configured() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let mut options = replay_options(
        PathBuf::from(MULTIPLAYER_HOST_FIXTURE),
        dir.path().join("cp.json"),
        None,
    );
    options.firebase_url = Some("http://127.0.0.1:9005?ns=demo".to_owned());
    options.cup_id = Some("bad/slug".to_owned());
    let clock = FakeClock::new(UnixMicros::from_micros(1_700_000_000_000_000));
    let (_handles, channels) = session_channel_pair(options.local_ws_addr, true, None);
    let res = run_replay_session(options, clock, None, false, channels).await;
    assert!(res.is_err());
    Ok(())
}

#[tokio::test]
async fn replay_warns_immediately_on_startup_when_firebase_auth_missing() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let (bound, _mock_state, rtdb_stop, rtdb_handle) = spawn_mock_session_rtdb(None).await?;
    let mut options = replay_options(
        PathBuf::from(MULTIPLAYER_HOST_FIXTURE),
        dir.path().join("cp.json"),
        None,
    );
    options.firebase_url = Some(format!("http://{bound}?ns=demo"));
    options.firebase_auth_source = FirebaseAuthSource::None;
    let clock = FakeClock::new(UnixMicros::from_micros(1_700_000_000_000_000));
    let (handles, channels) = session_channel_pair(options.local_ws_addr, true, None);
    let task = tokio::spawn(run_replay_session(options, clock, None, false, channels));
    let res = task.await??;
    assert_eq!(res.phase, EventPhase::TimeTrials);
    let snap = handles.snapshot_rx.borrow().clone();
    assert!(snap.alerts.iter().any(|alert| {
        matches!(
            alert,
            vd_types::DirectorAlert::SinkError { sink, message }
                if sink == "firebase-auth" && message.contains("VD_FIREBASE_AUTH")
        )
    }));
    let _ = rtdb_stop.send(true);
    let _ = rtdb_handle.await;
    Ok(())
}

async fn wait_for_http_meta(
    addr: SocketAddr,
    mut predicate: impl FnMut(bool, UnixMicros) -> bool,
    label: &str,
) -> anyhow::Result<(bool, UnixMicros)> {
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let Some(meta) = fetch_http_snapshot(addr).await?.meta
                && predicate(meta.active, meta.updated_at)
            {
                return Ok::<(bool, UnixMicros), anyhow::Error>((meta.active, meta.updated_at));
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .map_err(|_| anyhow::anyhow!("timed out waiting for HTTP meta: {label}"))?
}

fn spawn_local_ws_recorder(
    addr: SocketAddr,
) -> tokio::task::JoinHandle<anyhow::Result<Vec<String>>> {
    tokio::spawn(async move {
        let (mut ws, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/ws")).await?;
        let mut texts = Vec::new();
        let mut keep_reading = true;
        let _ = tokio::time::timeout(Duration::from_secs(5), async {
            while keep_reading {
                match ws.next().await {
                    Some(Ok(Message::Text(text))) => {
                        let body = text.to_string();
                        keep_reading = !body.contains("\"active\":false");
                        texts.push(body);
                    }
                    _ => keep_reading = false,
                }
            }
            let _ = ws.close(None).await;
        })
        .await;
        Ok(texts)
    })
}

fn heartbeat_run_options(
    dir: &Path,
    ws_addr: SocketAddr,
    rtdb_addr: SocketAddr,
    checkpoint_path: PathBuf,
) -> ResolvedRunOptions {
    ResolvedRunOptions {
        event_config: sample_event_config(),
        velocidrone_url: Some(format!("ws://{ws_addr}")),
        velocidrone_port: ws_addr.port(),
        retry_interval: Duration::from_millis(50),
        keepalive_interval: None,
        capture_output: Some(dir.join("live_heartbeat.jsonl")),
        checkpoint_path,
        export_path: Some(dir.join("event-result.json")),
        local_ws_addr: loopback_ephemeral(),
        firebase_url: Some(format!("http://{rtdb_addr}?ns=demo-rtdb")),
        firebase_auth_env: "VD_FIREBASE_AUTH".to_owned(),
        firebase_api_key: None,
        firebase_auth_file: None,
        firebase_auth_source: FirebaseAuthSource::StaticToken("owner".to_owned()),
        cup_id: None,
        headless: true,
    }
}

fn assert_heartbeat_and_offline_rtdb_calls(calls: &[MockRtdbCall], t1: UnixMicros, t2: UnixMicros) {
    let has_meta_patch = |active: bool, ts: UnixMicros| {
        calls.iter().any(|c| {
            c.method == "PATCH"
                && c.path == "/live/meta.json"
                && c.body["active"] == active
                && c.body["updatedAt"] == ts.as_micros()
        })
    };
    assert!(has_meta_patch(true, t1));
    assert!(has_meta_patch(false, t2));
    let non_meta_writes = calls.iter().filter(|c| c.path != "/live/meta.json").count();
    assert_eq!(non_meta_writes, 2);
}

#[tokio::test]
async fn live_session_emits_heartbeat_meta_and_marks_offline_on_shutdown() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let checkpoint_path = dir.path().join("session_checkpoint.json");
    let (rtdb_addr, mock_state, rtdb_stop, rtdb_handle) = spawn_mock_session_rtdb(None).await?;
    let (ws_addr, ws_stop_tx, ws_task) = spawn_mock_ws_server(Vec::new(), None).await?;
    let (t0, t1, t2) = (
        UnixMicros::from_micros(1_750_000_000_000_000),
        UnixMicros::from_micros(1_750_000_060_000_000),
        UnixMicros::from_micros(1_750_000_070_000_000),
    );
    let fake_clock = Arc::new(FakeClock::new(t0));
    let run_options =
        heartbeat_run_options(dir.path(), ws_addr, rtdb_addr, checkpoint_path.clone());
    let (bound_tx, bound_rx) = oneshot::channel();
    let (handles, channels) = session_channel_pair(run_options.local_ws_addr, true, Some(bound_tx));
    let live_task = tokio::spawn(vd_cli::session::run_live_session_with_heartbeat(
        run_options,
        SharedClock(fake_clock.clone()),
        None,
        channels,
        Duration::from_millis(25),
    ));

    let bound_addr = bound_rx.await?;
    let (_, initial_ts) =
        wait_for_http_meta(bound_addr, |active, _| active, "initial active meta").await?;
    assert_eq!(initial_ts, t0);
    assert!(!checkpoint_path.exists());
    let local_ws_task = spawn_local_ws_recorder(bound_addr);
    tokio::time::sleep(Duration::from_millis(10)).await;

    fake_clock.set(t1);
    let (hb_active, _) =
        wait_for_http_meta(bound_addr, |_, ts| ts >= t1, "heartbeat updated_at").await?;
    assert!(hb_active);
    assert!(!checkpoint_path.exists());

    fake_clock.set(t2);
    let _ = handles.shutdown_tx.send(true);
    let _ = ws_stop_tx.send(true);
    assert!(live_task.await??.active);
    let _ = ws_task.await;
    assert!(load_json_checkpoint::<EventState>(&checkpoint_path)?.active);
    assert_heartbeat_and_offline_rtdb_calls(&mock_state.calls.lock().await, t1, t2);
    assert!(
        local_ws_task
            .await??
            .iter()
            .any(|text| text.contains("\"active\":false"))
    );

    let _ = rtdb_stop.send(true);
    let _ = rtdb_handle.await;
    Ok(())
}

#[tokio::test]
async fn live_session_sends_keepalive_ping_to_upstream_server() -> anyhow::Result<()> {
    let listener = TcpListener::bind(loopback_ephemeral()).await?;
    let ws_addr = listener.local_addr()?;
    let server_task = tokio::spawn(async move {
        let (stream, _) = listener.accept().await?;
        let mut ws = tokio_tungstenite::accept_async(stream).await?;
        let frame = tokio::time::timeout(Duration::from_secs(2), ws.next())
            .await?
            .ok_or_else(|| anyhow::anyhow!("stream ended before keep-alive ping"))??;
        anyhow::Ok(frame)
    });

    let dir = tempdir()?;
    let run_options = ResolvedRunOptions {
        event_config: sample_event_config(),
        velocidrone_url: Some(format!("ws://{ws_addr}")),
        velocidrone_port: ws_addr.port(),
        retry_interval: Duration::from_millis(50),
        keepalive_interval: Some(Duration::from_millis(30)),
        capture_output: Some(dir.path().join("keepalive_live.jsonl")),
        checkpoint_path: dir.path().join("cp.json"),
        export_path: Some(dir.path().join("export.json")),
        local_ws_addr: loopback_ephemeral(),
        firebase_url: None,
        firebase_auth_env: "VD_FIREBASE_AUTH".to_owned(),
        firebase_api_key: None,
        firebase_auth_file: None,
        firebase_auth_source: FirebaseAuthSource::None,
        cup_id: None,
        headless: true,
    };
    let (handles, channels) = session_channel_pair(run_options.local_ws_addr, false, None);
    let live_task = tokio::spawn(run_live_session(
        run_options,
        SharedClock(Arc::new(FakeClock::new(UnixMicros::from_micros(1_000_000)))),
        None,
        channels,
    ));

    let received = server_task.await??;
    assert_eq!(received, Message::Text(r#"{"command":"ping"}"#.into()));

    let _ = handles.shutdown_tx.send(true);
    let _ = live_task.await??;
    Ok(())
}

async fn run_cup_config_startup_check(
    cup_config_response: (StatusCode, Value),
) -> anyhow::Result<(SessionSnapshot, Vec<MockRtdbCall>)> {
    let dir = tempdir()?;
    let (rtdb_addr, mock_state, rtdb_stop, rtdb_handle) = spawn_mock_session_rtdb(None).await?;
    *mock_state.cup_config_response.lock().await = cup_config_response;
    let (ws_addr, ws_stop_tx, ws_task) = spawn_mock_ws_server(Vec::new(), None).await?;
    let mut run_options = heartbeat_run_options(
        dir.path(),
        ws_addr,
        rtdb_addr,
        dir.path().join("session_checkpoint.json"),
    );
    run_options.cup_id = Some("2026-demo".to_owned());
    let (mut handles, channels) = session_channel_pair(run_options.local_ws_addr, true, None);
    let clock = SharedClock(Arc::new(FakeClock::new(UnixMicros::from_micros(
        1_750_000_000_000_000,
    ))));
    let live_task = tokio::spawn(run_live_session(run_options, clock, None, channels));

    let snap = wait_for_snapshot(
        &mut handles.snapshot_rx,
        |s| {
            s.recent_logs
                .iter()
                .any(|line| line.contains("Live session started"))
        },
        "live session startup after cup config check",
    )
    .await?;

    let _ = handles.shutdown_tx.send(true);
    let _ = ws_stop_tx.send(true);
    let _ = live_task.await??;
    let _ = ws_task.await;
    let calls = mock_state.calls.lock().await.clone();
    let _ = rtdb_stop.send(true);
    let _ = rtdb_handle.await;
    Ok((snap, calls))
}

#[tokio::test]
async fn live_session_warns_when_cup_config_missing() -> anyhow::Result<()> {
    let (snap, calls) = run_cup_config_startup_check((StatusCode::OK, Value::Null)).await?;
    assert!(calls.iter().any(|c| {
        c.method == "GET"
            && c.path == "/cups/2026-demo/config.json"
            && c.ns.as_deref() == Some("demo-rtdb")
            && c.auth.as_deref() == Some("owner")
    }));
    assert!(snap.alerts.iter().any(|alert| matches!(
        alert,
        DirectorAlert::SinkError { sink, message }
            if sink == "cup_config"
                && message.contains("/cups/2026-demo/config")
                && message.contains("vd-cli cup upsert-config")
    )));
    assert!(
        snap.recent_logs
            .iter()
            .any(|line| line.contains("cup_config") && line.contains("/cups/2026-demo/config"))
    );
    Ok(())
}

#[tokio::test]
async fn live_session_emits_no_cup_config_warning_when_present() -> anyhow::Result<()> {
    let config_json = serde_json::json!({ "cupId": "2026-demo", "title": "Demo Cup" });
    let (snap, calls) = run_cup_config_startup_check((StatusCode::OK, config_json)).await?;
    assert!(
        calls
            .iter()
            .any(|c| c.method == "GET" && c.path == "/cups/2026-demo/config.json")
    );
    assert!(!snap.alerts.iter().any(
        |alert| matches!(alert, DirectorAlert::SinkError { sink, .. } if sink == "cup_config")
    ));
    Ok(())
}

#[tokio::test]
async fn live_session_starts_cleanly_when_cup_config_check_returns_500() -> anyhow::Result<()> {
    let (snap, _calls) = run_cup_config_startup_check((
        StatusCode::INTERNAL_SERVER_ERROR,
        serde_json::json!({ "error": "boom" }),
    ))
    .await?;
    assert!(!snap.alerts.iter().any(
        |alert| matches!(alert, DirectorAlert::SinkError { sink, .. } if sink == "cup_config")
    ));
    Ok(())
}
