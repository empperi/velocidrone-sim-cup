//! Firebase Auth REST helpers, atomic credential persistence, and automatic ID token refresh.

use std::ffi::OsString;
use std::fmt;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;
use url::Url;
use vd_types::time::{Clock, UnixMicros};

use crate::error::SinkError;
use crate::firebase::{build_http_client_for_url, collapse_whitespace, parse_http_base_url};

/// Default Firebase Identity Toolkit REST API base URL.
pub const DEFAULT_IDENTITY_TOOLKIT_BASE: &str = "https://identitytoolkit.googleapis.com/v1";

/// Default Firebase Secure Token REST API base URL.
pub const DEFAULT_SECURE_TOKEN_BASE: &str = "https://securetoken.googleapis.com/v1";

/// Default safety margin before ID token expiry when proactive refresh triggers (`300s`).
pub const DEFAULT_TOKEN_REFRESH_MARGIN: Duration = Duration::from_secs(300);

const AUTH_STORE_SCHEMA_VERSION: u32 = 1;
const AUTH_STORE_DIR_NAME: &str = "vd-cli";
const AUTH_STORE_FILE_NAME: &str = "firebase-auth.json";

static NEXT_AUTH_TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// Persisted Firebase Auth session stored on disk for a Race Director workstation.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredFirebaseAuth {
    /// Storage schema version (must equal `1`).
    pub schema_version: u32,
    /// Firebase Web API key used for token refreshes (redacted in `Debug` output).
    pub api_key: String,
    /// Signed-in account email address.
    pub email: String,
    /// Firebase Auth user UID (`localId`).
    pub local_id: String,
    /// Long-lived Firebase Auth refresh token (redacted in `Debug` output).
    pub refresh_token: String,
    /// Most recently issued ID token, if cached (redacted in `Debug` output).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id_token: Option<String>,
    /// Expiration timestamp of `id_token`, if known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at_micros: Option<UnixMicros>,
    /// Firebase Hosting URL used to discover project settings during login, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hosting_url: Option<String>,
    /// Firebase Realtime Database URL discovered during login or resolved lazily, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub database_url: Option<String>,
}

impl fmt::Debug for StoredFirebaseAuth {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("StoredFirebaseAuth")
            .field("schema_version", &self.schema_version)
            .field("api_key", &"[REDACTED]")
            .field("email", &self.email)
            .field("local_id", &self.local_id)
            .field("refresh_token", &"[REDACTED]")
            .field("id_token", &self.id_token.as_ref().map(|_| "[REDACTED]"))
            .field("expires_at_micros", &self.expires_at_micros)
            .field("hosting_url", &self.hosting_url)
            .field("database_url", &self.database_url)
            .finish()
    }
}

/// Cached Firebase Auth ID token paired with its expiration timestamp.
#[derive(Clone, PartialEq, Eq)]
pub struct CachedIdToken {
    /// Short-lived Firebase Auth ID token JWT (redacted in `Debug` output).
    pub id_token: String,
    /// Expiration timestamp computed from the token server's `expires_in` response.
    pub expires_at: UnixMicros,
}

impl fmt::Debug for CachedIdToken {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CachedIdToken")
            .field("id_token", &"[REDACTED]")
            .field("expires_at", &self.expires_at)
            .finish()
    }
}

/// Configuration for automatic refresh-token authentication against Firebase Secure Token API.
#[derive(Clone, PartialEq, Eq)]
pub struct FirebaseRefreshAuthConfig {
    /// Firebase Web API key (redacted in `Debug` output).
    pub api_key: String,
    /// Long-lived Firebase Auth refresh token (redacted in `Debug` output).
    pub refresh_token: String,
    /// Optional account email recorded alongside refreshed credentials.
    pub email: Option<String>,
    /// Optional cached ID token to reuse while still fresh.
    pub cached_id_token: Option<CachedIdToken>,
    /// Base URL for Firebase Secure Token API (defaults to [`DEFAULT_SECURE_TOKEN_BASE`]).
    pub secure_token_base_url: String,
    /// Optional credential file updated atomically after successful token refresh.
    pub persist_path: Option<PathBuf>,
    /// Lead time before token expiry when a proactive refresh occurs.
    pub refresh_margin: Duration,
}

