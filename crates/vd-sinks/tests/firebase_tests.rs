#![allow(missing_docs, clippy::indexing_slicing)]

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::patch;
use serde_json::Value;
use tokio::sync::{Mutex, mpsc, watch};
use vd_sinks::{
    DEFAULT_MIN_ACTIVE_HEAT_INTERVAL, FirebaseRtdbConfig, FirebaseRtdbPublisher,
    FirebaseSinkUpdate, PendingPatches, RtdbSubtree, SinkError, plan_rtdb_flush,
    retry_backoff_delay, run_firebase_publisher,
};
use vd_types::{
    ActivePilotProgress, Clock, EventPhase, FakeClock, LiveActiveHeat, LiveBracketState,
    LiveEventMeta, PilotUid, RaceTimeMs, UnixMicros,
};

#[derive(Debug, Clone, PartialEq)]
struct RecordedPatch {
    method: String,
    path: String,
    auth: Option<String>,
    body: Value,
}

#[derive(Clone, Default)]
struct MockRtdbState {
    patches: Arc<Mutex<Vec<RecordedPatch>>>,
    fail_status: Arc<Mutex<Option<(StatusCode, String)>>>,
}

async fn handle_mock_patch(
    State(state): State<MockRtdbState>,
    Path(file): Path<String>,
    Query(query): Query<HashMap<String, String>>,
    axum::Json(body): axum::Json<Value>,
) -> (StatusCode, String) {
    if let Some((status, msg)) = state.fail_status.lock().await.clone() {
        return (status, msg);
    }
    state.patches.lock().await.push(RecordedPatch {
        method: "PATCH".to_owned(),
        path: format!("/live/{file}"),
        auth: query.get("auth").cloned(),
        body,
    });
    (StatusCode::OK, "null".to_owned())
}

async fn handle_mock_delete(
    State(state): State<MockRtdbState>,
    Path(file): Path<String>,
    Query(query): Query<HashMap<String, String>>,
) -> (StatusCode, String) {
    if let Some((status, msg)) = state.fail_status.lock().await.clone() {
        return (status, msg);
    }
    state.patches.lock().await.push(RecordedPatch {
        method: "DELETE".to_owned(),
        path: format!("/live/{file}"),
        auth: query.get("auth").cloned(),
        body: Value::Null,
    });
    (StatusCode::OK, "null".to_owned())
}

async fn spawn_mock_rtdb(
    fail_status: Option<(StatusCode, String)>,
) -> Result<
    (
        SocketAddr,
        MockRtdbState,
        watch::Sender<bool>,
        tokio::task::JoinHandle<()>,
    ),
    String,
> {
    let state = MockRtdbState {
        patches: Arc::new(Mutex::new(Vec::new())),
        fail_status: Arc::new(Mutex::new(fail_status)),
    };
    let app = Router::new()
        .route(
            "/live/{file}",
            patch(handle_mock_patch).delete(handle_mock_delete),
        )
        .with_state(state.clone());
    let addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0);
    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .map_err(|err| err.to_string())?;
    let bound = listener.local_addr().map_err(|err| err.to_string())?;
    let (shutdown_tx, mut shutdown_rx) = watch::channel(false);
    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app)
            .with_graceful_shutdown(async move {
                let _ = shutdown_rx.wait_for(|stop| *stop).await;
            })
            .await;
    });
    Ok((bound, state, shutdown_tx, handle))
}

fn sample_meta(title: &str, now: UnixMicros) -> LiveEventMeta {
    LiveEventMeta {
        event_id: "01-cup".to_owned(),
        title: title.to_owned(),
        track_name: "Stadium".to_owned(),
        phase: EventPhase::FinalsRunning,
        active: true,
        updated_at: now,
    }
}

fn sample_bracket(now: UnixMicros) -> LiveBracketState {
    LiveBracketState {
        time_trials: vec![],
        finals: vec![],
        updated_at: now,
    }
}

