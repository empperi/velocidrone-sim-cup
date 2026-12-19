#![allow(missing_docs, clippy::indexing_slicing)]

use std::collections::BTreeMap;
use std::error::Error;

use vd_core::{
    CoreError, HeatAdjustment, HeatTracker, adjust_heat_results, advance_bump_ups,
    apply_heat_results_to_final, build_event_result, check_heat_roster, score_heat_pilots,
    seed_bump_up_bracket,
};
use vd_types::{
    ElapsedMicros, EventConfig, FinalBracketNode, FinalIndex, FinalSlotOrigin, FinalsConfig,
    PilotTelemetry, PilotUid, RaceTimeMs, TimeTrialEntry, TimeTrialMetric, UnixMicros,
};

fn make_entries(names: &[&str]) -> Vec<TimeTrialEntry> {
    names
        .iter()
        .enumerate()
        .map(|(idx, name)| {
            let rank = u32::try_from(idx + 1).unwrap_or(u32::MAX);
            TimeTrialEntry {
                rank,
                pilot_name: (*name).to_owned(),
                uid: Some(PilotUid::from_raw(u64::from(rank))),
                metric: TimeTrialMetric::ThreeConsecutive {
                    total_ms: RaceTimeMs::from_millis(90_000 + u64::from(rank) * 500),
                },
                best_lap_ms: Some(RaceTimeMs::from_millis(30_000)),
                runs_count: 1,
                achieved_at: ElapsedMicros::from_micros(u64::from(rank) * 1_000),
            }
        })
        .collect()
}

fn tel(position: u32, lap: u32, gate: u32, ms: u64, finished: bool, uid: u64) -> PilotTelemetry {
    PilotTelemetry {
        position,
        lap,
        gate,
        time_ms: RaceTimeMs::from_millis(ms),
        finished,
        colour: "FFFFFF".to_owned(),
        uid: PilotUid::from_raw(uid),
    }
}

fn run_b_final_heat_one(
    b_final: &mut FinalBracketNode,
    config: &FinalsConfig,
) -> BTreeMap<String, vd_types::PilotHeatResult> {
    let mut heat1 = HeatTracker::new();
    let mut s1 = BTreeMap::new();
    s1.insert("Seed3".to_owned(), tel(1, 3, 57, 100_000, true, 3));
    s1.insert("Seed4".to_owned(), tel(2, 2, 20, 95_000, false, 4));
    s1.insert("Seed5".to_owned(), tel(3, 2, 10, 90_000, false, 5));
    s1.insert("Spectator".to_owned(), tel(4, 1, 1, 5_000, false, 99));
    heat1.on_race_data(UnixMicros::from_micros(100), &s1);
    let res1 = score_heat_pilots(b_final, &heat1, 1, config);
    apply_heat_results_to_final(b_final, &res1, config);
    res1
}

fn run_b_final_heat_two(b_final: &mut FinalBracketNode, config: &FinalsConfig) {
    let mut heat2 = HeatTracker::new();
    let mut s2 = BTreeMap::new();
    s2.insert("Seed5".to_owned(), tel(1, 3, 57, 98_000, true, 5));
    s2.insert("Seed4".to_owned(), tel(2, 3, 57, 99_000, true, 4));
    s2.insert("Seed3".to_owned(), tel(3, 3, 57, 101_000, true, 3));
    s2.insert("Seed6".to_owned(), tel(4, 3, 57, 110_000, true, 6));
    heat2.on_race_data(UnixMicros::from_micros(200), &s2);
    let res2 = score_heat_pilots(b_final, &heat2, 2, config);
    apply_heat_results_to_final(b_final, &res2, config);
}

