//! Pure Time Trials qualifying metric derivation, ranking, and roster overrides.

use std::cmp::Ordering;
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use vd_types::{ElapsedMicros, PilotUid, RaceTimeMs, TimeTrialEntry, TimeTrialMetric, UnixMicros};

use crate::error::CoreError;
use crate::heat_tracker::{HeatTracker, PilotHeatState};

/// Per-pilot cumulative Time Trials history across accepted qualifying heats.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimeTrialPilotRecord {
    /// Pilot display name.
    pub pilot_name: String,
    /// Numeric Velocidrone pilot user ID, if known.
    pub uid: Option<PilotUid>,
    /// Best qualifying metric achieved across all accepted heats.
    pub best_metric: Option<TimeTrialMetric>,
    /// Fastest single completed lap across all accepted heats.
    pub best_lap_ms: Option<RaceTimeMs>,
    /// Total accepted Time Trial heats this pilot participated in.
    pub runs_count: u32,
    /// Elapsed session timestamp when `best_metric` was achieved.
    pub achieved_at: ElapsedMicros,
}

/// Computes the qualifying [`TimeTrialMetric`] for a single heat attempt using the 4-tier fallback hierarchy.
pub fn compute_heat_metric(
    laps: &[RaceTimeMs],
    max_lap: u32,
    max_gate: u32,
    max_time_ms: RaceTimeMs,
) -> TimeTrialMetric {
    if let Some(best_three) = min_consecutive_sum(laps, 3) {
        return TimeTrialMetric::ThreeConsecutive {
            total_ms: best_three,
        };
    }
    if let Some(best_two) = min_consecutive_sum(laps, 2) {
        return TimeTrialMetric::TwoConsecutive { total_ms: best_two };
    }
    if let Some(best_one) = laps.iter().copied().min() {
        return TimeTrialMetric::SingleLap {
            best_lap_ms: best_one,
        };
    }
    TimeTrialMetric::FurthestGate {
        lap: max_lap,
        gate: max_gate,
        time_ms: max_time_ms,
    }
}

fn min_consecutive_sum(laps: &[RaceTimeMs], window_len: usize) -> Option<RaceTimeMs> {
    laps.windows(window_len)
        .map(|window| window.iter().map(|lap| lap.as_millis()).sum::<u64>())
        .min()
        .map(RaceTimeMs::from_millis)
}

/// Compares two [`TimeTrialMetric`] values where `Ordering::Less` means `a` ranks ahead of `b`.
pub fn compare_metrics(a: &TimeTrialMetric, b: &TimeTrialMetric) -> Ordering {
    let tier_ord = metric_tier(a).cmp(&metric_tier(b));
    if tier_ord != Ordering::Equal {
        return tier_ord;
    }
    compare_same_tier(a, b)
}

const fn metric_tier(metric: &TimeTrialMetric) -> u8 {
    match metric {
        TimeTrialMetric::ThreeConsecutive { .. } => 0,
        TimeTrialMetric::TwoConsecutive { .. } => 1,
        TimeTrialMetric::SingleLap { .. } => 2,
        TimeTrialMetric::FurthestGate { .. } => 3,
    }
}

fn compare_same_tier(a: &TimeTrialMetric, b: &TimeTrialMetric) -> Ordering {
    match (a, b) {
        (
            TimeTrialMetric::ThreeConsecutive { total_ms: x },
            TimeTrialMetric::ThreeConsecutive { total_ms: y },
        )
        | (
            TimeTrialMetric::TwoConsecutive { total_ms: x },
            TimeTrialMetric::TwoConsecutive { total_ms: y },
        )
        | (
            TimeTrialMetric::SingleLap { best_lap_ms: x },
            TimeTrialMetric::SingleLap { best_lap_ms: y },
        ) => x.cmp(y),
        (
            TimeTrialMetric::FurthestGate {
                lap: al,
                gate: ag,
                time_ms: at,
            },
            TimeTrialMetric::FurthestGate {
                lap: bl,
                gate: bg,
                time_ms: bt,
            },
        ) => bl.cmp(al).then_with(|| bg.cmp(ag)).then_with(|| at.cmp(bt)),
        _ => Ordering::Equal,
    }
}

/// Folds a single pilot's heat progress into the Time Trial records map.
pub fn record_pilot_heat(
    records: &mut BTreeMap<String, TimeTrialPilotRecord>,
    pilot: &PilotHeatState,
    session_start: UnixMicros,
) {
    let heat_metric = compute_heat_metric(
        &pilot.completed_laps,
        pilot.last_lap,
        pilot.last_gate,
        pilot.last_time_ms,
    );
    let heat_best_lap = pilot.completed_laps.iter().copied().min();
    let achieved_at = pilot.achieved_at.elapsed_since(session_start);

    let entry = records
        .entry(pilot.pilot_name.clone())
        .or_insert_with(|| TimeTrialPilotRecord {
            pilot_name: pilot.pilot_name.clone(),
            uid: pilot.uid,
            best_metric: None,
            best_lap_ms: None,
            runs_count: 0,
            achieved_at,
        });

    merge_heat_into_record(entry, pilot.uid, heat_metric, heat_best_lap, achieved_at);
}