impl fmt::Debug for FirebaseRefreshAuthConfig {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("FirebaseRefreshAuthConfig")
            .field("api_key", &"[REDACTED]")
            .field("refresh_token", &"[REDACTED]")
            .field("email", &self.email)
            .field("cached_id_token", &self.cached_id_token)
            .field("secure_token_base_url", &self.secure_token_base_url)
            .field("persist_path", &self.persist_path)
            .field("refresh_margin", &self.refresh_margin)
            .finish()
    }
}

/// Authentication strategy used by [`crate::firebase::FirebaseRtdbPublisher`].
#[derive(Clone, Default, PartialEq, Eq)]
pub enum FirebaseAuthSource {
    /// Send unauthenticated RTDB requests.
    #[default]
    None,
    /// Send a fixed token (`owner`, `ya29.*`, ID token, or legacy secret).
    StaticToken(String),
    /// Automatically exchange and refresh a Firebase Auth refresh token.
    RefreshToken(FirebaseRefreshAuthConfig),
}

impl FirebaseAuthSource {
    /// Returns `true` when an authentication credential or refresh configuration is present.
    pub const fn is_configured(&self) -> bool {
        !matches!(self, Self::None)
    }
}

impl fmt::Debug for FirebaseAuthSource {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::None => formatter.write_str("None"),
            Self::StaticToken(_) => formatter
                .debug_tuple("StaticToken")
                .field(&"[REDACTED]")
                .finish(),
            Self::RefreshToken(cfg) => formatter.debug_tuple("RefreshToken").field(cfg).finish(),
        }
    }
}

/// Resolved per-request credential format for Firebase RTDB REST calls.
#[derive(Clone, PartialEq, Eq)]
pub enum ResolvedAuthToken {
    /// Sent as `Authorization: Bearer <token>` (`"owner"` or `"ya29."`-prefixed `OAuth2` tokens).
    Bearer(String),
    /// Sent as `?auth=<token>` (Firebase Auth ID tokens or legacy database secrets).
    QueryAuth(String),
}

impl ResolvedAuthToken {
    /// Classifies `token` into [`Self::Bearer`] (`"owner"` or `ya29.*`) or [`Self::QueryAuth`].
    pub fn from_token(token: String) -> Self {
        if token == "owner" || token.starts_with("ya29.") {
            Self::Bearer(token)
        } else {
            Self::QueryAuth(token)
        }
    }
}

impl fmt::Debug for ResolvedAuthToken {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Bearer(_) => formatter
                .debug_tuple("Bearer")
                .field(&"[REDACTED]")
                .finish(),
            Self::QueryAuth(_) => formatter
                .debug_tuple("QueryAuth")
                .field(&"[REDACTED]")
                .finish(),
        }
    }
}

/// Project configuration discovered from Firebase Hosting's `/__/firebase/init.json`.
#[derive(Clone, PartialEq, Eq)]
pub struct FirebaseHostingInit {
    /// Firebase Web API key (redacted in `Debug` output).
    pub api_key: String,
    /// Optional Realtime Database URL configured for the project.
    pub database_url: Option<String>,
    /// Optional Firebase project ID.
    pub project_id: Option<String>,
}

impl fmt::Debug for FirebaseHostingInit {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("FirebaseHostingInit")
            .field("api_key", &"[REDACTED]")
            .field("database_url", &self.database_url)
            .field("project_id", &self.project_id)
            .finish()
    }
}

/// Parses a Firebase `expiresIn` / `expires_in` JSON value (string or integer seconds) into a
/// positive [`Duration`].
pub fn parse_expires_in_secs(raw: &serde_json::Value) -> Result<Duration, SinkError> {
    let secs = match raw {
        serde_json::Value::Number(num) => num.as_u64(),
        serde_json::Value::String(text) => text.trim().parse::<u64>().ok(),
        _ => None,
    };
    let Some(seconds) = secs.filter(|val| *val > 0) else {
        return Err(SinkError::InvalidConfig(
            "Firebase token expires_in must be a positive integer number of seconds".to_owned(),
        ));
    };
    Ok(Duration::from_secs(seconds))
}

