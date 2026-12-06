#![allow(missing_docs, clippy::indexing_slicing)]

use std::collections::BTreeMap;
use std::error::Error;

use vd_core::{
    PilotHeatState, TimeTrialPilotRecord, compare_metrics, compute_heat_metric, rank_time_trials,
    record_pilot_heat, remove_pilot_from_records, rename_pilot_in_records,
};
use vd_types::{ElapsedMicros, PilotUid, RaceTimeMs, TimeTrialMetric, UnixMicros};

fn ms(val: u64) -> RaceTimeMs {
    RaceTimeMs::from_millis(val)
}

fn pilot_state(
    name: &str,
    lap: u32,
    gate: u32,
    time_ms: u64,
    laps: Vec<u64>,
    ts: u64,
) -> PilotHeatState {
    PilotHeatState {
        pilot_name: name.to_owned(),
        uid: Some(PilotUid::from_raw(1)),
        colour: "FFA300".to_owned(),
        position: 1,
        last_lap: lap,
        last_gate: gate,
        last_time_ms: ms(time_ms),
        finished: false,
        lap_start_time_ms: ms(time_ms),
        completed_laps: laps.into_iter().map(ms).collect(),
        achieved_at: UnixMicros::from_micros(ts),
    }
}

#[test]
fn compute_heat_metric_picks_min_three_consecutive_and_fallbacks() {
    let m3 = compute_heat_metric(
        &[ms(40_000), ms(30_000), ms(31_000), ms(29_000)],
        4,
        1,
        ms(130_000),
    );
    assert_eq!(
        m3,
        TimeTrialMetric::ThreeConsecutive {
            total_ms: ms(90_000)
        }
    );

    let m2 = compute_heat_metric(&[ms(40_000), ms(35_000)], 2, 10, ms(85_000));
    assert_eq!(
        m2,
        TimeTrialMetric::TwoConsecutive {
            total_ms: ms(75_000)
        }
    );

    let m1 = compute_heat_metric(&[ms(38_500)], 1, 15, ms(55_000));
    assert_eq!(
        m1,
        TimeTrialMetric::SingleLap {
            best_lap_ms: ms(38_500)
        }
    );

    let m0 = compute_heat_metric(&[], 1, 19, ms(22_000));
    assert_eq!(
        m0,
        TimeTrialMetric::FurthestGate {
            lap: 1,
            gate: 19,
            time_ms: ms(22_000),
        }
    );
}

#[test]
fn ranking_enforces_four_tier_order_and_timestamp_tie_break() {
    let session_start = UnixMicros::from_micros(1_000);
    let mut records: BTreeMap<String, TimeTrialPilotRecord> = BTreeMap::new();

    // Alice and Bob tie on 3-lap time (90s), but Alice achieved hers earlier.
    record_pilot_heat(
        &mut records,
        &pilot_state("Bob", 3, 57, 90_000, vec![30_000, 30_000, 30_000], 50_000),
        session_start,
    );
    record_pilot_heat(
        &mut records,
        &pilot_state("Alice", 3, 57, 90_000, vec![30_000, 30_000, 30_000], 20_000),
        session_start,
    );
    record_pilot_heat(
        &mut records,
        &pilot_state("Charlie", 2, 10, 70_000, vec![25_000, 25_000], 10_000),
        session_start,
    );
    record_pilot_heat(
        &mut records,
        &pilot_state("Dave", 1, 10, 20_000, vec![20_000], 10_000),
        session_start,
    );
    record_pilot_heat(
        &mut records,
        &pilot_state("Eve", 1, 20, 15_000, vec![], 10_000),
        session_start,
    );
    record_pilot_heat(
        &mut records,
        &pilot_state("Frank", 1, 12, 10_000, vec![], 10_000),
        session_start,
    );

    let ranked = rank_time_trials(records.values());
    let names: Vec<&str> = ranked.iter().map(|e| e.pilot_name.as_str()).collect();
    assert_eq!(
        names,
        vec!["Alice", "Bob", "Charlie", "Dave", "Eve", "Frank"]
    );
    let ranks: Vec<u32> = ranked.iter().map(|e| e.rank).collect();
    assert_eq!(ranks, vec![1, 2, 3, 4, 5, 6]);
    assert_eq!(ranked[0].achieved_at, ElapsedMicros::from_micros(19_000));
}

#[test]
fn remove_and_rename_merge_handles_aliases() -> Result<(), Box<dyn Error>> {
    let session_start = UnixMicros::from_micros(0);
    let mut records = BTreeMap::new();
    record_pilot_heat(
        &mut records,
        &pilot_state("MainTag", 2, 5, 60_000, vec![30_000, 30_000], 100),
        session_start,
    );
    record_pilot_heat(
        &mut records,
        &pilot_state("AltTag", 3, 57, 90_000, vec![29_000, 30_000, 31_000], 200),
        session_start,
    );
    record_pilot_heat(
        &mut records,
        &pilot_state("Spectator", 0, 1, 1_000, vec![], 300),
        session_start,
    );

    remove_pilot_from_records(&mut records, "Spectator")?;
    rename_pilot_in_records(&mut records, "AltTag", "MainTag")?;

    let ranked = rank_time_trials(records.values());
    assert_eq!(ranked.len(), 1);
    assert_eq!(ranked[0].pilot_name, "MainTag");
    assert_eq!(ranked[0].runs_count, 2);
    assert_eq!(
        ranked[0].metric,
        TimeTrialMetric::ThreeConsecutive {
            total_ms: ms(90_000)
        }
    );
    assert_eq!(ranked[0].best_lap_ms, Some(ms(29_000)));
    Ok(())
}

#[test]
fn compare_metrics_prefers_higher_gate_and_faster_time() {
    let a = TimeTrialMetric::FurthestGate {
        lap: 1,
        gate: 15,
        time_ms: ms(20_000),
    };
    let b = TimeTrialMetric::FurthestGate {
        lap: 1,
        gate: 15,
        time_ms: ms(22_000),
    };
    let c = TimeTrialMetric::FurthestGate {
        lap: 1,
        gate: 12,
        time_ms: ms(15_000),
    };
    assert_eq!(compare_metrics(&a, &b), std::cmp::Ordering::Less);
    assert_eq!(compare_metrics(&b, &c), std::cmp::Ordering::Less);
}
