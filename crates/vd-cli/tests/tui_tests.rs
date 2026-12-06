#![allow(missing_docs, clippy::indexing_slicing)]

use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use vd_cli::{
    ActiveModal, ConnectionStatus, PendingAction, SessionSnapshot, TuiAction, TuiRenderModel,
    TuiUiState, handle_key_event, hotkey_hints, render_tui,
};
use vd_core::{DirectorCommand, EventState, HeatLifecycle, apply_command, apply_protocol_event};
use vd_types::{
    DirectorAlert, EventConfig, EventPhase, FinalsConfig, PilotTelemetry, PilotUid, RaceAction,
    RaceTimeMs, UnixMicros, VelocidroneEvent,
};

fn key_press(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

fn key_with_modifiers(code: KeyCode, modifiers: KeyModifiers) -> KeyEvent {
    KeyEvent::new(code, modifiers)
}

fn key_release(code: KeyCode) -> KeyEvent {
    let mut ev = KeyEvent::new(code, KeyModifiers::NONE);
    ev.kind = KeyEventKind::Release;
    ev
}

fn sample_config() -> EventConfig {
    EventConfig {
        event_id: "cup-test".to_owned(),
        title: "Sim Cup Qualifier".to_owned(),
        track_name: "Karting Track".to_owned(),
        finals: FinalsConfig {
            target_group_size: 4,
            heats_per_final: 2,
            points_table: vec![10, 8, 6, 4],
            tie_break_by_time_trial_rank: true,
        },
    }
}

fn pilot(uid: u64, pos: u32, lap: u32, gate: u32, time_ms: u64, finished: bool) -> PilotTelemetry {
    PilotTelemetry {
        uid: PilotUid::from_raw(uid),
        time_ms: RaceTimeMs::from_millis(time_ms),
        lap,
        gate,
        position: pos,
        finished,
        colour: "ffffff".to_owned(),
    }
}

fn feed_heat_and_finish(
    state: EventState,
    t0: u64,
    pilots: &[(&str, u64, u32, u64)],
) -> EventState {
    let (mut s, _) = apply_protocol_event(
        state,
        UnixMicros::from_micros(t0),
        &VelocidroneEvent::RaceStatus(RaceAction::Start),
    );

    let mut frame_pilots = BTreeMap::new();
    for (idx, (name, uid, _laps, time_ms)) in pilots.iter().enumerate() {
        frame_pilots.insert(
            (*name).to_owned(),
            pilot(
                *uid,
                u32::try_from(idx + 1).unwrap_or(1),
                3,
                1,
                *time_ms,
                true,
            ),
        );
    }
    let (next, _) = apply_protocol_event(
        s,
        UnixMicros::from_micros(t0 + 10_000),
        &VelocidroneEvent::RaceData {
            pilots: frame_pilots,
        },
    );
    s = next;

    let (finished, _) = apply_protocol_event(
        s,
        UnixMicros::from_micros(t0 + 20_000),
        &VelocidroneEvent::RaceStatus(RaceAction::RaceFinished),
    );
    finished
}

fn state_in_time_trials_with_pilots(count: usize) -> anyhow::Result<EventState> {
    let t0 = UnixMicros::from_micros(1_000_000);
    let initial = EventState::new(sample_config(), t0);
    let (mut state, _) = apply_command(initial, t0, DirectorCommand::StartTimeTrials)?;

    let names = ["Alpha", "Bravo", "Charlie", "Delta", "Echo", "Foxtrot"];
    let mut data = Vec::new();
    for (i, name) in names.iter().take(count).enumerate() {
        data.push((
            *name,
            u64::try_from(i + 1)?,
            3_u32,
            30_000 + u64::try_from(i)? * 1_000,
        ));
    }
    state = feed_heat_and_finish(state, 2_000_000, &data);
    let (committed, _) = apply_command(
        state,
        UnixMicros::from_micros(3_000_000),
        DirectorCommand::CommitHeat,
    )?;
    Ok(committed)
}

fn render_to_text(snapshot: &SessionSnapshot, ui: &TuiUiState) -> anyhow::Result<String> {
    let mut terminal = Terminal::new(TestBackend::new(120, 40))?;
    terminal.draw(|frame| {
        render_tui(frame, &TuiRenderModel { snapshot, ui });
    })?;
    Ok(buffer_to_string(terminal.backend().buffer()))
}

fn buffer_to_string(buf: &Buffer) -> String {
    let mut out = String::new();
    for y in 0..buf.area.height {
        for x in 0..buf.area.width {
            out.push_str(buf[(x, y)].symbol());
        }
        out.push('\n');
    }
    out
}

#[test]
fn ignores_key_release_and_repeat_events() {
    let state = EventState::new(sample_config(), UnixMicros::from_micros(100));
    let ui = TuiUiState::default();

    let (next_ui, action) = handle_key_event(ui.clone(), &state, key_release(KeyCode::Char('q')));
    assert_eq!(next_ui, ui);
    assert_eq!(action, TuiAction::None);

    let mut repeat = key_press(KeyCode::Char('p'));
    repeat.kind = KeyEventKind::Repeat;
    let (next_ui2, action2) = handle_key_event(ui.clone(), &state, repeat);
    assert_eq!(next_ui2, ui);
    assert_eq!(action2, TuiAction::None);
}

#[test]
fn discard_heat_confirmation_flow_confirm_and_cancel() -> anyhow::Result<()> {
    let state = state_in_time_trials_with_pilots(2)?;
    let (ui_modal, action) =
        handle_key_event(TuiUiState::default(), &state, key_press(KeyCode::Char('d')));
    assert_eq!(action, TuiAction::None);
    assert_eq!(
        ui_modal.modal,
        Some(ActiveModal::Confirm(PendingAction::DiscardHeat))
    );

    let (ui_cancelled, cancel_action) =
        handle_key_event(ui_modal.clone(), &state, key_press(KeyCode::Char('n')));
    assert_eq!(cancel_action, TuiAction::None);
    assert_eq!(ui_cancelled.modal, None);

    let (ui_confirmed, confirm_action) =
        handle_key_event(ui_modal, &state, key_press(KeyCode::Char('y')));
    assert_eq!(ui_confirmed.modal, None);
    assert_eq!(
        confirm_action,
        TuiAction::Dispatch(DirectorCommand::DiscardHeat)
    );
    Ok(())
}

#[test]
fn space_commits_ready_heat_and_confirms_bracket_preview() -> anyhow::Result<()> {
    let base = state_in_time_trials_with_pilots(4)?;
    let ready_state = feed_heat_and_finish(base.clone(), 4_000_000, &[("Alpha", 1, 3, 29_000)]);
    assert_eq!(
        ready_state.heat_tracker.lifecycle,
        HeatLifecycle::ReadyToCommit
    );

    let (_ui, commit_action) = handle_key_event(
        TuiUiState::default(),
        &ready_state,
        key_press(KeyCode::Char(' ')),
    );
    assert_eq!(
        commit_action,
        TuiAction::Dispatch(DirectorCommand::CommitHeat)
    );

    let (preview_state, _) = apply_command(
        base,
        UnixMicros::from_micros(5_000_000),
        DirectorCommand::CloseTimeTrials,
    )?;
    assert_eq!(preview_state.phase, EventPhase::BracketPreview);

    let (_ui, confirm_action) = handle_key_event(
        TuiUiState::default(),
        &preview_state,
        key_press(KeyCode::Char(' ')),
    );
    assert_eq!(
        confirm_action,
        TuiAction::Dispatch(DirectorCommand::ConfirmBracket)
    );
    Ok(())
}

#[test]
fn force_commit_key_triggers_only_when_finals_ready_to_commit() -> anyhow::Result<()> {
    let tt_state = state_in_time_trials_with_pilots(4)?;
    let (preview, _) = apply_command(
        tt_state,
        UnixMicros::from_micros(4_000_000),
        DirectorCommand::CloseTimeTrials,
    )?;
    let (finals_idle, _) = apply_command(
        preview,
        UnixMicros::from_micros(5_000_000),
        DirectorCommand::ConfirmBracket,
    )?;

    let (_, idle_action) = handle_key_event(
        TuiUiState::default(),
        &finals_idle,
        key_press(KeyCode::Char('f')),
    );
    assert_eq!(idle_action, TuiAction::None);

    let finals_ready = feed_heat_and_finish(finals_idle, 6_000_000, &[("Alpha", 1, 3, 28_000)]);
    let (_, force_action) = handle_key_event(
        TuiUiState::default(),
        &finals_ready,
        key_press(KeyCode::Char('f')),
    );
    assert_eq!(
        force_action,
        TuiAction::Dispatch(DirectorCommand::ForceCommitHeat)
    );
    Ok(())
}

#[test]
fn phase_advance_key_p_follows_event_lifecycle() -> anyhow::Result<()> {
    let t0 = UnixMicros::from_micros(1_000);
    let lobby = EventState::new(sample_config(), t0);
    let (_, start_action) =
        handle_key_event(TuiUiState::default(), &lobby, key_press(KeyCode::Char('p')));
    assert_eq!(
        start_action,
        TuiAction::Dispatch(DirectorCommand::StartTimeTrials)
    );

    let tt = state_in_time_trials_with_pilots(4)?;
    let (ui_close, close_action) =
        handle_key_event(TuiUiState::default(), &tt, key_press(KeyCode::Char('p')));
    assert_eq!(close_action, TuiAction::None);
    assert_eq!(
        ui_close.modal,
        Some(ActiveModal::Confirm(PendingAction::CloseTimeTrials))
    );
    let (ui_closed, close_confirmed) = handle_key_event(ui_close, &tt, key_press(KeyCode::Enter));
    assert_eq!(ui_closed.modal, None);
    assert_eq!(
        close_confirmed,
        TuiAction::Dispatch(DirectorCommand::CloseTimeTrials)
    );

    let (preview, _) = apply_command(tt, t0, DirectorCommand::CloseTimeTrials)?;
    let (_, confirm_action) = handle_key_event(
        TuiUiState::default(),
        &preview,
        key_press(KeyCode::Char('p')),
    );
    assert_eq!(
        confirm_action,
        TuiAction::Dispatch(DirectorCommand::ConfirmBracket)
    );

    let (mut finals, _) = apply_command(preview, t0, DirectorCommand::ConfirmBracket)?;
    finals.finals[0].completed = true;
    let (ui_fin, fin_action) = handle_key_event(
        TuiUiState::default(),
        &finals,
        key_press(KeyCode::Char('p')),
    );
    assert_eq!(fin_action, TuiAction::None);
    assert_eq!(
        ui_fin.modal,
        Some(ActiveModal::Confirm(PendingAction::FinalizeEvent))
    );
    let (_, finalize_confirmed) = handle_key_event(ui_fin, &finals, key_press(KeyCode::Char('y')));
    assert_eq!(
        finalize_confirmed,
        TuiAction::Dispatch(DirectorCommand::FinalizeEvent)
    );
    Ok(())
}

#[test]
fn bracket_preview_group_size_picker_updates_and_applies() -> anyhow::Result<()> {
    let tt = state_in_time_trials_with_pilots(6)?;
    let (preview, _) = apply_command(
        tt,
        UnixMicros::from_micros(4_000_000),
        DirectorCommand::CloseTimeTrials,
    )?;

    let (ui_picker, _) = handle_key_event(
        TuiUiState::default(),
        &preview,
        key_press(KeyCode::Char('r')),
    );
    assert_eq!(
        ui_picker.modal,
        Some(ActiveModal::GroupSizePicker { current: 4 })
    );

    let (ui_5, _) = handle_key_event(ui_picker, &preview, key_press(KeyCode::Char('5')));
    let (ui_6, _) = handle_key_event(ui_5, &preview, key_press(KeyCode::Right));
    let (ui_back_5, _) = handle_key_event(ui_6, &preview, key_press(KeyCode::Left));
    assert_eq!(
        ui_back_5.modal,
        Some(ActiveModal::GroupSizePicker { current: 5 })
    );

    let (ui_done, preview_action) =
        handle_key_event(ui_back_5, &preview, key_press(KeyCode::Enter));
    assert_eq!(ui_done.modal, None);
    assert_eq!(
        preview_action,
        TuiAction::Dispatch(DirectorCommand::PreviewBracket { group_size: 5 })
    );
    Ok(())
}

#[test]
fn bracket_preview_reopen_time_trials_requires_confirmation() -> anyhow::Result<()> {
    let tt = state_in_time_trials_with_pilots(6)?;
    let (preview, _) = apply_command(
        tt,
        UnixMicros::from_micros(4_000_000),
        DirectorCommand::CloseTimeTrials,
    )?;

    let (ui_reopen, _) = handle_key_event(
        TuiUiState::default(),
        &preview,
        key_press(KeyCode::Char('b')),
    );
    assert_eq!(
        ui_reopen.modal,
        Some(ActiveModal::Confirm(PendingAction::ReopenTimeTrials))
    );
    let (_, reopen_action) = handle_key_event(ui_reopen, &preview, key_press(KeyCode::Char('y')));
    assert_eq!(
        reopen_action,
        TuiAction::Dispatch(DirectorCommand::ReopenTimeTrials)
    );
    Ok(())
}

#[test]
fn time_trials_pilot_manager_removes_selected_pilot() -> anyhow::Result<()> {
    let tt = state_in_time_trials_with_pilots(3)?;
    let expected_second = tt.time_trials[1].pilot_name.clone();

    let (ui_mgr, _) = handle_key_event(TuiUiState::default(), &tt, key_press(KeyCode::Char('r')));
    assert_eq!(
        ui_mgr.modal,
        Some(ActiveModal::PilotManager { selected: 0 })
    );

    let (ui_down, _) = handle_key_event(ui_mgr, &tt, key_press(KeyCode::Down));
    assert_eq!(
        ui_down.modal,
        Some(ActiveModal::PilotManager { selected: 1 })
    );

    let (ui_removed, remove_action) = handle_key_event(ui_down, &tt, key_press(KeyCode::Delete));
    assert_eq!(ui_removed.modal, None);
    assert_eq!(
        remove_action,
        TuiAction::Dispatch(DirectorCommand::RemovePilot {
            pilot_name: expected_second,
        })
    );
    Ok(())
}

#[test]
fn quit_modal_and_ctrl_c_and_hotkey_hints() {
    let state = EventState::new(sample_config(), UnixMicros::from_micros(1));
    let (ui_quit, action) =
        handle_key_event(TuiUiState::default(), &state, key_press(KeyCode::Char('q')));
    assert_eq!(action, TuiAction::None);
    assert_eq!(
        ui_quit.modal,
        Some(ActiveModal::Confirm(PendingAction::Quit))
    );

    let (ui_confirmed, confirm_quit) =
        handle_key_event(ui_quit, &state, key_press(KeyCode::Char('y')));
    assert_eq!(ui_confirmed.modal, None);
    assert_eq!(confirm_quit, TuiAction::Quit);

    let (_, ctrl_c_action) = handle_key_event(
        TuiUiState::default(),
        &state,
        key_with_modifiers(KeyCode::Char('c'), KeyModifiers::CONTROL),
    );
    assert_eq!(ctrl_c_action, TuiAction::Quit);

    for phase in [
        EventPhase::LobbySetup,
        EventPhase::TimeTrials,
        EventPhase::BracketPreview,
        EventPhase::FinalsRunning,
        EventPhase::EventCompleted,
    ] {
        assert!(!hotkey_hints(phase).is_empty());
    }
}

#[test]
fn render_tui_time_trials_displays_active_heat_and_standings() -> anyhow::Result<()> {
    let tt_state = state_in_time_trials_with_pilots(6)?;
    let local_ws_addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 9000);
    let tt_running = feed_heat_and_finish(
        tt_state,
        4_000_000,
        &[("Alpha", 1, 3, 28_500), ("Bravo", 2, 3, 29_100)],
    );
    let snapshot = SessionSnapshot {
        state: tt_running,
        connection: ConnectionStatus::Replaying,
        alerts: vec![DirectorAlert::HeatReadyToCommit { heat_number: 2 }],
        recent_logs: vec!["Replaying sample.jsonl".to_owned()],
        local_ws_addr,
        firebase_enabled: false,
    };
    let text = render_to_text(&snapshot, &TuiUiState::default())?;
    assert!(text.contains("REPLAYING"));
    assert!(text.contains("TimeTrials"));
    assert!(text.contains("http://127.0.0.1:9000"));
    assert!(text.contains("LOCAL ONLY"));
    assert!(text.contains("Alpha"));
    assert!(text.contains("Bravo"));
    assert!(text.contains("Time Trial Standings"));
    assert!(text.contains("READY TO COMMIT"));
    Ok(())
}

