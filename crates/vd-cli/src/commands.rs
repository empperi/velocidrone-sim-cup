//! Thin async command shells for `vd-cli` subcommands.

use std::future::Future;
use std::net::SocketAddr;
use std::path::Path;
use std::time::Duration;

use anyhow::Context;
use clap::Parser;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::sync::{mpsc, watch};
use tracing_subscriber::EnvFilter;
use vd_core::EventState;
use vd_protocol::{
    CaptureConfig, CaptureNotification, RateMonitorConfig, inspect_capture_file,
    render_markdown_report, resolve_target_url, run_capture_session,
};
use vd_types::time::{Clock, SystemClock};

use crate::auth_commands::run_auth_command;
use crate::cli::{
    CaptureArgs, Cli, Commands, InspectArgs, ReplayArgs, ResumeArgs, RunArgs, default_capture_path,
    format_notification,
};
use crate::config::{
    load_firebase_auth_source, load_or_default_cli_config, merge_replay_config,
    merge_resume_config, merge_run_config, resolve_firebase_url_from_auth_store,
    resolve_keepalive_interval, select_effective_firebase_url,
};
use crate::cup_commands::run_cup_command;
use crate::init_commands::run_init_command;
use crate::live_commands::run_live_command;
use crate::session::{
    SessionChannels, SessionSnapshot, run_live_session, run_replay_session, run_resume_session,
    session_channel_pair,
};
use crate::tui::run_interactive_tui;

const MARKER_CHANNEL_CAPACITY: usize = 32;

/// Parses CLI arguments from the environment and runs the chosen subcommand.
pub async fn run_from_env() -> anyhow::Result<()> {
    let cli = Cli::parse();
    run_command(cli.command).await
}

/// Dispatches a parsed [`Commands`] variant to its corresponding runner.
pub async fn run_command(command: Commands) -> anyhow::Result<()> {
    match command {
        Commands::Capture(args) => run_capture(args).await,
        Commands::Inspect(args) => run_inspect(args).await,
        Commands::Run(args) => run_live(args).await,
        Commands::Replay(args) => run_replay(args).await,
        Commands::Resume(args) => run_resume(args).await,
        Commands::Cup(args) => {
            init_console_tracing();
            run_cup_command(args).await
        }
        Commands::Auth(args) => {
            init_console_tracing();
            run_auth_command(args).await
        }
        Commands::Live(args) => {
            init_console_tracing();
            run_live_command(args).await
        }
        Commands::Init(args) => run_init_command(&args),
    }
}

/// Runs a live `vd-cli run` tournament event session until `Ctrl+C` or `[Q]`.
pub async fn run_live(args: RunArgs) -> anyhow::Result<()> {
    let base = load_or_default_cli_config(args.config.as_deref())?;
    let cli_auth_file = args.auth_file.clone();
    let toml_auth_file = base.sinks.firebase_auth_file.clone();
    let mut options = merge_run_config(base, &args)?;
    options.firebase_url = resolve_session_firebase_url(
        options.firebase_url,
        args.no_firebase,
        true,
        cli_auth_file.as_deref(),
        toml_auth_file.as_deref(),
    )
    .await?;
    options.firebase_auth_source = resolve_session_auth_source(
        options.firebase_url.as_deref(),
        &options.firebase_auth_env,
        options.firebase_api_key.as_deref(),
        cli_auth_file.as_deref(),
        toml_auth_file.as_deref(),
    )?;
    let headless = options.headless;
    init_session_tracing(headless);
    let local_ws_addr = options.local_ws_addr;
    let firebase_enabled = options.firebase_url.is_some();

    let state = run_session_mode(headless, local_ws_addr, firebase_enabled, move |channels| {
        run_live_session(options, SystemClock, None, channels)
    })
    .await?;
    print_session_summary(&state);
    Ok(())
}

/// Replays a `.jsonl` capture file through the tournament engine and local live server.
pub async fn run_replay(args: ReplayArgs) -> anyhow::Result<()> {
    let base = load_or_default_cli_config(args.config.as_deref())?;
    let cli_auth_file = args.auth_file.clone();
    let toml_auth_file = base.sinks.firebase_auth_file.clone();
    let mut options = merge_replay_config(base, &args)?;
    let firebase_url = resolve_session_firebase_url(
        options.firebase_url,
        false,
        args.firebase,
        cli_auth_file.as_deref(),
        toml_auth_file.as_deref(),
    )
    .await?;
    if args.firebase && firebase_url.is_none() {
        anyhow::bail!(
            "missing Firebase RTDB URL for --firebase: run 'vd-cli auth login --hosting-url <URL>' or pass --firebase-url <URL>"
        );
    }
    options.firebase_url = firebase_url;
    options.firebase_auth_source = resolve_session_auth_source(
        options.firebase_url.as_deref(),
        &options.firebase_auth_env,
        options.firebase_api_key.as_deref(),
        cli_auth_file.as_deref(),
        toml_auth_file.as_deref(),
    )?;
    let headless = options.headless;
    init_session_tracing(headless);
    let wait_on_eof = !headless;
    let local_ws_addr = options.local_ws_addr;
    let firebase_enabled = options.firebase_url.is_some();

    let state = run_session_mode(headless, local_ws_addr, firebase_enabled, move |channels| {
        run_replay_session(options, SystemClock, None, wait_on_eof, channels)
    })
    .await?;
    print_session_summary(&state);
    Ok(())
}

