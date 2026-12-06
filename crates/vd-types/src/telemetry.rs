//! Typed representations of Velocidrone WebSocket telemetry events.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::ids::{PilotUid, RaceTimeMs};

/// Lobby and track configuration emitted by Velocidrone `session` messages.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SessionInfo {
    /// Host or local player name reported in the session payload.
    pub player_name: String,
    /// Multiplayer session name configured by the lobby host.
    pub session_name: String,
    /// Scenery environment title (e.g. `"Football Stadium"`).
    pub scenery_title: String,
    /// Decoded track name (with `+` URL-space encoding converted to spaces).
    pub track_name: String,
    /// Configured race length string (typically lap count).
    pub race_length: String,
    /// Configured race mode string (e.g. `"Single Class"`).
    pub race_mode: String,
    /// Configured quad type filter (e.g. `"AUTO"`).
    pub quad_type: String,
    /// Configured quad size class (e.g. `"5inch"`).
    pub quad_size: String,
}

/// Heat format and lap target emitted by Velocidrone `racetype` messages.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct RaceTypeInfo {
    /// Velocidrone race mode identifier (e.g. `"THREE_LAP_SINGLE_CLASS"`).
    pub race_mode: String,
    /// Velocidrone race format identifier (e.g. `"NORMAL"`).
    pub race_format: String,
    /// Configured number of laps for the heat.
    pub race_laps: u32,
}

/// Lifecycle actions emitted by Velocidrone `racestatus` messages.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum RaceAction {
    /// Race heat initiated (`"start"`).
    Start,
    /// Race heat aborted before completion (`"abort"`).
    Abort,
    /// Race heat closed/finished (`"race finished"`).
    RaceFinished,
    /// Unrecognized `raceAction` string preserved verbatim.
    Unknown(String),
}

/// Per-pilot telemetry snapshot inside a Velocidrone `racedata` message.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct PilotTelemetry {
    /// Current race rank/position (`1`-based).
    pub position: u32,
    /// Current lap (`0` for holeshot before crossing start/finish on split-start tracks).
    pub lap: u32,
    /// Last gate number passed in the current lap.
    pub gate: u32,
    /// Cumulative elapsed heat time in milliseconds.
    pub time_ms: RaceTimeMs,
    /// Whether Velocidrone marked the pilot as finished for the heat.
    pub finished: bool,
    /// Hex RGB pilot color string reported by Velocidrone.
    pub colour: String,
    /// Numeric Velocidrone pilot user identifier.
    pub uid: PilotUid,
}

/// Canonical parsed Velocidrone WebSocket telemetry event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "data", rename_all = "snake_case")]
pub enum VelocidroneEvent {
    /// Lobby session and track metadata (`session`).
    Session(SessionInfo),
    /// Race format and lap configuration (`racetype`).
    RaceType(RaceTypeInfo),
    /// Race lifecycle transition (`racestatus`).
    RaceStatus(RaceAction),
    /// Pre-race countdown tick (`countdown`).
    Countdown {
        /// Remaining countdown value (`5..=0` or `3..=0`).
        count_value: u32,
    },
    /// Whether gate 1 acts as the combined start/finish gate (`FinishGate`).
    FinishGate {
        /// `true` when start and finish share gate 1; `false` for separate start gate (`lap=0`).
        start_finish_gate: bool,
    },
    /// Active spectator camera target change (`spectatorChange`).
    SpectatorChange {
        /// Pilot name currently spectated.
        pilot_name: String,
    },
    /// Cumulative per-pilot gate/lap snapshot (`racedata`), keyed deterministically by pilot name.
    RaceData {
        /// Map of pilot name to latest [`PilotTelemetry`].
        pilots: BTreeMap<String, PilotTelemetry>,
    },
    /// Defensive fallback preserving any unrecognized or malformed raw payload.
    Unknown {
        /// Verbatim raw payload text.
        raw: String,
    },
}