#[test]
fn render_tui_bracket_preview_displays_nodes_and_modal() -> anyhow::Result<()> {
    let tt_state = state_in_time_trials_with_pilots(6)?;
    let (preview_state, _) = apply_command(
        tt_state,
        UnixMicros::from_micros(5_000_000),
        DirectorCommand::CloseTimeTrials,
    )?;
    let snapshot = SessionSnapshot {
        state: preview_state,
        connection: ConnectionStatus::Connected("192.168.1.50:60003".to_owned()),
        alerts: Vec::new(),
        recent_logs: Vec::new(),
        local_ws_addr: SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 9000),
        firebase_enabled: true,
    };
    let ui = TuiUiState {
        modal: Some(ActiveModal::GroupSizePicker { current: 4 }),
        status_banner: None,
    };
    let text = render_to_text(&snapshot, &ui)?;
    assert!(text.contains("CONNECTED"));
    assert!(text.contains("BracketPreview"));
    assert!(text.contains("RTDB + LOCAL"));
    assert!(text.contains("A-Final"));
    assert!(text.contains("B-Final"));
    assert!(text.contains("Group Size"));
    Ok(())
}

#[test]
fn render_tui_finals_running_displays_roster_mismatch_alert() -> anyhow::Result<()> {
    let tt_state = state_in_time_trials_with_pilots(6)?;
    let (preview_state, _) = apply_command(
        tt_state,
        UnixMicros::from_micros(5_000_000),
        DirectorCommand::CloseTimeTrials,
    )?;
    let (finals_state, _) = apply_command(
        preview_state,
        UnixMicros::from_micros(6_000_000),
        DirectorCommand::ConfirmBracket,
    )?;
    let snapshot = SessionSnapshot {
        state: finals_state,
        connection: ConnectionStatus::Connected("192.168.1.50:60003".to_owned()),
        alerts: vec![DirectorAlert::RosterMismatch {
            expected_missing: vec!["Charlie".to_owned()],
            unexpected_active: vec!["SpectatorX".to_owned()],
        }],
        recent_logs: vec!["Alert: Roster mismatch".to_owned()],
        local_ws_addr: SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 9000),
        firebase_enabled: false,
    };
    let text = render_to_text(&snapshot, &TuiUiState::default())?;
    assert!(text.contains("FinalsRunning"));
    assert!(text.contains("Final Standings"));
    assert!(text.contains("ROSTER MISMATCH"));
    assert!(text.contains("Charlie"));
    assert!(text.contains("SpectatorX"));
    Ok(())
}
