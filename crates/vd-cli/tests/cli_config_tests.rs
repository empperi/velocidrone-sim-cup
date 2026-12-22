#![allow(missing_docs, clippy::indexing_slicing)]

use std::fs;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::time::Duration;

use clap::Parser;
use tempfile::tempdir;
use vd_cli::{
    AuthArgs, AuthCommand, AuthResolutionInputs, Cli, CliConfig, Commands, CupCommand,
    DEFAULT_KEEPALIVE_MS, EventSection, LiveArgs, LiveCommand, ReplayArgs, ResolvedReplayOptions,
    ResolvedResumeOptions, ResolvedRunOptions, ResumeArgs, RunArgs, SinksSection,
    VelocidroneSection, is_loopback_firebase_url, load_cli_config_file, merge_replay_config,
    merge_resume_config, merge_run_config, parse_cli_config_toml, render_starter_cli_toml,
    resolve_auth_file_path, resolve_firebase_auth_source, resolve_keepalive_interval,
    resolve_replay_speed, select_effective_firebase_url, to_event_config,
};
use vd_protocol::ReplaySpeed;
use vd_sinks::{
    DEFAULT_SECURE_TOKEN_BASE, DEFAULT_TOKEN_REFRESH_MARGIN, FirebaseAuthSource, StoredFirebaseAuth,
};
use vd_types::time::UnixMicros;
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
            keepalive_ms: DEFAULT_KEEPALIVE_MS,
        },
        sinks: SinksSection {
            local_ws_addr: "127.0.0.1:9000".to_owned(),
            checkpoint_path: PathBuf::from("session_checkpoint.json"),
            export_path: None,
            firebase_url: None,
            firebase_auth_env: "VD_FIREBASE_AUTH".to_owned(),
            firebase_api_key: None,
            firebase_auth_file: None,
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
firebase_api_key = "test-api-key"
firebase_auth_file = "secrets/firebase-auth.json"
cup_id = "winter-2026"
"#;
    let cfg = parse_cli_config_toml(raw).expect("full TOML should parse");
    assert_eq!(
        cfg.velocidrone.url.as_deref(),
        Some("ws://192.168.1.44:60003/velocidrone")
    );
    assert_eq!(cfg.sinks.local_ws_addr, "0.0.0.0:9100");
    assert_eq!(cfg.sinks.firebase_auth_env, "CUSTOM_FB_AUTH");
    assert_eq!(cfg.sinks.firebase_api_key.as_deref(), Some("test-api-key"));
    assert_eq!(
        cfg.sinks.firebase_auth_file.as_deref(),
        Some(PathBuf::from("secrets/firebase-auth.json").as_path())
    );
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
        keepalive_ms: Some(2500),
        capture_out: Some(PathBuf::from("captures/run.jsonl")),
        checkpoint: Some(PathBuf::from("cli_cp.json")),
        export: Some(PathBuf::from("out/result.json")),
        local_ws: Some("127.0.0.1:9555".to_owned()),
        firebase_url: Some("https://cli.firebaseio.com".to_owned()),
        no_firebase: false,
        auth_file: Some(PathBuf::from("cli-auth.json")),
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
        keepalive_interval: Some(Duration::from_millis(2500)),
        capture_output: Some(PathBuf::from("captures/run.jsonl")),
        checkpoint_path: PathBuf::from("cli_cp.json"),
        export_path: Some(PathBuf::from("out/result.json")),
        local_ws_addr: SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 9555),
        firebase_url: Some("https://cli.firebaseio.com".to_owned()),
        firebase_auth_env: "MY_FB_SECRET".to_owned(),
        firebase_api_key: None,
        firebase_auth_file: Some(PathBuf::from("cli-auth.json")),
        firebase_auth_source: FirebaseAuthSource::None,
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
        keepalive_ms: None,
        capture_out: None,
        checkpoint: None,
        export: None,
        local_ws: None,
        firebase_url: None,
        no_firebase: false,
        auth_file: None,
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
        firebase: false,
        auth_file: Some(PathBuf::from("replay-auth.json")),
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
        firebase_api_key: None,
        firebase_auth_file: Some(PathBuf::from("replay-auth.json")),
        firebase_auth_source: FirebaseAuthSource::None,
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
        keepalive_ms: Some(0),
        capture_out: Some(PathBuf::from("resumed.jsonl")),
        export: None,
        local_ws: Some("127.0.0.1:9020".to_owned()),
        firebase_url: Some("https://resume.firebaseio.com".to_owned()),
        no_firebase: false,
        auth_file: Some(PathBuf::from("resume-auth.json")),
        cup_id: Some("2026-demo".to_owned()),
        headless: false,
    };
    let expected = ResolvedResumeOptions {
        checkpoint_path: PathBuf::from("saved_cp.json"),
        velocidrone_url: Some("ws://10.1.2.3:60003".to_owned()),
        velocidrone_port: 60003,
        retry_interval: Duration::from_millis(3000),
        keepalive_interval: None,
        capture_output: Some(PathBuf::from("resumed.jsonl")),
        export_path: None,
        local_ws_addr: SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 9020),
        firebase_url: Some("https://resume.firebaseio.com".to_owned()),
        firebase_auth_env: "VD_FIREBASE_AUTH".to_owned(),
        firebase_api_key: None,
        firebase_auth_file: Some(PathBuf::from("resume-auth.json")),
        firebase_auth_source: FirebaseAuthSource::None,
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
        "--auth-file",
        "custom-auth.json",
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
    assert_eq!(
        run_args.auth_file.as_deref(),
        Some(PathBuf::from("custom-auth.json").as_path())
    );
    assert_eq!(run_args.cup_id.as_deref(), Some("2026-demo"));
    assert!(run_args.headless);
}

