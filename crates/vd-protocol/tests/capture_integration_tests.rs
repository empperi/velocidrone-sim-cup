#![allow(missing_docs, clippy::indexing_slicing)]

use std::error::Error;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, watch};
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;
use vd_protocol::{
    CaptureConfig, CaptureEvent, CaptureNotification, CaptureReadItem, CaptureReader,
    CaptureRecord, DEFAULT_KEEPALIVE_INTERVAL, RateMonitorConfig, VELOCIDRONE_PING_COMMAND,
    build_keepalive_message, effective_keepalive_interval, run_capture_session,
    run_capture_session_with_tap, truncate_preview,
};
use vd_types::time::{Clock, ElapsedMicros, FakeClock, UnixMicros};

#[derive(Clone)]
struct SharedClock(Arc<FakeClock>);

impl Clock for SharedClock {
    fn now(&self) -> UnixMicros {
        self.0.now()
    }
}

async fn recv_until<F>(
    notify_rx: &mut mpsc::UnboundedReceiver<CaptureNotification>,
    mut predicate: F,
    label: &str,
) -> Result<CaptureNotification, String>
where
    F: FnMut(&CaptureNotification) -> bool,
{
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let Some(item) = notify_rx.recv().await else {
                return Err(format!(
                    "notification channel closed while waiting for {label}"
                ));
            };
            if predicate(&item) {
                return Ok(item);
            }
        }
    })
    .await
    .map_err(|_| format!("timed out waiting for notification: {label}"))?
}

async fn wait_for_frame(
    notify_rx: &mut mpsc::UnboundedReceiver<CaptureNotification>,
    expected_idx: u64,
    expected_binary: bool,
) -> Result<(), String> {
    recv_until(
        notify_rx,
        |n| {
            matches!(
                n,
                CaptureNotification::FrameCaptured {
                    frame_index,
                    is_binary,
                    ..
                } if *frame_index == expected_idx && *is_binary == expected_binary
            )
        },
        &format!("Frame #{expected_idx}"),
    )
    .await?;
    Ok(())
}

async fn accept_ws(
    listener: &TcpListener,
    clock: &FakeClock,
    notify_rx: &mut mpsc::UnboundedReceiver<CaptureNotification>,
    label: &str,
) -> Result<WebSocketStream<TcpStream>, Box<dyn Error>> {
    clock.advance(Duration::from_millis(100));
    let (tcp, _) = listener.accept().await?;
    let ws = tokio_tungstenite::accept_async(tcp).await?;
    recv_until(
        notify_rx,
        |n| matches!(n, CaptureNotification::Connected { .. }),
        label,
    )
    .await?;
    Ok(ws)
}

async fn send_text_and_wait(
    ws: &mut WebSocketStream<TcpStream>,
    clock: &FakeClock,
    notify_rx: &mut mpsc::UnboundedReceiver<CaptureNotification>,
    text: &str,
    frame_idx: u64,
) -> Result<(), Box<dyn Error>> {
    clock.advance(Duration::from_millis(100));
    ws.send(Message::text(text.to_owned())).await?;
    wait_for_frame(notify_rx, frame_idx, false).await?;
    Ok(())
}

async fn drive_first_connection(
    listener: &TcpListener,
    clock: &FakeClock,
    notify_rx: &mut mpsc::UnboundedReceiver<CaptureNotification>,
) -> Result<(), Box<dyn Error>> {
    let mut ws1 = accept_ws(listener, clock, notify_rx, "Connected #1").await?;
    send_text_and_wait(
        &mut ws1,
        clock,
        notify_rx,
        r#"{"racestatus":{"raceAction":"start"}}"#,
        1,
    )
    .await?;
    send_text_and_wait(&mut ws1, clock, notify_rx, "PING_RAW", 2).await?;

    clock.advance(Duration::from_millis(100));
    ws1.send(Message::binary(vec![0x01, 0x02, 0xFF])).await?;
    wait_for_frame(notify_rx, 3, true).await?;

    clock.advance(Duration::from_millis(100));
    drop(ws1);
    recv_until(
        notify_rx,
        |n| matches!(n, CaptureNotification::Disconnected { .. }),
        "Disconnected #1",
    )
    .await?;
    Ok(())
}

