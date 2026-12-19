//! Typed error definitions for the pure `vd-core` race engine.

use thiserror::Error;
use vd_types::{EventPhase, FinalIndex};

/// Domain validation and state-transition errors returned by `vd-core`.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum CoreError {
    /// Attempted an action that is invalid in the current [`EventPhase`].
    #[error("cannot perform `{action}` while event is in phase `{from:?}`")]
    InvalidPhaseTransition {
        /// Phase the event was in when the command arrived.
        from: EventPhase,
        /// Command or transition name that was rejected.
        action: &'static str,
    },
    /// Target Final group size `N` is outside the supported `4..=6` range.
    #[error("invalid Finals target group size `{0}`; expected 4..=6")]
    InvalidGroupSize(u8),
    /// Configured heats per Final is outside the supported `1..=5` range.
    #[error("invalid heats per Final `{0}`; expected 1..=5")]
    InvalidHeatsPerFinal(u8),
    /// Cannot seed Finals or close Time Trials with zero participating pilots.
    #[error("cannot proceed with an empty participant roster")]
    EmptyRoster,
    /// Attempted to commit or cut a heat that is not ready or has no active telemetry.
    #[error("current heat is not ready to be committed or cut")]
    HeatNotReady,
    /// Active heat pilots do not match the expected Final roster.
    #[error(
        "heat roster mismatch (missing: {expected_missing:?}, unexpected: {unexpected_active:?})"
    )]
    RosterMismatch {
        /// Expected Final pilots who did not emit active telemetry.
        expected_missing: Vec<String>,
        /// Active pilots on track who are not assigned to the current Final.
        unexpected_active: Vec<String>,
    },
    /// Referenced a pilot name that does not exist in the current roster.
    #[error("unknown pilot `{0}`")]
    UnknownPilot(String),
    /// Attempted to finalize or advance an incomplete Final.
    #[error("Final `{0:?}` has not completed all scheduled heats")]
    FinalNotComplete(FinalIndex),
    /// Referenced a Final index that does not exist in the current bracket.
    #[error("invalid Final index `{0:?}`")]
    InvalidFinalIndex(FinalIndex),
    /// Referenced a heat number that has not been completed in the target Final.
    #[error("invalid heat number `{heat_number}`; expected 1..={max_completed}")]
    InvalidHeatNumber {
        /// Requested `1`-based heat number.
        heat_number: u8,
        /// Number of heats currently committed in the Final.
        max_completed: u8,
    },
    /// Attempted to modify a lower Final after a higher Final already has committed heats.
    #[error("cannot adjust {target:?} after higher Final {higher:?} already has committed heats")]
    DownstreamFinalLocked {
        /// Lower Final the caller attempted to adjust.
        target: FinalIndex,
        /// Higher Final that already has `heats_completed > 0`.
        higher: FinalIndex,
    },
    /// Manual heat result override did not provide an exact partition of the Final's roster.
    #[error("invalid heat adjustment: {0}")]
    InvalidHeatAdjustment(String),
}
