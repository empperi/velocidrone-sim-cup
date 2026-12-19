//! Pure formatting helpers and async command handlers for `vd-cli auth`.

use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use crossterm::terminal::{disable_raw_mode, enable_raw_mode};
use vd_sinks::{
    CachedIdToken, DEFAULT_IDENTITY_TOOLKIT_BASE, DEFAULT_TOKEN_REFRESH_MARGIN, FirebaseAuthSource,
    FirebaseRefreshAuthConfig, StoredFirebaseAuth, build_http_client_for_url, delete_stored_auth,
    fetch_hosting_init, is_token_fresh, load_stored_auth, save_stored_auth_atomic,
    sign_in_with_email_password,
};
use vd_types::time::{Clock, SystemClock, UnixMicros};

use crate::cli::{AuthArgs, AuthCommand};
use crate::config::{
    FIREBASE_API_KEY_ENV, FIREBASE_AUTH_FILE_ENV, default_auth_store_path,
    load_firebase_auth_source, load_or_default_cli_config, read_firebase_auth_env,
    resolve_auth_file_path,
};

/// Parameters for `vd-cli auth login` execution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthLoginRequest {
    /// Optional Firebase Hosting URL for discovering `apiKey` via `/__/firebase/init.json`.
    pub hosting_url: Option<String>,
    /// Optional explicit Firebase Web API key.
    pub api_key: Option<String>,
    /// Optional account email address (prompted interactively when omitted).
    pub email: Option<String>,
    /// Optional environment variable name carrying the password (masked prompt when omitted).
    pub password_env: Option<String>,
    /// Optional explicit credential file path override.
    pub auth_file: Option<PathBuf>,
    /// Optional TOML configuration file path (`vd-cli.toml`).
    pub config: Option<PathBuf>,
}