/// Returns `true` when `cached` exists and remains valid strictly beyond `now + margin`.
pub fn is_token_fresh(cached: Option<&CachedIdToken>, now: UnixMicros, margin: Duration) -> bool {
    let Some(token) = cached else {
        return false;
    };
    token.expires_at > now && token.expires_at.elapsed_since(now).as_duration() > margin
}

/// Builds the Identity Toolkit email/password sign-in endpoint URL with the `key` query parameter.
pub fn build_sign_in_url(base_url: &str, api_key: &str) -> Result<String, SinkError> {
    build_keyed_auth_url(base_url, "accounts:signInWithPassword", api_key)
}

/// Builds the Secure Token refresh endpoint URL with the `key` query parameter.
pub fn build_refresh_token_url(base_url: &str, api_key: &str) -> Result<String, SinkError> {
    build_keyed_auth_url(base_url, "token", api_key)
}

/// Builds the Firebase Hosting auto-init endpoint URL (`/__/firebase/init.json`).
pub fn build_hosting_init_url(hosting_url: &str) -> Result<String, SinkError> {
    let mut parsed = parse_http_base_url(hosting_url, "hosting_url")?;
    parsed.set_path("/__/firebase/init.json");
    parsed.set_query(None);
    parsed.set_fragment(None);
    Ok(parsed.to_string())
}

/// Resolves the default credential store path from explicit environment variable values.
///
/// Precedence: `appdata` (`<APPDATA>/vd-cli/firebase-auth.json`), then `xdg_config_home`
/// (`<XDG_CONFIG_HOME>/vd-cli/firebase-auth.json`), then `home`
/// (`<HOME>/.config/vd-cli/firebase-auth.json`).
pub fn default_auth_store_path_from_env(
    appdata: Option<&str>,
    xdg_config_home: Option<&str>,
    home: Option<&str>,
) -> Option<PathBuf> {
    if let Some(dir) = non_empty_trimmed(appdata) {
        return Some(
            PathBuf::from(dir)
                .join(AUTH_STORE_DIR_NAME)
                .join(AUTH_STORE_FILE_NAME),
        );
    }
    if let Some(dir) = non_empty_trimmed(xdg_config_home) {
        return Some(
            PathBuf::from(dir)
                .join(AUTH_STORE_DIR_NAME)
                .join(AUTH_STORE_FILE_NAME),
        );
    }
    non_empty_trimmed(home).map(|dir| {
        PathBuf::from(dir)
            .join(".config")
            .join(AUTH_STORE_DIR_NAME)
            .join(AUTH_STORE_FILE_NAME)
    })
}

/// Fetches Firebase project settings from `<hosting_url>/__/firebase/init.json`.
pub async fn fetch_hosting_init(hosting_url: &str) -> Result<FirebaseHostingInit, SinkError> {
    let url = build_hosting_init_url(hosting_url)?;
    let client = build_http_client_for_url(&url)?;
    let response = client
        .get(url)
        .send()
        .await
        .map_err(|err| SinkError::Http(err.without_url()))?;
    let body = read_success_json(response, &[]).await?;
    parse_hosting_init_json(&body)
}

/// Resolves the RTDB `databaseUrl` for a stored auth session, lazily fetching
/// `<hosting_url>/__/firebase/init.json` and caching the result when absent.
pub async fn resolve_stored_database_url(
    stored: &StoredFirebaseAuth,
    persist_path: Option<&Path>,
) -> Result<Option<String>, SinkError> {
    if let Some(url) = non_empty_trimmed(stored.database_url.as_deref()) {
        return Ok(Some(url.to_owned()));
    }
    let Some(hosting_url) = non_empty_trimmed(stored.hosting_url.as_deref()) else {
        return Ok(None);
    };
    let init = fetch_hosting_init(hosting_url).await?;
    let Some(url) = non_empty_trimmed(init.database_url.as_deref()).map(str::to_owned) else {
        return Ok(None);
    };
    persist_database_url_best_effort(stored, &url, persist_path);
    Ok(Some(url))
}

