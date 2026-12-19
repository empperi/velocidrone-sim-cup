//! Pure TUI keyboard and modal state machine for the Race Director console.

use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use vd_core::{DirectorCommand, EventState, HeatLifecycle};
use vd_types::{EventPhase, FinalBracketNode, FinalIndex, FinalPilotStanding};

const MIN_GROUP_SIZE: u8 = 4;
const MAX_GROUP_SIZE: u8 = 6;
const MIN_HEATS_PER_FINAL: u8 = 1;
const MAX_HEATS_PER_FINAL: u8 = 5;
const BRACKET_SCROLL_STEP: isize = 3;

/// Destructive or phase-changing Race Director actions gated behind a confirmation modal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PendingAction {
    /// Discard the active or pending heat without scoring it.
    DiscardHeat,
    /// Cut the running heat short and score active pilots by current progress.
    CutHeatShort,
    /// Close Time Trials and generate the initial Finals bracket preview.
    CloseTimeTrials,
    /// Reopen Time Trials from `BracketPreview` to run more qualifying heats.
    ReopenTimeTrials,
    /// Finalize the event once `A-Final` is complete and export [`vd_types::EventResult`].
    FinalizeEvent,
    /// Exit the `vd-cli` TUI and shut down the live session.
    Quit,
}

/// Editable per-pilot outcome inside the TUI Heat Editor modal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeatEditOutcome {
    /// Pilot stays in the active finishing order and scores points by position.
    Active,
    /// Pilot is disqualified (`DQ`, `0` points).
    Dq,
    /// Pilot did not start (`DNS`, `0` points).
    Dns,
}

/// Single pilot row shown in `ActiveModal::HeatEditor`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeatEditRow {
    /// Pilot display name.
    pub pilot_name: String,
    /// Editable outcome (`Active`, `Dq`, or `Dns`).
    pub outcome: HeatEditOutcome,
}

/// Interactive modal overlays supported by the TUI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActiveModal {
    /// Yes/No confirmation popup for a [`PendingAction`].
    Confirm(PendingAction),
    /// Scrollable Time Trial roster selector for removing or merging pilots.
    PilotManager {
        /// Zero-based selected pilot row in `EventState::time_trials`.
        selected: usize,
        /// Source pilot name selected for merging into another roster entry, if active.
        merge_source: Option<String>,
    },
    /// Bracket group-size picker (`4..=6`) during `BracketPreview`.
    GroupSizePicker {
        /// Currently highlighted group size (`4..=6`).
        current: u8,
    },
    /// Bracket heats-per-Final picker (`1..=5`) during `BracketPreview`.
    HeatsPerFinalPicker {
        /// Currently highlighted heats per Final (`1..=5`).
        current: u8,
    },
    /// Finishing-order and DQ/DNS override editor for a completed Finals heat.
    HeatEditor {
        /// Zero-based Final index being edited (`0` = `A-Final`).
        final_index: FinalIndex,
        /// `1`-based heat number currently loaded (`1..=heats_completed`).
        heat_number: u8,
        /// Editable pilot rows grouped as `Active`, then `Dq`, then `Dns`.
        rows: Vec<HeatEditRow>,
        /// Zero-based selected row index in `rows`.
        selected: usize,
    },
}

/// Pure UI state maintained across TUI frames outside [`EventState`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TuiUiState {
    /// Currently active modal overlay, if any.
    pub modal: Option<ActiveModal>,
    /// Optional transient status banner displayed in the footer.
    pub status_banner: Option<String>,
    /// Scroll offset (row index) for the Standings panel.
    pub standings_scroll: usize,
    /// Scroll offset (line index) for the Finals Bracket panel.
    pub bracket_scroll: usize,
}

/// Output effect emitted by [`handle_key_event`] for the imperative terminal shell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TuiAction {
    /// No engine command or exit action required.
    None,
    /// Dispatch a [`DirectorCommand`] to the running session loop.
    Dispatch(DirectorCommand),
    /// Exit the TUI and trigger graceful session shutdown.
    Quit,
}

/// Pure reducer mapping a `crossterm` [`KeyEvent`] and [`EventState`] into `(TuiUiState, TuiAction)`.
pub fn handle_key_event(
    ui: TuiUiState,
    state: &EventState,
    key: KeyEvent,
) -> (TuiUiState, TuiAction) {
    if key.kind != KeyEventKind::Press {
        return (ui, TuiAction::None);
    }
    if is_ctrl_c(&key) {
        return (close_modal(ui, true), TuiAction::Quit);
    }
    match ui.modal.clone() {
        Some(modal) => handle_modal_key(modal, ui, state, key.code),
        None => handle_main_key(ui, state, key.code),
    }
}