async fn drive_second_connection_and_marker(
    listener: &TcpListener,
    clock: &FakeClock,
    marker_tx: &mpsc::Sender<String>,
    notify_rx: &mut mpsc::UnboundedReceiver<CaptureNotification>,
) -> Result<(), Box<dyn Error>> {
    let mut ws2 = accept_ws(listener, clock, notify_rx, "Connected #2").await?;
    send_text_and_wait(&mut ws2, clock, notify_rx, r#"{"pilot":"Ässä"}"#, 4).await?;

    clock.advance(Duration::from_millis(100));
    marker_tx.send("mid-session marker".to_owned()).await?;
    recv_until(
        notify_rx,
        |n| matches!(n, CaptureNotification::MarkerRecorded { marker_index: 2, note, .. } if note == "mid-session marker"),
        "Marker #2",
    )
    .await?;
    Ok(())
}

fn read_all_records(output_path: &Path) -> Result<Vec<CaptureRecord>, Box<dyn Error>> {
    CaptureReader::open_file(output_path)?
        .map(|item| match item? {
            CaptureReadItem::Record(rec) => Ok(rec),
            CaptureReadItem::TruncatedTrailingLine { line, .. } => {
                Err(format!("unexpected truncated trailing line at {line}").into())
            }
        })
        .collect()
}

fn expected_first_conn_records(addr: std::net::SocketAddr) -> Vec<(u64, u64, CaptureEvent)> {
    let remote = addr.to_string();
    let target_url = format!("ws://{addr}/");
    vec![
        (
            0,
            0,
            CaptureEvent::SessionStarted {
                target_url,
                cli_version: "0.1.0".into(),
            },
        ),
        (
            1,
            0,
            CaptureEvent::Marker {
                note: "initial note".into(),
            },
        ),
        (
            2,
            100_000,
            CaptureEvent::Connected {
                remote_addr: remote,
            },
        ),
        (
            3,
            200_000,
            CaptureEvent::WsText {
                raw: r#"{"racestatus":{"raceAction":"start"}}"#.into(),
            },
        ),
        (
            4,
            300_000,
            CaptureEvent::WsText {
                raw: "PING_RAW".into(),
            },
        ),
        (5, 400_000, CaptureEvent::from_bytes(&[0x01, 0x02, 0xFF])),
    ]
}

fn expected_second_conn_records(addr: std::net::SocketAddr) -> Vec<(u64, u64, CaptureEvent)> {
    let remote = addr.to_string();
    vec![
        (
            6,
            500_000,
            CaptureEvent::Disconnected {
                reason: "WebSocket protocol error: Connection reset without closing handshake"
                    .into(),
            },
        ),
        (
            7,
            600_000,
            CaptureEvent::Connected {
                remote_addr: remote,
            },
        ),
        (
            8,
            700_000,
            CaptureEvent::WsText {
                raw: r#"{"pilot":"Ässä"}"#.into(),
            },
        ),
        (
            9,
            800_000,
            CaptureEvent::Marker {
                note: "mid-session marker".into(),
            },
        ),
        (10, 900_000, CaptureEvent::SessionEnded { total_frames: 4 }),
    ]
}

fn expected_records(addr: std::net::SocketAddr) -> Vec<(u64, u64, CaptureEvent)> {
    let mut all = expected_first_conn_records(addr);
    all.extend(expected_second_conn_records(addr));
    all
}

#[test]
fn truncate_preview_respects_utf8_char_boundaries() {
    assert_eq!(truncate_preview("hello", 10), "hello");
    assert_eq!(truncate_preview("hello", 5), "hello");
    assert_eq!(truncate_preview("hello world", 8), "hello...");
    assert_eq!(truncate_preview("Ässä_12345", 7), "Ässä...");
    assert_eq!(truncate_preview("Ässä", 3), "Äss");
    assert_eq!(truncate_preview("Ässä", 0), "");
}

struct TestHarness {
    handle:
        tokio::task::JoinHandle<Result<vd_protocol::CaptureSummary, vd_protocol::ProtocolError>>,
    marker_tx: mpsc::Sender<String>,
    shutdown_tx: watch::Sender<bool>,
    notify_rx: mpsc::UnboundedReceiver<CaptureNotification>,
}

fn spawn_test_session(
    addr: std::net::SocketAddr,
    output_path: &Path,
    clock: &Arc<FakeClock>,
) -> Result<TestHarness, Box<dyn Error>> {
    let (marker_tx, marker_rx) = mpsc::channel(16);
    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let (notify_tx, notify_rx) = mpsc::unbounded_channel();
    let config = CaptureConfig {
        target_url: url::Url::parse(&format!("ws://{addr}"))?,
        output_path: output_path.to_path_buf(),
        retry_interval: Duration::from_millis(20),
        keepalive_interval: None,
        initial_note: Some("initial note".to_owned()),
        cli_version: "0.1.0".to_owned(),
        rate_config: RateMonitorConfig::default(),
    };
    let handle = tokio::spawn(run_capture_session(
        config,
        SharedClock(Arc::clone(clock)),
        marker_rx,
        shutdown_rx,
        notify_tx,
    ));
    Ok(TestHarness {
        handle,
        marker_tx,
        shutdown_tx,
        notify_rx,
    })
}

async fn await_session_startup(
    notify_rx: &mut mpsc::UnboundedReceiver<CaptureNotification>,
) -> Result<(), String> {
    recv_until(
        notify_rx,
        |n| matches!(n, CaptureNotification::SessionStarted { .. }),
        "SessionStarted",
    )
    .await?;
    recv_until(
        notify_rx,
        |n| {
            matches!(
                n,
                CaptureNotification::MarkerRecorded {
                    marker_index: 1,
                    ..
                }
            )
        },
        "Marker #1",
    )
    .await?;
    Ok(())
}

#[tokio::test]
async fn capture_session_records_initial_marker_reconnects_live_marker_and_shuts_down() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let temp = tempfile::tempdir().unwrap();
    let output_path = temp.path().join("captures/integration.jsonl");
    let clock = Arc::new(FakeClock::new(UnixMicros::from_micros(1_000_000)));
    let mut h = spawn_test_session(addr, &output_path, &clock).unwrap();

    await_session_startup(&mut h.notify_rx).await.unwrap();
    drive_first_connection(&listener, &clock, &mut h.notify_rx)
        .await
        .unwrap();
    drive_second_connection_and_marker(&listener, &clock, &h.marker_tx, &mut h.notify_rx)
        .await
        .unwrap();

    clock.advance(Duration::from_millis(100));
    h.shutdown_tx.send(true).unwrap();

    let summary = tokio::time::timeout(Duration::from_secs(5), h.handle)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(summary.total_elapsed, ElapsedMicros::from_micros(900_000));
    assert_eq!(summary.total_frames, 4);
    assert_eq!(summary.total_markers, 2);
    assert_eq!(summary.connect_count, 2);
    assert_eq!(summary.disconnect_count, 1);

    let actual: Vec<_> = read_all_records(&output_path)
        .unwrap()
        .into_iter()
        .map(|r| (r.seq, r.elapsed_us.as_micros(), r.event))
        .collect();
    assert_eq!(actual, expected_records(addr));
}

