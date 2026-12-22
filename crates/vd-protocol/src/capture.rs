//! Auto-reconnecting `WebSocket` capture session with immediate `.jsonl` persistence.

use std::path::PathBuf;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use tokio::fs::File;
use tokio::io::BufWriter;
use tokio::net::TcpStream;
use tokio::sync::{mpsc, watch};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::protocol::CloseFrame;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async};
use url::Url;
use vd_types::time::{Clock, ElapsedMicros, UnixMicros};

use crate::envelope::{CaptureEvent, CaptureRecord};
use crate::error::ProtocolError;
use crate::rate_monitor::{RateMonitorConfig, RateWindow, evaluate_frame_rate};
use crate::storage::CaptureWriter;

const DEFAULT_PREVIEW_CHARS: usize = 120;
const CLOSE_FRAME_TIMEOUT: Duration = Duration::from_millis(250);

/// Default interval between outgoing Velocidrone keep-alive pings (`5s`).
pub const DEFAULT_KEEPALIVE_INTERVAL: Duration = Duration::from_secs(5);

/// JSON text payload sent periodically to prevent Velocidrone's 80s idle-client reset.
pub const VELOCIDRONE_PING_COMMAND: &str = r#"{"command":"ping"}"#;

/// Normalizes an optional keep-alive interval, treating `Duration::ZERO` as disabled.
pub fn effective_keepalive_interval(interval: Option<Duration>) -> Option<Duration> {
    interval.filter(|duration| !duration.is_zero())
}

/// Returns the JSON text command payload sent for Velocidrone keep-alive pings.
pub fn build_keepalive_message() -> String {
    VELOCIDRONE_PING_COMMAND.to_owned()
}

type WsStream = WebSocketStream<MaybeTlsStream<TcpStream>>;
type WsNextItem = Option<Result<Message, tokio_tungstenite::tungstenite::Error>>;

/// Configuration for [`run_capture_session`].
#[derive(Debug, Clone)]
pub struct CaptureConfig {
    /// Resolved `ws://` or `wss://` endpoint URL to connect to.
    pub target_url: Url,
    /// Destination `.jsonl` file path for persisted capture records.
    pub output_path: PathBuf,
    /// Delay before attempting to reconnect after a connection error or drop.
    pub retry_interval: Duration,
    /// Interval between outgoing keep-alive pings; `None` or `Duration::ZERO` disables them.
    pub keepalive_interval: Option<Duration>,
    /// Optional initial annotation written immediately after `session_started`.
    pub initial_note: Option<String>,
    /// CLI version string recorded in `session_started`.
    pub cli_version: String,
    /// High-frequency frame rate warning thresholds (e.g. accidental IMU telemetry).
    pub rate_config: RateMonitorConfig,
}

/// Final statistics returned when a capture session ends cleanly.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaptureSummary {
    /// Destination `.jsonl` file path written by this session.
    pub output_path: PathBuf,
    /// Wall-clock timestamp recorded at session initialization.
    pub session_start: UnixMicros,
    /// Total elapsed duration between `session_started` and `session_ended`.
    pub total_elapsed: ElapsedMicros,
    /// Total `WebSocket` frames (`ws_text` + `ws_binary`) captured across all connections.
    pub total_frames: u64,
    /// Total operator markers recorded during the session.
    pub total_markers: u64,
    /// Number of successful `WebSocket` handshakes completed.
    pub connect_count: u64,
    /// Number of peer-initiated disconnections or transport errors observed.
    pub disconnect_count: u64,
}

