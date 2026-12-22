# Specification: Resilient Firebase RTDB SSE Streaming & Missing Cup Config Warning

## 1. Problem & Root Causes

Findings from the live 2026-12-22 race (`winter-cup-2027` / `cup27-race-1`) and direct inspection of the live Firebase RTDB SSE endpoints (`europe-west1`):

### A. Web `/live` SSE Flakiness & Freeze Until Manual Refresh
1. **No `keep-alive` watchdog:** Live Firebase RTDB sends `event: keep-alive` every ~30s over an HTTP/1.1 `Connection: close` SSE stream. Neither `FirebaseRtdbAdapter` nor `FirebaseCupAdapter` listens to `keep-alive` or enforces an inactivity watchdog, so half-open TCP, NAT, proxy, or mobile background sockets stall silently until the 3-minute `isMetaStale` timeout flips the UI to **Offline** — with page refresh as the only recovery.
2. **No reconnect loop on `error` / `CLOSED`:** When `EventSource` encounters transient HTTP errors, TLS hiccups, `cancel`, `auth_revoked`, or enters `readyState === CLOSED` (`2`), browsers stop retrying permanently. Both adapters only invoke `onConnectionChange(false)` and never tear down and recreate `EventSource`.
3. **No `online` / `visibilitychange` recovery:** Returning to a backgrounded tab or regaining network connectivity on mobile does not force-reconnect a stalled stream.
4. **No RTDB tree merging on `/live`:** Unlike `FirebaseCupAdapter` (which merges incremental `put`/`patch` events into an immutable JSON tree via `applyRtdbTreeEvent`), `FirebaseRtdbAdapter` expects every event to contain a full standalone `meta`, `standings_and_bracket`, or `active_heat` object and silently drops partial patches or nested paths (such as `/meta/updatedAt` or `/active_heat/pilots`). Dropped `/meta/updatedAt` updates can freeze `meta.updatedAt` and trip the 3-minute staleness timeout.
5. **Aggressive full-screen Offline flash:** `useLiveRaceFeed` flips directly from `'live'` to `'offline'` on any transient SSE disconnect, replacing the entire live dashboard with the full-screen `"Event Offline"` card instead of preserving the last live state behind a compact `"Reconnecting…"` badge.

### B. Missing `/cups/<cupId>/config` Footgun
- Finalized race results stored under `/cups/<cupId>/races/<slug>` are invisible on the Cup Standings page when `/cups/<cupId>/config` has not been uploaded, because `parseSingleCupRecord` requires `config` (for the season title and points table).
- `vd-cli run` / `vd-cli resume` currently emits no startup warning when `--cup-id` is set and `/cups/<cupId>/config` is missing in Firebase RTDB.

## 2. Phase 1: Shared Resilient RTDB SSE Transport & Tree Merging (`web/`)

### `web/src/adapters/rtdbNormalize.ts`
- Move `applyRtdbTreeEvent` (and its pure helpers `applyPatchToRecord` / `updateAtPath`) from `firebaseCupAdapter.ts` into `rtdbNormalize.ts`.
- Re-export `applyRtdbTreeEvent` from `firebaseCupAdapter.ts` to keep existing imports backwards-compatible.

