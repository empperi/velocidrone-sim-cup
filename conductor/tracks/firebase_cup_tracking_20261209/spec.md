# Specification: Firebase Cup Season Tracking, Web Data Flow & Emulators

## 1. Goal & Approved Architecture Decisions
Enable end-to-end Cup Season tracking in Firebase Realtime Database (RTDB), extend the Web UI to flow both live telemetry and season cup standings through Firebase with zero external SDK dependencies, and configure a local Firebase Emulator suite for deterministic development and testing.

Locked-in design choices:
1. **Database Layout:** Single Firebase **Realtime Database (RTDB)** storing both `/live/*` and `/cups/*`.
2. **Web UI Transport:** Extend the existing zero-dependency RTDB REST + native `EventSource` SSE adapter architecture (no Firebase JS SDK dependency), fixing emulator `?ns=` query URL handling for both `/live` and `/cups`.
3. **Web UI Cup Data Flow:** **Firebase primary with static `data/cups/` fallback** when no Firebase URL is configured or if Firebase is unreachable prior to an initial snapshot, plus a multi-cup season selector.
4. **CLI Publishing Flow:** Support **both** automatic cup race publishing on `FinalizeEvent` when `--cup-id` / `sinks.cup_id` is configured AND explicit `vd-cli cup` management subcommands (`upsert-config`, `publish-race`, `seed`, `list`).
5. **Local Development Infrastructure:** Firebase Emulators (RTDB Emulator, Hosting Emulator, and Emulator UI) configured on non-colliding loopback ports so `vd-cli`'s local HTTP/WS server (`127.0.0.1:9000`) can run simultaneously alongside the emulators.

---

## 2. Firebase RTDB Data Model, Rules & Emulator Configuration

### 2.1 RTDB Schema
- `/live/meta`: `LiveEventMeta` (existing live session metadata contract)
- `/live/standings_and_bracket`: `LiveBracketState` (existing live Time Trials & A–Z bracket matrix)
- `/live/active_heat`: `LiveActiveHeat` (existing 4 Hz coalesced active heat state)
- `/cups/<cupId>/config`: `CupConfig` camelCase JSON (`cupId`, `title`, `pointsByOverallRank`, `participationPoints`, `dropWorstNRaces`, `timeTrialFirstBonus`)
- `/cups/<cupId>/races/<raceSlug>`: `EventResult` camelCase JSON (`schemaVersion`, `event`, `completedAt`, `timeTrials`, `finals`, `overallStandings`)

### 2.2 Identifier Slug Invariant
- `<cupId>` and `<raceSlug>` MUST be non-empty, at most `64` ASCII characters long, and match `[A-Za-z0-9_-]`.

### 2.3 Security Rules (`database.rules.json`)
- Root default deny (`".read": false`, `".write": false`).
- `/live`: public `".read": true`, authenticated `".write": "auth != null"`.
- `/cups`: public `".read": true`, authenticated `".write": "auth != null"`.
- Schema `.validate` rules:
  - `/cups/$cupId/config`: requires `cupId`, `title`, `pointsByOverallRank`, `participationPoints`, `dropWorstNRaces`, `timeTrialFirstBonus` with appropriate types.
  - `/cups/$cupId/races/$raceSlug`: requires `schemaVersion === 1`, `event`, and `completedAt`. Do **not** require `timeTrials`, `finals`, or `overallStandings` keys in RTDB rules because RTDB omits empty arrays upon storage/normalization.

### 2.4 Emulator & Project Config (`firebase.json`, `.firebaserc`, `.gitignore`)
- `.firebaserc`: default demo project `demo-velocidrone-sim-cup`.
- `firebase.json`:
  - `database.rules`: `"database.rules.json"`
  - `hosting.public`: `"web/dist"` with SPA rewrite `** -> /index.html` and ignore patterns.
  - `emulators.database`: `host: "127.0.0.1"`, `port: 9005` (avoids colliding with `vd-cli` `local_ws_addr = 127.0.0.1:9000`).
  - `emulators.hosting`: `host: "127.0.0.1"`, `port: 5000`.
  - `emulators.ui`: `enabled: true`, `host: "127.0.0.1"`, `port: 4000`.
  - `emulators.singleProjectMode`: `true`.
- `.gitignore`: ignore `firebase-debug.log`, `database-debug.log`, `.firebase/`.
- `web/.env.emulator.example`: documents `VITE_FIREBASE_RTDB_URL=http://127.0.0.1:9005?ns=demo-velocidrone-sim-cup-default-rtdb`.

