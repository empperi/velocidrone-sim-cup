#![allow(missing_docs, clippy::indexing_slicing)]

use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use clap::{CommandFactory, Parser};
use tempfile::tempdir;
use vd_cli::{
    CLI_VERSION, Cli, Commands, InspectArgs, default_capture_path, format_notification, run_inspect,
};
use vd_protocol::{CaptureEvent, CaptureNotification, CaptureSummary, CaptureWriter};
use vd_types::time::{ElapsedMicros, FakeClock, UnixMicros};

const KNOWN_TS_MICROS: u64 = 1_700_000_000_000_000;

async fn write_sample_jsonl(path: &std::path::Path) -> anyhow::Result<()> {
    let clock = FakeClock::new(UnixMicros::from_micros(KNOWN_TS_MICROS));
    let mut writer = CaptureWriter::create_file(path, clock).await?;
    writer
        .write_event(CaptureEvent::SessionStarted {
            target_url: "ws://192.168.1.50:60003".to_owned(),
            cli_version: "0.1.0".to_owned(),
        })
        .await?;
    writer.clock().advance(Duration::from_millis(150));
    writer
        .write_event(CaptureEvent::Connected {
            remote_addr: "192.168.1.50:60003".to_owned(),
        })
        .await?;
    writer.clock().advance(Duration::from_millis(1_100));
    writer
        .write_event(CaptureEvent::Marker {
            note: "heat 1 start".to_owned(),
        })
        .await?;
    writer.clock().advance(Duration::from_millis(1_250));
    writer
        .write_event(CaptureEvent::WsText {
            raw: r#"{"racestatus":{"raceAction":"start"}}"#.to_owned(),
        })
        .await?;
    writer.sync_file().await?;
    Ok(())
}

#[test]
fn cli_command_uses_cli_version_constant() {
    assert_ne!(CLI_VERSION, "");
    assert_eq!(Cli::command().get_version(), Some(CLI_VERSION));
}

#[test]
fn default_capture_path_formats_utc_timestamp() {
    let ts = UnixMicros::from_micros(KNOWN_TS_MICROS);
    assert_eq!(
        default_capture_path(ts),
        PathBuf::from("captures").join("capture-20231114-221320.jsonl")
    );
}

#[test]
fn format_notification_frame_captured_truncates_unless_verbose() {
    let long_preview = "a".repeat(150);
    let notif = CaptureNotification::FrameCaptured {
        frame_index: 7,
        elapsed: ElapsedMicros::from_micros(8_776_000),
        byte_len: 150,
        is_binary: false,
        preview: long_preview.clone(),
    };

    let concise = format_notification(&notif, false).expect("concise line expected");
    assert!(concise.starts_with("+00:08.776 [TEXT #7 150B] "));
    assert!(concise.ends_with("..."));
    assert!(!concise.contains(&long_preview));

    let full = format_notification(&notif, true).expect("verbose line expected");
    assert!(full.contains(&long_preview));
}

#[test]
fn format_notification_connect_failed_hints_on_third_failure_and_throttles_after() {
    let make_fail = |attempt, consecutive_failures| CaptureNotification::ConnectFailed {
        target_url: "ws://192.168.1.50:60003".to_owned(),
        attempt,
        consecutive_failures,
        reason: "connection refused".to_owned(),
    };

    let second = format_notification(&make_fail(2, 2), false).expect("2nd failure shown");
    assert!(second.contains("connection refused"));
    assert!(!second.contains("Websocket Communication"));

    let third = format_notification(&make_fail(3, 3), false).expect("3rd failure shown");
    assert!(third.contains("Websocket Communication"));
    assert!(third.contains("Race Manager"));

    assert_eq!(format_notification(&make_fail(4, 4), false), None);
    assert!(format_notification(&make_fail(4, 4), true).is_some());
}

