#![allow(missing_docs, clippy::indexing_slicing)]

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use futures_util::SinkExt;
use tempfile::tempdir;
use tokio::net::TcpListener;
use tokio::sync::{mpsc, oneshot, watch};
use tokio_tungstenite::tungstenite::Message;
use vd_cli::{
    ConnectionStatus, ResolvedReplayOptions, ResolvedResumeOptions, ResolvedRunOptions,
    SessionOutputs, SessionSnapshot, run_live_session, run_replay_session, run_resume_session,
    session_channel_pair,
};
use vd_core::{DirectorCommand, EngineOutput, EventState, StateDiff};
use vd_sinks::{FirebaseSinkUpdate, LiveStateSnapshot, LocalLiveHub, load_json_checkpoint};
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

async fn spawn_mock_ws_server(
    frames: Vec<String>,
    gate_rx: Option<oneshot::Receiver<()>>,
) -> anyhow::Result<(SocketAddr, watch::Sender<bool>, tokio::task::JoinHandle<()>)> {
    let listener = TcpListener::bind(loopback_ephemeral()).await?;
    let addr = listener.local_addr()?;
    let (stop_tx, mut stop_rx) = watch::channel(false);

    let handle = tokio::spawn(async move {
        let Ok((stream, _)) = listener.accept().await else {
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
        capture_output: Some(capture_path.clone()),
        checkpoint_path: checkpoint_path.to_path_buf(),
        export_path: Some(export_path.to_path_buf()),
        local_ws_addr: loopback_ephemeral(),
        firebase_url: None,
        firebase_auth_env: "VD_FIREBASE_AUTH".to_owned(),
        firebase_auth_token: None,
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
        capture_output: Some(dir.join("resumed.jsonl")),
        export_path: Some(export_path.to_path_buf()),
        local_ws_addr: loopback_ephemeral(),
        firebase_url: None,
        firebase_auth_env: "VD_FIREBASE_AUTH".to_owned(),
        firebase_auth_token: None,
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