/// Returns a concise footer hotkey summary tailored to the active [`EventPhase`].
pub fn hotkey_hints(phase: EventPhase) -> &'static str {
    match phase {
        EventPhase::LobbySetup => "[P] Start Time Trials  [Q] Quit",
        EventPhase::TimeTrials => {
            "[Space] Commit Heat  [D] Discard  [C] Cut Short  [P] Close TT  [R] Pilots  [Up/Dn] Scroll  [Q] Quit"
        }
        EventPhase::BracketPreview => {
            "[Space/P] Confirm Bracket  [R] Group Size (4..6)  [H] Heats/Final (1..5)  [B] Reopen TT  [PgUp/PgDn] Scroll  [Q] Quit"
        }
        EventPhase::FinalsRunning => {
            "[Space] Commit Heat  [F] Force Commit  [E] Edit Heat  [D] Discard  [C] Cut Short  [P] Finalize  [Up/Dn] Scroll  [Q] Quit"
        }
        EventPhase::EventCompleted => "[Up/Dn] Scroll  [Q] Quit (Event Completed)",
    }
}

/// Builds editable Heat Editor rows for `heat_number`, grouped as `Active`, `Dq`, then `Dns`.
///
/// Active pilots are sorted by finishing position ascending (breaking ties by pilot name).
/// Pilots in `final_node.standings` missing a result for `heat_number` default to `Dns`.
pub fn build_heat_editor_rows(final_node: &FinalBracketNode, heat_number: u8) -> Vec<HeatEditRow> {
    let mut active: Vec<(u32, String)> = Vec::new();
    let mut dq: Vec<String> = Vec::new();
    let mut dns: Vec<String> = Vec::new();

    for standing in &final_node.standings {
        match classify_heat_row(standing, heat_number) {
            ClassifiedHeatRow::Active(pos, name) => active.push((pos, name)),
            ClassifiedHeatRow::Dq(name) => dq.push(name),
            ClassifiedHeatRow::Dns(name) => dns.push(name),
        }
    }

    active.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    dq.sort();
    dns.sort();

    active
        .into_iter()
        .map(|(_, pilot_name)| HeatEditRow {
            pilot_name,
            outcome: HeatEditOutcome::Active,
        })
        .chain(dq.into_iter().map(|pilot_name| HeatEditRow {
            pilot_name,
            outcome: HeatEditOutcome::Dq,
        }))
        .chain(dns.into_iter().map(|pilot_name| HeatEditRow {
            pilot_name,
            outcome: HeatEditOutcome::Dns,
        }))
        .collect()
}

enum ClassifiedHeatRow {
    Active(u32, String),
    Dq(String),
    Dns(String),
}

fn classify_heat_row(standing: &FinalPilotStanding, heat_number: u8) -> ClassifiedHeatRow {
    let Some(result) = standing
        .heat_results
        .iter()
        .find(|res| res.heat_number == heat_number)
    else {
        return ClassifiedHeatRow::Dns(standing.pilot_name.clone());
    };
    if result.dq {
        return ClassifiedHeatRow::Dq(standing.pilot_name.clone());
    }
    if result.dns {
        return ClassifiedHeatRow::Dns(standing.pilot_name.clone());
    }
    match result.position {
        Some(pos) => ClassifiedHeatRow::Active(pos, standing.pilot_name.clone()),
        None => ClassifiedHeatRow::Dns(standing.pilot_name.clone()),
    }
}

fn is_ctrl_c(key: &KeyEvent) -> bool {
    key.modifiers.contains(KeyModifiers::CONTROL) && matches!(key.code, KeyCode::Char('c' | 'C'))
}

fn close_modal(ui: TuiUiState, clear_banner: bool) -> TuiUiState {
    TuiUiState {
        modal: None,
        status_banner: if clear_banner { None } else { ui.status_banner },
        ..ui
    }
}

fn clear_banner(ui: TuiUiState) -> TuiUiState {
    TuiUiState {
        status_banner: None,
        ..ui
    }
}

