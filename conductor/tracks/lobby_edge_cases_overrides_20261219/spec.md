# Specification: Race Director Real-Lobby Edge Cases (Heat Overrides & Pilot Aliases)

## 1. Goal & Motivation

Real multiplayer Velocidrone race nights encounter incidents that should be resolved cleanly inside the Race Director TUI and Cup config without aborting entire heats or splitting season totals:
- Manual Finals heat corrections (jump-start DQ, collision/scoring-glitch reorder, or DNS toggle) on an already-committed heat.
- Mid-event Time Trials pilot merge/rename directly inside the TUI when a pilot reconnects under a tweaked name.
- Season-wide pilot alias mapping in `CupConfig` so a mid-season Velocidrone callsign change merges cleanly across rounds in Cup Standings.

All schemas remain backwards-compatible with existing `schemaVersion: 1` `EventResult` JSON files and `database.rules.json` validation.

## 2. Backwards-Compatible Schema Extensions (`vd-types` & `ts-rs`)

### `PilotHeatResult` (`crates/vd-types/src/state.rs`)
Add two optional, defaulted fields:
```rust
/// Whether the pilot was disqualified (`DQ`) from this heat (`0` points).
#[serde(default)]
pub dq: bool,
/// Optional Race Director note explaining a manual heat result override.
#[serde(default, skip_serializing_if = "Option::is_none")]
pub adjustment_note: Option<String>,
```
Existing JSON exports lacking `dq` or `adjustmentNote` deserialize cleanly (`dq: false`, `adjustment_note: None`).

### `CupConfig` (`crates/vd-types/src/config.rs`)
Add optional season-wide alias mapping:
```rust
/// Optional map of alias keys (case-insensitive pilot name or `"uid:<id>"`) to canonical display names.
#[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
pub pilot_aliases: BTreeMap<String, String>,
```
Compatible with existing `database.rules.json` validation without requiring rule changes.

Regenerate TypeScript contracts under `web/src/generated/`:
- `web/src/generated/PilotHeatResult.ts`
- `web/src/generated/CupConfig.ts`

## 3. Atomic Finals Heat Override Command (`vd-core`)

Add variant to `DirectorCommand` in `crates/vd-core/src/engine.rs`:
```rust
/// Atomically overrides finishing order, DQ, and DNS flags for a committed Finals heat.
AdjustHeatResults {
    /// Zero-based Final index (`0` = `A-Final`).
    final_index: FinalIndex,
    /// `1`-based heat number within the Final (`1..=heats_completed`).
    heat_number: u8,
    /// Ranked active (non-DQ, non-DNS) pilot names from 1st place downward.
    ordered_pilots: Vec<String>,
    /// Disqualified pilot names (`0` points, `dq: true`, `dns: false`).
    dq_pilots: Vec<String>,
    /// Did-not-start pilot names (`0` points, `dns: true`, `dq: false`).
    dns_pilots: Vec<String>,
    /// Optional Race Director note explaining the override.
    note: Option<String>,
},
```

Pure reducer invariants (`crates/vd-core/src/finals.rs` & `engine.rs`):
- Allowed only in `EventPhase::FinalsRunning`.
- Rejects `final_index` out of range or `heat_number` outside `1..=node.heats_completed`.
- Rejects editing a lower Final if any higher Final (`idx < final_index.as_u8()`) already has `heats_completed > 0` (prevents invalidating already-raced bump-ups).
- Validates that `ordered_pilots`, `dq_pilots`, and `dns_pilots` form an exact partition of `node.standings` (zero duplicates, zero missing pilots, zero unknown pilots).
- Preserves recorded telemetry (`total_time_ms`, `laps_completed`, `gate_reached`, `best_lap_ms`, `finished`) while updating:
  - `ordered_pilots`: `position = Some(idx + 1)`, `points = points_table[idx]`, `dq = false`, `dns = false`.
  - `dq_pilots`: `position = None`, `points = 0`, `dq = true`, `dns = false`.
  - `dns_pilots`: `position = None`, `points = 0`, `dq = false`, `dns = true`.
  - `adjustment_note`: updated from `note` (trimmed non-empty, or `None`).
