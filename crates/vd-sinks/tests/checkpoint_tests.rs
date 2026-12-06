#![allow(missing_docs, clippy::indexing_slicing)]

use serde::{Deserialize, Serialize};
use tempfile::tempdir;
use vd_sinks::{SinkError, load_json_checkpoint, write_event_result, write_json_atomic};
use vd_types::{
    EventConfig, EventResult, FinalBracketNode, FinalIndex, FinalPilotStanding, FinalSlotOrigin,
    FinalsConfig, OverallStanding, PilotHeatResult, PilotUid, RaceTimeMs, TimeTrialEntry,
    TimeTrialMetric, UnixMicros,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct SampleCheckpoint {
    round: u32,
    label: String,
    active: bool,
}

fn sample_final_node() -> FinalBracketNode {
    FinalBracketNode {
        final_index: FinalIndex::from_index(0),
        label: "A-Final".to_owned(),
        heats_total: 5,
        heats_completed: 5,
        advance_count: 0,
        standings: vec![FinalPilotStanding {
            pilot_name: "Alpha".to_owned(),
            uid: Some(PilotUid::from_raw(42)),
            time_trial_rank: 1,
            origin: FinalSlotOrigin::DirectSeed,
            heat_results: vec![PilotHeatResult {
                heat_number: 1,
                position: Some(1),
                points: 10,
                total_time_ms: Some(RaceTimeMs::from_millis(46_000)),
                laps_completed: 3,
                gate_reached: 12,
                finished: true,
                dns: false,
            }],
            total_points: 10,
            rank_in_final: 1,
            advanced: false,
        }],
        completed: true,
    }
}

fn sample_event_result() -> EventResult {
    EventResult {
        schema_version: 1,
        event: EventConfig {
            event_id: "01-opening-round".to_owned(),
            title: "Opening Round".to_owned(),
            track_name: "Football Stadium".to_owned(),
            finals: FinalsConfig::default(),
        },
        completed_at: UnixMicros::from_micros(1_700_000_000_000_000),
        time_trials: vec![TimeTrialEntry {
            rank: 1,
            pilot_name: "Alpha".to_owned(),
            uid: Some(PilotUid::from_raw(42)),
            metric: TimeTrialMetric::ThreeConsecutive {
                total_ms: RaceTimeMs::from_millis(45_123),
            },
            best_lap_ms: Some(RaceTimeMs::from_millis(14_800)),
            runs_count: 3,
            achieved_at: vd_types::ElapsedMicros::from_micros(12_000_000),
        }],
        finals: vec![sample_final_node()],
        overall_standings: vec![OverallStanding {
            overall_rank: 1,
            pilot_name: "Alpha".to_owned(),
            uid: Some(PilotUid::from_raw(42)),
            time_trial_rank: 1,
            final_reached: FinalIndex::from_index(0),
            final_points: 10,
        }],
    }
}

#[test]
fn write_json_atomic_creates_parent_dirs_and_round_trips() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("nested/state/checkpoint.json");
    let expected = SampleCheckpoint {
        round: 3,
        label: "finals".to_owned(),
        active: true,
    };

    write_json_atomic(&path, &expected).unwrap();
    let loaded: SampleCheckpoint = load_json_checkpoint(&path).unwrap();

    assert_eq!(loaded, expected);
    assert!(!path.with_extension("json.tmp").exists());
}

#[test]
fn write_json_atomic_overwrites_existing_file_cleanly() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("checkpoint.json");

    let first = SampleCheckpoint {
        round: 1,
        label: "qualifying".to_owned(),
        active: true,
    };
    let second = SampleCheckpoint {
        round: 2,
        label: "completed".to_owned(),
        active: false,
    };

    write_json_atomic(&path, &first).unwrap();
    write_json_atomic(&path, &second).unwrap();

    let loaded: SampleCheckpoint = load_json_checkpoint(&path).unwrap();
    assert_eq!(loaded, second);

    let entries: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    assert_eq!(entries.len(), 1);
}

#[test]
fn load_json_checkpoint_reports_missing_and_invalid_json() {
    let dir = tempdir().unwrap();
    let missing_path = dir.path().join("does_not_exist.json");
    let missing_err = load_json_checkpoint::<SampleCheckpoint>(&missing_path).unwrap_err();
    assert!(matches!(missing_err, SinkError::Io(_)));

    let corrupt_path = dir.path().join("corrupt.json");
    std::fs::write(&corrupt_path, "{not valid json").unwrap();
    let json_err = load_json_checkpoint::<SampleCheckpoint>(&corrupt_path).unwrap_err();
    assert!(matches!(json_err, SinkError::Json(_)));
}

#[test]
fn write_event_result_writes_pretty_json_atomically() {
    let dir = tempdir().unwrap();
    let path = dir
        .path()
        .join("cups/2027-winter/races/01-opening-round.json");
    let result = sample_event_result();

    write_event_result(&path, &result).unwrap();

    let raw = std::fs::read_to_string(&path).unwrap();
    assert!(raw.contains('\n'));
    assert!(raw.contains("  \"schemaVersion\": 1"));

    let loaded: EventResult = load_json_checkpoint(&path).unwrap();
    assert_eq!(loaded, result);
}
