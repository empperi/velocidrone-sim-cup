#![allow(missing_docs, clippy::indexing_slicing)]

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::routing::{delete, get, post};
use serde_json::{Value, json};
use tempfile::tempdir;
use tokio::net::TcpListener;
use tokio::sync::{Mutex, watch};
use vd_cli::{
    AuthStatusView, Commands, CupArgs, CupCommand, LiveArgs, LiveCommand, format_auth_status,
    login_and_store_auth, read_password_env, run_auth_logout_with, run_auth_status_with,
    run_command, run_live_clear_with,
};
use vd_sinks::{
    CachedIdToken, DEFAULT_TOKEN_REFRESH_MARGIN, FirebaseAuthSource, FirebaseRefreshAuthConfig,
    FirebaseRtdbConfig, FirebaseRtdbPublisher, StoredFirebaseAuth, load_stored_auth,
    save_stored_auth_atomic,
};
use vd_types::time::{FakeClock, UnixMicros};

const MOCK_API_KEY: &str = "fake-api-key-12345";
const MOCK_PASSWORD: &str = "super-secret-director-pw";
const MOCK_REFRESH_TOKEN: &str = "fake-refresh-token-67890";
const MOCK_ID_TOKEN: &str = "fake-id-token-abcdef";
const MOCK_REFRESHED_ID_TOKEN: &str = "fake-refreshed-id-token-zyx";

#[derive(Debug, Clone)]
struct RecordedRequest {
    method: String,
    path: String,
    auth_query: Option<String>,
}

#[derive(Clone, Default)]
struct MockFirebaseState {
    requests: Arc<Mutex<Vec<RecordedRequest>>>,
    database_url: Arc<Mutex<String>>,
    sign_in_calls: Arc<Mutex<u32>>,
    token_calls: Arc<Mutex<u32>>,
}

async fn handle_hosting_init(State(state): State<MockFirebaseState>) -> (StatusCode, String) {
    let db_url = state.database_url.lock().await.clone();
    let payload = json!({
        "apiKey": MOCK_API_KEY,
        "databaseURL": db_url,
        "projectId": "demo-project",
    });
    (StatusCode::OK, payload.to_string())
}

async fn handle_sign_in(
    State(state): State<MockFirebaseState>,
    Query(query): Query<HashMap<String, String>>,
    axum::Json(body): axum::Json<Value>,
) -> (StatusCode, String) {
    *state.sign_in_calls.lock().await += 1;
    if query.get("key").map(String::as_str) != Some(MOCK_API_KEY) {
        return (
            StatusCode::BAD_REQUEST,
            json!({"error": {"message": "API_KEY_INVALID"}}).to_string(),
        );
    }
    if body["password"] != MOCK_PASSWORD || body["returnSecureToken"] != true {
        return (
            StatusCode::BAD_REQUEST,
            json!({"error": {"message": "INVALID_PASSWORD"}}).to_string(),
        );
    }
    let email = body["email"].as_str().unwrap_or("director@example.com");
    let response = json!({
        "idToken": MOCK_ID_TOKEN,
        "refreshToken": MOCK_REFRESH_TOKEN,
        "expiresIn": "3600",
        "localId": "uid-director-1",
        "email": email,
    });
    (StatusCode::OK, response.to_string())
}

async fn handle_refresh_token(
    State(state): State<MockFirebaseState>,
    Query(query): Query<HashMap<String, String>>,
    body: String,
) -> (StatusCode, String) {
    *state.token_calls.lock().await += 1;
    if query.get("key").map(String::as_str) != Some(MOCK_API_KEY) {
        return (
            StatusCode::BAD_REQUEST,
            json!({"error": {"message": "API_KEY_INVALID"}}).to_string(),
        );
    }
    if !body.contains("grant_type=refresh_token") || !body.contains(MOCK_REFRESH_TOKEN) {
        return (
            StatusCode::BAD_REQUEST,
            json!({"error": {"message": "INVALID_REFRESH_TOKEN"}}).to_string(),
        );
    }
    let response = json!({
        "id_token": MOCK_REFRESHED_ID_TOKEN,
        "refresh_token": "rotated-refresh-token",
        "expires_in": "3600",
        "user_id": "uid-director-1",
    });
    (StatusCode::OK, response.to_string())
}

async fn handle_live_delete(
    State(state): State<MockFirebaseState>,
    Query(query): Query<HashMap<String, String>>,
) -> (StatusCode, String) {
    state.requests.lock().await.push(RecordedRequest {
        method: "DELETE".to_owned(),
        path: "/live.json".to_owned(),
        auth_query: query.get("auth").cloned(),
    });
    (StatusCode::OK, "null".to_owned())
}

