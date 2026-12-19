# Specification: Production `vd-cli` Firebase Auth, Auto-Refresh & Live Clear

## 1. Goal & Locked Architecture Decisions
Replace static 1-hour tokens for production `vd-cli` Firebase RTDB publishing with automatic token refresh for multi-hour race events, provide interactive Race Director auth CLI helpers, and add `vd-cli live clear` for cleaning up `/live` after rehearsals or cancelled events.

Locked-in design choices:
1. **Auth Method:** **Firebase Auth Email/Password + Refresh Token** via Google's Identity Toolkit and Secure Token REST APIs. Zero new crypto dependencies (uses existing `reqwest` with `rustls-tls`), respects `database.rules.json` (`auth != null` and `.validate` rules), supports per-director accounts, and allows 1-click revocation in Firebase Console.
2. **Backward Compatibility:** Static `VD_FIREBASE_AUTH` tokens (for example, `owner` against the local Firebase RTDB Emulator) remain fully supported at highest precedence.
3. **Operational CLI Helpers:** Include `vd-cli auth login`, `vd-cli auth status`, `vd-cli auth logout`, and `vd-cli live clear`.
4. **Generic Software:** Keep all Rust code, CLI output, and `docs/deployment.md` completely generic and reusable (no organization-specific branding).
5. **Clock & Redaction Invariants:** All time checks flow exclusively through `vd_types::time::{Clock, UnixMicros}` (zero `SystemTime::now()` / `Instant::now()`). Passwords, API keys, refresh tokens, and ID tokens are **never** logged, printed in `Debug` output, or leaked in `SinkError` messages.

---

## 2. Phase 1 — `vd-sinks` Firebase Auth, Token Manager & Live Clear

### 2.1 Data Types & Pure Core (`crates/vd-sinks/src/firebase_auth.rs`)
- **Constants:**
  - `DEFAULT_IDENTITY_TOOLKIT_BASE = "https://identitytoolkit.googleapis.com/v1"`
  - `DEFAULT_SECURE_TOKEN_BASE = "https://securetoken.googleapis.com/v1"`
  - `DEFAULT_TOKEN_REFRESH_MARGIN = Duration::from_secs(300)` (refresh 5 minutes before expiry)
- **Types (camelCase JSON where persisted; redacted `Debug` for all secret-bearing fields):**
  - `StoredFirebaseAuth`:
    - `schema_version: u32` (`1`)
    - `api_key: String`
    - `email: String`
    - `local_id: String`
    - `refresh_token: String`
    - `id_token: Option<String>`
    - `expires_at_micros: Option<UnixMicros>`
    - `hosting_url: Option<String>`
  - `CachedIdToken { id_token: String, expires_at: UnixMicros }`
  - `FirebaseRefreshAuthConfig`:
    - `api_key: String`
    - `refresh_token: String`
    - `email: Option<String>`
    - `cached_id_token: Option<CachedIdToken>`
    - `secure_token_base_url: String`
    - `persist_path: Option<PathBuf>`
    - `refresh_margin: Duration`
  - `FirebaseAuthSource` (`Default` = `None`):
    - `None`
    - `StaticToken(String)`
    - `RefreshToken(FirebaseRefreshAuthConfig)`
  - `ResolvedAuthToken`:
    - `Bearer(String)` (`"owner"` or `"ya29."`-prefixed OAuth2 access tokens)
    - `QueryAuth(String)` (Firebase Auth ID token or legacy secret)
  - `FirebaseHostingInit { api_key: String, database_url: Option<String>, project_id: Option<String> }`
- **Pure Helpers:**
  - `parse_expires_in_secs(raw: &serde_json::Value) -> Result<Duration, SinkError>` (accepts both string `"3600"` and numeric `3600`, rejects missing/invalid/non-positive values).
  - `is_token_fresh(cached: Option<&CachedIdToken>, now: UnixMicros, margin: Duration) -> bool`.
  - `build_sign_in_url(base_url: &str, api_key: &str) -> Result<String, SinkError>` (`<base>/accounts:signInWithPassword?key=<api_key>`).
  - `build_refresh_token_url(base_url: &str, api_key: &str) -> Result<String, SinkError>` (`<base>/token?key=<api_key>`).
  - `build_hosting_init_url(hosting_url: &str) -> Result<String, SinkError>` (`<hosting_url>/__/firebase/init.json`).
  - `default_auth_store_path_from_env(appdata: Option<&str>, xdg_config_home: Option<&str>, home: Option<&str>) -> Option<PathBuf>` (`%APPDATA%\vd-cli\firebase-auth.json` on Windows; `$XDG_CONFIG_HOME/vd-cli/firebase-auth.json` or `$HOME/.config/vd-cli/firebase-auth.json` on Unix).