fn sample_heat(heat_number: u32, now: UnixMicros) -> LiveActiveHeat {
    LiveActiveHeat {
        final_index: None,
        heat_number,
        phase: EventPhase::FinalsRunning,
        countdown: None,
        race_active: true,
        pilots: vec![ActivePilotProgress {
            pilot_name: "Alpha".to_owned(),
            uid: Some(PilotUid::from_raw(1)),
            position: 1,
            lap: 1,
            gate: 4,
            time_ms: RaceTimeMs::from_millis(8_250),
            finished: false,
            colour: "#00ff00".to_owned(),
        }],
        updated_at: now,
    }
}

#[test]
fn plan_rtdb_flush_sends_all_three_subtrees_on_initial_flush() {
    let t0 = UnixMicros::from_micros(10_000_000);
    let initial = PendingPatches {
        meta: Some(sample_meta("Round 1", t0)),
        bracket: Some(sample_bracket(t0)),
        active_heat: Some(Some(sample_heat(1, t0))),
    };

    let (rem, sent, patches) = plan_rtdb_flush(initial, None, t0, DEFAULT_MIN_ACTIVE_HEAT_INTERVAL);
    assert_eq!(rem, PendingPatches::default());
    assert_eq!(sent, Some(t0));
    let subtrees: Vec<RtdbSubtree> = patches.iter().map(|patch| patch.subtree).collect();
    assert_eq!(
        subtrees,
        vec![
            RtdbSubtree::Meta,
            RtdbSubtree::StandingsAndBracket,
            RtdbSubtree::ActiveHeat,
        ]
    );
}

#[test]
fn plan_rtdb_flush_throttles_active_heat_below_interval_while_flushing_meta() {
    let t0 = UnixMicros::from_micros(10_000_000);
    let t1 = t0.saturating_add(Duration::from_millis(100));
    let heat2 = sample_heat(2, t1);
    let pending = PendingPatches {
        meta: Some(sample_meta("Round 1 Update", t1)),
        bracket: Some(sample_bracket(t1)),
        active_heat: Some(Some(heat2.clone())),
    };

    let (rem, sent, patches) =
        plan_rtdb_flush(pending, Some(t0), t1, DEFAULT_MIN_ACTIVE_HEAT_INTERVAL);
    let subtrees: Vec<RtdbSubtree> = patches.iter().map(|patch| patch.subtree).collect();
    assert_eq!(
        subtrees,
        vec![RtdbSubtree::Meta, RtdbSubtree::StandingsAndBracket]
    );
    assert_eq!(sent, Some(t0));
    assert_eq!(rem.active_heat, Some(Some(heat2)));
}

#[test]
fn plan_rtdb_flush_releases_active_heat_at_exact_interval_boundary() {
    let t0 = UnixMicros::from_micros(10_000_000);
    let heat2 = sample_heat(2, t0);
    let pending = PendingPatches {
        meta: None,
        bracket: None,
        active_heat: Some(Some(heat2.clone())),
    };

    let t_before = t0.saturating_add(Duration::from_millis(249));
    let (rem_before, sent_before, patches_before) = plan_rtdb_flush(
        pending,
        Some(t0),
        t_before,
        DEFAULT_MIN_ACTIVE_HEAT_INTERVAL,
    );
    assert!(patches_before.is_empty());
    assert_eq!(sent_before, Some(t0));
    assert_eq!(rem_before.active_heat, Some(Some(heat2)));

    let t_boundary = t0.saturating_add(Duration::from_millis(250));
    let (rem_after, sent_after, patches_after) = plan_rtdb_flush(
        rem_before,
        sent_before,
        t_boundary,
        DEFAULT_MIN_ACTIVE_HEAT_INTERVAL,
    );
    assert_eq!(rem_after, PendingPatches::default());
    assert_eq!(sent_after, Some(t_boundary));
    assert_eq!(patches_after.len(), 1);
    assert_eq!(patches_after[0].subtree, RtdbSubtree::ActiveHeat);
}

