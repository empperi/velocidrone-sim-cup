# Execution Plan: Resilient Firebase RTDB SSE Streaming & Missing Cup Config Warning

Track: `web_sse_resilience_20261222`

## Phase 1: Shared Resilient RTDB SSE Transport & Tree Merging (`web/`)
- [x] Move `applyRtdbTreeEvent` (and pure helpers) into `web/src/adapters/rtdbNormalize.ts` and re-export it from `web/src/adapters/firebaseCupAdapter.ts`.
- [x] Create `web/src/adapters/rtdbSseStream.ts` exporting `DEFAULT_SSE_STALL_TIMEOUT_MS`, `DEFAULT_SSE_BASE_RETRY_MS`, `DEFAULT_SSE_MAX_RETRY_MS`, `computeSseReconnectDelayMs`, `EventSourceLike` (with optional `readyState`), and `subscribeRtdbSseStream` (`open`/`put`/`patch`/`keep-alive`/`cancel`/`auth_revoked`/`error`, stall watchdog, capped exponential backoff, `online`/`visibilitychange` wake-up, injectable `Clock` and event targets, idempotent `unsubscribe`).
- [x] Refactor `web/src/adapters/firebaseRtdbAdapter.ts` to use `subscribeRtdbSseStream`, maintain an immutable local `/live` tree via `applyRtdbTreeEvent`, and emit affected subtrees (`meta`, `bracket`, `activeHeat`) on both root and nested `put`/`patch` events.
- [x] Refactor `web/src/adapters/firebaseCupAdapter.ts` to use `subscribeRtdbSseStream`.
- [x] Add unit and fake-transport tests in `web/tests/adapters.test.ts` covering `computeSseReconnectDelayMs`, `keep-alive` resetting the watchdog, stall-triggered reconnect, `error`/`cancel`/`auth_revoked` backoff reconnect, `online`/`visibilitychange` wake-up, `/live` nested patch merging (e.g. `/meta/updatedAt`, `/active_heat/pilots`), and clean `unsubscribe()`.

## Phase 2: Non-Destructive `'reconnecting'` Live UX (`web/`)
- [x] Extend `LiveConnectionStatus` in `web/src/composables/useLiveRaceFeed.ts` with `'reconnecting'`, export `DEFAULT_RECONNECT_GRACE_MS = 15_000`, and track disconnect duration via injected `Clock`.
- [x] Update `web/src/views/LiveRaceView.vue` to keep the live dashboard visible during `'reconnecting'` with an amber `"Reconnecting…"` badge.
- [x] Update `web/src/overlay/overlayHelpers.ts` so OBS `/overlay` stays visible during `'reconnecting'`.
- [x] Add/update tests in `web/tests/useLiveRaceFeed.test.ts`, `web/tests/views.test.ts`, and `web/tests/overlayHelpers.test.ts` using `FakeClock` and `FakeRaceFeedAdapter`.

## Phase 3: Missing Cup Config Startup Warning (`vd-sinks` & `vd-cli`)
- [x] Add `pub async fn has_cup_config(&self, cup_id: &str) -> Result<bool, SinkError>` to `FirebaseRtdbPublisher` in `crates/vd-sinks/src/firebase.rs`.
- [x] Add a non-fatal startup check in `crates/vd-cli/src/session.rs` that logs and alerts clearly when `cup_target` is configured and `/cups/<cupId>/config` is missing.
- [x] Add tests in `crates/vd-sinks/tests/` and `crates/vd-cli/tests/session_integration_tests.rs` verifying `has_cup_config` (`true`/`false`/slug validation) and the non-fatal startup warning.

## Phase 4: Quality Gates & Verification
- [x] Verify strictly `LF` (`\n`) line endings across all created and modified files.
- [x] Run Web quality gates:
  - `npm --prefix web run lint`
  - `npm --prefix web run typecheck`
  - `npm --prefix web test -- --run`
  - `VITE_DISABLE_STATIC_CUP_DATA=true npm --prefix web run build`
- [x] Run Rust quality gates:
  - `cargo fmt --all -- --check`
  - `cargo clippy --workspace --all-targets -- -D warnings`
  - `cargo test --workspace`
- [x] Note deployment path: pushing the web fix to `main` triggers `.github/workflows/firebase-deploy.yml` to update `https://simcup.fpvfinland.fi`.