fn with_modal(ui: &TuiUiState, modal: ActiveModal) -> TuiUiState {
    TuiUiState {
        modal: Some(modal),
        status_banner: None,
        standings_scroll: ui.standings_scroll,
        bracket_scroll: ui.bracket_scroll,
    }
}

fn handle_modal_key(
    modal: ActiveModal,
    ui: TuiUiState,
    state: &EventState,
    code: KeyCode,
) -> (TuiUiState, TuiAction) {
    match modal {
        ActiveModal::Confirm(action) => handle_confirm_key(action, ui, code),
        ActiveModal::PilotManager {
            selected,
            merge_source,
        } => handle_pilot_manager_key(selected, merge_source, ui, state, code),
        ActiveModal::GroupSizePicker { current } => handle_group_size_key(current, ui, code),
        ActiveModal::HeatsPerFinalPicker { current } => handle_heats_picker_key(current, ui, code),
        ActiveModal::HeatEditor {
            final_index,
            heat_number,
            rows,
            selected,
        } => handle_heat_editor_key(final_index, heat_number, rows, selected, ui, state, code),
    }
}

fn handle_confirm_key(
    action: PendingAction,
    ui: TuiUiState,
    code: KeyCode,
) -> (TuiUiState, TuiAction) {
    match code {
        KeyCode::Char('y' | 'Y') | KeyCode::Enter => {
            (close_modal(ui, true), pending_action_to_tui_action(&action))
        }
        KeyCode::Char('n' | 'N') | KeyCode::Esc => (close_modal(ui, true), TuiAction::None),
        _ => (
            TuiUiState {
                modal: Some(ActiveModal::Confirm(action)),
                ..ui
            },
            TuiAction::None,
        ),
    }
}

fn pending_action_to_tui_action(action: &PendingAction) -> TuiAction {
    match action {
        PendingAction::DiscardHeat => TuiAction::Dispatch(DirectorCommand::DiscardHeat),
        PendingAction::CutHeatShort => TuiAction::Dispatch(DirectorCommand::CutHeatShort),
        PendingAction::CloseTimeTrials => TuiAction::Dispatch(DirectorCommand::CloseTimeTrials),
        PendingAction::ReopenTimeTrials => TuiAction::Dispatch(DirectorCommand::ReopenTimeTrials),
        PendingAction::FinalizeEvent => TuiAction::Dispatch(DirectorCommand::FinalizeEvent),
        PendingAction::Quit => TuiAction::Quit,
    }
}

fn handle_pilot_manager_key(
    selected: usize,
    merge_source: Option<String>,
    ui: TuiUiState,
    state: &EventState,
    code: KeyCode,
) -> (TuiUiState, TuiAction) {
    let max_idx = state.time_trials.len().saturating_sub(1);
    let bounded = selected.min(max_idx);
    match merge_source {
        None => handle_pilot_browse_key(bounded, max_idx, ui, state, code),
        Some(from) => handle_pilot_merge_key(bounded, max_idx, from, ui, state, code),
    }
}

fn handle_pilot_browse_key(
    bounded: usize,
    max_idx: usize,
    ui: TuiUiState,
    state: &EventState,
    code: KeyCode,
) -> (TuiUiState, TuiAction) {
    match code {
        KeyCode::Up | KeyCode::Char('k' | 'K') => (
            pilot_modal_state(bounded.saturating_sub(1), None, ui),
            TuiAction::None,
        ),
        KeyCode::Down | KeyCode::Char('j' | 'J') => (
            pilot_modal_state(bounded.saturating_add(1).min(max_idx), None, ui),
            TuiAction::None,
        ),
        KeyCode::Char('m' | 'M') => start_pilot_merge(bounded, ui, state),
        KeyCode::Delete | KeyCode::Char('x' | 'X') | KeyCode::Enter => {
            remove_selected_pilot(bounded, ui, state)
        }
        KeyCode::Esc | KeyCode::Char('q' | 'Q') => (close_modal(ui, true), TuiAction::None),
        _ => (pilot_modal_state(bounded, None, ui), TuiAction::None),
    }
}

fn start_pilot_merge(
    selected: usize,
    ui: TuiUiState,
    state: &EventState,
) -> (TuiUiState, TuiAction) {
    if state.time_trials.len() < 2 {
        return (
            TuiUiState {
                modal: Some(ActiveModal::PilotManager {
                    selected,
                    merge_source: None,
                }),
                status_banner: Some("Need at least 2 pilots to merge".to_owned()),
                ..ui
            },
            TuiAction::None,
        );
    }
    let source = state
        .time_trials
        .get(selected)
        .map(|entry| entry.pilot_name.clone());
    (pilot_modal_state(selected, source, ui), TuiAction::None)
}

