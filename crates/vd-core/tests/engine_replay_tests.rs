#![allow(missing_docs, clippy::indexing_slicing)]

use std::collections::BTreeMap;
use std::error::Error;
use std::path::Path;

use vd_core::{
    CoreError, DirectorCommand, EventState, HeatLifecycle, StateDiff, apply_command,
    apply_protocol_event,
};
use vd_protocol::{CaptureReadItem, CaptureReader, parse_capture_event};
use vd_types::{
    DirectorAlert, EventConfig, EventPhase, FinalIndex, FinalsConfig, PilotTelemetry, PilotUid,
    RaceAction, RaceTimeMs, TimeTrialMetric, UnixMicros, VelocidroneEvent,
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
    assert_eq!(state.time_trials, Vec::new());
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
    assert_eq!(state.heat_tracker.pilots, BTreeMap::new());
    Ok(())
}

#[test]
fn single_pilot_commit_close_and_bracket_preview_produces_size_one_a_final()
-> Result<(), Box<dyn Error>> {
    let t0 = UnixMicros::from_micros(1_000);
    let state = EventState::new(sample_config(), t0);
    let (state, _) = apply_command(state, t0, DirectorCommand::StartTimeTrials)?;

    let snap = BTreeMap::from([("Solo".to_owned(), tel(1, 3, 57, 95_000, true, 101))]);
    let (state, _) = finish_heat_with_snapshot(state, 5_000, snap);
    assert_eq!(state.heat_tracker.lifecycle, HeatLifecycle::ReadyToCommit);

    let (state, _) = apply_command(
        state,
        UnixMicros::from_micros(7_000),
        DirectorCommand::CommitHeat,
    )?;
    let (state, _) = apply_command(
        state,
        UnixMicros::from_micros(8_000),
        DirectorCommand::CloseTimeTrials,
    )?;
    assert_eq!(state.phase, EventPhase::BracketPreview);
    assert_eq!(state.finals.len(), 1);
    assert_eq!(state.finals[0].label, "A-Final");
    assert_eq!(state.finals[0].standings.len(), 1);
    assert_eq!(state.finals[0].standings[0].pilot_name, "Solo");
    Ok(())
}

#[test]
fn replays_host_capture_without_manual_commit_folds_tt_heat_on_next_start()
-> Result<(), Box<dyn Error>> {
    let initial = EventState::new(
        sample_config(),
        UnixMicros::from_micros(1_796_566_331_000_000),
    );
    let (state, _) = apply_command(
        initial,
        UnixMicros::from_micros(1_796_566_331_000_001),
        DirectorCommand::StartTimeTrials,
    )?;
    assert!(!state.heat_tracker.racestatus_seen);

    let (state, _) = replay_jsonl(MULTIPLAYER_HOST_FIXTURE, state, false)?;
    assert!(state.heat_tracker.racestatus_seen);
    assert_eq!(state.time_trials.len(), 1);
    assert_eq!(state.time_trials[0].pilot_name, "Empperi");
    assert_eq!(state.time_trials[0].runs_count, 2);
    assert_eq!(
        state.time_trials[0].metric,
        TimeTrialMetric::ThreeConsecutive {
            total_ms: RaceTimeMs::from_millis(128_717),
        }
    );
    assert_eq!(state.heat_tracker.lifecycle, HeatLifecycle::Aborted);
    Ok(())
}

#[test]
fn finals_ready_to_commit_preserves_heat_and_alerts_on_next_start() -> Result<(), Box<dyn Error>> {
    let state = setup_finals_six_pilots()?;
    let b_snap = BTreeMap::from([
        ("P3".to_owned(), tel(1, 3, 57, 60_000, true, 3)),
        ("P4".to_owned(), tel(2, 3, 57, 61_000, true, 4)),
        ("P5".to_owned(), tel(3, 3, 57, 62_000, true, 5)),
        ("P6".to_owned(), tel(4, 3, 57, 63_000, true, 6)),
    ]);
    let (state, _) = finish_heat_with_snapshot(state, 60_000, b_snap);
    assert_eq!(state.heat_tracker.lifecycle, HeatLifecycle::ReadyToCommit);
    assert!(state.heat_tracker.racestatus_seen);

    // Next Start + Countdown + RaceData must NOT wipe the uncommitted Finals heat.
    let (state, start_out) = apply_protocol_event(
        state,
        UnixMicros::from_micros(65_000),
        &VelocidroneEvent::RaceStatus(RaceAction::Start),
    );
    assert!(
        start_out
            .alerts
            .iter()
            .any(|a| matches!(a, DirectorAlert::UncommittedHeatPending { heat_number: 1 }))
    );
    assert_eq!(state.heat_tracker.lifecycle, HeatLifecycle::ReadyToCommit);

    let (state, _) = apply_protocol_event(
        state,
        UnixMicros::from_micros(66_000),
        &VelocidroneEvent::Countdown { count_value: 3 },
    );
    let next_snap = BTreeMap::from([("P3".to_owned(), tel(1, 0, 1, 500, false, 3))]);
    let (state, data_out) = apply_protocol_event(
        state,
        UnixMicros::from_micros(67_000),
        &VelocidroneEvent::RaceData { pilots: next_snap },
    );
    assert_eq!(data_out.diffs, Vec::new());
    assert_eq!(state.heat_tracker.lifecycle, HeatLifecycle::ReadyToCommit);
    assert_eq!(
        state.heat_tracker.pilots["P3"].last_time_ms,
        RaceTimeMs::from_millis(60_000)
    );
    Ok(())
}