/// Inputs for pure [`format_auth_status`] rendering without touching disk or wall clock.
#[derive(Debug, Clone)]
pub struct AuthStatusView {
    /// Resolved authentication source for the target config and environment.
    pub auth_source: FirebaseAuthSource,
    /// Resolved credential store path, if known.
    pub auth_file_path: Option<PathBuf>,
    /// Loaded stored credential metadata from disk, if present.
    pub stored_auth: Option<StoredFirebaseAuth>,
    /// Current timestamp used to compute cached ID token freshness.
    pub now: UnixMicros,
    /// Configured static auth environment variable name (default `VD_FIREBASE_AUTH`).
    pub auth_env_name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PasswordKeyOutcome {
    Continue,
    Submit,
    Cancel,
}

struct RawModeGuard;

impl RawModeGuard {
    fn acquire() -> anyhow::Result<Self> {
        enable_raw_mode()?;
        Ok(Self)
    }
}

impl Drop for RawModeGuard {
    fn drop(&mut self) {
        let _ = disable_raw_mode();
    }
}

/// Reads a required non-empty password using `lookup`, returning an error without printing secrets.
pub fn read_password_env(
    env_name: &str,
    lookup: impl Fn(&str) -> Option<String>,
) -> anyhow::Result<String> {
    let value = lookup(env_name)
        .filter(|text| !text.trim().is_empty())
        .ok_or_else(|| anyhow::anyhow!("environment variable `{env_name}` is not set or empty"))?;
    Ok(value)
}

/// Formats resolved Firebase authentication status without printing any secret credentials.
pub fn format_auth_status(view: &AuthStatusView) -> String {
    let mut lines = vec![format_source_line(&view.auth_source, &view.auth_env_name)];
    if let Some(email) = resolve_status_email(&view.auth_source, view.stored_auth.as_ref()) {
        lines.push(format!("Account email: {email}"));
    }
    lines.push(format_auth_file_line(
        view.auth_file_path.as_deref(),
        view.stored_auth.is_some(),
    ));
    push_stored_url_lines(&mut lines, view.stored_auth.as_ref());
    if let Some(token_line) = format_cached_token_line(view) {
        lines.push(token_line);
    }
    lines.join("\n")
}

fn push_stored_url_lines(lines: &mut Vec<String>, stored: Option<&StoredFirebaseAuth>) {
    let Some(entry) = stored else {
        return;
    };
    if let Some(url) = non_empty_trimmed(entry.hosting_url.as_deref()) {
        lines.push(format!("Hosting URL: {url}"));
    }
    if let Some(url) = non_empty_trimmed(entry.database_url.as_deref()) {
        lines.push(format!("RTDB URL: {url}"));
    }
}

fn non_empty_trimmed(raw: Option<&str>) -> Option<&str> {
    raw.map(str::trim).filter(|text| !text.is_empty())
}

/// Dispatches a `vd-cli auth` subcommand using default Firebase endpoints and [`SystemClock`].
pub async fn run_auth_command(args: AuthArgs) -> anyhow::Result<()> {
    match args.command {
        AuthCommand::Login {
            hosting_url,
            api_key,
            email,
            password_env,
            auth_file,
            config,
        } => {
            let request = AuthLoginRequest {
                hosting_url,
                api_key,
                email,
                password_env,
                auth_file,
                config,
            };
            let _stored =
                run_auth_login_with(request, DEFAULT_IDENTITY_TOOLKIT_BASE, &SystemClock).await?;
            Ok(())
        }
        AuthCommand::Status { auth_file, config } => {
            let _output =
                run_auth_status_with(auth_file.as_deref(), config.as_deref(), &SystemClock).await?;
            Ok(())
        }
        AuthCommand::Logout { auth_file, config } => {
            let _removed = run_auth_logout_with(auth_file.as_deref(), config.as_deref())?;
            Ok(())
        }
    }
}

/// Executes `vd-cli auth login` against `identity_toolkit_base_url` with an injected [`Clock`].
pub async fn run_auth_login_with(
    request: AuthLoginRequest,
    identity_toolkit_base_url: &str,
    clock: &dyn Clock,
) -> anyhow::Result<StoredFirebaseAuth> {
    let base = load_or_default_cli_config(request.config.as_deref())?;
    let auth_file_path = resolve_required_auth_file_path(
        request.auth_file.as_deref(),
        base.sinks.firebase_auth_file.as_deref(),
    )?;
    let api_key = request
        .api_key
        .or_else(|| read_firebase_auth_env(FIREBASE_API_KEY_ENV))
        .or(base.sinks.firebase_api_key);
    let email = resolve_login_email(request.email)?;
    let password = resolve_login_password(request.password_env.as_deref())?;

    login_and_store_auth(
        identity_toolkit_base_url,
        request.hosting_url.as_deref(),
        api_key.as_deref(),
        &email,
        &password,
        &auth_file_path,
        clock,
    )
    .await
}

/// Discovers optional Firebase Hosting config, signs in, persists credentials atomically, and
/// prints a non-secret confirmation line.
pub async fn login_and_store_auth(
    identity_toolkit_base_url: &str,
    hosting_url: Option<&str>,
    explicit_api_key: Option<&str>,
    email: &str,
    password: &str,
    auth_file_path: &Path,
    clock: &dyn Clock,
) -> anyhow::Result<StoredFirebaseAuth> {
    let (api_key, discovered_db_url) = resolve_login_api_key(hosting_url, explicit_api_key).await?;
    let client = build_http_client_for_url(identity_toolkit_base_url)?;
    let mut stored = sign_in_with_email_password(
        &client,
        identity_toolkit_base_url,
        &api_key,
        email,
        password,
        clock,
    )
    .await?;
    stored.hosting_url = hosting_url.map(str::to_owned);
    stored.database_url.clone_from(&discovered_db_url);
    save_stored_auth_atomic(auth_file_path, &stored)?;
    print_login_confirmation(&stored.email, auth_file_path, discovered_db_url.as_deref());
    Ok(stored)
}

/// Loads, prints, and returns the non-secret Firebase authentication status summary.
pub async fn run_auth_status_with(
    auth_file: Option<&Path>,
    config_path: Option<&Path>,
    clock: &dyn Clock,
) -> anyhow::Result<String> {
    let base = load_or_default_cli_config(config_path)?;
    let env_auth_file = read_firebase_auth_env(FIREBASE_AUTH_FILE_ENV);
    let auth_file_path = resolve_auth_file_path(
        auth_file,
        env_auth_file.as_deref(),
        base.sinks.firebase_auth_file.as_deref(),
        default_auth_store_path(),
    );
    let stored_auth = match &auth_file_path {
        Some(path) => load_stored_auth(path)?,
        None => None,
    };
    let auth_source = load_firebase_auth_source(
        base.sinks.firebase_url.as_deref(),
        &base.sinks.firebase_auth_env,
        base.sinks.firebase_api_key.as_deref(),
        auth_file,
        base.sinks.firebase_auth_file.as_deref(),
    )?;
    let output = format_auth_status(&AuthStatusView {
        auth_source,
        auth_file_path,
        stored_auth,
        now: clock.now(),
        auth_env_name: base.sinks.firebase_auth_env,
    });
    println!("{output}");
    Ok(output)
}

/// Idempotently removes the resolved Firebase credential file and reports whether it existed.
pub fn run_auth_logout_with(
    auth_file: Option<&Path>,
    config_path: Option<&Path>,
) -> anyhow::Result<bool> {
    let base = load_or_default_cli_config(config_path)?;
    let path =
        resolve_required_auth_file_path(auth_file, base.sinks.firebase_auth_file.as_deref())?;
    let removed = delete_stored_auth(&path)?;
    if removed {
        println!("Removed Firebase auth credentials at {}", path.display());
    } else {
        println!(
            "No stored Firebase auth credentials found at {}",
            path.display()
        );
    }
    Ok(removed)
}

fn resolve_required_auth_file_path(
    cli_auth_file: Option<&Path>,
    toml_auth_file: Option<&Path>,
) -> anyhow::Result<PathBuf> {
    let env_auth_file = read_firebase_auth_env(FIREBASE_AUTH_FILE_ENV);
    resolve_auth_file_path(
        cli_auth_file,
        env_auth_file.as_deref(),
        toml_auth_file,
        default_auth_store_path(),
    )
    .ok_or_else(|| {
        anyhow::anyhow!(
            "could not determine credential store path: pass --auth-file or set {FIREBASE_AUTH_FILE_ENV}"
        )
    })
}

async fn resolve_login_api_key(
    hosting_url: Option<&str>,
    explicit_api_key: Option<&str>,
) -> anyhow::Result<(String, Option<String>)> {
    if let Some(url) = hosting_url {
        let init = fetch_hosting_init(url).await?;
        return Ok((init.api_key, init.database_url));
    }
    let key = explicit_api_key
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
        .ok_or_else(|| {
            anyhow::anyhow!(
                "missing Firebase Web API key: pass --hosting-url, --api-key, set {FIREBASE_API_KEY_ENV}, or set [sinks].firebase_api_key"
            )
        })?;
    Ok((key, None))
}

fn resolve_login_email(email: Option<String>) -> anyhow::Result<String> {
    if let Some(provided) = email.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty()) {
        return Ok(provided);
    }
    prompt_line("Email: ")
}