#[test]
fn roster_check_detects_missing_and_unexpected_pilots() -> Result<(), Box<dyn Error>> {
    let entries = make_entries(&["P1", "P2", "P3", "P4", "P5", "P6"]);
    let config = FinalsConfig::default();
    let bracket = seed_bump_up_bracket(&entries, &config)?;
    let b_final = &bracket[1];

    let mut heat = HeatTracker::new();
    let mut snap = BTreeMap::new();
    snap.insert("P3".to_owned(), tel(1, 1, 1, 1_000, false, 3));
    snap.insert("P4".to_owned(), tel(2, 1, 1, 1_100, false, 4));
    snap.insert("P5".to_owned(), tel(3, 1, 1, 1_200, false, 5));
    snap.insert("Rogue".to_owned(), tel(4, 1, 1, 1_300, false, 99));
    heat.on_race_data(UnixMicros::from_micros(100), &snap);

    let check = check_heat_roster(b_final, &heat);
    assert!(!check.is_clean());
    assert_eq!(check.expected_missing, vec!["P6"]);
    assert_eq!(check.unexpected_active, vec!["Rogue"]);
    Ok(())
}

#[test]
fn cut_heat_and_dns_scoring_tie_breaks_and_advances_bump_ups() -> Result<(), Box<dyn Error>> {
    let entries = make_entries(&["Seed1", "Seed2", "Seed3", "Seed4", "Seed5", "Seed6"]);
    let config = FinalsConfig {
        target_group_size: 4,
        heats_per_final: 2,
        ..FinalsConfig::default()
    };
    let mut bracket = seed_bump_up_bracket(&entries, &config)?;

    let res1 = run_b_final_heat_one(&mut bracket[1], &config);
    assert_eq!(
        (
            res1["Seed3"].points,
            res1["Seed4"].points,
            res1["Seed5"].points,
            res1["Seed6"].points
        ),
        (10, 8, 6, 0)
    );
    assert!(res1["Seed6"].dns && !res1.contains_key("Spectator") && !bracket[1].completed);

    run_b_final_heat_two(&mut bracket[1], &config);
    assert!(bracket[1].completed);
    advance_bump_ups(&mut bracket, 1, &config);

    // Totals: Seed3=16, Seed4=16, Seed5=16, Seed6=4. Tie-breaker: time_trial_rank ASC -> Seed3, Seed4, Seed5.
    assert_eq!(bracket[1].standings[0].pilot_name, "Seed3");
    assert!(bracket[1].standings[0].advanced && bracket[1].standings[1].advanced);
    assert!(!bracket[1].standings[2].advanced && bracket[0].standings.len() == 4);

    let err = build_event_result(
        EventConfig {
            event_id: "01".to_owned(),
            title: "Round 1".to_owned(),
            track_name: "Stadium".to_owned(),
            finals: config,
        },
        UnixMicros::from_micros(999),
        entries,
        bracket,
    );
    assert!(matches!(err, Err(CoreError::FinalNotComplete(_))));
    Ok(())
}

