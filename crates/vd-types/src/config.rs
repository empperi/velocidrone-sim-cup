//! Event and season Cup configuration schemas shared with TypeScript.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// Configuration governing bump-up Finals grouping and heat scoring.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../../web/src/generated/")]
pub struct FinalsConfig {
    /// Target number of pilots per Final (`4..=6`, default `4`).
    pub target_group_size: u8,
    /// Number of heats run in each Final (`1..=5`, default `5`).
    pub heats_per_final: u8,
    /// Points awarded by finishing position (`0`-indexed: index `0` is 1st place).
    pub points_table: Vec<u32>,
    /// Whether ties in total Final points break by `time_trial_rank` ascending.
    pub tie_break_by_time_trial_rank: bool,
}

impl Default for FinalsConfig {
    fn default() -> Self {
        Self {
            target_group_size: 4,
            heats_per_final: 5,
            points_table: vec![10, 8, 6, 4, 2],
            tie_break_by_time_trial_rank: true,
        }
    }
}

/// Configuration for a single race event.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../../web/src/generated/")]
pub struct EventConfig {
    /// Stable slug/identifier for the event (e.g. `"01-opening-round"`).
    pub event_id: String,
    /// Human-readable event title.
    pub title: String,
    /// Track name for the event.
    pub track_name: String,
    /// Bump-up Finals configuration for this event.
    pub finals: FinalsConfig,
}

/// Season-long Cup scoring configuration stored in `data/cups/<cup-id>/cup-config.json`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../../web/src/generated/")]
pub struct CupConfig {
    /// Stable slug/identifier for the Cup season (e.g. `"2027-winter"`).
    pub cup_id: String,
    /// Human-readable Cup title.
    pub title: String,
    /// Championship points awarded by overall event rank (`0`-indexed: index `0` is 1st overall).
    pub points_by_overall_rank: Vec<u32>,
    /// Minimum points awarded to every ranked event participant outside the explicit table.
    pub participation_points: u32,
    /// Number of lowest-scoring races dropped per pilot when computing season totals.
    pub drop_worst_n_races: u8,
    /// Bonus Cup points awarded to the overall Time Trial `#1` qualifier.
    pub time_trial_first_bonus: u32,
    /// Optional map of alias keys (case-insensitive pilot name or `"uid:<id>"`) to canonical display names.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub pilot_aliases: BTreeMap<String, String>,
}
