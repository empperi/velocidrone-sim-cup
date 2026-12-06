#![allow(missing_docs, clippy::indexing_slicing)]

use std::collections::BTreeSet;
use std::error::Error;

use proptest::prelude::*;
use vd_core::{CoreError, compute_final_sizes, seed_bump_up_bracket};
use vd_types::{
    ElapsedMicros, FinalsConfig, PilotUid, RaceTimeMs, TimeTrialEntry, TimeTrialMetric,
};

fn make_entries(count: usize) -> Vec<TimeTrialEntry> {
    (0..count)
        .map(|idx| {
            let rank = u32::try_from(idx + 1).unwrap_or(u32::MAX);
            TimeTrialEntry {
                rank,
                pilot_name: format!("Pilot_{rank:02}"),
                uid: Some(PilotUid::from_raw(u64::from(rank))),
                metric: TimeTrialMetric::ThreeConsecutive {
                    total_ms: RaceTimeMs::from_millis(90_000 + u64::from(rank) * 100),
                },
                best_lap_ms: Some(RaceTimeMs::from_millis(30_000)),
                runs_count: 1,
                achieved_at: ElapsedMicros::from_micros(u64::from(rank) * 1_000),
            }
        })
        .collect()
}

#[test]
fn validates_group_size_heats_and_empty_roster() {
    assert_eq!(compute_final_sizes(0, 4), Err(CoreError::EmptyRoster));
    assert_eq!(
        compute_final_sizes(8, 3),
        Err(CoreError::InvalidGroupSize(3))
    );
    assert_eq!(
        compute_final_sizes(8, 7),
        Err(CoreError::InvalidGroupSize(7))
    );

    let entries = make_entries(4);
    let zero_heats = FinalsConfig {
        heats_per_final: 0,
        ..FinalsConfig::default()
    };
    assert_eq!(
        seed_bump_up_bracket(&entries, &zero_heats),
        Err(CoreError::InvalidHeatsPerFinal(0))
    );
    let six_heats = FinalsConfig {
        heats_per_final: 6,
        ..FinalsConfig::default()
    };
    assert_eq!(
        seed_bump_up_bracket(&entries, &six_heats),
        Err(CoreError::InvalidHeatsPerFinal(6))
    );
}

#[test]
fn matches_design_doc_partition_table_examples() -> Result<(), Box<dyn Error>> {
    let cases = [
        (5, 4, vec![5]),
        (6, 4, vec![2, 4]),
        (7, 4, vec![2, 5]),
        (8, 4, vec![2, 2, 4]),
        (10, 4, vec![2, 2, 2, 4]),
        (11, 4, vec![2, 2, 2, 5]),
        (7, 5, vec![3, 4]),
        (10, 5, vec![3, 3, 4]),
        (11, 5, vec![3, 3, 5]),
        (7, 6, vec![7]),
        (8, 6, vec![3, 5]),
        (10, 6, vec![3, 7]),
        (11, 6, vec![3, 3, 5]),
    ];
    for (p, n, expected) in cases {
        assert_eq!(compute_final_sizes(p, n)?, expected);
    }
    Ok(())
}

#[test]
fn seeds_a_final_through_lowest_final_deterministically() -> Result<(), Box<dyn Error>> {
    let entries = make_entries(10);
    let config = FinalsConfig {
        target_group_size: 4,
        heats_per_final: 5,
        ..FinalsConfig::default()
    };
    let nodes = seed_bump_up_bracket(&entries, &config)?;
    assert_eq!(nodes.len(), 4);
    assert_eq!(
        (
            nodes[0].label.as_str(),
            nodes[0].advance_count,
            nodes[0].standings.len()
        ),
        ("A-Final", 0, 2)
    );
    assert_eq!(
        (
            nodes[0].standings[0].time_trial_rank,
            nodes[0].standings[1].time_trial_rank
        ),
        (1, 2)
    );
    assert_eq!(
        (
            nodes[3].label.as_str(),
            nodes[3].advance_count,
            nodes[3].standings.len()
        ),
        ("D-Final", 2, 4)
    );
    assert_eq!(
        (
            nodes[3].standings[0].time_trial_rank,
            nodes[3].standings[3].time_trial_rank
        ),
        (7, 10)
    );
    Ok(())
}

proptest! {
    #[test]
    fn prop_partition_invariants_across_all_p_1_to_60_and_n_4_to_6(
        p in 1usize..=60,
        n in 4u8..=6,
    ) {
        let sizes = compute_final_sizes(p, n).map_err(|e| TestCaseError::fail(e.to_string()))?;
        let total: usize = sizes.iter().sum();
        prop_assert_eq!(total, p);

        let n_usize = usize::from(n);
        let k = n_usize / 2;
        let s = n_usize - k;

        if p <= n_usize + 1 {
            prop_assert_eq!(sizes, vec![p]);
        } else {
            prop_assert!(sizes.len() >= 2);
            let (last, uppers) = sizes.split_last().ok_or_else(|| TestCaseError::fail("empty"))?;
            for &upper in uppers {
                prop_assert_eq!(upper, s);
            }
            prop_assert!(*last >= k + 2);
            prop_assert!(*last <= n_usize + 1);
        }

        let entries = make_entries(p);
        let cfg = FinalsConfig {
            target_group_size: n,
            heats_per_final: 3,
            ..FinalsConfig::default()
        };
        let bracket = seed_bump_up_bracket(&entries, &cfg).map_err(|e| TestCaseError::fail(e.to_string()))?;
        let mut seen_ranks = BTreeSet::new();
        for node in &bracket {
            for standing in &node.standings {
                prop_assert!(seen_ranks.insert(standing.time_trial_rank));
            }
        }
        prop_assert_eq!(seen_ranks.len(), p);
    }
}
