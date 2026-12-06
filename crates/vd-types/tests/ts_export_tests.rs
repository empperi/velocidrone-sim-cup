#![allow(missing_docs, clippy::indexing_slicing)]

use std::fs;
use std::path::PathBuf;

use ts_rs::{ExportError, TS};
use vd_types::config::{CupConfig, EventConfig, FinalsConfig};
use vd_types::ids::{FinalIndex, PilotUid, RaceTimeMs};
use vd_types::state::{
    ActivePilotProgress, DirectorAlert, EventPhase, EventResult, FinalBracketNode,
    FinalPilotStanding, FinalSlotOrigin, LiveActiveHeat, LiveBracketState, LiveEventMeta,
    OverallStanding, PilotHeatResult, TimeTrialEntry, TimeTrialMetric,
};
use vd_types::time::{ElapsedMicros, UnixMicros};

fn generated_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("web")
        .join("src")
        .join("generated")
}

fn export_all_bindings() -> Result<(), ExportError> {
    UnixMicros::export_all()?;
    ElapsedMicros::export_all()?;
    PilotUid::export_all()?;
    RaceTimeMs::export_all()?;
    FinalIndex::export_all()?;
    FinalsConfig::export_all()?;
    EventConfig::export_all()?;
    CupConfig::export_all()?;
    EventPhase::export_all()?;
    LiveEventMeta::export_all()?;
    TimeTrialMetric::export_all()?;
    TimeTrialEntry::export_all()?;
    PilotHeatResult::export_all()?;
    FinalSlotOrigin::export_all()?;
    FinalPilotStanding::export_all()?;
    FinalBracketNode::export_all()?;
    LiveBracketState::export_all()?;
    ActivePilotProgress::export_all()?;
    LiveActiveHeat::export_all()?;
    DirectorAlert::export_all()?;
    OverallStanding::export_all()?;
    EventResult::export_all()
}

#[test]
fn exports_expected_typescript_files_without_bigint() {
    export_all_bindings().unwrap();

    let dir = generated_dir();
    let required = [
        "UnixMicros.ts",
        "ElapsedMicros.ts",
        "PilotUid.ts",
        "RaceTimeMs.ts",
        "FinalIndex.ts",
        "EventConfig.ts",
        "CupConfig.ts",
        "LiveEventMeta.ts",
        "LiveBracketState.ts",
        "LiveActiveHeat.ts",
        "DirectorAlert.ts",
        "EventResult.ts",
    ];

    for file in required {
        let path = dir.join(file);
        assert!(path.exists(), "missing generated file: {}", path.display());
        let contents = fs::read_to_string(&path).unwrap();
        assert!(
            !contents.contains("bigint"),
            "{file} should not contain bigint:\n{contents}"
        );
    }
}

#[test]
fn primitive_wrappers_export_as_typescript_number() {
    export_all_bindings().unwrap();
    let dir = generated_dir();

    for num_file in [
        "UnixMicros.ts",
        "ElapsedMicros.ts",
        "PilotUid.ts",
        "RaceTimeMs.ts",
        "FinalIndex.ts",
    ] {
        let contents = fs::read_to_string(dir.join(num_file)).unwrap();
        assert!(
            contents.contains("number"),
            "{num_file} should map to TypeScript number:\n{contents}"
        );
    }
}
