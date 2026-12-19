#![allow(missing_docs, clippy::indexing_slicing)]

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::body::Bytes;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode, header::CONTENT_TYPE};
use axum::routing::{get, post};
use serde_json::{Value, json};
use tokio::sync::{Mutex, watch};
use vd_sinks::{
    CachedIdToken, DEFAULT_IDENTITY_TOOLKIT_BASE, DEFAULT_SECURE_TOKEN_BASE,
    DEFAULT_TOKEN_REFRESH_MARGIN, FirebaseAuthSource, FirebaseHostingInit,
    FirebaseRefreshAuthConfig, FirebaseTokenManager, ResolvedAuthToken, SinkError,
    StoredFirebaseAuth, build_hosting_init_url, build_http_client_for_url, build_refresh_token_url,
    build_sign_in_url, default_auth_store_path_from_env, delete_stored_auth, fetch_hosting_init,
    is_token_fresh, load_stored_auth, parse_expires_in_secs, resolve_stored_database_url,
    save_stored_auth_atomic, sign_in_with_email_password,
};
use vd_types::{Clock, FakeClock, UnixMicros};

#[derive(Debug, Clone)]
struct RecordedRequest {
    query: HashMap<String, String>,
    content_type: Option<String>,
    body: String,
}

#[derive(Clone)]
struct MockAuthState {
    requests: Arc<Mutex<Vec<RecordedRequest>>>,
    responses: Arc<Mutex<Vec<(StatusCode, Value)>>>,
}

impl MockAuthState {
    fn new(responses: Vec<(StatusCode, Value)>) -> Self {
        Self {
            requests: Arc::new(Mutex::new(Vec::new())),
            responses: Arc::new(Mutex::new(responses)),
        }
    }

    async fn next_response(&self) -> (StatusCode, Value) {
        let mut queue = self.responses.lock().await;
        if queue.is_empty() {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                json!({ "error": "unexpected request" }),
            );
        }
        queue.remove(0)
    }
}

async fn handle_mock_get(
    State(state): State<MockAuthState>,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
) -> (StatusCode, axum::Json<Value>) {
    let content_type = headers
        .get(CONTENT_TYPE)
        .and_then(|val| val.to_str().ok())
        .map(str::to_owned);
    state.requests.lock().await.push(RecordedRequest {
        query,
        content_type,
        body: String::new(),
    });
    let (status, body) = state.next_response().await;
    (status, axum::Json(body))
}

async fn handle_mock_post(
    State(state): State<MockAuthState>,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
    body: Bytes,
) -> (StatusCode, axum::Json<Value>) {
    let content_type = headers
        .get(CONTENT_TYPE)
        .and_then(|val| val.to_str().ok())
        .map(str::to_owned);
    state.requests.lock().await.push(RecordedRequest {
        query,
        content_type,
        body: String::from_utf8_lossy(&body).into_owned(),
    });
    let (status, body) = state.next_response().await;
    (status, axum::Json(body))
}

async fn spawn_mock_auth_server(
    responses: Vec<(StatusCode, Value)>,
) -> Result<
    (
        SocketAddr,
        MockAuthState,
        watch::Sender<bool>,
        tokio::task::JoinHandle<()>,
    ),
    String,
