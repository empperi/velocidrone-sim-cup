#![allow(missing_docs, clippy::indexing_slicing)]

use std::collections::{BTreeMap, HashMap};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::Path;
use std::sync::Arc;

use axum::Router;
use axum::extract::{Path as AxumPath, Query, State};
use axum::http::{HeaderMap, StatusCode, header::AUTHORIZATION};
use axum::routing::{delete, get, put};
use serde_json::Value;
use tempfile::tempdir;
use tokio::net::TcpListener;
use tokio::sync::{Mutex, watch};
use vd_cli::{
    Commands, CupArgs, CupCommand, SeedSummary, derive_race_slug, discover_seed_cup_dirs,
    discover_seed_race_files, format_cups_list, is_delete_cup_confirmed, is_delete_race_confirmed,
    run_command, run_cup_delete_cup_with, run_cup_delete_race_with, run_cup_list,
    run_cup_publish_race, run_cup_seed, run_cup_upsert_config,
};
use vd_sinks::{FirebaseRtdbConfig, FirebaseRtdbPublisher, RtdbCupRecord};
use vd_types::{CupConfig, EventConfig, EventResult, FinalsConfig, UnixMicros};

#[derive(Debug, Clone)]
struct RecordedCall {
    method: String,
    path: String,
    ns: Option<String>,
    auth: Option<String>,
}

#[derive(Clone, Default)]
struct MockCupRtdb {
    calls: Arc<Mutex<Vec<RecordedCall>>>,
    cups: Arc<Mutex<Value>>,
}

fn extract_auth(headers: &HeaderMap, query: &HashMap<String, String>) -> Option<String> {
    headers
        .get(AUTHORIZATION)
        .and_then(|val| val.to_str().ok())
        .and_then(|text| text.strip_prefix("Bearer "))
        .map(str::to_owned)
        .or_else(|| query.get("auth").cloned())
}

async fn handle_put_config(
    State(state): State<MockCupRtdb>,
    AxumPath((cup_id, file)): AxumPath<(String, String)>,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
    axum::Json(body): axum::Json<Value>,
) -> (StatusCode, String) {
    state.calls.lock().await.push(RecordedCall {
        method: "PUT".to_owned(),
        path: format!("/cups/{cup_id}/{file}"),
        ns: query.get("ns").cloned(),
        auth: extract_auth(&headers, &query),
    });
    if file == "config.json" {
        let mut guard = state.cups.lock().await;
        if guard.is_null() {
            *guard = serde_json::json!({});
        }
        if let Some(root) = guard.as_object_mut() {
            let entry = root.entry(cup_id).or_insert_with(|| serde_json::json!({}));
            if let Some(obj) = entry.as_object_mut() {
                obj.insert("config".to_owned(), body);
            }
        }
    }
    (StatusCode::OK, "null".to_owned())
}

async fn handle_put_race(
    State(state): State<MockCupRtdb>,
    AxumPath((cup_id, race_file)): AxumPath<(String, String)>,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
    axum::Json(body): axum::Json<Value>,
) -> (StatusCode, String) {
    state.calls.lock().await.push(RecordedCall {
        method: "PUT".to_owned(),
        path: format!("/cups/{cup_id}/races/{race_file}"),
        ns: query.get("ns").cloned(),
        auth: extract_auth(&headers, &query),
    });
    let slug = race_file.strip_suffix(".json").unwrap_or(&race_file);
    let mut guard = state.cups.lock().await;
    if guard.is_null() {
        *guard = serde_json::json!({});
    }
    if let Some(root) = guard.as_object_mut() {
        let cup = root.entry(cup_id).or_insert_with(|| serde_json::json!({}));
        if let Some(cup_obj) = cup.as_object_mut() {
            let races = cup_obj
                .entry("races".to_owned())
                .or_insert_with(|| serde_json::json!({}));
            if let Some(races_obj) = races.as_object_mut() {
                races_obj.insert(slug.to_owned(), body);
            }
        }
    }
    (StatusCode::OK, "null".to_owned())
}

async fn handle_delete_race(
    State(state): State<MockCupRtdb>,
    AxumPath((cup_id, race_file)): AxumPath<(String, String)>,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
) -> (StatusCode, String) {
    state.calls.lock().await.push(RecordedCall {
        method: "DELETE".to_owned(),
        path: format!("/cups/{cup_id}/races/{race_file}"),
        ns: query.get("ns").cloned(),
        auth: extract_auth(&headers, &query),
    });
    (StatusCode::OK, "null".to_owned())
}

