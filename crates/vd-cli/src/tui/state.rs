//! Pure TUI keyboard and modal state machine for the Race Director console.

use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use vd_core::{DirectorCommand, EventState, HeatLifecycle};
use vd_types::EventPhase;

const MIN_GROUP_SIZE: u8 = 4;
const MAX_GROUP_SIZE: u8 = 6;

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

/// Interactive modal overlays supported by the TUI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActiveModal {
    /// Yes/No confirmation popup for a [`PendingAction`].
    Confirm(PendingAction),
    /// Scrollable Time Trial roster selector for removing accidental pilots.
    PilotManager {
        /// Zero-based selected pilot row in `EventState::time_trials`.
        selected: usize,
    },
    /// Bracket group-size picker (`4..=6`) during `BracketPreview`.
    GroupSizePicker {
        /// Currently highlighted group size (`4..=6`).
        current: u8,
    },
}

/// Pure UI state maintained across TUI frames outside [`EventState`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TuiUiState {
    /// Currently active modal overlay, if any.
    pub modal: Option<ActiveModal>,
    /// Optional transient status banner displayed in the footer.
    pub status_banner: Option<String>,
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
        return (clear_modal(ui), TuiAction::Quit);
    }
    let Some(modal) = ui.modal else {
        return handle_main_key(ui, state, key.code);
    };
    handle_modal_key(modal, ui.status_banner, state, key.code)
}

/// Returns a concise footer hotkey summary tailored to the active [`EventPhase`].
pub fn hotkey_hints(phase: EventPhase) -> &'static str {
    match phase {
        EventPhase::LobbySetup => "[P] Start Time Trials  [Q] Quit",
        EventPhase::TimeTrials => {
            "[Space] Commit Heat  [D] Discard  [C] Cut Short  [P] Close TT  [R] Remove Pilot  [Q] Quit"
        }
        EventPhase::BracketPreview => {
            "[Space/P] Confirm Bracket  [R] Group Size (4..6)  [B] Reopen TT  [Q] Quit"
        }
        EventPhase::FinalsRunning => {
            "[Space] Commit Heat  [F] Force Commit  [D] Discard  [C] Cut Short  [P] Finalize  [Q] Quit"
        }
        EventPhase::EventCompleted => "[Q] Quit (Event Completed)",
    }
}

fn is_ctrl_c(key: &KeyEvent) -> bool {
    key.modifiers.contains(KeyModifiers::CONTROL) && matches!(key.code, KeyCode::Char('c' | 'C'))
}

fn clear_modal(ui: TuiUiState) -> TuiUiState {
    TuiUiState {
        modal: None,
        status_banner: ui.status_banner,
    }
}

fn with_modal(ui: TuiUiState, modal: ActiveModal) -> TuiUiState {
    TuiUiState {
        modal: Some(modal),
        status_banner: ui.status_banner,
    }
}

fn handle_modal_key(
    modal: ActiveModal,
    status_banner: Option<String>,
    state: &EventState,
    code: KeyCode,
) -> (TuiUiState, TuiAction) {
    match modal {
        ActiveModal::Confirm(action) => handle_confirm_key(action, status_banner, code),
        ActiveModal::PilotManager { selected } => {
            handle_pilot_manager_key(selected, status_banner, state, code)
        }
        ActiveModal::GroupSizePicker { current } => {
            handle_group_size_key(current, status_banner, code)
        }
    }
}

