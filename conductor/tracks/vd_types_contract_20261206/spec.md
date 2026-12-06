# Specification — Track 2: Canonical `vd-types` Contract & Velocidrone Wire Parser

## 1. Purpose

Track 1 recorded real Velocidrone WebSocket telemetry into `testdata/captures/*.jsonl` and documented the verified message shapes in `docs/velocidrone-protocol-samples.md`. Track 2 locks down the canonical domain contracts in `crates/vd-types` (including `ts-rs` TypeScript generation into `web/src/generated/`) and implements a defensive, zero-guesswork Velocidrone JSON parser in `crates/vd-protocol`.

Once Track 2 completes, the shared contract between Rust and TypeScript is frozen, enabling parallel implementation across `vd-core`, `vd-sinks`, `vd-cli` TUI, and `web/`.

---

## 2. Functional Scope

### 2.1 Typed Domain Identifiers & Telemetry (`crates/vd-types`)
1. **`ids.rs`:**
   - `PilotUid(u64)` (`#[serde(transparent)]`, `#[ts(type = "number")]`)
   - `RaceTimeMs(u64)` (`#[serde(transparent)]`, `#[ts(type = "number")]`) with pure `parse_seconds_str(&str) -> Option<RaceTimeMs>` converting Velocidrone decimal seconds (e.g. `"166.040"`) to integer milliseconds without floating-point rounding drift.
   - `FinalIndex(u8)` (`0` = A-Final, `1` = B-Final, ..., `25` = Z-Final) with `letter(&self) -> char` and `display_name(&self) -> String` (e.g. `"A-Final"`).
2. **`telemetry.rs` (Verified Wire Model):**
   - `VelocidroneEvent`:
     - `Session(SessionInfo)` (`player_name`, `session_name`, `scenery_title`, `track_name` with `+` decoded to space, `race_length`, `race_mode`, `quad_type`, `quad_size`)
     - `RaceType(RaceTypeInfo)` (`race_mode`, `race_format`, `race_laps`)
     - `RaceStatus(RaceAction)` (`Start`, `Abort`, `RaceFinished`, `Unknown(String)`)
     - `Countdown { count_value: u32 }`
     - `FinishGate { start_finish_gate: bool }`
     - `SpectatorChange { pilot_name: String }`
     - `RaceData { pilots: BTreeMap<String, PilotTelemetry> }` (deterministic key ordering)
     - `Unknown { raw: String }`
   - `PilotTelemetry`: `position: u32`, `lap: u32`, `gate: u32`, `time_ms: RaceTimeMs`, `finished: bool`, `colour: String`, `uid: PilotUid`.
3. **`config.rs`:**
   - `FinalsConfig` (`target_group_size: u8` default `4`, `heats_per_final: u8` default `5`, `points_table: Vec<u32>` default `[10, 8, 6, 4, 2]`, `tie_break_by_time_trial_rank: bool` default `true`)
   - `EventConfig` (`event_id`, `title`, `track_name`, `finals: FinalsConfig`)
   - `CupConfig` (`cup_id`, `title`, `points_by_overall_rank: Vec<u32>`, `participation_points: u32`, `drop_worst_n_races: u8`, `time_trial_first_bonus: u32`)
4. **`state.rs` (Live Subtrees, Alerts & Exports):**
   - `EventPhase` (`LobbySetup`, `TimeTrials`, `BracketPreview`, `FinalsRunning`, `EventCompleted`)
   - `LiveEventMeta`, `TimeTrialMetric` (`ThreeConsecutive`, `TwoConsecutive`, `SingleLap`, `FurthestGate`), `TimeTrialEntry`
   - `PilotHeatResult`, `FinalSlotOrigin` (`DirectSeed` | `BumpUp`), `FinalPilotStanding`, `FinalBracketNode`, `LiveBracketState`
   - `ActivePilotProgress`, `LiveActiveHeat`
   - `DirectorAlert` (`RosterMismatch`, `HeatReadyToCommit`, `HeatAborted`, `VelocidroneDisconnected`, `HighFrameRateSuspectedImu`)
   - `OverallStanding`, `EventResult` (versioned export JSON for `data/cups/<cup>/races/*.json`)
5. **TypeScript Export (`ts-rs`):**
   - Derive `TS` on `UnixMicros`, `ElapsedMicros`, and all shared config/live/export structs & enums, exporting directly into `web/src/generated/` with `#[ts(type = "number")]` on integer microsecond/millisecond/UID fields.

### 2.2 Defensive Velocidrone Wire Parser (`crates/vd-protocol`)
1. `parse_velocidrone_json(raw: &str) -> VelocidroneEvent`:
   - Parses raw JSON text without panicking on unknown keys, malformed strings, or missing optional fields (returning `VelocidroneEvent::Unknown` on unrecognized payloads).
   - Decodes `+` to spaces in `session.trackName`.
   - Parses string-encoded integers (`"1"`, `"57"`), string-encoded booleans (`"True"` / `"False"` case-insensitively), and decimal seconds (`"166.040"` -> `RaceTimeMs(166_040)`).
2. `parse_capture_event(event: &CaptureEvent) -> Option<VelocidroneEvent>`:
   - Extracts UTF-8 JSON from both `CaptureEvent::WsBinary` (Velocidrone's observed transport) and `CaptureEvent::WsText`, returning `None` for non-frame lifecycle events (`SessionStarted`, `Connected`, `Marker`, `Disconnected`, `SessionEnded`) and `Some(VelocidroneEvent::Unknown)` for non-UTF-8 or non-JSON payloads.

---

## 3. Automated Verification Requirements

1. **`vd-types` unit & export tests:** Verify `RaceTimeMs::parse_seconds_str`, `FinalIndex` letters/display names, defaults for `FinalsConfig`, JSON round-trips, and `ts-rs` TypeScript binding generation into `web/src/generated/`.
2. **`vd-protocol` ground-truth fixture tests:** Replay and parse every frame in all three archived real captures under `testdata/captures/`:
   - `solo_race_manager_abort.jsonl`
   - `multiplayer_non_host_3pilots.jsonl`
   - `multiplayer_race_manager_2finishes_1abort.jsonl`
   Verify **zero `Unknown` events** across all three real captures and exact typed values for `session`, `racetype`, `countdown`, `FinishGate`, `racestatus` (`Start`, `Abort`, `RaceFinished`), and `racedata` (`lap=0` holeshot, `finished=true` at `lap=3, gate=57, time_ms=166_040` and `128_717`).