/// Signs in via Firebase Identity Toolkit email/password REST API and returns a persistable
/// [`StoredFirebaseAuth`] session.
pub async fn sign_in_with_email_password(
    client: &reqwest::Client,
    base_url: &str,
    api_key: &str,
    email: &str,
    password: &str,
    clock: &dyn Clock,
) -> Result<StoredFirebaseAuth, SinkError> {
    let trimmed_key = require_non_empty(api_key, "Firebase API key must not be empty")?;
    let trimmed_email = require_non_empty(email, "email must not be empty")?;
    if password.is_empty() {
        return Err(SinkError::InvalidConfig(
            "password must not be empty".to_owned(),
        ));
    }
    let url = build_sign_in_url(base_url, trimmed_key)?;
    let payload = serde_json::json!({
        "email": trimmed_email,
        "password": password,
        "returnSecureToken": true,
    });
    let response = client
        .post(url)
        .json(&payload)
        .send()
        .await
        .map_err(|err| SinkError::Http(err.without_url()))?;
    let json = read_success_json(response, &[trimmed_key, password]).await?;
    parse_sign_in_response(&json, trimmed_key, trimmed_email, clock.now())
}

/// Atomically writes `auth` to `path` via a sibling temp file, `sync_all`, and rename.
/// On Unix platforms, the created file permissions are restricted to `0o600`.
pub fn save_stored_auth_atomic(path: &Path, auth: &StoredFirebaseAuth) -> Result<(), SinkError> {
    validate_stored_auth(auth)?;
    let bytes = serde_json::to_vec_pretty(auth)?;
    write_secret_bytes_atomic(path, &bytes)
}

/// Loads and validates a persisted [`StoredFirebaseAuth`] file, returning `Ok(None)` when absent.
pub fn load_stored_auth(path: &Path) -> Result<Option<StoredFirebaseAuth>, SinkError> {
    let bytes = match std::fs::read(path) {
        Ok(data) => data,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(SinkError::Io(err)),
    };
    let auth: StoredFirebaseAuth = serde_json::from_slice(&bytes)?;
    validate_stored_auth(&auth)?;
    Ok(Some(auth))
}

/// Removes the persisted credential file at `path` idempotently.
/// Returns `true` if a file was deleted, or `false` if it did not exist.
pub fn delete_stored_auth(path: &Path) -> Result<bool, SinkError> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(true),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(err) => Err(SinkError::Io(err)),
    }
}

/// Concurrency-safe Firebase Auth token provider that caches fresh ID tokens and refreshes
/// expiring tokens via the Secure Token REST API.
#[derive(Clone)]
pub struct FirebaseTokenManager {
    source: Arc<Mutex<FirebaseAuthSource>>,
    refreshable: bool,
    client: reqwest::Client,
    clock: Arc<dyn Clock>,
}

impl fmt::Debug for FirebaseTokenManager {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("FirebaseTokenManager")
            .field("refreshable", &self.refreshable)
            .finish_non_exhaustive()
    }
}

impl FirebaseTokenManager {
    /// Creates a new [`FirebaseTokenManager`] backed by `source`, `client`, and `clock`.
    pub fn new(source: FirebaseAuthSource, client: reqwest::Client, clock: Arc<dyn Clock>) -> Self {
        let refreshable = matches!(source, FirebaseAuthSource::RefreshToken(_));
        Self {
            source: Arc::new(Mutex::new(source)),
            refreshable,
            client,
            clock,
        }
    }

    /// Returns `true` when this manager can exchange a refresh token for fresh ID tokens.
    pub const fn is_refreshable(&self) -> bool {
        self.refreshable
    }