type SnapRow = (&'static str, u32, u32, u32, u64, bool, u64);

fn push_snap(tracker: &mut HeatTracker, ts: u64, rows: &[SnapRow]) {
    let map = rows
        .iter()
        .map(|&(name, pos, lap, gate, ms, finished, uid)| {
            (name.to_owned(), tel(pos, lap, gate, ms, finished, uid))
        })
        .collect();
    tracker.on_race_data(UnixMicros::from_micros(ts), &map);
}

fn run_fast_b_final(
    b_final: &FinalBracketNode,
    config: &FinalsConfig,
) -> BTreeMap<String, vd_types::PilotHeatResult> {
    let mut b_heat = HeatTracker::new();
    push_snap(
        &mut b_heat,
        50,
        &[
            ("Seed3", 1, 1, 1, 1_500, false, 3),
            ("Seed4", 2, 1, 1, 1_600, false, 4),
            ("Seed5", 3, 1, 1, 1_700, false, 5),
        ],
    );
    push_snap(
        &mut b_heat,
        100,
        &[
            ("Seed3", 1, 2, 1, 16_000, false, 3),
            ("Seed4", 2, 2, 1, 17_000, false, 4),
            ("Seed5", 3, 2, 1, 18_000, false, 5),
        ],
    );
    push_snap(
        &mut b_heat,
        200,
        &[
            ("Seed3", 1, 3, 1, 30_500, false, 3),
            ("Seed4", 2, 3, 1, 34_000, false, 4),
            ("Seed5", 3, 3, 1, 36_000, false, 5),
        ],
    );
    push_snap(
        &mut b_heat,
        300,
        &[
            ("Seed3", 1, 3, 12, 47_500, true, 3),
            ("Seed4", 2, 3, 12, 51_500, true, 4),
            ("Seed5", 3, 3, 12, 54_500, true, 5),
        ],
    );
    score_heat_pilots(b_final, &b_heat, 1, config)
}

fn run_fast_a_final(
    a_final: &FinalBracketNode,
    config: &FinalsConfig,
) -> BTreeMap<String, vd_types::PilotHeatResult> {
    let mut a_heat = HeatTracker::new();
    push_snap(
        &mut a_heat,
        350,
        &[
            ("Seed1", 1, 1, 1, 1_500, false, 1),
            ("Seed3", 2, 1, 1, 1_600, false, 3),
        ],
    );
    push_snap(
        &mut a_heat,
        400,
        &[
            ("Seed1", 1, 2, 1, 15_000, false, 1),
            ("Seed3", 2, 2, 1, 15_500, false, 3),
        ],
    );
    push_snap(
        &mut a_heat,
        500,
        &[
            ("Seed1", 1, 2, 12, 30_000, true, 1),
            ("Seed3", 2, 2, 12, 31_000, true, 3),
        ],
    );
    score_heat_pilots(a_final, &a_heat, 1, config)
}

#[test]
fn heat_results_and_overall_standings_track_fastest_race_lap_across_finals()
-> Result<(), Box<dyn Error>> {
    let entries = make_entries(&["Seed1", "Seed2", "Seed3", "Seed4", "Seed5", "Seed6"]);
    let config = FinalsConfig {
        target_group_size: 4,
        heats_per_final: 1,
        ..FinalsConfig::default()
    };
    let mut bracket = seed_bump_up_bracket(&entries, &config)?;

    let b_res = run_fast_b_final(&bracket[1], &config);
    assert_eq!(
        b_res["Seed3"].best_lap_ms,
        Some(RaceTimeMs::from_millis(14_500))
    );
    assert_eq!(b_res["Seed6"].best_lap_ms, None);
    apply_heat_results_to_final(&mut bracket[1], &b_res, &config);
    advance_bump_ups(&mut bracket, 1, &config);

    let a_res = run_fast_a_final(&bracket[0], &config);
    apply_heat_results_to_final(&mut bracket[0], &a_res, &config);

    let exported = build_event_result(
        EventConfig {
            event_id: "01".to_owned(),
            title: "Round 1".to_owned(),
            track_name: "Stadium".to_owned(),
            finals: config,
        },
        UnixMicros::from_micros(999),
        entries,
        bracket,
    )?;
    let lap_of = |name: &str| {
        exported
            .overall_standings
            .iter()
            .find(|r| r.pilot_name == name)
            .and_then(|r| r.best_race_lap_ms)
    };
    assert_eq!(lap_of("Seed3"), Some(RaceTimeMs::from_millis(14_500)));
    assert_eq!(lap_of("Seed1"), Some(RaceTimeMs::from_millis(15_000)));
    assert_eq!(lap_of("Seed6"), None);
    Ok(())
}

fn names_of(node: &FinalBracketNode) -> Vec<&str> {
    node.standings
        .iter()
        .map(|s| s.pilot_name.as_str())
        .collect()
}

fn heat_row<'a>(
    node: &'a FinalBracketNode,
    pilot: &str,
    heat_number: u8,
) -> Option<&'a vd_types::PilotHeatResult> {
    node.standings
        .iter()
        .find(|s| s.pilot_name == pilot)
        .and_then(|s| s.heat_results.iter().find(|r| r.heat_number == heat_number))
}

fn setup_b_final_bracket(heats_per_final: u8) -> Result<Vec<FinalBracketNode>, Box<dyn Error>> {
    let entries = make_entries(&["Seed1", "Seed2", "Seed3", "Seed4", "Seed5", "Seed6"]);
    let config = FinalsConfig {
        target_group_size: 4,
        heats_per_final,
        ..FinalsConfig::default()
    };
    let mut bracket = seed_bump_up_bracket(&entries, &config)?;
    let b_res = run_fast_b_final(&bracket[1], &config);
    apply_heat_results_to_final(&mut bracket[1], &b_res, &config);
    advance_bump_ups(&mut bracket, 1, &config);
    Ok(bracket)
}

