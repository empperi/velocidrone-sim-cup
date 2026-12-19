#![allow(missing_docs, clippy::indexing_slicing)]

use std::collections::BTreeMap;
use std::error::Error;

use vd_core::{HeatLifecycle, HeatTracker};
use vd_types::{
    EventPhase, FinalIndex, PilotTelemetry, PilotUid, RaceTimeMs, RaceTypeInfo, UnixMicros,
};

fn telemetry(
    position: u32,
    lap: u32,
    gate: u32,
    ms: u64,
    finished: bool,
    uid: u64,
) -> PilotTelemetry {
    PilotTelemetry {
        position,
        lap,
        gate,
        time_ms: RaceTimeMs::from_millis(ms),
        finished,
        colour: "FFA300".to_owned(),
        uid: PilotUid::from_raw(uid),
    }
}

fn push_snap(
    tracker: &mut HeatTracker,
    micros: u64,
    lap: u32,
    gate: u32,
    ms: u64,
    finished: bool,
) -> bool {
    let mut snap = BTreeMap::new();
    snap.insert(
        "Empperi".to_owned(),
        telemetry(1, lap, gate, ms, finished, 232_247),
    );
    tracker.on_race_data(UnixMicros::from_micros(micros), &snap)
}

#[test]
fn start_finish_gate_records_exact_three_laps_matching_capture() -> Result<(), Box<dyn Error>> {
    let mut tracker = HeatTracker::new();
    tracker.on_race_start();
    tracker.on_race_type(&RaceTypeInfo {
        race_mode: "THREE_LAP_SINGLE_CLASS".to_owned(),
        race_format: "NORMAL".to_owned(),
        race_laps: 3,
    });
    tracker.on_countdown(5);
    assert_eq!(tracker.lifecycle, HeatLifecycle::Countdown(5));
    tracker.on_countdown(0);
    tracker.on_finish_gate(true);

    assert!(push_snap(&mut tracker, 1_000_000, 1, 1, 2_105, false));
    // Duplicate snapshot must be deduplicated cleanly.
    assert!(!push_snap(&mut tracker, 1_100_000, 1, 1, 2_105, false));
    assert!(push_snap(&mut tracker, 2_000_000, 2, 1, 59_937, false));
    assert!(push_snap(&mut tracker, 3_000_000, 3, 1, 112_620, false));
    assert!(push_snap(&mut tracker, 4_000_000, 3, 57, 166_040, true));

    let pilot = tracker.pilots.get("Empperi").ok_or("missing Empperi")?;
    assert_eq!(
        pilot.completed_laps,
        vec![
            RaceTimeMs::from_millis(59_937),
            RaceTimeMs::from_millis(52_683),
            RaceTimeMs::from_millis(53_420),
        ]
    );
    let total_sum: u64 = pilot.completed_laps.iter().map(|l| l.as_millis()).sum();
    assert_eq!(total_sum, 166_040);
    assert_eq!(tracker.on_race_finished(), HeatLifecycle::ReadyToCommit);
    Ok(())
}

#[test]
fn holeshot_lap_zero_does_not_record_bogus_lap() -> Result<(), Box<dyn Error>> {
    let mut tracker = HeatTracker::new();
    tracker.on_finish_gate(false);

    let mut snap = BTreeMap::new();
    snap.insert(
        "2Stroke".to_owned(),
        telemetry(1, 0, 1, 1_264, false, 407_219),
    );
    assert!(tracker.on_race_data(UnixMicros::from_micros(100), &snap));

    // Crossing from lap 0 -> lap 1 is the start gate, not a completed lap.
    snap.insert(
        "2Stroke".to_owned(),
        telemetry(1, 1, 2, 1_716, false, 407_219),
    );
    assert!(tracker.on_race_data(UnixMicros::from_micros(200), &snap));
    let pilot_after_start = tracker.pilots.get("2Stroke").ok_or("missing 2Stroke")?;
    assert_eq!(pilot_after_start.completed_laps, Vec::new());

    // Crossing from lap 1 -> lap 2 records Lap 1 duration.
    snap.insert(
        "2Stroke".to_owned(),
        telemetry(1, 2, 2, 61_816, false, 407_219),
    );
    assert!(tracker.on_race_data(UnixMicros::from_micros(300), &snap));
    let pilot_lap2 = tracker.pilots.get("2Stroke").ok_or("missing 2Stroke")?;
    assert_eq!(
        pilot_lap2.completed_laps,
        vec![RaceTimeMs::from_millis(61_816)]
    );
    Ok(())
}

