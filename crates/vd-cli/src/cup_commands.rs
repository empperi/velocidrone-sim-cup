//! Pure helpers and async command handlers for `vd-cli cup` management operations.

use std::collections::BTreeMap;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::Context;
use vd_sinks::{FirebaseRtdbConfig, FirebaseRtdbPublisher, RtdbCupRecord, validate_rtdb_slug};
use vd_types::time::SystemClock;
use vd_types::{CupConfig, EventResult};

use crate::cli::{CupArgs, CupCommand};
use crate::config::{
    CliConfig, load_firebase_auth_source, load_or_default_cli_config,
    resolve_firebase_url_from_auth_store, select_effective_firebase_url,
};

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
                "missing Firebase RTDB URL: pass --firebase-url <URL>, set [sinks].firebase_url, or run 'vd-cli auth login --hosting-url <URL>'"
            )
        })?;
    Ok((url, base.sinks.firebase_auth_env.clone()))
}

pub(crate) async fn resolve_publisher_firebase_url(
    firebase_url_override: Option<&str>,
    base: &CliConfig,
    cli_auth_file: Option<&Path>,
) -> anyhow::Result<String> {
    let explicit = firebase_url_override.or(base.sinks.firebase_url.as_deref());
    if let Some(url) = select_effective_firebase_url(explicit, None, false, false) {
        return Ok(url);
    }
    let stored = resolve_firebase_url_from_auth_store(
        cli_auth_file,
        base.sinks.firebase_auth_file.as_deref(),
    )
    .await?;
    select_effective_firebase_url(explicit, stored.as_deref(), false, true).ok_or_else(|| {
        anyhow::anyhow!(
            "missing Firebase RTDB URL: pass --firebase-url <URL>, set [sinks].firebase_url, or run 'vd-cli auth login --hosting-url <URL>'"
        )
    })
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

#[derive(Clone, Copy)]
struct CupTargetArgs<'a> {
    firebase_url: Option<&'a str>,
    auth_file: Option<&'a Path>,
    config_path: Option<&'a Path>,
}

fn extract_cup_target(command: &CupCommand) -> CupTargetArgs<'_> {
    match command {
        CupCommand::UpsertConfig {
            firebase_url,
            auth_file,
            config,
            ..
        }
        | CupCommand::PublishRace {
            firebase_url,
            auth_file,
            config,
            ..
        }
        | CupCommand::Seed {
            firebase_url,
            auth_file,
            config,
            ..
        }
        | CupCommand::List {
            firebase_url,
            auth_file,
            config,
        }
        | CupCommand::DeleteRace {
            firebase_url,
            auth_file,
            config,
            ..
        }
        | CupCommand::DeleteCup {
            firebase_url,
            auth_file,
            config,
            ..
        } => CupTargetArgs {
            firebase_url: firebase_url.as_deref(),
            auth_file: auth_file.as_deref(),
            config_path: config.as_deref(),
        },
    }
}

/// Executes a `vd-cli cup` subcommand against Firebase RTDB.
pub async fn run_cup_command(args: CupArgs) -> anyhow::Result<()> {
    let target = extract_cup_target(&args.command);
    match &args.command {
        CupCommand::UpsertConfig { file, .. } => handle_upsert_config(file, target).await,
        CupCommand::PublishRace {
            file,
            cup_id,
            race_slug,
            ..
        } => handle_publish_race(file, cup_id, race_slug.as_deref(), target).await,
        CupCommand::Seed { cups_dir, .. } => handle_seed(cups_dir, target).await,
        CupCommand::List { .. } => handle_list(target).await,
        CupCommand::DeleteRace {
            race_slug,
            cup_id,
            yes,
            ..
        } => handle_delete_race(cup_id, race_slug, *yes, target).await,
        CupCommand::DeleteCup { cup_id, yes, .. } => handle_delete_cup(cup_id, *yes, target).await,
    }
}

async fn handle_delete_race(
    cup_id: &str,
    race_slug: &str,
    yes: bool,
    target: CupTargetArgs<'_>,
) -> anyhow::Result<()> {
    validate_rtdb_slug(cup_id)?;
    validate_rtdb_slug(race_slug)?;
    let publisher = build_cup_publisher(target).await?;
    let prompt = format!(
        "WARNING: This will permanently delete /cups/{cup_id}/races/{race_slug} from Firebase RTDB.\n\
         Type 'yes' to confirm: "
    );
    let deleted = run_cup_delete_race_with(
        cup_id,
        race_slug,
        yes,
        || prompt_confirmation(&prompt),
        &publisher,
    )
    .await?;
    if deleted {
        println!("Deleted race `{race_slug}` from cup `{cup_id}`");
    } else {
        println!("Aborted: race `{race_slug}` in cup `{cup_id}` was not deleted.");
    }
    Ok(())
}

