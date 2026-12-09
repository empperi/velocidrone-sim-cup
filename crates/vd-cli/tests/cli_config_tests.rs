#![allow(missing_docs, clippy::indexing_slicing)]

use std::fs;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::time::Duration;

use clap::Parser;
use tempfile::tempdir;
use vd_cli::{
    Cli, CliConfig, Commands, CupCommand, EventSection, ReplayArgs, ResolvedReplayOptions,
    ResolvedResumeOptions, ResolvedRunOptions, ResumeArgs, RunArgs, SinksSection,
    VelocidroneSection, load_cli_config_file, merge_replay_config, merge_resume_config,
    merge_run_config, parse_cli_config_toml, resolve_replay_speed, to_event_config,
};
use vd_protocol::ReplaySpeed;
use vd_types::{EventConfig, FinalsConfig};

#[test]
fn parse_cli_config_toml_empty_uses_all_defaults() {
    let cfg = parse_cli_config_toml("").expect("empty TOML should parse to defaults");
    let expected = CliConfig {
        event: EventSection {
            event_id: "live-event".to_owned(),
            title: "Velocidrone Sim Cup".to_owned(),
            track_name: "TBD".to_owned(),
            target_group_size: 4,
            heats_per_final: 5,
            points_table: vec![10, 8, 6, 4, 2],
            tie_break_by_time_trial_rank: true,
        },
        velocidrone: VelocidroneSection {
            url: None,
            port: 60003,
            retry_ms: 2000,
        },
        sinks: SinksSection {
            local_ws_addr: "127.0.0.1:9000".to_owned(),
            checkpoint_path: PathBuf::from("session_checkpoint.json"),
            export_path: None,
            firebase_url: None,
            firebase_auth_env: "VD_FIREBASE_AUTH".to_owned(),
            cup_id: None,
        },
    };
    assert_eq!(cfg, expected);
}

#[test]
fn parse_cli_config_toml_partial_preserves_unspecified_defaults() {
    let raw = r#"
[event]
event_id = "round-02"
target_group_size = 5

[sinks]
firebase_url = "https://example.firebaseio.com"
cup_id = "2026-demo"
"#;
    let cfg = parse_cli_config_toml(raw).expect("partial TOML should parse");
    let mut expected = CliConfig::default();
    expected.event.event_id = "round-02".to_owned();
    expected.event.target_group_size = 5;
    expected.sinks.firebase_url = Some("https://example.firebaseio.com".to_owned());
    expected.sinks.cup_id = Some("2026-demo".to_owned());
    assert_eq!(cfg, expected);
}

#[test]
fn parse_cli_config_toml_full_and_to_event_config() {
    let raw = r#"
[event]
event_id = "winter-01"
title = "Winter Cup Round 1"
track_name = "Bando Warehouse"
target_group_size = 6
heats_per_final = 3
points_table = [12, 9, 6, 3]
tie_break_by_time_trial_rank = false

[velocidrone]
url = "ws://192.168.1.44:60003/velocidrone"
port = 60004
retry_ms = 5000

[sinks]
local_ws_addr = "0.0.0.0:9100"
checkpoint_path = "state/cp.json"
export_path = "exports/round1.json"
firebase_url = "https://cup.firebaseio.com"
firebase_auth_env = "CUSTOM_FB_AUTH"
cup_id = "winter-2026"
"#;
    let cfg = parse_cli_config_toml(raw).expect("full TOML should parse");
    assert_eq!(
        cfg.velocidrone.url.as_deref(),
        Some("ws://192.168.1.44:60003/velocidrone")
    );
    assert_eq!(cfg.sinks.local_ws_addr, "0.0.0.0:9100");
    assert_eq!(cfg.sinks.firebase_auth_env, "CUSTOM_FB_AUTH");
    assert_eq!(cfg.sinks.cup_id.as_deref(), Some("winter-2026"));
    assert_eq!(
        to_event_config(&cfg.event),
        EventConfig {
            event_id: "winter-01".to_owned(),
            title: "Winter Cup Round 1".to_owned(),
            track_name: "Bando Warehouse".to_owned(),
            finals: FinalsConfig {
                target_group_size: 6,
                heats_per_final: 3,
                points_table: vec![12, 9, 6, 3],
                tie_break_by_time_trial_rank: false,
            },
        }
    );
}