> {
    let state = MockAuthState::new(responses);
    let app = Router::new()
        .route("/__/firebase/init.json", get(handle_mock_get))
        .route("/v1/accounts:signInWithPassword", post(handle_mock_post))
        .route("/v1/token", post(handle_mock_post))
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

fn sample_stored_auth(expires_at: Option<UnixMicros>) -> StoredFirebaseAuth {
    StoredFirebaseAuth {
        schema_version: 1,
        api_key: "super-secret-api-key".to_owned(),
        email: "director@example.com".to_owned(),
        local_id: "uid-director-1".to_owned(),
        refresh_token: "super-secret-refresh-token".to_owned(),
        id_token: Some("super-secret-id-token".to_owned()),
        expires_at_micros: expires_at,
        hosting_url: Some("https://demo-cup.web.app".to_owned()),
        database_url: Some("https://demo-cup-default-rtdb.firebaseio.com".to_owned()),
    }
}

#[test]
fn default_constants_match_firebase_rest_contract() {
    assert_eq!(
        DEFAULT_IDENTITY_TOOLKIT_BASE,
        "https://identitytoolkit.googleapis.com/v1"
    );
    assert_eq!(
        DEFAULT_SECURE_TOKEN_BASE,
        "https://securetoken.googleapis.com/v1"
    );
    assert_eq!(DEFAULT_TOKEN_REFRESH_MARGIN, Duration::from_secs(300));
}

#[test]
fn parse_expires_in_secs_accepts_string_and_number_and_rejects_invalid() {
    assert_eq!(
        parse_expires_in_secs(&json!("3600")).unwrap(),
        Duration::from_secs(3600)
    );
    assert_eq!(
        parse_expires_in_secs(&json!(" 900 ")).unwrap(),
        Duration::from_secs(900)
    );
    assert_eq!(
        parse_expires_in_secs(&json!(1800)).unwrap(),
        Duration::from_secs(1800)
    );

    for invalid in [
        json!(null),
        json!(0),
        json!("0"),
        json!(-60),
        json!("-60"),
        json!(36.5),
        json!("abc"),
        json!(""),
        json!(true),
        json!({}),
    ] {
        assert!(
            matches!(
                parse_expires_in_secs(&invalid),
                Err(SinkError::InvalidConfig(_))
            ),
            "expected error for {invalid:?}"
        );
    }
}

#[test]
fn is_token_fresh_enforces_margin_boundary_with_fake_clock() {
    let clock = FakeClock::new(UnixMicros::from_micros(1_000_000_000));
    let margin = DEFAULT_TOKEN_REFRESH_MARGIN;
    let cached = CachedIdToken {
        id_token: "id-tok".to_owned(),
        expires_at: clock.now().saturating_add(Duration::from_secs(3600)),
    };

    assert!(!is_token_fresh(None, clock.now(), margin));
    assert!(is_token_fresh(Some(&cached), clock.now(), margin));

    clock.advance(Duration::from_secs(3299));
    assert!(is_token_fresh(Some(&cached), clock.now(), margin));

    clock.advance(Duration::from_secs(1));
    assert!(!is_token_fresh(Some(&cached), clock.now(), margin));

    clock.advance(Duration::from_secs(600));
    assert!(!is_token_fresh(Some(&cached), clock.now(), margin));
}

#[test]
fn auth_url_builders_join_paths_correctly() {
    assert_eq!(
        build_sign_in_url("https://identitytoolkit.googleapis.com/v1/", "key+1").unwrap(),
        "https://identitytoolkit.googleapis.com/v1/accounts:signInWithPassword?key=key%2B1"
    );
    assert_eq!(
        build_refresh_token_url("https://securetoken.googleapis.com/v1", "my-key").unwrap(),
        "https://securetoken.googleapis.com/v1/token?key=my-key"
    );
    assert_eq!(
        build_hosting_init_url("https://demo-cup.web.app/").unwrap(),
        "https://demo-cup.web.app/__/firebase/init.json"
    );
}

#[test]
fn auth_url_builders_reject_invalid_inputs() {
    for err in [
        build_sign_in_url("ftp://bad.host", "key"),
        build_sign_in_url("https://ok.host/v1", "   "),
        build_refresh_token_url("https://ok.host/v1", ""),
        build_hosting_init_url("not a url"),
    ] {
        assert!(matches!(err, Err(SinkError::InvalidConfig(_))));
    }
}

#[test]
fn default_auth_store_path_from_env_handles_windows_and_unix_precedence() {
    assert_eq!(
        default_auth_store_path_from_env(Some("C:\\Users\\Dir\\AppData\\Roaming"), None, None),
        Some(
            PathBuf::from("C:\\Users\\Dir\\AppData\\Roaming")
                .join("vd-cli")
                .join("firebase-auth.json")
        )
    );
    assert_eq!(
        default_auth_store_path_from_env(None, Some("/custom/xdg"), Some("/home/dir")),
        Some(
            PathBuf::from("/custom/xdg")
                .join("vd-cli")
                .join("firebase-auth.json")
        )
    );
    assert_eq!(
        default_auth_store_path_from_env(Some("  "), Some(""), Some("/home/dir")),
        Some(
            PathBuf::from("/home/dir")
                .join(".config")
                .join("vd-cli")
                .join("firebase-auth.json")
        )
    );
    assert_eq!(default_auth_store_path_from_env(None, None, None), None);
}

fn assert_redacted(text: &str, secrets: &[&str]) {
    for secret in secrets {
        assert!(!text.contains(secret), "secret leaked in: {text}");
    }
    assert!(
        text.contains("REDACTED"),
        "expected REDACTED marker in: {text}"
    );
}

#[test]
fn stored_and_refresh_types_redact_secrets_in_debug() {
    let stored = sample_stored_auth(Some(UnixMicros::from_micros(99)));
    let stored_debug = format!("{stored:?}");
    assert_redacted(
        &stored_debug,
        &[
            "super-secret-api-key",
            "super-secret-refresh-token",
            "super-secret-id-token",
        ],
    );
    assert!(
        stored_debug.contains("https://demo-cup-default-rtdb.firebaseio.com"),
        "expected database_url in debug output: {stored_debug}"
    );

    let cached = CachedIdToken {
        id_token: "super-secret-cached-id".to_owned(),
        expires_at: UnixMicros::from_micros(100),
    };
    assert_redacted(&format!("{cached:?}"), &["super-secret-cached-id"]);

    let refresh_cfg = FirebaseRefreshAuthConfig {
        api_key: "secret-cfg-api-key".to_owned(),
        refresh_token: "secret-cfg-refresh".to_owned(),
        email: Some("director@example.com".to_owned()),
        cached_id_token: Some(cached),
        secure_token_base_url: DEFAULT_SECURE_TOKEN_BASE.to_owned(),
        persist_path: None,
        refresh_margin: DEFAULT_TOKEN_REFRESH_MARGIN,
    };
    assert_redacted(
        &format!("{refresh_cfg:?}"),
        &[
            "secret-cfg-api-key",
            "secret-cfg-refresh",
            "super-secret-cached-id",
        ],
    );
}

#[test]
fn auth_source_resolved_token_and_init_redact_secrets_in_debug() {
    assert!(!FirebaseAuthSource::default().is_configured());
    let src_static = FirebaseAuthSource::StaticToken("secret-static-tok".to_owned());
    assert!(src_static.is_configured());
    assert_redacted(&format!("{src_static:?}"), &["secret-static-tok"]);

    let src_refresh = FirebaseAuthSource::RefreshToken(FirebaseRefreshAuthConfig {
        api_key: "secret-cfg-api-key".to_owned(),
        refresh_token: "secret-cfg-refresh".to_owned(),
        email: None,
        cached_id_token: None,
        secure_token_base_url: DEFAULT_SECURE_TOKEN_BASE.to_owned(),
        persist_path: None,
        refresh_margin: DEFAULT_TOKEN_REFRESH_MARGIN,
    });
    assert!(src_refresh.is_configured());
    assert_redacted(
        &format!("{src_refresh:?}"),
        &["secret-cfg-api-key", "secret-cfg-refresh"],
    );

    let bearer = ResolvedAuthToken::from_token("ya29.secret-oauth".to_owned());
    assert!(matches!(bearer, ResolvedAuthToken::Bearer(_)));
    assert_redacted(&format!("{bearer:?}"), &["ya29.secret-oauth"]);
    assert!(matches!(
        ResolvedAuthToken::from_token("owner".to_owned()),
        ResolvedAuthToken::Bearer(_)
    ));
    let id_tok = ResolvedAuthToken::from_token("jwt-secret-id".to_owned());
    assert!(matches!(id_tok, ResolvedAuthToken::QueryAuth(_)));
    assert_redacted(&format!("{id_tok:?}"), &["jwt-secret-id"]);

    let init = FirebaseHostingInit {
        api_key: "secret-init-key".to_owned(),
        database_url: Some("https://demo.firebaseio.com".to_owned()),
        project_id: Some("demo".to_owned()),
    };
    assert_redacted(&format!("{init:?}"), &["secret-init-key"]);
}

#[tokio::test]
async fn fetch_hosting_init_parses_payload_and_rejects_missing_api_key_or_error_status() {
    let (bound, _state, shutdown_tx, handle) = spawn_mock_auth_server(vec![
        (
            StatusCode::OK,
            json!({
                "apiKey": "AIzaSyTestKey",
                "databaseURL": "https://demo-cup.firebaseio.com",
                "projectId": "demo-cup"
            }),
        ),
        (StatusCode::OK, json!({ "projectId": "demo-cup" })),
        (StatusCode::NOT_FOUND, json!({ "error": "missing" })),
    ])
    .await
    .unwrap();
    let hosting_url = format!("http://{bound}");

    let init = fetch_hosting_init(&hosting_url).await.unwrap();
    assert_eq!(init.api_key, "AIzaSyTestKey");
    assert_eq!(
        init.database_url.as_deref(),
        Some("https://demo-cup.firebaseio.com")
    );
    assert_eq!(init.project_id.as_deref(), Some("demo-cup"));

    let missing_key = fetch_hosting_init(&hosting_url).await.unwrap_err();
    assert!(matches!(missing_key, SinkError::InvalidConfig(_)));

    let http_err = fetch_hosting_init(&hosting_url).await.unwrap_err();
    assert!(matches!(
        http_err,
        SinkError::HttpStatus { status: 404, .. }
    ));

    shutdown_tx.send(true).unwrap();
    handle.await.unwrap();
}

#[tokio::test]
async fn sign_in_with_email_password_succeeds_and_redacts_secrets_on_error() {
    let (bound, state, shutdown_tx, handle) = spawn_mock_auth_server(sign_in_mock_responses())
        .await
        .unwrap();
    let base_url = format!("http://{bound}/v1");
    let client = build_http_client_for_url(&base_url).unwrap();
    let clock = FakeClock::new(UnixMicros::from_micros(50_000_000));

    let auth = sign_in_with_email_password(
        &client,
        &base_url,
        "secret-api-key",
        "director@example.com",
        "bad-secret-pw",
        &clock,
    )
    .await
    .unwrap();
    assert_eq!(auth.email, "director@example.com");
    assert_eq!(auth.local_id, "local-uid-42");
    assert_eq!(auth.refresh_token, "fresh-refresh-1");
    assert_eq!(auth.id_token.as_deref(), Some("fresh-id-1"));
    assert_eq!(auth.hosting_url, None);
    assert_eq!(auth.database_url, None);
    assert_eq!(
        auth.expires_at_micros,
        Some(clock.now().saturating_add(Duration::from_secs(3600)))
    );

    let err = sign_in_with_email_password(
        &client,
        &base_url,
        "secret-api-key",
        "director@example.com",
        "bad-secret-pw",
        &clock,
    )
    .await
    .unwrap_err();
    assert!(matches!(err, SinkError::HttpStatus { status: 400, .. }));
    assert_redacted(&err.to_string(), &["bad-secret-pw", "secret-api-key"]);

    let recorded = state.requests.lock().await.clone();
    assert_eq!(recorded.len(), 2);
    assert_eq!(
        recorded[0].query.get("key").map(String::as_str),
        Some("secret-api-key")
    );
    let sent_body: Value = serde_json::from_str(&recorded[0].body).unwrap();
    assert_eq!(sent_body["returnSecureToken"], true);

    shutdown_tx.send(true).unwrap();
    handle.await.unwrap();
}

fn sign_in_mock_responses() -> Vec<(StatusCode, Value)> {
    vec![
        (
            StatusCode::OK,
            json!({
                "idToken": "fresh-id-1",
                "email": "director@example.com",
                "refreshToken": "fresh-refresh-1",
                "expiresIn": "3600",
                "localId": "local-uid-42"
            }),
        ),
        (
            StatusCode::BAD_REQUEST,
            json!({
                "error": {
                    "message": "INVALID_PASSWORD bad-secret-pw secret-api-key"
                }
            }),
        ),
    ]
}

#[test]
fn stored_auth_round_trips_and_deletes_idempotently() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("nested").join("firebase-auth.json");

    assert_eq!(load_stored_auth(&path).unwrap(), None);
    assert!(!delete_stored_auth(&path).unwrap());

    let auth = sample_stored_auth(Some(UnixMicros::from_micros(123_456)));
    save_stored_auth_atomic(&path, &auth).unwrap();

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }

    let raw_json: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(raw_json["schemaVersion"], 1);
    assert_eq!(load_stored_auth(&path).unwrap(), Some(auth));
    assert!(delete_stored_auth(&path).unwrap());
    assert!(!delete_stored_auth(&path).unwrap());
}

