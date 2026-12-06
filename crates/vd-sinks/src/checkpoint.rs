//! Atomic JSON checkpoint persistence and finalized [`EventResult`] export writers.

use std::ffi::OsString;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::Serialize;
use serde::de::DeserializeOwned;
use vd_types::EventResult;

use crate::error::SinkError;

/// Serializes `value` as JSON and writes it atomically to `path` via a sibling temp file,
/// `sync_all`, and atomic rename.
pub fn write_json_atomic<T: Serialize>(path: &Path, value: &T) -> Result<(), SinkError> {
    let bytes = serde_json::to_vec(value)?;
    write_bytes_atomic(path, &bytes)
}

/// Reads and deserializes a JSON checkpoint from `path`.
pub fn load_json_checkpoint<T: DeserializeOwned>(path: &Path) -> Result<T, SinkError> {
    let bytes = std::fs::read(path)?;
    let parsed = serde_json::from_slice(&bytes)?;
    Ok(parsed)
}

/// Atomically writes a pretty-printed [`EventResult`] JSON export to `path`.
pub fn write_event_result(path: &Path, result: &EventResult) -> Result<(), SinkError> {
    let bytes = serde_json::to_vec_pretty(result)?;
    write_bytes_atomic(path, &bytes)
}

static NEXT_TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

fn write_bytes_atomic(path: &Path, bytes: &[u8]) -> Result<(), SinkError> {
    ensure_parent_dir(path)?;
    let tmp_path = sibling_temp_path(path);
    let write_result = write_and_sync(&tmp_path, bytes).and_then(|()| {
        std::fs::rename(&tmp_path, path)?;
        Ok(())
    });
    if let Err(err) = write_result {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(err);
    }
    Ok(())
}

fn ensure_parent_dir(path: &Path) -> Result<(), SinkError> {
    let Some(parent) = path.parent().filter(|dir| !dir.as_os_str().is_empty()) else {
        return Ok(());
    };
    std::fs::create_dir_all(parent)?;
    Ok(())
}

fn sibling_temp_path(path: &Path) -> PathBuf {
    let pid = std::process::id();
    let seq = NEXT_TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let mut os = OsString::from(path.as_os_str());
    os.push(format!(".{pid}.{seq}.tmp"));
    PathBuf::from(os)
}

fn write_and_sync(tmp_path: &Path, bytes: &[u8]) -> Result<(), SinkError> {
    let mut file = std::fs::File::create(tmp_path)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    Ok(())
}