/// Restores an interrupted event from a checkpoint file and resumes live telemetry orchestration.
pub async fn run_resume(args: ResumeArgs) -> anyhow::Result<()> {
    let base = load_or_default_cli_config(args.config.as_deref())?;
    let cli_auth_file = args.auth_file.clone();
    let toml_auth_file = base.sinks.firebase_auth_file.clone();
    let mut options = merge_resume_config(base, &args)?;
    options.firebase_url = resolve_session_firebase_url(
        options.firebase_url,
        args.no_firebase,
        true,
        cli_auth_file.as_deref(),
        toml_auth_file.as_deref(),
    )
    .await?;
    options.firebase_auth_source = resolve_session_auth_source(
        options.firebase_url.as_deref(),
        &options.firebase_auth_env,
        options.firebase_api_key.as_deref(),
        cli_auth_file.as_deref(),
        toml_auth_file.as_deref(),
    )?;
    let headless = options.headless;
    init_session_tracing(headless);
    let local_ws_addr = options.local_ws_addr;
    let firebase_enabled = options.firebase_url.is_some();

    let state = run_session_mode(headless, local_ws_addr, firebase_enabled, move |channels| {
        run_resume_session(options, SystemClock, channels)
    })
    .await?;
    print_session_summary(&state);
    Ok(())
}

async fn resolve_session_firebase_url(
    current_url: Option<String>,
    disable_firebase: bool,
    auto_from_stored: bool,
    cli_auth_file: Option<&Path>,
    toml_auth_file: Option<&Path>,
) -> anyhow::Result<Option<String>> {
    if disable_firebase {
        return Ok(None);
    }
    if current_url.is_some() || !auto_from_stored {
        return Ok(current_url);
    }
    let stored_url = resolve_firebase_url_from_auth_store(cli_auth_file, toml_auth_file).await?;
    Ok(select_effective_firebase_url(
        current_url.as_deref(),
        stored_url.as_deref(),
        disable_firebase,
        auto_from_stored,
    ))
}

fn resolve_session_auth_source(
    firebase_url: Option<&str>,
    auth_env: &str,
    toml_api_key: Option<&str>,
    cli_auth_file: Option<&Path>,
    toml_auth_file: Option<&Path>,
) -> anyhow::Result<vd_sinks::FirebaseAuthSource> {
    if firebase_url.is_none() {
        return Ok(vd_sinks::FirebaseAuthSource::None);
    }
    load_firebase_auth_source(
        firebase_url,
        auth_env,
        toml_api_key,
        cli_auth_file,
        toml_auth_file,
    )
}

/// Runs the interactive `vd-cli capture` session until `Ctrl+C` is pressed.
pub async fn run_capture(args: CaptureArgs) -> anyhow::Result<()> {
    init_console_tracing();
    let clock = SystemClock;
    let output_path = args
        .output
        .unwrap_or_else(|| default_capture_path(clock.now()));
    let target_url = resolve_target_url(args.url.as_deref(), args.port)?;
    let config = CaptureConfig {
        target_url,
        output_path,
        retry_interval: Duration::from_millis(args.retry_ms),
        keepalive_interval: resolve_keepalive_interval(args.keepalive_ms),
        initial_note: args.note,
        cli_version: env!("CARGO_PKG_VERSION").to_owned(),
        rate_config: RateMonitorConfig::default(),
    };

    let (marker_tx, marker_rx) = mpsc::channel(MARKER_CHANNEL_CAPACITY);
    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let (notify_tx, notify_rx) = mpsc::unbounded_channel();

    let stdin_handle = tokio::spawn(read_stdin_markers(marker_tx));
    let printer_handle = tokio::spawn(print_notifications(notify_rx, args.verbose));
    let signal_handle = tokio::spawn(wait_for_ctrl_c(shutdown_tx));

    let session_result =
        run_capture_session(config, clock, marker_rx, shutdown_rx, notify_tx).await;

    signal_handle.abort();
    stdin_handle.abort();
    let _ = printer_handle.await;

    let _summary = session_result?;
    Ok(())
}

/// Runs the offline `vd-cli inspect` analyzer, printing the report and writing `--dump-report`.
pub async fn run_inspect(args: InspectArgs) -> anyhow::Result<()> {
    init_console_tracing();
    let path = args.path;
    let report = tokio::task::spawn_blocking(move || inspect_capture_file(&path)).await??;
    let markdown = render_markdown_report(&report);
    println!("{markdown}");
    if let Some(dump_path) = args.dump_report {
        write_dump_report(&dump_path, &markdown).await?;
    }
    Ok(())
}

async fn write_dump_report(dump_path: &Path, markdown: &str) -> anyhow::Result<()> {
    if let Some(parent) = dump_path.parent().filter(|p| !p.as_os_str().is_empty()) {
        tokio::fs::create_dir_all(parent).await?;
    }
    tokio::fs::write(dump_path, markdown).await?;
    eprintln!("Wrote protocol report to {}", dump_path.display());
    Ok(())
}

