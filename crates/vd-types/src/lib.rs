//! Shared domain primitives, telemetry contracts, configuration, and live state types
//! for the `velocidrone-sim-cup` workspace.

pub mod config;
pub mod ids;
pub mod state;
pub mod telemetry;
pub mod time;

pub use config::{CupConfig, EventConfig, FinalsConfig};
pub use ids::{FinalIndex, PilotUid, RaceTimeMs};
pub use state::{
    ActivePilotProgress, DirectorAlert, EventPhase, EventResult, FinalBracketNode,
    FinalPilotStanding, FinalSlotOrigin, LiveActiveHeat, LiveBracketState, LiveEventMeta,
    OverallStanding, PilotHeatResult, TimeTrialEntry, TimeTrialMetric,
};
pub use telemetry::{PilotTelemetry, RaceAction, RaceTypeInfo, SessionInfo, VelocidroneEvent};
pub use time::{Clock, ElapsedMicros, FakeClock, SystemClock, UnixMicros};