/// Real-time status notifications emitted by [`run_capture_session`] for terminal UIs.
#[derive(Debug, Clone, PartialEq)]
pub enum CaptureNotification {
    /// Capture file initialized and `session_started` written.
    SessionStarted {
        /// Target `WebSocket` URL being captured.
        target_url: String,
        /// Destination `.jsonl` file path.
        output_path: PathBuf,
    },
    /// Dialing the target `WebSocket` endpoint.
    Connecting {
        /// Target `WebSocket` URL being dialed.
        target_url: String,
        /// 1-based connection attempt counter across the session.
        attempt: u32,
    },
    /// `WebSocket` handshake succeeded.
    Connected {
        /// Resolved peer address or endpoint identifier.
        remote_addr: String,
    },
    /// Connection attempt failed prior to handshake completion.
    ConnectFailed {
        /// Target `WebSocket` URL that failed to connect.
        target_url: String,
        /// 1-based connection attempt counter across the session.
        attempt: u32,
        /// Consecutive failed attempts since the last successful connection.
        consecutive_failures: u32,
        /// Human-readable failure reason.
        reason: String,
    },
    /// `WebSocket` text or binary frame persisted to disk.
    FrameCaptured {
        /// 1-based captured frame counter across the session.
        frame_index: u64,
        /// Elapsed duration since `session_start`.
        elapsed: ElapsedMicros,
        /// Payload length in bytes.
        byte_len: usize,
        /// `true` for binary frames, `false` for UTF-8 text frames.
        is_binary: bool,
        /// Concise preview string truncated safely on character boundaries.
        preview: String,
    },
    /// Operator annotation persisted to disk.
    MarkerRecorded {
        /// 1-based marker counter across the session.
        marker_index: u64,
        /// Elapsed duration since `session_start`.
        elapsed: ElapsedMicros,
        /// Recorded marker note text.
        note: String,
    },
    /// Sustained frame rate exceeded [`RateMonitorConfig::threshold_hz`].
    HighFrameRateWarning {
        /// Measured rolling-window frame rate in hertz.
        measured_hz: f64,
    },
    /// Active `WebSocket` connection dropped or closed by peer.
    Disconnected {
        /// Human-readable disconnect reason.
        reason: String,
    },
    /// Capture session terminated cleanly and synced to disk.
    SessionEnded {
        /// Final session summary.
        summary: CaptureSummary,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum SocketOutcome {
    PeerDisconnected(String),
    ShutdownRequested,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ReconnectStep {
    Retry,
    ShutdownRequested,
}

struct SessionState<C: Clock> {
    writer: CaptureWriter<BufWriter<File>, C>,
    notify_tx: mpsc::UnboundedSender<CaptureNotification>,
    frame_tap: Option<mpsc::UnboundedSender<CaptureRecord>>,
    rate_config: RateMonitorConfig,
    rate_window: RateWindow,
    keepalive_interval: Option<Duration>,
    total_frames: u64,
    total_markers: u64,
    connect_count: u64,
    disconnect_count: u64,
    attempt: u32,
    consecutive_failures: u32,
    shutdown_requested: bool,
}

impl<C: Clock> SessionState<C> {
    fn notify(&self, event: CaptureNotification) {
        let _ = self.notify_tx.send(event);
    }

    async fn write_and_tap(&mut self, event: CaptureEvent) -> Result<CaptureRecord, ProtocolError> {
        let record = self.writer.write_event(event).await?;
        if let Some(tap) = &self.frame_tap {
            let _ = tap.send(record.clone());
        }
        Ok(record)
    }

    async fn record_marker(&mut self, note: String) -> Result<(), ProtocolError> {
        let record = self
            .write_and_tap(CaptureEvent::Marker { note: note.clone() })
            .await?;
        self.total_markers = self.total_markers.saturating_add(1);
        self.notify(CaptureNotification::MarkerRecorded {
            marker_index: self.total_markers,
            elapsed: record.elapsed_us,
            note,
        });
        Ok(())
    }

    async fn record_text_frame(&mut self, raw: &str) -> Result<(), ProtocolError> {
        let record = self
            .write_and_tap(CaptureEvent::WsText {
                raw: raw.to_owned(),
            })
            .await?;
        self.finish_frame_capture(
            record.ts_unix_us,
            record.elapsed_us,
            raw.len(),
            false,
            truncate_preview(raw, DEFAULT_PREVIEW_CHARS),
        );
        Ok(())
    }

    async fn record_binary_frame(&mut self, bytes: &[u8]) -> Result<(), ProtocolError> {
        let record = self.write_and_tap(CaptureEvent::from_bytes(bytes)).await?;
        let preview = match std::str::from_utf8(bytes) {
            Ok(text) => truncate_preview(text, DEFAULT_PREVIEW_CHARS),
            Err(_) => format!("<binary {} bytes>", bytes.len()),
        };
        self.finish_frame_capture(
            record.ts_unix_us,
            record.elapsed_us,
            bytes.len(),
            true,
            preview,
        );
        Ok(())
    }

    fn finish_frame_capture(
        &mut self,
        ts: UnixMicros,
        elapsed: ElapsedMicros,
        byte_len: usize,
        is_binary: bool,
        preview: String,
    ) {
        self.total_frames = self.total_frames.saturating_add(1);
        self.notify(CaptureNotification::FrameCaptured {
            frame_index: self.total_frames,
            elapsed,
            byte_len,
            is_binary,
            preview,
        });
        let (next_window, warning) = evaluate_frame_rate(&self.rate_window, self.rate_config, ts);
        self.rate_window = next_window;
        if let Some(measured_hz) = warning {
            self.notify(CaptureNotification::HighFrameRateWarning { measured_hz });
        }
    }

    async fn handle_ws_message(
        &mut self,
        msg: Message,
    ) -> Result<Option<SocketOutcome>, ProtocolError> {
        match msg {
            Message::Text(text) => {
                self.record_text_frame(text.as_str()).await?;
                Ok(None)
            }
            Message::Binary(bytes) => {
                self.record_binary_frame(&bytes).await?;
                Ok(None)
            }
            Message::Close(frame) => Ok(Some(SocketOutcome::PeerDisconnected(
                format_close_reason(frame.as_ref()),
            ))),
            Message::Ping(_) | Message::Pong(_) | Message::Frame(_) => Ok(None),
        }
    }

    async fn record_disconnect_and_wait(
        &mut self,
        reason: String,
        retry_interval: Duration,
        marker_rx: &mut Option<mpsc::Receiver<String>>,
        shutdown_rx: &mut watch::Receiver<bool>,
    ) -> Result<(), ProtocolError> {
        self.disconnect_count = self.disconnect_count.saturating_add(1);
        self.write_and_tap(CaptureEvent::Disconnected {
            reason: reason.clone(),
        })
        .await?;
        self.notify(CaptureNotification::Disconnected { reason });
        let step = wait_before_reconnect(self, retry_interval, marker_rx, shutdown_rx).await?;
        if step == ReconnectStep::ShutdownRequested {
            self.shutdown_requested = true;
        }
        Ok(())
    }
}

/// Truncates `raw` to at most `max_chars` Unicode scalar values on UTF-8 boundaries.
pub fn truncate_preview(raw: &str, max_chars: usize) -> String {
    if raw.chars().count() <= max_chars {
        return raw.to_owned();
    }
    if max_chars <= 3 {
        return raw.chars().take(max_chars).collect();
    }
    let mut out: String = raw.chars().take(max_chars - 3).collect();
    out.push_str("...");
    out
}

/// Runs an auto-reconnecting `WebSocket` capture session until `shutdown_rx` signals `true`.
pub async fn run_capture_session<C: Clock>(
    config: CaptureConfig,
    clock: C,
    marker_rx: mpsc::Receiver<String>,
    shutdown_rx: watch::Receiver<bool>,
    notify_tx: mpsc::UnboundedSender<CaptureNotification>,
) -> Result<CaptureSummary, ProtocolError> {
    run_capture_session_with_tap(config, clock, marker_rx, shutdown_rx, notify_tx, None).await
}

/// Runs an auto-reconnecting `WebSocket` capture session while optionally tapping every
/// persisted [`CaptureRecord`] into `frame_tap` after writing to disk.
pub async fn run_capture_session_with_tap<C: Clock>(
    config: CaptureConfig,
    clock: C,
    marker_rx: mpsc::Receiver<String>,
    mut shutdown_rx: watch::Receiver<bool>,
    notify_tx: mpsc::UnboundedSender<CaptureNotification>,
    frame_tap: Option<mpsc::UnboundedSender<CaptureRecord>>,
) -> Result<CaptureSummary, ProtocolError> {
    let mut state = init_session_state(&config, clock, notify_tx, frame_tap).await?;
    let mut marker_opt = Some(marker_rx);
    if *shutdown_rx.borrow_and_update() {
        state.shutdown_requested = true;
    }

    while !state.shutdown_requested {
        run_connection_attempt(
            &config.target_url,
            config.retry_interval,
            &mut state,
            &mut marker_opt,
            &mut shutdown_rx,
        )
        .await?;
    }

    finalize_session(config.output_path, state).await
}

async fn init_session_state<C: Clock>(
    config: &CaptureConfig,
    clock: C,
    notify_tx: mpsc::UnboundedSender<CaptureNotification>,
    frame_tap: Option<mpsc::UnboundedSender<CaptureRecord>>,
) -> Result<SessionState<C>, ProtocolError> {
    let writer = CaptureWriter::create_file(&config.output_path, clock).await?;
    let mut state = SessionState {
        writer,
        notify_tx,
        frame_tap,
        rate_config: config.rate_config,
        rate_window: RateWindow::default(),
        keepalive_interval: effective_keepalive_interval(config.keepalive_interval),
        total_frames: 0,
        total_markers: 0,
        connect_count: 0,
        disconnect_count: 0,
        attempt: 0,
        consecutive_failures: 0,
        shutdown_requested: false,
    };

    let target_url = config.target_url.to_string();
    state
        .write_and_tap(CaptureEvent::SessionStarted {
            target_url: target_url.clone(),
            cli_version: config.cli_version.clone(),
        })
        .await?;
    state.notify(CaptureNotification::SessionStarted {
        target_url,
        output_path: config.output_path.clone(),
    });

    if let Some(note) = config.initial_note.as_ref().filter(|n| !n.is_empty()) {
        state.record_marker(note.clone()).await?;
    }

    Ok(state)
}

async fn finalize_session<C: Clock>(
    output_path: PathBuf,
    mut state: SessionState<C>,
) -> Result<CaptureSummary, ProtocolError> {
    let end_record = state
        .write_and_tap(CaptureEvent::SessionEnded {
            total_frames: state.total_frames,
        })
        .await?;
    state.writer.sync_file().await?;

    let summary = CaptureSummary {
        output_path,
        session_start: state.writer.session_start(),
        total_elapsed: end_record.elapsed_us,
        total_frames: state.total_frames,
        total_markers: state.total_markers,
        connect_count: state.connect_count,
        disconnect_count: state.disconnect_count,
    };
    state.notify(CaptureNotification::SessionEnded {
        summary: summary.clone(),
    });
    Ok(summary)
}

async fn run_connection_attempt<C: Clock>(
    target_url: &Url,
    retry_interval: Duration,
    state: &mut SessionState<C>,
    marker_rx: &mut Option<mpsc::Receiver<String>>,
    shutdown_rx: &mut watch::Receiver<bool>,
) -> Result<(), ProtocolError> {
    state.attempt = state.attempt.saturating_add(1);
    let url_str = target_url.to_string();
    state.notify(CaptureNotification::Connecting {
        target_url: url_str.clone(),
        attempt: state.attempt,
    });

    match dial_with_shutdown(target_url, shutdown_rx).await {
        DialOutcome::Connected(ws_stream) => {
            handle_connected_socket(
                ws_stream,
                target_url,
                retry_interval,
                state,
                marker_rx,
                shutdown_rx,
            )
            .await
        }
        DialOutcome::Failed(reason) => {
            handle_connect_failure(
                url_str,
                reason,
                retry_interval,
                state,
                marker_rx,
                shutdown_rx,
            )
            .await
        }
        DialOutcome::ShutdownRequested => {
            state.shutdown_requested = true;
            Ok(())
        }
    }
}

enum DialOutcome {
    Connected(Box<WsStream>),
    Failed(String),
    ShutdownRequested,
}

async fn dial_with_shutdown(
    target_url: &Url,
    shutdown_rx: &mut watch::Receiver<bool>,
) -> DialOutcome {
    tokio::select! {
        res = connect_async(target_url.as_str()) => match res {
            Ok((stream, _response)) => DialOutcome::Connected(Box::new(stream)),
            Err(err) => DialOutcome::Failed(format_connect_error(&err)),
        },
        () = wait_for_shutdown(shutdown_rx) => DialOutcome::ShutdownRequested,
    }
}

fn format_connect_error(err: &tokio_tungstenite::tungstenite::Error) -> String {
    let tokio_tungstenite::tungstenite::Error::Http(resp) = err else {
        return err.to_string();
    };
    let status = resp.status();
    let body = resp
        .body()
        .as_deref()
        .and_then(|bytes| std::str::from_utf8(bytes).ok())
        .map(str::trim)
        .filter(|text| !text.is_empty());
    match body {
        Some(text) => format!("HTTP error: {status} ({text})"),
        None => format!("HTTP error: {status}"),
    }
}

async fn handle_connected_socket<C: Clock>(
    mut ws_stream: Box<WsStream>,
    target_url: &Url,
    retry_interval: Duration,
    state: &mut SessionState<C>,
    marker_rx: &mut Option<mpsc::Receiver<String>>,
    shutdown_rx: &mut watch::Receiver<bool>,
) -> Result<(), ProtocolError> {
    state.consecutive_failures = 0;
    state.connect_count = state.connect_count.saturating_add(1);

    let remote_addr = format_remote_addr(&ws_stream, target_url);
    state
        .write_and_tap(CaptureEvent::Connected {
            remote_addr: remote_addr.clone(),
        })
        .await?;
    state.notify(CaptureNotification::Connected { remote_addr });

    match drive_active_socket(&mut ws_stream, state, marker_rx, shutdown_rx).await? {
        SocketOutcome::PeerDisconnected(reason) => {
            state
                .record_disconnect_and_wait(reason, retry_interval, marker_rx, shutdown_rx)
                .await
        }
        SocketOutcome::ShutdownRequested => {
            state.shutdown_requested = true;
            Ok(())
        }
    }
}

async fn handle_connect_failure<C: Clock>(
    target_url: String,
    reason: String,
    retry_interval: Duration,
    state: &mut SessionState<C>,
    marker_rx: &mut Option<mpsc::Receiver<String>>,
    shutdown_rx: &mut watch::Receiver<bool>,
) -> Result<(), ProtocolError> {
    state.consecutive_failures = state.consecutive_failures.saturating_add(1);
    state.notify(CaptureNotification::ConnectFailed {
        target_url,
        attempt: state.attempt,
        consecutive_failures: state.consecutive_failures,
        reason,
    });
    let step = wait_before_reconnect(state, retry_interval, marker_rx, shutdown_rx).await?;
    if step == ReconnectStep::ShutdownRequested {
        state.shutdown_requested = true;
    }
    Ok(())
}

async fn drive_active_socket<C: Clock>(
    ws_stream: &mut WsStream,
    state: &mut SessionState<C>,
    marker_rx: &mut Option<mpsc::Receiver<String>>,
    shutdown_rx: &mut watch::Receiver<bool>,
) -> Result<SocketOutcome, ProtocolError> {
    let mut keepalive = build_keepalive_interval(state.keepalive_interval);
    let mut outcome = None;
    while outcome.is_none() {
        outcome =
            step_active_socket(ws_stream, state, marker_rx, shutdown_rx, &mut keepalive).await?;
    }
    Ok(outcome.unwrap_or(SocketOutcome::ShutdownRequested))
}

enum SocketEvent {
    Incoming(WsNextItem),
    KeepaliveTick,
}

async fn step_active_socket<C: Clock>(
    ws_stream: &mut WsStream,
    state: &mut SessionState<C>,
    marker_rx: &mut Option<mpsc::Receiver<String>>,
    shutdown_rx: &mut watch::Receiver<bool>,
    keepalive: &mut Option<tokio::time::Interval>,
) -> Result<Option<SocketOutcome>, ProtocolError> {
    tokio::select! {
        event = next_socket_event(ws_stream, keepalive) => handle_socket_event(ws_stream, state, event).await,
        note = recv_marker_opt(marker_rx) => record_socket_marker(state, note).await,
        () = wait_for_shutdown(shutdown_rx) => shutdown_socket(ws_stream).await,
    }
}

async fn next_socket_event(
    ws_stream: &mut WsStream,
    keepalive: &mut Option<tokio::time::Interval>,
) -> SocketEvent {
    tokio::select! {
        next_msg = ws_stream.next() => SocketEvent::Incoming(next_msg),
        () = tick_keepalive_opt(keepalive) => SocketEvent::KeepaliveTick,
    }
}

async fn handle_socket_event<C: Clock>(
    ws_stream: &mut WsStream,
    state: &mut SessionState<C>,
    event: SocketEvent,
) -> Result<Option<SocketOutcome>, ProtocolError> {
    match event {
        SocketEvent::Incoming(next_msg) => handle_ws_next(state, next_msg).await,
        SocketEvent::KeepaliveTick => send_keepalive(ws_stream).await,
    }
}

async fn record_socket_marker<C: Clock>(
    state: &mut SessionState<C>,
    note: String,
) -> Result<Option<SocketOutcome>, ProtocolError> {
    state.record_marker(note).await?;
    Ok(None)
}

async fn shutdown_socket(ws_stream: &mut WsStream) -> Result<Option<SocketOutcome>, ProtocolError> {
    close_politely(ws_stream).await;
    Ok(Some(SocketOutcome::ShutdownRequested))
}

fn build_keepalive_interval(interval: Option<Duration>) -> Option<tokio::time::Interval> {
    let period = effective_keepalive_interval(interval)?;
    let mut timer = tokio::time::interval(period);
    timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    timer.reset();
    Some(timer)
}

async fn tick_keepalive_opt(keepalive: &mut Option<tokio::time::Interval>) {
    let Some(timer) = keepalive.as_mut() else {
        return std::future::pending().await;
    };
    let _ = timer.tick().await;
}

async fn send_keepalive(ws_stream: &mut WsStream) -> Result<Option<SocketOutcome>, ProtocolError> {
    let msg = Message::Text(build_keepalive_message().into());
    match ws_stream.send(msg).await {
        Ok(()) => Ok(None),
        Err(err) => Ok(Some(SocketOutcome::PeerDisconnected(err.to_string()))),
    }
}

async fn handle_ws_next<C: Clock>(
    state: &mut SessionState<C>,
    next_msg: WsNextItem,
) -> Result<Option<SocketOutcome>, ProtocolError> {
    match next_msg {
        Some(Ok(msg)) => state.handle_ws_message(msg).await,
        Some(Err(err)) => Ok(Some(SocketOutcome::PeerDisconnected(err.to_string()))),
        None => Ok(Some(SocketOutcome::PeerDisconnected(
            "EOF / peer closed socket".to_owned(),
        ))),
    }
}

async fn wait_before_reconnect<C: Clock>(
    state: &mut SessionState<C>,
    retry_interval: Duration,
    marker_rx: &mut Option<mpsc::Receiver<String>>,
    shutdown_rx: &mut watch::Receiver<bool>,
) -> Result<ReconnectStep, ProtocolError> {
    if *shutdown_rx.borrow_and_update() {
        return Ok(ReconnectStep::ShutdownRequested);
    }
    if retry_interval.is_zero() {
        return Ok(ReconnectStep::Retry);
    }

    let sleep = tokio::time::sleep(retry_interval);
    tokio::pin!(sleep);
    let mut step = None;
    while step.is_none() {
        step = step_wait_before_reconnect(state, &mut sleep, marker_rx, shutdown_rx).await?;
    }
    Ok(step.unwrap_or(ReconnectStep::ShutdownRequested))
}

async fn step_wait_before_reconnect<C: Clock>(
    state: &mut SessionState<C>,
    sleep: &mut std::pin::Pin<&mut tokio::time::Sleep>,
    marker_rx: &mut Option<mpsc::Receiver<String>>,
    shutdown_rx: &mut watch::Receiver<bool>,
) -> Result<Option<ReconnectStep>, ProtocolError> {
    tokio::select! {
        () = sleep.as_mut() => Ok(Some(ReconnectStep::Retry)),
        note = recv_marker_opt(marker_rx) => {
            state.record_marker(note).await?;
            Ok(None)
        }
        () = wait_for_shutdown(shutdown_rx) => Ok(Some(ReconnectStep::ShutdownRequested)),
    }
}

async fn recv_marker_opt(marker_rx: &mut Option<mpsc::Receiver<String>>) -> String {
    let Some(rx) = marker_rx.as_mut() else {
        return std::future::pending().await;
    };
    if let Some(note) = rx.recv().await {
        return note;
    }
    *marker_rx = None;
    std::future::pending().await
}

async fn wait_for_shutdown(shutdown_rx: &mut watch::Receiver<bool>) {
    let _ = shutdown_rx.wait_for(|&stopped| stopped).await;
}

async fn close_politely(ws_stream: &mut WsStream) {
    let _ = tokio::time::timeout(CLOSE_FRAME_TIMEOUT, ws_stream.close(None)).await;
}

fn format_remote_addr(ws_stream: &WsStream, target_url: &Url) -> String {
    match ws_stream.get_ref() {
        MaybeTlsStream::Plain(tcp) => tcp
            .peer_addr()
            .map_or_else(|_| fallback_endpoint(target_url), |addr| addr.to_string()),
        _ => fallback_endpoint(target_url),
    }
}

fn fallback_endpoint(target_url: &Url) -> String {
    match (target_url.host_str(), target_url.port_or_known_default()) {
        (Some(host), Some(port)) => format!("{host}:{port}"),
        _ => target_url.to_string(),
    }
}

fn format_close_reason(frame: Option<&CloseFrame>) -> String {
    match frame {
        Some(close) if !close.reason.is_empty() => {
            format!("peer closed ({}: {})", close.code, close.reason)
        }
        Some(close) => format!("peer closed ({})", close.code),
        None => "EOF / peer closed socket".to_owned(),
    }
}