async fn handle_cups_get(
    State(state): State<MockFirebaseState>,
    Query(query): Query<HashMap<String, String>>,
) -> (StatusCode, String) {
    state.requests.lock().await.push(RecordedRequest {
        method: "GET".to_owned(),
        path: "/cups.json".to_owned(),
        auth_query: query.get("auth").cloned(),
    });
    (StatusCode::OK, "null".to_owned())
}

async fn spawn_mock_firebase() -> anyhow::Result<(
    SocketAddr,
    MockFirebaseState,
    watch::Sender<bool>,
    tokio::task::JoinHandle<()>,
)> {
    let state = MockFirebaseState::default();
    let app = Router::new()
        .route("/__/firebase/init.json", get(handle_hosting_init))
        .route("/v1/accounts:signInWithPassword", post(handle_sign_in))
        .route("/v1/token", post(handle_refresh_token))
        .route("/live.json", delete(handle_live_delete))
        .route("/cups.json", get(handle_cups_get))
        .with_state(state.clone());
    let addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0);
    let listener = TcpListener::bind(addr).await?;
    let bound = listener.local_addr()?;
    *state.database_url.lock().await = format!("http://{bound}?ns=demo");
    let (stop_tx, mut stop_rx) = watch::channel(false);
    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app)
            .with_graceful_shutdown(async move {
                let _ = stop_rx.wait_for(|stop| *stop).await;
            })
            .await;
    });
    Ok((bound, state, stop_tx, handle))
}

#[test]
fn read_password_env_validates_missing_and_empty_values() {
    let ok = read_password_env("PW_ENV", |key| {
        (key == "PW_ENV").then(|| "my-secret".to_owned())
    })
    .expect("valid password env");
    assert_eq!(ok, "my-secret");

    assert!(read_password_env("MISSING_PW", |_| None).is_err());
    assert!(read_password_env("EMPTY_PW", |_| Some("   ".to_owned())).is_err());
}

#[test]
fn format_auth_status_reports_state_without_leaking_secrets() {
    let now = UnixMicros::from_micros(10_000_000_000);
    let stored = StoredFirebaseAuth {
        schema_version: 1,
        api_key: MOCK_API_KEY.to_owned(),
        email: "director@example.com".to_owned(),
        local_id: "uid-1".to_owned(),
        refresh_token: MOCK_REFRESH_TOKEN.to_owned(),
        id_token: Some(MOCK_ID_TOKEN.to_owned()),
        expires_at_micros: Some(now.saturating_add(Duration::from_secs(1800))),
        hosting_url: Some("https://cup.example.com".to_owned()),
        database_url: Some("https://cup-default-rtdb.example.com".to_owned()),
    };
    let output = format_auth_status(&AuthStatusView {
        auth_source: FirebaseAuthSource::RefreshToken(FirebaseRefreshAuthConfig {
            api_key: MOCK_API_KEY.to_owned(),
            refresh_token: MOCK_REFRESH_TOKEN.to_owned(),
            email: Some("director@example.com".to_owned()),
            cached_id_token: Some(CachedIdToken {
                id_token: MOCK_ID_TOKEN.to_owned(),
                expires_at: now.saturating_add(Duration::from_secs(1800)),
            }),
            secure_token_base_url: "http://127.0.0.1/v1".to_owned(),
            persist_path: Some("/tmp/auth.json".into()),
            refresh_margin: DEFAULT_TOKEN_REFRESH_MARGIN,
        }),
        auth_file_path: Some("/tmp/auth.json".into()),
        stored_auth: Some(stored),
        now,
        auth_env_name: "VD_FIREBASE_AUTH".to_owned(),
    });
    assert!(output.contains("stored refresh token"));
    assert!(output.contains("director@example.com"));
    assert!(output.contains("Hosting URL: https://cup.example.com"));
    assert!(output.contains("RTDB URL: https://cup-default-rtdb.example.com"));
    assert!(output.contains("fresh"));
    assert!(!output.contains(MOCK_API_KEY));
    assert!(!output.contains(MOCK_REFRESH_TOKEN));
    assert!(!output.contains(MOCK_ID_TOKEN));
}

#[test]
fn format_auth_status_omits_url_lines_when_absent() {
    let now = UnixMicros::from_micros(10_000_000_000);
    let stored = StoredFirebaseAuth {
        schema_version: 1,
        api_key: MOCK_API_KEY.to_owned(),
        email: "director@example.com".to_owned(),
        local_id: "uid-1".to_owned(),
        refresh_token: MOCK_REFRESH_TOKEN.to_owned(),
        id_token: None,
        expires_at_micros: None,
        hosting_url: None,
        database_url: None,
    };
    let output = format_auth_status(&AuthStatusView {
        auth_source: FirebaseAuthSource::None,
        auth_file_path: Some("/tmp/auth.json".into()),
        stored_auth: Some(stored),
        now,
        auth_env_name: "VD_FIREBASE_AUTH".to_owned(),
    });
    assert!(!output.contains("Hosting URL:"));
    assert!(!output.contains("RTDB URL:"));
}