#[test]
fn stored_auth_rejects_bad_schema_and_empty_refresh_token() {
    let dir = tempfile::tempdir().unwrap();
    let cases = [
        (
            "bad-schema.json",
            json!({
                "schemaVersion": 99,
                "apiKey": "k",
                "email": "a@b.c",
                "localId": "u",
                "refreshToken": "r"
            }),
        ),
        (
            "empty-refresh.json",
            json!({
                "schemaVersion": 1,
                "apiKey": "k",
                "email": "a@b.c",
                "localId": "u",
                "refreshToken": "   "
            }),
        ),
    ];
    for (name, body) in cases {
        let path = dir.path().join(name);
        std::fs::write(&path, body.to_string()).unwrap();
        assert!(matches!(
            load_stored_auth(&path),
            Err(SinkError::InvalidConfig(_))
        ));
    }
}

fn refresh_mock_responses() -> Vec<(StatusCode, Value)> {
    vec![
        (
            StatusCode::OK,
            json!({
                "id_token": "id-token-v2",
                "refresh_token": "refresh-token-v2",
                "expires_in": "3600",
                "user_id": "uid-director-1"
            }),
        ),
        (
            StatusCode::OK,
            json!({
                "id_token": "id-token-v3",
                "refresh_token": "refresh-token-v3",
                "expires_in": 3600,
                "user_id": "uid-director-1"
            }),
        ),
    ]
}