#[test]
fn plan_rtdb_flush_does_not_eat_rate_limit_when_idle_and_emits_null_to_clear() {
    let t0 = UnixMicros::from_micros(5_000_000);
    let min_interval = Duration::from_millis(250);

    let only_meta = PendingPatches {
        meta: Some(sample_meta("Lobby", t0)),
        bracket: None,
        active_heat: None,
    };
    let (rem0, sent0, patches0) = plan_rtdb_flush(only_meta, None, t0, min_interval);
    assert_eq!(rem0, PendingPatches::default());
    assert_eq!(sent0, None);
    assert_eq!(patches0.len(), 1);

    let clear_heat = PendingPatches {
        meta: None,
        bracket: None,
        active_heat: Some(None),
    };
    let (rem1, sent1, patches1) = plan_rtdb_flush(clear_heat, sent0, t0, min_interval);
    assert_eq!(rem1, PendingPatches::default());
    assert_eq!(sent1, Some(t0));
    assert_eq!(patches1.len(), 1);
    assert_eq!(patches1[0].subtree, RtdbSubtree::ActiveHeat);
    assert_eq!(patches1[0].payload, Value::Null);
}

#[test]
fn firebase_config_rejects_invalid_database_urls() {
    for raw in ["", "ftp://example.com", "https://", "http://bad url"] {
        let err = FirebaseRtdbConfig::new(raw, None);
        assert!(matches!(err, Err(SinkError::InvalidConfig(_))));
    }
}

#[test]
fn firebase_config_builds_subtree_urls_and_redacts_auth_token_in_debug() {
    let valid = FirebaseRtdbConfig::new(
        "https://demo-cup.firebaseio.com/",
        Some("super-secret-token".to_owned()),
    )
    .unwrap();
    let urls = [
        valid.subtree_url(RtdbSubtree::Meta).unwrap(),
        valid.subtree_url(RtdbSubtree::StandingsAndBracket).unwrap(),
        valid.subtree_url(RtdbSubtree::ActiveHeat).unwrap(),
    ];
    assert_eq!(
        urls,
        [
            "https://demo-cup.firebaseio.com/live/meta.json",
            "https://demo-cup.firebaseio.com/live/standings_and_bracket.json",
            "https://demo-cup.firebaseio.com/live/active_heat.json",
        ]
    );

    let debug_text = format!("{valid:?}");
    assert!(!debug_text.contains("super-secret-token"));
    assert!(debug_text.contains("REDACTED"));
}

#[tokio::test]
async fn publisher_sends_patch_requests_with_exact_paths_auth_and_payloads() {
    let (bound, mock_state, shutdown_tx, handle) = spawn_mock_rtdb(None).await.unwrap();
    let clock = FakeClock::new(UnixMicros::from_micros(20_000_000));
    let config = FirebaseRtdbConfig::new(
        format!("http://{bound}/"),
        Some("secret-token-123".to_owned()),
    )
    .unwrap();
    let publisher = FirebaseRtdbPublisher::new(config).unwrap();

    let now = clock.now();
    let pending = PendingPatches {
        meta: Some(sample_meta("Finals", now)),
        bracket: Some(sample_bracket(now)),
        active_heat: Some(Some(sample_heat(1, now))),
    };
    let (remaining, last_sent) = publisher.flush_pending(pending, None, now).await.unwrap();
    assert_eq!(remaining, PendingPatches::default());
    assert_eq!(last_sent, Some(now));

    let recorded = mock_state.patches.lock().await.clone();
    assert_eq!(recorded.len(), 3);
    assert_eq!(recorded[0].method, "PATCH");
    assert_eq!(recorded[0].path, "/live/meta.json");
    assert_eq!(recorded[0].auth.as_deref(), Some("secret-token-123"));
    assert_eq!(recorded[0].body["title"], "Finals");
    assert_eq!(recorded[1].method, "PATCH");
    assert_eq!(recorded[1].path, "/live/standings_and_bracket.json");
    assert_eq!(recorded[2].method, "PATCH");
    assert_eq!(recorded[2].path, "/live/active_heat.json");
    assert_eq!(recorded[2].body["heatNumber"], 1);

    shutdown_tx.send(true).unwrap();
    handle.await.unwrap();
}

