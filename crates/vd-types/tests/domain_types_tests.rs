#![allow(missing_docs, clippy::indexing_slicing)]

use std::collections::BTreeMap;

use vd_types::config::{CupConfig, EventConfig, FinalsConfig};
use vd_types::ids::{FinalIndex, PilotUid, RaceTimeMs};
use vd_types::state::{
    ActivePilotProgress, DirectorAlert, EventPhase, EventResult, FinalBracketNode,
    FinalPilotStanding, FinalSlotOrigin, LiveActiveHeat, LiveBracketState, LiveEventMeta,
    OverallStanding, PilotHeatResult, TimeTrialEntry, TimeTrialMetric,
};
use vd_types::telemetry::{
    PilotTelemetry, RaceAction, RaceTypeInfo, SessionInfo, VelocidroneEvent,
};
use vd_types::time::{ElapsedMicros, UnixMicros};

fn sample_time_trial_entry() -> TimeTrialEntry {
    TimeTrialEntry {
        rank: 1,
        pilot_name: "Empperi".to_owned(),
        uid: Some(PilotUid::from_raw(232_247)),
        metric: TimeTrialMetric::ThreeConsecutive {
            total_ms: RaceTimeMs::from_millis(128_717),
        },
        best_lap_ms: Some(RaceTimeMs::from_millis(41_200)),
        runs_count: 3,
        achieved_at: ElapsedMicros::from_micros(95_000_000),
    }
}

fn sample_final_node() -> FinalBracketNode {
    FinalBracketNode {
        final_index: FinalIndex::from_index(0),
        label: "A-Final".to_owned(),
        heats_total: 5,
        heats_completed: 5,
        advance_count: 0,
        standings: vec![FinalPilotStanding {
            pilot_name: "Empperi".to_owned(),
            uid: Some(PilotUid::from_raw(232_247)),
            time_trial_rank: 1,
            origin: FinalSlotOrigin::DirectSeed,
            heat_results: vec![PilotHeatResult {
                heat_number: 1,
                position: Some(1),
                points: 10,
                total_time_ms: Some(RaceTimeMs::from_millis(128_717)),
                laps_completed: 3,
                gate_reached: 57,
                finished: true,
                dns: false,
                best_lap_ms: Some(RaceTimeMs::from_millis(41_500)),
                dq: false,
                adjustment_note: None,
            }],
            total_points: 50,
            rank_in_final: 1,
            advanced: false,
        }],
        completed: true,
    }
}

#[test]
fn race_time_ms_parses_valid_seconds_strings() {
    assert_eq!(
        RaceTimeMs::parse_seconds_str("166.040"),
        Some(RaceTimeMs::from_millis(166_040))
    );
    assert_eq!(
        RaceTimeMs::parse_seconds_str("1.657"),
        Some(RaceTimeMs::from_millis(1_657))
    );
    assert_eq!(
        RaceTimeMs::parse_seconds_str("12.5"),
        Some(RaceTimeMs::from_millis(12_500))
    );
    assert_eq!(
        RaceTimeMs::parse_seconds_str("42"),
        Some(RaceTimeMs::from_millis(42_000))
    );
    assert_eq!(
        RaceTimeMs::parse_seconds_str("0.005"),
        Some(RaceTimeMs::from_millis(5))
    );
    assert_eq!(
        RaceTimeMs::parse_seconds_str("  3.1415  "),
        Some(RaceTimeMs::from_millis(3_141))
    );
}

#[test]
fn race_time_ms_rejects_invalid_seconds_strings() {
    for raw in [
        "", "   ", "abc", "1.2.3", "-1.0", "+1.0", "1.", ".5", "12.3a",
    ] {
        assert_eq!(
            RaceTimeMs::parse_seconds_str(raw),
            None,
            "expected None for {raw:?}"
        );
    }
}

#[test]
fn final_index_letters_and_display_names() {
    let a = FinalIndex::from_index(0);
    assert_eq!(a.as_u8(), 0);
    assert_eq!(a.letter(), 'A');
    assert_eq!(a.display_name(), "A-Final");

    let b = FinalIndex::from_index(1);
    assert_eq!(b.as_u8(), 1);
    assert_eq!(b.letter(), 'B');
    assert_eq!(b.display_name(), "B-Final");

    let z = FinalIndex::new(25).unwrap();
    assert_eq!(z.letter(), 'Z');
    assert_eq!(z.display_name(), "Z-Final");
    assert_eq!(FinalIndex::new(26), None);
}

#[test]
fn finals_config_defaults_match_spec() {
    let cfg = FinalsConfig::default();
    assert_eq!(cfg.target_group_size, 4);
    assert_eq!(cfg.heats_per_final, 5);
    assert_eq!(cfg.points_table, vec![10, 8, 6, 4, 2]);
    assert!(cfg.tie_break_by_time_trial_rank);
}

