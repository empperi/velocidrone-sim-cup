#![allow(missing_docs, clippy::indexing_slicing)]

use std::io::Cursor;
use std::time::Duration;

use vd_protocol::{
    CAPTURE_SCHEMA_VERSION, CaptureEvent, CaptureReadItem, CaptureReader, CaptureRecord,
    CaptureWriter, ProtocolError,
};
use vd_types::time::{ElapsedMicros, FakeClock, UnixMicros};

fn sample_events() -> Vec<(Duration, CaptureEvent)> {
    vec![
        (
            Duration::ZERO,
            CaptureEvent::SessionStarted {
                target_url: "ws://192.168.1.50:60003".to_owned(),
                cli_version: "0.1.0".to_owned(),
            },
        ),
        (
            Duration::from_millis(250),
            CaptureEvent::Connected {
                remote_addr: "192.168.1.50:60003".to_owned(),
            },
        ),
        (
            Duration::from_secs(1),
            CaptureEvent::Marker {
                note: "heat 1".to_owned(),
            },
        ),
        (
            Duration::from_millis(50),
            CaptureEvent::WsText {
                raw: r#"{"pilot":"Ässä"}"#.to_owned(),
            },
        ),
        (
            Duration::from_millis(10),
            CaptureEvent::from_bytes(&[0xDE, 0xAD, 0xBE, 0xEF]),
        ),
        (
            Duration::from_millis(40),
            CaptureEvent::Disconnected {
                reason: "peer reset".to_owned(),
            },
        ),
        (
            Duration::from_millis(5),
            CaptureEvent::SessionEnded { total_frames: 2 },
        ),
    ]
}

fn into_record(item: CaptureReadItem) -> Option<CaptureRecord> {
    match item {
        CaptureReadItem::Record(rec) => Some(rec),
        CaptureReadItem::TruncatedTrailingLine { .. } => None,
    }
}

#[tokio::test]
async fn writer_and_reader_roundtrip_with_fake_clock_progression() {
    let clock = FakeClock::new(UnixMicros::from_micros(1_000_000));
    let mut writer = CaptureWriter::new(Vec::<u8>::new(), clock);
    assert_eq!(writer.session_start(), UnixMicros::from_micros(1_000_000));
    assert_eq!(writer.next_seq(), 0);

    for (advance, event) in sample_events() {
        writer.clock().advance(advance);
        writer.write_event(event).await.unwrap();
    }

    assert_eq!(writer.next_seq(), 7);
    let bytes = writer.into_inner();
    let records: Vec<CaptureRecord> = CaptureReader::new(Cursor::new(bytes))
        .collect::<Result<Vec<_>, _>>()
        .unwrap()
        .into_iter()
        .map(|item| into_record(item).unwrap())
        .collect();

    assert_eq!(records.len(), 7);
    assert_eq!(records[0].seq, 0);
    assert_eq!(records[0].elapsed_us, ElapsedMicros::from_micros(0));
    assert_eq!(records[1].seq, 1);
    assert_eq!(records[1].elapsed_us, ElapsedMicros::from_micros(250_000));
    assert_eq!(records[2].seq, 2);
    assert_eq!(records[2].elapsed_us, ElapsedMicros::from_micros(1_250_000));
    assert_eq!(records[6].seq, 6);
    assert_eq!(records[6].elapsed_us, ElapsedMicros::from_micros(1_355_000));
}

#[tokio::test]
async fn create_file_auto_creates_parents_flushes_each_record_and_syncs() {
    let temp = tempfile::tempdir().unwrap();
    let capture_path = temp.path().join("nested/captures/session.jsonl");
    let clock = FakeClock::new(UnixMicros::from_micros(5_000_000));

    let mut writer = CaptureWriter::create_file(&capture_path, clock)
        .await
        .unwrap();

    writer
        .write_event(CaptureEvent::SessionStarted {
            target_url: "ws://127.0.0.1:60003".to_owned(),
            cli_version: "0.1.0".to_owned(),
        })
        .await
        .unwrap();

    // Immediately visible on disk before sync_file() or dropping writer.
    let immediate_items: Vec<CaptureReadItem> = CaptureReader::open_file(&capture_path)
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    assert_eq!(immediate_items.len(), 1);

    writer.clock().advance(Duration::from_millis(125));
    writer
        .write_event(CaptureEvent::SessionEnded { total_frames: 0 })
        .await
        .unwrap();
    writer.sync_file().await.unwrap();

    let final_items: Vec<CaptureReadItem> = CaptureReader::open_file(&capture_path)
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    assert_eq!(final_items.len(), 2);
}

