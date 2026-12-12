//! Local `axum` HTTP and WebSocket broadcast server for OBS overlays and LAN screens.

use std::net::SocketAddr;
use std::sync::Arc;

use axum::extract::State;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::response::Response;
use axum::routing::get;
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use tokio::net::TcpListener;
use tokio::sync::{RwLock, broadcast, watch};
use tower_http::cors::CorsLayer;
use vd_types::{LiveActiveHeat, LiveBracketState, LiveEventMeta};

use crate::error::SinkError;
use crate::overlay_assets::serve_embedded_asset;

/// Combined live state snapshot served by `GET /api/snapshot` and replayed on WebSocket connect.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveStateSnapshot {
    /// Latest event metadata subtree, if published.
    pub meta: Option<LiveEventMeta>,
    /// Latest Time Trials and Finals bracket subtree, if published.
    pub bracket: Option<LiveBracketState>,
    /// Latest active heat subtree, if a heat is active.
    pub active_heat: Option<LiveActiveHeat>,
}

/// Tagged WebSocket message streamed to connected overlay and Race Director clients.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "payload", rename_all = "camelCase")]
pub enum LiveFeedMessage {
    /// Updated event metadata snapshot.
    Meta(LiveEventMeta),
    /// Updated Time Trials and Finals bracket snapshot.
    Bracket(LiveBracketState),
    /// Updated active heat snapshot (`None` when the heat is cleared).
    ActiveHeat(Option<LiveActiveHeat>),
}

/// Thread-safe in-memory snapshot store and broadcast hub for local HTTP/WS clients.
#[derive(Debug, Clone)]
pub struct LocalLiveHub {
    snapshot: Arc<RwLock<LiveStateSnapshot>>,
    tx: broadcast::Sender<LiveFeedMessage>,
}

impl LocalLiveHub {
    /// Creates a new [`LocalLiveHub`] with a broadcast channel capacity clamped to at least `1`.
    pub fn new(capacity: usize) -> Self {
        let bounded = capacity.max(1);
        let (tx, _) = broadcast::channel(bounded);
        Self {
            snapshot: Arc::new(RwLock::new(LiveStateSnapshot::default())),
            tx,
        }
    }

    /// Stores `meta` in the current snapshot and broadcasts [`LiveFeedMessage::Meta`].
    pub async fn update_meta(&self, meta: LiveEventMeta) {
        {
            let mut guard = self.snapshot.write().await;
            guard.meta = Some(meta.clone());
        }
        let _ = self.tx.send(LiveFeedMessage::Meta(meta));
    }

    /// Stores `bracket` in the current snapshot and broadcasts [`LiveFeedMessage::Bracket`].
    pub async fn update_bracket(&self, bracket: LiveBracketState) {
        {
            let mut guard = self.snapshot.write().await;
            guard.bracket = Some(bracket.clone());
        }
        let _ = self.tx.send(LiveFeedMessage::Bracket(bracket));
    }

    /// Stores `heat` in the current snapshot and broadcasts [`LiveFeedMessage::ActiveHeat`].
    pub async fn update_active_heat(&self, heat: Option<LiveActiveHeat>) {
        {
            let mut guard = self.snapshot.write().await;
            guard.active_heat.clone_from(&heat);
        }
        let _ = self.tx.send(LiveFeedMessage::ActiveHeat(heat));
    }

    /// Returns a cloned copy of the latest [`LiveStateSnapshot`].
    pub async fn snapshot(&self) -> LiveStateSnapshot {
        self.snapshot.read().await.clone()
    }

    /// Subscribes to incremental [`LiveFeedMessage`] broadcasts.
    pub fn subscribe(&self) -> broadcast::Receiver<LiveFeedMessage> {
        self.tx.subscribe()
    }
}

#[derive(Serialize)]
struct HealthStatus {
    status: &'static str,
}

enum WsStep {
    Continue,
    Close,
}

/// Builds the `axum::Router` exposing `GET /health`, `GET /api/snapshot`, `GET /ws`,
/// and an embedded web SPA fallback with permissive CORS enabled.
pub fn build_router(hub: LocalLiveHub) -> Router {
    Router::new()
        .route("/health", get(health_handler))
        .route("/api/snapshot", get(snapshot_handler))
        .route("/ws", get(ws_handler))
        .fallback(serve_embedded_asset)
        .layer(CorsLayer::permissive())
        .with_state(hub)
}

/// Binds a [`TcpListener`] on `addr` and constructs the local live [`Router`].
pub async fn bind_local_live(
    addr: SocketAddr,
    hub: LocalLiveHub,
) -> Result<(SocketAddr, TcpListener, Router), SinkError> {
    let listener = TcpListener::bind(addr)
        .await
        .map_err(|err| SinkError::ServerBind(err.to_string()))?;
    let bound_addr = listener
        .local_addr()
        .map_err(|err| SinkError::ServerBind(err.to_string()))?;
    let router = build_router(hub);
    Ok((bound_addr, listener, router))
}