#[test]
fn velocidrone_event_metadata_variants_roundtrip() {
    let events = vec![
        VelocidroneEvent::Session(SessionInfo {
            player_name: "Empperi".to_owned(),
            session_name: "Cup Round 1".to_owned(),
            scenery_title: "Football Stadium".to_owned(),
            track_name: "2025 The World Games".to_owned(),
            race_length: "3".to_owned(),
            race_mode: "Single Class".to_owned(),
            quad_type: "AUTO".to_owned(),
            quad_size: "5inch".to_owned(),
        }),
        VelocidroneEvent::RaceType(RaceTypeInfo {
            race_mode: "THREE_LAP_SINGLE_CLASS".to_owned(),
            race_format: "NORMAL".to_owned(),
            race_laps: 3,
        }),
        VelocidroneEvent::RaceStatus(RaceAction::Start),
        VelocidroneEvent::RaceStatus(RaceAction::Abort),
        VelocidroneEvent::RaceStatus(RaceAction::RaceFinished),
        VelocidroneEvent::RaceStatus(RaceAction::Unknown("custom".to_owned())),
        VelocidroneEvent::Countdown { count_value: 5 },
        VelocidroneEvent::FinishGate {
            start_finish_gate: true,
        },
        VelocidroneEvent::SpectatorChange {
            pilot_name: "Empperi".to_owned(),
        },
        VelocidroneEvent::Unknown {
            raw: "{\"foo\":1}".to_owned(),
        },
    ];

    for event in events {
        let json = serde_json::to_string(&event).unwrap();
        let decoded: VelocidroneEvent = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, event);
    }
}

#[test]
fn velocidrone_race_data_event_roundtrip() {
    let mut pilots = BTreeMap::new();
    pilots.insert(
        "Empperi".to_owned(),
        PilotTelemetry {
            position: 1,
            lap: 3,
            gate: 57,
            time_ms: RaceTimeMs::from_millis(166_040),
            finished: true,
            colour: "FFA300".to_owned(),
            uid: PilotUid::from_raw(232_247),
        },
    );
    let event = VelocidroneEvent::RaceData { pilots };
    let json = serde_json::to_string(&event).unwrap();
    let decoded: VelocidroneEvent = serde_json::from_str(&json).unwrap();
    assert_eq!(decoded, event);
}

#[test]
fn event_result_json_roundtrip() {
    let result = EventResult {
        schema_version: 1,
        event: EventConfig {
            event_id: "2027-winter-r1".to_owned(),
            title: "Opening Round".to_owned(),
            track_name: "2025 The World Games".to_owned(),
            finals: FinalsConfig::default(),
        },
        completed_at: UnixMicros::from_micros(1_796_556_000_000_000),
        time_trials: vec![sample_time_trial_entry()],
        finals: vec![sample_final_node()],
        overall_standings: vec![OverallStanding {
            overall_rank: 1,
            pilot_name: "Empperi".to_owned(),
            uid: Some(PilotUid::from_raw(232_247)),
            time_trial_rank: 1,
            final_reached: FinalIndex::from_index(0),
            final_points: 50,
            best_race_lap_ms: Some(RaceTimeMs::from_millis(41_500)),
        }],
    };

    let json = serde_json::to_string(&result).unwrap();
    assert!(json.contains("\"schemaVersion\":1"));
    assert!(json.contains("\"threeConsecutive\""));
    assert!(json.contains("\"totalMs\":128717"));
    let decoded: EventResult = serde_json::from_str(&json).unwrap();
    assert_eq!(decoded, result);
}

#[test]
fn live_models_json_roundtrip() {
    let meta = LiveEventMeta {
        event_id: "2027-winter-r1".to_owned(),
        title: "Opening Round".to_owned(),
        track_name: "2025 The World Games".to_owned(),
        phase: EventPhase::FinalsRunning,
        active: true,
        updated_at: UnixMicros::from_micros(1_796_556_000_000_000),
    };
    let bracket = LiveBracketState {
        time_trials: vec![sample_time_trial_entry()],
        finals: vec![sample_final_node()],
        updated_at: UnixMicros::from_micros(1_796_556_000_000_000),
    };
    let active_heat = LiveActiveHeat {
        final_index: Some(FinalIndex::from_index(0)),
        heat_number: 1,
        phase: EventPhase::FinalsRunning,
        countdown: Some(0),
        race_active: true,
        pilots: vec![ActivePilotProgress {
            pilot_name: "Empperi".to_owned(),
            uid: Some(PilotUid::from_raw(232_247)),
            position: 1,
            lap: 2,
            gate: 18,
            time_ms: RaceTimeMs::from_millis(55_123),
            finished: false,
            colour: "FFA300".to_owned(),
        }],
        updated_at: UnixMicros::from_micros(1_796_556_000_000_000),
    };

    assert_eq!(
        serde_json::from_str::<LiveEventMeta>(&serde_json::to_string(&meta).unwrap()).unwrap(),
        meta
    );
    assert_eq!(
        serde_json::from_str::<LiveBracketState>(&serde_json::to_string(&bracket).unwrap())
            .unwrap(),
        bracket
    );
    assert_eq!(
        serde_json::from_str::<LiveActiveHeat>(&serde_json::to_string(&active_heat).unwrap())
            .unwrap(),
        active_heat
    );
}

