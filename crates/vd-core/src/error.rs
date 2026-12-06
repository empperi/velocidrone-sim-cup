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
}
