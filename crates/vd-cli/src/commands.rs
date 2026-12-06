//! Thin async command shells for `vd-cli capture` and `vd-cli inspect`.

use std::path::Path;
use std::time::Duration;

use clap::Parser;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::sync::{mpsc, watch};
use tracing_subscriber::EnvFilter;
use vd_protocol::{
    CaptureConfig, CaptureNotification, RateMonitorConfig, inspect_capture_file,
    render_markdown_report, resolve_target_url, run_capture_session,
};
use vd_types::time::{Clock, SystemClock};

use crate::cli::{
    CaptureArgs, Cli, Commands, InspectArgs, default_capture_path, format_notification,
};

const MARKER_CHANNEL_CAPACITY: usize = 32;

/// Initializes tracing, parses CLI arguments from the environment, and runs the chosen subcommand.
pub async fn run_from_env() -> anyhow::Result<()> {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("warn"));
    let _ = tracing_subscriber::fmt().with_env_filter(filter).try_init();
    let cli = Cli::parse();
    run_command(cli.command).await
}

/// Dispatches a parsed [`Commands`] variant to its corresponding runner.
pub async fn run_command(command: Commands) -> anyhow::Result<()> {
    match command {
        Commands::Capture(args) => run_capture(args).await,
        Commands::Inspect(args) => run_inspect(args).await,
    }
}

/// Runs the interactive `vd-cli capture` session until `Ctrl+C` is pressed.
pub async fn run_capture(args: CaptureArgs) -> anyhow::Result<()> {
    let clock = SystemClock;
    let output_path = args
        .output
        .unwrap_or_else(|| default_capture_path(clock.now()));
    let target_url = resolve_target_url(args.url.as_deref(), args.port)?;
    let config = CaptureConfig {
        target_url,
        output_path,
        retry_interval: Duration::from_millis(args.retry_ms),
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