#[test]
fn alert_and_cup_config_json_roundtrip() {
    let alert = DirectorAlert::HighFrameRateSuspectedImu { measured_hz: 120.5 };
    let alert_json = serde_json::to_string(&alert).unwrap();
    assert!(alert_json.contains("\"highFrameRateSuspectedImu\""));
    assert!(alert_json.contains("\"measuredHz\":120.5"));
    assert_eq!(
        serde_json::from_str::<DirectorAlert>(&alert_json).unwrap(),
        alert
    );

    let cup = CupConfig {
        cup_id: "2027-winter".to_owned(),
        title: "2027 Winter Cup".to_owned(),
        points_by_overall_rank: vec![25, 20, 16],
        participation_points: 1,
        drop_worst_n_races: 1,
        time_trial_first_bonus: 1,
        pilot_aliases: BTreeMap::new(),
    };
    let cup_json = serde_json::to_string(&cup).unwrap();
    assert_eq!(serde_json::from_str::<CupConfig>(&cup_json).unwrap(), cup);
}

#[test]
fn uncommitted_heat_and_sink_error_alerts_roundtrip() {
    let pending = DirectorAlert::UncommittedHeatPending { heat_number: 2 };
    let pending_json = serde_json::to_string(&pending).unwrap();
    assert!(pending_json.contains("\"uncommittedHeatPending\""));
    assert!(pending_json.contains("\"heatNumber\":2"));
    assert_eq!(
        serde_json::from_str::<DirectorAlert>(&pending_json).unwrap(),
        pending
    );

    let sink_err = DirectorAlert::SinkError {
        sink: "firebase".to_owned(),
        message: "timeout".to_owned(),
    };
    let sink_json = serde_json::to_string(&sink_err).unwrap();
    assert!(sink_json.contains("\"sinkError\""));
    assert!(sink_json.contains("\"sink\":\"firebase\""));
    assert!(sink_json.contains("\"message\":\"timeout\""));
    assert_eq!(
        serde_json::from_str::<DirectorAlert>(&sink_json).unwrap(),
        sink_err
    );
}

#[test]
fn legacy_heat_result_and_overall_standing_default_best_lap_to_none() {
    let legacy_heat = r#"{
        "heatNumber": 1,
        "position": 1,
        "points": 10,
        "totalTimeMs": 55000,
        "lapsCompleted": 3,
        "gateReached": 18,
        "finished": true,
        "dns": false
    }"#;
    let decoded_heat: PilotHeatResult = serde_json::from_str(legacy_heat).unwrap();
    assert_eq!(decoded_heat.best_lap_ms, None);

    let legacy_overall = r#"{
        "overallRank": 1,
        "pilotName": "Empperi",
        "uid": 232247,
        "timeTrialRank": 1,
        "finalReached": 0,
        "finalPoints": 20
    }"#;
    let decoded_overall: OverallStanding = serde_json::from_str(legacy_overall).unwrap();
    assert_eq!(decoded_overall.best_race_lap_ms, None);
}

#[test]
fn legacy_heat_result_and_cup_config_default_override_and_alias_fields() {
    let legacy_heat = r#"{
        "heatNumber": 2,
        "position": 1,
        "points": 10,
        "totalTimeMs": 55000,
        "lapsCompleted": 3,
        "gateReached": 18,
        "finished": true,
        "dns": false
    }"#;
    let decoded_heat: PilotHeatResult = serde_json::from_str(legacy_heat).unwrap();
    assert!(!decoded_heat.dq);
    assert_eq!(decoded_heat.adjustment_note, None);

    let heat_json = serde_json::to_string(&decoded_heat).unwrap();
    assert!(!heat_json.contains("adjustmentNote"));

    let legacy_cup = r#"{
        "cupId": "2027-winter",
        "title": "2027 Winter Cup",
        "pointsByOverallRank": [25, 20, 16],
        "participationPoints": 2,
        "dropWorstNRaces": 1,
        "timeTrialFirstBonus": 1
    }"#;
    let decoded_cup: CupConfig = serde_json::from_str(legacy_cup).unwrap();
    assert_eq!(decoded_cup.pilot_aliases, BTreeMap::new());

    let cup_json = serde_json::to_string(&decoded_cup).unwrap();
    assert!(!cup_json.contains("pilotAliases"));
}