/// Serves the local live HTTP/WebSocket [`Router`] until `shutdown_rx` signals `true`.
pub async fn serve_local_live(
    listener: TcpListener,
    router: Router,
    shutdown_rx: watch::Receiver<bool>,
) -> Result<(), SinkError> {
    axum::serve(listener, router)
        .with_graceful_shutdown(wait_for_shutdown(shutdown_rx))
        .await?;
    Ok(())
}

async fn wait_for_shutdown(mut shutdown_rx: watch::Receiver<bool>) {
    let _ = shutdown_rx.wait_for(|shutting_down| *shutting_down).await;
}

async fn health_handler() -> Json<HealthStatus> {
    Json(HealthStatus { status: "ok" })
}

async fn snapshot_handler(State(hub): State<LocalLiveHub>) -> Json<LiveStateSnapshot> {
    Json(hub.snapshot().await)
}

async fn ws_handler(ws: WebSocketUpgrade, State(hub): State<LocalLiveHub>) -> Response {
    ws.on_upgrade(move |socket| handle_ws_client(socket, hub))
}

async fn handle_ws_client(mut socket: WebSocket, hub: LocalLiveHub) {
    let mut rx = hub.subscribe();
    let initial = hub.snapshot().await;
    if !send_initial_snapshot(&mut socket, &initial).await {
        return;
    }
    let mut step = WsStep::Continue;
    while matches!(step, WsStep::Continue) {
        step = forward_next_ws_event(&mut socket, &mut rx, &hub).await;
    }
}

fn initial_replay_messages(snapshot: &LiveStateSnapshot) -> Vec<LiveFeedMessage> {
    [
        snapshot.meta.clone().map(LiveFeedMessage::Meta),
        snapshot.bracket.clone().map(LiveFeedMessage::Bracket),
        snapshot
            .active_heat
            .clone()
            .map(|heat| LiveFeedMessage::ActiveHeat(Some(heat))),
    ]
    .into_iter()
    .flatten()
    .collect()
}

async fn send_initial_snapshot(socket: &mut WebSocket, snapshot: &LiveStateSnapshot) -> bool {
    for msg in initial_replay_messages(snapshot) {
        if !send_feed_message(socket, &msg).await {
            return false;
        }
    }
    true
}

async fn forward_next_ws_event(
    socket: &mut WebSocket,
    rx: &mut broadcast::Receiver<LiveFeedMessage>,
    hub: &LocalLiveHub,
) -> WsStep {
    tokio::select! {
        recv_result = rx.recv() => handle_broadcast_recv(socket, recv_result, hub).await,
        client_msg = socket.recv() => handle_client_frame(socket, client_msg).await,
    }
}

async fn handle_broadcast_recv(
    socket: &mut WebSocket,
    recv_result: Result<LiveFeedMessage, broadcast::error::RecvError>,
    hub: &LocalLiveHub,
) -> WsStep {
    match recv_result {
        Ok(msg) => send_ws_step(socket, &msg).await,
        Err(broadcast::error::RecvError::Lagged(_)) => resync_ws_client(socket, hub).await,
        Err(broadcast::error::RecvError::Closed) => WsStep::Close,
    }
}

async fn send_ws_step(socket: &mut WebSocket, msg: &LiveFeedMessage) -> WsStep {
    if send_feed_message(socket, msg).await {
        WsStep::Continue
    } else {
        WsStep::Close
    }
}

async fn resync_ws_client(socket: &mut WebSocket, hub: &LocalLiveHub) -> WsStep {
    let snapshot = hub.snapshot().await;
    if send_initial_snapshot(socket, &snapshot).await {
        WsStep::Continue
    } else {
        WsStep::Close
    }
}

async fn handle_client_frame(
    socket: &mut WebSocket,
    frame: Option<Result<Message, axum::Error>>,
) -> WsStep {
    match frame {
        Some(Ok(Message::Ping(payload))) => {
            let _ = socket.send(Message::Pong(payload)).await;
            WsStep::Continue
        }
        Some(Ok(Message::Close(_)) | Err(_)) | None => WsStep::Close,
        Some(Ok(_)) => WsStep::Continue,
    }
}

async fn send_feed_message(socket: &mut WebSocket, msg: &LiveFeedMessage) -> bool {
    let Ok(json) = serde_json::to_string(msg) else {
        return false;
    };
    socket.send(Message::Text(json.into())).await.is_ok()
}
