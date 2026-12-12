#![allow(missing_docs, clippy::indexing_slicing)]

use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use futures_util::StreamExt as _;
use serde_json::Value;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpStream;
use tokio::sync::watch;
use tokio_tungstenite::tungstenite::Message;
use vd_sinks::{
    LiveFeedMessage, LiveStateSnapshot, LocalLiveHub, bind_local_live, cache_control_for_path,
    content_type_for_path, resolve_spa_asset_path, serve_local_live,
};
use vd_types::{
    ActivePilotProgress, EventPhase, LiveActiveHeat, LiveBracketState, LiveEventMeta, PilotUid,
    RaceTimeMs, UnixMicros,
};

fn sample_meta(title: &str) -> LiveEventMeta {
    LiveEventMeta {
        event_id: "01-opening".to_owned(),
        title: title.to_owned(),
        track_name: "Football Stadium".to_owned(),
        phase: EventPhase::TimeTrials,
        active: true,
        updated_at: UnixMicros::from_micros(1_000_000),
    }
}

fn sample_bracket() -> LiveBracketState {
    LiveBracketState {
        time_trials: vec![],
        finals: vec![],
        updated_at: UnixMicros::from_micros(2_000_000),
    }
}

fn sample_heat(heat_number: u32) -> LiveActiveHeat {
    LiveActiveHeat {
        final_index: None,
        heat_number,
        phase: EventPhase::TimeTrials,
        countdown: None,
        race_active: true,
        pilots: vec![ActivePilotProgress {
            pilot_name: "Alpha".to_owned(),
            uid: Some(PilotUid::from_raw(7)),
            position: 1,
            lap: 2,
            gate: 5,
            time_ms: RaceTimeMs::from_millis(18_400),
            finished: false,
            colour: "#ff0000".to_owned(),
        }],
        updated_at: UnixMicros::from_micros(3_000_000),
    }
}

async fn read_ws_feed_message<S>(ws: &mut S) -> Result<LiveFeedMessage, String>
where
    S: futures_util::Stream<Item = Result<Message, tokio_tungstenite::tungstenite::Error>> + Unpin,
{
    let frame = ws
        .next()
        .await
        .ok_or_else(|| "websocket stream ended unexpectedly".to_owned())?
        .map_err(|err| err.to_string())?;
    let Message::Text(text) = frame else {
        return Err(format!("expected text frame, got {frame:?}"));
    };
    serde_json::from_str::<LiveFeedMessage>(text.as_ref()).map_err(|err| err.to_string())
}

#[tokio::test]
async fn health_and_snapshot_endpoints_serve_json_and_cors_then_shut_down() {
    let hub = LocalLiveHub::new(16);
    let meta = sample_meta("Round 1");
    hub.update_meta(meta.clone()).await;

    let loopback = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0);
    let (bound_addr, listener, router) = bind_local_live(loopback, hub).await.unwrap();
    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let server = tokio::spawn(serve_local_live(listener, router, shutdown_rx));

    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let health_resp = client
        .get(format!("http://{bound_addr}/health"))
        .header("Origin", "http://localhost:5173")
        .send()
        .await
        .unwrap();
    let health_status = health_resp.status();
    let cors_header = health_resp
        .headers()
        .get("access-control-allow-origin")
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    let health_body = health_resp.text().await.unwrap();
    assert_eq!(
        health_status,
        reqwest::StatusCode::OK,
        "unexpected /health response: {health_body}"
    );
    assert!(cors_header.is_some(), "missing CORS header");
    let health_json: Value = serde_json::from_str(&health_body).unwrap();
    assert_eq!(health_json, serde_json::json!({"status": "ok"}));

    let snap_resp = client
        .get(format!("http://{bound_addr}/api/snapshot"))
        .send()
        .await
        .unwrap();
    assert_eq!(snap_resp.status(), reqwest::StatusCode::OK);
    let snapshot: LiveStateSnapshot = snap_resp.json().await.unwrap();
    assert_eq!(snapshot.meta, Some(meta));
    assert!(snapshot.bracket.is_none());
    assert!(snapshot.active_heat.is_none());

    shutdown_tx.send(true).unwrap();
    server.await.unwrap().unwrap();
}

