//! Interactive `ratatui` Race Director TUI state machine, renderer, and terminal loop.

pub mod render;
pub mod state;
pub mod terminal;

pub use render::{TuiRenderModel, render_tui};
pub use state::{
    ActiveModal, PendingAction, TuiAction, TuiUiState, handle_key_event, hotkey_hints,
};
pub use terminal::{TerminalGuard, run_interactive_tui};