fn build_test_token_manager(
    base_url: String,
    persist_path: PathBuf,
    clock: &Arc<FakeClock>,
) -> Result<FirebaseTokenManager, SinkError> {
    let client = build_http_client_for_url(&base_url)?;
    let source = FirebaseAuthSource::RefreshToken(FirebaseRefreshAuthConfig {
        api_key: "secret-api-key".to_owned(),
        refresh_token: "refresh-token-v1".to_owned(),
        email: Some("director@example.com".to_owned()),
        cached_id_token: Some(CachedIdToken {
            id_token: "id-token-v1".to_owned(),
            expires_at: clock.now().saturating_add(Duration::from_secs(3600)),
        }),
        secure_token_base_url: base_url,
        persist_path: Some(persist_path),
        refresh_margin: DEFAULT_TOKEN_REFRESH_MARGIN,
    });
    Ok(FirebaseTokenManager::new(
        source,
        client,
        Arc::clone(clock) as Arc<dyn Clock>,
    ))
}

fn assert_refresh_form_requests(recorded: &[RecordedRequest]) {
    assert_eq!(recorded.len(), 2);
    assert_eq!(
        recorded[0].content_type.as_deref(),
        Some("application/x-www-form-urlencoded")
    );
    assert_eq!(
        recorded[0].body,
        "grant_type=refresh_token&refresh_token=refresh-token-v1"
    );
    assert_eq!(
        recorded[1].body,
        "grant_type=refresh_token&refresh_token=refresh-token-v2"
    );
}