#[tokio::test]
async fn websocket_replays_initial_snapshot_and_streams_live_broadcasts() {
    let hub = LocalLiveHub::new(16);
    let initial_meta = sample_meta("Initial");
    let initial_bracket = sample_bracket();
    let initial_heat = sample_heat(1);
    hub.update_meta(initial_meta.clone()).await;
    hub.update_bracket(initial_bracket.clone()).await;
    hub.update_active_heat(Some(initial_heat.clone())).await;

    let loopback = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0);
    let (bound_addr, listener, router) = bind_local_live(loopback, hub.clone()).await.unwrap();
    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let server = tokio::spawn(serve_local_live(listener, router, shutdown_rx));

    let (mut ws, _) = tokio_tungstenite::connect_async(format!("ws://{bound_addr}/ws"))
        .await
        .unwrap();

    assert_eq!(
        read_ws_feed_message(&mut ws).await.unwrap(),
        LiveFeedMessage::Meta(initial_meta)
    );
    assert_eq!(
        read_ws_feed_message(&mut ws).await.unwrap(),
        LiveFeedMessage::Bracket(initial_bracket.clone())
    );
    assert_eq!(
        read_ws_feed_message(&mut ws).await.unwrap(),
        LiveFeedMessage::ActiveHeat(Some(initial_heat))
    );

    let updated_meta = sample_meta("Updated");
    hub.update_meta(updated_meta.clone()).await;
    hub.update_active_heat(None).await;
    hub.update_bracket(initial_bracket.clone()).await;

    assert_eq!(
        read_ws_feed_message(&mut ws).await.unwrap(),
        LiveFeedMessage::Meta(updated_meta)
    );
    assert_eq!(
        read_ws_feed_message(&mut ws).await.unwrap(),
        LiveFeedMessage::ActiveHeat(None)
    );
    assert_eq!(
        read_ws_feed_message(&mut ws).await.unwrap(),
        LiveFeedMessage::Bracket(initial_bracket)
    );

    ws.close(None).await.unwrap();
    shutdown_tx.send(true).unwrap();
    server.await.unwrap().unwrap();
}

#[tokio::test]
async fn empty_hub_with_zero_capacity_streams_first_live_update() {
    let hub = LocalLiveHub::new(0);
    let loopback = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0);
    let (bound_addr, listener, router) = bind_local_live(loopback, hub.clone()).await.unwrap();
    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let server = tokio::spawn(serve_local_live(listener, router, shutdown_rx));

    let (mut ws, _) = tokio_tungstenite::connect_async(format!("ws://{bound_addr}/ws"))
        .await
        .unwrap();

    let live_meta = sample_meta("First Live");
    hub.update_meta(live_meta.clone()).await;
    assert_eq!(
        read_ws_feed_message(&mut ws).await.unwrap(),
        LiveFeedMessage::Meta(live_meta)
    );

    ws.close(None).await.unwrap();
    shutdown_tx.send(true).unwrap();
    server.await.unwrap().unwrap();
}

#[tokio::test]
async fn lagged_websocket_client_resyncs_from_hub_snapshot() {
    let hub = LocalLiveHub::new(2);
    let loopback = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0);
    let (bound_addr, listener, router) = bind_local_live(loopback, hub.clone()).await.unwrap();
    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let server = tokio::spawn(serve_local_live(listener, router, shutdown_rx));

    let (mut ws, _) = tokio_tungstenite::connect_async(format!("ws://{bound_addr}/ws"))
        .await
        .unwrap();

    let handshake_meta = sample_meta("Handshake");
    hub.update_meta(handshake_meta.clone()).await;
    assert_eq!(
        read_ws_feed_message(&mut ws).await.unwrap(),
        LiveFeedMessage::Meta(handshake_meta)
    );

    let latest_bracket = sample_bracket();
    let latest_heat = sample_heat(4);
    let latest_meta = sample_meta("Latest After Lag");

    hub.update_meta(sample_meta("Dropped 1")).await;
    hub.update_meta(sample_meta("Dropped 2")).await;
    hub.update_bracket(latest_bracket.clone()).await;
    hub.update_active_heat(Some(latest_heat.clone())).await;
    hub.update_meta(latest_meta.clone()).await;

    let mut saw_latest_meta = false;
    let mut saw_latest_bracket = false;
    let mut saw_latest_heat = false;

    let resync_future = async {
        while !(saw_latest_meta && saw_latest_bracket && saw_latest_heat) {
            match read_ws_feed_message(&mut ws).await.unwrap() {
                LiveFeedMessage::Meta(meta) if meta == latest_meta => saw_latest_meta = true,
                LiveFeedMessage::Bracket(bracket) if bracket == latest_bracket => {
                    saw_latest_bracket = true;
                }
                LiveFeedMessage::ActiveHeat(Some(heat)) if heat == latest_heat => {
                    saw_latest_heat = true;
                }
                _ => {}
            }
        }
    };
    tokio::time::timeout(std::time::Duration::from_secs(2), resync_future)
        .await
        .expect("lagged websocket client did not receive resynced snapshot in time");

    ws.close(None).await.unwrap();
    shutdown_tx.send(true).unwrap();
    server.await.unwrap().unwrap();
}

