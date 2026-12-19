# Execution Plan: Track 14 (`vd_cli_firebase_auth_20261219`)

Follow TDD strictly for every code change (write failing tests first, confirm failure, implement minimal modular code passing all invariants, then verify format/lint/test gates). Use `assert_eq!` / `assert_ne!` instead of `assert!(*.is_empty())` to satisfy Rust 1.100 `clippy::assert_is_empty`.

## Phase 1: `vd-sinks` Firebase Auth, Token Manager & Live Clear (TDD)
- [ ] Write failing tests first:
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
- [ ] Implement:
  - `crates/vd-sinks/src/firebase_auth.rs`
  - `crates/vd-sinks/src/firebase.rs` (`with_auth_source`, `with_clock`, `FirebaseTokenManager` integration, single 401 refresh-retry, `delete_live_root`)
  - `crates/vd-sinks/src/lib.rs` (re-export public auth items)
- [ ] Verify:
  - `cargo fmt --all -- --check`
  - `cargo clippy -p vd-sinks --all-targets -- -D warnings`
  - `cargo test -p vd-sinks`

## Phase 2: `vd-cli` Config, Auth & Live Clear Commands (TDD)
- [ ] Write failing tests first:
  - `crates/vd-cli/tests/cli_config_tests.rs`: TOML `[sinks]` `firebase_api_key` / `firebase_auth_file` parsing, `clap` parsing for `auth login|status|logout`, `live clear`, `--auth-file` on `run`/`replay`/`resume`/`cup`, and `resolve_firebase_auth_source` precedence + loopback safety guard.
  - `crates/vd-cli/tests/auth_commands_tests.rs`: end-to-end `auth login` (mock `/__/firebase/init.json` + mock Identity Toolkit + `--password-env`), `auth status` (no secret leakage), refresh-backed `cup` command & `live clear` (`DELETE /live.json`) against local mock servers, and idempotent `auth logout`.
  - `crates/vd-cli/tests/cup_commands_tests.rs` & `crates/vd-cli/tests/session_integration_tests.rs`: verify `FirebaseAuthSource` wiring works cleanly with existing `StaticToken` and `RefreshToken` paths.
- [ ] Implement:
  - `crates/vd-cli/src/auth_commands.rs` (including masked password input via `crossterm` when `--password-env` is omitted)
  - `crates/vd-cli/src/live_commands.rs`
  - Wire `crates/vd-cli/src/cli.rs`, `config.rs`, `commands.rs`, `cup_commands.rs`, `session.rs`, and `lib.rs`
- [ ] Verify:
  - `cargo fmt --all -- --check`
  - `cargo clippy --workspace --all-targets -- -D warnings`
  - `cargo test --workspace`

## Phase 3: Documentation & Final Verification
- [ ] Update `docs/deployment.md` (Step 6 generic Race Director Firebase Auth & `vd-cli live clear` guide, keeping `VD_FIREBASE_AUTH=owner` for local emulator).
- [ ] Update `README.md` with concise `vd-cli auth` and `vd-cli live clear` examples.
- [ ] Verify all quality gates (Rust fmt/clippy/test, Web lint/typecheck/test/build, Python unittest, strict `LF` line endings across all modified/created files).
- [ ] Close Track 14 (`[x]` in `conductor/tracks.md`, `"status": "completed"` in `metadata.json`, `Status: Completed` in `index.md`) after user confirmation.