#[test]
fn clap_rejects_run_url_port_conflict() {
    let conflict = Cli::try_parse_from([
        "vd-cli",
        "run",
        "--url",
        "ws://1.2.3.4:60003",
        "--port",
        "60003",
    ]);
    assert!(conflict.is_err());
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
fn clap_parses_cup_upsert_subcommand() {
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
            auth_file: None,
            config: Some(PathBuf::from("vd-cli.toml")),
        }
    );
}

#[test]
fn clap_parses_cup_publish_subcommand() {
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
        "--auth-file",
        "director.json",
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
            auth_file: Some(PathBuf::from("director.json")),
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
            auth_file: None,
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
            auth_file: None,
            config: Some(PathBuf::from("vd-cli.toml")),
        }
    );
}

#[test]
fn clap_parses_cup_delete_race_and_delete_cup_subcommands() {
    let delete_race = Cli::try_parse_from([
        "vd-cli",
        "cup",
        "delete-race",
        "02-gp",
        "--cup-id",
        "2026-demo",
        "--yes",
        "--firebase-url",
        "http://127.0.0.1:9005?ns=demo",
        "--auth-file",
        "auth.json",
        "--config",
        "vd-cli.toml",
    ])
    .expect("cup delete-race should parse");
    let Commands::Cup(race_cup) = delete_race.command else {
        panic!("expected Cup command");
    };
    assert_eq!(
        race_cup.command,
        CupCommand::DeleteRace {
            race_slug: "02-gp".to_owned(),
            cup_id: "2026-demo".to_owned(),
            yes: true,
            firebase_url: Some("http://127.0.0.1:9005?ns=demo".to_owned()),
            auth_file: Some(PathBuf::from("auth.json")),
            config: Some(PathBuf::from("vd-cli.toml")),
        }
    );

    let delete_cup =
        Cli::try_parse_from(["vd-cli", "cup", "delete-cup", "2026-demo"]).expect("cup delete-cup");
    let Commands::Cup(cup_cmd) = delete_cup.command else {
        panic!("expected Cup command");
    };
    assert_eq!(
        cup_cmd.command,
        CupCommand::DeleteCup {
            cup_id: "2026-demo".to_owned(),
            yes: false,
            firebase_url: None,
            auth_file: None,
            config: None,
        }
    );
}

#[test]
fn clap_parses_auth_login_and_rejects_hosting_api_key_conflict() {
    let login = Cli::try_parse_from([
        "vd-cli",
        "auth",
        "login",
        "--hosting-url",
        "https://cup.example.com",
        "--email",
        "director@example.com",
        "--password-env",
        "DIRECTOR_PW",
        "--auth-file",
        "auth.json",
        "--config",
        "vd-cli.toml",
    ])
    .expect("auth login");
    let Commands::Auth(AuthArgs { command: login_cmd }) = login.command else {
        panic!("expected Auth command");
    };
    assert_eq!(
        login_cmd,
        AuthCommand::Login {
            hosting_url: Some("https://cup.example.com".to_owned()),
            api_key: None,
            email: Some("director@example.com".to_owned()),
            password_env: Some("DIRECTOR_PW".to_owned()),
            auth_file: Some(PathBuf::from("auth.json")),
            config: Some(PathBuf::from("vd-cli.toml")),
        }
    );
    let conflict = Cli::try_parse_from([
        "vd-cli",
        "auth",
        "login",
        "--hosting-url",
        "https://cup.example.com",
        "--api-key",
        "key-123",
    ]);
    assert!(conflict.is_err());
}

