//! Live RTDB/WebSocket state snapshots, Race Director alerts, and finalized event exports.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::config::EventConfig;
use crate::ids::{FinalIndex, PilotUid, RaceTimeMs};
use crate::time::{ElapsedMicros, UnixMicros};

/// Current lifecycle phase of a single race event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../../web/src/generated/")]
pub enum EventPhase {
    /// Waiting in lobby before Time Trials open.
    #[default]
    LobbySetup,
    /// Open qualifying heats; Time Trial leaderboard is live.
    TimeTrials,
    /// Time Trials closed; Race Director is reviewing or adjusting Finals seeding.
    BracketPreview,
    /// Bump-up Finals heats are actively running from lowest Final up to `A-Final`.
    FinalsRunning,
    /// `A-Final` completed and final event results exported.
    EventCompleted,
}

/// Metadata subtree published to `/live/meta`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../../web/src/generated/")]
pub struct LiveEventMeta {
    /// Stable event identifier.
    pub event_id: String,
    /// Human-readable event title.
    pub title: String,
    /// Active track name.
    pub track_name: String,
    /// Current lifecycle phase of the event.
    pub phase: EventPhase,
    /// Whether a live CLI session is currently broadcasting.
    pub active: bool,
    /// Wall-clock microsecond timestamp when this subtree was produced.
    pub updated_at: UnixMicros,
}

/// Qualifying performance tier used to rank pilots in Time Trials.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
#[ts(export, export_to = "../../../web/src/generated/")]
pub enum TimeTrialMetric {
    /// Best total time across 3 consecutive laps within a single heat.
    ThreeConsecutive {
        /// Total 3-lap time in milliseconds.
        total_ms: RaceTimeMs,
    },
    /// Fallback when a pilot has completed only 2 consecutive laps in any heat.
    TwoConsecutive {
        /// Total 2-lap time in milliseconds.
        total_ms: RaceTimeMs,
    },
    /// Fallback when a pilot has completed only 1 full lap in any heat.
    SingleLap {
        /// Best single-lap time in milliseconds.
        best_lap_ms: RaceTimeMs,
    },
    /// Fallback when a pilot has not completed a full lap yet.
    FurthestGate {
        /// Lap number reached.
        lap: u32,
        /// Furthest gate passed.
        gate: u32,
        /// Heat time when the furthest gate was reached.
        time_ms: RaceTimeMs,
    },
}

/// Single pilot row in the Time Trials qualifying leaderboard.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../../web/src/generated/")]
pub struct TimeTrialEntry {
    /// Strict `1`-based qualifying rank.
    pub rank: u32,
    /// Pilot display name from Velocidrone telemetry.
    pub pilot_name: String,
    /// Numeric Velocidrone pilot user ID, if known.
    pub uid: Option<PilotUid>,
    /// Best qualifying tier metric achieved.
    pub metric: TimeTrialMetric,
    /// Fastest individual lap recorded across Time Trials, if any.
    pub best_lap_ms: Option<RaceTimeMs>,
    /// Number of Time Trial heats the pilot participated in.
    pub runs_count: u32,
    /// Elapsed session timestamp when `metric` was achieved (tie-breaker).
    pub achieved_at: ElapsedMicros,
}

/// Single heat outcome for a pilot within a Final.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../../web/src/generated/")]
pub struct PilotHeatResult {
    /// `1`-based heat number within the Final.
    pub heat_number: u8,
    /// Finishing position (`1`-based) in the heat, or `None` if DNS.
    pub position: Option<u32>,
    /// Points earned for this heat.
    pub points: u32,
    /// Total heat time in milliseconds if the pilot completed all laps.
    pub total_time_ms: Option<RaceTimeMs>,
    /// Completed laps recorded in this heat.
    pub laps_completed: u32,
    /// Furthest gate reached on the last recorded lap.
    pub gate_reached: u32,
    /// Whether the pilot crossed the finish line normally.
    pub finished: bool,
    /// Whether the pilot did not start (`DNS`) in an accepted heat.
    pub dns: bool,
    /// Fastest single completed lap recorded during this Finals heat, if any.
    #[serde(default)]
    pub best_lap_ms: Option<RaceTimeMs>,
    /// Whether the pilot was disqualified (`DQ`) from this heat (`0` points).
    #[serde(default)]
    pub dq: bool,
    /// Optional Race Director note explaining a manual heat result override.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adjustment_note: Option<String>,
}

/// How a pilot entered a given Final bracket node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../../web/src/generated/")]
pub enum FinalSlotOrigin {
    /// Seeded directly into this Final from Time Trial results.
    #[default]
    DirectSeed,
    /// Advanced ("bumped up") by placing in the top `K` of the preceding lower Final.
    BumpUp,
}

/// Cumulative standing row for a pilot inside a Final bracket node.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../../web/src/generated/")]
pub struct FinalPilotStanding {
    /// Pilot display name.
    pub pilot_name: String,
    /// Numeric Velocidrone pilot user ID, if known.
    pub uid: Option<PilotUid>,
    /// Strict Time Trial rank used for seeding and Final tie-breaking.
    pub time_trial_rank: u32,
    /// Whether this pilot was directly seeded or bumped up from a lower Final.
    pub origin: FinalSlotOrigin,
    /// Per-heat results recorded so far in this Final.
    pub heat_results: Vec<PilotHeatResult>,
    /// Cumulative points across completed heats in this Final.
    pub total_points: u32,
    /// Current `1`-based standing inside this Final.
    pub rank_in_final: u32,
    /// Whether this pilot advances (bumps up) to the next higher Final.
    pub advanced: bool,
}