#[test]
fn reader_skips_whitespace_lines_and_reports_exact_mid_file_line_numbers() {
    let line1 =
        r#"{"v":1,"seq":0,"ts_unix_us":1000,"elapsed_us":0,"event":{"kind":"marker","note":"ok"}}"#;
    let line4 = r#"{"v":1,"seq":1,"ts_unix_us":2000,"elapsed_us":1000,"event":{"kind":"marker","note":"after"}}"#;
    let content = format!("{line1}\n\n   \t  \n{{broken_json}}\n{line4}\n");

    let mut reader = CaptureReader::new(Cursor::new(content.into_bytes()));
    let first = reader.next().unwrap().unwrap();
    assert!(matches!(first, CaptureReadItem::Record(ref r) if r.seq == 0));

    let err = reader.next().unwrap().unwrap_err();
    assert!(matches!(err, ProtocolError::ParseLine { line: 4, .. }));
}

#[test]
fn reader_reports_mid_file_eof_like_truncation_as_parse_error_and_rejects_bad_schema_version() {
    let line1 =
        r#"{"v":1,"seq":0,"ts_unix_us":1000,"elapsed_us":0,"event":{"kind":"marker","note":"ok"}}"#;
    let truncated_mid = r#"{"v":1,"seq":1,"ts_unix_us":"#;
    let line3 = r#"{"v":1,"seq":2,"ts_unix_us":3000,"elapsed_us":2000,"event":{"kind":"marker","note":"next"}}"#;
    let content = format!("{line1}\n{truncated_mid}\n{line3}\n");

    let mut reader = CaptureReader::new(Cursor::new(content.into_bytes()));
    assert!(matches!(
        reader.next().unwrap().unwrap(),
        CaptureReadItem::Record(ref r) if r.seq == 0
    ));
    let err = reader.next().unwrap().unwrap_err();
    assert!(matches!(err, ProtocolError::ParseLine { line: 2, .. }));

    let bad_version = format!(
        "{line1}\n{{\"v\":9,\"seq\":1,\"ts_unix_us\":2000,\"elapsed_us\":1000,\"event\":{{\"kind\":\"marker\",\"note\":\"v9\"}}}}\n"
    );
    let mut v_reader = CaptureReader::new(Cursor::new(bad_version.into_bytes()));
    assert!(v_reader.next().unwrap().is_ok());
    let v_err = v_reader.next().unwrap().unwrap_err();
    assert!(matches!(
        v_err,
        ProtocolError::UnsupportedSchemaVersion {
            found: 9,
            expected: CAPTURE_SCHEMA_VERSION,
        }
    ));
}

#[test]
fn reader_recovers_truncated_trailing_line_while_preserving_preceding_records() {
    let line1 = r#"{"v":1,"seq":0,"ts_unix_us":1000,"elapsed_us":0,"event":{"kind":"session_started","target_url":"ws://192.168.1.42:60003","cli_version":"0.1.0"}}"#;
    let line2 = r#"{"v":1,"seq":1,"ts_unix_us":2000,"elapsed_us":1000,"event":{"kind":"ws_text","raw":"hello"}}"#;
    let truncated = r#"{"v":1,"seq":2,"ts_unix_us":3000,"elapsed_us":2000,"event":{"kind":"ws_text","raw":"crash"#;
    let content = format!("{line1}\n{line2}\n\n{truncated}");

    let mut reader = CaptureReader::new(Cursor::new(content.into_bytes()));
    let item1 = reader.next().unwrap().unwrap();
    let item2 = reader.next().unwrap().unwrap();
    let item3 = reader.next().unwrap().unwrap();
    assert!(reader.next().is_none());

    assert!(matches!(item1, CaptureReadItem::Record(ref r) if r.seq == 0));
    assert!(matches!(item2, CaptureReadItem::Record(ref r) if r.seq == 1));
    assert_eq!(
        item3,
        CaptureReadItem::TruncatedTrailingLine {
            line: 4,
            raw: truncated.to_owned(),
        }
    );
}
