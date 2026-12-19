# Specification: Race-Night Operations & Crash-Proof Live Status

## 1. Goal & Motivation

Make real race nights operationally resilient before integrating external consumer websites:
- Eliminate "ghost LIVE" badges caused by `vd-cli` crashing or losing power while `/live/meta.active` remains `true` in Firebase RTDB.
- Provide safe CLI cleanup commands for removing test/accidental races and cups without opening the Firebase Console.
- Provide starter config scaffolding (`vd-cli init`) so a new Race Director can bootstrap `vd-cli.toml` and `cup-config.json` without hand-authoring JSON/TOML.
- Document the immutable `v0.1.0` tagged release verification step.

All code, defaults, and `docs/deployment.md` remain completely generic; `docs/fpvfinland-integration.md` is the dedicated external integration contract.

## 2. Crash-Proof `/live/meta` Heartbeat (`vd-cli`)

In `crates/vd-cli/src/session.rs`:
- Add `pub const DEFAULT_LIVE_HEARTBEAT_INTERVAL: Duration = Duration::from_secs(60);`.
- During live and resumed sessions (`run_live_runner`), whenever `state.active` is `true`, emit a lightweight periodic `/live/meta` refresh every 60 seconds:
  - Set `state.updated_at = clock.now()`.
  - Publish `state.to_live_meta()` to `LocalLiveHub` and `FirebaseRtdbPublisher`.
  - Do **not** write checkpoints, `standings_and_bracket`, or `active_heat` (keeps RTDB write traffic and disk I/O minimal).
- Keep `run_replay_session` completely deterministic with **no** wall-clock heartbeat loop.
- Extract an injectable/testable heartbeat interval helper so tests verify emission using `FakeClock` without sleeping 60 real seconds.
- On clean session shutdown, existing `active: false` meta publication continues to flip spectators offline immediately.

## 3. Client-Side Staleness Detection (`web/`)

In `web/src/composables/useLiveRaceFeed.ts`:
- Add constants:
  - `export const DEFAULT_LIVE_STALE_TIMEOUT_MS = 180_000;` (3 minutes = 3× heartbeat interval).
  - `export const DEFAULT_STALE_CHECK_INTERVAL_MS = 15_000;` (15-second tick).
- Add pure helper:
  ```ts
  export function isMetaStale(
    meta: LiveEventMeta | null,
    now: UnixMicros,
    staleAfterMs: number,
  ): boolean
  ```
  Returns `true` when `meta !== null && meta.active && Number.isFinite(staleAfterMs) && (now - meta.updatedAt) > staleAfterMs * 1000`.
- Extend `useLiveRaceFeed(adapter, options?: { clock?: Clock; staleAfterMs?: number; checkIntervalMs?: number })`:
  - Defaults `clock` to `new SystemClock()` (`web/src/clock.ts`; tests inject `FakeClock`).
  - Maintains a reactive `nowMicros` `shallowRef` ticked via `setInterval` every `checkIntervalMs` and cleared on `onScopeDispose`.
  - Never calls `Date.now()` directly outside `web/src/clock.ts`.
- Expose `isStale: ComputedRef<boolean>` on `LiveRaceFeedState`.
- Update `deriveLiveStatus` so a stale `meta` transitions `status` to `'offline'`.

View updates:
- **`web/src/views/LiveRaceView.vue`:** Render the clean offline state when `isStale` is `true` (no pulsing live indicator) with a subtle message: `"Broadcast heartbeat timed out — waiting for Race Director to reconnect."`
- **`web/src/views/OverlayView.vue`:** Pass `staleAfterMs: Number.POSITIVE_INFINITY` when `options.value.demo !== false` so deterministic `?demo=...` fixtures never expire, while real live `/overlay` sessions automatically hide stalled/crashed broadcasts.

## 4. Cup Cleanup Commands (`vd-sinks` & `vd-cli`)

### `vd-sinks` (`crates/vd-sinks/src/firebase.rs`)
Add authenticated `DELETE` helpers reusing `validate_rtdb_slug` and the existing single `401` token-refresh retry path:
- `pub async fn delete_cup_race(&self, cup_id: &str, race_slug: &str) -> Result<(), SinkError>` — sends `DELETE /cups/<cupId>/races/<raceSlug>.json`.
- `pub async fn delete_cup(&self, cup_id: &str) -> Result<(), SinkError>` — sends `DELETE /cups/<cupId>.json`.