#[tokio::test]
async fn token_manager_caches_fresh_refreshes_with_form_body_persists_rotation_and_forces_refresh()
{
    let (bound, state, shutdown_tx, handle) = spawn_mock_auth_server(refresh_mock_responses())
        .await
        .unwrap();
    let clock = Arc::new(FakeClock::new(UnixMicros::from_micros(10_000_000)));
    let dir = tempfile::tempdir().unwrap();
    let persist_path = dir.path().join("firebase-auth.json");
    let initial = sample_stored_auth(Some(clock.now().saturating_add(Duration::from_secs(3600))));
    save_stored_auth_atomic(&persist_path, &initial).unwrap();

    let manager =
        build_test_token_manager(format!("http://{bound}/v1"), persist_path.clone(), &clock)
            .unwrap();
    assert!(manager.is_refreshable());
    assert_eq!(
        manager.resolve_auth_token().await.unwrap(),
        Some(ResolvedAuthToken::QueryAuth("id-token-v1".to_owned()))
    );
    assert_eq!(state.requests.lock().await.len(), 0);

    clock.advance(Duration::from_secs(3300));
    assert_eq!(
        manager.resolve_auth_token().await.unwrap(),
        Some(ResolvedAuthToken::QueryAuth("id-token-v2".to_owned()))
    );
    let persisted = load_stored_auth(&persist_path).unwrap().unwrap();
    assert_eq!(persisted.refresh_token, "refresh-token-v2");
    assert_eq!(
        persisted.hosting_url.as_deref(),
        Some("https://demo-cup.web.app")
    );
    assert_eq!(
        persisted.database_url.as_deref(),
        Some("https://demo-cup-default-rtdb.firebaseio.com")
    );

    assert_eq!(
        manager.force_refresh_auth_token().await.unwrap(),
        Some(ResolvedAuthToken::QueryAuth("id-token-v3".to_owned()))
    );
    let persisted_after_force = load_stored_auth(&persist_path).unwrap().unwrap();
    assert_eq!(persisted_after_force.refresh_token, "refresh-token-v3");
    assert_eq!(
        persisted_after_force.hosting_url.as_deref(),
        Some("https://demo-cup.web.app")
    );
    assert_eq!(
        persisted_after_force.database_url.as_deref(),
        Some("https://demo-cup-default-rtdb.firebaseio.com")
    );

    assert_refresh_form_requests(&state.requests.lock().await.clone());
    shutdown_tx.send(true).unwrap();
    handle.await.unwrap();
}