#[test]
fn clap_parses_auth_status_logout_and_live_clear() {
    let status = Cli::try_parse_from(["vd-cli", "auth", "status", "--auth-file", "auth.json"])
        .expect("auth status");
    assert!(matches!(
        status.command,
        Commands::Auth(AuthArgs {
            command: AuthCommand::Status {
                auth_file: Some(p),
                config: None,
            }
        }) if p == std::path::Path::new("auth.json")
    ));

    let logout = Cli::try_parse_from(["vd-cli", "auth", "logout"]).expect("auth logout");
    assert!(matches!(
        logout.command,
        Commands::Auth(AuthArgs {
            command: AuthCommand::Logout {
                auth_file: None,
                config: None,
            }
        })
    ));

    let clear = Cli::try_parse_from([
        "vd-cli",
        "live",
        "clear",
        "--firebase-url",
        "https://cup.firebaseio.com",
        "--auth-file",
        "auth.json",
        "--config",
        "vd-cli.toml",
    ])
    .expect("live clear");
    let Commands::Live(LiveArgs { command: clear_cmd }) = clear.command else {
        panic!("expected Live command");
    };
    assert_eq!(
        clear_cmd,
        LiveCommand::Clear {
            firebase_url: Some("https://cup.firebaseio.com".to_owned()),
            auth_file: Some(PathBuf::from("auth.json")),
            config: Some(PathBuf::from("vd-cli.toml")),
        }
    );
}

#[test]
fn is_loopback_firebase_url_detects_emulator_hosts() {
    assert!(is_loopback_firebase_url("http://127.0.0.1:9005?ns=demo"));
    assert!(is_loopback_firebase_url("http://localhost:9005?ns=demo"));
    assert!(is_loopback_firebase_url("http://[::1]:9005?ns=demo"));
    assert!(is_loopback_firebase_url("https://LOCALHOST:9005"));
    assert!(!is_loopback_firebase_url("https://my-cup.firebaseio.com"));
    assert!(!is_loopback_firebase_url(
        "https://my-cup.europe-west1.firebasedatabase.app"
    ));
    assert!(!is_loopback_firebase_url("not-a-url"));
}

#[test]
fn resolve_auth_file_path_respects_precedence() {
    let cli = PathBuf::from("cli.json");
    let toml = PathBuf::from("toml.json");
    let default = PathBuf::from("default.json");

    assert_eq!(
        resolve_auth_file_path(
            Some(&cli),
            Some("env.json"),
            Some(&toml),
            Some(default.clone())
        ),
        Some(cli)
    );
    assert_eq!(
        resolve_auth_file_path(
            None,
            Some("  env.json  "),
            Some(&toml),
            Some(default.clone())
        ),
        Some(PathBuf::from("env.json"))
    );
    assert_eq!(
        resolve_auth_file_path(None, Some("   "), Some(&toml), Some(default.clone())),
        Some(toml)
    );
    assert_eq!(
        resolve_auth_file_path(None, None, None, Some(default.clone())),
        Some(default)
    );
    assert_eq!(resolve_auth_file_path(None, None, None, None), None);
}

fn sample_stored_auth() -> StoredFirebaseAuth {
    StoredFirebaseAuth {
        schema_version: 1,
        api_key: "stored-api-key".to_owned(),
        email: "director@example.com".to_owned(),
        local_id: "uid-1".to_owned(),
        refresh_token: "stored-refresh".to_owned(),
        id_token: Some("stored-id-token".to_owned()),
        expires_at_micros: Some(UnixMicros::from_micros(9_000_000_000)),
        hosting_url: None,
        database_url: None,
    }
}

