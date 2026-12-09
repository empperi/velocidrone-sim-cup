# Execution Plan: Track 10 (`firebase_cup_tracking_20261209`)

Follow TDD strictly for every code change (write failing tests first, confirm failure, implement minimal modular code passing all invariants, then verify format/lint/test gates).

## Phase 1: Firebase Project & Emulator Configuration
- [x] Add `.firebaserc` configuring default project `demo-velocidrone-sim-cup`.
- [x] Add `firebase.json` configuring RTDB rules (`database.rules.json`), Hosting (`web/dist` with SPA rewrite), and Emulators (`database` on `127.0.0.1:9005`, `hosting` on `127.0.0.1:5000`, `ui` on `127.0.0.1:4000`, `singleProjectMode: true`).
- [x] Add `database.rules.json` with default deny at root, public read & `auth != null` write on `/live` and `/cups`, and schema validation rules on `/cups/$cupId/config` and `/cups/$cupId/races/$raceSlug` (compatible with RTDB omitted empty arrays).
- [x] Update `.gitignore` with `firebase-debug.log`, `database-debug.log`, and `.firebase/`.
- [x] Add `web/.env.emulator.example` documenting `VITE_FIREBASE_RTDB_URL`.

## Phase 2: `vd-sinks` Emulator-Safe RTDB URLs & Cup RTDB Operations (TDD)
- [x] Add `url = { workspace = true }` to `crates/vd-sinks/Cargo.toml`.
- [x] Write failing unit/integration tests in `crates/vd-sinks/tests/firebase_rtdb.rs` covering:
  - Emulator URLs with `?ns=...` query params for `/live/*`, `/cups/<cupId>/config.json`, `/cups/<cupId>/races/<raceSlug>.json`, and `/cups.json` (with and without `auth=<token>`).
  - `validate_rtdb_slug` valid and invalid slug cases (empty, spaces, `/`, `.`, `?`, `#`, `>64` chars).
  - `FirebaseRtdbPublisher::{put_cup_config, put_cup_race, fetch_cups_snapshot}` against a local mock `axum` HTTP server verifying `PUT`/`GET`, query params, and JSON payloads.
- [x] Implement URL parsing/building, slug validation, `RtdbCupRecord`, and cup `PUT`/`GET` methods cleanly in `crates/vd-sinks/src/firebase.rs` and re-export in `crates/vd-sinks/src/lib.rs`.
- [x] Verify `cargo fmt`, `cargo clippy -p vd-sinks --all-targets -- -D warnings`, and `cargo test -p vd-sinks`.

## Phase 3: `vd-cli` Cup Subcommands & Finalize Auto-Publish (TDD)
- [x] Write failing tests in `crates/vd-cli/tests/` covering:
  - `SinksSection` `cup_id` TOML parsing + `--cup-id` / `--firebase-url` merging on `RunArgs`, `ResumeArgs`, and `ReplayArgs`.
  - `vd-cli cup` subcommands (`upsert-config`, `publish-race`, `seed`, `list`) against a mock HTTP RTDB server.
  - `SessionOutputs` auto-publishing `EventResult` to `/cups/<cup_id>/races/<event_id>.json` on `FinalizeEvent` (verifying local export still succeeds and non-fatal `DirectorAlert::SinkError` is emitted if Firebase publish fails).
  - `vd-cli replay --firebase-url ... --cup-id ...` streaming `/live/*` and auto-publishing finalized results.
- [x] Update `crates/vd-cli/src/cli.rs`, `crates/vd-cli/src/config.rs`, `crates/vd-cli/src/commands.rs`, `crates/vd-cli/src/session.rs`, `crates/vd-cli/src/lib.rs`, and add `crates/vd-cli/src/cup_commands.rs`.
- [x] Verify `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, and `cargo test --workspace`.

## Phase 4: Web UI RTDB URL Fix, `FirebaseCupAdapter`, `useCupData` & Multi-Cup Views (TDD)
- [x] Write failing Vitest specs in `web/tests/` covering:
  - `buildRtdbEndpointUrl` handling standard HTTPS RTDB URLs and emulator `?ns=` query URLs cleanly.
  - `FirebaseRtdbAdapter` streaming `/live.json?ns=...` against emulator-style URLs.
  - `FirebaseCupAdapter` handling SSE `put`/`patch` events at `/`, `/<cupId>`, `/<cupId>/config`, `/<cupId>/races`, `/<cupId>/races/<raceSlug>`, `null` deletion, RTDB omitted-empty-array normalization, and multi-cup `computeCupStandings` output.
  - `useCupData` source selection (`?source=static`, `?rtdb=`, `VITE_FIREBASE_RTDB_URL`, static fallback on connection error) and multi-cup selection state.
  - `CupStandingsView.vue` multi-cup selector, data-source badge, and `/cups/:cupId/races/:raceSlug` links.
  - `RaceDetailView.vue` lookup by `(cupId, raceSlug)` and legacy `(raceSlug)` plus `props.races` override.
- [x] Implement `web/src/adapters/rtdbUrl.ts`, refactor `web/src/adapters/firebaseRtdbAdapter.ts`, extend `web/src/adapters/parsers.ts`, reuse `parseCupConfig` in `web/src/plugins/cupDataPlugin.ts`, implement `web/src/adapters/firebaseCupAdapter.ts` and `web/src/composables/useCupData.ts`, and update `web/src/App.vue`, `web/src/router.ts`, `web/src/views/CupStandingsView.vue`, `web/src/views/RaceDetailView.vue`, `web/src/style.css`, and `web/package.json`.
- [x] Verify `npm run lint`, `npm run typecheck`, `npm test -- --run`, and `npm run build` in `web/`.

## Phase 5: Full Verification & Live Firebase Emulator Smoke Test
- [x] Run full Rust checks (`cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, `cargo build --release -p vd-cli`).
- [x] Run full Web checks (`npm run lint`, `npm run typecheck`, `npm test -- --run`, `npm run build`).
- [x] Start Firebase RTDB Emulator (`127.0.0.1:9005`) and execute live end-to-end smoke checks:
  - Verify `vd-cli cup seed data/cups` and `vd-cli cup list` against the running emulator.
  - Verify `vd-cli replay --instant --headless` with `--firebase-url` and `--cup-id` populates both `/live/*` and `/cups/<cupId>/races/<eventId>`.
  - Verify RTDB REST & SSE endpoints return valid JSON accepted by `database.rules.json`.
- [x] Mark all Track 10 tasks `[x]`, update `metadata.json` (`status: "completed"`) and `conductor/tracks.md` (`[x]`), and leave repository clean for commit.