#[tokio::test]
async fn capture_session_with_tap_forwards_records_matching_jsonl() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let temp = tempfile::tempdir().unwrap();
    let output_path = temp.path().join("captures/tapped.jsonl");
    let clock = Arc::new(FakeClock::new(UnixMicros::from_micros(1_000_000)));
    let (marker_tx, marker_rx) = mpsc::channel(16);
    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let (notify_tx, mut notify_rx) = mpsc::unbounded_channel();
    let (tap_tx, mut tap_rx) = mpsc::unbounded_channel();

    let config = CaptureConfig {
        target_url: url::Url::parse(&format!("ws://{addr}")).unwrap(),
        output_path: output_path.clone(),
        retry_interval: Duration::from_millis(20),
        keepalive_interval: None,
        initial_note: Some("initial note".to_owned()),
        cli_version: "0.1.0".to_owned(),
        rate_config: RateMonitorConfig::default(),
    };
    let handle = tokio::spawn(run_capture_session_with_tap(
        config,
        SharedClock(Arc::clone(&clock)),
        marker_rx,
        shutdown_rx,
        notify_tx,
        Some(tap_tx),
    ));

    await_session_startup(&mut notify_rx).await.unwrap();
    drive_first_connection(&listener, &clock, &mut notify_rx)
        .await
        .unwrap();
    drive_second_connection_and_marker(&listener, &clock, &marker_tx, &mut notify_rx)
        .await
        .unwrap();

    clock.advance(Duration::from_millis(100));
    shutdown_tx.send(true).unwrap();

    let summary = tokio::time::timeout(Duration::from_secs(5), handle)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(summary.total_frames, 4);

    let mut tapped = Vec::new();
    while let Ok(record) = tap_rx.try_recv() {
        tapped.push(record);
    }
    let disk_records = read_all_records(&output_path).unwrap();
    assert_eq!(tapped, disk_records);
}