---

## 3. Rust `vd-sinks` & `vd-cli` Requirements

### 3.1 `vd-sinks` Emulator-Safe RTDB URLs & Cup Operations
- Parse and rewrite RTDB base URLs using `url::Url` in `crates/vd-sinks/src/firebase.rs`:
  - Preserve scheme, host, port, optional base path prefix, and existing query parameters (such as `?ns=demo-velocidrone-sim-cup-default-rtdb`) when appending `.json` subtree/resource paths.
  - Append `auth=<token>` query parameter cleanly without clobbering existing query parameters.
  - Reject non-`http`/`https` schemes, missing hosts, or whitespace.
- Add validated slug and Cup RTDB helpers:
  - `validate_rtdb_slug(slug: &str) -> Result<(), SinkError>`
  - `build_cup_config_url(database_url: &str, cup_id: &str) -> Result<String, SinkError>`
  - `build_cup_race_url(database_url: &str, cup_id: &str, race_slug: &str) -> Result<String, SinkError>`
  - `build_cups_root_url(database_url: &str) -> Result<String, SinkError>`
  - `RtdbCupRecord` struct representing a fetched `/cups/<cupId>` entry (`config`, `races` map).
  - `FirebaseRtdbPublisher::put_cup_config(&self, config: &CupConfig) -> Result<(), SinkError>`
  - `FirebaseRtdbPublisher::put_cup_race(&self, cup_id: &str, race_slug: &str, result: &EventResult) -> Result<(), SinkError>`
  - `FirebaseRtdbPublisher::fetch_cups_snapshot(&self) -> Result<BTreeMap<String, RtdbCupRecord>, SinkError>`

### 3.2 `vd-cli` Configuration, Subcommands & Auto-Publish
- Extend `SinksSection` (`vd-cli.toml`) with `pub cup_id: Option<String>`.
- Add `--cup-id <CUP_ID>` to `RunArgs`, `ResumeArgs`, and `ReplayArgs`, and add `--firebase-url <URL>` to `ReplayArgs`.
- Update `ResolvedRunOptions`, `ResolvedResumeOptions`, `ResolvedReplayOptions`, `merge_*_config`, and `commands::run_replay` so `replay` can also stream live `/live/*` updates and publish finalized cup results to Firebase/emulator when configured.
- In `crates/vd-cli/src/session.rs` on `StateDiff::EventFinalized(result)`:
  - Always write local `event-result-<id>.json` first.
  - When both Firebase publisher and validated `cup_id` are configured, publish `result` to `/cups/<cup_id>/races/<event_id>.json` best-effort (emit `DirectorAlert::SinkError` and log warning on failure so local export is never blocked or lost).
- Add `vd-cli cup` subcommand group in `crates/vd-cli/src/cli.rs` + `crates/vd-cli/src/cup_commands.rs`:
  - `vd-cli cup upsert-config <FILE> [--firebase-url <URL>] [--config <TOML>]`
  - `vd-cli cup publish-race --cup-id <CUP_ID> <FILE> [--race-slug <SLUG>] [--firebase-url <URL>] [--config <TOML>]`
  - `vd-cli cup seed <CUPS_DIR> [--firebase-url <URL>] [--config <TOML>]` (reads `<dir>/<cup>/cup-config.json` and `<dir>/<cup>/races/*.json`)
  - `vd-cli cup list [--firebase-url <URL>] [--config <TOML>]`
  - Resolve Firebase URL from `--firebase-url` or `vd-cli.toml` `[sinks].firebase_url`, and auth token from `VD_FIREBASE_AUTH` (or configured `firebase_auth_env`; e.g., `owner` for emulator).

---

## 4. Web UI (`web/`) Requirements

### 4.1 Emulator-Safe RTDB Endpoint Builder
- Add `web/src/adapters/rtdbUrl.ts` exposing `buildRtdbEndpointUrl(rtdbUrl: string, jsonPath: string): string` using `new URL(...)`:
  - Prepends `jsonPath` cleanly onto URL path while preserving existing `?ns=...` or query parameters and removing trailing slashes cleanly.
- Refactor `FirebaseRtdbAdapter` (`web/src/adapters/firebaseRtdbAdapter.ts`) to use `buildRtdbEndpointUrl(rtdbUrl, '/live.json')`.

