//! Top-level pure event reducer (`EventState`, `DirectorCommand`, `StateDiff`, `EngineOutput`).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use vd_types::{
    DirectorAlert, EventConfig, EventPhase, EventResult, FinalBracketNode, FinalIndex,
    FinalsConfig, LiveActiveHeat, LiveBracketState, LiveEventMeta, PilotTelemetry, RaceAction,
    UnixMicros, VelocidroneEvent,
};

use crate::bracket::seed_bump_up_bracket;
use crate::error::CoreError;
use crate::finals::{
    HeatAdjustment, adjust_heat_results, advance_bump_ups, apply_heat_results_to_final,
    build_event_result, check_heat_roster, score_heat_pilots,
};
use crate::heat_tracker::{HeatLifecycle, HeatTracker};
use crate::time_trials::{
    TimeTrialPilotRecord, rank_time_trials, record_heat_into_time_trials,
    remove_pilot_from_records, rename_pilot_in_records,
};

/// Complete serializable state of a single race event for crash recovery and projection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventState {
    /// Event metadata and Finals rules configuration.
    pub config: EventConfig,
    /// Current lifecycle phase of the event.
    pub phase: EventPhase,
    /// Whether the live session is active.
    pub active: bool,
    /// Wall-clock timestamp when the event session was initialized.
    pub session_started_at: UnixMicros,
    /// Wall-clock timestamp of the most recent state update.
    pub updated_at: UnixMicros,
    /// Telemetry tracker for the current active or pending heat.
    pub heat_tracker: HeatTracker,
    /// `1`-based counter of Time Trial heats.
    pub time_trial_heat_number: u32,
    /// Per-pilot qualifying history accumulated during Time Trials.
    pub time_trial_records: BTreeMap<String, TimeTrialPilotRecord>,
    /// Ranked Time Trial qualifying leaderboard (`1..=P`).
    pub time_trials: Vec<vd_types::TimeTrialEntry>,
    /// Ordered Finals bracket nodes (`A-Final` through lowest Final).
    pub finals: Vec<FinalBracketNode>,
    /// Currently active Final during `FinalsRunning`.
    pub active_final_index: Option<FinalIndex>,
    /// Final immutable export produced on `FinalizeEvent`.
    pub finalized_result: Option<EventResult>,
}

impl EventState {
    /// Creates a fresh [`EventState`] in [`EventPhase::LobbySetup`].
    pub fn new(config: EventConfig, now: UnixMicros) -> Self {
        Self {
            config,
            phase: EventPhase::LobbySetup,
            active: true,
            session_started_at: now,
            updated_at: now,
            heat_tracker: HeatTracker::new(),
            time_trial_heat_number: 1,
            time_trial_records: BTreeMap::new(),
            time_trials: Vec::new(),
            finals: Vec::new(),
            active_final_index: None,
            finalized_result: None,
        }
    }

    /// Projects `/live/meta` snapshot from current state.
    pub fn to_live_meta(&self) -> LiveEventMeta {
        LiveEventMeta {
            event_id: self.config.event_id.clone(),
            title: self.config.title.clone(),
            track_name: self.config.track_name.clone(),
            phase: self.phase,
            active: self.active,
            updated_at: self.updated_at,
        }
    }

    /// Projects `/live/standings_and_bracket` snapshot from current state.
    pub fn to_live_bracket(&self) -> LiveBracketState {
        LiveBracketState {
            time_trials: self.time_trials.clone(),
            finals: self.finals.clone(),
            updated_at: self.updated_at,
        }
    }

    /// Projects `/live/active_heat` snapshot (`None` outside active heat phases or once all Finals complete).
    pub fn to_live_active_heat(&self) -> Option<LiveActiveHeat> {
        if !matches!(
            self.phase,
            EventPhase::TimeTrials | EventPhase::FinalsRunning
        ) {
            return None;
        }
        if self.phase == EventPhase::FinalsRunning && self.all_finals_completed() {
            return None;
        }
        Some(self.heat_tracker.to_live_active_heat(
            self.active_final_index,
            self.current_heat_number(),
            self.phase,
            self.updated_at,
        ))
    }

    /// Returns `true` when Finals exist and every Final bracket node has completed its heats.
    pub fn all_finals_completed(&self) -> bool {
        !self.finals.is_empty() && self.finals.iter().all(|node| node.completed)
    }

