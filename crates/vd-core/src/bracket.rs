//! Pure Bump-Up ("Christmas Tree") Finals partitioning and initial seeding.

use vd_types::{
    FinalBracketNode, FinalIndex, FinalPilotStanding, FinalSlotOrigin, FinalsConfig, TimeTrialEntry,
};

use crate::error::CoreError;

/// Schema-validated target group size bounds (`4..=6`).
const MIN_GROUP_SIZE: u8 = 4;
const MAX_GROUP_SIZE: u8 = 6;
/// Valid heats per Final bounds (`1..=5`).
const MIN_HEATS_PER_FINAL: u8 = 1;
const MAX_HEATS_PER_FINAL: u8 = 5;

/// Computes exact direct-seed Final sizes ordered from `A-Final` (`index 0`) to the lowest Final.
///
/// Enforces the remainder rule `R ∈ [K + 2, N + 1]` for multi-final brackets (`P > N + 1`)
/// so no lower Final ever eliminates only a single pilot.
pub fn compute_final_sizes(
    participant_count: usize,
    target_group_size: u8,
) -> Result<Vec<usize>, CoreError> {
    if !(MIN_GROUP_SIZE..=MAX_GROUP_SIZE).contains(&target_group_size) {
        return Err(CoreError::InvalidGroupSize(target_group_size));
    }
    if participant_count == 0 {
        return Err(CoreError::EmptyRoster);
    }
    let n = usize::from(target_group_size);
    if participant_count <= n + 1 {
        return Ok(vec![participant_count]);
    }
    let k = n / 2;
    let s = n - k;
    let upper_finals = (participant_count - (n + 1)).div_ceil(s);
    let lowest_size = participant_count - upper_finals * s;
    let mut sizes = vec![s; upper_finals];
    sizes.push(lowest_size);
    Ok(sizes)
}

/// Seeds the ordered Bump-Up Finals bracket tree from Time Trial entries (`A-Final` to lowest Final).
pub fn seed_bump_up_bracket(
    entries: &[TimeTrialEntry],
    config: &FinalsConfig,
) -> Result<Vec<FinalBracketNode>, CoreError> {
    if !(MIN_HEATS_PER_FINAL..=MAX_HEATS_PER_FINAL).contains(&config.heats_per_final) {
        return Err(CoreError::InvalidHeatsPerFinal(config.heats_per_final));
    }
    let sizes = compute_final_sizes(entries.len(), config.target_group_size)?;
    let advance_k = config.target_group_size / 2;
    let mut sorted: Vec<&TimeTrialEntry> = entries.iter().collect();
    sorted.sort_by_key(|entry| entry.rank);

    let mut offset = 0_usize;
    let nodes = sizes
        .into_iter()
        .enumerate()
        .map(|(idx, size)| {
            let final_index = FinalIndex::from_index(u8::try_from(idx).unwrap_or(u8::MAX));
            let advance_count = if idx == 0 { 0 } else { advance_k };
            let slice = sorted.get(offset..offset + size).unwrap_or(&[]);
            offset += size;
            build_final_node(final_index, config.heats_per_final, advance_count, slice)
        })
        .collect();
    Ok(nodes)
}

fn build_final_node(
    final_index: FinalIndex,
    heats_total: u8,
    advance_count: u8,
    seeded_entries: &[&TimeTrialEntry],
) -> FinalBracketNode {
    let standings = seeded_entries
        .iter()
        .enumerate()
        .map(|(pos, entry)| FinalPilotStanding {
            pilot_name: entry.pilot_name.clone(),
            uid: entry.uid,
            time_trial_rank: entry.rank,
            origin: FinalSlotOrigin::DirectSeed,
            heat_results: Vec::new(),
            total_points: 0,
            rank_in_final: u32::try_from(pos + 1).unwrap_or(u32::MAX),
            advanced: false,
        })
        .collect();

    FinalBracketNode {
        final_index,
        label: final_index.display_name(),
        heats_total,
        heats_completed: 0,
        advance_count,
        standings,
        completed: false,
    }
}
