# Conductor Project Context Index

Welcome to the **Velocidrone Simulator Racing Cup Tracker** Conductor workspace. This directory provides persistent specification, architecture, workflow, and track context for human maintainers and semi-autonomous coding agents.

## Core Context Documents
- [Product Overview](./product.md) — Vision, target users, race format overview, and goals
- [Product & Architecture Guidelines](./product-guidelines.md) — Architectural invariants, crate boundaries, and parallel-agent isolation rules
- [Technology Stack](./tech-stack.md) — Languages, libraries, frameworks, and cloud infrastructure
- [Development Workflow](./workflow.md) — Agentic execution protocol, TDD loop, and verification gates
- [System Design Document](../docs/design.md) — Full end-to-end architectural and mathematical design reference

## Code Style Guides & Linter Configs
- [General Code Style & Design Guide](./code_styleguides/general.md) — Functional Core / Imperative Shell, SRP, max 1-level nesting, `Clock` abstraction, comments, and Fakes-over-Mocks
- [Rust Style Guide](./code_styleguides/rust.md)
- [TypeScript & Vue 3 Style Guide](./code_styleguides/typescript-vue.md)
- [Linter & Formatter Configurations](./linter-configs.md) — Root `rustfmt.toml`, `clippy.toml`, `[workspace.lints]`, and `eslint.config.ts` rules

## Tracks
- [Master Tracks Registry](./tracks.md)
  - [Track 1: Velocidrone WebSocket Protocol Capture & Cargo Workspace Skeleton](./tracks/ws_protocol_capture_20261206/index.md)
  - [Track 2: Canonical `vd-types` Contract & Velocidrone Wire Parser](./tracks/vd_types_contract_20261206/index.md)
  - [Track 3: Pure Synchronous Race Engine (`vd-core`)](./tracks/vd_core_engine_20261206/index.md)
  - [Track 4: Persistence, Local HTTP/WS Server & Firebase RTDB Sink (`vd-sinks`)](./tracks/vd_sinks_transport_20261206/index.md)
  - [Track 5: Vue 3 Web App, Live Race Tracker & Static Cup Standings (`web/`)](./tracks/web_live_and_cup_20261206/index.md)
  - [Track 6: Race Director TUI & End-to-End Integration (`vd-cli`)](./tracks/vd_cli_tui_integration_20261206/index.md)
