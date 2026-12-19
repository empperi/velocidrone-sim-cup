#![allow(missing_docs, clippy::indexing_slicing)]

use std::io::Cursor;

use serde_json::{Value, json};
use tempfile::tempdir;
use vd_protocol::{
    CAPTURE_SCHEMA_VERSION, CaptureEvent, CaptureReadItem, CaptureReader, CaptureRecord,
    InspectionAccumulator, finalize_inspection, fingerprint_json_shape, fold_record_into_stats,
    format_elapsed_mm_ss_mmm, inspect_capture_file, inspect_capture_reader, render_markdown_report,
};
use vd_types::time::{ElapsedMicros, UnixMicros};

const START_US: u64 = 1_700_000_000_000_000;

#[test]
fn fingerprint_json_shape_handles_primitives_and_empty_collections() {
    let cases: &[(Value, &str)] = &[
        (json!(null), "null"),
        (json!(true), "bool"),
        (json!(42), "int"),
        (json!(-7), "int"),
        (json!(u64::MAX), "int"),
        (json!(1.5), "float"),
        (json!(0.0), "float"),
        (json!("hello"), "string"),
        (json!([]), "[]"),
        (json!({}), "{}"),
    ];
    for (value, expected) in cases {
        assert_eq!(fingerprint_json_shape(value), *expected);
    }
}

#[test]
fn fingerprint_json_shape_is_key_order_invariant_and_deduplicates_arrays() {
    let a = json!({"b": 1, "a": "x"});
    let b = json!({"a": "y", "b": 2});
    assert_eq!(fingerprint_json_shape(&a), "{a: string, b: int}");
    assert_eq!(fingerprint_json_shape(&a), fingerprint_json_shape(&b));

    assert_eq!(fingerprint_json_shape(&json!([1, 2, 3])), "[int]");
    assert_eq!(
        fingerprint_json_shape(&json!([1, "a", 2])),
        "[int | string]"
    );

    let nested = json!({
        "meta": {"z": true, "a": null},
        "items": [{"v": 1.5}, {"v": 2}, {"v": 3}]
    });
    assert_eq!(
        fingerprint_json_shape(&nested),
        "{items: [{v: float} | {v: int}], meta: {a: null, z: bool}}"
    );
}

fn make_record(seq: u64, elapsed_ms: u64, event: CaptureEvent) -> CaptureRecord {
    let micros = elapsed_ms * 1_000;
    CaptureRecord {
        v: CAPTURE_SCHEMA_VERSION,
        seq,
        ts_unix_us: UnixMicros::from_micros(START_US + micros),
        elapsed_us: ElapsedMicros::from_micros(micros),
        event,
    }
}

fn txt(seq: u64, ms: u64, raw: &str) -> CaptureRecord {
    make_record(seq, ms, CaptureEvent::WsText { raw: raw.into() })
}

fn mrk(seq: u64, ms: u64, note: &str) -> CaptureRecord {
    make_record(seq, ms, CaptureEvent::Marker { note: note.into() })
}