/// Bracket node representing one Final (e.g. `C-Final`, `B-Final`, `A-Final`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../../web/src/generated/")]
pub struct FinalBracketNode {
    /// Zero-based Final index (`0` = `A-Final`, `1` = `B-Final`, ...).
    pub final_index: FinalIndex,
    /// Display label (e.g. `"A-Final"`).
    pub label: String,
    /// Total heats scheduled for this Final.
    pub heats_total: u8,
    /// Number of heats completed and accepted so far.
    pub heats_completed: u8,
    /// Number of top finishers who bump up (`0` for `A-Final`).
    pub advance_count: u8,
    /// Current standings of pilots assigned to this Final.
    pub standings: Vec<FinalPilotStanding>,
    /// Whether all heats in this Final are complete and locked.
    pub completed: bool,
}

/// Full qualifying and Finals bracket subtree published to `/live/standings_and_bracket`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../../web/src/generated/")]
pub struct LiveBracketState {
    /// Ordered Time Trial qualifying leaderboard.
    pub time_trials: Vec<TimeTrialEntry>,
    /// Ordered Finals bracket nodes (`A-Final` through lowest Final).
    pub finals: Vec<FinalBracketNode>,
    /// Wall-clock microsecond timestamp when this subtree was produced.
    pub updated_at: UnixMicros,
}

/// Live telemetry row for one pilot currently flying in an active heat.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../../web/src/generated/")]
pub struct ActivePilotProgress {
    /// Pilot display name.
    pub pilot_name: String,
    /// Numeric Velocidrone pilot user ID, if known.
    pub uid: Option<PilotUid>,
    /// Live race position (`1`-based).
    pub position: u32,
    /// Current lap number.
    pub lap: u32,
    /// Last gate passed in current lap.
    pub gate: u32,
    /// Cumulative heat time in milliseconds.
    pub time_ms: RaceTimeMs,
    /// Whether the pilot has finished the heat.
    pub finished: bool,
    /// Hex RGB pilot color string.
    pub colour: String,
}

/// High-frequency active heat subtree published to `/live/active_heat`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../../web/src/generated/")]
pub struct LiveActiveHeat {
    /// Active Final index (`None` during Time Trials).
    pub final_index: Option<FinalIndex>,
    /// `1`-based heat number in the current phase or Final.
    pub heat_number: u32,
    /// Current event phase.
    pub phase: EventPhase,
    /// Latest pre-race countdown value (`Some(5..=0)`), if in countdown.
    pub countdown: Option<u32>,
    /// Whether telemetry indicates a heat is actively running.
    pub race_active: bool,
    /// Pilots currently active in the heat, ordered by live position.
    pub pilots: Vec<ActivePilotProgress>,
    /// Wall-clock microsecond timestamp when this subtree was produced.
    pub updated_at: UnixMicros,
}

/// Actionable alert surfaced to the Race Director TUI.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
#[ts(export, export_to = "../../../web/src/generated/")]
pub enum DirectorAlert {
    /// Active heat pilots do not match the expected Final roster.
    RosterMismatch {
        /// Expected pilots who have not emitted active telemetry.
        expected_missing: Vec<String>,
        /// Active pilots who are not assigned to the current Final.
        unexpected_active: Vec<String>,
    },
    /// Heat finished cleanly and awaits Race Director acceptance.
    HeatReadyToCommit {
        /// `1`-based heat number ready to commit.
        heat_number: u32,
    },
    /// Completed or pending heat remains uncommitted and blocks starting or overwriting.
    UncommittedHeatPending {
        /// `1`-based heat number awaiting commit or discard.
        heat_number: u32,
    },
    /// Active heat was aborted before completion.
    HeatAborted,
    /// Connection to Velocidrone WebSocket dropped.
    VelocidroneDisconnected {
        /// Human-readable disconnect reason.
        reason: String,
    },
    /// Frame rate suggests high-rate IMU stream rather than gate/lap telemetry.
    HighFrameRateSuspectedImu {
        /// Measured incoming message frequency in Hertz.
        measured_hz: f64,
    },
    /// Downstream output sink failed while the live session remains active.
    SinkError {
        /// Name of the failing sink (for example `"checkpoint"` or `"firebase"`).
        sink: String,
        /// Human-readable error message.
        message: String,
    },
}

/// Final overall classification row (`1..=P`) for a completed event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../../web/src/generated/")]
pub struct OverallStanding {
    /// Final `1`-based event rank.
    pub overall_rank: u32,
    /// Pilot display name.
    pub pilot_name: String,
    /// Numeric Velocidrone pilot user ID, if known.
    pub uid: Option<PilotUid>,
    /// Qualifying Time Trial rank.
    pub time_trial_rank: u32,
    /// Highest Final reached by the pilot.
    pub final_reached: FinalIndex,
    /// Total points scored in `final_reached`.
    pub final_points: u32,
    /// Fastest single lap achieved across all Finals race heats flown by this pilot, if any.
    #[serde(default)]
    pub best_race_lap_ms: Option<RaceTimeMs>,
}

/// Versioned immutable event result exported to `data/cups/<cup-id>/races/*.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../../web/src/generated/")]
pub struct EventResult {
    /// Schema version for forward-compatible Cup aggregation (currently `1`).
    pub schema_version: u8,
    /// Event configuration snapshot.
    pub event: EventConfig,
    /// Wall-clock microsecond timestamp when the event was finalized.
    pub completed_at: UnixMicros,
    /// Final Time Trial leaderboard.
    pub time_trials: Vec<TimeTrialEntry>,
    /// Completed Finals bracket nodes.
    pub finals: Vec<FinalBracketNode>,
    /// Final overall event classification (`1..=P`).
    pub overall_standings: Vec<OverallStanding>,
}