fn handle_pilot_merge_key(
    bounded: usize,
    max_idx: usize,
    from: String,
    ui: TuiUiState,
    state: &EventState,
    code: KeyCode,
) -> (TuiUiState, TuiAction) {
    match code {
        KeyCode::Up | KeyCode::Char('k' | 'K') => (
            pilot_modal_state(bounded.saturating_sub(1), Some(from), ui),
            TuiAction::None,
        ),
        KeyCode::Down | KeyCode::Char('j' | 'J') => (
            pilot_modal_state(bounded.saturating_add(1).min(max_idx), Some(from), ui),
            TuiAction::None,
        ),
        KeyCode::Enter => commit_pilot_merge(bounded, from, ui, state),
        KeyCode::Esc => (
            TuiUiState {
                modal: Some(ActiveModal::PilotManager {
                    selected: bounded,
                    merge_source: None,
                }),
                status_banner: None,
                ..ui
            },
            TuiAction::None,
        ),
        _ => (pilot_modal_state(bounded, Some(from), ui), TuiAction::None),
    }
}

fn commit_pilot_merge(
    selected: usize,
    from: String,
    ui: TuiUiState,
    state: &EventState,
) -> (TuiUiState, TuiAction) {
    let Some(target) = state.time_trials.get(selected) else {
        return (pilot_modal_state(selected, Some(from), ui), TuiAction::None);
    };
    if target.pilot_name == from {
        return (
            TuiUiState {
                modal: Some(ActiveModal::PilotManager {
                    selected,
                    merge_source: Some(from),
                }),
                status_banner: Some("Select a different target pilot".to_owned()),
                ..ui
            },
            TuiAction::None,
        );
    }
    (
        close_modal(ui, true),
        TuiAction::Dispatch(DirectorCommand::RenamePilot {
            from,
            to: target.pilot_name.clone(),
        }),
    )
}

fn pilot_modal_state(selected: usize, merge_source: Option<String>, ui: TuiUiState) -> TuiUiState {
    TuiUiState {
        modal: Some(ActiveModal::PilotManager {
            selected,
            merge_source,
        }),
        ..ui
    }
}

fn remove_selected_pilot(
    selected: usize,
    ui: TuiUiState,
    state: &EventState,
) -> (TuiUiState, TuiAction) {
    let action = state
        .time_trials
        .get(selected)
        .map_or(TuiAction::None, |entry| {
            TuiAction::Dispatch(DirectorCommand::RemovePilot {
                pilot_name: entry.pilot_name.clone(),
            })
        });
    (close_modal(ui, true), action)
}

fn handle_group_size_key(current: u8, ui: TuiUiState, code: KeyCode) -> (TuiUiState, TuiAction) {
    let clamped = current.clamp(MIN_GROUP_SIZE, MAX_GROUP_SIZE);
    match code {
        KeyCode::Char('4') => apply_group_size(&ui, 4),
        KeyCode::Char('5') => apply_group_size(&ui, 5),
        KeyCode::Char('6') => apply_group_size(&ui, 6),
        KeyCode::Left | KeyCode::Char('h' | 'H') => (
            group_modal_state(clamped.saturating_sub(1).max(MIN_GROUP_SIZE), ui),
            TuiAction::None,
        ),
        KeyCode::Right | KeyCode::Char('l' | 'L') => (
            group_modal_state(clamped.saturating_add(1).min(MAX_GROUP_SIZE), ui),
            TuiAction::None,
        ),
        KeyCode::Enter => apply_group_size(&ui, clamped),
        KeyCode::Esc | KeyCode::Char('q' | 'Q') => (close_modal(ui, true), TuiAction::None),
        _ => (group_modal_state(clamped, ui), TuiAction::None),
    }
}

fn apply_group_size(ui: &TuiUiState, size: u8) -> (TuiUiState, TuiAction) {
    let clamped = size.clamp(MIN_GROUP_SIZE, MAX_GROUP_SIZE);
    (
        TuiUiState {
            modal: None,
            status_banner: Some(format!("Bracket preview updated: {clamped} pilots/Final")),
            standings_scroll: ui.standings_scroll,
            bracket_scroll: ui.bracket_scroll,
        },
        TuiAction::Dispatch(DirectorCommand::PreviewBracket {
            group_size: clamped,
        }),
    )
}