fn merge_heat_into_record(
    record: &mut TimeTrialPilotRecord,
    uid: Option<PilotUid>,
    heat_metric: TimeTrialMetric,
    heat_best_lap: Option<RaceTimeMs>,
    achieved_at: ElapsedMicros,
) {
    record.runs_count = record.runs_count.saturating_add(1);
    record.uid = record.uid.or(uid);
    record.best_lap_ms = min_option(record.best_lap_ms, heat_best_lap);
    update_best_metric(record, heat_metric, achieved_at);
}

fn update_best_metric(
    record: &mut TimeTrialPilotRecord,
    candidate: TimeTrialMetric,
    achieved_at: ElapsedMicros,
) {
    let Some(current) = record.best_metric else {
        record.best_metric = Some(candidate);
        record.achieved_at = achieved_at;
        return;
    };
    match compare_metrics(&candidate, &current) {
        Ordering::Less => {
            record.best_metric = Some(candidate);
            record.achieved_at = achieved_at;
        }
        Ordering::Equal => {
            record.achieved_at = record.achieved_at.min(achieved_at);
        }
        Ordering::Greater => {}
    }
}

fn min_option<T: Ord>(a: Option<T>, b: Option<T>) -> Option<T> {
    match (a, b) {
        (Some(x), Some(y)) => Some(x.min(y)),
        (Some(x), None) => Some(x),
        (None, Some(y)) => Some(y),
        (None, None) => None,
    }
}

/// Folds all active pilots from a completed/cut [`HeatTracker`] into Time Trial records.
pub fn record_heat_into_time_trials(
    records: &mut BTreeMap<String, TimeTrialPilotRecord>,
    heat: &HeatTracker,
    session_start: UnixMicros,
) {
    for pilot in heat.pilots.values() {
        record_pilot_heat(records, pilot, session_start);
    }
}

/// Removes an accidental spectator or invalid pilot from Time Trial records.
pub fn remove_pilot_from_records(
    records: &mut BTreeMap<String, TimeTrialPilotRecord>,
    pilot_name: &str,
) -> Result<TimeTrialPilotRecord, CoreError> {
    records
        .remove(pilot_name)
        .ok_or_else(|| CoreError::UnknownPilot(pilot_name.to_owned()))
}

/// Renames `from` to `to`, merging stats if `to` already exists in the Time Trial records.
pub fn rename_pilot_in_records(
    records: &mut BTreeMap<String, TimeTrialPilotRecord>,
    from: &str,
    to: &str,
) -> Result<(), CoreError> {
    let mut source = remove_pilot_from_records(records, from)?;
    if from == to {
        records.insert(from.to_owned(), source);
        return Ok(());
    }
    let Some(target) = records.get_mut(to) else {
        to.clone_into(&mut source.pilot_name);
        records.insert(to.to_owned(), source);
        return Ok(());
    };
    merge_pilot_records(target, &source);
    Ok(())
}

fn merge_pilot_records(target: &mut TimeTrialPilotRecord, source: &TimeTrialPilotRecord) {
    target.runs_count = target.runs_count.saturating_add(source.runs_count);
    target.uid = target.uid.or(source.uid);
    target.best_lap_ms = min_option(target.best_lap_ms, source.best_lap_ms);
    if let Some(metric) = source.best_metric {
        update_best_metric(target, metric, source.achieved_at);
    }
}

/// Produces a strictly ordered Time Trial leaderboard with `1`-based ranks.
pub fn rank_time_trials<'a>(
    records: impl IntoIterator<Item = &'a TimeTrialPilotRecord>,
) -> Vec<TimeTrialEntry> {
    let mut entries: Vec<TimeTrialEntry> = records
        .into_iter()
        .filter_map(|rec| {
            rec.best_metric.map(|metric| TimeTrialEntry {
                rank: 0,
                pilot_name: rec.pilot_name.clone(),
                uid: rec.uid,
                metric,
                best_lap_ms: rec.best_lap_ms,
                runs_count: rec.runs_count,
                achieved_at: rec.achieved_at,
            })
        })
        .collect();

    entries.sort_by(|a, b| {
        compare_metrics(&a.metric, &b.metric)
            .then_with(|| a.achieved_at.cmp(&b.achieved_at))
            .then_with(|| a.pilot_name.cmp(&b.pilot_name))
    });

    entries
        .into_iter()
        .enumerate()
        .map(|(idx, mut entry)| {
            entry.rank = u32::try_from(idx + 1).unwrap_or(u32::MAX);
            entry
        })
        .collect()
}
