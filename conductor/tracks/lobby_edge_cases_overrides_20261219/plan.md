# Execution Plan: Race Director Real-Lobby Edge Cases (Heat Overrides & Pilot Aliases)

Track: `lobby_edge_cases_overrides_20261219`

## Phase 1: Schema Extensions & Atomic Heat Override Engine (`vd-types`, `vd-core`)
- [ ] Extend `PilotHeatResult` (`dq: bool`, `adjustment_note: Option<String>`) in `crates/vd-types/src/state.rs` with backwards-compatible `#[serde(default)]` attributes.
- [ ] Extend `CupConfig` (`pilot_aliases: BTreeMap<String, String>`) in `crates/vd-types/src/config.rs` with `#[serde(default, skip_serializing_if = "BTreeMap::is_empty")]`.
- [ ] Regenerate `ts-rs` exports (`web/src/generated/PilotHeatResult.ts`, `web/src/generated/CupConfig.ts`) via `cargo test -p vd-types`.
- [ ] Add `DirectorCommand::AdjustHeatResults` to `crates/vd-core/src/engine.rs` and implement pure validation, result rewriting, ranking recalculation, and bump-up refresh in `crates/vd-core/src/finals.rs`.
- [ ] Add comprehensive unit and invariant tests in `crates/vd-core/tests/` (reorder, DQ, DNS, telemetry preservation, tie-break preservation, bump-up refresh, downstream-lock rejection, duplicate/missing/unknown pilot rejection).

## Phase 2: TUI Heat Editor & Pilot Merge Modals (`vd-cli`)
- [ ] Add `ActiveModal::HeatEditor` state, keybindings (`[E]`, `[Left/Right]`, `[Up/Down]`, `[U/I]` or `[K/J]`, `[X]`, `[N]`, `[Enter]`, `[Esc]`), and rendering with live points preview in `crates/vd-cli/src/tui/state.rs` and `render.rs`.
- [ ] Extend `ActiveModal::PilotManager` with `[M]` Merge/Rename target-selection mode dispatching `DirectorCommand::RenamePilot`.
- [ ] Update `hotkey_hints` for `TimeTrials` and `FinalsRunning`.
- [ ] Add pure reducer and render snapshot tests in `crates/vd-cli/tests/tui_tests.rs`.

## Phase 3: Web Parsing, `DQ` Badges & Season Pilot Aliases (`web/`)
- [ ] Update `web/src/adapters/parsers.ts` and `web/src/adapters/rtdbNormalize.ts` to parse optional `dq`, `adjustmentNote`, and `pilotAliases` backwards-compatibly.
- [ ] Render `DQ` badges cleanly in `web/src/components/FinalsBracketGrid.vue`, `web/src/components/overlay/OverlayBracketCard.vue`, and `web/src/components/overlay/OverlayStagingCard.vue`.
- [ ] Add `resolveCanonicalPilot` and wire `pilotAliases` into `aggregateCupStandings` in `web/src/cup-aggregator/aggregate.ts`.
- [ ] Add unit/component tests in `web/tests/` covering legacy JSON without new fields, `DQ` rendering, `uid:<id>` alias precedence, case-insensitive name aliases, and empty/whitespace target guards.

## Phase 4: Documentation & Final Verification
- [ ] Update `docs/deployment.md` (100% generic) with TUI `[E]` Heat Editor, `[M]` Pilot Merge, and `pilotAliases` config documentation.
- [ ] Update `docs/fpvfinland-integration.md` schema notes for optional `dq`, `adjustmentNote`, and `pilotAliases`.
- [ ] Run full quality gates:
  - LF (`\n`) line-ending check across all touched files.
  - `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`.
  - `npm --prefix web run lint`, `typecheck`, `test -- --run`, and `VITE_DISABLE_STATIC_CUP_DATA=true npm --prefix web run build`.