async fn handle_delete_cup(
    State(state): State<MockCupRtdb>,
    AxumPath(cup_file): AxumPath<String>,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
) -> (StatusCode, String) {
    state.calls.lock().await.push(RecordedCall {
        method: "DELETE".to_owned(),
        path: format!("/cups/{cup_file}"),
        ns: query.get("ns").cloned(),
        auth: extract_auth(&headers, &query),
    });
    (StatusCode::OK, "null".to_owned())
}

async fn handle_get_cups(
    State(state): State<MockCupRtdb>,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
) -> (StatusCode, String) {
    state.calls.lock().await.push(RecordedCall {
        method: "GET".to_owned(),
        path: "/cups.json".to_owned(),
        ns: query.get("ns").cloned(),
        auth: extract_auth(&headers, &query),
    });
    let value = state.cups.lock().await.clone();
    (StatusCode::OK, value.to_string())
}

async fn spawn_mock_cup_rtdb() -> anyhow::Result<(
    SocketAddr,
    MockCupRtdb,
    watch::Sender<bool>,
    tokio::task::JoinHandle<()>,
)> {
    let state = MockCupRtdb {
        calls: Arc::new(Mutex::new(Vec::new())),
        cups: Arc::new(Mutex::new(Value::Null)),
    };
    let app = Router::new()
        .route("/cups.json", get(handle_get_cups))
        .route("/cups/{cup_file}", delete(handle_delete_cup))
        .route("/cups/{cup_id}/{file}", put(handle_put_config))
        .route(
            "/cups/{cup_id}/races/{race_file}",
            put(handle_put_race).delete(handle_delete_race),
        )
        .with_state(state.clone());
    let addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0);
    let listener = TcpListener::bind(addr).await?;
    let bound = listener.local_addr()?;
    let (shutdown_tx, mut shutdown_rx) = watch::channel(false);
    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app)
            .with_graceful_shutdown(async move {
                let _ = shutdown_rx.wait_for(|stop| *stop).await;
            })
            .await;
    });
    Ok((bound, state, shutdown_tx, handle))
}

fn sample_cup_config(cup_id: &str, title: &str) -> CupConfig {
    CupConfig {
        cup_id: cup_id.to_owned(),
        title: title.to_owned(),
        points_by_overall_rank: vec![25, 20, 16],
        participation_points: 2,
        drop_worst_n_races: 1,
        time_trial_first_bonus: 1,
        pilot_aliases: BTreeMap::new(),
    }
}

fn sample_event_result(event_id: &str) -> EventResult {
    EventResult {
        schema_version: 1,
        event: EventConfig {
            event_id: event_id.to_owned(),
            title: format!("Title {event_id}"),
            track_name: "Stadium".to_owned(),
            finals: FinalsConfig::default(),
        },
        completed_at: UnixMicros::from_micros(50_000_000),
        time_trials: vec![],
        finals: vec![],
        overall_standings: vec![],
    }
}

#[test]
fn derive_race_slug_prefers_explicit_and_validates() {
    let res = sample_event_result("01-opener");
    assert_eq!(derive_race_slug(None, &res).unwrap(), "01-opener");
    assert_eq!(
        derive_race_slug(Some("custom-slug"), &res).unwrap(),
        "custom-slug"
    );
    assert!(derive_race_slug(Some("bad/slug"), &res).is_err());
}

#[test]
fn discover_seed_helpers_sort_deterministically_and_skip_non_cup_dirs() -> anyhow::Result<()> {
    let dir = tempdir()?;
    std::fs::create_dir_all(dir.path().join("ignored-dir"))?;
    std::fs::create_dir_all(dir.path().join("2026-b").join("races"))?;
    std::fs::create_dir_all(dir.path().join("2026-a").join("races"))?;
    std::fs::write(
        dir.path().join("2026-b").join("cup-config.json"),
        serde_json::to_string(&sample_cup_config("2026-b", "B"))?,
    )?;
    std::fs::write(
        dir.path().join("2026-a").join("cup-config.json"),
        serde_json::to_string(&sample_cup_config("2026-a", "A"))?,
    )?;
    std::fs::write(
        dir.path()
            .join("2026-a")
            .join("races")
            .join("02-round.json"),
        "{}",
    )?;
    std::fs::write(
        dir.path()
            .join("2026-a")
            .join("races")
            .join("01-round.json"),
        "{}",
    )?;
    std::fs::write(
        dir.path().join("2026-a").join("races").join("notes.txt"),
        "skip",
    )?;

    let dirs = discover_seed_cup_dirs(dir.path())?;
    let names: Vec<_> = dirs
        .iter()
        .filter_map(|p| p.file_name().and_then(|n| n.to_str()))
        .collect();
    assert_eq!(names, vec!["2026-a", "2026-b"]);

    let races = discover_seed_race_files(&dirs[0])?;
    let slugs: Vec<_> = races.iter().map(|(slug, _)| slug.as_str()).collect();
    assert_eq!(slugs, vec!["01-round", "02-round"]);
    Ok(())
}