### `web/src/adapters/rtdbSseStream.ts` (new)
- Constants:
  - `export const DEFAULT_SSE_STALL_TIMEOUT_MS = 45_000;` (1.5× Firebase's ~30s `keep-alive` interval)
  - `export const DEFAULT_SSE_BASE_RETRY_MS = 1_000;`
  - `export const DEFAULT_SSE_MAX_RETRY_MS = 15_000;`
- Pure backoff helper:
  - `export function computeSseReconnectDelayMs(attempt: number, baseMs = DEFAULT_SSE_BASE_RETRY_MS, maxMs = DEFAULT_SSE_MAX_RETRY_MS): number` (`1s → 2s → 4s → 8s → 15s` cap).
- Extend `EventSourceLike` with optional `readonly readyState?: number;` (re-export from `firebaseRtdbAdapter.ts` so existing callers remain compatible).
- `subscribeRtdbSseStream(options)`:
  - Injectable `clock?: Clock` (default `new SystemClock()` — zero direct `Date.now()` outside `src/clock.ts`), `stallTimeoutMs`, `baseRetryMs`, `maxRetryMs`, `createEventSource`, and optional wake-up event targets for `online` and `visibilitychange`.
  - Handles `open`, `put`, `patch`, `keep-alive`, `cancel`, `auth_revoked`, and `error`:
    - Resets the stall watchdog on `open`, `put`, `patch`, and `keep-alive`.
    - Resets retry attempt counter to `0` on `open`.
    - On `error`, `cancel`, `auth_revoked`, or stall watchdog expiry: closes the active `EventSource`, calls `onConnectionChange(false)`, and schedules a fresh `EventSource` using `computeSseReconnectDelayMs(attempt)`.
    - On browser `online` event or `visibilitychange` transitioning to visible after a stall gap: cancels any pending backoff timer and reconnects immediately.
  - Returns an idempotent `unsubscribe()` that clears all timers, removes wake-up listeners, and closes the active `EventSource`.

### `web/src/adapters/firebaseRtdbAdapter.ts`
- Refactor `FirebaseRtdbAdapter` to use `subscribeRtdbSseStream` instead of raw `EventSource`.
- Maintain an immutable local `/live` tree updated via `applyRtdbTreeEvent(tree, parsed.path, parsed.data, isPut)`.
- Add pure helper `affectedLiveSubtrees(path: string)` returning which of `meta`, `standings_and_bracket`, and `active_heat` changed so partial patches and nested paths (e.g. `/meta/updatedAt`, `/active_heat/pilots`) merge cleanly and emit normalized updates (or `null` when deleted).

### `web/src/adapters/firebaseCupAdapter.ts`
- Refactor `FirebaseCupAdapter` to use `subscribeRtdbSseStream` so `/cups.json` inherits the same keep-alive watchdog, exponential-backoff reconnect, and wake-up recovery.

## 3. Phase 2: Non-Destructive `'reconnecting'` Live UX (`web/`)

### `web/src/composables/useLiveRaceFeed.ts`
- Extend `LiveConnectionStatus`:
  ```ts
  export type LiveConnectionStatus = 'connecting' | 'live' | 'reconnecting' | 'offline';
  ```
- Export `export const DEFAULT_RECONNECT_GRACE_MS = 15_000;` and add optional `readonly reconnectGraceMs?: number | undefined;` to `UseLiveRaceFeedOptions`.
- Track disconnect start timestamp via the injected `Clock`:
  - When `!connected && hasConnectedOnce && meta?.active === true && !isStale`, stay `'reconnecting'` until `now - disconnectedAt > reconnectGraceMs` (preserving last-known `meta`, `bracket`, and `activeHeat`), then transition to `'offline'`.
  - On reconnect (`connected === true`), clear `disconnectedAt` and return immediately to `'live'` (unless empty/inactive/stale).
  - Never call `Date.now()` directly outside `src/clock.ts`.

### `web/src/views/LiveRaceView.vue`
- Keep the live dashboard visible during `'reconnecting'` instead of replacing it with the full-screen `"Event Offline"` card.
- Swap the green `Live` badge for an amber `"Reconnecting…"` badge while `status === 'reconnecting'`.

### `web/src/overlay/overlayHelpers.ts`
- Update `resolveOverlayMode` to keep OBS `/overlay` visible during `'reconnecting'` (return `'hidden'` only when `options.demo === false && status !== 'live' && status !== 'reconnecting'`).

## 4. Phase 3: Missing Cup Config Startup Warning (`vd-sinks` & `vd-cli`)

### `crates/vd-sinks/src/firebase.rs`
- Add `pub async fn has_cup_config(&self, cup_id: &str) -> Result<bool, SinkError>` sending an authenticated `GET /cups/<cupId>/config.json` and returning `Ok(!value.is_null())` (validating `cup_id` with `validate_rtdb_slug` and reusing `execute_with_auth`).

### `crates/vd-cli/src/session.rs`
- During live/resume session startup (`run_live_runner` / `run_live_session_with_heartbeat`), when `cup_target` is configured, call `has_cup_config` non-fatally.
- If it returns `Ok(false)`, push a clear log line and `DirectorAlert::SinkError` (or dedicated warning log + alert without introducing breaking schema changes to `DirectorAlert`): e.g. `"Cup config missing at /cups/<cupId>/config — results will not appear on Cup Standings until you run: vd-cli cup upsert-config <cup-config.json>"`.
- If the check itself fails due to transient network error, log a warning and do not abort startup.

## 5. Non-Goals / Out of Scope
- Migrating `web/` to the full `firebase/database` SDK (keeping zero-SDK lightweight REST/SSE architecture).
- Modifying `vd-protocol` WebSocket keep-alive logic (verified 79 min, 0 disconnects on 2026-12-22).
- Changing `database.rules.json` or Firebase Hosting headers.
- Changing `DirectorAlert` wire schema unless required.

## 6. Acceptance Criteria
- [ ] `rtdbSseStream.ts` implements `keep-alive` watchdog (`45s`), capped exponential backoff (`1s → 2s → 4s → 8s → 15s`), `error`/`cancel`/`auth_revoked`/`CLOSED` reconnect, `online`/`visibilitychange` wake-up recovery, and clean idempotent `unsubscribe()` using injected `Clock`.
- [ ] `FirebaseRtdbAdapter` merges incremental `put`/`patch` events and nested paths (`/meta/updatedAt`, `/active_heat/pilots`, etc.) via `applyRtdbTreeEvent` and emits normalized snapshots; `FirebaseCupAdapter` shares `subscribeRtdbSseStream`.
- [ ] `useLiveRaceFeed` exposes `'reconnecting'` for `DEFAULT_RECONNECT_GRACE_MS` (`15s`) on transient disconnects when an active race was already live, `LiveRaceView` renders an amber `"Reconnecting…"` badge while keeping data visible, and OBS `/overlay` stays visible during brief reconnects.
- [ ] `vd-sinks::FirebaseRtdbPublisher::has_cup_config` and `vd-cli` startup check warn clearly when `/cups/<cupId>/config` is missing without blocking session startup.
- [ ] All Web and Rust tests pass using Fakes + `FakeClock` (no `vi.mock()`), max 1-level nesting, zero `continue`/`break`, zero direct `Date.now()` outside `src/clock.ts`, and strictly `LF` (`\n`) line endings.
- [ ] Web gates (`lint`, `typecheck`, `test -- --run`, `VITE_DISABLE_STATIC_CUP_DATA=true npm --prefix web run build`) and Rust gates (`fmt`, `clippy -D warnings`, `test --workspace`) pass.