fn group_modal_state(current: u8, ui: TuiUiState) -> TuiUiState {
    TuiUiState {
        modal: Some(ActiveModal::GroupSizePicker { current }),
        ..ui
    }
}

fn handle_heats_picker_key(current: u8, ui: TuiUiState, code: KeyCode) -> (TuiUiState, TuiAction) {
    let clamped = current.clamp(MIN_HEATS_PER_FINAL, MAX_HEATS_PER_FINAL);
    match code {
        KeyCode::Char('1') => apply_heats_per_final(&ui, 1),
        KeyCode::Char('2') => apply_heats_per_final(&ui, 2),
        KeyCode::Char('3') => apply_heats_per_final(&ui, 3),
        KeyCode::Char('4') => apply_heats_per_final(&ui, 4),
        KeyCode::Char('5') => apply_heats_per_final(&ui, 5),
        KeyCode::Left | KeyCode::Char('h' | 'H') => (
            heats_modal_state(clamped.saturating_sub(1).max(MIN_HEATS_PER_FINAL), ui),
            TuiAction::None,
        ),
        KeyCode::Right | KeyCode::Char('l' | 'L') => (
            heats_modal_state(clamped.saturating_add(1).min(MAX_HEATS_PER_FINAL), ui),
            TuiAction::None,
        ),
        KeyCode::Enter => apply_heats_per_final(&ui, clamped),
        KeyCode::Esc | KeyCode::Char('q' | 'Q') => (close_modal(ui, true), TuiAction::None),
        _ => (heats_modal_state(clamped, ui), TuiAction::None),
    }
}

fn apply_heats_per_final(ui: &TuiUiState, heats: u8) -> (TuiUiState, TuiAction) {
    let clamped = heats.clamp(MIN_HEATS_PER_FINAL, MAX_HEATS_PER_FINAL);
    (
        TuiUiState {
            modal: None,
            status_banner: Some(format!("Bracket preview updated: {clamped} heat(s)/Final")),
            standings_scroll: ui.standings_scroll,
            bracket_scroll: ui.bracket_scroll,
        },
        TuiAction::Dispatch(DirectorCommand::SetHeatsPerFinal {
            heats_per_final: clamped,
        }),
    )
}

fn heats_modal_state(current: u8, ui: TuiUiState) -> TuiUiState {
    TuiUiState {
        modal: Some(ActiveModal::HeatsPerFinalPicker { current }),
        ..ui
    }
}

fn handle_heat_editor_key(
    final_index: FinalIndex,
    heat_number: u8,
    rows: Vec<HeatEditRow>,
    selected: usize,
    ui: TuiUiState,
    state: &EventState,
    code: KeyCode,
) -> (TuiUiState, TuiAction) {
    let max_idx = rows.len().saturating_sub(1);
    let bounded = selected.min(max_idx);
    match code {
        KeyCode::Left => switch_editor_heat(final_index, heat_number, -1, rows, bounded, ui, state),
        KeyCode::Right => switch_editor_heat(final_index, heat_number, 1, rows, bounded, ui, state),
        KeyCode::Up => {
            let next_sel = bounded.saturating_sub(1);
            editor_noop(final_index, heat_number, (rows, next_sel), ui)
        }
        KeyCode::Down => {
            let next_sel = bounded.saturating_add(1).min(max_idx);
            editor_noop(final_index, heat_number, (rows, next_sel), ui)
        }
        KeyCode::Char('u' | 'U' | 'k' | 'K') => editor_noop(
            final_index,
            heat_number,
            move_active_row(rows, bounded, -1),
            ui,
        ),
        KeyCode::Char('i' | 'I' | 'j' | 'J') => editor_noop(
            final_index,
            heat_number,
            move_active_row(rows, bounded, 1),
            ui,
        ),
        KeyCode::Char('x' | 'X') => {
            let updated = toggle_row_outcome(rows, bounded, HeatEditOutcome::Dq);
            editor_noop(final_index, heat_number, updated, ui)
        }
        KeyCode::Char('n' | 'N') => {
            let updated = toggle_row_outcome(rows, bounded, HeatEditOutcome::Dns);
            editor_noop(final_index, heat_number, updated, ui)
        }
        KeyCode::Enter => commit_heat_editor(final_index, heat_number, &rows, &ui),
        KeyCode::Esc | KeyCode::Char('q' | 'Q') => (close_modal(ui, true), TuiAction::None),
        _ => editor_noop(final_index, heat_number, (rows, bounded), ui),
    }
}