#[test]
fn load_cli_config_file_reads_from_disk_and_errors_when_missing() {
    let dir = tempdir().expect("tempdir");
    let missing = dir.path().join("missing.toml");
    assert!(load_cli_config_file(&missing).is_err());

    let path = dir.path().join("vd-cli.toml");
    fs::write(&path, "[event]\nevent_id = \"disk-round\"\n").expect("write toml");
    let loaded = load_cli_config_file(&path).expect("load toml");
    assert_eq!(loaded.event.event_id, "disk-round");
}

const OVERRIDE_BASE_TOML: &str = r#"
[event]
event_id = "toml-id"
title = "TOML Title"
track_name = "TOML Track"
[velocidrone]
url = "ws://10.0.0.2:60003/velocidrone"
port = 60003
retry_ms = 2000
[sinks]
local_ws_addr = "127.0.0.1:9000"
checkpoint_path = "toml_cp.json"
firebase_auth_env = "MY_FB_SECRET"
"#;

#[test]
fn merge_run_config_applies_cli_overrides_over_toml() {
    let base = parse_cli_config_toml(OVERRIDE_BASE_TOML).expect("base toml");
    let args = RunArgs {
        config: None,
        event_id: Some("cli-id".to_owned()),
        title: Some("CLI Title".to_owned()),
        track: Some("CLI Track".to_owned()),
        url: None,
        port: Some(60009),
        retry_ms: Some(1500),
        capture_out: Some(PathBuf::from("captures/run.jsonl")),
        checkpoint: Some(PathBuf::from("cli_cp.json")),
        export: Some(PathBuf::from("out/result.json")),
        local_ws: Some("127.0.0.1:9555".to_owned()),
        firebase_url: Some("https://cli.firebaseio.com".to_owned()),
        cup_id: Some("cli-cup".to_owned()),
        headless: true,
    };
    let expected = ResolvedRunOptions {
        event_config: EventConfig {
            event_id: "cli-id".to_owned(),
            title: "CLI Title".to_owned(),
            track_name: "CLI Track".to_owned(),
            finals: FinalsConfig::default(),
        },
        velocidrone_url: None,
        velocidrone_port: 60009,
        retry_interval: Duration::from_millis(1500),
        capture_output: Some(PathBuf::from("captures/run.jsonl")),
        checkpoint_path: PathBuf::from("cli_cp.json"),
        export_path: Some(PathBuf::from("out/result.json")),
        local_ws_addr: SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 9555),
        firebase_url: Some("https://cli.firebaseio.com".to_owned()),
        firebase_auth_env: "MY_FB_SECRET".to_owned(),
        firebase_auth_token: None,
        cup_id: Some("cli-cup".to_owned()),
        headless: true,
    };
    assert_eq!(merge_run_config(base, &args).expect("merge_run"), expected);
}

#[test]
fn merge_run_config_url_override_and_invalid_local_ws_error() {
    let base = CliConfig::default();
    let args = RunArgs {
        config: None,
        event_id: None,
        title: None,
        track: None,
        url: Some("ws://192.168.1.99:60003/velocidrone".to_owned()),
        port: None,
        retry_ms: None,
        capture_out: None,
        checkpoint: None,
        export: None,
        local_ws: None,
        firebase_url: None,
        cup_id: None,
        headless: false,
    };
    let resolved = merge_run_config(base.clone(), &args).expect("merge with url");
    assert_eq!(
        resolved.velocidrone_url.as_deref(),
        Some("ws://192.168.1.99:60003/velocidrone")
    );

    let bad_args = RunArgs {
        local_ws: Some("not-a-socket-addr".to_owned()),
        ..args
    };
    assert!(merge_run_config(base, &bad_args).is_err());
}

#[test]
fn merge_replay_config_applies_overrides() {
    let args = ReplayArgs {
        path: PathBuf::from("testdata/captures/demo.jsonl"),
        speed: Some(4.0),
        instant: false,
        config: None,
        event_id: Some("replay-01".to_owned()),
        title: None,
        track: Some("Neon City".to_owned()),
        checkpoint: Some(PathBuf::from("replay_cp.json")),
        export: Some(PathBuf::from("replay_result.json")),
        local_ws: Some("127.0.0.1:9010".to_owned()),
        firebase_url: Some("http://127.0.0.1:9005?ns=demo".to_owned()),
        cup_id: Some("2026-demo".to_owned()),
        headless: true,
    };
    let expected = ResolvedReplayOptions {
        capture_path: PathBuf::from("testdata/captures/demo.jsonl"),
        speed: ReplaySpeed::Factor(4.0),
        event_config: EventConfig {
            event_id: "replay-01".to_owned(),
            title: "Velocidrone Sim Cup".to_owned(),
            track_name: "Neon City".to_owned(),
            finals: FinalsConfig::default(),
        },
        checkpoint_path: PathBuf::from("replay_cp.json"),
        export_path: Some(PathBuf::from("replay_result.json")),
        local_ws_addr: SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 9010),
        firebase_url: Some("http://127.0.0.1:9005?ns=demo".to_owned()),
        firebase_auth_env: "VD_FIREBASE_AUTH".to_owned(),
        firebase_auth_token: None,
        cup_id: Some("2026-demo".to_owned()),
        headless: true,
    };
    assert_eq!(
        merge_replay_config(CliConfig::default(), &args).expect("merge replay"),
        expected
    );
}