fn spawn_keepalive_session(
    addr: std::net::SocketAddr,
    output_path: &Path,
    keepalive_interval: Option<Duration>,
    clock: &Arc<FakeClock>,
) -> Result<TestHarness, Box<dyn Error>> {
    let (marker_tx, marker_rx) = mpsc::channel(16);
    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let (notify_tx, notify_rx) = mpsc::unbounded_channel();
    let config = CaptureConfig {
        target_url: url::Url::parse(&format!("ws://{addr}"))?,
        output_path: output_path.to_path_buf(),
        retry_interval: Duration::from_millis(20),
        keepalive_interval,
        initial_note: None,
        cli_version: "0.1.0".to_owned(),
        rate_config: RateMonitorConfig::default(),
    };
    let handle = tokio::spawn(run_capture_session(
        config,
        SharedClock(Arc::clone(clock)),
        marker_rx,
        shutdown_rx,
        notify_tx,
    ));
    Ok(TestHarness {
        handle,
        marker_tx,
        shutdown_tx,
        notify_rx,
    })
}

async fn recv_next_text_ping(
    ws: &mut WebSocketStream<TcpStream>,
) -> Result<String, Box<dyn Error>> {
    let frame = tokio::time::timeout(Duration::from_secs(2), ws.next())
        .await?
        .ok_or("stream ended before keep-alive")??;
    match frame {
        Message::Text(text) => Ok(text.to_string()),
        other => Err(format!("expected text keep-alive frame, got {other:?}").into()),
    }
}

