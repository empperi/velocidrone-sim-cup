//! Build script tracking embedded web bundle freshness for `vd-sinks`.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process;

const WEB_DIST_DIR: &str = "../../web/dist";
const REQUIRE_EMBEDDED_WEB_ENV: &str = "VD_REQUIRE_EMBEDDED_WEB";

fn main() {
    println!("cargo:rerun-if-env-changed={REQUIRE_EMBEDDED_WEB_ENV}");
    println!("cargo:rerun-if-changed={WEB_DIST_DIR}");

    let dist_dir = Path::new(WEB_DIST_DIR);
    emit_dist_rerun_directives(dist_dir);

    let require_web = env::var(REQUIRE_EMBEDDED_WEB_ENV).ok().as_deref() == Some("1");
    if require_web && !dist_dir.join("index.html").is_file() {
        eprintln!(
            "error: {REQUIRE_EMBEDDED_WEB_ENV}=1 requires embedded web bundle at {WEB_DIST_DIR}/index.html, but it does not exist"
        );
        process::exit(1);
    }
}

fn emit_dist_rerun_directives(dist_dir: &Path) {
    if !dist_dir.exists() {
        return;
    }

    let mut entries = collect_paths_recursive(dist_dir);
    entries.sort();

    for path in entries {
        println!("cargo:rerun-if-changed={}", path.display());
    }
}

fn collect_paths_recursive(dir: &Path) -> Vec<PathBuf> {
    let Ok(read_dir) = fs::read_dir(dir) else {
        return Vec::new();
    };

    read_dir
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .flat_map(expand_path)
        .collect()
}

fn expand_path(path: PathBuf) -> Vec<PathBuf> {
    if !path.is_dir() {
        return vec![path];
    }

    let mut nested = collect_paths_recursive(&path);
    nested.push(path);
    nested
}