#[test]
fn resolve_firebase_auth_source_static_and_env_refresh_precedence() {
    let stored = sample_stored_auth();
    let store_path = PathBuf::from("auth.json");

    let static_src = resolve_firebase_auth_source(&AuthResolutionInputs {
        firebase_url: Some("https://cup.firebaseio.com".to_owned()),
        explicit_cli_auth_file: true,
        static_token: Some("owner".to_owned()),
        refresh_token: Some("env-refresh".to_owned()),
        api_key: Some("env-key".to_owned()),
        stored_auth: Some(stored.clone()),
        auth_file_path: Some(store_path.clone()),
    });
    assert_eq!(
        static_src,
        FirebaseAuthSource::StaticToken("owner".to_owned())
    );

    let env_refresh = resolve_firebase_auth_source(&AuthResolutionInputs {
        firebase_url: Some("https://cup.firebaseio.com".to_owned()),
        explicit_cli_auth_file: false,
        static_token: Some("   ".to_owned()),
        refresh_token: Some("env-refresh".to_owned()),
        api_key: Some("env-key".to_owned()),
        stored_auth: Some(stored),
        auth_file_path: Some(store_path),
    });
    let FirebaseAuthSource::RefreshToken(cfg) = env_refresh else {
        panic!("expected env RefreshToken");
    };
    assert_eq!(cfg.api_key, "env-key");
    assert_eq!(cfg.refresh_token, "env-refresh");
    assert_eq!(cfg.persist_path, None);
    assert_eq!(cfg.secure_token_base_url, DEFAULT_SECURE_TOKEN_BASE);
    assert_eq!(cfg.refresh_margin, DEFAULT_TOKEN_REFRESH_MARGIN);
}

#[test]
fn resolve_firebase_auth_source_stored_and_loopback_guard() {
    let stored = sample_stored_auth();
    let store_path = PathBuf::from("auth.json");

    let stored_prod = resolve_firebase_auth_source(&AuthResolutionInputs {
        firebase_url: Some("https://cup.firebaseio.com".to_owned()),
        explicit_cli_auth_file: false,
        static_token: None,
        refresh_token: Some("env-refresh-without-key".to_owned()),
        api_key: None,
        stored_auth: Some(stored.clone()),
        auth_file_path: Some(store_path.clone()),
    });
    let FirebaseAuthSource::RefreshToken(prod_cfg) = stored_prod else {
        panic!("expected stored RefreshToken");
    };
    assert_eq!(prod_cfg.persist_path.as_deref(), Some(store_path.as_path()));
    assert_eq!(prod_cfg.email.as_deref(), Some("director@example.com"));
    assert!(prod_cfg.cached_id_token.is_some());

    let loopback_blocked = resolve_firebase_auth_source(&AuthResolutionInputs {
        firebase_url: Some("http://127.0.0.1:9005?ns=demo".to_owned()),
        explicit_cli_auth_file: false,
        stored_auth: Some(stored.clone()),
        auth_file_path: Some(store_path.clone()),
        ..AuthResolutionInputs::default()
    });
    assert_eq!(loopback_blocked, FirebaseAuthSource::None);

    let loopback_explicit = resolve_firebase_auth_source(&AuthResolutionInputs {
        firebase_url: Some("http://127.0.0.1:9005?ns=demo".to_owned()),
        explicit_cli_auth_file: true,
        stored_auth: Some(stored),
        auth_file_path: Some(store_path),
        ..AuthResolutionInputs::default()
    });
    assert!(matches!(
        loopback_explicit,
        FirebaseAuthSource::RefreshToken(_)
    ));
}

#[test]
fn auth_resolution_inputs_debug_redacts_secrets() {
    let dbg = format!(
        "{:?}",
        AuthResolutionInputs {
            firebase_url: None,
            explicit_cli_auth_file: false,
            static_token: Some("SECRET_STATIC".to_owned()),
            refresh_token: Some("SECRET_REFRESH".to_owned()),
            api_key: Some("SECRET_API_KEY".to_owned()),
            stored_auth: None,
            auth_file_path: None,
        }
    );
    assert!(!dbg.contains("SECRET_STATIC"));
    assert!(!dbg.contains("SECRET_REFRESH"));
    assert!(!dbg.contains("SECRET_API_KEY"));
}

#[test]
fn clap_and_merge_handle_no_firebase_and_replay_firebase_flags() {
    let run_parsed = Cli::try_parse_from(["vd-cli", "run", "--no-firebase"])
        .expect("run --no-firebase should parse");
    let Commands::Run(run_args) = run_parsed.command else {
        panic!("expected Run command");
    };
    assert!(run_args.no_firebase);
    let mut base = CliConfig::default();
    base.sinks.firebase_url = Some("https://toml.firebaseio.com".to_owned());
    let merged_run = merge_run_config(base.clone(), &run_args).expect("merge run");
    assert_eq!(merged_run.firebase_url, None);

    let resume_parsed = Cli::try_parse_from(["vd-cli", "resume", "cp.json", "--no-firebase"])
        .expect("resume --no-firebase should parse");
    let Commands::Resume(resume_args) = resume_parsed.command else {
        panic!("expected Resume command");
    };
    assert!(resume_args.no_firebase);
    let merged_resume = merge_resume_config(base, &resume_args).expect("merge resume");
    assert_eq!(merged_resume.firebase_url, None);

    let replay_parsed = Cli::try_parse_from(["vd-cli", "replay", "capture.jsonl", "--firebase"])
        .expect("replay --firebase should parse");
    let Commands::Replay(replay_args) = replay_parsed.command else {
        panic!("expected Replay command");
    };
    assert!(replay_args.firebase);
}