fn resolve_login_password(password_env: Option<&str>) -> anyhow::Result<String> {
    if let Some(env_name) = password_env {
        return read_password_env(env_name, |key| std::env::var(key).ok());
    }
    prompt_password_masked("Password: ")
}

fn prompt_line(prompt: &str) -> anyhow::Result<String> {
    let mut stderr = io::stderr();
    write!(stderr, "{prompt}")?;
    stderr.flush()?;
    let mut input = String::new();
    let _ = io::stdin().read_line(&mut input)?;
    let trimmed = input.trim().to_owned();
    if trimmed.is_empty() {
        anyhow::bail!("email must not be empty");
    }
    Ok(trimmed)
}

fn prompt_password_masked(prompt: &str) -> anyhow::Result<String> {
    let mut stderr = io::stderr();
    write!(stderr, "{prompt}")?;
    stderr.flush()?;
    let guard = RawModeGuard::acquire()?;
    let mut password = String::new();
    let mut outcome = PasswordKeyOutcome::Continue;
    while matches!(outcome, PasswordKeyOutcome::Continue) {
        if let Event::Key(key_event) = event::read()? {
            outcome = apply_password_key_event(&mut password, key_event);
        }
    }
    drop(guard);
    writeln!(stderr)?;
    stderr.flush()?;
    if matches!(outcome, PasswordKeyOutcome::Cancel) {
        anyhow::bail!("password entry cancelled");
    }
    if password.is_empty() {
        anyhow::bail!("password must not be empty");
    }
    Ok(password)
}

