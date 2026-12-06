//! RAII terminal guard and interactive async `ratatui` event loop.

use std::io::{self, Stdout};
use std::time::Duration;

use crossterm::event::{self, Event};
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use ratatui::backend::CrosstermBackend;
use ratatui::{Frame, Terminal};
use tokio::sync::{mpsc, watch};
use vd_core::{DirectorCommand, EventState};

use crate::session::SessionSnapshot;
use crate::tui::render::{TuiRenderModel, render_tui};
use crate::tui::state::{TuiAction, TuiUiState, handle_key_event};

const TICK_INTERVAL: Duration = Duration::from_millis(50);
const MAX_EVENTS_PER_TICK: usize = 32;

/// RAII terminal wrapper that enables raw mode and the alternate screen on creation
/// and restores normal terminal state unconditionally on [`Drop`].
#[derive(Debug)]
pub struct TerminalGuard {
    terminal: Terminal<CrosstermBackend<Stdout>>,
}

impl TerminalGuard {
    /// Enables raw mode, enters the alternate screen, and initializes a `ratatui` [`Terminal`].
    pub fn new() -> anyhow::Result<Self> {
        enable_raw_mode()?;
        if let Err(err) = execute!(io::stdout(), EnterAlternateScreen) {
            let _ = disable_raw_mode();
            return Err(err.into());
        }
        let backend = CrosstermBackend::new(io::stdout());
        match Terminal::new(backend) {
            Ok(terminal) => Ok(Self { terminal }),
            Err(err) => {
                let _ = execute!(io::stdout(), LeaveAlternateScreen);
                let _ = disable_raw_mode();
                Err(err.into())
            }
        }
    }

    /// Renders a single frame into the managed terminal.
    pub fn draw<F>(&mut self, render_fn: F) -> anyhow::Result<()>
    where
        F: FnOnce(&mut Frame<'_>),
    {
        let _completed = self.terminal.draw(render_fn)?;
        Ok(())
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let _ = disable_raw_mode();
        let _ = execute!(self.terminal.backend_mut(), LeaveAlternateScreen);
        let _ = self.terminal.show_cursor();
    }
}

/// Runs the interactive `ratatui` Race Director TUI until the user quits or the session exits.
pub async fn run_interactive_tui(
    mut snapshot_rx: watch::Receiver<SessionSnapshot>,
    cmd_tx: mpsc::Sender<DirectorCommand>,
    shutdown_tx: watch::Sender<bool>,
) -> anyhow::Result<()> {
    let mut guard = TerminalGuard::new()?;
    let mut ui = TuiUiState::default();
    let mut should_exit = false;

    while !should_exit {
        let snapshot = snapshot_rx.borrow_and_update().clone();
        guard.draw(|frame| {
            render_tui(
                frame,
                &TuiRenderModel {
                    snapshot: &snapshot,
                    ui: &ui,
                },
            );
        })?;

        should_exit = drain_input_events(&mut ui, &snapshot.state, &cmd_tx, &shutdown_tx).await?;
        if !should_exit {
            should_exit = !wait_for_tick_or_snapshot(&mut snapshot_rx).await;
        }
    }

    let _ = shutdown_tx.send(true);
    Ok(())
}

async fn drain_input_events(
    ui: &mut TuiUiState,
    state: &EventState,
    cmd_tx: &mpsc::Sender<DirectorCommand>,
    shutdown_tx: &watch::Sender<bool>,
) -> anyhow::Result<bool> {
    let mut should_exit = false;
    let mut remaining = MAX_EVENTS_PER_TICK;

    while !should_exit && remaining > 0 && event::poll(Duration::ZERO)? {
        remaining -= 1;
        should_exit = process_next_event(ui, state, cmd_tx, shutdown_tx).await?;
    }
    Ok(should_exit)
}

async fn process_next_event(
    ui: &mut TuiUiState,
    state: &EventState,
    cmd_tx: &mpsc::Sender<DirectorCommand>,
    shutdown_tx: &watch::Sender<bool>,
) -> anyhow::Result<bool> {
    let Event::Key(key) = event::read()? else {
        return Ok(false);
    };
    tracing::debug!(
        code = ?key.code,
        modifiers = ?key.modifiers,
        kind = ?key.kind,
        "raw crossterm key event"
    );
    let current_ui = std::mem::take(ui);
    let (mut next_ui, action) = handle_key_event(current_ui, state, key);
    if std::env::var_os("VD_DEBUG_KEYS").is_some() {
        next_ui.status_banner = Some(format!(
            "Key: {:?} {:?} {:?}",
            key.code, key.modifiers, key.kind
        ));
    }
    *ui = next_ui;
    apply_tui_action(action, ui, cmd_tx, shutdown_tx).await
}

async fn apply_tui_action(
    action: TuiAction,
    ui: &mut TuiUiState,
    cmd_tx: &mpsc::Sender<DirectorCommand>,
    shutdown_tx: &watch::Sender<bool>,
) -> anyhow::Result<bool> {
    match action {
        TuiAction::None => Ok(false),
        TuiAction::Quit => {
            let _ = shutdown_tx.send(true);
            Ok(true)
        }
        TuiAction::Dispatch(cmd) => Ok(dispatch_command(cmd, ui, cmd_tx).await),
    }
}

async fn dispatch_command(
    cmd: DirectorCommand,
    ui: &mut TuiUiState,
    cmd_tx: &mpsc::Sender<DirectorCommand>,
) -> bool {
    if cmd_tx.send(cmd).await.is_err() {
        ui.status_banner = Some("Session command channel closed".to_owned());
        return true;
    }
    false
}

async fn wait_for_tick_or_snapshot(snapshot_rx: &mut watch::Receiver<SessionSnapshot>) -> bool {
    tokio::select! {
        res = snapshot_rx.changed() => res.is_ok(),
        () = tokio::time::sleep(TICK_INTERVAL) => true,
    }
}
