# Tracks Registry

Central index of all Conductor development tracks for **Velocidrone Simulator Racing Cup Tracker**.

Status legend: `[ ]` Pending / New · `[~]` In Progress · `[x]` Completed

## Active & Planned Tracks

- [x] **Track: ws_protocol_capture_20261206** — Cargo workspace skeleton, Velocidrone WebSocket raw `.jsonl` capture CLI, live operator markers, and offline protocol inspector (`./tracks/ws_protocol_capture_20261206/`)
- [x] **Track: vd_types_contract_20261206** — Canonical `vd-types` domain/export contract (`ts-rs`) and defensive Velocidrone wire parser in `vd-protocol` verified against real `.jsonl` fixtures (`./tracks/vd_types_contract_20261206/`)
- [x] **Track: vd_core_engine_20261206** — Pure synchronous race engine & state reducer (`vd-core`): cumulative `racedata` diffing, Time Trials, Bump-Up Finals seeding + `proptest`, scoring, and real `.jsonl` replay (`./tracks/vd_core_engine_20261206/`)
- [x] **Track: vd_sinks_transport_20261206** — Atomic checkpoints, `EventResult` export, local `axum` HTTP/WS server, and 4 Hz coalesced Firebase RTDB REST publisher (`./tracks/vd_sinks_transport_20261206/`)
- [x] **Track: web_live_and_cup_20261206** — Vue 3 + Vite + TypeScript frontend (`web/`): build-time Cup Standings SSG, `/races/:raceSlug`, `RaceFeedAdapter`, and animated `/live` tracker (`./tracks/web_live_and_cup_20261206/`)
- [x] **Track: vd_cli_tui_integration_20261206** — Race Director `ratatui` TUI, `vd-cli.toml` config, `run` / `replay` / `resume` subcommands, and full CLI-to-LocalWS-to-Vue end-to-end integration (`./tracks/vd_cli_tui_integration_20261206/`)
- [x] **Track: tui_polish_fixes_20261206** — Live session reliability, TUI key/logging containment, uncommitted-heat protection, non-host Finals, replay determinism, and Firebase RTDB readiness (`./tracks/tui_polish_fixes_20261206/`)
- [x] **Track: live_sim_server_20261209** — Live interactive Velocidrone mock WebSocket server (`scripts/sim_server.py`) synced with `vd-cli /api/snapshot` for dynamic Time Trials + Bump-Up Finals testing and fault injection (`./tracks/live_sim_server_20261209/`)
- [x] **Track: ux_overhaul_tui_web_20261209** — Race Director TUI modal/scroll/call-to-grid UX overhaul and Vue 3 widescreen live dashboard, overflow-free Finals bracket cards, lap-completion effect, and visual polish (`./tracks/ux_overhaul_tui_web_20261209/`)
- [x] **Track: firebase_cup_tracking_20261209** — Firebase RTDB Cup Season tracking, Firebase Emulator local dev suite (RTDB + Hosting + UI), `vd-sinks`/`vd-cli` cup publishing & emulator URL support, and Web UI Firebase SSE/REST cup data flow with static fallback (`./tracks/firebase_cup_tracking_20261209/`)
- [x] **Track: obs_broadcast_overlay_20261212** — Transparent `1920x1080` OBS Broadcast Overlay (`/overlay`) with auto-switching live position tower, countdown, intermission standings/bracket cards, URL layout/demo controls, and `rust-embed` zero-Node serving directly from `vd-cli` (`./tracks/obs_broadcast_overlay_20261212/`)
- [x] **Track: final_race_results_view_20261212** — Pre-finalize Final Race Standings view across `vd-core`, `vd-cli` TUI, Web (`/live` & `/races/:raceSlug`), and OBS (`/overlay`) once all Finals heats complete, fixing the phantom extra heat and highlighting points, fastest Finals lap, and side-by-side Time Trials (`3L` + single lap) (`./tracks/final_race_results_view_20261212/`)
- [x] **Track: firebase_cicd_deploy_20261219** — GitHub Actions CI (Rust/Web/Python) & keyless WIF Firebase production deploy, production web hardening (demo-data build opt-out, empty `/live` offline state, Hosting cache/security headers, generic HTML metadata), generic deployment runbook, and dedicated FPV Finland cross-repo RTDB integration contract (`./tracks/firebase_cicd_deploy_20261219/`)
- [x] **Track: vd_cli_firebase_auth_20261219** — Production `vd-cli` Firebase Auth (Email/Password + Secure Token auto-refresh for multi-hour races, `/__/firebase/init.json` API key discovery, `vd-cli auth login|status|logout`, and `vd-cli live clear`) (`./tracks/vd_cli_firebase_auth_20261219/`)
- [x] **Track: mobile_responsive_web_20261219** — Mobile-responsive web layout (`<= 640px`) with zero page-level horizontal overflow: compact stacked cards for Active Heat, Time Trials, Final Race Standings & Race Detail, sticky-Pilot inner scroll for Cup Standings, and `375px`/`390px` browser verification (OBS `/overlay` untouched) (`./tracks/mobile_responsive_web_20261219/`)
- [x] **Track: vd_cli_github_releases_20261219** — Automated GitHub Releases for standalone `vd-cli` binaries (Windows `x86_64`, Linux `x86_64`, macOS `arm64` & `x86_64`) with embedded OBS overlay assets, overlay CSS isolation (`web/src/overlay/overlay.css`), strict path filtering, `build.rs` freshness guard, build-version stamping, and `SHA256SUMS.txt` (`./tracks/vd_cli_github_releases_20261219/`)
- [x] **Track: race_night_ops_heartbeat_20261219** — Race-night operations & crash-proof live status: 60s `/live/meta` heartbeat in `vd-cli`, 3-minute staleness detection in web UI & integration contract, `vd-cli cup delete-race` / `delete-cup` cleanup commands, `vd-cli init` starter config scaffolding, and `v0.1.0` tag checklist (`./tracks/race_night_ops_heartbeat_20261219/`)
- [x] **Track: lobby_edge_cases_overrides_20261219** — Race Director real-lobby edge cases: atomic manual Finals heat overrides (reorder / DQ / DNS) in `vd-core` & TUI `[E]` Heat Editor, Time Trials `[M]` pilot merge modal in TUI, and season-wide `CupConfig.pilotAliases` unification in web Cup Standings (`./tracks/lobby_edge_cases_overrides_20261219/`)

---

> **Note on Subsequent Parallel Tracks:** Once `ws_protocol_capture_20261206` completes and real Velocidrone `.jsonl` captures are recorded, the canonical `vd-types` contract track will lock shared types and unlock parallel execution across `vd-core` (race engine), `vd-cli` (Ratatui TUI), `vd-sinks` (local WS & Firebase RTDB), and `web/` (Vue 3 live & static Cup Standings).
