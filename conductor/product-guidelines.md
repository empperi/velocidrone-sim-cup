# Product & Architecture Guidelines

All human contributors and coding agents MUST uphold these architectural invariants. Refer to [docs/design.md](../docs/design.md) for full mathematical and domain specifications.

## 1. Strict Separation of Concerns
1. **CLI Is Single-Event & Environment-Agnostic:**
   - Rust crates (`crates/*`) manage **one race event** at a time.
   - Never hardcode GitHub paths, multi-race season logic, or mandatory cloud dependencies into the Rust CLI. Cloud publishing (Firebase RTDB) is always an optional sink.
2. **Pure Core State Machine (`crates/vd-core`):**
   - `vd-core` MUST remain 100% synchronous, deterministic, and free of network, filesystem, wall-clock (`SystemTime::now()`), or terminal I/O. Pass timestamps explicitly from protocol/replay events.
3. **Lossless Raw Telemetry First (`crates/vd-protocol`):**
   - Raw WebSocket payloads from Velocidrone MUST be written and flushed to `.jsonl` *before* or *independently of* domain parsing, so malformed or unexpected simulator payloads never crash the session or lose ground-truth data.
4. **Single-Source Schema Contract (`crates/vd-types` → `web/src/generated/`):**
   - Shared JSON data structures are defined once in `vd-types` and exported to TypeScript via `ts-rs`. Agents working in `web/` must consume generated types rather than hand-writing duplicate interfaces.

## 2. Parallel-Track Isolation Rules (Multi-Agent Safety)
Future tracks are designed to execute concurrently across multiple coding agents. Every agent MUST follow these rules to prevent merge conflicts:
- **Stay Within Assigned Directories:** Only create or modify files explicitly listed in your active track's `plan.md`.
- **Workspace Manifest Discipline:** Shared root manifests (`Cargo.toml` workspace members/dependencies, `web/package.json`) should be pre-declared in foundation tracks or touched only when explicitly assigned in `plan.md`.
- **Contract Immutability During Parallel Runs:** Do not modify public trait signatures or `vd-types` structs outside of dedicated contract tracks unless instructed by `plan.md`.

## 3. Cloud Cost & Security Guardrails
- **Subtree Updates Only:** Live cloud updates must patch granular subtrees (`/live/meta`, `/live/standings_and_bracket`, `/live/active_heat`), with active heat updates coalesced (max `4 Hz`), rather than overwriting one monolithic JSON root on every gate event.
- **Zero Runtime DB Reads for Historical Views:** Cup Standings (`/`) and past race pages (`/races/:id`) must compile from static repository JSON files at Vite build time with zero Firebase RTDB connections.
- **Secrets Safety:** Never commit service account keys, Firebase tokens, or local `vd-cli.toml` files.
