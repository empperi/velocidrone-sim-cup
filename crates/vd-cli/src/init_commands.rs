//! Pure starter template renderers and command runner for `vd-cli init`.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::Context;
use vd_sinks::validate_rtdb_slug;
use vd_types::CupConfig;

use crate::cli::InitArgs;

const CLI_CONFIG_FILENAME: &str = "vd-cli.toml";
const CUP_CONFIG_FILENAME: &str = "cup-config.json";

const STARTER_CLI_TOML: &str = r#"# Starter vd-cli configuration file.
# Uncomment and customize any field you want to override from its default.

[event]
event_id = "round-01"
title = "Season Cup Round 1"
track_name = "TBD"
target_group_size = 4
heats_per_final = 5
points_table = [10, 8, 6, 4, 2]
tie_break_by_time_trial_rank = true

[velocidrone]
# url = "ws://192.168.1.100:60003/velocidrone"
port = 60003
retry_ms = 2000
keepalive_ms = 5000

[sinks]
local_ws_addr = "127.0.0.1:9000"
checkpoint_path = "session_checkpoint.json"
# export_path = "exports/round-01.json"
# firebase_url = "https://your-project-default-rtdb.firebaseio.com"
firebase_auth_env = "VD_FIREBASE_AUTH"
# firebase_api_key = "your-firebase-web-api-key"
# firebase_auth_file = "firebase-auth.json"
# cup_id = "2027-season"
"#;

/// Renders a generic commented starter `vd-cli.toml` matching [`crate::CliConfig`] fields.
pub fn render_starter_cli_toml() -> String {
    STARTER_CLI_TOML.to_owned()
}

/// Validates `cup_id` and renders a starter pretty-printed `cup-config.json` document.
pub fn render_starter_cup_config_json(cup_id: &str, cup_title: &str) -> anyhow::Result<String> {
    validate_rtdb_slug(cup_id)?;
    let config = CupConfig {
        cup_id: cup_id.to_owned(),
        title: cup_title.to_owned(),
        points_by_overall_rank: vec![25, 20, 16, 13, 11, 10, 9, 8, 7, 6, 5, 4, 3, 2, 1],
        participation_points: 2,
        drop_worst_n_races: 1,
        time_trial_first_bonus: 1,
        pilot_aliases: BTreeMap::new(),
    };
    let mut json =
        serde_json::to_string_pretty(&config).context("failed to serialize starter cup config")?;
    json.push('\n');
    Ok(json)
}

fn find_existing_targets(targets: &[PathBuf]) -> Vec<&Path> {
    targets
        .iter()
        .map(PathBuf::as_path)
        .filter(|path| path.exists())
        .collect()
}

fn format_existing_error(existing: &[&Path]) -> anyhow::Error {
    let list = existing
        .iter()
        .map(|path| path.display().to_string())
        .collect::<Vec<_>>()
        .join(", ");
    anyhow::anyhow!(
        "refusing to overwrite existing file(s): {list} (re-run with --force to overwrite)"
    )
}

/// Validates both starter templates and writes `vd-cli.toml` and `cup-config.json` into `args.dir`.
pub fn run_init_command(args: &InitArgs) -> anyhow::Result<()> {
    let cli_toml = render_starter_cli_toml();
    let cup_json = render_starter_cup_config_json(&args.cup_id, &args.cup_title)?;

    let cli_path = args.dir.join(CLI_CONFIG_FILENAME);
    let cup_path = args.dir.join(CUP_CONFIG_FILENAME);
    let targets = [cli_path.clone(), cup_path.clone()];
    let existing = find_existing_targets(&targets);
    if !args.force && !existing.is_empty() {
        return Err(format_existing_error(&existing));
    }

    fs::create_dir_all(&args.dir)
        .with_context(|| format!("failed to create directory {}", args.dir.display()))?;
    fs::write(&cli_path, cli_toml)
        .with_context(|| format!("failed to write {}", cli_path.display()))?;
    fs::write(&cup_path, cup_json)
        .with_context(|| format!("failed to write {}", cup_path.display()))?;

    println!("Created starter configuration files:");
    println!("  {}", cli_path.display());
    println!("  {}", cup_path.display());
    Ok(())
}
