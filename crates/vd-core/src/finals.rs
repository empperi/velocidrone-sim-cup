//! Pure Finals roster verification, heat scoring, bump-up advancement, and event export.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

use vd_types::{
    EventConfig, EventResult, FinalBracketNode, FinalPilotStanding, FinalSlotOrigin, FinalsConfig,
    OverallStanding, PilotHeatResult, TimeTrialEntry, UnixMicros,
};

use crate::error::CoreError;
use crate::heat_tracker::{HeatTracker, PilotHeatState};

const EVENT_RESULT_SCHEMA_VERSION: u8 = 1;

/// Result of comparing active heat pilots against a Final's expected roster.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RosterCheck {
    /// Pilots assigned to the Final who did not emit active telemetry.
    pub expected_missing: Vec<String>,
    /// Active pilots on track who are not assigned to the Final.
    pub unexpected_active: Vec<String>,
}

impl RosterCheck {
    /// Returns `true` when active pilots match the Final's roster with zero missing or unexpected pilots.
    pub fn is_clean(&self) -> bool {
        self.expected_missing.is_empty() && self.unexpected_active.is_empty()
    }
}

/// Verifies active heat pilots against `final_node`'s assigned roster.
pub fn check_heat_roster(final_node: &FinalBracketNode, heat: &HeatTracker) -> RosterCheck {
    let expected: BTreeSet<&str> = final_node
        .standings
        .iter()
        .map(|s| s.pilot_name.as_str())
        .collect();
    let active: BTreeSet<&str> = heat.pilots.keys().map(String::as_str).collect();

    let expected_missing = expected
        .difference(&active)
        .map(|name| (*name).to_owned())
        .collect();
    let unexpected_active = active
        .difference(&expected)
        .map(|name| (*name).to_owned())
        .collect();

    RosterCheck {
        expected_missing,
        unexpected_active,
    }
}

/// Scores every pilot assigned to `final_node` for `heat_number`.
///
/// Finished assigned pilots rank by `time_ms ASC`, unfinished active assigned pilots rank
/// immediately behind by `(lap DESC, gate DESC, time_ms ASC)`, and missing assigned pilots
/// are recorded as `DNS` with `0` points. Unexpected active pilots are ignored.
pub fn score_heat_pilots(
    final_node: &FinalBracketNode,
    heat: &HeatTracker,
    heat_number: u8,
    config: &FinalsConfig,
) -> BTreeMap<String, PilotHeatResult> {
    let assigned: BTreeSet<&str> = final_node
        .standings
        .iter()
        .map(|s| s.pilot_name.as_str())
        .collect();
    let mut active_assigned: Vec<&PilotHeatState> = heat
        .pilots
        .values()
        .filter(|pilot| assigned.contains(pilot.pilot_name.as_str()))
        .collect();
    active_assigned.sort_by(|a, b| compare_heat_finish(a, b));

    let mut results = BTreeMap::new();
    for (idx, pilot) in active_assigned.into_iter().enumerate() {
        let points = config.points_table.get(idx).copied().unwrap_or(0);
        results.insert(
            pilot.pilot_name.clone(),
            build_active_heat_result(pilot, heat_number, idx + 1, points),
        );
    }

    for standing in &final_node.standings {
        results
            .entry(standing.pilot_name.clone())
            .or_insert_with(|| build_dns_heat_result(heat_number));
    }
    results
}

fn compare_heat_finish(a: &PilotHeatState, b: &PilotHeatState) -> Ordering {
    match (a.finished, b.finished) {
        (true, false) => Ordering::Less,
        (false, true) => Ordering::Greater,
        (true, true) => a
            .last_time_ms
            .cmp(&b.last_time_ms)
            .then_with(|| a.position.cmp(&b.position))
            .then_with(|| a.pilot_name.cmp(&b.pilot_name)),
        (false, false) => b
            .last_lap
            .cmp(&a.last_lap)
            .then_with(|| b.last_gate.cmp(&a.last_gate))
            .then_with(|| a.last_time_ms.cmp(&b.last_time_ms))
            .then_with(|| a.pilot_name.cmp(&b.pilot_name)),
    }
}

fn build_active_heat_result(
    pilot: &PilotHeatState,
    heat_number: u8,
    rank_idx_one_based: usize,
    points: u32,
) -> PilotHeatResult {
    PilotHeatResult {
        heat_number,
        position: Some(u32::try_from(rank_idx_one_based).unwrap_or(u32::MAX)),
        points,
        total_time_ms: pilot.finished.then_some(pilot.last_time_ms),
        laps_completed: u32::try_from(pilot.completed_laps.len()).unwrap_or(u32::MAX),
        gate_reached: pilot.last_gate,
        finished: pilot.finished,
        dns: false,
        best_lap_ms: pilot.completed_laps.iter().copied().min(),
    }
}

const fn build_dns_heat_result(heat_number: u8) -> PilotHeatResult {
    PilotHeatResult {
        heat_number,
        position: None,
        points: 0,
        total_time_ms: None,
        laps_completed: 0,
        gate_reached: 0,
        finished: false,
        dns: true,
        best_lap_ms: None,
    }
}