async fn read_stdin_markers(marker_tx: mpsc::Sender<String>) {
    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        if !forward_trimmed_marker(&line, &marker_tx).await {
            return;
        }
    }
}

async fn forward_trimmed_marker(line: &str, marker_tx: &mpsc::Sender<String>) -> bool {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return true;
    }
    marker_tx.send(trimmed.to_owned()).await.is_ok()
}

async fn print_notifications(
    mut notify_rx: mpsc::UnboundedReceiver<CaptureNotification>,
    verbose: bool,
) {
    while let Some(notification) = notify_rx.recv().await {
        if let Some(line) = format_notification(&notification, verbose) {
            println!("{line}");
        }
    }
}

async fn wait_for_ctrl_c(shutdown_tx: watch::Sender<bool>) {
    if let Err(err) = tokio::signal::ctrl_c().await {
        tracing::warn!(error = %err, "failed to listen for Ctrl+C");
        return;
    }
    let _ = shutdown_tx.send(true);
}

async fn run_session_mode<F, Fut>(
    headless: bool,
    local_ws_addr: SocketAddr,
    firebase_enabled: bool,
    run_fn: F,
) -> anyhow::Result<EventState>
where
    F: FnOnce(SessionChannels) -> Fut + Send + 'static,
    Fut: Future<Output = anyhow::Result<EventState>> + Send + 'static,
{
    if headless {
        return run_headless_with_signals(local_ws_addr, firebase_enabled, run_fn).await;
    }
    run_tui_with_session(local_ws_addr, firebase_enabled, run_fn).await
}

async fn run_tui_with_session<F, Fut>(
    local_ws_addr: SocketAddr,
    firebase_enabled: bool,
    run_fn: F,
) -> anyhow::Result<EventState>
where
    F: FnOnce(SessionChannels) -> Fut + Send + 'static,
    Fut: Future<Output = anyhow::Result<EventState>> + Send + 'static,
{
    let (handles, channels) = session_channel_pair(local_ws_addr, firebase_enabled, None);
    let fallback_shutdown = handles.shutdown_tx.clone();
    let session_handle = tokio::spawn(run_fn(channels));

    let tui_result =
        run_interactive_tui(handles.snapshot_rx, handles.cmd_tx, handles.shutdown_tx).await;
    let _ = fallback_shutdown.send(true);
    let session_result = session_handle.await.context("session task panicked")?;
    let state = session_result?;
    tui_result?;
    Ok(state)
}

async fn run_headless_with_signals<F, Fut>(
    local_ws_addr: SocketAddr,
    firebase_enabled: bool,
    run_fn: F,
) -> anyhow::Result<EventState>
where
    F: FnOnce(SessionChannels) -> Fut,
    Fut: Future<Output = anyhow::Result<EventState>>,
{
    let (handles, channels) = session_channel_pair(local_ws_addr, firebase_enabled, None);
    let _cmd_tx = handles.cmd_tx;
    let signal_handle = tokio::spawn(wait_for_ctrl_c(handles.shutdown_tx));
    let logger_handle = tokio::spawn(log_headless_snapshots(handles.snapshot_rx));

    let result = run_fn(channels).await;

    signal_handle.abort();
    let _ = logger_handle.await;
    result
}

async fn log_headless_snapshots(mut snapshot_rx: watch::Receiver<SessionSnapshot>) {
    let mut last_logged: Option<String> = None;
    while snapshot_rx.changed().await.is_ok() {
        let latest = snapshot_rx.borrow_and_update().recent_logs.last().cloned();
        if latest != last_logged
            && let Some(line) = &latest
        {
            println!("{line}");
            last_logged = latest;
        }
    }
}

fn print_session_summary(state: &EventState) {
    println!(
        "Session complete: event={} track={} phase={:?} time_trial_pilots={}",
        state.config.event_id,
        state.config.track_name,
        state.phase,
        state.time_trials.len()
    );
}

fn default_env_filter() -> EnvFilter {
    EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("warn"))
}

fn init_console_tracing() {
    let _ = tracing_subscriber::fmt()
        .with_env_filter(default_env_filter())
        .try_init();
}

fn init_session_tracing(headless: bool) {
    if headless {
        init_console_tracing();
        return;
    }
    init_tui_tracing();
}

fn init_tui_tracing() {
    if let Some(file) = open_tui_log_file() {
        let _ = tracing_subscriber::fmt()
            .with_env_filter(default_env_filter())
            .with_ansi(false)
            .with_writer(std::sync::Mutex::new(file))
            .try_init();
        return;
    }
    // Suppress console tracing in interactive TUI mode so raw logs never corrupt the alternate screen.
    let _ = tracing_subscriber::fmt()
        .with_env_filter(default_env_filter())
        .with_writer(std::io::sink)
        .try_init();
}

fn open_tui_log_file() -> Option<std::fs::File> {
    let path = std::env::var_os("VD_LOG_FILE").filter(|value| !value.is_empty())?;
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .ok()
}