### 4.2 Cup Parsers & RTDB Normalization
- Move `parseCupConfig` into `web/src/adapters/parsers.ts` (reused by `web/src/plugins/cupDataPlugin.ts` to eliminate duplication).
- Add `normalizeCupRecord` / RTDB normalization helpers in `parsers.ts` so `CupConfig` and `EventResult` retrieved from Firebase RTDB handle omitted empty arrays (`pointsByOverallRank`, `timeTrials`, `finals`, `overallStandings`, `heatResults`, `standings`) and numeric-keyed RTDB object maps cleanly.

### 4.3 `CupFeedAdapter`, `FirebaseCupAdapter` & `useCupData`
- Define `CupFeedAdapter`, `CupFeedCallbacks`, and `CupDataSourceMode` (`'firebase' | 'static'`).
- Implement `FirebaseCupAdapter` in `web/src/adapters/firebaseCupAdapter.ts`:
  - Connects via native `EventSource` SSE to `buildRtdbEndpointUrl(rtdbUrl, '/cups.json')`.
  - Maintains an in-memory mutable JSON subtree replica for `/cups`, applying `put` and `patch` SSE events by path (`/`, `/<cupId>`, `/<cupId>/config`, `/<cupId>/races`, `/<cupId>/races/<raceSlug>`), including `null` deletions.
  - Parses valid cups, aggregates each cup via `computeCupStandings(config, races)` from `web/src/cup-aggregator/aggregate.ts`, and emits sorted `LoadedCupDataset[]`.
- Implement `StaticCupAdapter` wrapping `virtual:cup-data` (`cupDatasets`).
- Implement `web/src/composables/useCupData.ts`:
  - Source selection rules (`selectCupSource`): `?source=static` forces static; else non-empty `?rtdb=` or `VITE_FIREBASE_RTDB_URL` selects Firebase RTDB; else static fallback.
  - Exposes reactive `datasets`, `status` (`'connecting' | 'firebase' | 'fallback' | 'static'`), `error`, and `selectedCupId` / selection helpers.
  - Graceful fallback: if Firebase emits an error or fails before delivering an initial snapshot, falls back cleanly to static `cupDatasets` and reports status `'fallback'` instead of leaving an empty screen.
  - Provided once at app root (`web/src/App.vue`) via `provide`/`inject` so navigating between `/`, `/cups/:cupId/races/:raceSlug`, and `/live` never drops or restarts the `/cups` SSE connection.

### 4.4 Views, Routing & Tooling
- Routes in `web/src/router.ts`:
  - `/` (`cup-standings`)
  - `/cups/:cupId/races/:raceSlug` (`cup-race-detail`, `props: true`)
  - `/races/:raceSlug` (`race-detail`, `props: true` — preserved for backward compatibility and deep links)
  - `/live` (`live-race`)
- `CupStandingsView.vue`:
  - Consumes shared `useCupData` context while preserving `props.dataset` override for unit tests.
  - Displays season selector pills/tabs when `datasets.length > 1`.
  - Renders accurate data-source badge (`Firebase Live`, `Connecting…`, `Static Fallback`, `Static Build`).
  - Links race pills and table headers to `/cups/${activeDataset.cupId}/races/${race.raceSlug}`.
- `RaceDetailView.vue`:
  - Accepts optional `cupId` + `raceSlug` (and preserves `props.races` override for unit tests), looking up the matching race in the reactive datasets.
  - Includes accurate `← Cup Standings` navigation back to `/`.
- `web/package.json`: add `"dev:emulator": "vite --port 5173 --mode emulator"` script for smooth local development alongside Firebase Emulators.

---

## 5. Non-Negotiable Code & Verification Constraints
- Pure functional core / thin imperative I/O shell; maximum 1 level of `if`/`match` nesting; zero `continue` or `break`.
- Rust strict lints (`missing_docs`, `unwrap_used`, `expect_used`, `indexing_slicing`, `cognitive_complexity`, `too_many_lines`).
- TypeScript/Vue strict ESLint (`max-depth: 1`, `complexity: 8`, `max-lines-per-function: 45`, no `Date.now()`/`performance.now()` outside `web/src/clock.ts`).
- Separate `tests/` files only; strict `LF` (`\n`) line endings.
- Must pass all Rust + Web format/lint/typecheck/test/build checks AND complete a live end-to-end verification run against the local Firebase RTDB Emulator (`127.0.0.1:9005`).