#[tokio::test]
async fn publisher_sends_delete_request_when_clearing_active_heat() {
    let (bound, mock_state, shutdown_tx, handle) = spawn_mock_rtdb(None).await.unwrap();
    let now = UnixMicros::from_micros(20_000_000);
    let config = FirebaseRtdbConfig::new(format!("http://{bound}"), None).unwrap();
    let publisher = FirebaseRtdbPublisher::new(config).unwrap();

    let clear_pending = PendingPatches {
        active_heat: Some(None),
        ..Default::default()
    };
    publisher
        .flush_pending(clear_pending, None, now)
        .await
        .unwrap();

    let recorded = mock_state.patches.lock().await.clone();
    assert_eq!(recorded.len(), 1);
    assert_eq!(recorded[0].method, "DELETE");
    assert_eq!(recorded[0].path, "/live/active_heat.json");
    assert_eq!(recorded[0].auth, None);
    assert_eq!(recorded[0].body, Value::Null);

    shutdown_tx.send(true).unwrap();
    handle.await.unwrap();
}

#[tokio::test]
async fn publisher_returns_http_status_error_without_leaking_token() {
    let (bound, _mock_state, shutdown_tx, handle) =
        spawn_mock_rtdb(Some((StatusCode::UNAUTHORIZED, "denied".to_owned())))
            .await
            .unwrap();
    let config = FirebaseRtdbConfig::new(
        format!("http://{bound}"),
        Some("top-secret-auth".to_owned()),
    )
    .unwrap();
    let publisher = FirebaseRtdbPublisher::new(config).unwrap();

    let err = publisher
        .patch_subtree(RtdbSubtree::Meta, &serde_json::json!({"active": false}))
        .await
        .unwrap_err();
    match &err {
        SinkError::HttpStatus { status, body } => {
            assert_eq!(*status, 401);
            assert_eq!(body, "denied");
        }
        other => panic!("unexpected error variant: {other:?}"),
    }
    assert!(!err.to_string().contains("top-secret-auth"));

    shutdown_tx.send(true).unwrap();
    handle.await.unwrap();
}

#[tokio::test]
async fn background_publisher_coalesces_updates_and_flushes_on_shutdown() {
    let (bound, mock_state, server_shutdown, server_handle) = spawn_mock_rtdb(None).await.unwrap();
    let clock = Arc::new(FakeClock::new(UnixMicros::from_micros(30_000_000)));
    let mut config = FirebaseRtdbConfig::new(format!("http://{bound}"), None).unwrap();
    config.min_active_heat_interval = Duration::from_millis(50);
    let publisher = FirebaseRtdbPublisher::new(config).unwrap();

    let (tx, rx) = mpsc::channel(16);
    let (pub_shutdown_tx, pub_shutdown_rx) = watch::channel(false);
    let pub_handle = tokio::spawn(run_firebase_publisher(
        publisher,
        Arc::clone(&clock) as Arc<dyn Clock>,
        rx,
        pub_shutdown_rx,
    ));

    let t0 = clock.now();
    tx.send(FirebaseSinkUpdate::Meta(sample_meta("Live", t0)))
        .await
        .unwrap();
    tx.send(FirebaseSinkUpdate::ActiveHeat(Some(sample_heat(1, t0))))
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(20)).await;

    clock.advance(Duration::from_millis(60));
    tx.send(FirebaseSinkUpdate::ActiveHeat(Some(sample_heat(
        2,
        clock.now(),
    ))))
    .await
    .unwrap();
    tokio::time::sleep(Duration::from_millis(20)).await;

    pub_shutdown_tx.send(true).unwrap();
    pub_handle.await.unwrap();

    let recorded = mock_state.patches.lock().await.clone();
    assert!(recorded.iter().any(|p| p.path == "/live/meta.json"));
    assert!(
        recorded
            .iter()
            .any(|p| p.path == "/live/active_heat.json" && p.body["heatNumber"] == 2)
    );

    server_shutdown.send(true).unwrap();
    server_handle.await.unwrap();
}

