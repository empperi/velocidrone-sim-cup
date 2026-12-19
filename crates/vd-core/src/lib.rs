//! Pure synchronous race engine for Time Trials, bump-up Finals, scoring, and state reduction.

pub mod bracket;
pub mod engine;
pub mod error;
pub mod finals;
pub mod heat_tracker;
pub mod time_trials;

pub use bracket::{compute_final_sizes, seed_bump_up_bracket};
pub use engine::{
    DirectorCommand, EngineOutput, EventState, StateDiff, apply_command, apply_protocol_event,
};
pub use error::CoreError;
pub use finals::{
    HeatAdjustment, RosterCheck, adjust_heat_results, advance_bump_ups,
    apply_heat_results_to_final, build_event_result, check_heat_roster, collect_overall_standings,
    recompute_final_standings, score_heat_pilots,
};
pub use heat_tracker::{HeatLifecycle, HeatTracker, PilotHeatState};
pub use time_trials::{
    TimeTrialPilotRecord, compare_metrics, compute_heat_metric, rank_time_trials,
    record_heat_into_time_trials, record_pilot_heat, remove_pilot_from_records,
    rename_pilot_in_records,
};
