#![allow(missing_docs, clippy::indexing_slicing)]

use std::collections::{BTreeMap, HashMap};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode, header::AUTHORIZATION};
use axum::routing::{delete, get, patch, put};
use serde_json::Value;
use tokio::sync::{Mutex, mpsc, watch};
use vd_sinks::{
    CachedIdToken, DEFAULT_MIN_ACTIVE_HEAT_INTERVAL, DEFAULT_TOKEN_REFRESH_MARGIN,
    FirebaseAuthSource, FirebaseRefreshAuthConfig, FirebaseRtdbConfig, FirebaseRtdbPublisher,
    FirebaseSinkUpdate, PendingPatches, RtdbCupRecord, RtdbSubtree, SinkError,
    build_cup_config_url, build_cup_race_url, build_cups_root_url, build_rtdb_path_url,
    build_subtree_url, plan_rtdb_flush, retry_backoff_delay, run_firebase_publisher,
    validate_rtdb_slug,
};
use vd_types::{
    ActivePilotProgress, Clock, CupConfig, EventConfig, EventPhase, EventResult, FakeClock,
    FinalsConfig, LiveActiveHeat, LiveBracketState, LiveEventMeta, PilotUid, RaceTimeMs,
    UnixMicros,
};

#[derive(Debug, Clone, PartialEq)]
struct RecordedPatch {
    method: String,
    path: String,
    ns: Option<String>,
    auth: Option<String>,
    body: Value,
}

#[derive(Clone, Default)]
struct MockRtdbState {
    patches: Arc<Mutex<Vec<RecordedPatch>>>,
    fail_status: Arc<Mutex<Option<(StatusCode, String)>>>,
    cups_response: Arc<Mutex<Value>>,
}

fn extract_auth(headers: &HeaderMap, query: &HashMap<String, String>) -> Option<String> {
    headers
        .get(AUTHORIZATION)
        .and_then(|val| val.to_str().ok())
        .and_then(|text| text.strip_prefix("Bearer "))
        .map(str::to_owned)
        .or_else(|| query.get("auth").cloned())
}

async fn handle_mock_patch(
    State(state): State<MockRtdbState>,
    Path(file): Path<String>,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
    axum::Json(body): axum::Json<Value>,
) -> (StatusCode, String) {
    if let Some((status, msg)) = state.fail_status.lock().await.clone() {
        return (status, msg);
    }
    state.patches.lock().await.push(RecordedPatch {
        method: "PATCH".to_owned(),
        path: format!("/live/{file}"),
        ns: query.get("ns").cloned(),
        auth: extract_auth(&headers, &query),
        body,
    });
    (StatusCode::OK, "null".to_owned())
}

async fn handle_mock_delete(
    State(state): State<MockRtdbState>,
    Path(file): Path<String>,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
) -> (StatusCode, String) {
    if let Some((status, msg)) = state.fail_status.lock().await.clone() {
        return (status, msg);
    }
    state.patches.lock().await.push(RecordedPatch {
        method: "DELETE".to_owned(),
        path: format!("/live/{file}"),
        ns: query.get("ns").cloned(),
        auth: extract_auth(&headers, &query),
        body: Value::Null,
    });
    (StatusCode::OK, "null".to_owned())
}

async fn handle_mock_delete_live_root(
    State(state): State<MockRtdbState>,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
) -> (StatusCode, String) {
    if let Some((status, msg)) = state.fail_status.lock().await.clone() {
        return (status, msg);
    }
    state.patches.lock().await.push(RecordedPatch {
        method: "DELETE".to_owned(),
        path: "/live.json".to_owned(),
        ns: query.get("ns").cloned(),
        auth: extract_auth(&headers, &query),
        body: Value::Null,
    });
    (StatusCode::OK, "null".to_owned())
}