fn editor_noop(
    final_index: FinalIndex,
    heat_number: u8,
    (rows, selected): (Vec<HeatEditRow>, usize),
    ui: TuiUiState,
) -> (TuiUiState, TuiAction) {
    (
        heat_editor_state(final_index, heat_number, rows, selected, ui),
        TuiAction::None,
    )
}

fn heat_editor_state(
    final_index: FinalIndex,
    heat_number: u8,
    rows: Vec<HeatEditRow>,
    selected: usize,
    ui: TuiUiState,
) -> TuiUiState {
    TuiUiState {
        modal: Some(ActiveModal::HeatEditor {
            final_index,
            heat_number,
            rows,
            selected,
        }),
        ..ui
    }
}

fn switch_editor_heat(
    final_index: FinalIndex,
    heat_number: u8,
    delta: i8,
    rows: Vec<HeatEditRow>,
    selected: usize,
    ui: TuiUiState,
    state: &EventState,
) -> (TuiUiState, TuiAction) {
    let Some(node) = state.finals.get(usize::from(final_index.as_u8())) else {
        return (
            heat_editor_state(final_index, heat_number, rows, selected, ui),
            TuiAction::None,
        );
    };
    let max_heat = node.heats_completed.max(1);
    let next_heat = heat_number.saturating_add_signed(delta).clamp(1, max_heat);
    if next_heat == heat_number {
        return (
            heat_editor_state(final_index, heat_number, rows, selected, ui),
            TuiAction::None,
        );
    }
    let next_rows = build_heat_editor_rows(node, next_heat);
    (
        heat_editor_state(final_index, next_heat, next_rows, 0, ui),
        TuiAction::None,
    )
}

fn move_active_row(
    mut rows: Vec<HeatEditRow>,
    selected: usize,
    delta: isize,
) -> (Vec<HeatEditRow>, usize) {
    let is_active = rows
        .get(selected)
        .is_some_and(|row| row.outcome == HeatEditOutcome::Active);
    if !is_active {
        return (rows, selected);
    }
    let active_count = rows
        .iter()
        .filter(|row| row.outcome == HeatEditOutcome::Active)
        .count();
    let max_active_idx = active_count.saturating_sub(1);
    let target = selected.saturating_add_signed(delta).min(max_active_idx);
    if target == selected {
        return (rows, selected);
    }
    rows.swap(selected, target);
    (rows, target)
}

fn toggle_row_outcome(
    rows: Vec<HeatEditRow>,
    selected: usize,
    flag: HeatEditOutcome,
) -> (Vec<HeatEditRow>, usize) {
    let Some(target_name) = rows.get(selected).map(|row| row.pilot_name.clone()) else {
        return (rows, selected);
    };
    let updated: Vec<HeatEditRow> = rows
        .into_iter()
        .enumerate()
        .map(|(idx, row)| {
            if idx != selected {
                return row;
            }
            let outcome = if row.outcome == flag {
                HeatEditOutcome::Active
            } else {
                flag
            };
            HeatEditRow { outcome, ..row }
        })
        .collect();
    let regrouped = regroup_heat_rows(updated);
    let next_sel = regrouped
        .iter()
        .position(|row| row.pilot_name == target_name)
        .unwrap_or(selected);
    (regrouped, next_sel)
}

fn regroup_heat_rows(rows: Vec<HeatEditRow>) -> Vec<HeatEditRow> {
    let mut active = Vec::new();
    let mut dq = Vec::new();
    let mut dns = Vec::new();
    for row in rows {
        match row.outcome {
            HeatEditOutcome::Active => active.push(row),
            HeatEditOutcome::Dq => dq.push(row),
            HeatEditOutcome::Dns => dns.push(row),
        }
    }
    active.into_iter().chain(dq).chain(dns).collect()
}