#[test]
fn content_type_for_path_maps_known_web_extensions_and_defaults_to_octet_stream() {
    let cases = [
        ("index.html", "text/html; charset=utf-8"),
        ("assets/app-123.js", "text/javascript; charset=utf-8"),
        ("assets/worker.mjs", "text/javascript; charset=utf-8"),
        ("assets/style-abc.css", "text/css; charset=utf-8"),
        ("logo.svg", "image/svg+xml"),
        ("badge.png", "image/png"),
        ("favicon.ico", "image/x-icon"),
        ("manifest.json", "application/json; charset=utf-8"),
        ("font.woff2", "font/woff2"),
        ("font.woff", "font/woff"),
        ("assets/app.js.map", "application/json; charset=utf-8"),
        ("assets/data.bin", "application/octet-stream"),
        ("no-extension", "application/octet-stream"),
    ];
    for (path, expected) in cases {
        assert_eq!(content_type_for_path(path), expected, "path: {path}");
    }
}

#[test]
fn cache_control_for_path_marks_hashed_assets_immutable_and_others_no_cache() {
    assert_eq!(
        cache_control_for_path("assets/index-123.js"),
        "public, max-age=31536000, immutable"
    );
    assert_eq!(
        cache_control_for_path("assets/style-456.css"),
        "public, max-age=31536000, immutable"
    );
    assert_eq!(
        cache_control_for_path("index.html"),
        "no-store, no-cache, must-revalidate"
    );
    assert_eq!(
        cache_control_for_path("favicon.ico"),
        "no-store, no-cache, must-revalidate"
    );
}

#[test]
fn resolve_spa_asset_path_handles_spa_routes_static_assets_and_traversal() {
    let cases = [
        ("/", Some("index.html")),
        ("/overlay", Some("index.html")),
        ("/live", Some("index.html")),
        ("/races/01-opener", Some("index.html")),
        ("/cups/2026-demo/races/01-opener", Some("index.html")),
        ("/assets/index-123.js", Some("assets/index-123.js")),
        ("/favicon.ico", Some("favicon.ico")),
        ("/../Cargo.toml", None),
        ("/overlay/../Cargo.toml", None),
        ("assets\\foo.js", None),
    ];
    for (raw_path, expected) in cases {
        assert_eq!(
            resolve_spa_asset_path(raw_path).as_deref(),
            expected,
            "raw_path: {raw_path}"
        );
    }
}

async fn assert_overlay_response(resp: reqwest::Response) -> Result<(), String> {
    let dist_index =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../web/dist/index.html");
    if !dist_index.exists() {
        assert_eq!(resp.status(), reqwest::StatusCode::SERVICE_UNAVAILABLE);
        let body = resp.text().await.map_err(|err| err.to_string())?;
        assert!(body.contains("npm --prefix web run build"), "body: {body}");
        return Ok(());
    }
    assert_eq!(resp.status(), reqwest::StatusCode::OK);
    assert_eq!(
        resp.headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok()),
        Some("text/html; charset=utf-8")
    );
    assert_eq!(
        resp.headers()
            .get("cache-control")
            .and_then(|v| v.to_str().ok()),
        Some("no-store, no-cache, must-revalidate")
    );
    Ok(())
}

async fn raw_http_get_status_line(addr: SocketAddr, raw_target: &str) -> Result<String, String> {
    let mut stream = TcpStream::connect(addr)
        .await
        .map_err(|err| err.to_string())?;
    let request = format!("GET {raw_target} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n");
    stream
        .write_all(request.as_bytes())
        .await
        .map_err(|err| err.to_string())?;
    let mut buf = String::new();
    stream
        .read_to_string(&mut buf)
        .await
        .map_err(|err| err.to_string())?;
    Ok(buf.lines().next().unwrap_or_default().to_owned())
}

#[tokio::test]
async fn embedded_web_fallback_serves_overlay_and_rejects_missing_or_traversal_paths() {
    let hub = LocalLiveHub::new(8);
    let loopback = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0);
    let (bound_addr, listener, router) = bind_local_live(loopback, hub).await.unwrap();
    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let server = tokio::spawn(serve_local_live(listener, router, shutdown_rx));

    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let overlay_resp = client
        .get(format!("http://{bound_addr}/overlay"))
        .send()
        .await
        .unwrap();
    assert_overlay_response(overlay_resp).await.unwrap();

    let missing_asset_resp = client
        .get(format!(
            "http://{bound_addr}/assets/does-not-exist-track11.js"
        ))
        .send()
        .await
        .unwrap();
    assert_eq!(missing_asset_resp.status(), reqwest::StatusCode::NOT_FOUND);

    let traversal_status = raw_http_get_status_line(bound_addr, "/../secret")
        .await
        .unwrap();
    assert!(
        traversal_status.starts_with("HTTP/1.1 404"),
        "unexpected status line: {traversal_status}"
    );

    shutdown_tx.send(true).unwrap();
    server.await.unwrap().unwrap();
}
