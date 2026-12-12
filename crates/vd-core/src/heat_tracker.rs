//! Pure per-heat telemetry state tracker and lap duration derivation.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use vd_types::{
    ActivePilotProgress, EventPhase, FinalIndex, LiveActiveHeat, PilotTelemetry, PilotUid,
    RaceTimeMs, RaceTypeInfo, UnixMicros,
};

const DEFAULT_RACE_LAPS: u32 = 3;

/// Lifecycle state of the current race heat.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum HeatLifecycle {
    /// No heat active; waiting for `Start` or first `racedata`.
    #[default]
    Idle,
    /// Pre-race countdown tick in progress (`5..=1` or `3..=1`).
    Countdown(u32),
    /// Heat is actively running on track.
    Running,
    /// Heat ended cleanly via `RaceFinished` and awaits Race Director commit or discard.
    ReadyToCommit,
    /// Heat ended with `Abort` followed by `RaceFinished` and is auto-discarded.
    Aborted,
}

/// Cumulative telemetry progress and derived completed laps for one pilot in the current heat.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PilotHeatState {
    /// Pilot display name from `racedata` key.
    pub pilot_name: String,
    /// Numeric Velocidrone pilot user ID.
    pub uid: Option<PilotUid>,
    /// Hex RGB pilot color string.
    pub colour: String,
    /// Latest live race position (`1`-based).
    pub position: u32,
    /// Latest observed lap number (`0` on split-start holeshot).
    pub last_lap: u32,
    /// Latest observed gate number.
    pub last_gate: u32,
    /// Latest cumulative heat time in milliseconds.
    pub last_time_ms: RaceTimeMs,
    /// Whether Velocidrone has marked this pilot finished.
    pub finished: bool,
    /// Cumulative heat time at the start of the current lap (`0` at race start).
    pub lap_start_time_ms: RaceTimeMs,
    /// Derived durations for each completed full lap in chronological order.
    pub completed_laps: Vec<RaceTimeMs>,
    /// Timestamp when the latest `(lap, gate, time_ms, finished)` change occurred.
    pub achieved_at: UnixMicros,
}

impl PilotHeatState {
    fn from_telemetry(pilot_name: String, now: UnixMicros, telemetry: &PilotTelemetry) -> Self {
        Self {
            pilot_name,
            uid: Some(telemetry.uid),
            colour: telemetry.colour.clone(),
            position: telemetry.position,
            last_lap: telemetry.lap,
            last_gate: telemetry.gate,
            last_time_ms: telemetry.time_ms,
            finished: telemetry.finished,
            lap_start_time_ms: RaceTimeMs::from_millis(0),
            completed_laps: Vec::new(),
            achieved_at: now,
        }
    }

    fn apply_telemetry(&mut self, now: UnixMicros, telemetry: &PilotTelemetry) -> bool {
        let telemetry_changed = (
            self.last_lap,
            self.last_gate,
            self.last_time_ms,
            self.finished,
        ) != (
            telemetry.lap,
            telemetry.gate,
            telemetry.time_ms,
            telemetry.finished,
        );
        let meta_changed = self.position != telemetry.position
            || self.colour != telemetry.colour
            || self.uid != Some(telemetry.uid);

        if !telemetry_changed && !meta_changed {
            return false;
        }

        self.position = telemetry.position;
        self.colour.clone_from(&telemetry.colour);
        self.uid = Some(telemetry.uid);

        if !telemetry_changed {
            return true;
        }

        self.record_lap_progression(telemetry);
        self.last_lap = telemetry.lap;
        self.last_gate = telemetry.gate;
        self.last_time_ms = telemetry.time_ms;
        self.finished = telemetry.finished;
        self.achieved_at = now;
        true
    }

    fn record_lap_progression(&mut self, telemetry: &PilotTelemetry) {
        // Crossing from lap 0 -> lap 1 is the split-start holeshot, not a completed lap.
        let advanced_full_lap = self.last_lap >= 1 && telemetry.lap > self.last_lap;
        let newly_finished = telemetry.finished && !self.finished;
        if !advanced_full_lap && !newly_finished {
            return;
        }
        let lap_ms = telemetry
            .time_ms
            .as_millis()
            .saturating_sub(self.lap_start_time_ms.as_millis());
        self.completed_laps.push(RaceTimeMs::from_millis(lap_ms));
        self.lap_start_time_ms = telemetry.time_ms;
    }

    fn regressed_against(&self, incoming: &PilotTelemetry) -> bool {
        incoming.time_ms < self.last_time_ms
            || incoming.lap < self.last_lap
            || (!incoming.finished && self.finished)
    }

    fn to_active_progress(&self) -> ActivePilotProgress {
        ActivePilotProgress {
            pilot_name: self.pilot_name.clone(),
            uid: self.uid,
            position: self.position,
            lap: self.last_lap,
            gate: self.last_gate,
            time_ms: self.last_time_ms,
            finished: self.finished,
            colour: self.colour.clone(),
        }
    }
}

/// Pure cumulative snapshot tracker for a single active or pending race heat.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeatTracker {
    /// Current lifecycle phase of the heat.
    pub lifecycle: HeatLifecycle,
    /// Whether gate 1 acts as a combined start/finish gate (`StartFinishGate`).
    pub start_finish_gate: bool,
    /// Configured target lap count for the heat (default `3`).
    pub race_laps: u32,
    /// Whether `RaceAction::Abort` was observed before `RaceAction::RaceFinished`.
    pub abort_seen: bool,
    /// Whether any `racestatus` frame has been observed in the current session.
    #[serde(default)]
    pub racestatus_seen: bool,
    /// Per-pilot heat progress keyed deterministically by pilot name.
    pub pilots: BTreeMap<String, PilotHeatState>,
}

