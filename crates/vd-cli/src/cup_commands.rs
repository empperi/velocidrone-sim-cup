//! Pure helpers and async command handlers for `vd-cli cup` management operations.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::Context;
use vd_sinks::{FirebaseRtdbConfig, FirebaseRtdbPublisher, RtdbCupRecord, validate_rtdb_slug};
use vd_types::{CupConfig, EventResult};

use crate::cli::{CupArgs, CupCommand};
use crate::config::{CliConfig, load_or_default_cli_config, read_firebase_auth_env};

/// Summary of cups and race results uploaded during `vd-cli cup seed`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SeedSummary {
    /// Number of `cup-config.json` documents uploaded.
    pub cups_uploaded: usize,
    /// Number of race `EventResult` JSON documents uploaded.
    pub races_uploaded: usize,
}

/// Resolves the Firebase RTDB URL and auth env variable name from CLI override and TOML config.
pub fn resolve_cup_firebase_settings(
    firebase_url_override: Option<&str>,
    base: &CliConfig,
) -> anyhow::Result<(String, String)> {
    let url = firebase_url_override
        .map(str::to_owned)
        .or_else(|| base.sinks.firebase_url.clone())
        .ok_or_else(|| {
            anyhow::anyhow!(
                "missing Firebase RTDB URL: pass --firebase-url or set [sinks].firebase_url"
            )
        })?;
    Ok((url, base.sinks.firebase_auth_env.clone()))
}

/// Parses and validates a `cup-config.json` document.
pub fn parse_cup_config_json(raw: &str) -> anyhow::Result<CupConfig> {
    let config: CupConfig = serde_json::from_str(raw).context("failed to parse cup-config.json")?;
    validate_rtdb_slug(&config.cup_id)?;
    Ok(config)
}

/// Parses an exported `EventResult` JSON document.
pub fn parse_event_result_json(raw: &str) -> anyhow::Result<EventResult> {
    serde_json::from_str(raw).context("failed to parse EventResult JSON")
}

/// Resolves and validates the target race slug from an optional override or `result.event.event_id`.
pub fn derive_race_slug(explicit: Option<&str>, result: &EventResult) -> anyhow::Result<String> {
    let slug = explicit.unwrap_or(&result.event.event_id);
    validate_rtdb_slug(slug)?;
    Ok(slug.to_owned())
}

/// Discovers subdirectories under `cups_dir` containing `cup-config.json`, sorted deterministically.
pub fn discover_seed_cup_dirs(cups_dir: &Path) -> anyhow::Result<Vec<PathBuf>> {
    let entries = std::fs::read_dir(cups_dir)
        .with_context(|| format!("failed to read cups directory {}", cups_dir.display()))?;
    let mut dirs = Vec::new();
    for entry in entries {
        let path = entry?.path();
        if path.is_dir() && path.join("cup-config.json").is_file() {
            dirs.push(path);
        }
    }
    dirs.sort();
    Ok(dirs)
}

/// Discovers `<cup_dir>/races/*.json` files and validated race slugs, sorted deterministically.
pub fn discover_seed_race_files(cup_dir: &Path) -> anyhow::Result<Vec<(String, PathBuf)>> {
    let races_dir = cup_dir.join("races");
    if !races_dir.exists() {
        return Ok(Vec::new());
    }
    let entries = std::fs::read_dir(&races_dir)
        .with_context(|| format!("failed to read races directory {}", races_dir.display()))?;
    let mut files = Vec::new();
    for entry in entries {
        if let Some(item) = extract_race_file_entry(entry?.path())? {
            files.push(item);
        }
    }
    files.sort_by(|left, right| left.0.cmp(&right.0));
    Ok(files)
}

fn extract_race_file_entry(path: PathBuf) -> anyhow::Result<Option<(String, PathBuf)>> {
    let is_json = path.is_file() && path.extension().is_some_and(|ext| ext == "json");
    if !is_json {
        return Ok(None);
    }
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .ok_or_else(|| anyhow::anyhow!("invalid UTF-8 race filename: {}", path.display()))?;
    validate_rtdb_slug(stem)?;
    Ok(Some((stem.to_owned(), path)))
}

/// Formats a deterministic human-readable summary of cups stored in Firebase RTDB.
pub fn format_cups_list(cups: &BTreeMap<String, RtdbCupRecord>) -> String {
    if cups.is_empty() {
        return "No cups found in Firebase RTDB.".to_owned();
    }
    cups.iter()
        .map(|(cup_id, record)| format_single_cup_line(cup_id, record))
        .collect::<Vec<_>>()
        .join("\n")
}

fn format_single_cup_line(cup_id: &str, record: &RtdbCupRecord) -> String {
    let count = record.races.len();
    let label = if count == 1 { "race" } else { "races" };
    if count == 0 {
        return format!("{cup_id}: {} (0 races)", record.config.title);
    }
    let slugs: Vec<&str> = record.races.keys().map(String::as_str).collect();
    format!(
        "{cup_id}: {} ({count} {label}: {})",
        record.config.title,
        slugs.join(", ")
    )
}