    /// Returns the active request credential, reusing a fresh cached ID token without network I/O
    /// or exchanging the refresh token when expired or within the refresh margin.
    pub async fn resolve_auth_token(&self) -> Result<Option<ResolvedAuthToken>, SinkError> {
        let mut guard = self.source.lock().await;
        match &mut *guard {
            FirebaseAuthSource::None => Ok(None),
            FirebaseAuthSource::StaticToken(token) => {
                Ok(Some(ResolvedAuthToken::from_token(token.clone())))
            }
            FirebaseAuthSource::RefreshToken(cfg) => {
                resolve_refresh_config(&self.client, self.clock.as_ref(), cfg, false).await
            }
        }
    }

    /// Forces a refresh-token exchange when configured with [`FirebaseAuthSource::RefreshToken`].
    pub async fn force_refresh_auth_token(&self) -> Result<Option<ResolvedAuthToken>, SinkError> {
        let mut guard = self.source.lock().await;
        match &mut *guard {
            FirebaseAuthSource::None => Ok(None),
            FirebaseAuthSource::StaticToken(token) => {
                Ok(Some(ResolvedAuthToken::from_token(token.clone())))
            }
            FirebaseAuthSource::RefreshToken(cfg) => {
                resolve_refresh_config(&self.client, self.clock.as_ref(), cfg, true).await
            }
        }
    }
}

async fn resolve_refresh_config(
    client: &reqwest::Client,
    clock: &dyn Clock,
    cfg: &mut FirebaseRefreshAuthConfig,
    force: bool,
) -> Result<Option<ResolvedAuthToken>, SinkError> {
    let now = clock.now();
    if !force
        && is_token_fresh(cfg.cached_id_token.as_ref(), now, cfg.refresh_margin)
        && let Some(cached) = &cfg.cached_id_token
    {
        return Ok(Some(ResolvedAuthToken::from_token(cached.id_token.clone())));
    }
    let token = exchange_refresh_token(client, clock, cfg).await?;
    Ok(Some(ResolvedAuthToken::from_token(token)))
}

async fn exchange_refresh_token(
    client: &reqwest::Client,
    clock: &dyn Clock,
    cfg: &mut FirebaseRefreshAuthConfig,
) -> Result<String, SinkError> {
    let url = build_refresh_token_url(&cfg.secure_token_base_url, &cfg.api_key)?;
    let form_body = encode_refresh_form_body(&cfg.refresh_token);
    let response = client
        .post(url)
        .header(
            reqwest::header::CONTENT_TYPE,
            "application/x-www-form-urlencoded",
        )
        .body(form_body)
        .send()
        .await
        .map_err(|err| SinkError::Http(err.without_url()))?;
    let json = read_success_json(response, &[&cfg.api_key, &cfg.refresh_token]).await?;
    let refreshed = parse_refresh_response(&json, &cfg.refresh_token, clock.now())?;
    cfg.refresh_token.clone_from(&refreshed.refresh_token);
    cfg.cached_id_token = Some(CachedIdToken {
        id_token: refreshed.id_token.clone(),
        expires_at: refreshed.expires_at,
    });
    persist_refreshed_auth_best_effort(cfg, &refreshed);
    Ok(refreshed.id_token)
}

struct RefreshedTokenPayload {
    id_token: String,
    refresh_token: String,
    expires_at: UnixMicros,
    user_id: Option<String>,
}

fn encode_refresh_form_body(refresh_token: &str) -> String {
    url::form_urlencoded::Serializer::new(String::new())
        .append_pair("grant_type", "refresh_token")
        .append_pair("refresh_token", refresh_token)
        .finish()
}

fn parse_refresh_response(
    json: &serde_json::Value,
    fallback_refresh_token: &str,
    now: UnixMicros,
) -> Result<RefreshedTokenPayload, SinkError> {
    let id_token = require_json_string(json, "id_token")?;
    let refresh_token = optional_json_string(json, "refresh_token")
        .unwrap_or_else(|| fallback_refresh_token.to_owned());
    let expires_in = json
        .get("expires_in")
        .ok_or_else(|| SinkError::InvalidConfig("token response missing expires_in".to_owned()))
        .and_then(parse_expires_in_secs)?;
    Ok(RefreshedTokenPayload {
        id_token,
        refresh_token,
        expires_at: now.saturating_add(expires_in),
        user_id: optional_json_string(json, "user_id"),
    })
}