#[test]
fn keepalive_helpers_normalize_zero_and_build_ping_command() {
    assert_eq!(DEFAULT_KEEPALIVE_INTERVAL, Duration::from_secs(5));
    assert_eq!(VELOCIDRONE_PING_COMMAND, r#"{"command":"ping"}"#);
    assert_eq!(build_keepalive_message(), r#"{"command":"ping"}"#);
    assert_eq!(effective_keepalive_interval(None), None);
    assert_eq!(effective_keepalive_interval(Some(Duration::ZERO)), None);
    assert_eq!(
        effective_keepalive_interval(Some(Duration::from_secs(5))),
        Some(Duration::from_secs(5))
    );
}

#[tokio::test]
async fn capture_session_sends_periodic_keepalive_without_recording_to_jsonl() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let temp = tempfile::tempdir().unwrap();
    let output_path = temp.path().join("captures/keepalive.jsonl");
    let clock = Arc::new(FakeClock::new(UnixMicros::from_micros(1_000_000)));
    let mut h =
        spawn_keepalive_session(addr, &output_path, Some(Duration::from_millis(30)), &clock)
            .unwrap();

    let mut ws = accept_ws(&listener, &clock, &mut h.notify_rx, "Connected #1")
        .await
        .unwrap();
    let ping1 = recv_next_text_ping(&mut ws).await.unwrap();
    let ping2 = recv_next_text_ping(&mut ws).await.unwrap();
    assert_eq!(ping1, VELOCIDRONE_PING_COMMAND);
    assert_eq!(ping2, VELOCIDRONE_PING_COMMAND);

    h.shutdown_tx.send(true).unwrap();
    let summary = tokio::time::timeout(Duration::from_secs(5), h.handle)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(summary.total_frames, 0);

    let records = read_all_records(&output_path).unwrap();
    assert!(records.iter().all(|r| !matches!(
        r.event,
        CaptureEvent::WsText { .. } | CaptureEvent::WsBinary { .. }
    )));
}

#[tokio::test]
async fn capture_session_disables_keepalive_for_none_and_zero() {
    for setting in [None, Some(Duration::ZERO)] {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let temp = tempfile::tempdir().unwrap();
        let output_path = temp.path().join("captures/no_keepalive.jsonl");
        let clock = Arc::new(FakeClock::new(UnixMicros::from_micros(1_000_000)));
        let mut h = spawn_keepalive_session(addr, &output_path, setting, &clock).unwrap();

        let mut ws = accept_ws(&listener, &clock, &mut h.notify_rx, "Connected #1")
            .await
            .unwrap();
        let maybe_frame = tokio::time::timeout(Duration::from_millis(80), ws.next()).await;
        assert!(
            maybe_frame.is_err(),
            "expected no frames when keep-alive is disabled ({setting:?}), got {maybe_frame:?}"
        );

        h.shutdown_tx.send(true).unwrap();
        let _ = tokio::time::timeout(Duration::from_secs(5), h.handle)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
    }
}

#[tokio::test]
async fn capture_session_recovers_keepalive_after_peer_disconnect_and_reconnect() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let temp = tempfile::tempdir().unwrap();
    let output_path = temp.path().join("captures/keepalive_reconnect.jsonl");
    let clock = Arc::new(FakeClock::new(UnixMicros::from_micros(1_000_000)));
    let mut h =
        spawn_keepalive_session(addr, &output_path, Some(Duration::from_millis(30)), &clock)
            .unwrap();

    let mut ws1 = accept_ws(&listener, &clock, &mut h.notify_rx, "Connected #1")
        .await
        .unwrap();
    assert_eq!(
        recv_next_text_ping(&mut ws1).await.unwrap(),
        VELOCIDRONE_PING_COMMAND
    );
    drop(ws1);

    recv_until(
        &mut h.notify_rx,
        |n| matches!(n, CaptureNotification::Disconnected { .. }),
        "Disconnected #1",
    )
    .await
    .unwrap();

    let mut ws2 = accept_ws(&listener, &clock, &mut h.notify_rx, "Connected #2")
        .await
        .unwrap();
    assert_eq!(
        recv_next_text_ping(&mut ws2).await.unwrap(),
        VELOCIDRONE_PING_COMMAND
    );

    h.shutdown_tx.send(true).unwrap();
    let summary = tokio::time::timeout(Duration::from_secs(5), h.handle)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(summary.connect_count, 2);
    assert_eq!(summary.disconnect_count, 1);
}