#[test]
fn stored_auth_json_roundtrip_handles_present_and_legacy_missing_database_url() {
    let dir = tempfile::tempdir().unwrap();

    let with_db_path = dir.path().join("with-db.json");
    let with_db = sample_stored_auth(Some(UnixMicros::from_micros(42)));
    save_stored_auth_atomic(&with_db_path, &with_db).unwrap();
    let with_db_json: Value =
        serde_json::from_slice(&std::fs::read(&with_db_path).unwrap()).unwrap();
    assert_eq!(
        with_db_json["databaseUrl"],
        "https://demo-cup-default-rtdb.firebaseio.com"
    );
    assert_eq!(load_stored_auth(&with_db_path).unwrap(), Some(with_db));

    let legacy_path = dir.path().join("legacy.json");
    let legacy_json = json!({
        "schemaVersion": 1,
        "apiKey": "legacy-api-key",
        "email": "director@example.com",
        "localId": "uid-legacy-1",
        "refreshToken": "legacy-refresh-token",
        "hostingUrl": "https://legacy-cup.web.app"
    });
    std::fs::write(&legacy_path, legacy_json.to_string()).unwrap();
    let loaded = load_stored_auth(&legacy_path).unwrap().unwrap();
    assert_eq!(loaded.database_url, None);
    assert_eq!(
        loaded.hosting_url.as_deref(),
        Some("https://legacy-cup.web.app")
    );

    let reserialized_path = dir.path().join("reserialized.json");
    save_stored_auth_atomic(&reserialized_path, &loaded).unwrap();
    let reserialized_json: Value =
        serde_json::from_slice(&std::fs::read(&reserialized_path).unwrap()).unwrap();
    assert!(reserialized_json.get("databaseUrl").is_none());
}