    /// Returns the `1`-based heat number for the active phase or Final.
    pub fn current_heat_number(&self) -> u32 {
        let Some(node) = self.active_final() else {
            return self.time_trial_heat_number;
        };
        if node.completed {
            return u32::from(node.heats_total);
        }
        u32::from(node.heats_completed.saturating_add(1))
    }

    /// Returns a reference to the currently active [`FinalBracketNode`], if in `FinalsRunning`.
    pub fn active_final(&self) -> Option<&FinalBracketNode> {
        let idx = usize::from(self.active_final_index?.as_u8());
        self.finals.get(idx)
    }
}

/// Race Director commands mutating [`EventState`] via [`apply_command`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DirectorCommand {
    /// Transitions from `LobbySetup` into `TimeTrials`.
    StartTimeTrials,
    /// Closes `TimeTrials` and generates the initial `BracketPreview`.
    CloseTimeTrials,
    /// Reopens `TimeTrials` from `BracketPreview` to run additional qualifying heats.
    ReopenTimeTrials,
    /// Recomputes the `BracketPreview` with a new target group size `N ∈ 4..=6`.
    PreviewBracket {
        /// Target pilots per Final (`4..=6`).
        group_size: u8,
    },
    /// Updates the number of heats per Final (`1..=5`) during `BracketPreview`.
    SetHeatsPerFinal {
        /// Heats per Final (`1..=5`).
        heats_per_final: u8,
    },
    /// Locks the bracket and transitions `BracketPreview` into `FinalsRunning`.
    ConfirmBracket,
    /// Accepts a `ReadyToCommit` heat, enforcing Final roster checks.
    CommitHeat,
    /// Force-commits a heat, ignoring unexpected active pilots and marking missing pilots `DNS`.
    ForceCommitHeat,
    /// Discards the current active or pending heat without scoring it.
    DiscardHeat,
    /// Cuts an active heat short, ranking unfinished active pilots by lap/gate/time.
    CutHeatShort,
    /// Removes an accidental pilot/spectator from Time Trials.
    RemovePilot {
        /// Pilot name to remove.
        pilot_name: String,
    },
    /// Renames or merges a pilot alias in Time Trials.
    RenamePilot {
        /// Existing pilot name to rename/merge from.
        from: String,
        /// Target canonical pilot name.
        to: String,
    },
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
    /// Finalizes a completed event once `A-Final` is complete, producing [`EventResult`].
    FinalizeEvent,
}

/// Structured state diff signals emitted for downstream sinks (`vd-sinks`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum StateDiff {
    /// Event metadata subtree (`/live/meta`) changed.
    MetaUpdated,
    /// Qualifying or Finals bracket subtree (`/live/standings_and_bracket`) changed.
    BracketUpdated,
    /// Active heat subtree (`/live/active_heat`) changed or cleared.
    ActiveHeatUpdated(Option<LiveActiveHeat>),
    /// Durable state changed; sink should persist a crash-recovery checkpoint.
    CheckpointRequired,
    /// Event finalized; immutable [`EventResult`] ready for export.
    EventFinalized(EventResult),
}

/// Combined diffs and Race Director alerts emitted by [`apply_protocol_event`] and [`apply_command`].
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct EngineOutput {
    /// Ordered state diffs produced by the transition.
    pub diffs: Vec<StateDiff>,
    /// Actionable alerts surfaced to the Race Director TUI.
    pub alerts: Vec<DirectorAlert>,
}

/// Applies a single parsed [`VelocidroneEvent`] to `state` at timestamp `now`.
pub fn apply_protocol_event(
    mut state: EventState,
    now: UnixMicros,
    event: &VelocidroneEvent,
) -> (EventState, EngineOutput) {
    state.updated_at = now;
    let mut output = EngineOutput::default();

    match event {
        VelocidroneEvent::Session(info) => apply_session_event(&mut state, info, &mut output),
        VelocidroneEvent::RaceType(info) => apply_race_type(&mut state, info),
        VelocidroneEvent::FinishGate { start_finish_gate } => {
            apply_finish_gate(&mut state, *start_finish_gate);
        }
        VelocidroneEvent::Countdown { count_value } => {
            apply_countdown(&mut state, *count_value, &mut output);
        }
        VelocidroneEvent::RaceStatus(action) => {
            apply_race_status(&mut state, action, &mut output);
        }
        VelocidroneEvent::RaceData { pilots } => {
            apply_race_data(&mut state, now, pilots, &mut output);
        }
        VelocidroneEvent::SpectatorChange { .. } | VelocidroneEvent::Unknown { .. } => {}
    }

    (state, output)
}