fn base_valid_b_adjustment() -> HeatAdjustment {
    HeatAdjustment {
        final_index: FinalIndex::from_index(1),
        heat_number: 1,
        ordered_pilots: vec![
            "Seed3".to_owned(),
            "Seed4".to_owned(),
            "Seed5".to_owned(),
            "Seed6".to_owned(),
        ],
        dq_pilots: vec![],
        dns_pilots: vec![],
        note: None,
    }
}

fn assert_dq_preserves_telemetry(
    row: &vd_types::PilotHeatResult,
    orig: &vd_types::PilotHeatResult,
) {
    assert!(row.dq && !row.dns && row.position.is_none());
    assert_eq!(row.points, 0);
    assert_eq!(row.total_time_ms, orig.total_time_ms);
    assert_eq!(row.laps_completed, orig.laps_completed);
    assert_eq!(row.gate_reached, orig.gate_reached);
    assert_eq!(row.best_lap_ms, orig.best_lap_ms);
    assert_eq!(row.finished, orig.finished);
    assert_eq!(row.adjustment_note.as_deref(), Some("missed gate 7"));
}

#[test]
fn adjust_heat_results_reorders_dq_dns_and_preserves_telemetry() -> Result<(), Box<dyn Error>> {
    let config = FinalsConfig {
        target_group_size: 4,
        heats_per_final: 2,
        ..FinalsConfig::default()
    };
    let mut bracket = setup_b_final_bracket(2)?;
    let orig_seed3 = heat_row(&bracket[1], "Seed3", 1)
        .ok_or("missing Seed3")?
        .clone();
    let orig_seed4 = heat_row(&bracket[1], "Seed4", 1)
        .ok_or("missing Seed4")?
        .clone();
    let adjustment = HeatAdjustment {
        final_index: FinalIndex::from_index(1),
        heat_number: 1,
        ordered_pilots: vec!["Seed4".to_owned(), "Seed5".to_owned()],
        dq_pilots: vec!["Seed3".to_owned()],
        dns_pilots: vec!["Seed6".to_owned()],
        note: Some("  missed gate 7  ".to_owned()),
    };
    adjust_heat_results(&mut bracket, &adjustment, &config)?;

    let b_final = &bracket[1];
    assert_dq_preserves_telemetry(heat_row(b_final, "Seed3", 1).ok_or("missing")?, &orig_seed3);
    let s4 = heat_row(b_final, "Seed4", 1).ok_or("missing")?;
    assert_eq!(
        (s4.position, s4.points, s4.dq, s4.dns),
        (Some(1), 10, false, false)
    );
    assert_eq!(
        (s4.total_time_ms, s4.best_lap_ms),
        (orig_seed4.total_time_ms, orig_seed4.best_lap_ms)
    );
    let s5 = heat_row(b_final, "Seed5", 1).ok_or("missing")?;
    assert_eq!(
        (s5.position, s5.points, s5.dq, s5.dns),
        (Some(2), 8, false, false)
    );
    let s6 = heat_row(b_final, "Seed6", 1).ok_or("missing")?;
    assert_eq!(
        (s6.position, s6.points, s6.dq, s6.dns),
        (None, 0, false, true)
    );
    // Seed3 and Seed6 both have 0 points; tie-breaker orders Seed3 ahead of Seed6 by TT rank.
    assert_eq!(names_of(b_final), vec!["Seed4", "Seed5", "Seed3", "Seed6"]);
    Ok(())
}