fn persist_refreshed_auth_best_effort(
    cfg: &FirebaseRefreshAuthConfig,
    refreshed: &RefreshedTokenPayload,
) {
    let Some(path) = &cfg.persist_path else {
        return;
    };
    let existing = load_stored_auth(path).ok().flatten();
    let updated = StoredFirebaseAuth {
        schema_version: AUTH_STORE_SCHEMA_VERSION,
        api_key: cfg.api_key.clone(),
        email: existing
            .as_ref()
            .map(|entry| entry.email.clone())
            .or_else(|| cfg.email.clone())
            .unwrap_or_default(),
        local_id: refreshed
            .user_id
            .clone()
            .or_else(|| existing.as_ref().map(|entry| entry.local_id.clone()))
            .unwrap_or_default(),
        refresh_token: refreshed.refresh_token.clone(),
        id_token: Some(refreshed.id_token.clone()),
        expires_at_micros: Some(refreshed.expires_at),
        hosting_url: existing
            .as_ref()
            .and_then(|entry| entry.hosting_url.clone()),
        database_url: existing.and_then(|entry| entry.database_url),
    };
    if let Err(err) = save_stored_auth_atomic(path, &updated) {
        tracing::warn!(error = %err, "failed to persist refreshed Firebase auth credentials");
    }
}

fn persist_database_url_best_effort(
    stored: &StoredFirebaseAuth,
    database_url: &str,
    persist_path: Option<&Path>,
) {
    let Some(path) = persist_path else {
        return;
    };
    let mut updated = stored.clone();
    updated.database_url = Some(database_url.to_owned());
    if let Err(err) = save_stored_auth_atomic(path, &updated) {
        tracing::warn!(error = %err, "failed to persist discovered Firebase databaseUrl");
    }
}

fn parse_hosting_init_json(json: &serde_json::Value) -> Result<FirebaseHostingInit, SinkError> {
    let api_key = require_json_string(json, "apiKey")?;
    Ok(FirebaseHostingInit {
        api_key,
        database_url: optional_json_string(json, "databaseURL"),
        project_id: optional_json_string(json, "projectId"),
    })
}

fn parse_sign_in_response(
    json: &serde_json::Value,
    api_key: &str,
    fallback_email: &str,
    now: UnixMicros,
) -> Result<StoredFirebaseAuth, SinkError> {
    let id_token = require_json_string(json, "idToken")?;
    let refresh_token = require_json_string(json, "refreshToken")?;
    let expires_in = json
        .get("expiresIn")
        .ok_or_else(|| SinkError::InvalidConfig("sign-in response missing expiresIn".to_owned()))
        .and_then(parse_expires_in_secs)?;
    let local_id = optional_json_string(json, "localId").unwrap_or_default();
    let email = optional_json_string(json, "email").unwrap_or_else(|| fallback_email.to_owned());
    Ok(StoredFirebaseAuth {
        schema_version: AUTH_STORE_SCHEMA_VERSION,
        api_key: api_key.to_owned(),
        email,
        local_id,
        refresh_token,
        id_token: Some(id_token),
        expires_at_micros: Some(now.saturating_add(expires_in)),
        hosting_url: None,
        database_url: None,
    })
}

async fn read_success_json(
    response: reqwest::Response,
    secrets_to_redact: &[&str],
) -> Result<serde_json::Value, SinkError> {
    let status = response.status();
    if !status.is_success() {
        let raw_body = response.text().await.unwrap_or_default();
        let body = redact_secrets(&collapse_whitespace(&raw_body), secrets_to_redact);
        return Err(SinkError::HttpStatus {
            status: status.as_u16(),
            body,
        });
    }
    response
        .json::<serde_json::Value>()
        .await
        .map_err(|err| SinkError::Http(err.without_url()))
}

