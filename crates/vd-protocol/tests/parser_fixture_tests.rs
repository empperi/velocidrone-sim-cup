#![allow(missing_docs, clippy::indexing_slicing)]

use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::path::Path;

use vd_protocol::{
    CaptureEvent, CaptureReadItem, CaptureReader, parse_capture_event, parse_velocidrone_json,
};
use vd_types::{
    PilotTelemetry, PilotUid, RaceAction, RaceTimeMs, RaceTypeInfo, SessionInfo, VelocidroneEvent,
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

#[derive(Default)]
struct ReplaySummary {
    sessions: Vec<SessionInfo>,
    race_types: Vec<RaceTypeInfo>,
    race_statuses: Vec<RaceAction>,
    countdowns: Vec<u32>,
    finish_gates: Vec<bool>,
    spectators: Vec<String>,
    race_data: Vec<BTreeMap<String, PilotTelemetry>>,
    unknowns: Vec<String>,
}

fn push_event(summary: &mut ReplaySummary, event: VelocidroneEvent) {
    match event {
        VelocidroneEvent::Session(info) => summary.sessions.push(info),
        VelocidroneEvent::RaceType(info) => summary.race_types.push(info),
        VelocidroneEvent::RaceStatus(action) => summary.race_statuses.push(action),
        VelocidroneEvent::Countdown { count_value } => summary.countdowns.push(count_value),
        VelocidroneEvent::FinishGate { start_finish_gate } => {
            summary.finish_gates.push(start_finish_gate);
        }
        VelocidroneEvent::SpectatorChange { pilot_name } => summary.spectators.push(pilot_name),
        VelocidroneEvent::RaceData { pilots } => summary.race_data.push(pilots),
        VelocidroneEvent::Unknown { raw } => summary.unknowns.push(raw),
    }
}

fn replay_fixture(path: &str) -> Result<ReplaySummary, Box<dyn Error>> {
    let reader = CaptureReader::open_file(Path::new(path))?;
    let mut summary = ReplaySummary::default();
    for item in reader {
        let CaptureReadItem::Record(record) = item? else {
            return Err("unexpected truncated trailing line in fixture".into());
        };
        if let Some(parsed) = parse_capture_event(&record.event) {
            push_event(&mut summary, parsed);
        }
    }
    Ok(summary)
}

#[test]
fn parses_session_and_decodes_plus_in_track_name() {
    let raw = r#"{
        "session": {
            "RaceMode": "Single Class",
            "playerName": "Empperi",
            "quadSize": "5inch",
            "quadType": "AUTO",
            "raceLength": "3",
            "sceneryTitle": "Football Stadium",
            "sessionName": "blabla",
            "trackName": "2025+The+World+Games"
        }
    }"#;

    let expected = VelocidroneEvent::Session(SessionInfo {
        player_name: "Empperi".into(),
        session_name: "blabla".into(),
        scenery_title: "Football Stadium".into(),
        track_name: "2025 The World Games".into(),
        race_length: "3".into(),
        race_mode: "Single Class".into(),
        quad_type: "AUTO".into(),
        quad_size: "5inch".into(),
    });
    assert_eq!(parse_velocidrone_json(raw), expected);
}