fn fixture_records() -> Vec<CaptureRecord> {
    vec![
        make_record(
            0,
            0,
            CaptureEvent::SessionStarted {
                target_url: "ws://192.168.1.50:60003".into(),
                cli_version: "0.1.0".into(),
            },
        ),
        make_record(
            1,
            100,
            CaptureEvent::Connected {
                remote_addr: "192.168.1.50:60003".into(),
            },
        ),
        mrk(2, 500, "heat 1 start"),
        txt(3, 1_000, r#"{"raceAction":"start","seq":1}"#),
        txt(4, 1_200, r#"{"seq":2,"raceAction":"gate"}"#),
        txt(5, 1_400, r#"{"raceAction":"lap","seq":3}"#),
        txt(6, 1_600, "not valid json {"),
        make_record(
            7,
            1_800,
            CaptureEvent::from_bytes(&[0xDE, 0xAD, 0xBE, 0xEF]),
        ),
        txt(8, 2_500, r#"{"pilot":"Ässä","time":12.34}"#),
        mrk(9, 65_250, "race finished"),
        make_record(
            10,
            65_500,
            CaptureEvent::Disconnected {
                reason: "peer closed".into(),
            },
        ),
        make_record(11, 66_000, CaptureEvent::SessionEnded { total_frames: 6 }),
    ]
}

fn build_multi_shape_fixture_jsonl() -> Result<String, serde_json::Error> {
    let mut lines: Vec<String> = fixture_records()
        .iter()
        .map(serde_json::to_string)
        .collect::<Result<_, _>>()?;
    lines.push(
        r#"{"v":1,"seq":12,"ts_unix_us":1700000067000000,"elapsed_us":67000000,"event":{"kind":"ws_text""#
            .to_owned(),
    );
    Ok(lines.join("\n"))
}

fn assert_session_metadata(report: &vd_protocol::InspectionReport) {
    assert_eq!(
        report.target_url.as_deref(),
        Some("ws://192.168.1.50:60003")
    );
    assert_eq!(report.cli_version.as_deref(), Some("0.1.0"));
    assert_eq!(
        report.session_start,
        Some(UnixMicros::from_micros(START_US))
    );
    assert_eq!(
        report.session_start_utc.as_deref(),
        Some("2023-11-14T22:13:20Z")
    );
    assert_eq!(report.duration, ElapsedMicros::from_micros(66_000_000));
}

fn assert_frame_stats(report: &vd_protocol::InspectionReport) {
    assert_eq!((report.connect_count, report.disconnect_count), (1, 1));
    assert_eq!(
        (
            report.total_text_frames,
            report.valid_json_frames,
            report.non_json_frames,
            report.binary_frames
        ),
        (5, 4, 1, 1)
    );
    assert!((report.avg_frame_rate_hz - (6.0 / 66.0)).abs() < 1e-9);
    assert_eq!(report.peak_1s_frame_rate, 5);
    assert_eq!(report.truncated_trailing_line, Some(13));
}

fn assert_markers(report: &vd_protocol::InspectionReport) {
    assert_eq!(report.markers.len(), 2);
    assert_eq!(report.markers[0].timestamp_formatted, "+00:00.500");
    assert_eq!(report.markers[1].timestamp_formatted, "+01:05.250");
}

fn assert_shapes(report: &vd_protocol::InspectionReport) {
    assert_eq!(report.shapes.len(), 2);
    assert_eq!(report.shapes[0].shape, "{raceAction: string, seq: int}");
    assert_eq!(report.shapes[0].count, 3);
    assert!(report.shapes[0].sample_pretty.contains("\"start\""));
    assert_eq!(report.shapes[1].shape, "{pilot: string, time: float}");
    assert_eq!(report.shapes[1].count, 1);
    assert!(report.shapes[1].sample_pretty.contains("Ässä"));
}

#[test]
fn inspect_multi_shape_fixture_computes_exact_stats() {
    let fixture = build_multi_shape_fixture_jsonl().expect("fixture serializes");
    let reader = CaptureReader::new(Cursor::new(fixture.as_bytes()));
    let report = inspect_capture_reader(reader).expect("inspection should succeed");
    assert_session_metadata(&report);
    assert_frame_stats(&report);
    assert_markers(&report);
    assert_shapes(&report);
}

#[test]
fn render_markdown_report_includes_overview_markers_and_shapes() {
    let fixture = build_multi_shape_fixture_jsonl().expect("fixture serializes");
    let report = inspect_capture_reader(CaptureReader::new(Cursor::new(fixture.as_bytes())))
        .expect("inspection should succeed");

    let md = render_markdown_report(&report);
    let expected_snippets = [
        "# Velocidrone Protocol Inspection Report",
        "## Session Overview",
        "2023-11-14T22:13:20Z",
        "ws://192.168.1.50:60003",
        "5 total (4 valid JSON, 1 non-JSON)",
        "line 13",
        "## Operator Markers",
        "+00:00.500",
        "heat 1 start",
        "+01:05.250",
        "race finished",
        "## JSON Message Shapes",
        "{raceAction: string, seq: int}",
        "```json",
    ];
    for snippet in expected_snippets {
        assert!(md.contains(snippet), "missing expected snippet: {snippet}");
    }
}

#[test]
fn inspect_capture_file_reads_from_disk_and_handles_empty_session() {
    let dir = tempdir().expect("tempdir creates");
    let path = dir.path().join("empty.jsonl");
    std::fs::write(&path, "").expect("write empty file");

    let report = inspect_capture_file(&path).expect("empty file inspects cleanly");
    assert_eq!(report.duration, ElapsedMicros::from_micros(0));
    assert!(report.avg_frame_rate_hz.abs() < f64::EPSILON);
    assert_eq!(report.peak_1s_frame_rate, 0);
    assert_eq!(report.markers, Vec::new());
    assert_eq!(report.shapes, Vec::new());

    let md = render_markdown_report(&report);
    assert!(md.contains("_None recorded._"));
}

#[test]
fn shape_tie_breaking_and_elapsed_formatting_are_deterministic() {
    assert_eq!(
        format_elapsed_mm_ss_mmm(ElapsedMicros::from_micros(0)),
        "+00:00.000"
    );
    assert_eq!(
        format_elapsed_mm_ss_mmm(ElapsedMicros::from_micros(3_661_007_000)),
        "+61:01.007"
    );

    let items = [
        CaptureReadItem::Record(make_record(
            0,
            100,
            CaptureEvent::WsText {
                raw: r#"{"z":1}"#.to_owned(),
            },
        )),
        CaptureReadItem::Record(make_record(
            1,
            200,
            CaptureEvent::WsText {
                raw: r#"{"a":1}"#.to_owned(),
            },
        )),
    ];

    let acc = items
        .into_iter()
        .fold(InspectionAccumulator::default(), fold_record_into_stats);
    let report = finalize_inspection(acc);
    assert_eq!(report.shapes.len(), 2);
    assert_eq!(report.shapes[0].shape, "{a: int}");
    assert_eq!(report.shapes[1].shape, "{z: int}");
}

#[test]
fn inspect_decodes_utf8_json_inside_ws_binary_frames() {
    let items = [
        CaptureReadItem::Record(make_record(
            0,
            100,
            CaptureEvent::from_bytes(br#"{"racestatus":{"raceAction":"start"}}"#),
        )),
        CaptureReadItem::Record(make_record(
            1,
            200,
            CaptureEvent::from_bytes(&[0xFF, 0xFE, 0x00]),
        )),
    ];

    let acc = items
        .into_iter()
        .fold(InspectionAccumulator::default(), fold_record_into_stats);
    let report = finalize_inspection(acc);
    assert_eq!(report.binary_frames, 2);
    assert_eq!(report.valid_json_frames, 1);
    assert_eq!(report.non_json_frames, 0);
    assert_eq!(report.shapes.len(), 1);
    assert_eq!(report.shapes[0].shape, "{racestatus: {raceAction: string}}");
    assert_eq!(report.shapes[0].count, 1);
}