fn redact_secrets(text: &str, secrets: &[&str]) -> String {
    secrets
        .iter()
        .filter(|secret| !secret.is_empty())
        .fold(text.to_owned(), |acc, secret| {
            acc.replace(*secret, "[REDACTED]")
        })
}

fn build_keyed_auth_url(
    base_url: &str,
    endpoint_suffix: &str,
    api_key: &str,
) -> Result<String, SinkError> {
    let trimmed_key = require_non_empty(api_key, "Firebase API key must not be empty")?;
    let mut parsed: Url = parse_http_base_url(base_url, "auth base_url")?;
    let prefix = parsed.path().trim_end_matches('/');
    parsed.set_path(&format!("{prefix}/{endpoint_suffix}"));
    parsed.set_query(None);
    parsed.query_pairs_mut().append_pair("key", trimmed_key);
    parsed.set_fragment(None);
    Ok(parsed.to_string())
}

fn require_non_empty<'a>(raw: &'a str, error_msg: &str) -> Result<&'a str, SinkError> {
    non_empty_trimmed(Some(raw)).ok_or_else(|| SinkError::InvalidConfig(error_msg.to_owned()))
}

fn non_empty_trimmed(raw: Option<&str>) -> Option<&str> {
    raw.map(str::trim).filter(|text| !text.is_empty())
}

fn require_json_string(json: &serde_json::Value, key: &str) -> Result<String, SinkError> {
    optional_json_string(json, key)
        .ok_or_else(|| SinkError::InvalidConfig(format!("Firebase response missing {key}")))
}

fn optional_json_string(json: &serde_json::Value, key: &str) -> Option<String> {
    json.get(key)
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
}

fn validate_stored_auth(auth: &StoredFirebaseAuth) -> Result<(), SinkError> {
    if auth.schema_version != AUTH_STORE_SCHEMA_VERSION {
        return Err(SinkError::InvalidConfig(format!(
            "unsupported Firebase auth schema_version: {}",
            auth.schema_version
        )));
    }
    let _ = require_non_empty(&auth.api_key, "stored Firebase auth apiKey is empty")?;
    let _ = require_non_empty(
        &auth.refresh_token,
        "stored Firebase auth refreshToken is empty",
    )?;
    Ok(())
}

fn write_secret_bytes_atomic(path: &Path, bytes: &[u8]) -> Result<(), SinkError> {
    ensure_parent_dir(path)?;
    let tmp_path = sibling_auth_temp_path(path);
    let write_result = write_secret_file(&tmp_path, bytes).and_then(|()| {
        std::fs::rename(&tmp_path, path)?;
        Ok(())
    });
    if let Err(err) = write_result {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(err);
    }
    Ok(())
}

fn ensure_parent_dir(path: &Path) -> Result<(), SinkError> {
    let Some(parent) = path.parent().filter(|dir| !dir.as_os_str().is_empty()) else {
        return Ok(());
    };
    std::fs::create_dir_all(parent)?;
    Ok(())
}

fn sibling_auth_temp_path(path: &Path) -> PathBuf {
    let pid = std::process::id();
    let seq = NEXT_AUTH_TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let mut os = OsString::from(path.as_os_str());
    os.push(format!(".{pid}.{seq}.tmp"));
    PathBuf::from(os)
}

fn write_secret_file(tmp_path: &Path, bytes: &[u8]) -> Result<(), SinkError> {
    let mut file = create_restricted_file(tmp_path)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    #[cfg(unix)]
    apply_owner_only_permissions(tmp_path)?;
    Ok(())
}

#[cfg(unix)]
fn create_restricted_file(path: &Path) -> Result<std::fs::File, SinkError> {
    use std::os::unix::fs::OpenOptionsExt as _;
    let file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?;
    Ok(file)
}

#[cfg(not(unix))]
fn create_restricted_file(path: &Path) -> Result<std::fs::File, SinkError> {
    let file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)?;
    Ok(file)
}

#[cfg(unix)]
fn apply_owner_only_permissions(path: &Path) -> Result<(), SinkError> {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    Ok(())
}