#[test]
fn non_host_finals_implicit_reset_protects_heat_and_alerts() -> Result<(), Box<dyn Error>> {
    let mut state = setup_finals_six_pilots()?;
    // Simulate a non-host Finals session where `racestatus` has not been seen.
    state.heat_tracker.racestatus_seen = false;

    let b_snap = BTreeMap::from([
        ("P3".to_owned(), tel(1, 3, 57, 60_000, true, 3)),
        ("P4".to_owned(), tel(2, 3, 57, 61_000, true, 4)),
        ("P5".to_owned(), tel(3, 3, 57, 62_000, true, 5)),
        ("P6".to_owned(), tel(4, 3, 57, 63_000, true, 6)),
    ]);
    let (state, _) = apply_protocol_event(
        state,
        UnixMicros::from_micros(60_000),
        &VelocidroneEvent::RaceData { pilots: b_snap },
    );
    assert_eq!(state.heat_tracker.lifecycle, HeatLifecycle::Running);

    let regressed_snap = BTreeMap::from([("P3".to_owned(), tel(1, 0, 1, 1_200, false, 3))]);
    let (state, out) = apply_protocol_event(
        state,
        UnixMicros::from_micros(65_000),
        &VelocidroneEvent::RaceData {
            pilots: regressed_snap,
        },
    );
    assert_eq!(state.heat_tracker.lifecycle, HeatLifecycle::ReadyToCommit);
    assert!(
        out.alerts
            .iter()
            .any(|a| matches!(a, DirectorAlert::UncommittedHeatPending { heat_number: 1 }))
    );
    assert_eq!(
        state.heat_tracker.pilots["P3"].last_time_ms,
        RaceTimeMs::from_millis(60_000)
    );
    assert!(!state.heat_tracker.racestatus_seen);
    Ok(())
}

#[test]
fn set_heats_per_final_updates_bracket_preview() -> Result<(), Box<dyn Error>> {
    let t0 = UnixMicros::from_micros(1_000);
    let state = EventState::new(sample_config(), t0);
    let (state, _) = apply_command(state, t0, DirectorCommand::StartTimeTrials)?;
    let state = run_synthetic_tt_heat(state, 5_000, &[("Alpha", 1, 20_000), ("Bravo", 2, 22_000)])?;
    let (preview, _) = apply_command(
        state,
        UnixMicros::from_micros(20_000),
        DirectorCommand::CloseTimeTrials,
    )?;

    let (updated, out) = apply_command(
        preview,
        UnixMicros::from_micros(22_000),
        DirectorCommand::SetHeatsPerFinal { heats_per_final: 3 },
    )?;
    assert_eq!(updated.config.finals.heats_per_final, 3);
    assert!(updated.finals.iter().all(|node| node.heats_total == 3));
    assert!(out.diffs.contains(&StateDiff::BracketUpdated));
    assert!(out.diffs.contains(&StateDiff::CheckpointRequired));
    Ok(())
}

#[test]
fn set_heats_per_final_rejects_invalid_phase_and_bounds() -> Result<(), Box<dyn Error>> {
    let t0 = UnixMicros::from_micros(1_000);
    let state = EventState::new(sample_config(), t0);
    let (state, _) = apply_command(state, t0, DirectorCommand::StartTimeTrials)?;
    let state = run_synthetic_tt_heat(state, 5_000, &[("Alpha", 1, 20_000), ("Bravo", 2, 22_000)])?;

    let err_tt = apply_command(
        state.clone(),
        UnixMicros::from_micros(15_000),
        DirectorCommand::SetHeatsPerFinal { heats_per_final: 3 },
    );
    assert!(matches!(
        err_tt,
        Err(CoreError::InvalidPhaseTransition { .. })
    ));

    let (preview, _) = apply_command(
        state,
        UnixMicros::from_micros(20_000),
        DirectorCommand::CloseTimeTrials,
    )?;
    assert!(matches!(
        apply_command(
            preview.clone(),
            UnixMicros::from_micros(21_000),
            DirectorCommand::SetHeatsPerFinal { heats_per_final: 0 },
        ),
        Err(CoreError::InvalidHeatsPerFinal(0))
    ));
    assert!(matches!(
        apply_command(
            preview,
            UnixMicros::from_micros(21_000),
            DirectorCommand::SetHeatsPerFinal { heats_per_final: 6 },
        ),
        Err(CoreError::InvalidHeatsPerFinal(6))
    ));
    Ok(())
}