#[test]
fn retry_backoff_delay_caps_at_five_seconds() {
    assert_eq!(retry_backoff_delay(0), Duration::from_secs(1));
    assert_eq!(retry_backoff_delay(1), Duration::from_secs(2));
    assert_eq!(retry_backoff_delay(2), Duration::from_secs(5));
    assert_eq!(retry_backoff_delay(10), Duration::from_secs(5));
}

struct TestPublisherHandle {
    tx: mpsc::Sender<FirebaseSinkUpdate>,
    shutdown_tx: watch::Sender<bool>,
    handle: tokio::task::JoinHandle<()>,
}

fn spawn_test_publisher(
    bound: SocketAddr,
    clock: &Arc<FakeClock>,
    min_interval: Duration,
) -> Result<TestPublisherHandle, SinkError> {
    let mut config = FirebaseRtdbConfig::new(format!("http://{bound}"), None)?;
    config.min_active_heat_interval = min_interval;
    let publisher = FirebaseRtdbPublisher::new(config)?;
    let (tx, rx) = mpsc::channel(16);
    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let handle = tokio::spawn(run_firebase_publisher(
        publisher,
        Arc::clone(clock) as Arc<dyn Clock>,
        rx,
        shutdown_rx,
    ));
    Ok(TestPublisherHandle {
        tx,
        shutdown_tx,
        handle,
    })
}

#[tokio::test]
async fn background_publisher_retries_failed_meta_and_bracket_until_server_recovers() {
    let fail = Some((StatusCode::SERVICE_UNAVAILABLE, "offline".to_owned()));
    let (bound, mock_state, server_shutdown, server_handle) = spawn_mock_rtdb(fail).await.unwrap();
    let clock = Arc::new(FakeClock::new(UnixMicros::from_micros(40_000_000)));
    let pub_client = spawn_test_publisher(bound, &clock, Duration::from_millis(20)).unwrap();

    let t0 = clock.now();
    pub_client
        .tx
        .send(FirebaseSinkUpdate::Meta(sample_meta("Initial Fail", t0)))
        .await
        .unwrap();
    pub_client
        .tx
        .send(FirebaseSinkUpdate::Bracket(sample_bracket(t0)))
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(mock_state.patches.lock().await.is_empty());

    *mock_state.fail_status.lock().await = None;
    pub_client
        .tx
        .send(FirebaseSinkUpdate::Meta(sample_meta(
            "Superseding Meta",
            t0,
        )))
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(40)).await;
    assert!(mock_state.patches.lock().await.is_empty());

    clock.advance(Duration::from_secs(1));
    tokio::time::sleep(Duration::from_millis(60)).await;

    pub_client.shutdown_tx.send(true).unwrap();
    pub_client.handle.await.unwrap();

    let recorded = mock_state.patches.lock().await.clone();
    assert!(
        recorded
            .iter()
            .any(|p| p.path == "/live/meta.json" && p.body["title"] == "Superseding Meta")
    );
    assert!(
        !recorded
            .iter()
            .any(|p| p.path == "/live/meta.json" && p.body["title"] == "Initial Fail")
    );
    assert!(
        recorded
            .iter()
            .any(|p| p.path == "/live/standings_and_bracket.json")
    );

    server_shutdown.send(true).unwrap();
    server_handle.await.unwrap();
}
