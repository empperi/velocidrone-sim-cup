//! Output sinks and persistence adapters for captured Velocidrone streams.

pub mod checkpoint;
pub mod error;
pub mod firebase;
pub mod firebase_auth;
pub mod local_ws;
pub mod overlay_assets;

pub use checkpoint::{load_json_checkpoint, write_event_result, write_json_atomic};
pub use error::SinkError;
pub use firebase::{
    DEFAULT_MIN_ACTIVE_HEAT_INTERVAL, FirebaseRtdbConfig, FirebaseRtdbPublisher,
    FirebaseSinkUpdate, PendingPatches, RtdbCupRecord, RtdbPatch, RtdbSubtree,
    build_cup_config_url, build_cup_race_url, build_cups_root_url, build_http_client_for_url,
    build_rtdb_path_url, build_subtree_url, plan_rtdb_flush, retry_backoff_delay,
    run_firebase_publisher, validate_rtdb_slug,
};
pub use firebase_auth::{
    CachedIdToken, DEFAULT_IDENTITY_TOOLKIT_BASE, DEFAULT_SECURE_TOKEN_BASE,
    DEFAULT_TOKEN_REFRESH_MARGIN, FirebaseAuthSource, FirebaseHostingInit,
    FirebaseRefreshAuthConfig, FirebaseTokenManager, ResolvedAuthToken, StoredFirebaseAuth,
    build_hosting_init_url, build_refresh_token_url, build_sign_in_url,
    default_auth_store_path_from_env, delete_stored_auth, fetch_hosting_init, is_token_fresh,
    load_stored_auth, parse_expires_in_secs, resolve_stored_database_url, save_stored_auth_atomic,
    sign_in_with_email_password,
};
pub use local_ws::{
    LiveFeedMessage, LiveStateSnapshot, LocalLiveHub, bind_local_live, build_router,
    serve_local_live,
};
pub use overlay_assets::{cache_control_for_path, content_type_for_path, resolve_spa_asset_path};