### `vd-cli` (`crates/vd-cli/src/cli.rs` & `cup_commands.rs`)
- `vd-cli cup delete-race <RACE_SLUG> --cup-id <CUP_ID> [--yes] [--firebase-url ...] [--auth-file ...] [--config ...]`
  - Requires typing `yes` interactively unless `--yes` is passed.
- `vd-cli cup delete-cup <CUP_ID> [--yes] [--firebase-url ...] [--auth-file ...] [--config ...]`
  - Requires typing `<CUP_ID>` interactively unless `--yes` is passed.
- Both commands reuse zero-flag stored `databaseUrl` resolution, `VD_FIREBASE_AUTH` / refresh-token precedence, and the loopback auth safety guard.
- Pure confirmation check helpers keep I/O thin and unit-testable.

## 5. Starter Config Scaffolding (`vd-cli init`)

In `crates/vd-cli/src/cli.rs` and a dedicated module `crates/vd-cli/src/init_commands.rs` (re-exported from `lib.rs`):
- `vd-cli init [--dir <PATH>] [--cup-id <SLUG>] [--cup-title <TITLE>] [--force]`
- Pure template builders generating:
  - `vd-cli.toml` — generic, commented starter config covering `[event]`, `[velocidrone]`, and `[sinks]` defaults.
  - `cup-config.json` — valid `CupConfig` JSON with standard `pointsByOverallRank` (`[25, 20, 16, 13, 11, 10, 9, 8, 7, 6, 5, 4, 3, 2, 1]`), `participationPoints: 2`, `dropWorstNRaces: 1`, `timeTrialFirstBonus: 1`, and validated `cupId` slug (defaults to `"2027-season"` / `"2027 Season Cup"` when omitted).
- Writes files cleanly into `--dir` (default `.`), creating parent directories if missing.
- Refuses to overwrite existing `vd-cli.toml` or `cup-config.json` unless `--force` is passed.

## 6. Documentation & Tagged Release Verification

- **`docs/deployment.md` (generic):**
  - Document `vd-cli init`, `vd-cli cup delete-race`, and `vd-cli cup delete-cup`.
  - Document the 60-second `/live/meta` heartbeat and 3-minute client staleness timeout.
  - Add a short checklist item for cutting an immutable `v0.1.0` tag to verify the non-prerelease GitHub Release path.
- **`docs/fpvfinland-integration.md`:**
  - Document the 60-second heartbeat guarantee and the exact staleness formula for `GET /live/meta.json`:
    ```ts
    const LIVE_STALE_TIMEOUT_MS = 180_000;
    const isLive =
      meta?.active === true && Date.now() - meta.updatedAt / 1000 <= LIVE_STALE_TIMEOUT_MS;
    ```

## 7. Non-Goals / Out of Scope

- Server-side Firebase Cloud Functions or RTDB TTL triggers (zero-cost client staleness check avoids Blaze plan requirements).
- Automatic retry/deletion of local checkpoint or capture files during `cup delete-race` / `cup delete-cup`.
- Interactive multi-step wizard prompts inside `vd-cli init`.

## 8. Acceptance Criteria

- [ ] `run_live_runner` refreshes `/live/meta` every 60s (`DEFAULT_LIVE_HEARTBEAT_INTERVAL`) while `state.active == true` without writing checkpoints/brackets/active heat; `run_replay_session` stays deterministic.
- [ ] `useLiveRaceFeed` exposes `isStale`, marks stale `meta` (`> 180_000 ms` old) as `'offline'` using injected `Clock` (`FakeClock`-tested), `LiveRaceView` displays the timeout message without a pulsing dot, and `?demo=...` overlays never expire.
- [ ] `vd-sinks` implements validated, auth-retried `delete_cup_race` and `delete_cup`.
- [ ] `vd-cli cup delete-race` and `vd-cli cup delete-cup` enforce interactive confirmation unless `--yes` is given and support zero-flag stored `databaseUrl` resolution.
- [ ] `vd-cli init` generates valid generic `vd-cli.toml` and `cup-config.json` and refuses to overwrite without `--force`.
- [ ] `docs/deployment.md` (generic) and `docs/fpvfinland-integration.md` document heartbeat, staleness, cleanup, and scaffolding commands.
- [ ] All Rust, Web, and LF line-ending quality gates pass.