fn commit_heat_editor(
    final_index: FinalIndex,
    heat_number: u8,
    rows: &[HeatEditRow],
    ui: &TuiUiState,
) -> (TuiUiState, TuiAction) {
    let ordered_pilots = collect_outcome_names(rows, HeatEditOutcome::Active);
    let dq_pilots = collect_outcome_names(rows, HeatEditOutcome::Dq);
    let dns_pilots = collect_outcome_names(rows, HeatEditOutcome::Dns);
    (
        TuiUiState {
            modal: None,
            status_banner: Some(format!("Updated heat #{heat_number} results")),
            standings_scroll: ui.standings_scroll,
            bracket_scroll: ui.bracket_scroll,
        },
        TuiAction::Dispatch(DirectorCommand::AdjustHeatResults {
            final_index,
            heat_number,
            ordered_pilots,
            dq_pilots,
            dns_pilots,
            note: Some("Manual RD adjustment".to_owned()),
        }),
    )
}

fn collect_outcome_names(rows: &[HeatEditRow], outcome: HeatEditOutcome) -> Vec<String> {
    rows.iter()
        .filter(|row| row.outcome == outcome)
        .map(|row| row.pilot_name.clone())
        .collect()
}

fn handle_main_key(ui: TuiUiState, state: &EventState, code: KeyCode) -> (TuiUiState, TuiAction) {
    match code {
        KeyCode::Char(' ') => handle_space_key(ui, state),
        KeyCode::Char('f' | 'F') => handle_force_commit_key(ui, state),
        KeyCode::Char('e' | 'E') => handle_edit_heat_key(ui, state),
        KeyCode::Char('d' | 'D') => (
            with_modal(&ui, ActiveModal::Confirm(PendingAction::DiscardHeat)),
            TuiAction::None,
        ),
        KeyCode::Char('c' | 'C') => (
            with_modal(&ui, ActiveModal::Confirm(PendingAction::CutHeatShort)),
            TuiAction::None,
        ),
        KeyCode::Char('p' | 'P') => handle_phase_advance_key(ui, state),
        KeyCode::Char('b' | 'B') => handle_reopen_key(ui, state),
        KeyCode::Char('r' | 'R') => handle_roster_or_size_key(ui, state),
        KeyCode::Char('h' | 'H') => handle_heats_key(ui, state),
        KeyCode::Up => (scroll_standings(ui, state, -1), TuiAction::None),
        KeyCode::Down => (scroll_standings(ui, state, 1), TuiAction::None),
        KeyCode::PageUp | KeyCode::Char('[') => {
            (scroll_bracket(ui, -BRACKET_SCROLL_STEP), TuiAction::None)
        }
        KeyCode::PageDown | KeyCode::Char(']') => {
            (scroll_bracket(ui, BRACKET_SCROLL_STEP), TuiAction::None)
        }
        KeyCode::Char('q' | 'Q') => (
            with_modal(&ui, ActiveModal::Confirm(PendingAction::Quit)),
            TuiAction::None,
        ),
        _ => (ui, TuiAction::None),
    }
}

fn handle_edit_heat_key(ui: TuiUiState, state: &EventState) -> (TuiUiState, TuiAction) {
    if state.phase != EventPhase::FinalsRunning {
        return (ui, TuiAction::None);
    }
    let Some(node) = state.active_final().filter(|n| n.heats_completed > 0) else {
        return (
            TuiUiState {
                status_banner: Some("No completed heats to edit yet".to_owned()),
                ..ui
            },
            TuiAction::None,
        );
    };
    let heat_number = node.heats_completed;
    let rows = build_heat_editor_rows(node, heat_number);
    (
        with_modal(
            &ui,
            ActiveModal::HeatEditor {
                final_index: node.final_index,
                heat_number,
                rows,
                selected: 0,
            },
        ),
        TuiAction::None,
    )
}

fn standings_row_count(state: &EventState) -> usize {
    match state.phase {
        EventPhase::FinalsRunning | EventPhase::EventCompleted => state
            .active_final()
            .or_else(|| state.finals.first())
            .map_or(0, |node| node.standings.len()),
        EventPhase::LobbySetup | EventPhase::TimeTrials | EventPhase::BracketPreview => {
            state.time_trials.len()
        }
    }
}

fn scroll_standings(ui: TuiUiState, state: &EventState, delta: isize) -> TuiUiState {
    let max_idx = standings_row_count(state).saturating_sub(1);
    let next = ui
        .standings_scroll
        .saturating_add_signed(delta)
        .min(max_idx);
    TuiUiState {
        standings_scroll: next,
        ..ui
    }
}