async fn handle_delete_cup(
    cup_id: &str,
    yes: bool,
    target: CupTargetArgs<'_>,
) -> anyhow::Result<()> {
    validate_rtdb_slug(cup_id)?;
    let publisher = build_cup_publisher(target).await?;
    let prompt = format!(
        "WARNING: This will permanently delete /cups/{cup_id} and ALL of its races from Firebase RTDB.\n\
         Type the cup ID `{cup_id}` to confirm: "
    );
    let deleted =
        run_cup_delete_cup_with(cup_id, yes, || prompt_confirmation(&prompt), &publisher).await?;
    if deleted {
        println!("Deleted cup `{cup_id}`");
    } else {
        println!("Aborted: cup `{cup_id}` was not deleted.");
    }
    Ok(())
}

fn prompt_confirmation(message: &str) -> anyhow::Result<String> {
    print!("{message}");
    io::stdout().flush().context("failed to flush stdout")?;
    let mut line = String::new();
    io::stdin()
        .read_line(&mut line)
        .context("failed to read confirmation from stdin")?;
    Ok(line)
}

async fn handle_upsert_config(file: &Path, target: CupTargetArgs<'_>) -> anyhow::Result<()> {
    let publisher = build_cup_publisher(target).await?;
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
    target: CupTargetArgs<'_>,
) -> anyhow::Result<()> {
    let publisher = build_cup_publisher(target).await?;
    let slug = run_cup_publish_race(file, cup_id, race_slug, &publisher).await?;
    println!("Published race `{slug}` to cup `{cup_id}`");
    Ok(())
}

async fn handle_seed(cups_dir: &Path, target: CupTargetArgs<'_>) -> anyhow::Result<()> {
    let publisher = build_cup_publisher(target).await?;
    let summary = run_cup_seed(cups_dir, &publisher).await?;
    println!(
        "Seeded {} cup(s) and {} race(s) from {}",
        summary.cups_uploaded,
        summary.races_uploaded,
        cups_dir.display()
    );
    Ok(())
}

async fn handle_list(target: CupTargetArgs<'_>) -> anyhow::Result<()> {
    let publisher = build_cup_publisher(target).await?;
    let formatted = run_cup_list(&publisher).await?;
    println!("{formatted}");
    Ok(())
}

async fn build_cup_publisher(target: CupTargetArgs<'_>) -> anyhow::Result<FirebaseRtdbPublisher> {
    let base = load_or_default_cli_config(target.config_path)?;
    let firebase_url =
        resolve_publisher_firebase_url(target.firebase_url, &base, target.auth_file).await?;
    let auth_source = load_firebase_auth_source(
        Some(&firebase_url),
        &base.sinks.firebase_auth_env,
        base.sinks.firebase_api_key.as_deref(),
        target.auth_file,
        base.sinks.firebase_auth_file.as_deref(),
    )?;
    let rtdb_config = FirebaseRtdbConfig::with_auth_source(firebase_url, auth_source)?;
    Ok(FirebaseRtdbPublisher::with_clock(
        rtdb_config,
        Arc::new(SystemClock),
    )?)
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

/// Returns `true` when trimmed ASCII-lowercased confirmation input equals `"yes"`.
pub fn is_delete_race_confirmed(input: &str) -> bool {
    input.trim().eq_ignore_ascii_case("yes")
}

/// Returns `true` when trimmed confirmation input matches `expected_cup_id` exactly.
pub fn is_delete_cup_confirmed(input: &str, expected_cup_id: &str) -> bool {
    input.trim() == expected_cup_id
}

/// Deletes `/cups/<cupId>/races/<raceSlug>.json` after `--yes` or an accepted confirmation prompt.
/// Returns `Ok(true)` when deleted and `Ok(false)` when aborted without issuing an HTTP request.
pub async fn run_cup_delete_race_with<F>(
    cup_id: &str,
    race_slug: &str,
    yes: bool,
    confirm_prompt: F,
    publisher: &FirebaseRtdbPublisher,
) -> anyhow::Result<bool>
where
    F: FnOnce() -> anyhow::Result<String>,
{
    validate_rtdb_slug(cup_id)?;
    validate_rtdb_slug(race_slug)?;
    let confirmed = yes || is_delete_race_confirmed(&confirm_prompt()?);
    if !confirmed {
        return Ok(false);
    }
    publisher.delete_cup_race(cup_id, race_slug).await?;
    Ok(true)
}

/// Deletes `/cups/<cupId>.json` after `--yes` or an accepted cup-ID confirmation prompt.
/// Returns `Ok(true)` when deleted and `Ok(false)` when aborted without issuing an HTTP request.
pub async fn run_cup_delete_cup_with<F>(
    cup_id: &str,
    yes: bool,
    confirm_prompt: F,
    publisher: &FirebaseRtdbPublisher,
) -> anyhow::Result<bool>
where
    F: FnOnce() -> anyhow::Result<String>,
{
    validate_rtdb_slug(cup_id)?;
    let confirmed = yes || is_delete_cup_confirmed(&confirm_prompt()?, cup_id);
    if !confirmed {
        return Ok(false);
    }
    publisher.delete_cup(cup_id).await?;
    Ok(true)
}