/// Applies a [`DirectorCommand`] to `state` at timestamp `now`, validating phase and rule invariants.
pub fn apply_command(
    mut state: EventState,
    now: UnixMicros,
    cmd: DirectorCommand,
) -> Result<(EventState, EngineOutput), CoreError> {
    state.updated_at = now;
    let mut output = EngineOutput::default();

    match cmd {
        DirectorCommand::StartTimeTrials => cmd_start_time_trials(&mut state, &mut output)?,
        DirectorCommand::CloseTimeTrials => cmd_close_time_trials(&mut state, &mut output)?,
        DirectorCommand::ReopenTimeTrials => cmd_reopen_time_trials(&mut state, &mut output)?,
        DirectorCommand::PreviewBracket { group_size } => {
            cmd_preview_bracket(&mut state, group_size, &mut output)?;
        }
        DirectorCommand::SetHeatsPerFinal { heats_per_final } => {
            cmd_set_heats_per_final(&mut state, heats_per_final, &mut output)?;
        }
        DirectorCommand::ConfirmBracket => cmd_confirm_bracket(&mut state, &mut output)?,
        DirectorCommand::CommitHeat => cmd_commit_heat(&mut state, false, false, &mut output)?,
        DirectorCommand::ForceCommitHeat => cmd_commit_heat(&mut state, true, true, &mut output)?,
        DirectorCommand::DiscardHeat => cmd_discard_heat(&mut state, &mut output)?,
        DirectorCommand::CutHeatShort => cmd_commit_heat(&mut state, true, false, &mut output)?,
        DirectorCommand::RemovePilot { pilot_name } => {
            cmd_remove_pilot(&mut state, &pilot_name, &mut output)?;
        }
        DirectorCommand::RenamePilot { from, to } => {
            cmd_rename_pilot(&mut state, &from, &to, &mut output)?;
        }
        DirectorCommand::AdjustHeatResults {
            final_index,
            heat_number,
            ordered_pilots,
            dq_pilots,
            dns_pilots,
            note,
        } => {
            let adjustment = HeatAdjustment {
                final_index,
                heat_number,
                ordered_pilots,
                dq_pilots,
                dns_pilots,
                note,
            };
            cmd_adjust_heat_results(&mut state, &adjustment, &mut output)?;
        }
        DirectorCommand::FinalizeEvent => cmd_finalize_event(&mut state, now, &mut output)?,
    }

    Ok((state, output))
}

fn is_heat_phase(phase: EventPhase) -> bool {
    matches!(phase, EventPhase::TimeTrials | EventPhase::FinalsRunning)
}

fn apply_session_event(
    state: &mut EventState,
    info: &vd_types::SessionInfo,
    output: &mut EngineOutput,
) {
    if !info.track_name.is_empty() && state.config.track_name != info.track_name {
        state.config.track_name.clone_from(&info.track_name);
        output.diffs.push(StateDiff::MetaUpdated);
    }
}

fn apply_race_type(state: &mut EventState, info: &vd_types::RaceTypeInfo) {
    if is_heat_phase(state.phase) {
        state.heat_tracker.on_race_type(info);
    }
}

fn apply_finish_gate(state: &mut EventState, start_finish_gate: bool) {
    if is_heat_phase(state.phase) {
        state.heat_tracker.on_finish_gate(start_finish_gate);
    }
}

fn is_protected_finals_heat(state: &EventState) -> bool {
    state.phase == EventPhase::FinalsRunning
        && state.heat_tracker.lifecycle == HeatLifecycle::ReadyToCommit
}

fn apply_countdown(state: &mut EventState, count_value: u32, output: &mut EngineOutput) {
    if !is_heat_phase(state.phase) || is_protected_finals_heat(state) {
        return;
    }
    state.heat_tracker.on_countdown(count_value);
    output
        .diffs
        .push(StateDiff::ActiveHeatUpdated(state.to_live_active_heat()));
}