fn scroll_bracket(ui: TuiUiState, delta: isize) -> TuiUiState {
    TuiUiState {
        bracket_scroll: ui.bracket_scroll.saturating_add_signed(delta),
        ..ui
    }
}

fn handle_space_key(ui: TuiUiState, state: &EventState) -> (TuiUiState, TuiAction) {
    if state.phase == EventPhase::BracketPreview {
        return (
            clear_banner(ui),
            TuiAction::Dispatch(DirectorCommand::ConfirmBracket),
        );
    }
    let ready = state.heat_tracker.lifecycle == HeatLifecycle::ReadyToCommit
        && matches!(
            state.phase,
            EventPhase::TimeTrials | EventPhase::FinalsRunning
        );
    if ready {
        return (
            clear_banner(ui),
            TuiAction::Dispatch(DirectorCommand::CommitHeat),
        );
    }
    (
        TuiUiState {
            status_banner: Some(
                "Cannot commit: heat is not ready (wait for finish or use [C]/[F])".to_owned(),
            ),
            ..ui
        },
        TuiAction::None,
    )
}

fn handle_force_commit_key(ui: TuiUiState, state: &EventState) -> (TuiUiState, TuiAction) {
    let heat_has_active_pilots = state.heat_tracker.lifecycle == HeatLifecycle::Running
        && !state.heat_tracker.pilots.is_empty();
    let can_force = state.phase == EventPhase::FinalsRunning
        && (state.heat_tracker.lifecycle == HeatLifecycle::ReadyToCommit || heat_has_active_pilots);
    if can_force {
        return (
            clear_banner(ui),
            TuiAction::Dispatch(DirectorCommand::ForceCommitHeat),
        );
    }
    (ui, TuiAction::None)
}

fn handle_phase_advance_key(ui: TuiUiState, state: &EventState) -> (TuiUiState, TuiAction) {
    match state.phase {
        EventPhase::LobbySetup => (
            clear_banner(ui),
            TuiAction::Dispatch(DirectorCommand::StartTimeTrials),
        ),
        EventPhase::TimeTrials => (
            with_modal(&ui, ActiveModal::Confirm(PendingAction::CloseTimeTrials)),
            TuiAction::None,
        ),
        EventPhase::BracketPreview => (
            clear_banner(ui),
            TuiAction::Dispatch(DirectorCommand::ConfirmBracket),
        ),
        EventPhase::FinalsRunning if is_event_ready_to_finalize(state) => (
            with_modal(&ui, ActiveModal::Confirm(PendingAction::FinalizeEvent)),
            TuiAction::None,
        ),
        EventPhase::FinalsRunning | EventPhase::EventCompleted => (ui, TuiAction::None),
    }
}

fn is_event_ready_to_finalize(state: &EventState) -> bool {
    !state.finals.is_empty() && state.finals.iter().all(|node| node.completed)
}

fn handle_reopen_key(ui: TuiUiState, state: &EventState) -> (TuiUiState, TuiAction) {
    if state.phase == EventPhase::BracketPreview {
        return (
            with_modal(&ui, ActiveModal::Confirm(PendingAction::ReopenTimeTrials)),
            TuiAction::None,
        );
    }
    (ui, TuiAction::None)
}

fn handle_roster_or_size_key(ui: TuiUiState, state: &EventState) -> (TuiUiState, TuiAction) {
    match state.phase {
        EventPhase::TimeTrials if !state.time_trials.is_empty() => (
            with_modal(
                &ui,
                ActiveModal::PilotManager {
                    selected: 0,
                    merge_source: None,
                },
            ),
            TuiAction::None,
        ),
        EventPhase::BracketPreview => {
            let current = state
                .config
                .finals
                .target_group_size
                .clamp(MIN_GROUP_SIZE, MAX_GROUP_SIZE);
            (
                with_modal(&ui, ActiveModal::GroupSizePicker { current }),
                TuiAction::None,
            )
        }
        _ => (ui, TuiAction::None),
    }
}

fn handle_heats_key(ui: TuiUiState, state: &EventState) -> (TuiUiState, TuiAction) {
    if state.phase == EventPhase::BracketPreview {
        let current = state
            .config
            .finals
            .heats_per_final
            .clamp(MIN_HEATS_PER_FINAL, MAX_HEATS_PER_FINAL);
        return (
            with_modal(&ui, ActiveModal::HeatsPerFinalPicker { current }),
            TuiAction::None,
        );
    }
    (ui, TuiAction::None)
}
