#![allow(missing_docs, clippy::indexing_slicing)]

use std::collections::BTreeMap;
use std::error::Error;
use std::path::Path;

use vd_core::{
    CoreError, DirectorCommand, EventState, StateDiff, apply_command, apply_protocol_event,
};
use vd_protocol::{CaptureReadItem, CaptureReader, parse_capture_event};
use vd_types::{
    DirectorAlert, EventConfig, EventPhase, FinalsConfig, PilotTelemetry, PilotUid, RaceAction,
    RaceTimeMs, TimeTrialMetric, UnixMicros, VelocidroneEvent,
};

const SOLO_ABORT_FIXTURE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../testdata/captures/solo_race_manager_abort.jsonl"
);
const MULTIPLAYER_NON_HOST_FIXTURE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../testdata/captures/multiplayer_non_host_3pilots.jsonl"
);
const MULTIPLAYER_HOST_FIXTURE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../testdata/captures/multiplayer_race_manager_2finishes_1abort.jsonl"
);

fn sample_config() -> EventConfig {
    EventConfig {
        event_id: "01-opening-round".to_owned(),
        title: "Opening Round".to_owned(),
        track_name: "Default Track".to_owned(),
        finals: FinalsConfig {
            target_group_size: 4,
            heats_per_final: 1,
            ..FinalsConfig::default()
        },
    }
}