#[tokio::test]
async fn login_status_and_logout_roundtrip_against_mock_firebase() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let auth_file = dir.path().join("firebase-auth.json");
    let (bound, mock_state, stop_tx, handle) = spawn_mock_firebase().await?;
    let base_url = format!("http://{bound}/v1");
    let hosting_url = format!("http://{bound}");
    let clock = FakeClock::new(UnixMicros::from_micros(2_000_000_000_000_000));

    let stored = login_and_store_auth(
        &base_url,
        Some(&hosting_url),
        None,
        "director@example.com",
        MOCK_PASSWORD,
        &auth_file,
        &clock,
    )
    .await?;
    let expected_db_url = format!("http://{bound}?ns=demo");
    assert_eq!(stored.api_key, MOCK_API_KEY);
    assert_eq!(stored.refresh_token, MOCK_REFRESH_TOKEN);
    assert_eq!(stored.hosting_url.as_deref(), Some(hosting_url.as_str()));
    assert_eq!(
        stored.database_url.as_deref(),
        Some(expected_db_url.as_str())
    );
    assert_eq!(*mock_state.sign_in_calls.lock().await, 1);

    let loaded = load_stored_auth(&auth_file)?.expect("stored file must exist");
    assert_eq!(loaded.email, "director@example.com");
    assert_eq!(
        loaded.database_url.as_deref(),
        Some(expected_db_url.as_str())
    );

    let status = run_auth_status_with(Some(&auth_file), None, &clock).await?;
    assert!(status.contains("director@example.com"));
    assert!(status.contains(&format!("Hosting URL: {hosting_url}")));
    assert!(status.contains(&format!("RTDB URL: {expected_db_url}")));
    assert!(!status.contains(MOCK_API_KEY));
    assert!(!status.contains(MOCK_REFRESH_TOKEN));
    assert!(!status.contains(MOCK_ID_TOKEN));
    assert!(!status.contains(MOCK_PASSWORD));

    let removed_first = run_auth_logout_with(Some(&auth_file), None)?;
    assert!(removed_first);
    let removed_second = run_auth_logout_with(Some(&auth_file), None)?;
    assert!(!removed_second);
    assert!(!auth_file.exists());

    let _ = stop_tx.send(true);
    let _ = handle.await;
    Ok(())
}

fn build_expiring_refresh_fixture(
    auth_file: &std::path::Path,
    bound: SocketAddr,
    now: UnixMicros,
) -> anyhow::Result<FirebaseRtdbConfig> {
    let stored = StoredFirebaseAuth {
        schema_version: 1,
        api_key: MOCK_API_KEY.to_owned(),
        email: "director@example.com".to_owned(),
        local_id: "uid-1".to_owned(),
        refresh_token: MOCK_REFRESH_TOKEN.to_owned(),
        id_token: Some(MOCK_ID_TOKEN.to_owned()),
        expires_at_micros: Some(now),
        hosting_url: None,
        database_url: None,
    };
    save_stored_auth_atomic(auth_file, &stored)?;
    let refresh_source = FirebaseAuthSource::RefreshToken(FirebaseRefreshAuthConfig {
        api_key: MOCK_API_KEY.to_owned(),
        refresh_token: MOCK_REFRESH_TOKEN.to_owned(),
        email: Some("director@example.com".to_owned()),
        cached_id_token: Some(CachedIdToken {
            id_token: MOCK_ID_TOKEN.to_owned(),
            expires_at: now,
        }),
        secure_token_base_url: format!("http://{bound}/v1"),
        persist_path: Some(auth_file.to_path_buf()),
        refresh_margin: DEFAULT_TOKEN_REFRESH_MARGIN,
    });
    Ok(FirebaseRtdbConfig::with_auth_source(
        format!("http://{bound}?ns=demo"),
        refresh_source,
    )?)
}

