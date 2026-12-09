//! Command-line interface, configuration, and command runners for `vd-cli`.

pub mod cli;
pub mod commands;
pub mod config;
pub mod cup_commands;
pub mod session;
pub mod tui;

pub use cli::{
    CaptureArgs, Cli, Commands, CupArgs, CupCommand, InspectArgs, ReplayArgs, ResumeArgs, RunArgs,
    default_capture_path, format_notification,
};
pub use commands::{
    run_capture, run_command, run_from_env, run_inspect, run_live, run_replay, run_resume,
};
pub use config::{
    CliConfig, EventSection, ResolvedReplayOptions, ResolvedResumeOptions, ResolvedRunOptions,
    SinksSection, VelocidroneSection, default_export_path, load_cli_config_file,
    load_or_default_cli_config, merge_replay_config, merge_resume_config, merge_run_config,
    parse_cli_config_toml, read_firebase_auth_env, resolve_replay_speed, to_event_config,
};
pub use cup_commands::{
    SeedSummary, derive_race_slug, discover_seed_cup_dirs, discover_seed_race_files,
    format_cups_list, parse_cup_config_json, parse_event_result_json,
    resolve_cup_firebase_settings, run_cup_command, run_cup_list, run_cup_publish_race,
    run_cup_seed, run_cup_upsert_config,
};
pub use session::{
    ConnectionStatus, CupPublishTarget, SessionChannels, SessionHandles, SessionOutputs,
    SessionSnapshot, run_live_session, run_replay_session, run_resume_session,
    session_channel_pair,
};
pub use tui::{
    ActiveModal, PendingAction, TerminalGuard, TuiAction, TuiRenderModel, TuiUiState,
    handle_key_event, hotkey_hints, render_tui, run_interactive_tui,
};