async fn handle_mock_get_cup_config(
    State(state): State<MockRtdbState>,
    Path((cup_id, file)): Path<(String, String)>,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
) -> (StatusCode, String) {
    if let Some((status, msg)) = state.fail_status.lock().await.clone() {
        return (status, msg);
    }
    state.patches.lock().await.push(RecordedPatch {
        method: "GET".to_owned(),
        path: format!("/cups/{cup_id}/{file}"),
        ns: query.get("ns").cloned(),
        auth: extract_auth(&headers, &query),
        body: Value::Null,
    });
    let cups = state.cups_response.lock().await;
    let value = cups
        .get(&cup_id)
        .and_then(|entry| entry.get("config"))
        .cloned()
        .unwrap_or(Value::Null);
    (StatusCode::OK, value.to_string())
}

async fn handle_mock_put_cup_config(
    State(state): State<MockRtdbState>,
    Path((cup_id, file)): Path<(String, String)>,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
    axum::Json(body): axum::Json<Value>,
) -> (StatusCode, String) {
    if let Some((status, msg)) = state.fail_status.lock().await.clone() {
        return (status, msg);
    }
    let path = format!("/cups/{cup_id}/{file}");
    state.patches.lock().await.push(RecordedPatch {
        method: "PUT".to_owned(),
        path,
        ns: query.get("ns").cloned(),
        auth: extract_auth(&headers, &query),
        body: body.clone(),
    });
    if file == "config.json" {
        let mut cups = state.cups_response.lock().await;
        if cups.is_null() {
            *cups = serde_json::json!({});
        }
        if let Some(root) = cups.as_object_mut() {
            let entry = root.entry(cup_id).or_insert_with(|| serde_json::json!({}));
            if let Some(obj) = entry.as_object_mut() {
                obj.insert("config".to_owned(), body);
            }
        }
    }
    (StatusCode::OK, "null".to_owned())
}

async fn handle_mock_put_cup_race(
    State(state): State<MockRtdbState>,
    Path((cup_id, race_file)): Path<(String, String)>,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
    axum::Json(body): axum::Json<Value>,
) -> (StatusCode, String) {
    if let Some((status, msg)) = state.fail_status.lock().await.clone() {
        return (status, msg);
    }
    let path = format!("/cups/{cup_id}/races/{race_file}");
    state.patches.lock().await.push(RecordedPatch {
        method: "PUT".to_owned(),
        path,
        ns: query.get("ns").cloned(),
        auth: extract_auth(&headers, &query),
        body: body.clone(),
    });
    let race_slug = race_file.strip_suffix(".json").unwrap_or(&race_file);
    let mut cups = state.cups_response.lock().await;
    if cups.is_null() {
        *cups = serde_json::json!({});
    }
    if let Some(root) = cups.as_object_mut() {
        let cup_entry = root.entry(cup_id).or_insert_with(|| serde_json::json!({}));
        if let Some(cup_obj) = cup_entry.as_object_mut() {
            let races_entry = cup_obj
                .entry("races".to_owned())
                .or_insert_with(|| serde_json::json!({}));
            if let Some(races_obj) = races_entry.as_object_mut() {
                races_obj.insert(race_slug.to_owned(), body);
            }
        }
    }
    (StatusCode::OK, "null".to_owned())
}

async fn handle_mock_delete_cup_race(
    State(state): State<MockRtdbState>,
    Path((cup_id, race_file)): Path<(String, String)>,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
) -> (StatusCode, String) {
    if let Some((status, msg)) = state.fail_status.lock().await.clone() {
        return (status, msg);
    }
    state.patches.lock().await.push(RecordedPatch {
        method: "DELETE".to_owned(),
        path: format!("/cups/{cup_id}/races/{race_file}"),
        ns: query.get("ns").cloned(),
        auth: extract_auth(&headers, &query),
        body: Value::Null,
    });
    (StatusCode::OK, "null".to_owned())
}

async fn handle_mock_delete_cup(
    State(state): State<MockRtdbState>,
    Path(cup_file): Path<String>,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
) -> (StatusCode, String) {
    if let Some((status, msg)) = state.fail_status.lock().await.clone() {
        return (status, msg);
    }
    state.patches.lock().await.push(RecordedPatch {
        method: "DELETE".to_owned(),
        path: format!("/cups/{cup_file}"),
        ns: query.get("ns").cloned(),
        auth: extract_auth(&headers, &query),
        body: Value::Null,
    });
    (StatusCode::OK, "null".to_owned())
}