fn apply_race_status(state: &mut EventState, action: &RaceAction, output: &mut EngineOutput) {
    if !is_heat_phase(state.phase) {
        return;
    }
    state.heat_tracker.racestatus_seen = true;
    match action {
        RaceAction::Start => handle_race_start(state, output),
        RaceAction::Abort => state.heat_tracker.on_race_abort(),
        RaceAction::RaceFinished => handle_race_finished(state, output),
        RaceAction::Unknown(_) => {}
    }
}

fn handle_race_start(state: &mut EventState, output: &mut EngineOutput) {
    if state.phase == EventPhase::FinalsRunning
        && state.heat_tracker.lifecycle == HeatLifecycle::ReadyToCommit
    {
        output.alerts.push(DirectorAlert::UncommittedHeatPending {
            heat_number: state.current_heat_number(),
        });
        return;
    }
    if state.phase == EventPhase::TimeTrials
        && state.heat_tracker.lifecycle == HeatLifecycle::ReadyToCommit
    {
        fold_current_time_trial_heat(state, output);
    }
    state.heat_tracker.on_race_start();
    output
        .diffs
        .push(StateDiff::ActiveHeatUpdated(state.to_live_active_heat()));
}

fn handle_race_finished(state: &mut EventState, output: &mut EngineOutput) {
    let outcome = state.heat_tracker.on_race_finished();
    output
        .diffs
        .push(StateDiff::ActiveHeatUpdated(state.to_live_active_heat()));

    if outcome == HeatLifecycle::Aborted {
        output.alerts.push(DirectorAlert::HeatAborted);
        return;
    }

    output.alerts.push(DirectorAlert::HeatReadyToCommit {
        heat_number: state.current_heat_number(),
    });
    if let Some(node) = state.active_final() {
        push_roster_mismatch_alert(node, &state.heat_tracker, output);
    }
}

fn push_roster_mismatch_alert(
    node: &FinalBracketNode,
    heat: &HeatTracker,
    output: &mut EngineOutput,
) {
    let check = check_heat_roster(node, heat);
    if !check.is_clean() {
        output.alerts.push(DirectorAlert::RosterMismatch {
            expected_missing: check.expected_missing,
            unexpected_active: check.unexpected_active,
        });
    }
}

fn apply_race_data(
    state: &mut EventState,
    now: UnixMicros,
    pilots: &BTreeMap<String, PilotTelemetry>,
    output: &mut EngineOutput,
) {
    if !is_heat_phase(state.phase) || is_protected_finals_heat(state) {
        return;
    }
    if state.heat_tracker.detects_heat_reset(pilots) && !handle_implicit_heat_reset(state, output) {
        return;
    }

    let prev_unexpected = current_unexpected_pilots(state);
    if !state.heat_tracker.on_race_data(now, pilots) {
        return;
    }
    output
        .diffs
        .push(StateDiff::ActiveHeatUpdated(state.to_live_active_heat()));
    maybe_alert_new_unexpected_pilot(state, &prev_unexpected, output);
}

fn handle_implicit_heat_reset(state: &mut EventState, output: &mut EngineOutput) -> bool {
    if state.phase == EventPhase::FinalsRunning
        && state.heat_tracker.lifecycle != HeatLifecycle::Aborted
        && !state.heat_tracker.pilots.is_empty()
    {
        state.heat_tracker.lifecycle = HeatLifecycle::ReadyToCommit;
        output
            .diffs
            .push(StateDiff::ActiveHeatUpdated(state.to_live_active_heat()));
        output.alerts.push(DirectorAlert::UncommittedHeatPending {
            heat_number: state.current_heat_number(),
        });
        return false;
    }
    // Non-host streams omit `racestatus`, so a clock/lap regression folds the previous Time Trial heat.
    if state.phase == EventPhase::TimeTrials
        && matches!(
            state.heat_tracker.lifecycle,
            HeatLifecycle::Running | HeatLifecycle::ReadyToCommit
        )
    {
        fold_current_time_trial_heat(state, output);
    }
    state.heat_tracker.reset_for_new_heat();
    true
}

fn current_unexpected_pilots(state: &EventState) -> Vec<String> {
    state
        .active_final()
        .map(|node| check_heat_roster(node, &state.heat_tracker).unexpected_active)
        .unwrap_or_default()
}