#[test]
fn format_cups_list_handles_empty_and_populated_maps() {
    assert_eq!(
        format_cups_list(&std::collections::BTreeMap::new()),
        "No cups found in Firebase RTDB."
    );

    let mut cups = std::collections::BTreeMap::new();
    let mut races = std::collections::BTreeMap::new();
    races.insert("01-opener".to_owned(), sample_event_result("01-opener"));
    races.insert("02-gp".to_owned(), sample_event_result("02-gp"));
    cups.insert(
        "2026-demo".to_owned(),
        RtdbCupRecord {
            config: sample_cup_config("2026-demo", "Demo Cup"),
            races,
        },
    );
    cups.insert(
        "2027-empty".to_owned(),
        RtdbCupRecord {
            config: sample_cup_config("2027-empty", "Future Cup"),
            races: std::collections::BTreeMap::new(),
        },
    );

    let formatted = format_cups_list(&cups);
    assert!(formatted.contains("2026-demo"));
    assert!(formatted.contains("Demo Cup"));
    assert!(formatted.contains("2 races"));
    assert!(formatted.contains("01-opener, 02-gp"));
    assert!(formatted.contains("2027-empty"));
    assert!(formatted.contains("0 races"));
}

fn write_cup_seed_fixture(seed_root: &Path) -> anyhow::Result<()> {
    std::fs::create_dir_all(seed_root.join("2027-spring").join("races"))?;
    std::fs::write(
        seed_root.join("2027-spring").join("cup-config.json"),
        serde_json::to_string(&sample_cup_config("2027-spring", "2027 Spring"))?,
    )?;
    std::fs::write(
        seed_root
            .join("2027-spring")
            .join("races")
            .join("01-qualifier.json"),
        serde_json::to_string(&sample_event_result("01-qualifier"))?,
    )?;
    Ok(())
}

async fn verify_cup_calls(mock_state: &MockCupRtdb) {
    let calls = mock_state.calls.lock().await.clone();
    assert!(
        calls
            .iter()
            .all(|c| c.ns.as_deref() == Some("demo-rtdb") && c.auth.as_deref() == Some("owner"))
    );
    assert!(
        calls
            .iter()
            .any(|c| c.method == "PUT" && c.path == "/cups/2026-demo/config.json")
    );
    assert!(
        calls
            .iter()
            .any(|c| c.method == "PUT" && c.path == "/cups/2026-demo/races/01-opener.json")
    );
    assert!(
        calls
            .iter()
            .any(|c| c.method == "GET" && c.path == "/cups.json")
    );
}

#[tokio::test]
async fn cup_upsert_publish_seed_and_list_work_against_mock_rtdb() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let (bound, mock_state, shutdown_tx, handle) = spawn_mock_cup_rtdb().await?;
    let fb_cfg = FirebaseRtdbConfig::new(
        format!("http://{bound}?ns=demo-rtdb"),
        Some("owner".to_owned()),
    )?;
    let publisher = FirebaseRtdbPublisher::new(fb_cfg)?;

    let cfg_path = dir.path().join("cup-config.json");
    std::fs::write(
        &cfg_path,
        serde_json::to_string(&sample_cup_config("2026-demo", "2026 Demo Cup"))?,
    )?;
    assert_eq!(
        run_cup_upsert_config(&cfg_path, &publisher).await?.cup_id,
        "2026-demo"
    );

    let race_path = dir.path().join("race-export.json");
    std::fs::write(
        &race_path,
        serde_json::to_string(&sample_event_result("01-opener"))?,
    )?;
    assert_eq!(
        run_cup_publish_race(&race_path, "2026-demo", None, &publisher).await?,
        "01-opener"
    );

    let seed_root = dir.path().join("seed-cups");
    write_cup_seed_fixture(&seed_root)?;
    assert_eq!(
        run_cup_seed(&seed_root, &publisher).await?,
        SeedSummary {
            cups_uploaded: 1,
            races_uploaded: 1,
        }
    );

    let list_output = run_cup_list(&publisher).await?;
    assert!(list_output.contains("2026-demo") && list_output.contains("01-opener"));
    assert!(list_output.contains("2027-spring") && list_output.contains("01-qualifier"));
    verify_cup_calls(&mock_state).await;

    let _ = shutdown_tx.send(true);
    let _ = handle.await;
    Ok(())
}

