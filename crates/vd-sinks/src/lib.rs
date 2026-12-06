//! Output sinks and persistence adapters for captured Velocidrone streams.

pub mod checkpoint;
pub mod error;
pub mod firebase;
pub mod local_ws;

pub use checkpoint::{load_json_checkpoint, write_event_result, write_json_atomic};
pub use error::SinkError;
pub use firebase::{
    DEFAULT_MIN_ACTIVE_HEAT_INTERVAL, FirebaseRtdbConfig, FirebaseRtdbPublisher,
    FirebaseSinkUpdate, PendingPatches, RtdbPatch, RtdbSubtree, build_subtree_url, plan_rtdb_flush,
    retry_backoff_delay, run_firebase_publisher,
};
pub use local_ws::{
    LiveFeedMessage, LiveStateSnapshot, LocalLiveHub, bind_local_live, build_router,
    serve_local_live,
};
