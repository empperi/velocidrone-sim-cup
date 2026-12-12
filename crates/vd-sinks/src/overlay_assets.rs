//! Embedded web bundle assets and SPA route resolution for the local live HTTP server.

use axum::http::{StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use rust_embed::RustEmbed;

#[derive(RustEmbed)]
#[folder = "$CARGO_MANIFEST_DIR/../../web/dist"]
#[allow_missing = true]
struct EmbeddedWebAssets;

/// Returns the HTTP `Content-Type` header value for a static web asset `path`.
pub fn content_type_for_path(path: &str) -> &'static str {
    match lowercase_extension(path).as_deref() {
        Some("html") => "text/html; charset=utf-8",
        Some("js" | "mjs") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("ico") => "image/x-icon",
        Some("json" | "map") => "application/json; charset=utf-8",
        Some("woff2") => "font/woff2",
        Some("woff") => "font/woff",
        _ => "application/octet-stream",
    }
}

/// Returns the HTTP `Cache-Control` header value for an embedded web asset `path`.
pub fn cache_control_for_path(path: &str) -> &'static str {
    if path.starts_with("assets/") {
        return "public, max-age=31536000, immutable";
    }
    "no-store, no-cache, must-revalidate"
}

/// Resolves an HTTP request path to an embedded web bundle path or SPA `index.html`.
///
/// Rejects paths containing backslashes or `..` traversal segments with `None`.
pub fn resolve_spa_asset_path(raw_path: &str) -> Option<String> {
    if raw_path.contains('\\') {
        return None;
    }
    let without_query = raw_path.split_once('?').map_or(raw_path, |(path, _)| path);
    if has_parent_segment(without_query) {
        return None;
    }
    let clean = without_query.trim_start_matches('/');
    if clean.is_empty() {
        return Some("index.html".to_owned());
    }
    if is_explicit_asset_request(clean) {
        return Some(clean.to_owned());
    }
    Some("index.html".to_owned())
}

pub(crate) async fn serve_embedded_asset(uri: Uri) -> Response {
    let Some(asset_path) = resolve_spa_asset_path(uri.path()) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let Some(file) = EmbeddedWebAssets::get(&asset_path) else {
        return missing_asset_response(&asset_path);
    };
    asset_ok_response(&asset_path, file.data.into_owned())
}

fn lowercase_extension(path: &str) -> Option<String> {
    let file_name = path.rsplit_once('/').map_or(path, |(_, name)| name);
    let (_, ext) = file_name.rsplit_once('.')?;
    Some(ext.to_ascii_lowercase())
}

fn has_parent_segment(path: &str) -> bool {
    path.split('/').any(|segment| segment == "..")
}

fn is_explicit_asset_request(clean: &str) -> bool {
    let final_segment = clean.rsplit_once('/').map_or(clean, |(_, segment)| segment);
    clean.starts_with("assets/") || final_segment.contains('.')
}

fn missing_asset_response(asset_path: &str) -> Response {
    if asset_path == "index.html" {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            [(header::CONTENT_TYPE, "text/plain; charset=utf-8")],
            "Embedded web bundle not found; run 'npm --prefix web run build' before building vd-cli.",
        )
            .into_response();
    }
    StatusCode::NOT_FOUND.into_response()
}

fn asset_ok_response(asset_path: &str, bytes: Vec<u8>) -> Response {
    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, content_type_for_path(asset_path)),
            (header::CACHE_CONTROL, cache_control_for_path(asset_path)),
        ],
        bytes,
    )
        .into_response()
}