#[tokio::test]
async fn run_command_cup_resolves_url_from_toml_and_errors_when_missing() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let (bound, mock_state, shutdown_tx, handle) = spawn_mock_cup_rtdb().await?;
    let toml_path = dir.path().join("vd-cli.toml");
    std::fs::write(
        &toml_path,
        format!("[sinks]\nfirebase_url = \"http://{bound}?ns=from-toml\"\n"),
    )?;

    let cfg_path = dir.path().join("cup-config.json");
    std::fs::write(
        &cfg_path,
        serde_json::to_string(&sample_cup_config("2026-toml", "TOML Cup"))?,
    )?;

    run_command(Commands::Cup(CupArgs {
        command: CupCommand::UpsertConfig {
            file: cfg_path.clone(),
            firebase_url: None,
            auth_file: None,
            config: Some(toml_path),
        },
    }))
    .await?;

    let calls = mock_state.calls.lock().await.clone();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].ns.as_deref(), Some("from-toml"));

    let missing_url_err = run_command(Commands::Cup(CupArgs {
        command: CupCommand::List {
            firebase_url: None,
            auth_file: None,
            config: Some(dir.path().join("nonexistent.toml")),
        },
    }))
    .await;
    assert!(missing_url_err.is_err());

    let _ = shutdown_tx.send(true);
    let _ = handle.await;
    Ok(())
}

#[tokio::test]
async fn run_command_cup_list_errors_actionably_without_url_or_auth() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let empty_toml = dir.path().join("empty.toml");
    std::fs::write(&empty_toml, "")?;
    let missing_auth = dir.path().join("no-auth.json");
    let actionable_err = run_command(Commands::Cup(CupArgs {
        command: CupCommand::List {
            firebase_url: None,
            auth_file: Some(missing_auth),
            config: Some(empty_toml),
        },
    }))
    .await
    .expect_err("empty config with no stored auth should error");
    assert!(
        actionable_err
            .to_string()
            .contains("vd-cli auth login --hosting-url")
    );
    Ok(())
}

#[test]
fn delete_race_confirmation_requires_yes() {
    assert!(is_delete_race_confirmed("yes"));
    assert!(is_delete_race_confirmed("  YES \n"));
    assert!(is_delete_race_confirmed("Yes"));
    assert!(!is_delete_race_confirmed("y"));
    assert!(!is_delete_race_confirmed("no"));
    assert!(!is_delete_race_confirmed(""));
}

#[test]
fn delete_cup_confirmation_requires_exact_cup_id() {
    assert!(is_delete_cup_confirmed("2026-demo", "2026-demo"));
    assert!(is_delete_cup_confirmed("  2026-demo \r\n", "2026-demo"));
    assert!(!is_delete_cup_confirmed("2026-DEMO", "2026-demo"));
    assert!(!is_delete_cup_confirmed("yes", "2026-demo"));
    assert!(!is_delete_cup_confirmed("", "2026-demo"));
}

fn mock_demo_publisher(bound: SocketAddr) -> anyhow::Result<FirebaseRtdbPublisher> {
    let fb_cfg = FirebaseRtdbConfig::new(
        format!("http://{bound}?ns=demo-rtdb"),
        Some("owner".to_owned()),
    )?;
    Ok(FirebaseRtdbPublisher::new(fb_cfg)?)
}