impl Default for HeatTracker {
    fn default() -> Self {
        Self::new()
    }
}

impl HeatTracker {
    /// Creates an idle [`HeatTracker`] with default 3-lap settings.
    pub fn new() -> Self {
        Self {
            lifecycle: HeatLifecycle::Idle,
            start_finish_gate: true,
            race_laps: DEFAULT_RACE_LAPS,
            abort_seen: false,
            racestatus_seen: false,
            pilots: BTreeMap::new(),
        }
    }

    /// Resets per-heat pilot progress back to [`HeatLifecycle::Idle`] while preserving track settings.
    pub fn reset_for_new_heat(&mut self) {
        self.lifecycle = HeatLifecycle::Idle;
        self.abort_seen = false;
        self.pilots.clear();
    }

    /// Handles `RaceAction::Start` by clearing prior heat telemetry while remaining
    /// [`HeatLifecycle::Idle`] until a countdown (`on_countdown`) or first `racedata` begins.
    pub fn on_race_start(&mut self) {
        self.pilots.clear();
        self.abort_seen = false;
        self.lifecycle = HeatLifecycle::Idle;
    }

    /// Updates expected lap count from a `racetype` message.
    pub fn on_race_type(&mut self, info: &RaceTypeInfo) {
        self.race_laps = info.race_laps.max(1);
    }

    /// Updates `start_finish_gate` from a `FinishGate` message.
    pub fn on_finish_gate(&mut self, start_finish_gate: bool) {
        self.start_finish_gate = start_finish_gate;
    }

    /// Updates countdown state from a `countdown` message (`0` transitions to [`HeatLifecycle::Running`]).
    pub fn on_countdown(&mut self, count_value: u32) {
        self.lifecycle = if count_value > 0 {
            HeatLifecycle::Countdown(count_value)
        } else {
            HeatLifecycle::Running
        };
    }

    /// Records that `RaceAction::Abort` was seen for the current heat.
    pub fn on_race_abort(&mut self) {
        self.abort_seen = true;
    }

    /// Handles `RaceAction::RaceFinished`, transitioning to `Aborted` or `ReadyToCommit`.
    pub fn on_race_finished(&mut self) -> HeatLifecycle {
        self.lifecycle = if self.abort_seen {
            HeatLifecycle::Aborted
        } else {
            HeatLifecycle::ReadyToCommit
        };
        self.lifecycle
    }

    /// Returns `true` when incoming `racedata` indicates a new heat restarted without `RaceAction::Start`
    /// (for example in non-host captures where clock/lap numbers reset).
    pub fn detects_heat_reset(&self, incoming: &BTreeMap<String, PilotTelemetry>) -> bool {
        if self.pilots.is_empty() {
            return false;
        }
        incoming.iter().any(|(name, telemetry)| {
            self.pilots
                .get(name)
                .is_some_and(|prev| prev.regressed_against(telemetry))
        })
    }

    /// Diffs a cumulative `racedata` snapshot against prior pilot state and records completed laps.
    ///
    /// Returns `true` if any pilot was added or had changed progress/position.
    pub fn on_race_data(
        &mut self,
        now: UnixMicros,
        incoming: &BTreeMap<String, PilotTelemetry>,
    ) -> bool {
        if matches!(
            self.lifecycle,
            HeatLifecycle::Idle | HeatLifecycle::Countdown(_)
        ) {
            self.lifecycle = HeatLifecycle::Running;
        }

        incoming.iter().fold(false, |changed, (name, telemetry)| {
            let updated = self.update_single_pilot(name, now, telemetry);
            changed || updated
        })
    }

    fn update_single_pilot(
        &mut self,
        name: &str,
        now: UnixMicros,
        telemetry: &PilotTelemetry,
    ) -> bool {
        if let Some(existing) = self.pilots.get_mut(name) {
            return existing.apply_telemetry(now, telemetry);
        }
        self.pilots.insert(
            name.to_owned(),
            PilotHeatState::from_telemetry(name.to_owned(), now, telemetry),
        );
        true
    }

    /// Projects current heat progress into a [`LiveActiveHeat`] snapshot ordered by `position ASC, pilot_name ASC`.
    pub fn to_live_active_heat(
        &self,
        final_index: Option<FinalIndex>,
        heat_number: u32,
        phase: EventPhase,
        updated_at: UnixMicros,
    ) -> LiveActiveHeat {
        let mut pilots: Vec<ActivePilotProgress> = self
            .pilots
            .values()
            .map(PilotHeatState::to_active_progress)
            .collect();
        pilots.sort_by(|a, b| {
            a.position
                .cmp(&b.position)
                .then_with(|| a.pilot_name.cmp(&b.pilot_name))
        });

        let countdown = match self.lifecycle {
            HeatLifecycle::Countdown(value) => Some(value),
            _ => None,
        };

        LiveActiveHeat {
            final_index,
            heat_number,
            phase,
            countdown,
            race_active: matches!(self.lifecycle, HeatLifecycle::Running),
            pilots,
            updated_at,
        }
    }
}