#[test]
fn merge_resume_config_applies_overrides() {
    let args = ResumeArgs {
        checkpoint: PathBuf::from("saved_cp.json"),
        config: None,
        url: Some("ws://10.1.2.3:60003".to_owned()),
        port: None,
        retry_ms: Some(3000),
        capture_out: Some(PathBuf::from("resumed.jsonl")),
        export: None,
        local_ws: Some("127.0.0.1:9020".to_owned()),
        firebase_url: Some("https://resume.firebaseio.com".to_owned()),
        cup_id: Some("2026-demo".to_owned()),
        headless: false,
    };
    let expected = ResolvedResumeOptions {
        checkpoint_path: PathBuf::from("saved_cp.json"),
        velocidrone_url: Some("ws://10.1.2.3:60003".to_owned()),
        velocidrone_port: 60003,
        retry_interval: Duration::from_millis(3000),
        capture_output: Some(PathBuf::from("resumed.jsonl")),
        export_path: None,
        local_ws_addr: SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 9020),
        firebase_url: Some("https://resume.firebaseio.com".to_owned()),
        firebase_auth_env: "VD_FIREBASE_AUTH".to_owned(),
        firebase_auth_token: None,
        cup_id: Some("2026-demo".to_owned()),
        headless: false,
    };
    assert_eq!(
        merge_resume_config(CliConfig::default(), &args).expect("merge resume"),
        expected
    );
}

#[test]
fn clap_parses_run_and_rejects_url_port_conflict() {
    let parsed = Cli::try_parse_from([
        "vd-cli",
        "run",
        "--config",
        "vd-cli.toml",
        "--event-id",
        "ev-1",
        "--title",
        "Finals Night",
        "--track",
        "Karting",
        "--port",
        "60005",
        "--retry-ms",
        "1000",
        "--capture-out",
        "out.jsonl",
        "--checkpoint",
        "cp.json",
        "--export",
        "res.json",
        "--local-ws",
        "127.0.0.1:9001",
        "--firebase-url",
        "https://fb.example.com",
        "--cup-id",
        "2026-demo",
        "--headless",
    ])
    .expect("run args should parse");
    let Commands::Run(run_args) = parsed.command else {
        panic!("expected Run command");
    };
    assert_eq!(run_args.port, Some(60005));
    assert_eq!(run_args.event_id.as_deref(), Some("ev-1"));
    assert_eq!(run_args.cup_id.as_deref(), Some("2026-demo"));
    assert!(run_args.headless);

    assert!(
        Cli::try_parse_from([
            "vd-cli",
            "run",
            "--url",
            "ws://1.2.3.4:60003",
            "--port",
            "60003",
        ])
        .is_err()
    );
}

#[test]
fn clap_parses_replay_and_rejects_speed_instant_conflict() {
    let replay_instant = Cli::try_parse_from([
        "vd-cli",
        "replay",
        "testdata/captures/demo.jsonl",
        "--instant",
        "--firebase-url",
        "http://127.0.0.1:9005?ns=demo",
        "--cup-id",
        "2026-demo",
        "--headless",
    ])
    .expect("replay --instant should parse");
    let Commands::Replay(replay_args) = replay_instant.command else {
        panic!("expected Replay command");
    };
    assert!(replay_args.instant);
    assert_eq!(replay_args.speed, None);
    assert_eq!(
        replay_args.firebase_url.as_deref(),
        Some("http://127.0.0.1:9005?ns=demo")
    );
    assert_eq!(replay_args.cup_id.as_deref(), Some("2026-demo"));
    assert!(replay_args.headless);

    assert!(
        Cli::try_parse_from([
            "vd-cli",
            "replay",
            "testdata/captures/demo.jsonl",
            "--speed",
            "2.0",
            "--instant",
        ])
        .is_err()
    );
}