#[test]
fn clap_rejects_firebase_flag_conflicts() {
    assert!(
        Cli::try_parse_from([
            "vd-cli",
            "run",
            "--no-firebase",
            "--firebase-url",
            "https://explicit.firebaseio.com",
        ])
        .is_err()
    );
    assert!(
        Cli::try_parse_from([
            "vd-cli",
            "resume",
            "cp.json",
            "--no-firebase",
            "--firebase-url",
            "https://explicit.firebaseio.com",
        ])
        .is_err()
    );
    assert!(
        Cli::try_parse_from([
            "vd-cli",
            "replay",
            "capture.jsonl",
            "--firebase",
            "--firebase-url",
            "https://explicit.firebaseio.com",
        ])
        .is_err()
    );
}

#[test]
fn select_effective_firebase_url_covers_all_modes() {
    let explicit = Some("https://explicit.firebaseio.com");
    let stored = Some("https://stored.firebaseio.com");

    // --no-firebase overrides both explicit config and stored URL.
    assert_eq!(
        select_effective_firebase_url(explicit, stored, true, true),
        None
    );
    assert_eq!(
        select_effective_firebase_url(None, stored, true, true),
        None
    );

    // Explicit URL beats stored URL across auto and non-auto modes.
    assert_eq!(
        select_effective_firebase_url(explicit, stored, false, true).as_deref(),
        explicit
    );
    assert_eq!(
        select_effective_firebase_url(explicit, stored, false, false).as_deref(),
        explicit
    );

    // Auto mode (run, resume, replay --firebase, cup, live clear) uses stored URL.
    assert_eq!(
        select_effective_firebase_url(None, stored, false, true).as_deref(),
        stored
    );
    assert_eq!(
        select_effective_firebase_url(Some("   "), stored, false, true).as_deref(),
        stored
    );
    assert_eq!(
        select_effective_firebase_url(None, Some("   "), false, true),
        None
    );

    // Default replay (auto_from_stored = false) stays local-only when no explicit URL is set.
    assert_eq!(
        select_effective_firebase_url(None, stored, false, false),
        None
    );
}

#[test]
fn keepalive_config_defaults_and_run_override() {
    assert_eq!(DEFAULT_KEEPALIVE_MS, 5000);
    assert_eq!(resolve_keepalive_interval(0), None);
    assert_eq!(
        resolve_keepalive_interval(5000),
        Some(Duration::from_secs(5))
    );

    let toml_cfg = parse_cli_config_toml("[velocidrone]\nkeepalive_ms = 3000\n").expect("toml");
    assert_eq!(toml_cfg.velocidrone.keepalive_ms, 3000);

    let parsed_run = Cli::try_parse_from(["vd-cli", "run", "--keepalive-ms", "4000"])
        .expect("run --keepalive-ms");
    let Commands::Run(run_args) = parsed_run.command else {
        panic!("expected Run command");
    };
    assert_eq!(run_args.keepalive_ms, Some(4000));
    assert_eq!(
        merge_run_config(toml_cfg, &run_args)
            .expect("merge")
            .keepalive_interval,
        Some(Duration::from_millis(4000))
    );
}

#[test]
fn keepalive_capture_cli_and_starter_toml_defaults() {
    let parsed_capture = Cli::try_parse_from(["vd-cli", "capture"]).expect("capture defaults");
    let Commands::Capture(cap_args) = parsed_capture.command else {
        panic!("expected Capture command");
    };
    assert_eq!(cap_args.keepalive_ms, DEFAULT_KEEPALIVE_MS);

    let parsed_capture_off =
        Cli::try_parse_from(["vd-cli", "capture", "--keepalive-ms", "0"]).expect("capture off");
    let Commands::Capture(cap_off_args) = parsed_capture_off.command else {
        panic!("expected Capture command");
    };
    assert_eq!(resolve_keepalive_interval(cap_off_args.keepalive_ms), None);

    let starter_toml = render_starter_cli_toml();
    assert!(starter_toml.contains("keepalive_ms = 5000"));
    assert_eq!(
        parse_cli_config_toml(&starter_toml)
            .expect("starter toml parses")
            .velocidrone
            .keepalive_ms,
        5000
    );
}
