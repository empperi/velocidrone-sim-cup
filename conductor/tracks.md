# Tracks Registry

Central index of all Conductor development tracks for **Velocidrone Simulator Racing Cup Tracker**.

Status legend: `[ ]` Pending / New · `[~]` In Progress · `[x]` Completed

## Active & Planned Tracks

- [ ] **Track: ws_protocol_capture_20261206** — Cargo workspace skeleton, Velocidrone WebSocket raw `.jsonl` capture CLI, live operator markers, and offline protocol inspector (`./tracks/ws_protocol_capture_20261206/`)

---

> **Note on Subsequent Parallel Tracks:** Once `ws_protocol_capture_20261206` completes and real Velocidrone `.jsonl` captures are recorded, the canonical `vd-types` contract track will lock shared types and unlock parallel execution across `vd-core` (race engine), `vd-cli` (Ratatui TUI), `vd-sinks` (local WS & Firebase RTDB), and `web/` (Vue 3 live & static Cup Standings).