/// Appends scored `results` to `final_node`, increments `heats_completed`, and recomputes standings.
pub fn apply_heat_results_to_final(
    final_node: &mut FinalBracketNode,
    results: &BTreeMap<String, PilotHeatResult>,
    config: &FinalsConfig,
) {
    for standing in &mut final_node.standings {
        if let Some(heat_result) = results.get(&standing.pilot_name) {
            standing.heat_results.push(heat_result.clone());
        }
    }
    final_node.heats_completed = final_node.heats_completed.saturating_add(1);
    final_node.completed = final_node.heats_completed >= final_node.heats_total;
    recompute_final_standings(final_node, config);
}

/// Recomputes cumulative points, rank order, and `advanced` flags inside a Final.
pub fn recompute_final_standings(final_node: &mut FinalBracketNode, config: &FinalsConfig) {
    for standing in &mut final_node.standings {
        standing.total_points = standing.heat_results.iter().map(|r| r.points).sum();
    }
    final_node.standings.sort_by(|a, b| {
        b.total_points
            .cmp(&a.total_points)
            .then_with(|| tie_break_cmp(a, b, config.tie_break_by_time_trial_rank))
            .then_with(|| a.pilot_name.cmp(&b.pilot_name))
    });

    let advance_limit = usize::from(final_node.advance_count);
    for (idx, standing) in final_node.standings.iter_mut().enumerate() {
        standing.rank_in_final = u32::try_from(idx + 1).unwrap_or(u32::MAX);
        standing.advanced = final_node.completed && idx < advance_limit;
    }
}

fn tie_break_cmp(
    a: &FinalPilotStanding,
    b: &FinalPilotStanding,
    by_time_trial_rank: bool,
) -> Ordering {
    if by_time_trial_rank {
        a.time_trial_rank.cmp(&b.time_trial_rank)
    } else {
        Ordering::Equal
    }
}

/// Promotes `advanced` pilots from `finals[completed_idx]` into `finals[completed_idx - 1]`.
pub fn advance_bump_ups(
    finals: &mut [FinalBracketNode],
    completed_idx: usize,
    config: &FinalsConfig,
) {
    if completed_idx == 0 {
        return;
    }
    let Some(completed) = finals.get(completed_idx) else {
        return;
    };
    if !completed.completed {
        return;
    }

    let promoted: Vec<FinalPilotStanding> = completed
        .standings
        .iter()
        .filter(|s| s.advanced)
        .map(|s| FinalPilotStanding {
            pilot_name: s.pilot_name.clone(),
            uid: s.uid,
            time_trial_rank: s.time_trial_rank,
            origin: FinalSlotOrigin::BumpUp,
            heat_results: Vec::new(),
            total_points: 0,
            rank_in_final: 0,
            advanced: false,
        })
        .collect();

    if let Some(upper) = finals.get_mut(completed_idx - 1) {
        upper.standings.extend(promoted);
        recompute_final_standings(upper, config);
    }
}

/// Builds the immutable [`EventResult`] once all Finals are completed.
pub fn build_event_result(
    config: EventConfig,
    completed_at: UnixMicros,
    time_trials: Vec<TimeTrialEntry>,
    finals: Vec<FinalBracketNode>,
) -> Result<EventResult, CoreError> {
    if finals.is_empty() {
        return Err(CoreError::EmptyRoster);
    }
    if let Some(incomplete) = finals.iter().find(|node| !node.completed) {
        return Err(CoreError::FinalNotComplete(incomplete.final_index));
    }

    let overall_standings = collect_overall_standings(&finals);
    Ok(EventResult {
        schema_version: EVENT_RESULT_SCHEMA_VERSION,
        event: config,
        completed_at,
        time_trials,
        finals,
        overall_standings,
    })
}

/// Builds the flat overall classification (`1..=P`) ordered from `A-Final` down to lowest Final,
/// aggregating each pilot's fastest single lap strictly from Finals race heats.
pub fn collect_overall_standings(finals: &[FinalBracketNode]) -> Vec<OverallStanding> {
    let best_laps = collect_best_race_laps(finals);
    finals
        .iter()
        .flat_map(|node| {
            let is_a_final = node.final_index.as_u8() == 0;
            node.standings
                .iter()
                .filter(move |s| is_a_final || !s.advanced)
                .map(|s| OverallStanding {
                    overall_rank: 0,
                    pilot_name: s.pilot_name.clone(),
                    uid: s.uid,
                    time_trial_rank: s.time_trial_rank,
                    final_reached: node.final_index,
                    final_points: s.total_points,
                    best_race_lap_ms: best_laps.get(&s.pilot_name).copied(),
                })
        })
        .enumerate()
        .map(|(idx, mut row)| {
            row.overall_rank = u32::try_from(idx + 1).unwrap_or(u32::MAX);
            row
        })
        .collect()
}

fn collect_best_race_laps(finals: &[FinalBracketNode]) -> BTreeMap<String, vd_types::RaceTimeMs> {
    let mut best_laps = BTreeMap::new();
    for standing in finals.iter().flat_map(|node| node.standings.iter()) {
        let best_in_node = standing
            .heat_results
            .iter()
            .filter_map(|heat| heat.best_lap_ms)
            .min();
        update_best_lap(&mut best_laps, &standing.pilot_name, best_in_node);
    }
    best_laps
}

fn update_best_lap(
    best_laps: &mut BTreeMap<String, vd_types::RaceTimeMs>,
    pilot_name: &str,
    candidate: Option<vd_types::RaceTimeMs>,
) {
    let Some(lap_ms) = candidate else {
        return;
    };
    best_laps
        .entry(pilot_name.to_owned())
        .and_modify(|existing| *existing = (*existing).min(lap_ms))
        .or_insert(lap_ms);
}
