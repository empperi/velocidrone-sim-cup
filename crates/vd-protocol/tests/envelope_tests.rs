#![allow(missing_docs, clippy::indexing_slicing)]

use std::time::Duration;

use vd_protocol::{
    CAPTURE_SCHEMA_VERSION, CaptureEvent, CaptureRecord, ProtocolError, build_record,
    parse_capture_record, validate_record_version,
};
use vd_types::time::{ElapsedMicros, UnixMicros};

#[test]
fn wire_format_matches_spec_section_3_2_lifecycle_and_text_events() {
    let start = UnixMicros::from_micros(1_796_556_000_123_456);
    let cases = [
        (
            0,
            start,
            CaptureEvent::SessionStarted {
                target_url: "ws://192.168.1.42:60003".to_owned(),
                cli_version: "0.1.0".to_owned(),
            },
            r#"{"v":1,"seq":0,"ts_unix_us":1796556000123456,"elapsed_us":0,"event":{"kind":"session_started","target_url":"ws://192.168.1.42:60003","cli_version":"0.1.0"}}"#,
        ),
        (
            1,
            UnixMicros::from_micros(1_796_556_001_200_100),
            CaptureEvent::Connected {
                remote_addr: "192.168.1.42:60003".to_owned(),
            },
            r#"{"v":1,"seq":1,"ts_unix_us":1796556001200100,"elapsed_us":1076644,"event":{"kind":"connected","remote_addr":"192.168.1.42:60003"}}"#,
        ),
        (
            2,
            UnixMicros::from_micros(1_796_556_005_410_220),
            CaptureEvent::Marker {
                note: "starting 3-lap heat with 1 spectator".to_owned(),
            },
            r#"{"v":1,"seq":2,"ts_unix_us":1796556005410220,"elapsed_us":5286764,"event":{"kind":"marker","note":"starting 3-lap heat with 1 spectator"}}"#,
        ),
        (
            3,
            UnixMicros::from_micros(1_796_556_008_900_000),
            CaptureEvent::WsText {
                raw: r#"{"racestatus":{"raceAction":"start"}}"#.to_owned(),
            },
            r#"{"v":1,"seq":3,"ts_unix_us":1796556008900000,"elapsed_us":8776544,"event":{"kind":"ws_text","raw":"{\"racestatus\":{\"raceAction\":\"start\"}}"}}"#,
        ),
    ];

    for (seq, now, event, expected_json) in cases {
        let record = build_record(seq, start, now, event);
        assert_eq!(serde_json::to_string(&record).unwrap(), expected_json);
    }
}

#[test]
fn wire_format_matches_spec_section_3_2_disconnect_binary_and_end_events() {
    let start = UnixMicros::from_micros(1_796_556_000_123_456);
    let cases = [
        (
            4,
            UnixMicros::from_micros(1_796_556_090_000_000),
            CaptureEvent::Disconnected {
                reason: "EOF / peer closed socket".to_owned(),
            },
            r#"{"v":1,"seq":4,"ts_unix_us":1796556090000000,"elapsed_us":89876544,"event":{"kind":"disconnected","reason":"EOF / peer closed socket"}}"#,
        ),
        (
            5,
            UnixMicros::from_micros(1_796_556_091_000_000),
            CaptureEvent::from_bytes(&[0x01, 0x02, 0x03]),
            r#"{"v":1,"seq":5,"ts_unix_us":1796556091000000,"elapsed_us":90876544,"event":{"kind":"ws_binary","base64":"AQID"}}"#,
        ),
        (
            6,
            UnixMicros::from_micros(1_796_556_092_000_000),
            CaptureEvent::SessionEnded { total_frames: 12 },
            r#"{"v":1,"seq":6,"ts_unix_us":1796556092000000,"elapsed_us":91876544,"event":{"kind":"session_ended","total_frames":12}}"#,
        ),
    ];

    for (seq, now, event, expected_json) in cases {
        let record = build_record(seq, start, now, event);
        assert_eq!(serde_json::to_string(&record).unwrap(), expected_json);
    }
}

#[test]
fn ws_text_preserves_verbatim_malformed_json_and_unicode_pilot_names() {
    let start = UnixMicros::from_micros(1_000_000);
    let now = start.saturating_add(Duration::from_millis(250));

    let payloads = [
        r#"{"broken": [1, 2,"#,
        r#"  { "dup": 1, "dup": 2, "float": 12.3000 }  "#,
        r#"{"pilot":"Ässä 🏁","lap":1}"#,
        "plain non-json text\twith\ncontrols",
    ];

    for (idx, raw) in payloads.iter().enumerate() {
        let record = build_record(
            u64::try_from(idx).unwrap(),
            start,
            now,
            CaptureEvent::WsText {
                raw: (*raw).to_owned(),
            },
        );
        let serialized = serde_json::to_string(&record).unwrap();
        let parsed = parse_capture_record(&serialized).unwrap();
        assert_eq!(parsed, record);
        assert_eq!(
            parsed.event,
            CaptureEvent::WsText {
                raw: (*raw).to_owned()
            }
        );
    }
}

#[test]
fn ws_binary_base64_roundtrip_and_non_binary_variants() {
    let payload = [0x00, 0x01, 0x7F, 0x80, 0xFE, 0xFF];
    let event = CaptureEvent::from_bytes(&payload);
    assert_eq!(event.decode_bytes().unwrap(), Some(payload.to_vec()));

    let marker = CaptureEvent::Marker {
        note: "note".to_owned(),
    };
    assert_eq!(marker.decode_bytes().unwrap(), None);

    let invalid = CaptureEvent::WsBinary {
        base64: "!!!not-valid-base64!!!".to_owned(),
    };
    assert!(matches!(
        invalid.decode_bytes(),
        Err(ProtocolError::Base64Decode(_))
    ));
}

#[test]
fn rejects_unsupported_schema_versions() {
    let v2_line = r#"{"v":2,"seq":0,"ts_unix_us":1000,"elapsed_us":0,"event":{"kind":"marker","note":"future"}}"#;
    let err = parse_capture_record(v2_line).unwrap_err();
    assert!(matches!(
        err,
        ProtocolError::UnsupportedSchemaVersion {
            found: 2,
            expected: CAPTURE_SCHEMA_VERSION,
        }
    ));

    let v0_record = CaptureRecord {
        v: 0,
        seq: 0,
        ts_unix_us: UnixMicros::from_micros(1_000),
        elapsed_us: ElapsedMicros::from_micros(0),
        event: CaptureEvent::Marker {
            note: "past".to_owned(),
        },
    };
    let v0_err = validate_record_version(v0_record).unwrap_err();
    assert!(matches!(
        v0_err,
        ProtocolError::UnsupportedSchemaVersion {
            found: 0,
            expected: CAPTURE_SCHEMA_VERSION,
        }
    ));
}

#[test]
fn build_record_saturates_elapsed_when_clock_moves_backward() {
    let start = UnixMicros::from_micros(5_000);
    let earlier = UnixMicros::from_micros(3_000);
    let record = build_record(
        0,
        start,
        earlier,
        CaptureEvent::Marker {
            note: "clock skew".to_owned(),
        },
    );
    assert_eq!(record.v, CAPTURE_SCHEMA_VERSION);
    assert_eq!(record.ts_unix_us, earlier);
    assert_eq!(record.elapsed_us, ElapsedMicros::from_micros(0));
}