#[tokio::test]
async fn cup_delete_helpers_reject_unconfirmed_and_invalid_slugs() -> anyhow::Result<()> {
    let (bound, mock_state, shutdown_tx, handle) = spawn_mock_cup_rtdb().await?;
    let publisher = mock_demo_publisher(bound)?;

    let rejected_race = run_cup_delete_race_with(
        "2026-demo",
        "01-opener",
        false,
        || Ok("no\n".to_owned()),
        &publisher,
    )
    .await?;
    let rejected_cup = run_cup_delete_cup_with(
        "2026-demo",
        false,
        || Ok("wrong-cup\n".to_owned()),
        &publisher,
    )
    .await?;
    assert!(!rejected_race);
    assert!(!rejected_cup);
    assert!(
        run_cup_delete_race_with(
            "bad/cup",
            "01-opener",
            true,
            || Ok(String::new()),
            &publisher
        )
        .await
        .is_err()
    );
    assert!(
        run_cup_delete_cup_with("bad/cup", true, || Ok(String::new()), &publisher)
            .await
            .is_err()
    );
    assert_eq!(mock_state.calls.lock().await.len(), 0);

    let _ = shutdown_tx.send(true);
    let _ = handle.await;
    Ok(())
}

fn assert_demo_delete_calls(calls: &[RecordedCall]) {
    let paths: Vec<(&str, &str)> = calls
        .iter()
        .map(|c| (c.method.as_str(), c.path.as_str()))
        .collect();
    assert_eq!(
        paths,
        vec![
            ("DELETE", "/cups/2026-demo/races/01-opener.json"),
            ("DELETE", "/cups/2026-demo.json"),
            ("DELETE", "/cups/2026-demo/races/02-gp.json"),
            ("DELETE", "/cups/2027-next.json"),
        ]
    );
    assert!(
        calls
            .iter()
            .all(|c| c.ns.as_deref() == Some("demo-rtdb") && c.auth.as_deref() == Some("owner"))
    );
}

#[tokio::test]
async fn cup_delete_helpers_delete_when_confirmed_or_yes_passed() -> anyhow::Result<()> {
    let (bound, mock_state, shutdown_tx, handle) = spawn_mock_cup_rtdb().await?;
    let publisher = mock_demo_publisher(bound)?;
    let no_prompt = || anyhow::bail!("prompt must not be called with --yes");

    assert!(
        run_cup_delete_race_with(
            "2026-demo",
            "01-opener",
            false,
            || Ok(" YES \n".to_owned()),
            &publisher,
        )
        .await?
    );
    assert!(
        run_cup_delete_cup_with(
            "2026-demo",
            false,
            || Ok("2026-demo\n".to_owned()),
            &publisher
        )
        .await?
    );
    assert!(run_cup_delete_race_with("2026-demo", "02-gp", true, no_prompt, &publisher).await?);
    assert!(run_cup_delete_cup_with("2027-next", true, no_prompt, &publisher).await?);

    assert_demo_delete_calls(&mock_state.calls.lock().await);
    let _ = shutdown_tx.send(true);
    let _ = handle.await;
    Ok(())
}

#[tokio::test]
async fn run_command_cup_delete_race_and_cup_with_yes_resolve_toml_url() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let (bound, mock_state, shutdown_tx, handle) = spawn_mock_cup_rtdb().await?;
    let toml_path = dir.path().join("vd-cli.toml");
    std::fs::write(
        &toml_path,
        format!("[sinks]\nfirebase_url = \"http://{bound}?ns=from-toml\"\n"),
    )?;

    run_command(Commands::Cup(CupArgs {
        command: CupCommand::DeleteRace {
            race_slug: "01-opener".to_owned(),
            cup_id: "2026-demo".to_owned(),
            yes: true,
            firebase_url: None,
            auth_file: None,
            config: Some(toml_path.clone()),
        },
    }))
    .await?;
    run_command(Commands::Cup(CupArgs {
        command: CupCommand::DeleteCup {
            cup_id: "2026-demo".to_owned(),
            yes: true,
            firebase_url: None,
            auth_file: None,
            config: Some(toml_path),
        },
    }))
    .await?;

    let calls = mock_state.calls.lock().await.clone();
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0].method, "DELETE");
    assert_eq!(calls[0].path, "/cups/2026-demo/races/01-opener.json");
    assert_eq!(calls[0].ns.as_deref(), Some("from-toml"));
    assert_eq!(calls[1].method, "DELETE");
    assert_eq!(calls[1].path, "/cups/2026-demo.json");
    assert_eq!(calls[1].ns.as_deref(), Some("from-toml"));

    let _ = shutdown_tx.send(true);
    let _ = handle.await;
    Ok(())
}