fn maybe_alert_new_unexpected_pilot(
    state: &EventState,
    prev_unexpected: &[String],
    output: &mut EngineOutput,
) {
    let now_unexpected = current_unexpected_pilots(state);
    if now_unexpected.is_empty() || now_unexpected == prev_unexpected {
        return;
    }
    output.alerts.push(DirectorAlert::RosterMismatch {
        expected_missing: Vec::new(),
        unexpected_active: now_unexpected,
    });
}

fn cmd_start_time_trials(
    state: &mut EventState,
    output: &mut EngineOutput,
) -> Result<(), CoreError> {
    if state.phase != EventPhase::LobbySetup {
        return Err(CoreError::InvalidPhaseTransition {
            from: state.phase,
            action: "StartTimeTrials",
        });
    }
    state.phase = EventPhase::TimeTrials;
    state.heat_tracker.reset_for_new_heat();
    output.diffs.push(StateDiff::MetaUpdated);
    output
        .diffs
        .push(StateDiff::ActiveHeatUpdated(state.to_live_active_heat()));
    output.diffs.push(StateDiff::CheckpointRequired);
    Ok(())
}

fn cmd_close_time_trials(
    state: &mut EventState,
    output: &mut EngineOutput,
) -> Result<(), CoreError> {
    if state.phase != EventPhase::TimeTrials {
        return Err(CoreError::InvalidPhaseTransition {
            from: state.phase,
            action: "CloseTimeTrials",
        });
    }
    if state.time_trials.is_empty() {
        return Err(CoreError::EmptyRoster);
    }
    state.finals = seed_bump_up_bracket(&state.time_trials, &state.config.finals)?;
    state.phase = EventPhase::BracketPreview;
    state.heat_tracker.reset_for_new_heat();
    output.diffs.push(StateDiff::MetaUpdated);
    output.diffs.push(StateDiff::BracketUpdated);
    output.diffs.push(StateDiff::ActiveHeatUpdated(None));
    output.diffs.push(StateDiff::CheckpointRequired);
    Ok(())
}

fn cmd_reopen_time_trials(
    state: &mut EventState,
    output: &mut EngineOutput,
) -> Result<(), CoreError> {
    if state.phase != EventPhase::BracketPreview {
        return Err(CoreError::InvalidPhaseTransition {
            from: state.phase,
            action: "ReopenTimeTrials",
        });
    }
    state.phase = EventPhase::TimeTrials;
    state.finals.clear();
    state.heat_tracker.reset_for_new_heat();
    output.diffs.push(StateDiff::MetaUpdated);
    output.diffs.push(StateDiff::BracketUpdated);
    output
        .diffs
        .push(StateDiff::ActiveHeatUpdated(state.to_live_active_heat()));
    output.diffs.push(StateDiff::CheckpointRequired);
    Ok(())
}

fn reseed_bracket_preview(
    state: &mut EventState,
    action: &'static str,
    preview_cfg: FinalsConfig,
    output: &mut EngineOutput,
) -> Result<(), CoreError> {
    if state.phase != EventPhase::BracketPreview {
        return Err(CoreError::InvalidPhaseTransition {
            from: state.phase,
            action,
        });
    }
    state.finals = seed_bump_up_bracket(&state.time_trials, &preview_cfg)?;
    state.config.finals = preview_cfg;
    output.diffs.push(StateDiff::BracketUpdated);
    output.diffs.push(StateDiff::CheckpointRequired);
    Ok(())
}

fn cmd_preview_bracket(
    state: &mut EventState,
    group_size: u8,
    output: &mut EngineOutput,
) -> Result<(), CoreError> {
    let mut preview_cfg = state.config.finals.clone();
    preview_cfg.target_group_size = group_size;
    reseed_bracket_preview(state, "PreviewBracket", preview_cfg, output)
}

fn cmd_set_heats_per_final(
    state: &mut EventState,
    heats_per_final: u8,
    output: &mut EngineOutput,
) -> Result<(), CoreError> {
    let mut preview_cfg = state.config.finals.clone();
    preview_cfg.heats_per_final = heats_per_final;
    reseed_bracket_preview(state, "SetHeatsPerFinal", preview_cfg, output)
}