fn tel(position: u32, lap: u32, gate: u32, ms: u64, finished: bool, uid: u64) -> PilotTelemetry {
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

fn replay_jsonl(
    path: &str,
    mut state: EventState,
    auto_commit_tt: bool,
) -> Result<(EventState, Vec<DirectorAlert>), Box<dyn Error>> {
    let reader = CaptureReader::open_file(Path::new(path))?;
    let mut alerts = Vec::new();
    for item in reader {
        let CaptureReadItem::Record(record) = item? else {
            return Err("unexpected truncated record".into());
        };
        let Some(event) = parse_capture_event(&record.event) else {
            continue;
        };
        let (next_state, out) = apply_protocol_event(state, record.ts_unix_us, &event);
        state = next_state;
        let ready = out
            .alerts
            .iter()
            .any(|a| matches!(a, DirectorAlert::HeatReadyToCommit { .. }));
        alerts.extend(out.alerts);
        if auto_commit_tt && ready {
            let (committed, _) =
                apply_command(state, record.ts_unix_us, DirectorCommand::CommitHeat)?;
            state = committed;
        }
    }
    Ok((state, alerts))
}

fn run_synthetic_tt_heat(
    mut state: EventState,
    ts_base: u64,
    pilots: &[(&str, u64, u64)],
) -> Result<EventState, Box<dyn Error>> {
    let ts = |offset: u64| UnixMicros::from_micros(ts_base + offset);
    let (s, _) = apply_protocol_event(
        state,
        ts(0),
        &VelocidroneEvent::RaceStatus(RaceAction::Start),
    );
    state = s;
    for lap in 1..=3_u32 {
        let map: BTreeMap<String, PilotTelemetry> = pilots
            .iter()
            .enumerate()
            .map(|(i, (name, uid, lap_ms))| {
                let pos = u32::try_from(i + 1).unwrap_or(1);
                let finished = lap == 3;
                let total = u64::from(lap) * lap_ms;
                (
                    (*name).to_owned(),
                    tel(
                        pos,
                        lap,
                        if finished { 57 } else { 1 },
                        total,
                        finished,
                        *uid,
                    ),
                )
            })
            .collect();
        let (s, _) = apply_protocol_event(
            state,
            ts(u64::from(lap) * 1_000),
            &VelocidroneEvent::RaceData { pilots: map },
        );
        state = s;
    }
    let (s, _) = apply_protocol_event(
        state,
        ts(5_000),
        &VelocidroneEvent::RaceStatus(RaceAction::RaceFinished),
    );
    let (s, _) = apply_command(s, ts(6_000), DirectorCommand::CommitHeat)?;
    Ok(s)
}

#[test]
fn replays_host_capture_two_finishes_and_one_abort() -> Result<(), Box<dyn Error>> {
    let initial = EventState::new(
        sample_config(),
        UnixMicros::from_micros(1_796_566_331_000_000),
    );
    let (state, _) = apply_command(
        initial,
        UnixMicros::from_micros(1_796_566_331_000_001),
        DirectorCommand::StartTimeTrials,
    )?;

    let (state, alerts) = replay_jsonl(MULTIPLAYER_HOST_FIXTURE, state, true)?;
    assert_eq!(state.config.track_name, "2025 The World Games");
    assert_eq!(state.time_trials.len(), 1);
    let empperi = &state.time_trials[0];
    assert_eq!(empperi.pilot_name, "Empperi");
    assert_eq!(empperi.runs_count, 2);
    assert_eq!(
        empperi.metric,
        TimeTrialMetric::ThreeConsecutive {
            total_ms: RaceTimeMs::from_millis(128_717)
        }
    );
    assert_eq!(empperi.best_lap_ms, Some(RaceTimeMs::from_millis(42_171)));
    assert!(
        alerts
            .iter()
            .any(|a| matches!(a, DirectorAlert::HeatAborted))
    );
    Ok(())
}

#[test]
fn replays_solo_abort_capture_and_discards_heat() -> Result<(), Box<dyn Error>> {
    let initial = EventState::new(
        sample_config(),
        UnixMicros::from_micros(1_796_565_439_000_000),
    );
    let (state, _) = apply_command(
        initial,
        UnixMicros::from_micros(1_796_565_439_000_001),
        DirectorCommand::StartTimeTrials,
    )?;

    let (state, alerts) = replay_jsonl(SOLO_ABORT_FIXTURE, state, true)?;
    assert!(
        alerts
            .iter()
            .any(|a| matches!(a, DirectorAlert::HeatAborted))
    );
    assert!(state.time_trials.is_empty());
    assert_eq!(state.heat_tracker.pilots["Empperi"].completed_laps.len(), 2);
    Ok(())
}

#[test]
fn replays_non_host_three_pilots_across_implicit_heat_resets() -> Result<(), Box<dyn Error>> {
    let initial = EventState::new(
        sample_config(),
        UnixMicros::from_micros(1_796_565_776_000_000),
    );
    let (state, _) = apply_command(
        initial,
        UnixMicros::from_micros(1_796_565_776_000_001),
        DirectorCommand::StartTimeTrials,
    )?;

    let (state, _) = replay_jsonl(MULTIPLAYER_NON_HOST_FIXTURE, state, false)?;
    let (state, _) = apply_command(
        state,
        UnixMicros::from_micros(1_796_566_010_000_000),
        DirectorCommand::CutHeatShort,
    )?;
    let names: Vec<&str> = state
        .time_trials
        .iter()
        .map(|e| e.pilot_name.as_str())
        .collect();
    assert_eq!(names.len(), 3);
    assert!(
        names.contains(&"2Stroke") && names.contains(&"Empperi") && names.contains(&"MRzepa83")
    );
    Ok(())
}

fn setup_finals_six_pilots() -> Result<EventState, Box<dyn Error>> {
    let t0 = UnixMicros::from_micros(1_000);
    let state = EventState::new(sample_config(), t0);
    let (state, _) = apply_command(state, t0, DirectorCommand::StartTimeTrials)?;
    let state = run_synthetic_tt_heat(
        state,
        10_000,
        &[
            ("P1", 1, 20_000),
            ("P2", 2, 21_000),
            ("P3", 3, 22_000),
            ("P4", 4, 23_000),
            ("P5", 5, 24_000),
            ("P6", 6, 25_000),
        ],
    )?;
    let (state, _) = apply_command(
        state,
        UnixMicros::from_micros(50_000),
        DirectorCommand::CloseTimeTrials,
    )?;
    let (state, _) = apply_command(
        state,
        UnixMicros::from_micros(51_000),
        DirectorCommand::PreviewBracket { group_size: 4 },
    )?;
    let (state, _) = apply_command(
        state,
        UnixMicros::from_micros(52_000),
        DirectorCommand::ConfirmBracket,
    )?;
    Ok(state)
}

fn finish_heat_with_snapshot(
    state: EventState,
    ts_base: u64,
    pilots: BTreeMap<String, PilotTelemetry>,
) -> (EventState, Vec<DirectorAlert>) {
    let (s, d_out) = apply_protocol_event(
        state,
        UnixMicros::from_micros(ts_base),
        &VelocidroneEvent::RaceData { pilots },
    );
    let (s, f_out) = apply_protocol_event(
        s,
        UnixMicros::from_micros(ts_base + 1_000),
        &VelocidroneEvent::RaceStatus(RaceAction::RaceFinished),
    );
    let mut alerts = d_out.alerts;
    alerts.extend(f_out.alerts);
    (s, alerts)
}

fn run_b_final_with_mismatch(state: EventState) -> Result<EventState, Box<dyn Error>> {
    let b_snap = BTreeMap::from([
        ("P3".to_owned(), tel(1, 3, 57, 60_000, true, 3)),
        ("P4".to_owned(), tel(2, 3, 57, 61_000, true, 4)),
        ("P5".to_owned(), tel(3, 3, 57, 62_000, true, 5)),
        ("Rogue".to_owned(), tel(4, 1, 1, 5_000, false, 99)),
    ]);
    let (s, alerts) = finish_heat_with_snapshot(state, 60_000, b_snap);
    assert!(
        alerts
            .iter()
            .any(|a| matches!(a, DirectorAlert::RosterMismatch { .. }))
    );
    assert!(matches!(
        apply_command(
            s.clone(),
            UnixMicros::from_micros(62_000),
            DirectorCommand::CommitHeat
        ),
        Err(CoreError::RosterMismatch { .. })
    ));
    let (s, _) = apply_command(
        s,
        UnixMicros::from_micros(63_000),
        DirectorCommand::ForceCommitHeat,
    )?;
    Ok(s)
}

#[test]
fn full_lifecycle_mismatch_force_commit_checkpoint_and_export() -> Result<(), Box<dyn Error>> {
    let state = setup_finals_six_pilots()?;
    assert_eq!(state.phase, EventPhase::FinalsRunning);

    // Checkpoint round-trip serialization.
    let state: EventState = serde_json::from_str(&serde_json::to_string(&state)?)?;
    let s = run_b_final_with_mismatch(state)?;

    // A-Final now has P1, P2 plus bumped-up P3, P4.
    let a_snap = BTreeMap::from([
        ("P3".to_owned(), tel(1, 3, 57, 58_000, true, 3)),
        ("P1".to_owned(), tel(2, 3, 57, 59_000, true, 1)),
        ("P2".to_owned(), tel(3, 3, 57, 60_000, true, 2)),
        ("P4".to_owned(), tel(4, 3, 57, 61_000, true, 4)),
    ]);
    let (s, _) = finish_heat_with_snapshot(s, 70_000, a_snap);
    let (s, _) = apply_command(
        s,
        UnixMicros::from_micros(72_000),
        DirectorCommand::CommitHeat,
    )?;
    let (final_state, fin_out) = apply_command(
        s,
        UnixMicros::from_micros(73_000),
        DirectorCommand::FinalizeEvent,
    )?;

    let result = final_state
        .finalized_result
        .ok_or("missing finalized_result")?;
    let ranks: Vec<&str> = result
        .overall_standings
        .iter()
        .map(|r| r.pilot_name.as_str())
        .collect();
    assert_eq!(ranks, vec!["P3", "P1", "P2", "P4", "P5", "P6"]);
    assert!(
        fin_out
            .diffs
            .iter()
            .any(|d| matches!(d, StateDiff::EventFinalized(_)))
    );
    Ok(())
}

#[test]
fn reopen_rename_remove_and_discard_commands_update_state() -> Result<(), Box<dyn Error>> {
    let t0 = UnixMicros::from_micros(1_000);
    let state = EventState::new(sample_config(), t0);
    let (state, _) = apply_command(state, t0, DirectorCommand::StartTimeTrials)?;
    let state = run_synthetic_tt_heat(state, 5_000, &[("Alias", 1, 20_000), ("Ghost", 2, 25_000)])?;

    let (state, _) = apply_command(
        state,
        UnixMicros::from_micros(20_000),
        DirectorCommand::CloseTimeTrials,
    )?;
    let (state, _) = apply_command(
        state,
        UnixMicros::from_micros(21_000),
        DirectorCommand::ReopenTimeTrials,
    )?;
    assert_eq!(state.phase, EventPhase::TimeTrials);

    let (state, _) = apply_command(
        state,
        UnixMicros::from_micros(22_000),
        DirectorCommand::RenamePilot {
            from: "Alias".to_owned(),
            to: "MainPilot".to_owned(),
        },
    )?;
    let (state, _) = apply_command(
        state,
        UnixMicros::from_micros(23_000),
        DirectorCommand::RemovePilot {
            pilot_name: "Ghost".to_owned(),
        },
    )?;
    assert_eq!(state.time_trials.len(), 1);
    assert_eq!(state.time_trials[0].pilot_name, "MainPilot");

    let (state, _) = apply_command(
        state,
        UnixMicros::from_micros(24_000),
        DirectorCommand::DiscardHeat,
    )?;
    assert!(state.heat_tracker.pilots.is_empty());
    Ok(())
}
