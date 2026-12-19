//! Async command handlers for `vd-cli live` operations.

use std::path::Path;
use std::sync::Arc;

use vd_sinks::{FirebaseRtdbConfig, FirebaseRtdbPublisher};
use vd_types::time::SystemClock;

use crate::cli::{LiveArgs, LiveCommand};
use crate::config::{load_firebase_auth_source, load_or_default_cli_config};
use crate::cup_commands::resolve_publisher_firebase_url;

/// Dispatches a `vd-cli live` subcommand against Firebase RTDB.
pub async fn run_live_command(args: LiveArgs) -> anyhow::Result<()> {
    match args.command {
        LiveCommand::Clear {
            firebase_url,
            auth_file,
            config,
        } => {
            run_live_clear(
                firebase_url.as_deref(),
                auth_file.as_deref(),
                config.as_deref(),
            )
            .await
        }
    }
}

/// Resolves Firebase RTDB settings and deletes the `/live` subtree.
pub async fn run_live_clear(
    firebase_url_override: Option<&str>,
    auth_file: Option<&Path>,
    config_path: Option<&Path>,
) -> anyhow::Result<()> {
    let publisher = build_live_publisher(firebase_url_override, auth_file, config_path).await?;
    run_live_clear_with(&publisher).await
}

/// Deletes the `/live` subtree using an already-constructed [`FirebaseRtdbPublisher`].
pub async fn run_live_clear_with(publisher: &FirebaseRtdbPublisher) -> anyhow::Result<()> {
    publisher.delete_live_root().await?;
    println!("Cleared /live in Firebase RTDB.");
    Ok(())
}

async fn build_live_publisher(
    firebase_url_override: Option<&str>,
    auth_file: Option<&Path>,
    config_path: Option<&Path>,
) -> anyhow::Result<FirebaseRtdbPublisher> {
    let base = load_or_default_cli_config(config_path)?;
    let firebase_url =
        resolve_publisher_firebase_url(firebase_url_override, &base, auth_file).await?;
    let auth_source = load_firebase_auth_source(
        Some(&firebase_url),
        &base.sinks.firebase_auth_env,
        base.sinks.firebase_api_key.as_deref(),
        auth_file,
        base.sinks.firebase_auth_file.as_deref(),
    )?;
    let rtdb_config = FirebaseRtdbConfig::with_auth_source(firebase_url, auth_source)?;
    Ok(FirebaseRtdbPublisher::with_clock(
        rtdb_config,
        Arc::new(SystemClock),
    )?)
}