#[test]
fn completing_a_final_clears_active_final_and_live_heat_before_finalize()
-> Result<(), Box<dyn Error>> {
    let state = setup_finals_six_pilots()?;
    let s = run_b_final_with_mismatch(state)?;
    assert!(!s.all_finals_completed());
    assert!(s.to_live_active_heat().is_some());

    let a_snap = BTreeMap::from([
        ("P1".to_owned(), tel(1, 3, 57, 58_000, true, 1)),
        ("P2".to_owned(), tel(2, 3, 57, 59_000, true, 2)),
        ("P3".to_owned(), tel(3, 3, 57, 60_000, true, 3)),
        ("P4".to_owned(), tel(4, 3, 57, 61_000, true, 4)),
    ]);
    let (s, _) = finish_heat_with_snapshot(s, 70_000, a_snap);
    let (post_finals, commit_out) = apply_command(
        s,
        UnixMicros::from_micros(72_000),
        DirectorCommand::CommitHeat,
    )?;

    assert!(post_finals.all_finals_completed());
    assert_eq!(post_finals.active_final_index, None);
    assert_eq!(post_finals.to_live_active_heat(), None);
    assert_eq!(post_finals.phase, EventPhase::FinalsRunning);
    assert!(post_finals.active);
    assert!(
        commit_out
            .diffs
            .contains(&StateDiff::ActiveHeatUpdated(None))
    );
    Ok(())
}

fn sample_adjust_b_command() -> DirectorCommand {
    DirectorCommand::AdjustHeatResults {
        final_index: FinalIndex::from_index(1),
        heat_number: 1,
        ordered_pilots: vec!["P5".to_owned(), "P4".to_owned(), "P6".to_owned()],
        dq_pilots: vec!["P3".to_owned()],
        dns_pilots: vec![],
        note: Some("cut track".to_owned()),
    }
}

#[test]
fn adjust_heat_results_command_enforces_phase_emits_diffs_and_locks_downstream()
-> Result<(), Box<dyn Error>> {
    let t0 = UnixMicros::from_micros(1_000);
    let adjust_b = sample_adjust_b_command();
    assert!(matches!(
        apply_command(EventState::new(sample_config(), t0), t0, adjust_b.clone()),
        Err(CoreError::InvalidPhaseTransition {
            from: EventPhase::LobbySetup,
            action: "AdjustHeatResults"
        })
    ));

    let state = run_b_final_with_mismatch(setup_finals_six_pilots()?)?;
    let (adjusted, adj_out) =
        apply_command(state, UnixMicros::from_micros(64_000), adjust_b.clone())?;
    assert!(adj_out.diffs.contains(&StateDiff::BracketUpdated));
    assert!(adj_out.diffs.contains(&StateDiff::CheckpointRequired));
    let a_names: Vec<&str> = adjusted.finals[0]
        .standings
        .iter()
        .map(|s| s.pilot_name.as_str())
        .collect();
    assert_eq!(a_names, vec!["P1", "P2", "P4", "P5"]);

    let a_snap = BTreeMap::from([
        ("P1".to_owned(), tel(1, 3, 57, 58_000, true, 1)),
        ("P2".to_owned(), tel(2, 3, 57, 59_000, true, 2)),
        ("P4".to_owned(), tel(3, 3, 57, 60_000, true, 4)),
        ("P5".to_owned(), tel(4, 3, 57, 61_000, true, 5)),
    ]);
    let (s, _) = finish_heat_with_snapshot(adjusted, 70_000, a_snap);
    let (s, _) = apply_command(
        s,
        UnixMicros::from_micros(72_000),
        DirectorCommand::CommitHeat,
    )?;
    assert!(matches!(
        apply_command(s.clone(), UnixMicros::from_micros(72_500), adjust_b.clone()),
        Err(CoreError::DownstreamFinalLocked { .. })
    ));

    let (done, _) = apply_command(
        s,
        UnixMicros::from_micros(73_000),
        DirectorCommand::FinalizeEvent,
    )?;
    assert!(matches!(
        apply_command(done, UnixMicros::from_micros(74_000), adjust_b),
        Err(CoreError::InvalidPhaseTransition {
            from: EventPhase::EventCompleted,
            action: "AdjustHeatResults"
        })
    ));
    Ok(())
}