### 2.2 Async Auth Client & Credential Store (`crates/vd-sinks/src/firebase_auth.rs`)
- `fetch_hosting_init(hosting_url: &str) -> Result<FirebaseHostingInit, SinkError>` (validates HTTP/HTTPS URL, parses `/__/firebase/init.json`, requires non-empty `apiKey`).
- `sign_in_with_email_password(client, base_url, api_key, email, password, clock) -> Result<StoredFirebaseAuth, SinkError>`:
  - Sends `POST <base>/accounts:signInWithPassword?key=<api_key>` with JSON `{ email, password, returnSecureToken: true }`.
  - Uses `err.without_url()` on `reqwest::Error` so the API key query parameter never leaks in errors.
- `save_stored_auth_atomic(path: &Path, auth: &StoredFirebaseAuth) -> Result<(), SinkError>`:
  - Creates parent directories if needed, writes atomically via temp file + rename, and applies mode `0o600` on `#[cfg(unix)]`.
- `load_stored_auth(path: &Path) -> Result<Option<StoredFirebaseAuth>, SinkError>`:
  - Returns `Ok(None)` when the file does not exist; validates `schema_version == 1` and non-empty `api_key` / `refresh_token`.
- `delete_stored_auth(path: &Path) -> Result<bool, SinkError>`:
  - Idempotent delete returning `true` if removed, `false` if already absent.
- `FirebaseTokenManager` (internally synchronized via `Arc<tokio::sync::Mutex<TokenManagerState>>` + `Arc<dyn Clock>`):
  - `resolve_auth_token(&self) -> Result<Option<ResolvedAuthToken>, SinkError>`:
    - Returns cached `id_token` immediately without network I/O when `is_token_fresh` is `true`.
    - Otherwise exchanges `refresh_token` via `POST <secure_token_base>/token?key=<api_key>` with `Content-Type: application/x-www-form-urlencoded` body `grant_type=refresh_token&refresh_token=<token>` (note: form-encoded, **not** JSON).
    - Updates cached `id_token` + `expires_at`, handles rotated `refresh_token`, and performs best-effort atomic persistence to `persist_path` if configured.
    - Serializes concurrent refresh attempts behind the mutex to prevent refresh stampedes.
  - `force_refresh_auth_token(&self) -> Result<Option<ResolvedAuthToken>, SinkError>`:
    - Always exchanges `refresh_token` for a fresh ID token (used for single retry on RTDB HTTP `401 Unauthorized`).

### 2.3 `FirebaseRtdbPublisher` Integration (`crates/vd-sinks/src/firebase.rs`, `lib.rs`)
- Preserve backward-compatible `FirebaseRtdbConfig::new(database_url, auth_token)` and add:
  - `FirebaseRtdbConfig::with_auth_source(database_url, auth_source)`
  - `FirebaseRtdbPublisher::with_clock(config, clock)` (default `new(config)` uses `Arc::new(SystemClock)`).
- Route all RTDB operations (`patch_subtree`, `delete_subtree`, `delete_live_root`, `put_cup_config`, `put_cup_race`, `fetch_cups_snapshot`) through `FirebaseTokenManager`.
- On HTTP `401 Unauthorized` when backed by `FirebaseAuthSource::RefreshToken`: call `force_refresh_auth_token()` once and retry the RTDB request exactly once.
- Add `pub async fn delete_live_root(&self) -> Result<(), SinkError>` sending `DELETE /live.json`.
- Re-export the new public auth types/helpers from `crates/vd-sinks/src/lib.rs`.

---

## 3. Phase 2 — `vd-cli` Config, Auth Resolution & Subcommands

### 3.1 Configuration & Precedence (`crates/vd-cli/src/config.rs`)
- Extend `SinksSection` (`vd-cli.toml`) with:
  - `pub firebase_api_key: Option<String>`
  - `pub firebase_auth_file: Option<PathBuf>`
- Use `FirebaseAuthSource` across `ResolvedRunOptions`, `ResolvedReplayOptions`, and `ResolvedResumeOptions`.
- Pure precedence resolver `resolve_firebase_auth_source(inputs)`:
  1. Non-empty `VD_FIREBASE_AUTH` (or configured `firebase_auth_env`) → `FirebaseAuthSource::StaticToken` (100% emulator compatibility).
  2. Non-empty `VD_FIREBASE_REFRESH_TOKEN` + API key (`VD_FIREBASE_API_KEY` or `[sinks].firebase_api_key`) → `FirebaseAuthSource::RefreshToken` (no persist path).
  3. Stored credentials file (`--auth-file` > `VD_FIREBASE_AUTH_FILE` > `[sinks].firebase_auth_file` > OS default path):
     - **Loopback safety guard:** When target `firebase_url` is loopback (`127.0.0.1`, `localhost`, `[::1]`) and `--auth-file` was **not** explicitly passed, do **not** auto-load the default production credentials file (prevents sending production ID tokens to the local emulator).
     - Otherwise load `StoredFirebaseAuth` if present → `FirebaseAuthSource::RefreshToken` with `persist_path`.
  4. Otherwise → `FirebaseAuthSource::None`.

