//! Output sinks and persistence adapters for captured Velocidrone streams.

pub mod checkpoint;
pub mod error;
pub mod firebase;
pub mod local_ws;
pub mod overlay_assets;

pub use checkpoint::{load_json_checkpoint, write_event_result, write_json_atomic};
pub use error::SinkError;
pub use firebase::{
    DEFAULT_MIN_ACTIVE_HEAT_INTERVAL, FirebaseRtdbConfig, FirebaseRtdbPublisher,
    FirebaseSinkUpdate, PendingPatches, RtdbCupRecord, RtdbPatch, RtdbSubtree,
    build_cup_config_url, build_cup_race_url, build_cups_root_url, build_rtdb_path_url,
    build_subtree_url, plan_rtdb_flush, retry_backoff_delay, run_firebase_publisher,
    validate_rtdb_slug,
};
pub use local_ws::{
    LiveFeedMessage, LiveStateSnapshot, LocalLiveHub, bind_local_live, build_router,
    serve_local_live,
};
pub use overlay_assets::{cache_control_for_path, content_type_for_path, resolve_spa_asset_path};
