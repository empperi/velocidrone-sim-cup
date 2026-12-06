# Technology Stack

## 1. Local CLI & Core Engine (Rust)
- **Toolchain:** Stable Rust (`edition = "2024"`, fallback `"2021"` if toolchain requires; check `rustc --version` during workspace setup) managed as a single Cargo workspace at repository root.
- **Workspace Crates:**
  - `crates/vd-types`: Canonical domain/export data models (`serde`, `ts-rs`).
  - `crates/vd-protocol`: Velocidrone WebSocket client, `.jsonl` capture writer, deterministic replayer (`tokio`, `tokio-tungstenite`, `futures-util`, `serde`, `serde_json`, `url`).
  - `crates/vd-core`: Pure synchronous race engine & state reducer (`serde`, `thiserror`; `proptest` in dev-dependencies).
  - `crates/vd-sinks`: Checkpoint persistence, local HTTP/WS server (`axum`, `tower-http`), optional Firebase RTDB publisher (`reqwest` with `rustls-tls`).
  - `crates/vd-cli`: Binary entrypoint & Race Director TUI (`clap` with `derive`, `ratatui`, `crossterm`, `toml`, `tracing`, `tracing-subscriber`, `anyhow`).
- **TLS Preference:** Prefer `rustls` over `native-tls`/OpenSSL across network crates (`tokio-tungstenite`, `reqwest`) to simplify cross-platform builds on Windows, Linux, and macOS.
- **Formatting & Linting:** Enforced via root `rustfmt.toml`, `clippy.toml`, and `[workspace.lints]` (see [linter-configs.md](./linter-configs.md)).

## 2. Web Application & OBS Overlay (`web/`)
- **Runtime & Build:** Node.js LTS, `npm`, Vite, TypeScript (`strict: true`).
- **UI Framework:** Vue 3 (`<script setup lang="ts">` Composition API), Vue Router, native `<TransitionGroup>` for leaderboard animations.
- **Testing:** Vitest + `@vue/test-utils`.
- **Live Data Client:** `RaceFeedAdapter` abstraction supporting Firebase RTDB (public `/live` view) and native browser `WebSocket` (local OBS Browser Source `/overlay` and LAN view).

## 3. Infrastructure & CI/CD
- **Source Control & CI:** GitHub + GitHub Actions (LF line endings enforced via `.gitattributes`).
- **Static Hosting:** Firebase Hosting (serves `/` Cup Standings SSG, `/races/:id`, and `/live` SPA).
- **Live State Transport:** Firebase Realtime Database (Blaze plan within free daily quota, secured via RTDB rules).