### 3.2 CLI Subcommands & Flags (`crates/vd-cli/src/cli.rs`)
- Add `--auth-file <PATH>` to `RunArgs`, `ReplayArgs`, `ResumeArgs`, and all `CupCommand` variants.
- Add `Auth(AuthArgs)` (`vd-cli auth`):
  - `Login`: `--hosting-url <URL>` (conflicts with `--api-key`), `--api-key <KEY>`, `--email <EMAIL>`, `--password-env <ENV>`, `--auth-file <PATH>`, `--config <TOML>`
  - `Status`: `--auth-file <PATH>`, `--config <TOML>`
  - `Logout`: `--auth-file <PATH>`, `--config <TOML>`
- Add `Live(LiveArgs)` (`vd-cli live`):
  - `Clear`: `--firebase-url <URL>`, `--auth-file <PATH>`, `--config <TOML>`

### 3.3 Command Handlers (`auth_commands.rs`, `live_commands.rs`, `commands.rs`, `cup_commands.rs`, `session.rs`, `lib.rs`)
- **`vd-cli auth login`:**
  - Resolves `apiKey` from `--api-key`, `VD_FIREBASE_API_KEY`, `[sinks].firebase_api_key`, or auto-discovers via `--hosting-url` (`/__/firebase/init.json`).
  - Reads email from `--email` or interactive prompt.
  - Reads password from `--password-env` or masked terminal input via `crossterm` (never echoed).
  - Signs in via Identity Toolkit, atomically persists `StoredFirebaseAuth` (`0o600` on Unix), and prints non-secret confirmation (including discovered `databaseURL` when `--hosting-url` was used).
- **`vd-cli auth status`:**
  - Prints resolved auth source, email, auth file path, and cached token freshness/expiry (never prints secrets).
- **`vd-cli auth logout`:**
  - Idempotently deletes the credentials file and reports whether a session was removed.
- **`vd-cli live clear`:**
  - Resolves `firebase_url` and `FirebaseAuthSource`, calls `publisher.delete_live_root().await`, and prints confirmation.
- **Session & Cup Wiring:**
  - Pass `FirebaseAuthSource` + `Arc::new(SystemClock)` into `run`, `replay`, `resume`, and `cup` handlers so both live 4 Hz telemetry streaming and post-Finals cup publishing automatically refresh tokens across multi-hour events.

---

## 4. Phase 3 — Documentation (`docs/deployment.md`, `README.md`)
- Update **Step 6** of `docs/deployment.md` (generic, no organization-specific branding) to replace the static-token limitation with the Race Director Firebase Auth guide:
  - Enable **Email/Password** sign-in provider in Firebase Console (disable public self-signup if desired / create director users manually).
  - Authenticate on the Race Director machine via `vd-cli auth login --hosting-url https://<your-domain>`.
  - Run events normally with automatic 1-hour ID token refresh.
  - Clean up `/live` after rehearsals via `vd-cli live clear`.
  - Keep `VD_FIREBASE_AUTH=owner` documented for local emulator usage.
- Update `README.md` with concise `vd-cli auth` and `vd-cli live clear` examples.

---

## 5. Non-Negotiable Code & Verification Constraints
- Pure functional core / thin imperative I/O shell; max 1 level of `if`/`match` nesting; zero `continue` or `break`.
- Zero `SystemTime::now()` / `Instant::now()` (strictly `Clock` / `FakeClock`).
- Strict workspace Rust lints (`unsafe_code = "forbid"`, `missing_docs`, `unwrap_used`, `expect_used`, `indexing_slicing`, `cognitive_complexity`, `too_many_lines`).
- Rust 1.100 Clippy cleanliness: use `assert_eq!` / `assert_ne!` instead of `assert!(*.is_empty())` / `assert!(!*.is_empty())`.
- Separate `tests/` files only; strictly `LF` (`\n`) line endings; zero external network access in unit/integration tests (mock Identity Toolkit, Secure Token, and RTDB via local `axum` servers).
- Must pass `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, plus Web, Python, and LF checks before closing.

---

## 6. Follow-Up — Automatic RTDB `databaseUrl` Persistence & Zero-Flag Discovery
After `vd-cli auth login --hosting-url <URL>`, subsequent commands (`run`, `resume`, `cup`, and `live clear`) resolve the RTDB URL automatically with zero Firebase URL flags required:
- **`StoredFirebaseAuth.database_url`:** Persists `databaseUrl` discovered from `/__/firebase/init.json` alongside `hosting_url` in `firebase-auth.json`.
- **`resolve_stored_database_url`:** Returns the persisted `database_url` when present; for older auth files containing `hostingUrl` without `databaseUrl`, lazily fetches `/__/firebase/init.json` and caches the discovered `databaseUrl` back to the auth file.
- **`select_effective_firebase_url`:** Resolves the effective RTDB URL from explicit `--firebase-url` / config override, falling back to `resolve_stored_database_url` while respecting opt-out/opt-in flags.
- **`run` / `resume` `--no-firebase`:** Explicitly disables Firebase RTDB streaming/publishing for local-only tests while logged in.
- **`replay` `--firebase`:** Keeps `replay` local-only by default; passing `--firebase` opts into resolving and streaming to Firebase.