#[test]
fn parses_racetype_countdown_finish_gate_and_spectator() {
    let rt_str = r#"{"racetype":{"raceFormat":"NORMAL","raceLaps":"3","raceMode":"THREE_LAP_SINGLE_CLASS"}}"#;
    let rt_int = r#"{"racetype":{"raceFormat":"NORMAL","raceLaps":5,"raceMode":"FIVE_LAP"}}"#;
    assert_eq!(
        parse_velocidrone_json(rt_str),
        VelocidroneEvent::RaceType(RaceTypeInfo {
            race_mode: "THREE_LAP_SINGLE_CLASS".into(),
            race_format: "NORMAL".into(),
            race_laps: 3,
        })
    );
    assert_eq!(
        parse_velocidrone_json(rt_int),
        VelocidroneEvent::RaceType(RaceTypeInfo {
            race_mode: "FIVE_LAP".into(),
            race_format: "NORMAL".into(),
            race_laps: 5,
        })
    );

    assert_eq!(
        parse_velocidrone_json(r#"{"countdown":{"countValue":"4"}}"#),
        VelocidroneEvent::Countdown { count_value: 4 }
    );
    assert_eq!(
        parse_velocidrone_json(r#"{"countdown":{"countValue":0}}"#),
        VelocidroneEvent::Countdown { count_value: 0 }
    );
    assert_eq!(
        parse_velocidrone_json(r#"{"FinishGate":{"StartFinishGate":"True"}}"#),
        VelocidroneEvent::FinishGate {
            start_finish_gate: true
        }
    );
    assert_eq!(
        parse_velocidrone_json(r#"{"FinishGate":{"StartFinishGate":"false"}}"#),
        VelocidroneEvent::FinishGate {
            start_finish_gate: false
        }
    );
    assert_eq!(
        parse_velocidrone_json(r#"{"FinishGate":{"StartFinishGate":true}}"#),
        VelocidroneEvent::FinishGate {
            start_finish_gate: true
        }
    );
    assert_eq!(
        parse_velocidrone_json(r#"{"spectatorChange":"Empperi"}"#),
        VelocidroneEvent::SpectatorChange {
            pilot_name: "Empperi".into()
        }
    );
}

#[test]
fn parses_racestatus_variants() {
    assert_eq!(
        parse_velocidrone_json(r#"{"racestatus":{"raceAction":"start"}}"#),
        VelocidroneEvent::RaceStatus(RaceAction::Start)
    );
    assert_eq!(
        parse_velocidrone_json(r#"{"racestatus":{"raceAction":"abort"}}"#),
        VelocidroneEvent::RaceStatus(RaceAction::Abort)
    );
    assert_eq!(
        parse_velocidrone_json(r#"{"racestatus":{"raceAction":"race finished"}}"#),
        VelocidroneEvent::RaceStatus(RaceAction::RaceFinished)
    );
    assert_eq!(
        parse_velocidrone_json(r#"{"racestatus":{"raceAction":"paused"}}"#),
        VelocidroneEvent::RaceStatus(RaceAction::Unknown("paused".into()))
    );
}

fn make_pilot(
    position: u32,
    lap: u32,
    gate: u32,
    time_ms: u64,
    finished: bool,
    colour: &str,
    uid: u64,
) -> PilotTelemetry {
    PilotTelemetry {
        position,
        lap,
        gate,
        time_ms: RaceTimeMs::from_millis(time_ms),
        finished,
        colour: colour.into(),
        uid: PilotUid::from_raw(uid),
    }
}

#[test]
fn parses_racedata_with_multiple_pilots() {
    let raw = r#"{
        "racedata": {
            "Empperi": {
                "colour": "FFA300",
                "finished": "True",
                "gate": "57",
                "lap": "3",
                "position": "1",
                "time": "166.040",
                "uid": 232247
            },
            "2Stroke": {
                "colour": "FF0000",
                "finished": "False",
                "gate": 1,
                "lap": 0,
                "position": 2,
                "time": "1.264",
                "uid": "407219"
            }
        }
    }"#;

    let mut expected_pilots = BTreeMap::new();
    expected_pilots.insert(
        "Empperi".into(),
        make_pilot(1, 3, 57, 166_040, true, "FFA300", 232_247),
    );
    expected_pilots.insert(
        "2Stroke".into(),
        make_pilot(2, 0, 1, 1_264, false, "FF0000", 407_219),
    );

    assert_eq!(
        parse_velocidrone_json(raw),
        VelocidroneEvent::RaceData {
            pilots: expected_pilots
        }
    );
}

#[test]
fn returns_unknown_for_malformed_or_unrecognized_payloads() {
    let cases = [
        "not json at all {",
        "[1, 2, 3]",
        "{}",
        r#"{"unrecognized":{"foo":"bar"}}"#,
        r#"{"session":{}}"#,
        r#"{"countdown":{"countValue":"not_a_number"}}"#,
        r#"{"FinishGate":{"StartFinishGate":"maybe"}}"#,
        r#"{"racedata":{"Empperi":{"position":"1","lap":"1","gate":"1","time":"bad","finished":"False","colour":"FFA300","uid":1}}}"#,
    ];

    for raw in cases {
        assert_eq!(
            parse_velocidrone_json(raw),
            VelocidroneEvent::Unknown { raw: raw.into() }
        );
    }
}

#[test]
fn parses_racedata_retaining_valid_pilots_when_another_pilot_is_malformed() {
    let raw = r#"{
        "racedata": {
            "Empperi": {
                "colour": "FFA300",
                "finished": "True",
                "gate": "57",
                "lap": "3",
                "position": "1",
                "time": "166.040",
                "uid": 232247
            },
            "BrokenPilot": {
                "colour": "FF0000",
                "finished": "False",
                "gate": 1,
                "lap": 0,
                "position": 2,
                "time": "bad_time",
                "uid": 407219
            }
        }
    }"#;

    let mut expected = BTreeMap::new();
    expected.insert(
        "Empperi".into(),
        make_pilot(1, 3, 57, 166_040, true, "FFA300", 232_247),
    );
    assert_eq!(
        parse_velocidrone_json(raw),
        VelocidroneEvent::RaceData { pilots: expected }
    );

    let all_malformed = r#"{
        "racedata": {
            "BrokenA": {"time": "bad"},
            "BrokenB": {"position": "nope"}
        }
    }"#;
    assert_eq!(
        parse_velocidrone_json(all_malformed),
        VelocidroneEvent::Unknown {
            raw: all_malformed.into()
        }
    );

    assert_eq!(
        parse_velocidrone_json(r#"{"racedata":{}}"#),
        VelocidroneEvent::RaceData {
            pilots: BTreeMap::new()
        }
    );
}

#[test]
fn parse_capture_event_handles_lifecycle_text_and_binary() {
    let lifecycle = [
        CaptureEvent::SessionStarted {
            target_url: "ws://127.0.0.1:60003/velocidrone".into(),
            cli_version: "0.1.0".into(),
        },
        CaptureEvent::Connected {
            remote_addr: "127.0.0.1:60003".into(),
        },
        CaptureEvent::Marker {
            note: "heat 1".into(),
        },
        CaptureEvent::Disconnected {
            reason: "eof".into(),
        },
        CaptureEvent::SessionEnded { total_frames: 4 },
    ];
    for event in lifecycle {
        assert_eq!(parse_capture_event(&event), None);
    }

    let text_event = CaptureEvent::WsText {
        raw: r#"{"spectatorChange":"Empperi"}"#.into(),
    };
    assert_eq!(
        parse_capture_event(&text_event),
        Some(VelocidroneEvent::SpectatorChange {
            pilot_name: "Empperi".into()
        })
    );

    let bin_event = CaptureEvent::from_bytes(br#"{"racestatus":{"raceAction":"start"}}"#);
    assert_eq!(
        parse_capture_event(&bin_event),
        Some(VelocidroneEvent::RaceStatus(RaceAction::Start))
    );

    let non_utf8 = CaptureEvent::from_bytes(&[0xff, 0xfe, 0x00]);
    assert!(matches!(
        parse_capture_event(&non_utf8),
        Some(VelocidroneEvent::Unknown { .. })
    ));
}

#[test]
fn replays_solo_race_manager_abort_fixture() -> Result<(), Box<dyn Error>> {
    let summary = replay_fixture(SOLO_ABORT_FIXTURE)?;
    assert!(
        summary.unknowns.is_empty(),
        "unexpected unknown events: {:?}",
        summary.unknowns
    );
    assert_eq!(
        summary.race_statuses,
        vec![
            RaceAction::Start,
            RaceAction::Abort,
            RaceAction::RaceFinished
        ]
    );
    assert_eq!(summary.countdowns, vec![3, 2, 1, 0]);
    assert_eq!(summary.finish_gates, vec![true]);
    assert_eq!(summary.race_data.len(), 106);
    Ok(())
}

#[test]
fn replays_multiplayer_non_host_3pilots_fixture() -> Result<(), Box<dyn Error>> {
    let summary = replay_fixture(MULTIPLAYER_NON_HOST_FIXTURE)?;
    assert!(
        summary.unknowns.is_empty(),
        "unexpected unknown events: {:?}",
        summary.unknowns
    );
    assert_eq!(summary.spectators.len(), 12);
    assert_eq!(summary.race_data.len(), 169);

    let pilots: BTreeSet<String> = summary
        .race_data
        .iter()
        .flat_map(|snapshot| snapshot.keys().cloned())
        .collect();
    let expected: BTreeSet<String> = ["2Stroke", "Empperi", "MRzepa83"]
        .into_iter()
        .map(str::to_owned)
        .collect();
    assert_eq!(pilots, expected);

    let has_holeshot = summary
        .race_data
        .iter()
        .flat_map(BTreeMap::values)
        .any(|telemetry| telemetry.lap == 0);
    assert!(has_holeshot);
    Ok(())
}

fn assert_host_race_statuses_and_finishes(summary: &ReplaySummary) {
    assert_eq!(summary.race_statuses.len(), 7);
    let count_action = |target: RaceAction| {
        summary
            .race_statuses
            .iter()
            .filter(|action| **action == target)
            .count()
    };
    assert_eq!(
        (
            count_action(RaceAction::Start),
            count_action(RaceAction::Abort),
            count_action(RaceAction::RaceFinished)
        ),
        (3, 1, 3)
    );

    let finish_times: Vec<RaceTimeMs> = summary
        .race_data
        .iter()
        .flat_map(BTreeMap::values)
        .filter(|telemetry| telemetry.finished && telemetry.lap == 3 && telemetry.gate == 57)
        .map(|telemetry| telemetry.time_ms)
        .collect();
    assert!(finish_times.contains(&RaceTimeMs::from_millis(166_040)));
    assert!(finish_times.contains(&RaceTimeMs::from_millis(128_717)));
}

#[test]
fn replays_multiplayer_host_2finishes_1abort_fixture() -> Result<(), Box<dyn Error>> {
    let summary = replay_fixture(MULTIPLAYER_HOST_FIXTURE)?;
    assert!(
        summary.unknowns.is_empty(),
        "unexpected unknown events: {:?}",
        summary.unknowns
    );
    assert_eq!(summary.sessions.len(), 2);
    assert!(
        summary
            .sessions
            .iter()
            .all(|session| session.track_name == "2025 The World Games")
    );
    assert_eq!(summary.race_types.len(), 3);
    assert_eq!(summary.finish_gates.len(), 3);
    assert_eq!(summary.countdowns.len(), 18);
    assert_eq!(summary.spectators.len(), 10);
    assert_eq!(summary.race_data.len(), 336);
    assert_host_race_statuses_and_finishes(&summary);
    Ok(())
}
