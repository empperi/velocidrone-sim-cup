# Execution Plan: Track 11 (`obs_broadcast_overlay_20261212`)

Follow TDD strictly for every code change (write failing tests first, confirm failure, implement minimal modular code passing all invariants, then verify format/lint/test gates). Phases 1 and 2 have disjoint file ownership (`web/` vs. `crates/vd-sinks/`) and may execute in parallel via subagents.

## Phase 1: Web Broadcast Overlay & Chromeless Mode (`web/`, TDD)
- [x] Write failing unit tests in `web/tests/overlayHelpers.test.ts` covering:
  - `parseOverlayOptions` (`scene`, `anchor`, `scale` clamped `0.5..2.0`, `bg=checker`, `demo=1`).
  - `resolveOverlayMode` across `offline`/`connecting`/`lobbySetup`/`timeTrials`/`bracketPreview`/`finalsRunning`/`eventCompleted`, active heat vs staging, and `?scene=hud|bracket|tt` + `?demo=1`.
  - `selectOverlayAdapter` priority (`?demo=1`, `?ws=`, `?source=local`, `?rtdb=`, `envRtdbUrl`, and host-matched `ws://<location.host>/ws` when served from `vd-cli`).
- [x] Implement `web/src/overlay/overlayDemoData.ts` and `web/src/overlay/overlayHelpers.ts` (zero `Date.now()` calls).
- [x] Add chromeless `/overlay` route (`meta: { chromeless: true }`) in `web/src/router.ts` and chromeless/transparent `overlay-mode` handling in `web/src/App.vue` (skipping top nav & Cup SSE when chromeless).
- [x] Implement broadcast HUD components and styles:
  - `web/src/components/overlay/OverlayPositionTower.vue` (live position tower + 2.5s gap hold + `+LAP`/`FINISH!` flash + countdown pill).
  - `web/src/components/overlay/OverlayStagingCard.vue` (Final standings with bump-up cutline + compact Top-10 Time Trials leaderboard).
  - `web/src/components/overlay/OverlayBracketCard.vue` (A–Z bracket ladder for `?scene=bracket`).
  - `web/src/views/OverlayView.vue` (transparent `1920×1080` stage, anchor/scale/checkerboard preview).
  - Broadcast & transparent CSS rules in `web/src/style.css`.
- [x] Write failing component/view tests in `web/tests/overlayViews.test.ts` covering `/overlay` demo rendering, countdown badge, live tower transitions, intermission cutline card, `?scene=bracket`, and hidden transparent state when offline.
- [x] Verify `npm --prefix web run lint`, `npm --prefix web run typecheck`, `npm --prefix web test -- --run`, and `npm --prefix web run build` (emits `web/dist/`).

## Phase 2: `vd-sinks` Embedded Web Asset Serving (`crates/vd-sinks/`, TDD)
- [x] Add `rust-embed = { version = "8", features = ["interpolate-folder-path"] }` to `crates/vd-sinks/Cargo.toml`.
- [x] Write failing tests in `crates/vd-sinks/tests/local_ws_tests.rs` covering:
  - `content_type_for_path` across `.html`, `.js`, `.css`, `.svg`, `.png`, `.json`, `.woff2`, and unknown extensions.
  - `resolve_spa_asset_path` across `/`, `/overlay`, `/live`, `/races/01-opener`, `/assets/app.js`, and `..` traversal rejection.
  - Live `axum` router responses for `GET /overlay` (`200 text/html` when built), missing asset `404`, and existing `/health`, `/api/snapshot`, and `/ws` routes.
- [x] Implement `crates/vd-sinks/src/overlay_assets.rs`, wire fallback asset handler into `crates/vd-sinks/src/local_ws.rs`, and re-export pure helpers in `crates/vd-sinks/src/lib.rs`.
- [x] Verify `cargo fmt --all -- --check`, `cargo clippy -p vd-sinks --all-targets -- -D warnings`, and `cargo test -p vd-sinks`.

## Phase 3: Docs, Final Workspace Verification & Live Smoke Test
- [x] Add an **OBS Broadcast Overlay** section to `README.md` (`http://127.0.0.1:9000/overlay`, `1920×1080`, query params).
- [x] Run `npm --prefix web run lint`, `npm --prefix web run typecheck`, `npm --prefix web test -- --run`, and `npm --prefix web run build` (must run BEFORE Rust builds so `rust-embed` packs the latest bundle).
- [x] Run `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, `cargo build -p vd-cli`, and `cargo build --release -p vd-cli`.
- [x] Run a live HTTP + WebSocket smoke check against `vd-cli replay` verifying `GET /overlay`, hashed `/assets/*.js` & `/assets/*.css`, `GET /api/snapshot`, and `/ws` telemetry work cleanly on loopback.
- [ ] Mark Track 11 `[x]` in `plan.md`, `metadata.json` (`status: "completed"`), `index.md`, and `conductor/tracks.md`, then commit cleanly after user verification.