#[test]
fn adjust_heat_results_refreshes_bump_ups_without_duplicates_and_trims_blank_note()
-> Result<(), Box<dyn Error>> {
    let config = FinalsConfig {
        target_group_size: 4,
        heats_per_final: 1,
        ..FinalsConfig::default()
    };
    let mut bracket = setup_b_final_bracket(1)?;
    assert_eq!(
        names_of(&bracket[0]),
        vec!["Seed1", "Seed2", "Seed3", "Seed4"]
    );

    let adjustment = HeatAdjustment {
        final_index: FinalIndex::from_index(1),
        heat_number: 1,
        ordered_pilots: vec!["Seed5".to_owned(), "Seed4".to_owned(), "Seed6".to_owned()],
        dq_pilots: vec!["Seed3".to_owned()],
        dns_pilots: vec![],
        note: Some("   ".to_owned()),
    };
    adjust_heat_results(&mut bracket, &adjustment, &config)?;

    assert_eq!(
        names_of(&bracket[1]),
        vec!["Seed5", "Seed4", "Seed6", "Seed3"]
    );
    assert_eq!(
        heat_row(&bracket[1], "Seed3", 1)
            .ok_or("missing")?
            .adjustment_note,
        None
    );
    let bump_ups: Vec<&str> = bracket[0]
        .standings
        .iter()
        .filter(|s| s.origin == FinalSlotOrigin::BumpUp)
        .map(|s| s.pilot_name.as_str())
        .collect();
    assert_eq!(bump_ups, vec!["Seed4", "Seed5"]);
    assert_eq!(
        names_of(&bracket[0]),
        vec!["Seed1", "Seed2", "Seed4", "Seed5"]
    );
    Ok(())
}

#[test]
fn adjust_heat_results_rejects_invalid_target_heat_and_downstream_lock()
-> Result<(), Box<dyn Error>> {
    let config = FinalsConfig {
        target_group_size: 4,
        heats_per_final: 1,
        ..FinalsConfig::default()
    };
    let mut bracket = setup_b_final_bracket(1)?;
    let valid = base_valid_b_adjustment();

    let bad_index = HeatAdjustment {
        final_index: FinalIndex::from_index(5),
        ..valid.clone()
    };
    assert_eq!(
        adjust_heat_results(&mut bracket, &bad_index, &config),
        Err(CoreError::InvalidFinalIndex(FinalIndex::from_index(5)))
    );
    let heat_zero = HeatAdjustment {
        heat_number: 0,
        ..valid.clone()
    };
    assert_eq!(
        adjust_heat_results(&mut bracket, &heat_zero, &config),
        Err(CoreError::InvalidHeatNumber {
            heat_number: 0,
            max_completed: 1
        })
    );
    let heat_two = HeatAdjustment {
        heat_number: 2,
        ..valid.clone()
    };
    assert_eq!(
        adjust_heat_results(&mut bracket, &heat_two, &config),
        Err(CoreError::InvalidHeatNumber {
            heat_number: 2,
            max_completed: 1
        })
    );

    let a_res = run_fast_a_final(&bracket[0], &config);
    apply_heat_results_to_final(&mut bracket[0], &a_res, &config);
    assert_eq!(
        adjust_heat_results(&mut bracket, &valid, &config),
        Err(CoreError::DownstreamFinalLocked {
            target: FinalIndex::from_index(1),
            higher: FinalIndex::from_index(0),
        })
    );
    Ok(())
}

#[test]
fn adjust_heat_results_rejects_invalid_partitions() -> Result<(), Box<dyn Error>> {
    let config = FinalsConfig {
        target_group_size: 4,
        heats_per_final: 1,
        ..FinalsConfig::default()
    };
    let mut bracket = setup_b_final_bracket(1)?;
    let valid = base_valid_b_adjustment();

    let invalid_cases = [
        HeatAdjustment {
            ordered_pilots: vec![
                "Seed3".to_owned(),
                "Seed3".to_owned(),
                "Seed4".to_owned(),
                "Seed5".to_owned(),
            ],
            ..valid.clone()
        },
        HeatAdjustment {
            ordered_pilots: vec!["Seed3".to_owned(), "Seed4".to_owned(), "Seed5".to_owned()],
            dq_pilots: vec!["Seed3".to_owned()],
            dns_pilots: vec!["Seed6".to_owned()],
            ..valid.clone()
        },
        HeatAdjustment {
            ordered_pilots: vec!["Seed3".to_owned(), "Seed4".to_owned(), "Seed5".to_owned()],
            ..valid.clone()
        },
        HeatAdjustment {
            ordered_pilots: vec![
                "Seed3".to_owned(),
                "Seed4".to_owned(),
                "Seed5".to_owned(),
                "Ghost".to_owned(),
            ],
            ..valid
        },
    ];
    for case in &invalid_cases {
        assert!(matches!(
            adjust_heat_results(&mut bracket, case, &config),
            Err(CoreError::InvalidHeatAdjustment(_))
        ));
    }
    Ok(())
}
