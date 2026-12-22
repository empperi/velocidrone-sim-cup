//! Command-line interface, configuration, and command runners for `vd-cli`.

pub mod auth_commands;
pub mod cli;
pub mod commands;
pub mod config;
pub mod cup_commands;
pub mod init_commands;
pub mod live_commands;
pub mod session;
pub mod tui;

pub use auth_commands::{
    AuthLoginRequest, AuthStatusView, format_auth_status, login_and_store_auth, read_password_env,
    run_auth_command, run_auth_login_with, run_auth_logout_with, run_auth_status_with,
};
pub use cli::{
    AuthArgs, AuthCommand, CLI_VERSION, CaptureArgs, Cli, Commands, CupArgs, CupCommand, InitArgs,
    InspectArgs, LiveArgs, LiveCommand, ReplayArgs, ResumeArgs, RunArgs, default_capture_path,
    format_notification,
};
pub use commands::{
    run_capture, run_command, run_from_env, run_inspect, run_live, run_replay, run_resume,
};
pub use config::{
    AuthResolutionInputs, CliConfig, DEFAULT_KEEPALIVE_MS, EventSection, FIREBASE_API_KEY_ENV,
    FIREBASE_AUTH_FILE_ENV, FIREBASE_REFRESH_TOKEN_ENV, ResolvedReplayOptions,
    ResolvedResumeOptions, ResolvedRunOptions, SinksSection, VelocidroneSection,
    default_auth_store_path, default_export_path, is_loopback_firebase_url, load_cli_config_file,
    load_firebase_auth_source, load_or_default_cli_config, merge_replay_config,
    merge_resume_config, merge_run_config, parse_cli_config_toml, read_firebase_auth_env,
    resolve_auth_file_path, resolve_firebase_auth_source, resolve_firebase_url_from_auth_store,
    resolve_keepalive_interval, resolve_replay_speed, select_effective_firebase_url,
    to_event_config,
};
pub use cup_commands::{
    SeedSummary, derive_race_slug, discover_seed_cup_dirs, discover_seed_race_files,
    format_cups_list, is_delete_cup_confirmed, is_delete_race_confirmed, parse_cup_config_json,
    parse_event_result_json, resolve_cup_firebase_settings, run_cup_command,
    run_cup_delete_cup_with, run_cup_delete_race_with, run_cup_list, run_cup_publish_race,
    run_cup_seed, run_cup_upsert_config,
};
pub use init_commands::{
    render_starter_cli_toml, render_starter_cup_config_json, run_init_command,
};
pub use live_commands::{run_live_clear, run_live_clear_with, run_live_command};
pub use session::{
    ConnectionStatus, CupPublishTarget, SessionChannels, SessionHandles, SessionOutputs,
    SessionSnapshot, run_live_session, run_replay_session, run_resume_session,
    session_channel_pair,
};
pub use tui::{
    ActiveModal, HeatEditOutcome, HeatEditRow, PendingAction, TerminalGuard, TuiAction,
    TuiRenderModel, TuiUiState, build_heat_editor_rows, handle_key_event, hotkey_hints, render_tui,
    run_interactive_tui,
};