- Recomputes `total_points`, `rank_in_final` (honoring `tie_break_by_time_trial_rank`), and re-runs `advance_bump_ups` cleanly if that Final is completed (updating the next higher Final's promoted slots, which is guaranteed to have `heats_completed == 0`).
- Emits `StateDiff::BracketUpdated` and `StateDiff::CheckpointRequired`.

## 4. TUI Heat Editor & Pilot Merge Modals (`vd-cli`)

### `ActiveModal::HeatEditor` (`crates/vd-cli/src/tui/state.rs` & `render.rs`)
Opened via `[E]` during `EventPhase::FinalsRunning` when the active Final has `heats_completed > 0`:
- `[Left]` / `[Right]`: switch `heat_number` (`1..=heats_completed`).
- `[Up]` / `[Down]`: move pilot cursor.
- `[U]` / `[I]` (or `[K]` / `[J]`): move selected active pilot up/down in finishing order.
- `[X]`: toggle `DQ` (`0` pts).
- `[N]`: toggle `DNS` (`0` pts).
- Shows live points preview per row based on `config.finals.points_table`.
- `[Enter]`: dispatches `DirectorCommand::AdjustHeatResults` and closes modal.
- `[Esc]`: cancels with zero state mutation.
- Keep `hotkey_hints(EventPhase::FinalsRunning)` concise with `[E] Edit Heat`.

### `ActiveModal::PilotManager` Merge Flow
Extend existing Time Trials `PilotManager` (`[R]`):
- Add `[M]` to enter Merge/Rename mode on the highlighted source pilot.
- Lets Race Director move cursor to a target canonical pilot from the existing roster and press `[Enter]` to dispatch the existing `DirectorCommand::RenamePilot { from, to }` (no free-text typing needed mid-race).
- `[Esc]` returns to normal `PilotManager` selection or cancels.

## 5. Web Parsing, `DQ` Rendering & Season Pilot Aliases (`web/`)

### Parsing (`web/src/adapters/parsers.ts` & `rtdbNormalize.ts`)
- Parse optional `PilotHeatResult.dq` (defaults to `false`) and optional `PilotHeatResult.adjustmentNote` (defaults to `null` / omitted).
- Parse optional `CupConfig.pilotAliases` (normalizing to `Record<string, string>`, defaulting to `{}`).

### `DQ` Display
Update bracket and overlay cards to display a clear `DQ` badge/label whenever `heat.dq === true` (matching the pattern used for `DNS`):
- `web/src/components/FinalsBracketGrid.vue`
- `web/src/components/overlay/OverlayBracketCard.vue`
- `web/src/components/overlay/OverlayStagingCard.vue`
*(No layout changes to desktop/mobile card grids or `1920×1080` OBS overlay geometry.)*

### Season Pilot Alias Resolution (`web/src/cup-aggregator/aggregate.ts`)
Add pure helper:
```ts
export function resolveCanonicalPilot(
  pilotName: string,
  uid: PilotUid | null,
  aliases: Readonly<Record<string, string>> | undefined,
): string
```
- Resolution order:
  1. If `uid !== null`, check `aliases["uid:" + uid]`.
  2. Check trimmed case-insensitive match against `aliases` keys.
  3. Fall back to `pilotName`.
- Ignore empty/whitespace-only alias target values.
- Use canonical pilot identity consistently when grouping standings rows across rounds in `aggregateCupStandings`, keeping displayed `pilotName` as the canonical name.

## 6. Documentation

- **`docs/deployment.md` (generic):** Briefly document TUI `[E]` Heat Editor, `[M]` Pilot Merge in Time Trials, and optional `pilotAliases` in `cup-config.json`.
- **`docs/fpvfinland-integration.md`:** Update schema notes for optional `PilotHeatResult.dq`, `PilotHeatResult.adjustmentNote`, and `CupConfig.pilotAliases`.

## 7. Non-Goals / Out of Scope

- Free-text note editor modal inside the TUI (command supports optional `note`; TUI can default to `None` or a concise preset note like `"Manual RD adjustment"`).
- Editing Time Trial lap splits manually after heat commit (only pilot merge/rename and removal).
- Editing a lower Final after the next higher Final has already run heats (explicitly rejected to protect race integrity).

## 8. Acceptance Criteria

- [ ] `PilotHeatResult` (`dq`, `adjustment_note`) and `CupConfig` (`pilot_aliases`) deserialize existing `schemaVersion: 1` JSON cleanly and regenerate `ts-rs` bindings.
- [ ] `DirectorCommand::AdjustHeatResults` enforces phase, heat-bounds, downstream-lock, and exact-partition invariants, preserves telemetry, recalculates rankings/tie-breaks, and updates bump-ups cleanly.
- [ ] TUI `[E]` `HeatEditor` supports heat switching, reorder, `DQ`/`DNS` toggles, live points preview, confirm, and cancel.
- [ ] TUI `[R]` → `[M]` `PilotManager` merge flow dispatches `DirectorCommand::RenamePilot` without free-text typing.
- [ ] Web parsers handle optional `dq`, `adjustmentNote`, and `pilotAliases` backwards-compatibly; bracket & overlay cards render `DQ`; `aggregateCupStandings` unifies aliased pilots by `uid:<id>` or case-insensitive name.
- [ ] `docs/deployment.md` and `docs/fpvfinland-integration.md` are updated; all Rust, Web, and LF line-ending quality gates pass.