fn apply_password_key_event(buf: &mut String, event: KeyEvent) -> PasswordKeyOutcome {
    if event.kind == KeyEventKind::Release {
        return PasswordKeyOutcome::Continue;
    }
    if event.modifiers.contains(KeyModifiers::CONTROL)
        && matches!(event.code, KeyCode::Char('c' | 'C'))
    {
        return PasswordKeyOutcome::Cancel;
    }
    match event.code {
        KeyCode::Enter => PasswordKeyOutcome::Submit,
        KeyCode::Esc => PasswordKeyOutcome::Cancel,
        KeyCode::Backspace => {
            let _ = buf.pop();
            PasswordKeyOutcome::Continue
        }
        KeyCode::Char(ch) if !event.modifiers.contains(KeyModifiers::ALT) => {
            buf.push(ch);
            PasswordKeyOutcome::Continue
        }
        _ => PasswordKeyOutcome::Continue,
    }
}

fn print_login_confirmation(email: &str, auth_file_path: &Path, discovered_db_url: Option<&str>) {
    println!(
        "Signed in as {email}\nSaved credentials to {}",
        auth_file_path.display()
    );
    if let Some(db_url) = discovered_db_url {
        println!("Discovered databaseURL: {db_url}");
    }
}

fn format_source_line(source: &FirebaseAuthSource, auth_env_name: &str) -> String {
    match source {
        FirebaseAuthSource::None => {
            format!("Auth source: none (set {auth_env_name} or run `vd-cli auth login`)")
        }
        FirebaseAuthSource::StaticToken(_) => {
            format!("Auth source: static token ({auth_env_name})")
        }
        FirebaseAuthSource::RefreshToken(cfg) => format_refresh_source_line(cfg),
    }
}

fn format_refresh_source_line(cfg: &FirebaseRefreshAuthConfig) -> String {
    if cfg.persist_path.is_some() {
        "Auth source: stored refresh token".to_owned()
    } else {
        "Auth source: env refresh token (VD_FIREBASE_REFRESH_TOKEN)".to_owned()
    }
}

fn resolve_status_email<'a>(
    source: &'a FirebaseAuthSource,
    stored: Option<&'a StoredFirebaseAuth>,
) -> Option<&'a str> {
    if let Some(entry) = stored.filter(|item| !item.email.trim().is_empty()) {
        return Some(entry.email.as_str());
    }
    match source {
        FirebaseAuthSource::RefreshToken(cfg) => cfg.email.as_deref(),
        _ => None,
    }
}

fn format_auth_file_line(path: Option<&Path>, exists: bool) -> String {
    let Some(file_path) = path else {
        return "Auth file: unresolved".to_owned();
    };
    let state = if exists { "present" } else { "absent" };
    format!("Auth file: {} ({state})", file_path.display())
}

fn format_cached_token_line(view: &AuthStatusView) -> Option<String> {
    let cached = extract_cached_token(&view.auth_source, view.stored_auth.as_ref())?;
    let margin = match &view.auth_source {
        FirebaseAuthSource::RefreshToken(cfg) => cfg.refresh_margin,
        _ => DEFAULT_TOKEN_REFRESH_MARGIN,
    };
    if is_token_fresh(Some(&cached), view.now, margin) {
        let secs = cached
            .expires_at
            .elapsed_since(view.now)
            .as_duration()
            .as_secs();
        let (mins, rem) = (secs / 60, secs % 60);
        return Some(format!(
            "Cached ID token: fresh (expires in {mins}m {rem}s)"
        ));
    }
    if cached.expires_at > view.now {
        let secs = cached
            .expires_at
            .elapsed_since(view.now)
            .as_duration()
            .as_secs();
        return Some(format!(
            "Cached ID token: expiring soon (expires in {secs}s; refreshes automatically)"
        ));
    }
    Some("Cached ID token: expired (refreshes automatically on next request)".to_owned())
}

fn extract_cached_token(
    source: &FirebaseAuthSource,
    stored: Option<&StoredFirebaseAuth>,
) -> Option<CachedIdToken> {
    if let FirebaseAuthSource::RefreshToken(cfg) = source
        && let Some(cached) = &cfg.cached_id_token
    {
        return Some(cached.clone());
    }
    let entry = stored?;
    let id_token = entry.id_token.as_ref()?;
    let expires_at = entry.expires_at_micros?;
    Some(CachedIdToken {
        id_token: id_token.clone(),
        expires_at,
    })
}