#[test]
fn abort_followed_by_race_finished_transitions_to_aborted() {
    let mut tracker = HeatTracker::new();
    tracker.on_race_start();
    let mut snap = BTreeMap::new();
    snap.insert(
        "Empperi".to_owned(),
        telemetry(1, 1, 1, 1_710, false, 232_247),
    );
    tracker.on_race_data(UnixMicros::from_micros(100), &snap);

    tracker.on_race_abort();
    let outcome = tracker.on_race_finished();
    assert_eq!(outcome, HeatLifecycle::Aborted);
    assert_eq!(tracker.lifecycle, HeatLifecycle::Aborted);
}

#[test]
fn detects_implicit_heat_reset_and_sorts_live_active_heat() {
    let mut tracker = HeatTracker::new();
    let mut snap = BTreeMap::new();
    snap.insert("Empperi".to_owned(), telemetry(2, 2, 5, 50_000, false, 1));
    snap.insert("2Stroke".to_owned(), telemetry(1, 2, 8, 49_000, false, 2));
    tracker.on_race_data(UnixMicros::from_micros(500), &snap);

    let live = tracker.to_live_active_heat(
        Some(FinalIndex::from_index(0)),
        1,
        EventPhase::FinalsRunning,
        UnixMicros::from_micros(600),
    );
    assert!(live.race_active);
    assert_eq!(live.pilots[0].pilot_name, "2Stroke");
    assert_eq!(live.pilots[1].pilot_name, "Empperi");

    // Clock regression indicates a new heat started in non-host mode.
    let mut next_heat = BTreeMap::new();
    next_heat.insert("2Stroke".to_owned(), telemetry(1, 0, 1, 1_354, false, 2));
    assert!(tracker.detects_heat_reset(&next_heat));
}

#[test]
fn race_start_before_countdown_stays_idle() {
    let mut tracker = HeatTracker::new();
    tracker.on_race_start();
    assert_eq!(tracker.lifecycle, HeatLifecycle::Idle);

    let after_start = tracker.to_live_active_heat(
        Some(FinalIndex::from_index(0)),
        1,
        EventPhase::FinalsRunning,
        UnixMicros::from_micros(100),
    );
    assert_eq!(
        (
            after_start.race_active,
            after_start.countdown,
            after_start.pilots.is_empty()
        ),
        (false, None, true)
    );

    tracker.on_countdown(5);
    let during_countdown = tracker.to_live_active_heat(
        Some(FinalIndex::from_index(0)),
        1,
        EventPhase::FinalsRunning,
        UnixMicros::from_micros(200),
    );
    assert_eq!(
        (
            tracker.lifecycle,
            during_countdown.race_active,
            during_countdown.countdown
        ),
        (HeatLifecycle::Countdown(5), false, Some(5))
    );

    tracker.on_countdown(0);
    let on_go = tracker.to_live_active_heat(
        Some(FinalIndex::from_index(0)),
        1,
        EventPhase::FinalsRunning,
        UnixMicros::from_micros(300),
    );
    assert_eq!(
        (tracker.lifecycle, on_go.race_active, on_go.countdown),
        (HeatLifecycle::Running, true, None)
    );
}

#[test]
fn race_start_promotes_to_running_on_direct_telemetry() {
    let mut tracker = HeatTracker::new();
    tracker.on_race_start();
    assert!(push_snap(&mut tracker, 400, 1, 1, 1_500, false));

    let direct_running = tracker.to_live_active_heat(
        Some(FinalIndex::from_index(0)),
        1,
        EventPhase::FinalsRunning,
        UnixMicros::from_micros(400),
    );
    assert_eq!(
        (
            tracker.lifecycle,
            direct_running.race_active,
            direct_running.countdown
        ),
        (HeatLifecycle::Running, true, None)
    );
}