#[test]
fn format_notification_handles_session_start_and_connecting() {
    let started = CaptureNotification::SessionStarted {
        target_url: "ws://192.168.1.50:60003".to_owned(),
        output_path: PathBuf::from("captures/test.jsonl"),
    };
    let banner = format_notification(&started, false).expect("banner expected");
    assert!(banner.contains("ws://192.168.1.50:60003"));
    assert!(banner.contains("Type any note + Enter"));
    assert!(banner.contains("Ctrl+C"));

    let connecting_1 = CaptureNotification::Connecting {
        target_url: "ws://192.168.1.50:60003".to_owned(),
        attempt: 1,
    };
    let connecting_2 = CaptureNotification::Connecting {
        target_url: "ws://192.168.1.50:60003".to_owned(),
        attempt: 2,
    };
    assert!(format_notification(&connecting_1, false).is_some());
    assert_eq!(format_notification(&connecting_2, false), None);
    assert!(format_notification(&connecting_2, true).is_some());
}

#[test]
fn format_notification_handles_imu_warning_and_session_ended() {
    let warning = CaptureNotification::HighFrameRateWarning { measured_hz: 42.5 };
    let warning_msg = format_notification(&warning, false).expect("warning expected");
    assert!(warning_msg.contains("Websocket IMU"));
    assert!(warning_msg.contains("42.5"));

    let ended = CaptureNotification::SessionEnded {
        summary: CaptureSummary {
            output_path: PathBuf::from("captures/test.jsonl"),
            session_start: UnixMicros::from_micros(KNOWN_TS_MICROS),
            total_elapsed: ElapsedMicros::from_micros(12_345_000),
            total_frames: 9,
            total_markers: 2,
            connect_count: 1,
            disconnect_count: 0,
        },
    };
    let ended_msg = format_notification(&ended, false).expect("summary expected");
    assert!(ended_msg.contains("+00:12.345"));
    assert!(ended_msg.contains("frames=9"));
    assert!(ended_msg.contains("markers=2"));
}

#[test]
fn clap_rejects_conflicting_url_and_port_and_parses_capture_defaults() {
    let conflict = Cli::try_parse_from([
        "vd-cli",
        "capture",
        "--url",
        "ws://1.2.3.4:60003",
        "--port",
        "60003",
    ]);
    assert!(conflict.is_err());

    let parsed_capture = Cli::try_parse_from(["vd-cli", "capture"]).expect("capture defaults");
    let Commands::Capture(args) = parsed_capture.command else {
        panic!("expected capture subcommand");
    };
    assert_eq!(args.url, None);
    assert_eq!(args.port, 60003);
    assert_eq!(args.output, None);
    assert_eq!(args.retry_ms, 2000);
    assert_eq!(args.note, None);
    assert!(!args.verbose);
}

#[test]
fn clap_parses_inspect_arguments() {
    let parsed_inspect = Cli::try_parse_from([
        "vd-cli",
        "inspect",
        "captures/demo.jsonl",
        "--dump-report",
        "docs/report.md",
    ])
    .expect("inspect args");
    let Commands::Inspect(args) = parsed_inspect.command else {
        panic!("expected inspect subcommand");
    };
    assert_eq!(args.path, PathBuf::from("captures/demo.jsonl"));
    assert_eq!(args.dump_report, Some(PathBuf::from("docs/report.md")));
}

#[tokio::test]
async fn run_inspect_errors_on_missing_file() {
    let dir = tempdir().expect("tempdir");
    let missing = dir.path().join("does-not-exist.jsonl");
    let result = run_inspect(InspectArgs {
        path: missing,
        dump_report: None,
    })
    .await;
    assert!(result.is_err());
}

#[tokio::test]
async fn run_inspect_writes_dump_report_markdown() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let input_path = dir.path().join("session.jsonl");
    let report_path = dir.path().join("nested").join("report.md");
    write_sample_jsonl(&input_path).await?;

    run_inspect(InspectArgs {
        path: input_path,
        dump_report: Some(report_path.clone()),
    })
    .await?;

    let markdown = fs::read_to_string(&report_path)?;
    assert!(markdown.contains("# Velocidrone Protocol Inspection Report"));
    assert!(markdown.contains("## Operator Markers"));
    assert!(markdown.contains("heat 1 start"));
    assert!(markdown.contains("## JSON Message Shapes"));
    assert!(markdown.contains("racestatus"));
    Ok(())
}