#[tokio::test]
async fn live_clear_and_cup_list_work_with_refresh_token_source() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let auth_file = dir.path().join("firebase-auth.json");
    let (bound, mock_state, stop_tx, handle) = spawn_mock_firebase().await?;
    let now = UnixMicros::from_micros(2_000_000_000_000_000);
    let clock = Arc::new(FakeClock::new(now));
    let cfg = build_expiring_refresh_fixture(&auth_file, bound, now)?;
    let publisher = FirebaseRtdbPublisher::with_clock(cfg, clock)?;

    run_live_clear_with(&publisher).await?;
    assert_eq!(*mock_state.token_calls.lock().await, 1);

    let updated = load_stored_auth(&auth_file)?.expect("auth file should still exist");
    assert_eq!(updated.refresh_token, "rotated-refresh-token");

    let db_url = format!("http://{bound}?ns=demo");
    run_command(Commands::Live(LiveArgs {
        command: LiveCommand::Clear {
            firebase_url: Some(db_url.clone()),
            auth_file: Some(auth_file.clone()),
            config: None,
        },
    }))
    .await?;
    run_command(Commands::Cup(CupArgs {
        command: CupCommand::List {
            firebase_url: Some(db_url),
            auth_file: Some(auth_file),
            config: None,
        },
    }))
    .await?;

    let requests = mock_state.requests.lock().await.clone();
    assert_eq!(requests.len(), 3);
    assert_eq!(requests[0].method, "DELETE");
    assert_eq!(requests[0].path, "/live.json");
    assert_eq!(
        requests[0].auth_query.as_deref(),
        Some(MOCK_REFRESHED_ID_TOKEN)
    );
    assert_eq!(requests[1].method, "DELETE");
    assert_eq!(requests[1].path, "/live.json");
    assert_eq!(requests[2].method, "GET");
    assert_eq!(requests[2].path, "/cups.json");

    let _ = stop_tx.send(true);
    let _ = handle.await;
    Ok(())
}

fn write_fresh_auth_fixture(
    auth_file: &std::path::Path,
    hosting_url: Option<String>,
    database_url: Option<String>,
) -> anyhow::Result<()> {
    let far_future = UnixMicros::from_micros(9_000_000_000_000_000);
    save_stored_auth_atomic(
        auth_file,
        &StoredFirebaseAuth {
            schema_version: 1,
            api_key: MOCK_API_KEY.to_owned(),
            email: "director@example.com".to_owned(),
            local_id: "uid-1".to_owned(),
            refresh_token: MOCK_REFRESH_TOKEN.to_owned(),
            id_token: Some(MOCK_ID_TOKEN.to_owned()),
            expires_at_micros: Some(far_future),
            hosting_url,
            database_url,
        },
    )?;
    Ok(())
}

async fn run_cup_list_and_live_clear_no_url(auth_file: &std::path::Path) -> anyhow::Result<()> {
    run_command(Commands::Cup(CupArgs {
        command: CupCommand::List {
            firebase_url: None,
            auth_file: Some(auth_file.to_path_buf()),
            config: None,
        },
    }))
    .await?;
    run_command(Commands::Live(LiveArgs {
        command: LiveCommand::Clear {
            firebase_url: None,
            auth_file: Some(auth_file.to_path_buf()),
            config: None,
        },
    }))
    .await
}

#[tokio::test]
async fn cup_list_and_live_clear_use_stored_database_url_without_flag() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let (bound, mock_state, stop_tx, handle) = spawn_mock_firebase().await?;
    let expected_db_url = format!("http://{bound}?ns=demo");
    let auth_path = dir.path().join("auth-direct.json");
    write_fresh_auth_fixture(&auth_path, None, Some(expected_db_url))?;

    run_cup_list_and_live_clear_no_url(&auth_path).await?;

    let requests = mock_state.requests.lock().await.clone();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0].method, "GET");
    assert_eq!(requests[0].path, "/cups.json");
    assert_eq!(requests[1].method, "DELETE");
    assert_eq!(requests[1].path, "/live.json");

    let _ = stop_tx.send(true);
    let _ = handle.await;
    Ok(())
}

#[tokio::test]
async fn cup_list_and_live_clear_lazily_discover_and_persist_database_url() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let (bound, mock_state, stop_tx, handle) = spawn_mock_firebase().await?;
    let expected_db_url = format!("http://{bound}?ns=demo");
    let auth_path = dir.path().join("auth-lazy.json");
    write_fresh_auth_fixture(&auth_path, Some(format!("http://{bound}")), None)?;

    run_cup_list_and_live_clear_no_url(&auth_path).await?;

    let persisted = load_stored_auth(&auth_path)?.expect("lazy auth file must exist");
    assert_eq!(
        persisted.database_url.as_deref(),
        Some(expected_db_url.as_str())
    );

    let requests = mock_state.requests.lock().await.clone();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0].method, "GET");
    assert_eq!(requests[0].path, "/cups.json");
    assert_eq!(requests[1].method, "DELETE");
    assert_eq!(requests[1].path, "/live.json");

    let _ = stop_tx.send(true);
    let _ = handle.await;
    Ok(())
}