async fn handle_mock_get_cups(
    State(state): State<MockRtdbState>,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
) -> (StatusCode, String) {
    if let Some((status, msg)) = state.fail_status.lock().await.clone() {
        return (status, msg);
    }
    let body = state.cups_response.lock().await.clone();
    state.patches.lock().await.push(RecordedPatch {
        method: "GET".to_owned(),
        path: "/cups.json".to_owned(),
        ns: query.get("ns").cloned(),
        auth: extract_auth(&headers, &query),
        body: Value::Null,
    });
    (StatusCode::OK, body.to_string())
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
        cups_response: Arc::new(Mutex::new(Value::Null)),
    };
    let app = Router::new()
        .route("/live.json", delete(handle_mock_delete_live_root))
        .route(
            "/live/{file}",
            patch(handle_mock_patch).delete(handle_mock_delete),
        )
        .route("/cups.json", get(handle_mock_get_cups))
        .route("/cups/{cup_file}", delete(handle_mock_delete_cup))
        .route(
            "/cups/{cup_id}/{file}",
            get(handle_mock_get_cup_config).put(handle_mock_put_cup_config),
        )
        .route(
            "/cups/{cup_id}/races/{race_file}",
            put(handle_mock_put_cup_race).delete(handle_mock_delete_cup_race),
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
    assert_eq!(patches_before, Vec::new());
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

fn sample_cup_config(cup_id: &str) -> CupConfig {
    CupConfig {
        cup_id: cup_id.to_owned(),
        title: "2026 Demo Cup".to_owned(),
        points_by_overall_rank: vec![25, 20, 16],
        participation_points: 2,
        drop_worst_n_races: 1,
        time_trial_first_bonus: 1,
        pilot_aliases: BTreeMap::new(),
    }
}

fn sample_event_result(event_id: &str, now: UnixMicros) -> EventResult {
    EventResult {
        schema_version: 1,
        event: EventConfig {
            event_id: event_id.to_owned(),
            title: "Opener".to_owned(),
            track_name: "Stadium".to_owned(),
            finals: FinalsConfig::default(),
        },
        completed_at: now,
        time_trials: vec![],
        finals: vec![],
        overall_standings: vec![],
    }
}

#[test]
fn build_rtdb_path_url_preserves_emulator_ns_query_and_avoids_double_slashes() {
    assert_eq!(
        build_rtdb_path_url("https://demo-cup.firebaseio.com/", "/live/meta.json").unwrap(),
        "https://demo-cup.firebaseio.com/live/meta.json"
    );
    assert_eq!(
        build_rtdb_path_url("https://demo-cup.firebaseio.com", "cups.json").unwrap(),
        "https://demo-cup.firebaseio.com/cups.json"
    );
    assert_eq!(
        build_rtdb_path_url(
            "http://127.0.0.1:9005?ns=demo-velocidrone-sim-cup-default-rtdb",
            "/live/meta.json",
        )
        .unwrap(),
        "http://127.0.0.1:9005/live/meta.json?ns=demo-velocidrone-sim-cup-default-rtdb"
    );
    assert_eq!(
        build_rtdb_path_url("http://127.0.0.1:9005/?ns=demo&extra=1", "/cups.json").unwrap(),
        "http://127.0.0.1:9005/cups.json?ns=demo&extra=1"
    );
    assert_eq!(
        build_rtdb_path_url("http://127.0.0.1:9005/prefix/", "/cups.json").unwrap(),
        "http://127.0.0.1:9005/prefix/cups.json"
    );

    for bad in [
        "",
        "ftp://example.com",
        "https://",
        "http://bad url",
        "http://127.0.0.1:9005/with space",
    ] {
        assert!(matches!(
            build_rtdb_path_url(bad, "/cups.json"),
            Err(SinkError::InvalidConfig(_))
        ));
    }
}

#[test]
fn validate_rtdb_slug_accepts_valid_and_rejects_invalid_slugs() {
    let max_len = "a".repeat(64);
    for ok in ["a", "2026-demo", "cup_01", "A-Z_09", max_len.as_str()] {
        assert!(validate_rtdb_slug(ok).is_ok(), "expected valid slug: {ok}");
    }

    let over_max = "a".repeat(65);
    for bad in [
        "",
        over_max.as_str(),
        "has space",
        "a/b",
        "a.b",
        "a?b",
        "a#b",
        "café",
    ] {
        assert!(
            matches!(validate_rtdb_slug(bad), Err(SinkError::InvalidConfig(_))),
            "expected invalid slug: {bad}"
        );
    }
}

#[test]
fn cup_and_subtree_url_helpers_preserve_ns_and_reject_bad_slugs() {
    let base = "http://127.0.0.1:9005?ns=demo-velocidrone-sim-cup-default-rtdb";
    assert_eq!(
        build_subtree_url(base, RtdbSubtree::ActiveHeat).unwrap(),
        "http://127.0.0.1:9005/live/active_heat.json?ns=demo-velocidrone-sim-cup-default-rtdb"
    );
    assert_eq!(
        build_cup_config_url(base, "2026-demo").unwrap(),
        "http://127.0.0.1:9005/cups/2026-demo/config.json?ns=demo-velocidrone-sim-cup-default-rtdb"
    );
    assert_eq!(
        build_cup_race_url(base, "2026-demo", "01-opener").unwrap(),
        "http://127.0.0.1:9005/cups/2026-demo/races/01-opener.json?ns=demo-velocidrone-sim-cup-default-rtdb"
    );
    assert_eq!(
        build_cups_root_url(base).unwrap(),
        "http://127.0.0.1:9005/cups.json?ns=demo-velocidrone-sim-cup-default-rtdb"
    );

    assert!(matches!(
        build_cup_config_url(base, "../bad"),
        Err(SinkError::InvalidConfig(_))
    ));
    assert!(matches!(
        build_cup_race_url(base, "2026-demo", "race/1"),
        Err(SinkError::InvalidConfig(_))
    ));
}

#[tokio::test]
async fn publisher_preserves_ns_and_auth_across_live_and_cup_put_get() {
    let (bound, mock_state, shutdown_tx, handle) = spawn_mock_rtdb(None).await.unwrap();
    let ns = "demo-velocidrone-sim-cup-default-rtdb";
    let config =
        FirebaseRtdbConfig::new(format!("http://{bound}?ns={ns}"), Some("owner".to_owned()))
            .unwrap();
    let publisher = FirebaseRtdbPublisher::new(config).unwrap();

    let now = UnixMicros::from_micros(25_000_000);
    publisher
        .patch_subtree(RtdbSubtree::Meta, &serde_json::json!({"active": true}))
        .await
        .unwrap();

    let cup_cfg = sample_cup_config("2026-demo");
    publisher.put_cup_config(&cup_cfg).await.unwrap();

    let race_result = sample_event_result("01-opener", now);
    publisher
        .put_cup_race("2026-demo", "01-opener", &race_result)
        .await
        .unwrap();

    let snapshot = publisher.fetch_cups_snapshot().await.unwrap();
    let mut expected_races = BTreeMap::new();
    expected_races.insert("01-opener".to_owned(), race_result.clone());
    assert_eq!(
        snapshot.get("2026-demo"),
        Some(&RtdbCupRecord {
            config: cup_cfg,
            races: expected_races,
        })
    );

    let recorded = mock_state.patches.lock().await.clone();
    assert_eq!(recorded.len(), 4);
    for entry in &recorded {
        assert_eq!(entry.ns.as_deref(), Some(ns));
        assert_eq!(entry.auth.as_deref(), Some("owner"));
    }
    assert_eq!(recorded[0].method, "PATCH");
    assert_eq!(recorded[0].path, "/live/meta.json");
    assert_eq!(recorded[1].method, "PUT");
    assert_eq!(recorded[1].path, "/cups/2026-demo/config.json");
    assert_eq!(recorded[1].body["cupId"], "2026-demo");
    assert_eq!(recorded[2].method, "PUT");
    assert_eq!(recorded[2].path, "/cups/2026-demo/races/01-opener.json");
    assert_eq!(recorded[2].body["event"]["eventId"], "01-opener");
    assert_eq!(recorded[3].method, "GET");
    assert_eq!(recorded[3].path, "/cups.json");

    shutdown_tx.send(true).unwrap();
    handle.await.unwrap();
}

#[tokio::test]
async fn fetch_cups_snapshot_handles_null_and_omitted_empty_arrays() {
    let (bound, mock_state, shutdown_tx, handle) = spawn_mock_rtdb(None).await.unwrap();
    let config = FirebaseRtdbConfig::new(format!("http://{bound}?ns=demo"), None).unwrap();
    let publisher = FirebaseRtdbPublisher::new(config).unwrap();

    let empty = publisher.fetch_cups_snapshot().await.unwrap();
    assert_eq!(empty, BTreeMap::new());

    *mock_state.cups_response.lock().await = serde_json::json!({
        "2026-demo": {
            "config": {
                "cupId": "2026-demo",
                "title": "Demo",
                "participationPoints": 2,
                "dropWorstNRaces": 0,
                "timeTrialFirstBonus": 1
            },
            "races": {
                "01-opener": {
                    "schemaVersion": 1,
                    "event": {
                        "eventId": "01-opener",
                        "title": "Opener",
                        "trackName": "Stadium",
                        "finals": {
                            "targetGroupSize": 4,
                            "heatsPerFinal": 1,
                            "tieBreakByTimeTrialRank": true
                        }
                    },
                    "completedAt": 25_000_000
                }
            }
        }
    });

    let normalized = publisher.fetch_cups_snapshot().await.unwrap();
    let cup = normalized.get("2026-demo").expect("cup should exist");
    assert_eq!(cup.config.points_by_overall_rank, Vec::<u32>::new());
    let race = cup.races.get("01-opener").expect("race should exist");
    assert_eq!(race.time_trials, Vec::new());
    assert_eq!(race.finals, Vec::new());
    assert_eq!(race.overall_standings, Vec::new());

    shutdown_tx.send(true).unwrap();
    handle.await.unwrap();
}

#[tokio::test]
async fn put_cup_methods_validate_slugs_before_http_and_surface_http_errors() {
    let (bound, mock_state, shutdown_tx, handle) =
        spawn_mock_rtdb(Some((StatusCode::FORBIDDEN, "forbidden".to_owned())))
            .await
            .unwrap();
    let config = FirebaseRtdbConfig::new(
        format!("http://{bound}?ns=demo"),
        Some("secret-cup-token".to_owned()),
    )
    .unwrap();
    let publisher = FirebaseRtdbPublisher::new(config).unwrap();

    let bad_cfg = sample_cup_config("bad/slug");
    assert!(matches!(
        publisher.put_cup_config(&bad_cfg).await,
        Err(SinkError::InvalidConfig(_))
    ));
    let sample_res = sample_event_result("01-opener", UnixMicros::from_micros(1));
    assert!(matches!(
        publisher
            .put_cup_race("2026-demo", "bad slug", &sample_res)
            .await,
        Err(SinkError::InvalidConfig(_))
    ));
    assert!(mock_state.patches.lock().await.is_empty());

    let http_err = publisher
        .put_cup_config(&sample_cup_config("2026-demo"))
        .await
        .unwrap_err();
    assert!(matches!(
        http_err,
        SinkError::HttpStatus { status: 403, .. }
    ));
    assert!(!http_err.to_string().contains("secret-cup-token"));

    shutdown_tx.send(true).unwrap();
    handle.await.unwrap();
}

#[tokio::test]
async fn http_error_bodies_collapse_multiline_json_to_single_line() {
    let multiline = "{\n  \"error\" : \"Permission denied\"\n}\r\n".to_owned();
    let (bound, _mock_state, shutdown_tx, handle) =
        spawn_mock_rtdb(Some((StatusCode::UNAUTHORIZED, multiline)))
            .await
            .unwrap();
    let config = FirebaseRtdbConfig::new(format!("http://{bound}?ns=demo"), None).unwrap();
    let publisher = FirebaseRtdbPublisher::new(config).unwrap();

    let err = publisher
        .put_cup_config(&sample_cup_config("2026-demo"))
        .await
        .unwrap_err();
    assert!(matches!(
        &err,
        SinkError::HttpStatus { status: 401, body }
            if !body.contains('\n')
                && !body.contains('\r')
                && body == "{ \"error\" : \"Permission denied\" }"
    ));

    shutdown_tx.send(true).unwrap();
    handle.await.unwrap();
}

#[tokio::test]
async fn publisher_delete_live_root_sends_delete_with_resolved_auth() {
    let (bound, mock_state, shutdown_tx, handle) = spawn_mock_rtdb(None).await.unwrap();
    let config = FirebaseRtdbConfig::with_auth_source(
        format!("http://{bound}?ns=demo"),
        FirebaseAuthSource::StaticToken("director-id-token".to_owned()),
    )
    .unwrap();
    let publisher = FirebaseRtdbPublisher::new(config).unwrap();

    publisher.delete_live_root().await.unwrap();

    let recorded = mock_state.patches.lock().await.clone();
    assert_eq!(recorded.len(), 1);
    assert_eq!(recorded[0].method, "DELETE");
    assert_eq!(recorded[0].path, "/live.json");
    assert_eq!(recorded[0].ns.as_deref(), Some("demo"));
    assert_eq!(recorded[0].auth.as_deref(), Some("director-id-token"));

    shutdown_tx.send(true).unwrap();
    handle.await.unwrap();
}

async fn handle_mock_patch_require_fresh_token(
    State(state): State<MockRtdbState>,
    Path(file): Path<String>,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
    axum::Json(body): axum::Json<Value>,
) -> (StatusCode, String) {
    let auth = extract_auth(&headers, &query);
    state.patches.lock().await.push(RecordedPatch {
        method: "PATCH".to_owned(),
        path: format!("/live/{file}"),
        ns: query.get("ns").cloned(),
        auth: auth.clone(),
        body,
    });
    if auth.as_deref() == Some("fresh-id-after-401") {
        (StatusCode::OK, "null".to_owned())
    } else {
        (StatusCode::UNAUTHORIZED, "token expired".to_owned())
    }
}

async fn handle_mock_token_refresh() -> axum::Json<Value> {
    axum::Json(serde_json::json!({
        "id_token": "fresh-id-after-401",
        "refresh_token": "rotated-refresh",
        "expires_in": "3600"
    }))
}

async fn handle_mock_delete_cup_race_require_fresh_token(
    State(state): State<MockRtdbState>,
    Path((cup_id, race_file)): Path<(String, String)>,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
) -> (StatusCode, String) {
    let auth = extract_auth(&headers, &query);
    state.patches.lock().await.push(RecordedPatch {
        method: "DELETE".to_owned(),
        path: format!("/cups/{cup_id}/races/{race_file}"),
        ns: query.get("ns").cloned(),
        auth: auth.clone(),
        body: Value::Null,
    });
    if auth.as_deref() == Some("fresh-id-after-401") {
        (StatusCode::OK, "null".to_owned())
    } else {
        (StatusCode::UNAUTHORIZED, "token expired".to_owned())
    }
}

async fn handle_mock_delete_cup_require_fresh_token(
    State(state): State<MockRtdbState>,
    Path(cup_file): Path<String>,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
) -> (StatusCode, String) {
    let auth = extract_auth(&headers, &query);
    state.patches.lock().await.push(RecordedPatch {
        method: "DELETE".to_owned(),
        path: format!("/cups/{cup_file}"),
        ns: query.get("ns").cloned(),
        auth: auth.clone(),
        body: Value::Null,
    });
    if auth.as_deref() == Some("fresh-id-after-401") {
        (StatusCode::OK, "null".to_owned())
    } else {
        (StatusCode::UNAUTHORIZED, "token expired".to_owned())
    }
}

async fn spawn_rtdb_with_token_refresh() -> Result<
    (
        SocketAddr,
        MockRtdbState,
        watch::Sender<bool>,
        tokio::task::JoinHandle<()>,
    ),
    String,
> {
    let rtdb_state = MockRtdbState::default();
    let app = Router::new()
        .route("/live/{file}", patch(handle_mock_patch_require_fresh_token))
        .route(
            "/cups/{cup_file}",
            delete(handle_mock_delete_cup_require_fresh_token),
        )
        .route(
            "/cups/{cup_id}/races/{race_file}",
            delete(handle_mock_delete_cup_race_require_fresh_token),
        )
        .route("/v1/token", axum::routing::post(handle_mock_token_refresh))
        .with_state(rtdb_state.clone());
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
    Ok((bound, rtdb_state, shutdown_tx, handle))
}

#[tokio::test]
async fn publisher_with_refresh_token_retries_once_on_401_after_forced_refresh() {
    let (bound, rtdb_state, shutdown_tx, handle) = spawn_rtdb_with_token_refresh().await.unwrap();
    let clock = Arc::new(FakeClock::new(UnixMicros::from_micros(1_000_000)));
    let auth_source = FirebaseAuthSource::RefreshToken(FirebaseRefreshAuthConfig {
        api_key: "test-api-key".to_owned(),
        refresh_token: "initial-refresh".to_owned(),
        email: Some("director@example.com".to_owned()),
        cached_id_token: Some(CachedIdToken {
            id_token: "stale-id-token".to_owned(),
            expires_at: clock.now().saturating_add(Duration::from_secs(3600)),
        }),
        secure_token_base_url: format!("http://{bound}/v1"),
        persist_path: None,
        refresh_margin: DEFAULT_TOKEN_REFRESH_MARGIN,
    });
    let config =
        FirebaseRtdbConfig::with_auth_source(format!("http://{bound}"), auth_source).unwrap();
    let publisher = FirebaseRtdbPublisher::with_clock(config, clock).unwrap();

    publisher
        .patch_subtree(RtdbSubtree::Meta, &serde_json::json!({"active": true}))
        .await
        .unwrap();

    let recorded = rtdb_state.patches.lock().await.clone();
    assert_eq!(recorded.len(), 2);
    assert_eq!(recorded[0].auth.as_deref(), Some("stale-id-token"));
    assert_eq!(recorded[1].auth.as_deref(), Some("fresh-id-after-401"));

    shutdown_tx.send(true).unwrap();
    handle.await.unwrap();
}

#[tokio::test]
async fn delete_cup_and_delete_cup_race_send_delete_with_ns_and_auth() {
    let (bound, mock_state, shutdown_tx, handle) = spawn_mock_rtdb(None).await.unwrap();
    let config = FirebaseRtdbConfig::with_auth_source(
        format!("http://{bound}?ns=demo"),
        FirebaseAuthSource::StaticToken("director-token".to_owned()),
    )
    .unwrap();
    let publisher = FirebaseRtdbPublisher::new(config).unwrap();

    publisher
        .delete_cup_race("2026-demo", "01-opener")
        .await
        .unwrap();
    publisher.delete_cup("2026-demo").await.unwrap();

    let recorded = mock_state.patches.lock().await.clone();
    assert_eq!(recorded.len(), 2);
    assert_eq!(recorded[0].method, "DELETE");
    assert_eq!(recorded[0].path, "/cups/2026-demo/races/01-opener.json");
    assert_eq!(recorded[0].ns.as_deref(), Some("demo"));
    assert_eq!(recorded[0].auth.as_deref(), Some("director-token"));
    assert_eq!(recorded[1].method, "DELETE");
    assert_eq!(recorded[1].path, "/cups/2026-demo.json");
    assert_eq!(recorded[1].ns.as_deref(), Some("demo"));
    assert_eq!(recorded[1].auth.as_deref(), Some("director-token"));

    shutdown_tx.send(true).unwrap();
    handle.await.unwrap();
}

#[tokio::test]
async fn delete_cup_methods_reject_invalid_slugs_before_http() {
    let (bound, mock_state, shutdown_tx, handle) = spawn_mock_rtdb(None).await.unwrap();
    let config = FirebaseRtdbConfig::new(format!("http://{bound}?ns=demo"), None).unwrap();
    let publisher = FirebaseRtdbPublisher::new(config).unwrap();

    assert!(matches!(
        publisher.delete_cup_race("bad/cup", "01-opener").await,
        Err(SinkError::InvalidConfig(_))
    ));
    assert!(matches!(
        publisher.delete_cup_race("2026-demo", "bad slug").await,
        Err(SinkError::InvalidConfig(_))
    ));
    assert!(matches!(
        publisher.delete_cup("../cups").await,
        Err(SinkError::InvalidConfig(_))
    ));
    assert_eq!(mock_state.patches.lock().await.len(), 0);

    shutdown_tx.send(true).unwrap();
    handle.await.unwrap();
}

#[tokio::test]
async fn delete_cup_and_delete_cup_race_retry_once_on_401_after_forced_refresh() {
    let (bound, rtdb_state, shutdown_tx, handle) = spawn_rtdb_with_token_refresh().await.unwrap();
    let clock = Arc::new(FakeClock::new(UnixMicros::from_micros(1_000_000)));
    let auth_source = FirebaseAuthSource::RefreshToken(FirebaseRefreshAuthConfig {
        api_key: "test-api-key".to_owned(),
        refresh_token: "initial-refresh".to_owned(),
        email: Some("director@example.com".to_owned()),
        cached_id_token: Some(CachedIdToken {
            id_token: "stale-id-token".to_owned(),
            expires_at: clock.now().saturating_add(Duration::from_secs(3600)),
        }),
        secure_token_base_url: format!("http://{bound}/v1"),
        persist_path: None,
        refresh_margin: DEFAULT_TOKEN_REFRESH_MARGIN,
    });
    let config =
        FirebaseRtdbConfig::with_auth_source(format!("http://{bound}"), auth_source).unwrap();
    let publisher = FirebaseRtdbPublisher::with_clock(config, clock).unwrap();

    publisher
        .delete_cup_race("2026-demo", "01-opener")
        .await
        .unwrap();
    publisher.delete_cup("2026-demo").await.unwrap();

    let recorded = rtdb_state.patches.lock().await.clone();
    assert_eq!(recorded.len(), 3);
    assert_eq!(recorded[0].method, "DELETE");
    assert_eq!(recorded[0].path, "/cups/2026-demo/races/01-opener.json");
    assert_eq!(recorded[0].auth.as_deref(), Some("stale-id-token"));
    assert_eq!(recorded[1].method, "DELETE");
    assert_eq!(recorded[1].path, "/cups/2026-demo/races/01-opener.json");
    assert_eq!(recorded[1].auth.as_deref(), Some("fresh-id-after-401"));
    assert_eq!(recorded[2].method, "DELETE");
    assert_eq!(recorded[2].path, "/cups/2026-demo.json");
    assert_eq!(recorded[2].auth.as_deref(), Some("fresh-id-after-401"));

    shutdown_tx.send(true).unwrap();
    handle.await.unwrap();
}

#[tokio::test]
async fn has_cup_config_checks_presence_and_validates_slug() {
    let (bound, mock_state, shutdown_tx, handle) = spawn_mock_rtdb(None).await.unwrap();
    let config = FirebaseRtdbConfig::with_auth_source(
        format!("http://{bound}?ns=demo"),
        FirebaseAuthSource::StaticToken("director-token".to_owned()),
    )
    .unwrap();
    let publisher = FirebaseRtdbPublisher::new(config).unwrap();

    assert!(matches!(
        publisher.has_cup_config("bad slug!").await,
        Err(SinkError::InvalidConfig(_))
    ));
    assert!(mock_state.patches.lock().await.is_empty());

    assert!(!publisher.has_cup_config("2026-demo").await.unwrap());
    publisher
        .put_cup_config(&sample_cup_config("2026-demo"))
        .await
        .unwrap();
    assert!(publisher.has_cup_config("2026-demo").await.unwrap());

    let recorded = mock_state.patches.lock().await.clone();
    assert_eq!(recorded.len(), 3);
    assert_eq!(recorded[0].method, "GET");
    assert_eq!(recorded[0].path, "/cups/2026-demo/config.json");
    assert_eq!(recorded[0].ns.as_deref(), Some("demo"));
    assert_eq!(recorded[0].auth.as_deref(), Some("director-token"));
    assert_eq!(recorded[2].method, "GET");
    assert_eq!(recorded[2].path, "/cups/2026-demo/config.json");

    shutdown_tx.send(true).unwrap();
    handle.await.unwrap();
}