#[tokio::test]
async fn resolve_stored_database_url_returns_cached_url_without_network_io() {
    let dir = tempfile::tempdir().unwrap();
    let persist_path = dir.path().join("firebase-auth.json");
    let mut stored = sample_stored_auth(None);
    stored.hosting_url = Some("http://127.0.0.1:1".to_owned());
    stored.database_url = Some("  https://cached-cup.firebaseio.com  ".to_owned());

    let resolved = resolve_stored_database_url(&stored, Some(&persist_path))
        .await
        .unwrap();
    assert_eq!(
        resolved.as_deref(),
        Some("https://cached-cup.firebaseio.com")
    );
    assert!(!persist_path.exists());

    let mut no_urls = sample_stored_auth(None);
    no_urls.database_url = Some("   ".to_owned());
    no_urls.hosting_url = None;
    assert_eq!(
        resolve_stored_database_url(&no_urls, None).await.unwrap(),
        None
    );
}

fn lazy_discovery_mock_responses() -> Vec<(StatusCode, Value)> {
    vec![
        (
            StatusCode::OK,
            json!({
                "apiKey": "AIzaSyDiscovered",
                "databaseURL": "https://lazy-cup-default-rtdb.firebaseio.com",
                "projectId": "lazy-cup"
            }),
        ),
        (
            StatusCode::OK,
            json!({
                "id_token": "id-token-v2",
                "refresh_token": "refresh-token-v2",
                "expires_in": "3600",
                "user_id": "uid-director-1"
            }),
        ),
    ]
}

#[tokio::test]
async fn resolve_stored_database_url_lazily_fetches_caches_and_survives_token_refresh() {
    let (bound, state, shutdown_tx, handle) =
        spawn_mock_auth_server(lazy_discovery_mock_responses())
            .await
            .unwrap();
    let hosting_url = format!("http://{bound}");
    let dir = tempfile::tempdir().unwrap();
    let persist_path = dir.path().join("firebase-auth.json");

    let mut stored = sample_stored_auth(None);
    stored.hosting_url = Some(hosting_url.clone());
    stored.database_url = None;
    save_stored_auth_atomic(&persist_path, &stored).unwrap();

    let resolved = resolve_stored_database_url(&stored, Some(&persist_path))
        .await
        .unwrap();
    assert_eq!(
        resolved.as_deref(),
        Some("https://lazy-cup-default-rtdb.firebaseio.com")
    );
    let cached = load_stored_auth(&persist_path).unwrap().unwrap();
    assert_eq!(
        cached.database_url.as_deref(),
        Some("https://lazy-cup-default-rtdb.firebaseio.com")
    );
    assert_eq!(cached.hosting_url.as_deref(), Some(hosting_url.as_str()));

    let clock = Arc::new(FakeClock::new(UnixMicros::from_micros(10_000_000)));
    let manager =
        build_test_token_manager(format!("{hosting_url}/v1"), persist_path.clone(), &clock)
            .unwrap();
    let _ = manager.force_refresh_auth_token().await.unwrap();

    let after_refresh = load_stored_auth(&persist_path).unwrap().unwrap();
    assert_eq!(after_refresh.refresh_token, "refresh-token-v2");
    assert_eq!(
        after_refresh.hosting_url.as_deref(),
        Some(hosting_url.as_str())
    );
    assert_eq!(
        after_refresh.database_url.as_deref(),
        Some("https://lazy-cup-default-rtdb.firebaseio.com")
    );
    assert_eq!(state.requests.lock().await.len(), 2);

    shutdown_tx.send(true).unwrap();
    handle.await.unwrap();
}