fn cmd_confirm_bracket(state: &mut EventState, output: &mut EngineOutput) -> Result<(), CoreError> {
    if state.phase != EventPhase::BracketPreview {
        return Err(CoreError::InvalidPhaseTransition {
            from: state.phase,
            action: "ConfirmBracket",
        });
    }
    if state.finals.is_empty() {
        state.finals = seed_bump_up_bracket(&state.time_trials, &state.config.finals)?;
    }
    state.active_final_index = state.finals.last().map(|node| node.final_index);
    state.phase = EventPhase::FinalsRunning;
    state.heat_tracker.reset_for_new_heat();
    output.diffs.push(StateDiff::MetaUpdated);
    output.diffs.push(StateDiff::BracketUpdated);
    output
        .diffs
        .push(StateDiff::ActiveHeatUpdated(state.to_live_active_heat()));
    output.diffs.push(StateDiff::CheckpointRequired);
    Ok(())
}

fn cmd_commit_heat(
    state: &mut EventState,
    allow_running: bool,
    force_roster: bool,
    output: &mut EngineOutput,
) -> Result<(), CoreError> {
    if !is_heat_phase(state.phase) {
        return Err(CoreError::InvalidPhaseTransition {
            from: state.phase,
            action: "CommitHeat",
        });
    }
    ensure_heat_committable(&state.heat_tracker, allow_running)?;
    if state.phase == EventPhase::TimeTrials {
        fold_current_time_trial_heat(state, output);
        state.heat_tracker.reset_for_new_heat();
        output
            .diffs
            .push(StateDiff::ActiveHeatUpdated(state.to_live_active_heat()));
        return Ok(());
    }
    commit_finals_heat(state, force_roster, output)
}

fn ensure_heat_committable(tracker: &HeatTracker, allow_running: bool) -> Result<(), CoreError> {
    if tracker.lifecycle == HeatLifecycle::ReadyToCommit {
        return Ok(());
    }
    if allow_running && tracker.lifecycle == HeatLifecycle::Running && !tracker.pilots.is_empty() {
        return Ok(());
    }
    Err(CoreError::HeatNotReady)
}

fn fold_current_time_trial_heat(state: &mut EventState, output: &mut EngineOutput) {
    record_heat_into_time_trials(
        &mut state.time_trial_records,
        &state.heat_tracker,
        state.session_started_at,
    );
    state.time_trials = rank_time_trials(state.time_trial_records.values());
    state.time_trial_heat_number = state.time_trial_heat_number.saturating_add(1);
    output.diffs.push(StateDiff::BracketUpdated);
    output.diffs.push(StateDiff::CheckpointRequired);
}

fn commit_finals_heat(
    state: &mut EventState,
    force_roster: bool,
    output: &mut EngineOutput,
) -> Result<(), CoreError> {
    let active_idx = state.active_final_index.ok_or(CoreError::HeatNotReady)?;
    let idx = usize::from(active_idx.as_u8());
    let node = state.finals.get(idx).ok_or(CoreError::HeatNotReady)?;
    if node.completed {
        return Err(CoreError::HeatNotReady);
    }
    if !force_roster {
        let check = check_heat_roster(node, &state.heat_tracker);
        if !check.is_clean() {
            return Err(CoreError::RosterMismatch {
                expected_missing: check.expected_missing,
                unexpected_active: check.unexpected_active,
            });
        }
    }

    let heat_number = node.heats_completed.saturating_add(1);
    let results = score_heat_pilots(node, &state.heat_tracker, heat_number, &state.config.finals);
    if let Some(node_mut) = state.finals.get_mut(idx) {
        apply_heat_results_to_final(node_mut, &results, &state.config.finals);
    }
    advance_completed_final(state, idx);
    state.heat_tracker.reset_for_new_heat();
    output.diffs.push(StateDiff::BracketUpdated);
    output
        .diffs
        .push(StateDiff::ActiveHeatUpdated(state.to_live_active_heat()));
    output.diffs.push(StateDiff::CheckpointRequired);
    Ok(())
}

fn advance_completed_final(state: &mut EventState, idx: usize) {
    let is_completed = state.finals.get(idx).is_some_and(|node| node.completed);
    if !is_completed {
        return;
    }
    advance_bump_ups(&mut state.finals, idx, &state.config.finals);
    state.active_final_index = next_incomplete_final_index(&state.finals, idx);
}