fn handle_confirm_key(
    action: PendingAction,
    status_banner: Option<String>,
    code: KeyCode,
) -> (TuiUiState, TuiAction) {
    match code {
        KeyCode::Char('y' | 'Y') | KeyCode::Enter => (
            TuiUiState {
                modal: None,
                status_banner,
            },
            pending_action_to_tui_action(&action),
        ),
        KeyCode::Char('n' | 'N') | KeyCode::Esc => (
            TuiUiState {
                modal: None,
                status_banner,
            },
            TuiAction::None,
        ),
        _ => (
            TuiUiState {
                modal: Some(ActiveModal::Confirm(action)),
                status_banner,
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
    status_banner: Option<String>,
    state: &EventState,
    code: KeyCode,
) -> (TuiUiState, TuiAction) {
    let max_idx = state.time_trials.len().saturating_sub(1);
    let bounded = selected.min(max_idx);
    match code {
        KeyCode::Up | KeyCode::Char('k' | 'K') => (
            pilot_modal_state(bounded.saturating_sub(1), status_banner),
            TuiAction::None,
        ),
        KeyCode::Down | KeyCode::Char('j' | 'J') => (
            pilot_modal_state(bounded.saturating_add(1).min(max_idx), status_banner),
            TuiAction::None,
        ),
        KeyCode::Delete | KeyCode::Char('x' | 'X') | KeyCode::Enter => {
            remove_selected_pilot(bounded, status_banner, state)
        }
        KeyCode::Esc | KeyCode::Char('q' | 'Q') => (
            TuiUiState {
                modal: None,
                status_banner,
            },
            TuiAction::None,
        ),
        _ => (pilot_modal_state(bounded, status_banner), TuiAction::None),
    }
}

fn pilot_modal_state(selected: usize, status_banner: Option<String>) -> TuiUiState {
    TuiUiState {
        modal: Some(ActiveModal::PilotManager { selected }),
        status_banner,
    }
}

fn remove_selected_pilot(
    selected: usize,
    status_banner: Option<String>,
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
    (
        TuiUiState {
            modal: None,
            status_banner,
        },
        action,
    )
}

fn handle_group_size_key(
    current: u8,
    status_banner: Option<String>,
    code: KeyCode,
) -> (TuiUiState, TuiAction) {
    let clamped = current.clamp(MIN_GROUP_SIZE, MAX_GROUP_SIZE);
    match code {
        KeyCode::Char('4') => (group_modal_state(4, status_banner), TuiAction::None),
        KeyCode::Char('5') => (group_modal_state(5, status_banner), TuiAction::None),
        KeyCode::Char('6') => (group_modal_state(6, status_banner), TuiAction::None),
        KeyCode::Left | KeyCode::Char('h' | 'H') => (
            group_modal_state(clamped.saturating_sub(1).max(MIN_GROUP_SIZE), status_banner),
            TuiAction::None,
        ),
        KeyCode::Right | KeyCode::Char('l' | 'L') => (
            group_modal_state(clamped.saturating_add(1).min(MAX_GROUP_SIZE), status_banner),
            TuiAction::None,
        ),
        KeyCode::Enter => (
            TuiUiState {
                modal: None,
                status_banner,
            },
            TuiAction::Dispatch(DirectorCommand::PreviewBracket {
                group_size: clamped,
            }),
        ),
        KeyCode::Esc | KeyCode::Char('q' | 'Q') => (
            TuiUiState {
                modal: None,
                status_banner,
            },
            TuiAction::None,
        ),
        _ => (group_modal_state(clamped, status_banner), TuiAction::None),
    }
}

fn group_modal_state(current: u8, status_banner: Option<String>) -> TuiUiState {
    TuiUiState {
        modal: Some(ActiveModal::GroupSizePicker { current }),
        status_banner,
    }
}

fn handle_main_key(ui: TuiUiState, state: &EventState, code: KeyCode) -> (TuiUiState, TuiAction) {
    match code {
        KeyCode::Char(' ') => handle_space_key(ui, state),
        KeyCode::Char('f' | 'F') => handle_force_commit_key(ui, state),
        KeyCode::Char('d' | 'D') => (
            with_modal(ui, ActiveModal::Confirm(PendingAction::DiscardHeat)),
            TuiAction::None,
        ),
        KeyCode::Char('c' | 'C') => (
            with_modal(ui, ActiveModal::Confirm(PendingAction::CutHeatShort)),
            TuiAction::None,
        ),
        KeyCode::Char('p' | 'P') => handle_phase_advance_key(ui, state),
        KeyCode::Char('b' | 'B') => handle_reopen_key(ui, state),
        KeyCode::Char('r' | 'R') => handle_roster_or_size_key(ui, state),
        KeyCode::Char('q' | 'Q') => (
            with_modal(ui, ActiveModal::Confirm(PendingAction::Quit)),
            TuiAction::None,
        ),
        _ => (ui, TuiAction::None),
    }
}

fn handle_space_key(ui: TuiUiState, state: &EventState) -> (TuiUiState, TuiAction) {
    if state.phase == EventPhase::BracketPreview {
        return (ui, TuiAction::Dispatch(DirectorCommand::ConfirmBracket));
    }
    let ready = state.heat_tracker.lifecycle == HeatLifecycle::ReadyToCommit
        && matches!(
            state.phase,
            EventPhase::TimeTrials | EventPhase::FinalsRunning
        );
    if ready {
        return (ui, TuiAction::Dispatch(DirectorCommand::CommitHeat));
    }
    (
        TuiUiState {
            modal: ui.modal,
            status_banner: Some(
                "Cannot commit: heat is not ready (wait for finish or use [C]/[F])".to_owned(),
            ),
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
        return (ui, TuiAction::Dispatch(DirectorCommand::ForceCommitHeat));
    }
    (ui, TuiAction::None)
}

fn handle_phase_advance_key(ui: TuiUiState, state: &EventState) -> (TuiUiState, TuiAction) {
    match state.phase {
        EventPhase::LobbySetup => (ui, TuiAction::Dispatch(DirectorCommand::StartTimeTrials)),
        EventPhase::TimeTrials => (
            with_modal(ui, ActiveModal::Confirm(PendingAction::CloseTimeTrials)),
            TuiAction::None,
        ),
        EventPhase::BracketPreview => (ui, TuiAction::Dispatch(DirectorCommand::ConfirmBracket)),
        EventPhase::FinalsRunning if is_event_ready_to_finalize(state) => (
            with_modal(ui, ActiveModal::Confirm(PendingAction::FinalizeEvent)),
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
            with_modal(ui, ActiveModal::Confirm(PendingAction::ReopenTimeTrials)),
            TuiAction::None,
        );
    }
    (ui, TuiAction::None)
}

fn handle_roster_or_size_key(ui: TuiUiState, state: &EventState) -> (TuiUiState, TuiAction) {
    match state.phase {
        EventPhase::TimeTrials if !state.time_trials.is_empty() => (
            with_modal(ui, ActiveModal::PilotManager { selected: 0 }),
            TuiAction::None,
        ),
        EventPhase::BracketPreview => {
            let current = state
                .config
                .finals
                .target_group_size
                .clamp(MIN_GROUP_SIZE, MAX_GROUP_SIZE);
            (
                with_modal(ui, ActiveModal::GroupSizePicker { current }),
                TuiAction::None,
            )
        }
        _ => (ui, TuiAction::None),
    }
}
