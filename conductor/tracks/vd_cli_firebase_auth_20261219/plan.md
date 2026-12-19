# Execution Plan: Track 14 (`vd_cli_firebase_auth_20261219`)

Follow TDD strictly for every code change (write failing tests first, confirm failure, implement minimal modular code passing all invariants, then verify format/lint/test gates). Use `assert_eq!` / `assert_ne!` instead of `assert!(*.is_empty())` to satisfy Rust 1.100 `clippy::assert_is_empty`.

## Phase 1: `vd-sinks` Firebase Auth, Token Manager & Live Clear (TDD)
- [x] Write failing tests first:
  - `crates/vd-sinks/tests/firebase_auth_tests.rs`:
    - Pure helpers: `parse_expires_in_secs` (string & numeric, invalid/zero rejected), `is_token_fresh` (margin boundary via `FakeClock`), `build_sign_in_url`, `build_refresh_token_url`, `build_hosting_init_url`, `default_auth_store_path_from_env` (Windows `APPDATA`, Unix `XDG_CONFIG_HOME` / `HOME`).
    - Secret redaction in `Debug` output for `StoredFirebaseAuth`, `CachedIdToken`, `FirebaseRefreshAuthConfig`, `FirebaseAuthSource`, and `SinkError` (no API keys, passwords, refresh tokens, or ID tokens leaked).
    - `fetch_hosting_init` against local mock server (valid payload, missing `apiKey`, HTTP error).
    - `sign_in_with_email_password` against local mock Identity Toolkit server (success, invalid credentials without leaking password/API key).
    - `save_stored_auth_atomic`, `load_stored_auth` (missing file -> `None`, invalid schema rejected), `delete_stored_auth` (idempotent), and Unix `0o600` mode check (`#[cfg(unix)]`).
    - `FirebaseTokenManager`: fresh cache skips network, proactive 5-min refresh via `FakeClock`, `Content-Type: application/x-www-form-urlencoded` body verification, rotated `refresh_token` atomic persistence, and `force_refresh_auth_token`.
  - `crates/vd-sinks/tests/firebase_tests.rs`:
    - `FirebaseRtdbPublisher::with_clock` with `RefreshToken` retries once on HTTP `401` after forced refresh and succeeds.
    - `FirebaseRtdbPublisher::delete_live_root` sends `DELETE /live.json` with resolved auth token.
- [x] Implement:
  - `crates/vd-sinks/src/firebase_auth.rs`
  - `crates/vd-sinks/src/firebase.rs` (`with_auth_source`, `with_clock`, `FirebaseTokenManager` integration, single 401 refresh-retry, `delete_live_root`)
  - `crates/vd-sinks/src/lib.rs` (re-export public auth items)
- [x] Verify:
  - `cargo fmt --all -- --check`
  - `cargo clippy -p vd-sinks --all-targets -- -D warnings`
  - `cargo test -p vd-sinks`

## Phase 2: `vd-cli` Config, Auth & Live Clear Commands (TDD)
- [x] Write failing tests first:
  - `crates/vd-cli/tests/cli_config_tests.rs`: TOML `[sinks]` `firebase_api_key` / `firebase_auth_file` parsing, `clap` parsing for `auth login|status|logout`, `live clear`, `--auth-file` on `run`/`replay`/`resume`/`cup`, and `resolve_firebase_auth_source` precedence + loopback safety guard.
  - `crates/vd-cli/tests/auth_commands_tests.rs`: end-to-end `auth login` (mock `/__/firebase/init.json` + mock Identity Toolkit + `--password-env`), `auth status` (no secret leakage), refresh-backed `cup` command & `live clear` (`DELETE /live.json`) against local mock servers, and idempotent `auth logout`.
  - `crates/vd-cli/tests/cup_commands_tests.rs` & `crates/vd-cli/tests/session_integration_tests.rs`: verify `FirebaseAuthSource` wiring works cleanly with existing `StaticToken` and `RefreshToken` paths.
- [x] Implement:
  - `crates/vd-cli/src/auth_commands.rs` (including masked password input via `crossterm` when `--password-env` is omitted)
  - `crates/vd-cli/src/live_commands.rs`
  - Wire `crates/vd-cli/src/cli.rs`, `config.rs`, `commands.rs`, `cup_commands.rs`, `session.rs`, and `lib.rs`
- [x] Verify:
  - `cargo fmt --all -- --check`
  - `cargo clippy --workspace --all-targets -- -D warnings`
  - `cargo test --workspace`

## Phase 3: Documentation & Final Verification
- [x] Update `docs/deployment.md` (Step 6 generic Race Director Firebase Auth & `vd-cli live clear` guide, keeping `VD_FIREBASE_AUTH=owner` for local emulator).
- [x] Update `README.md` with concise `vd-cli auth` and `vd-cli live clear` examples.
- [x] Verify all quality gates (Rust fmt/clippy/test, Web lint/typecheck/test/build, Python unittest, strict `LF` line endings across all modified/created files).
- [x] Close Track 14 (`[x]` in `conductor/tracks.md`, `"status": "completed"` in `metadata.json`, `Status: Completed` in `index.md`) after user confirmation.

## Phase 4: Automatic RTDB `databaseUrl` Persistence & Zero-Flag Discovery
- [x] Persist `StoredFirebaseAuth.database_url` from `/__/firebase/init.json` during `vd-cli auth login --hosting-url <URL>`.
- [x] Implement `resolve_stored_database_url` (including lazy fetch + cache for older auth files containing `hostingUrl`).
- [x] Implement `select_effective_firebase_url` with explicit `--firebase-url` override support.
- [x] Add `run`/`resume --no-firebase` opt-out and `replay --firebase` opt-in (keeping `replay` local-only by default).
- [x] Update `docs/deployment.md`, `README.md`, and Track 14 `spec.md` / `plan.md` for zero-flag usage and verify `CRLF=0` + zero `fpvfinland` references in `docs/deployment.md`.