/// Executes a `vd-cli cup` subcommand against Firebase RTDB.
pub async fn run_cup_command(args: CupArgs) -> anyhow::Result<()> {
    match args.command {
        CupCommand::UpsertConfig {
            file,
            firebase_url,
            config,
        } => handle_upsert_config(&file, firebase_url.as_deref(), config.as_deref()).await,
        CupCommand::PublishRace {
            file,
            cup_id,
            race_slug,
            firebase_url,
            config,
        } => {
            handle_publish_race(
                &file,
                &cup_id,
                race_slug.as_deref(),
                firebase_url.as_deref(),
                config.as_deref(),
            )
            .await
        }
        CupCommand::Seed {
            cups_dir,
            firebase_url,
            config,
        } => handle_seed(&cups_dir, firebase_url.as_deref(), config.as_deref()).await,
        CupCommand::List {
            firebase_url,
            config,
        } => handle_list(firebase_url.as_deref(), config.as_deref()).await,
    }
}

async fn handle_upsert_config(
    file: &Path,
    firebase_url: Option<&str>,
    config_path: Option<&Path>,
) -> anyhow::Result<()> {
    let publisher = build_cup_publisher(firebase_url, config_path)?;
    let uploaded = run_cup_upsert_config(file, &publisher).await?;
    println!(
        "Upserted cup config `{}` ({})",
        uploaded.cup_id, uploaded.title
    );
    Ok(())
}

async fn handle_publish_race(
    file: &Path,
    cup_id: &str,
    race_slug: Option<&str>,
    firebase_url: Option<&str>,
    config_path: Option<&Path>,
) -> anyhow::Result<()> {
    let publisher = build_cup_publisher(firebase_url, config_path)?;
    let slug = run_cup_publish_race(file, cup_id, race_slug, &publisher).await?;
    println!("Published race `{slug}` to cup `{cup_id}`");
    Ok(())
}

async fn handle_seed(
    cups_dir: &Path,
    firebase_url: Option<&str>,
    config_path: Option<&Path>,
) -> anyhow::Result<()> {
    let publisher = build_cup_publisher(firebase_url, config_path)?;
    let summary = run_cup_seed(cups_dir, &publisher).await?;
    println!(
        "Seeded {} cup(s) and {} race(s) from {}",
        summary.cups_uploaded,
        summary.races_uploaded,
        cups_dir.display()
    );
    Ok(())
}

async fn handle_list(firebase_url: Option<&str>, config_path: Option<&Path>) -> anyhow::Result<()> {
    let publisher = build_cup_publisher(firebase_url, config_path)?;
    let formatted = run_cup_list(&publisher).await?;
    println!("{formatted}");
    Ok(())
}

fn build_cup_publisher(
    firebase_url_override: Option<&str>,
    config_path: Option<&Path>,
) -> anyhow::Result<FirebaseRtdbPublisher> {
    let base = load_or_default_cli_config(config_path)?;
    let (firebase_url, auth_env) = resolve_cup_firebase_settings(firebase_url_override, &base)?;
    let auth_token = read_firebase_auth_env(&auth_env);
    let rtdb_config = FirebaseRtdbConfig::new(firebase_url, auth_token)?;
    Ok(FirebaseRtdbPublisher::new(rtdb_config)?)
}

/// Reads and uploads a `cup-config.json` file to `/cups/<cupId>/config.json`.
pub async fn run_cup_upsert_config(
    file: &Path,
    publisher: &FirebaseRtdbPublisher,
) -> anyhow::Result<CupConfig> {
    let raw = tokio::fs::read_to_string(file)
        .await
        .with_context(|| format!("failed to read {}", file.display()))?;
    let config = parse_cup_config_json(&raw)?;
    publisher.put_cup_config(&config).await?;
    Ok(config)
}

/// Reads and uploads an `EventResult` JSON file to `/cups/<cupId>/races/<raceSlug>.json`.
pub async fn run_cup_publish_race(
    file: &Path,
    cup_id: &str,
    race_slug: Option<&str>,
    publisher: &FirebaseRtdbPublisher,
) -> anyhow::Result<String> {
    validate_rtdb_slug(cup_id)?;
    let raw = tokio::fs::read_to_string(file)
        .await
        .with_context(|| format!("failed to read {}", file.display()))?;
    let result = parse_event_result_json(&raw)?;
    let slug = derive_race_slug(race_slug, &result)?;
    publisher.put_cup_race(cup_id, &slug, &result).await?;
    Ok(slug)
}

/// Walks `<cups_dir>/<cupId>` in sorted order and uploads `cup-config.json` and `races/*.json`.
pub async fn run_cup_seed(
    cups_dir: &Path,
    publisher: &FirebaseRtdbPublisher,
) -> anyhow::Result<SeedSummary> {
    let cup_dirs = discover_seed_cup_dirs(cups_dir)?;
    let mut summary = SeedSummary::default();
    for cup_dir in cup_dirs {
        let race_count = seed_single_cup_dir(&cup_dir, publisher).await?;
        summary.cups_uploaded += 1;
        summary.races_uploaded += race_count;
    }
    Ok(summary)
}

async fn seed_single_cup_dir(
    cup_dir: &Path,
    publisher: &FirebaseRtdbPublisher,
) -> anyhow::Result<usize> {
    let config_path = cup_dir.join("cup-config.json");
    let config = run_cup_upsert_config(&config_path, publisher).await?;
    let race_files = discover_seed_race_files(cup_dir)?;
    for (slug, race_path) in &race_files {
        run_cup_publish_race(race_path, &config.cup_id, Some(slug), publisher).await?;
    }
    Ok(race_files.len())
}

/// Fetches `/cups.json` from Firebase RTDB and formats a deterministic human-readable summary.
pub async fn run_cup_list(publisher: &FirebaseRtdbPublisher) -> anyhow::Result<String> {
    let cups = publisher.fetch_cups_snapshot().await?;
    Ok(format_cups_list(&cups))
}
