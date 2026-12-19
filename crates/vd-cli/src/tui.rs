//! Interactive `ratatui` Race Director TUI state machine, renderer, and terminal loop.

pub mod render;
pub mod state;
pub mod terminal;

pub use render::{TuiRenderModel, render_tui};
pub use state::{
    ActiveModal, HeatEditOutcome, HeatEditRow, PendingAction, TuiAction, TuiUiState,
    build_heat_editor_rows, handle_key_event, hotkey_hints,
};
pub use terminal::{TerminalGuard, run_interactive_tui};