fn next_incomplete_final_index(
    finals: &[FinalBracketNode],
    completed_idx: usize,
) -> Option<FinalIndex> {
    if completed_idx == 0 {
        return None;
    }
    let next_idx = u8::try_from(completed_idx - 1).ok()?;
    let node = finals.get(usize::from(next_idx))?;
    (!node.completed).then_some(FinalIndex::from_index(next_idx))
}

fn cmd_discard_heat(state: &mut EventState, output: &mut EngineOutput) -> Result<(), CoreError> {
    if !is_heat_phase(state.phase) {
        return Err(CoreError::InvalidPhaseTransition {
            from: state.phase,
            action: "DiscardHeat",
        });
    }
    state.heat_tracker.reset_for_new_heat();
    output
        .diffs
        .push(StateDiff::ActiveHeatUpdated(state.to_live_active_heat()));
    output.diffs.push(StateDiff::CheckpointRequired);
    Ok(())
}

fn cmd_remove_pilot(
    state: &mut EventState,
    pilot_name: &str,
    output: &mut EngineOutput,
) -> Result<(), CoreError> {
    if !matches!(
        state.phase,
        EventPhase::TimeTrials | EventPhase::BracketPreview
    ) {
        return Err(CoreError::InvalidPhaseTransition {
            from: state.phase,
            action: "RemovePilot",
        });
    }
    remove_pilot_from_records(&mut state.time_trial_records, pilot_name)?;
    recompute_time_trial_views(state)?;
    output.diffs.push(StateDiff::BracketUpdated);
    output.diffs.push(StateDiff::CheckpointRequired);
    Ok(())
}

fn cmd_rename_pilot(
    state: &mut EventState,
    from: &str,
    to: &str,
    output: &mut EngineOutput,
) -> Result<(), CoreError> {
    if !matches!(
        state.phase,
        EventPhase::TimeTrials | EventPhase::BracketPreview
    ) {
        return Err(CoreError::InvalidPhaseTransition {
            from: state.phase,
            action: "RenamePilot",
        });
    }
    rename_pilot_in_records(&mut state.time_trial_records, from, to)?;
    recompute_time_trial_views(state)?;
    output.diffs.push(StateDiff::BracketUpdated);
    output.diffs.push(StateDiff::CheckpointRequired);
    Ok(())
}

fn recompute_time_trial_views(state: &mut EventState) -> Result<(), CoreError> {
    state.time_trials = rank_time_trials(state.time_trial_records.values());
    if state.phase == EventPhase::BracketPreview {
        state.finals = seed_bump_up_bracket(&state.time_trials, &state.config.finals)?;
    }
    Ok(())
}

fn cmd_adjust_heat_results(
    state: &mut EventState,
    adjustment: &HeatAdjustment,
    output: &mut EngineOutput,
) -> Result<(), CoreError> {
    if state.phase != EventPhase::FinalsRunning {
        return Err(CoreError::InvalidPhaseTransition {
            from: state.phase,
            action: "AdjustHeatResults",
        });
    }
    adjust_heat_results(&mut state.finals, adjustment, &state.config.finals)?;
    output.diffs.push(StateDiff::BracketUpdated);
    output.diffs.push(StateDiff::CheckpointRequired);
    Ok(())
}

fn cmd_finalize_event(
    state: &mut EventState,
    now: UnixMicros,
    output: &mut EngineOutput,
) -> Result<(), CoreError> {
    if state.phase != EventPhase::FinalsRunning {
        return Err(CoreError::InvalidPhaseTransition {
            from: state.phase,
            action: "FinalizeEvent",
        });
    }
    let result = build_event_result(
        state.config.clone(),
        now,
        state.time_trials.clone(),
        state.finals.clone(),
    )?;
    state.phase = EventPhase::EventCompleted;
    state.active = false;
    state.active_final_index = None;
    state.finalized_result = Some(result.clone());
    output.diffs.push(StateDiff::MetaUpdated);
    output.diffs.push(StateDiff::BracketUpdated);
    output.diffs.push(StateDiff::ActiveHeatUpdated(None));
    output.diffs.push(StateDiff::CheckpointRequired);
    output.diffs.push(StateDiff::EventFinalized(result));
    Ok(())
}