#[test]
fn clap_parses_resume_and_rejects_url_port_conflict() {
    let resume_parsed = Cli::try_parse_from([
        "vd-cli",
        "resume",
        "session_checkpoint.json",
        "--url",
        "ws://127.0.0.1:60003",
    ])
    .expect("resume should parse");
    let Commands::Resume(resume_args) = resume_parsed.command else {
        panic!("expected Resume command");
    };
    assert_eq!(
        resume_args.checkpoint,
        PathBuf::from("session_checkpoint.json")
    );
    assert_eq!(resume_args.url.as_deref(), Some("ws://127.0.0.1:60003"));

    assert!(
        Cli::try_parse_from([
            "vd-cli",
            "resume",
            "session_checkpoint.json",
            "--url",
            "ws://127.0.0.1:60003",
            "--port",
            "60003",
        ])
        .is_err()
    );
}

#[test]
fn resolve_replay_speed_accepts_valid_and_rejects_invalid_values() {
    assert_eq!(
        resolve_replay_speed(None, false).expect("default 1x"),
        ReplaySpeed::Factor(1.0)
    );
    assert_eq!(
        resolve_replay_speed(Some(2.5), false).expect("2.5x"),
        ReplaySpeed::Factor(2.5)
    );
    assert_eq!(
        resolve_replay_speed(None, true).expect("instant"),
        ReplaySpeed::Instant
    );

    assert!(resolve_replay_speed(Some(0.0), false).is_err());
    assert!(resolve_replay_speed(Some(-1.0), false).is_err());
    assert!(resolve_replay_speed(Some(f64::NAN), false).is_err());
    assert!(resolve_replay_speed(Some(f64::INFINITY), false).is_err());
    assert!(resolve_replay_speed(Some(2.0), true).is_err());
}

#[test]
fn clap_parses_cup_upsert_and_publish_subcommands() {
    let upsert = Cli::try_parse_from([
        "vd-cli",
        "cup",
        "upsert-config",
        "data/cups/2026-demo/cup-config.json",
        "--firebase-url",
        "http://127.0.0.1:9005?ns=demo",
        "--config",
        "vd-cli.toml",
    ])
    .expect("cup upsert-config should parse");
    let Commands::Cup(upsert_cup) = upsert.command else {
        panic!("expected Cup command");
    };
    assert_eq!(
        upsert_cup.command,
        CupCommand::UpsertConfig {
            file: PathBuf::from("data/cups/2026-demo/cup-config.json"),
            firebase_url: Some("http://127.0.0.1:9005?ns=demo".to_owned()),
            config: Some(PathBuf::from("vd-cli.toml")),
        }
    );

    let publish = Cli::try_parse_from([
        "vd-cli",
        "cup",
        "publish-race",
        "--cup-id",
        "2026-demo",
        "event-result.json",
        "--race-slug",
        "03-finals",
        "--firebase-url",
        "http://127.0.0.1:9005?ns=demo",
    ])
    .expect("cup publish-race should parse");
    let Commands::Cup(publish_cup) = publish.command else {
        panic!("expected Cup command");
    };
    assert_eq!(
        publish_cup.command,
        CupCommand::PublishRace {
            file: PathBuf::from("event-result.json"),
            cup_id: "2026-demo".to_owned(),
            race_slug: Some("03-finals".to_owned()),
            firebase_url: Some("http://127.0.0.1:9005?ns=demo".to_owned()),
            config: None,
        }
    );
}

#[test]
fn clap_parses_cup_seed_and_list_subcommands() {
    let seed = Cli::try_parse_from(["vd-cli", "cup", "seed", "data/cups"]).expect("cup seed");
    let Commands::Cup(seed_cup) = seed.command else {
        panic!("expected Cup command");
    };
    assert_eq!(
        seed_cup.command,
        CupCommand::Seed {
            cups_dir: PathBuf::from("data/cups"),
            firebase_url: None,
            config: None,
        }
    );

    let list = Cli::try_parse_from(["vd-cli", "cup", "list", "--config", "vd-cli.toml"])
        .expect("cup list");
    let Commands::Cup(list_cup) = list.command else {
        panic!("expected Cup command");
    };
    assert_eq!(
        list_cup.command,
        CupCommand::List {
            firebase_url: None,
            config: Some(PathBuf::from("vd-cli.toml")),
        }
    );
}
