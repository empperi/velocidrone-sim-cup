#![allow(missing_docs, clippy::indexing_slicing)]

use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use clap::{CommandFactory, Parser};
use tempfile::tempdir;
use vd_cli::{
    CLI_VERSION, Cli, Commands, InitArgs, InspectArgs, default_capture_path, format_notification,
    parse_cli_config_toml, parse_cup_config_json, run_init_command, run_inspect,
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

#[test]
fn clap_parses_init_defaults_and_overrides() {
    let defaults = Cli::try_parse_from(["vd-cli", "init"]).expect("init defaults");
    let Commands::Init(default_args) = defaults.command else {
        panic!("expected Init command");
    };
    assert_eq!(
        default_args,
        InitArgs {
            dir: PathBuf::from("."),
            cup_id: "2027-season".to_owned(),
            cup_title: "2027 Season Cup".to_owned(),
            force: false,
        }
    );

    let custom = Cli::try_parse_from([
        "vd-cli",
        "init",
        "--dir",
        "configs/next",
        "--cup-id",
        "2028-open",
        "--cup-title",
        "2028 Open Series",
        "--force",
    ])
    .expect("init overrides");
    let Commands::Init(custom_args) = custom.command else {
        panic!("expected Init command");
    };
    assert_eq!(
        custom_args,
        InitArgs {
            dir: PathBuf::from("configs/next"),
            cup_id: "2028-open".to_owned(),
            cup_title: "2028 Open Series".to_owned(),
            force: true,
        }
    );
}

fn assert_starter_cup_config(raw: &str) -> anyhow::Result<()> {
    assert!(!raw.contains('\r'));
    assert!(raw.ends_with('\n'));
    let parsed_cup = parse_cup_config_json(raw)?;
    assert_eq!(parsed_cup.cup_id, "2027-open");
    assert_eq!(parsed_cup.title, "2027 Open Cup");
    assert_eq!(
        parsed_cup.points_by_overall_rank,
        vec![25, 20, 16, 13, 11, 10, 9, 8, 7, 6, 5, 4, 3, 2, 1]
    );
    assert_eq!(
        (
            parsed_cup.participation_points,
            parsed_cup.drop_worst_n_races,
            parsed_cup.time_trial_first_bonus,
        ),
        (2, 1, 1)
    );
    Ok(())
}

#[test]
fn run_init_creates_parseable_lf_configs() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let target = dir.path().join("nested-init");
    let args = InitArgs {
        dir: target.clone(),
        cup_id: "2027-open".to_owned(),
        cup_title: "2027 Open Cup".to_owned(),
        force: false,
    };
    run_init_command(&args)?;

    let toml_raw = fs::read_to_string(target.join("vd-cli.toml"))?;
    let cup_raw = fs::read_to_string(target.join("cup-config.json"))?;
    assert!(!toml_raw.contains('\r'));
    assert_eq!(parse_cli_config_toml(&toml_raw)?.event.event_id, "round-01");
    assert_starter_cup_config(&cup_raw)
}

#[test]
fn run_init_handles_force_overwrite_and_rejects_invalid_slug() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let target = dir.path().join("init-dir");
    let args = InitArgs {
        dir: target.clone(),
        cup_id: "2027-open".to_owned(),
        cup_title: "2027 Open Cup".to_owned(),
        force: false,
    };
    run_init_command(&args)?;
    let overwrite_err = run_init_command(&args).expect_err("must refuse overwrite without --force");
    assert!(overwrite_err.to_string().contains("--force"));

    let toml_path = target.join("vd-cli.toml");
    let cup_path = target.join("cup-config.json");
    fs::write(&toml_path, "sentinel\n")?;
    run_init_command(&InitArgs {
        cup_id: "2028-open".to_owned(),
        cup_title: "2028 Open Cup".to_owned(),
        force: true,
        ..args
    })?;
    let overwritten_cup = parse_cup_config_json(&fs::read_to_string(&cup_path)?)?;
    assert_eq!(overwritten_cup.cup_id, "2028-open");
    assert!(parse_cli_config_toml(&fs::read_to_string(&toml_path)?).is_ok());

    let bad_target = dir.path().join("should-not-exist");
    let bad_err = run_init_command(&InitArgs {
        dir: bad_target.clone(),
        cup_id: "bad/slug".to_owned(),
        cup_title: "Invalid".to_owned(),
        force: false,
    });
    assert!(bad_err.is_err());
    assert!(!bad_target.exists());
    Ok(())
}
