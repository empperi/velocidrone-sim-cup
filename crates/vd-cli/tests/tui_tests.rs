#![allow(missing_docs, clippy::indexing_slicing)]

use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::style::{Color, Modifier};
use vd_cli::{
    ActiveModal, ConnectionStatus, HeatEditOutcome, HeatEditRow, PendingAction, SessionSnapshot,
    TuiAction, TuiRenderModel, TuiUiState, build_heat_editor_rows, handle_key_event, hotkey_hints,
    render_tui,
};
use vd_core::{DirectorCommand, EventState, HeatLifecycle, apply_command, apply_protocol_event};
use vd_types::{
    DirectorAlert, EventConfig, EventPhase, FinalIndex, FinalsConfig, PilotTelemetry, PilotUid,
    RaceAction, RaceTimeMs, UnixMicros, VelocidroneEvent,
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

    // Numeric key [5] applies immediately and closes the modal.
    let (ui_done_num, instant_action) =
        handle_key_event(ui_picker, &preview, key_press(KeyCode::Char('5')));
    assert_eq!(ui_done_num.modal, None);
    assert_eq!(
        ui_done_num.status_banner.as_deref(),
        Some("Bracket preview updated: 5 pilots/Final")
    );
    assert_eq!(
        instant_action,
        TuiAction::Dispatch(DirectorCommand::PreviewBracket { group_size: 5 })
    );

    // Arrow navigation previews before applying on [Enter].
    let (ui_picker2, _) = handle_key_event(ui_done_num, &preview, key_press(KeyCode::Char('r')));
    assert_eq!(ui_picker2.status_banner, None);
    let (ui_5, _) = handle_key_event(ui_picker2, &preview, key_press(KeyCode::Right));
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
        Some(ActiveModal::PilotManager {
            selected: 0,
            merge_source: None,
        })
    );

    let (ui_down, _) = handle_key_event(ui_mgr, &tt, key_press(KeyCode::Down));
    assert_eq!(
        ui_down.modal,
        Some(ActiveModal::PilotManager {
            selected: 1,
            merge_source: None,
        })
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
        assert_ne!(hotkey_hints(phase), "");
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
    assert!(text.contains("TIME TRIALS"));
    assert!(text.contains("http://127.0.0.1:9000"));
    assert!(text.contains("LOCAL ONLY"));
    assert!(text.contains("Alpha"));
    assert!(text.contains("Bravo"));
    assert!(text.contains("Time Trial Standings"));
    assert!(text.contains("READY TO COMMIT"));
    Ok(())
}

#[test]
fn render_tui_active_heat_displays_leader_and_gap() -> anyhow::Result<()> {
    let tt_state = state_in_time_trials_with_pilots(6)?;
    let tt_running = feed_heat_and_finish(
        tt_state,
        4_000_000,
        &[("Alpha", 1, 3, 28_500), ("Bravo", 2, 3, 29_100)],
    );
    let snapshot = SessionSnapshot {
        state: tt_running,
        connection: ConnectionStatus::Connected("127.0.0.1:60003".to_owned()),
        alerts: Vec::new(),
        recent_logs: Vec::new(),
        local_ws_addr: SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 9000),
        firebase_enabled: false,
    };
    let text = render_to_text(&snapshot, &TuiUiState::default())?;
    assert!(text.contains("LEADER"));
    assert!(text.contains("+0.600s"));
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
        ..TuiUiState::default()
    };
    let text = render_to_text(&snapshot, &ui)?;
    assert!(text.contains("CONNECTED"));
    assert!(text.contains("BRACKET PREVIEW"));
    assert!(text.contains("RTDB + LOCAL"));
    assert!(text.contains("A-Final"));
    assert!(text.contains("B-Final"));
    assert!(text.contains("Group Size"));
    assert!(text.contains("Preview (6 pilots): A-Final (2), B-Final (4)"));
    assert!(text.contains("Apply Now"));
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
    assert!(text.contains("FINALS"));
    assert!(text.contains("CALL TO GRID"));
    assert!(text.contains("Final Standings"));
    assert!(text.contains("ROSTER MISMATCH"));
    assert!(text.contains("Charlie"));
    assert!(text.contains("SpectatorX"));
    Ok(())
}

#[test]
fn arrow_keys_never_trigger_quit_across_phases_and_kinds() -> anyhow::Result<()> {
    let lobby = EventState::new(sample_config(), UnixMicros::from_micros(1));
    let tt = state_in_time_trials_with_pilots(4)?;
    let (preview, _) = apply_command(
        tt.clone(),
        UnixMicros::from_micros(4_000_000),
        DirectorCommand::CloseTimeTrials,
    )?;
    let (finals, _) = apply_command(
        preview.clone(),
        UnixMicros::from_micros(5_000_000),
        DirectorCommand::ConfirmBracket,
    )?;
    let mut completed = finals.clone();
    completed.phase = EventPhase::EventCompleted;

    let arrows = [KeyCode::Up, KeyCode::Down, KeyCode::Left, KeyCode::Right];
    let kinds = [
        KeyEventKind::Press,
        KeyEventKind::Release,
        KeyEventKind::Repeat,
    ];

    for state in [&lobby, &tt, &preview, &finals, &completed] {
        for code in arrows {
            for kind in kinds {
                let mut ev = key_press(code);
                ev.kind = kind;
                let (next_ui, action) = handle_key_event(TuiUiState::default(), state, ev);
                assert_eq!(action, TuiAction::None);
                assert_ne!(
                    next_ui.modal,
                    Some(ActiveModal::Confirm(PendingAction::Quit))
                );
            }
        }
    }
    Ok(())
}

#[test]
fn space_on_non_ready_heat_sets_status_banner() -> anyhow::Result<()> {
    let tt_idle = state_in_time_trials_with_pilots(2)?;
    assert_eq!(tt_idle.heat_tracker.lifecycle, HeatLifecycle::Idle);

    let (next_ui, action) = handle_key_event(
        TuiUiState::default(),
        &tt_idle,
        key_press(KeyCode::Char(' ')),
    );
    assert_eq!(action, TuiAction::None);
    assert_eq!(
        next_ui.status_banner.as_deref(),
        Some("Cannot commit: heat is not ready (wait for finish or use [C]/[F])")
    );

    let (tt_running, _) = apply_protocol_event(
        tt_idle,
        UnixMicros::from_micros(4_000_000),
        &VelocidroneEvent::RaceData {
            pilots: BTreeMap::from([("Alpha".to_owned(), pilot(1, 1, 1, 2, 10_000, false))]),
        },
    );
    assert_eq!(tt_running.heat_tracker.lifecycle, HeatLifecycle::Running);
    let (running_ui, running_action) = handle_key_event(
        TuiUiState::default(),
        &tt_running,
        key_press(KeyCode::Char(' ')),
    );
    assert_eq!(running_action, TuiAction::None);
    assert_eq!(
        running_ui.status_banner.as_deref(),
        Some("Cannot commit: heat is not ready (wait for finish or use [C]/[F])")
    );
    Ok(())
}

#[test]
fn force_commit_key_allows_non_host_running_finals_heat_with_pilots() -> anyhow::Result<()> {
    let tt_state = state_in_time_trials_with_pilots(4)?;
    let (preview, _) = apply_command(
        tt_state,
        UnixMicros::from_micros(4_000_000),
        DirectorCommand::CloseTimeTrials,
    )?;
    let (mut finals_idle, _) = apply_command(
        preview,
        UnixMicros::from_micros(5_000_000),
        DirectorCommand::ConfirmBracket,
    )?;
    finals_idle.heat_tracker.racestatus_seen = false;

    let (finals_running, _) = apply_protocol_event(
        finals_idle,
        UnixMicros::from_micros(6_000_000),
        &VelocidroneEvent::RaceData {
            pilots: BTreeMap::from([("Alpha".to_owned(), pilot(1, 1, 2, 4, 18_500, false))]),
        },
    );
    assert!(!finals_running.heat_tracker.racestatus_seen);
    assert_eq!(
        finals_running.heat_tracker.lifecycle,
        HeatLifecycle::Running
    );

    let (_, force_action) = handle_key_event(
        TuiUiState::default(),
        &finals_running,
        key_press(KeyCode::Char('f')),
    );
    assert_eq!(
        force_action,
        TuiAction::Dispatch(DirectorCommand::ForceCommitHeat)
    );

    let mut empty_running = finals_running;
    empty_running.heat_tracker.pilots.clear();
    let (_, empty_action) = handle_key_event(
        TuiUiState::default(),
        &empty_running,
        key_press(KeyCode::Char('f')),
    );
    assert_eq!(empty_action, TuiAction::None);
    Ok(())
}

#[test]
fn render_tui_shows_non_host_indicator_only_when_racestatus_unseen() -> anyhow::Result<()> {
    let t0 = UnixMicros::from_micros(1_000_000);
    let initial = EventState::new(sample_config(), t0);
    let (tt_state, _) = apply_command(initial, t0, DirectorCommand::StartTimeTrials)?;
    let (non_host_state, _) = apply_protocol_event(
        tt_state,
        UnixMicros::from_micros(2_000_000),
        &VelocidroneEvent::RaceData {
            pilots: BTreeMap::from([("Alpha".to_owned(), pilot(1, 1, 1, 3, 12_000, false))]),
        },
    );
    assert!(!non_host_state.heat_tracker.racestatus_seen);

    let non_host_snapshot = SessionSnapshot {
        state: non_host_state.clone(),
        connection: ConnectionStatus::Replaying,
        alerts: Vec::new(),
        recent_logs: Vec::new(),
        local_ws_addr: SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 9000),
        firebase_enabled: false,
    };
    let non_host_text = render_to_text(&non_host_snapshot, &TuiUiState::default())?;
    assert!(non_host_text.contains("[NON-HOST]"));

    let (host_state, _) = apply_protocol_event(
        non_host_state,
        UnixMicros::from_micros(3_000_000),
        &VelocidroneEvent::RaceStatus(RaceAction::Start),
    );
    assert!(host_state.heat_tracker.racestatus_seen);
    let host_snapshot = SessionSnapshot {
        state: host_state,
        ..non_host_snapshot
    };
    let host_text = render_to_text(&host_snapshot, &TuiUiState::default())?;
    assert!(!host_text.contains("[NON-HOST]"));
    Ok(())
}

fn assert_bounded_frame(buf: &Buffer, width: u16, height: u16) -> String {
    assert_eq!(buf.area.width, width);
    assert_eq!(buf.area.height, height);
    let rendered = buffer_to_string(buf);
    let lines: Vec<&str> = rendered.lines().collect();
    assert_eq!(lines.len(), usize::from(height));
    assert!(
        lines
            .iter()
            .all(|line| line.chars().count() == usize::from(width))
    );
    rendered
}

#[test]
fn render_tui_wraps_long_alerts_logs_and_banner_within_frame_bounds() -> anyhow::Result<()> {
    let tt_state = state_in_time_trials_with_pilots(2)?;
    let snapshot = SessionSnapshot {
        state: tt_state,
        connection: ConnectionStatus::Connected("127.0.0.1:60003".to_owned()),
        alerts: vec![
            DirectorAlert::UncommittedHeatPending { heat_number: 3 },
            DirectorAlert::SinkError {
                sink: "session_output".to_owned(),
                message: "atomic rename failed for checkpoint_file_with_very_long_name_on_windows_antivirus_lock.json".to_owned(),
            },
        ],
        recent_logs: vec![
            "Command CommitHeat rejected: heat #3 cannot be committed while still in lobby transition state".to_owned(),
        ],
        local_ws_addr: SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 9000),
        firebase_enabled: false,
    };
    let ui = TuiUiState {
        status_banner: Some(
            "Cannot commit: heat is not ready (wait for finish or use [C]/[F])".to_owned(),
        ),
        ..TuiUiState::default()
    };

    let mut terminal = Terminal::new(TestBackend::new(90, 32))?;
    terminal.draw(|frame| {
        render_tui(
            frame,
            &TuiRenderModel {
                snapshot: &snapshot,
                ui: &ui,
            },
        );
    })?;

    let rendered = assert_bounded_frame(terminal.backend().buffer(), 90, 32);
    assert!(rendered.contains("SINK ERROR"));
    assert!(rendered.contains("session_output"));
    assert!(rendered.contains("UNCOMMITTED"));
    assert!(rendered.contains("Command CommitHeat"));
    assert!(rendered.contains("Cannot commit: heat is not ready"));
    Ok(())
}

#[test]
fn standings_and_bracket_scrolling_and_banner_clearing() -> anyhow::Result<()> {
    let tt_state = state_in_time_trials_with_pilots(6)?;
    let (ui_banner, _) = handle_key_event(
        TuiUiState::default(),
        &tt_state,
        key_press(KeyCode::Char(' ')),
    );
    assert!(ui_banner.status_banner.is_some());

    let (ui_down, act1) = handle_key_event(ui_banner, &tt_state, key_press(KeyCode::Down));
    assert_eq!(act1, TuiAction::None);
    assert_eq!(ui_down.standings_scroll, 1);

    let (ui_up, _) = handle_key_event(ui_down, &tt_state, key_press(KeyCode::Up));
    assert_eq!(ui_up.standings_scroll, 0);

    let (ui_pgdn, _) = handle_key_event(ui_up, &tt_state, key_press(KeyCode::PageDown));
    assert_eq!(ui_pgdn.bracket_scroll, 3);
    let (ui_pgup, _) = handle_key_event(ui_pgdn, &tt_state, key_press(KeyCode::Char('[')));
    assert_eq!(ui_pgup.bracket_scroll, 0);

    // Valid modal open clears stale banner.
    let (ui_modal, _) = handle_key_event(ui_pgup, &tt_state, key_press(KeyCode::Char('d')));
    assert_eq!(ui_modal.status_banner, None);
    assert_eq!(
        ui_modal.modal,
        Some(ActiveModal::Confirm(PendingAction::DiscardHeat))
    );
    Ok(())
}

#[test]
fn render_tui_scrolls_standings_with_overflow_indicator() -> anyhow::Result<()> {
    let tt_state = state_in_time_trials_with_pilots(6)?;
    let snapshot = SessionSnapshot {
        state: tt_state,
        connection: ConnectionStatus::Connected("127.0.0.1:60003".to_owned()),
        alerts: Vec::new(),
        recent_logs: Vec::new(),
        local_ws_addr: SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 9000),
        firebase_enabled: false,
    };
    let ui = TuiUiState {
        standings_scroll: 2,
        ..TuiUiState::default()
    };

    // Short terminal height (16) limits standings visible rows to 3 so scroll=2 shows rows 3-5.
    let mut terminal = Terminal::new(TestBackend::new(110, 16))?;
    terminal.draw(|frame| {
        render_tui(
            frame,
            &TuiRenderModel {
                snapshot: &snapshot,
                ui: &ui,
            },
        );
    })?;
    let rendered = assert_bounded_frame(terminal.backend().buffer(), 110, 16);
    assert!(rendered.contains("rows 3-"));
    assert!(rendered.contains("of 6 Up/Dn"));
    assert!(rendered.contains("Charlie"));
    assert!(!rendered.contains("Alpha"));
    Ok(())
}

#[test]
fn bracket_preview_heats_per_final_picker_updates_and_applies() -> anyhow::Result<()> {
    let tt = state_in_time_trials_with_pilots(6)?;
    let (preview, _) = apply_command(
        tt,
        UnixMicros::from_micros(4_000_000),
        DirectorCommand::CloseTimeTrials,
    )?;

    let (ui_picker, _) = handle_key_event(
        TuiUiState::default(),
        &preview,
        key_press(KeyCode::Char('h')),
    );
    assert_eq!(
        ui_picker.modal,
        Some(ActiveModal::HeatsPerFinalPicker { current: 2 })
    );

    let (ui_done, instant_action) =
        handle_key_event(ui_picker, &preview, key_press(KeyCode::Char('3')));
    assert_eq!(ui_done.modal, None);
    assert_eq!(
        ui_done.status_banner.as_deref(),
        Some("Bracket preview updated: 3 heat(s)/Final")
    );
    assert_eq!(
        instant_action,
        TuiAction::Dispatch(DirectorCommand::SetHeatsPerFinal { heats_per_final: 3 })
    );

    let (ui_reopen, _) = handle_key_event(ui_done, &preview, key_press(KeyCode::Char('h')));
    let (ui_right, _) = handle_key_event(ui_reopen, &preview, key_press(KeyCode::Right));
    assert_eq!(
        ui_right.modal,
        Some(ActiveModal::HeatsPerFinalPicker { current: 3 })
    );
    let (ui_applied, enter_action) =
        handle_key_event(ui_right, &preview, key_press(KeyCode::Enter));
    assert_eq!(ui_applied.modal, None);
    assert_eq!(
        enter_action,
        TuiAction::Dispatch(DirectorCommand::SetHeatsPerFinal { heats_per_final: 3 })
    );
    Ok(())
}

#[test]
fn render_tui_heats_per_final_picker_displays_preview() -> anyhow::Result<()> {
    let tt = state_in_time_trials_with_pilots(6)?;
    let (preview, _) = apply_command(
        tt,
        UnixMicros::from_micros(4_000_000),
        DirectorCommand::CloseTimeTrials,
    )?;
    let snapshot = SessionSnapshot {
        state: preview,
        connection: ConnectionStatus::Connected("127.0.0.1:60003".to_owned()),
        alerts: Vec::new(),
        recent_logs: Vec::new(),
        local_ws_addr: SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 9000),
        firebase_enabled: false,
    };
    let ui = TuiUiState {
        modal: Some(ActiveModal::HeatsPerFinalPicker { current: 2 }),
        ..TuiUiState::default()
    };
    let rendered = render_to_text(&snapshot, &ui)?;
    assert!(rendered.contains("Heats Per Final Picker"));
    assert!(rendered.contains("Preview: 2 Final(s) x 2 heat(s) = 4 total Finals heats"));
    assert!(rendered.contains("Apply Now"));
    Ok(())
}

#[test]
fn render_tui_narrow_bracket_preview_footer_shows_heats_hotkey() -> anyhow::Result<()> {
    let tt = state_in_time_trials_with_pilots(6)?;
    let (preview, _) = apply_command(
        tt,
        UnixMicros::from_micros(4_000_000),
        DirectorCommand::CloseTimeTrials,
    )?;
    let snapshot = SessionSnapshot {
        state: preview,
        connection: ConnectionStatus::Connected("127.0.0.1:60003".to_owned()),
        alerts: Vec::new(),
        recent_logs: Vec::new(),
        local_ws_addr: SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 9000),
        firebase_enabled: false,
    };
    let mut terminal = Terminal::new(TestBackend::new(80, 24))?;
    terminal.draw(|frame| {
        render_tui(
            frame,
            &TuiRenderModel {
                snapshot: &snapshot,
                ui: &TuiUiState::default(),
            },
        );
    })?;
    let rendered = assert_bounded_frame(terminal.backend().buffer(), 80, 24);
    assert!(rendered.contains("[H]"));
    assert!(rendered.contains("Heats (1..5)"));
    Ok(())
}

fn completed_four_pilot_state() -> anyhow::Result<EventState> {
    let tt_state = state_in_time_trials_with_pilots(4)?;
    let (preview, _) = apply_command(
        tt_state,
        UnixMicros::from_micros(4_000_000),
        DirectorCommand::CloseTimeTrials,
    )?;
    let (mut completed, _) = apply_command(
        preview,
        UnixMicros::from_micros(5_000_000),
        DirectorCommand::ConfirmBracket,
    )?;
    completed.phase = EventPhase::EventCompleted;
    Ok(completed)
}

#[test]
fn render_tui_sanitizes_multiline_sink_errors_without_bleeding_across_panes() -> anyhow::Result<()>
{
    let snapshot = SessionSnapshot {
        state: completed_four_pilot_state()?,
        connection: ConnectionStatus::Connected("127.0.0.1:60003".to_owned()),
        alerts: vec![DirectorAlert::SinkError {
            sink: "firebase-cup".to_owned(),
            message: "HTTP request returned status 401: {\n  \"error\" : \"Permission denied\"\n}"
                .to_owned(),
        }],
        recent_logs: vec!["Alert: multiline\n  \"error\" : \"Permission denied\"\n}".to_owned()],
        local_ws_addr: SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 9000),
        firebase_enabled: true,
    };
    let mut terminal = Terminal::new(TestBackend::new(120, 32))?;
    terminal.draw(|frame| {
        render_tui(
            frame,
            &TuiRenderModel {
                snapshot: &snapshot,
                ui: &TuiUiState::default(),
            },
        );
    })?;
    let buffer = terminal.backend().buffer();
    assert!(!buffer.content().iter().any(|c| c.symbol().contains('\n')));
    assert!(!buffer.content().iter().any(|c| c.symbol().contains('\r')));
    let rendered = assert_bounded_frame(buffer, 120, 32);
    assert!(rendered.contains("Final Standings"));
    assert!(rendered.contains("SINK ERROR (firebase-cup)"));
    assert!(rendered.contains("Permission denied"));
    Ok(())
}

fn feed_multilap_heat_and_finish(
    state: EventState,
    t0: u64,
    pilots: &[(&str, u64, u64, u64)],
) -> EventState {
    let (mut s, _) = apply_protocol_event(
        state,
        UnixMicros::from_micros(t0),
        &VelocidroneEvent::RaceStatus(RaceAction::Start),
    );
    let build_frame = |lap: u32, factor: u64, finished: bool| {
        let mut frame_pilots = BTreeMap::new();
        for (idx, (name, uid, total_ms, fast_lap_ms)) in pilots.iter().enumerate() {
            let time_ms = match lap {
                1 => 0,
                2 => *fast_lap_ms,
                _ if finished => *total_ms,
                _ => fast_lap_ms.saturating_mul(factor),
            };
            frame_pilots.insert(
                (*name).to_owned(),
                pilot(
                    *uid,
                    u32::try_from(idx + 1).unwrap_or(1),
                    lap,
                    1,
                    time_ms,
                    finished,
                ),
            );
        }
        VelocidroneEvent::RaceData {
            pilots: frame_pilots,
        }
    };
    for (step, (lap, factor, finished)) in
        [(1, 0, false), (2, 1, false), (3, 2, false), (3, 3, true)]
            .into_iter()
            .enumerate()
    {
        let ts = t0 + u64::try_from(step + 1).unwrap_or(1) * 10_000;
        let (next, _) = apply_protocol_event(
            s,
            UnixMicros::from_micros(ts),
            &build_frame(lap, factor, finished),
        );
        s = next;
    }
    let (done, _) = apply_protocol_event(
        s,
        UnixMicros::from_micros(t0 + 60_000),
        &VelocidroneEvent::RaceStatus(RaceAction::RaceFinished),
    );
    done
}

fn find_text_cells<'a>(buf: &'a Buffer, needle: &str) -> Vec<&'a ratatui::buffer::Cell> {
    let chars: Vec<char> = needle.chars().collect();
    for y in 0..buf.area.height {
        let row_cells: Vec<&ratatui::buffer::Cell> =
            (0..buf.area.width).map(|x| &buf[(x, y)]).collect();
        let row_chars: Vec<char> = row_cells
            .iter()
            .filter_map(|cell| cell.symbol().chars().next())
            .collect();
        if let Some(pos) = row_chars.windows(chars.len()).position(|w| w == chars) {
            return row_cells[pos..pos + chars.len()].to_vec();
        }
    }
    Vec::new()
}

fn commit_at(state: EventState, ts_micros: u64) -> anyhow::Result<EventState> {
    let (next, _) = apply_command(
        state,
        UnixMicros::from_micros(ts_micros),
        DirectorCommand::CommitHeat,
    )?;
    Ok(next)
}

fn completed_finals_six_pilot_state() -> anyhow::Result<EventState> {
    let state = state_in_time_trials_with_pilots(6)?;
    let (state, _) = apply_command(
        state,
        UnixMicros::from_micros(4_000_000),
        DirectorCommand::CloseTimeTrials,
    )?;
    let (state, _) = apply_command(
        state,
        UnixMicros::from_micros(4_500_000),
        DirectorCommand::SetHeatsPerFinal { heats_per_final: 1 },
    )?;
    let (state, _) = apply_command(
        state,
        UnixMicros::from_micros(5_000_000),
        DirectorCommand::ConfirmBracket,
    )?;
    // B-Final: Echo finishes 3rd (no bump-up) but sets fastest race lap (22.000s).
    let state = feed_multilap_heat_and_finish(
        state,
        6_000_000,
        &[
            ("Charlie", 3, 80_000, 26_000),
            ("Delta", 4, 82_000, 27_000),
            ("Echo", 5, 84_000, 22_000),
            ("Foxtrot", 6, 86_000, 28_000),
        ],
    );
    let state = commit_at(state, 7_000_000)?;
    // A-Final: Alpha wins overall with a 25.000s best lap.
    let state = feed_multilap_heat_and_finish(
        state,
        8_000_000,
        &[
            ("Alpha", 1, 76_000, 25_000),
            ("Bravo", 2, 78_000, 25_500),
            ("Charlie", 3, 79_000, 26_500),
            ("Delta", 4, 81_000, 27_500),
        ],
    );
    commit_at(state, 9_000_000)
}

#[test]
fn render_tui_all_finals_complete_shows_final_standings_fastest_lap_and_highlighted_finalize()
-> anyhow::Result<()> {
    let state = completed_finals_six_pilot_state()?;
    assert_eq!(state.phase, EventPhase::FinalsRunning);
    assert!(state.all_finals_completed());

    let snapshot = SessionSnapshot {
        state,
        connection: ConnectionStatus::Connected("127.0.0.1:60003".to_owned()),
        alerts: Vec::new(),
        recent_logs: Vec::new(),
        local_ws_addr: SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 9000),
        firebase_enabled: false,
    };
    let mut terminal = Terminal::new(TestBackend::new(120, 40))?;
    terminal.draw(|frame| {
        render_tui(
            frame,
            &TuiRenderModel {
                snapshot: &snapshot,
                ui: &TuiUiState::default(),
            },
        );
    })?;
    let buffer = terminal.backend().buffer();
    let rendered = assert_bounded_frame(buffer, 120, 40);

    assert!(!rendered.contains("UP NEXT - CALL TO GRID"));
    assert!(
        rendered.contains("ALL FINALS COMPLETE - FINAL RACE STANDINGS (PRESS [P] TO FINALIZE)")
    );
    assert!(rendered.contains("A-Final"));
    assert!(rendered.contains("B-Final"));
    assert!(rendered.contains("25.000s"));
    assert!(rendered.contains("22.000s *FL"));
    assert!(
        ["Alpha", "Bravo", "Charlie", "Delta", "Echo", "Foxtrot"]
            .iter()
            .all(|name| rendered.contains(name))
    );

    assert_all_finals_complete_styles(buffer);
    Ok(())
}

fn assert_all_finals_complete_styles(buffer: &Buffer) {
    let fl_cells = find_text_cells(buffer, "22.000s *FL");
    assert_ne!(fl_cells, [] as [&ratatui::buffer::Cell; 0]);
    assert!(
        fl_cells
            .iter()
            .all(|cell| cell.fg == Color::Magenta && cell.modifier.contains(Modifier::BOLD))
    );

    let p_cells = find_text_cells(buffer, " [P]  Finalize");
    assert_ne!(p_cells, [] as [&ratatui::buffer::Cell; 0]);
    assert!(p_cells[..5].iter().all(|cell| cell.bg == Color::Green
        && cell.fg == Color::Black
        && cell.modifier.contains(Modifier::BOLD)));
}

fn finals_state_with_two_completed_heats() -> anyhow::Result<EventState> {
    let tt = state_in_time_trials_with_pilots(4)?;
    let (preview, _) = apply_command(
        tt,
        UnixMicros::from_micros(4_000_000),
        DirectorCommand::CloseTimeTrials,
    )?;
    let (preview, _) = apply_command(
        preview,
        UnixMicros::from_micros(4_500_000),
        DirectorCommand::SetHeatsPerFinal { heats_per_final: 3 },
    )?;
    let (state, _) = apply_command(
        preview,
        UnixMicros::from_micros(5_000_000),
        DirectorCommand::ConfirmBracket,
    )?;
    // Heat 1: Alpha, Bravo, Charlie, Delta
    let state = feed_heat_and_finish(
        state,
        6_000_000,
        &[
            ("Alpha", 1, 3, 30_000),
            ("Bravo", 2, 3, 31_000),
            ("Charlie", 3, 3, 32_000),
            ("Delta", 4, 3, 33_000),
        ],
    );
    let state = commit_at(state, 7_000_000)?;
    // Heat 2: Delta, Charlie, Bravo (Alpha DNS)
    let state = feed_heat_and_finish(
        state,
        8_000_000,
        &[
            ("Delta", 4, 3, 29_000),
            ("Charlie", 3, 3, 30_500),
            ("Bravo", 2, 3, 31_500),
        ],
    );
    let (state, _) = apply_command(
        state,
        UnixMicros::from_micros(9_000_000),
        DirectorCommand::ForceCommitHeat,
    )?;
    Ok(state)
}

fn sample_heat_2_rows() -> Vec<HeatEditRow> {
    vec![
        HeatEditRow {
            pilot_name: "Delta".to_owned(),
            outcome: HeatEditOutcome::Active,
        },
        HeatEditRow {
            pilot_name: "Charlie".to_owned(),
            outcome: HeatEditOutcome::Active,
        },
        HeatEditRow {
            pilot_name: "Bravo".to_owned(),
            outcome: HeatEditOutcome::Active,
        },
        HeatEditRow {
            pilot_name: "Alpha".to_owned(),
            outcome: HeatEditOutcome::Dns,
        },
    ]
}

fn expected_editor_modal(heat_number: u8, rows: Vec<HeatEditRow>) -> ActiveModal {
    ActiveModal::HeatEditor {
        final_index: FinalIndex::from_index(0),
        heat_number,
        rows,
        selected: 0,
    }
}

#[test]
fn finals_heat_editor_open_guards_and_switches_heats() -> anyhow::Result<()> {
    let tt = state_in_time_trials_with_pilots(4)?;
    let (preview, _) = apply_command(
        tt,
        UnixMicros::from_micros(4_000_000),
        DirectorCommand::CloseTimeTrials,
    )?;
    let (finals_empty, _) = apply_command(
        preview,
        UnixMicros::from_micros(5_000_000),
        DirectorCommand::ConfirmBracket,
    )?;

    let (ui_empty, action_empty) = handle_key_event(
        TuiUiState::default(),
        &finals_empty,
        key_press(KeyCode::Char('e')),
    );
    assert_eq!(ui_empty.modal, None);
    assert_eq!(action_empty, TuiAction::None);
    assert_eq!(
        ui_empty.status_banner.as_deref(),
        Some("No completed heats to edit yet")
    );

    let state = finals_state_with_two_completed_heats()?;
    let (ui_open, _) =
        handle_key_event(TuiUiState::default(), &state, key_press(KeyCode::Char('e')));
    assert_eq!(
        ui_open.modal,
        Some(expected_editor_modal(2, sample_heat_2_rows()))
    );

    let (ui_h1, _) = handle_key_event(ui_open, &state, key_press(KeyCode::Left));
    assert_eq!(
        ui_h1.modal,
        Some(expected_editor_modal(
            1,
            build_heat_editor_rows(&state.finals[0], 1)
        ))
    );

    let (ui_h1_clamped, _) = handle_key_event(ui_h1, &state, key_press(KeyCode::Left));
    let (ui_h2_again, _) = handle_key_event(ui_h1_clamped, &state, key_press(KeyCode::Right));
    assert_eq!(
        ui_h2_again.modal,
        Some(expected_editor_modal(
            2,
            build_heat_editor_rows(&state.finals[0], 2)
        ))
    );
    Ok(())
}

#[test]
fn finals_heat_editor_reorder_toggle_commit_and_cancel() -> anyhow::Result<()> {
    let state = finals_state_with_two_completed_heats()?;
    let (ui, _) = handle_key_event(TuiUiState::default(), &state, key_press(KeyCode::Char('e')));
    // Switch to Heat 1: Alpha, Bravo, Charlie, Delta.
    let (ui, _) = handle_key_event(ui, &state, key_press(KeyCode::Left));
    // Move Alpha down via [I] -> Bravo, Alpha, Charlie, Delta (selected=1).
    let (ui, _) = handle_key_event(ui, &state, key_press(KeyCode::Char('i')));
    // Move Alpha down via [j] -> Bravo, Charlie, Alpha, Delta (selected=2).
    let (ui, _) = handle_key_event(ui, &state, key_press(KeyCode::Char('j')));
    // Move Alpha back up via [u] -> Bravo, Alpha, Charlie, Delta (selected=1).
    let (ui, _) = handle_key_event(ui, &state, key_press(KeyCode::Char('u')));
    // Move Alpha back up via [K] -> Alpha, Bravo, Charlie, Delta (selected=0).
    let (ui, _) = handle_key_event(ui, &state, key_press(KeyCode::Char('K')));
    // Select Charlie (idx 2) and mark DQ via [X].
    let (ui, _) = handle_key_event(ui, &state, key_press(KeyCode::Down));
    let (ui, _) = handle_key_event(ui, &state, key_press(KeyCode::Down));
    let (ui, _) = handle_key_event(ui, &state, key_press(KeyCode::Char('x')));
    // Re-select Delta (idx 2 after regroup: Alpha, Bravo, Delta, Charlie[DQ]) and mark DNS via [N].
    let (ui, _) = handle_key_event(ui, &state, key_press(KeyCode::Up));
    let (ui, _) = handle_key_event(ui, &state, key_press(KeyCode::Char('n')));

    // Cancel path leaves no dispatch action.
    let (cancelled_ui, cancel_action) =
        handle_key_event(ui.clone(), &state, key_press(KeyCode::Esc));
    assert_eq!(cancelled_ui.modal, None);
    assert_eq!(cancel_action, TuiAction::None);

    let (saved_ui, save_action) = handle_key_event(ui, &state, key_press(KeyCode::Enter));
    assert_eq!(saved_ui.modal, None);
    assert_eq!(
        saved_ui.status_banner.as_deref(),
        Some("Updated heat #1 results")
    );
    assert_eq!(
        save_action,
        TuiAction::Dispatch(DirectorCommand::AdjustHeatResults {
            final_index: FinalIndex::from_index(0),
            heat_number: 1,
            ordered_pilots: vec!["Alpha".to_owned(), "Bravo".to_owned()],
            dq_pilots: vec!["Charlie".to_owned()],
            dns_pilots: vec!["Delta".to_owned()],
            note: Some("Manual RD adjustment".to_owned()),
        })
    );
    Ok(())
}

#[test]
fn build_heat_editor_rows_groups_active_dq_dns_and_defaults_missing_to_dns() -> anyhow::Result<()> {
    let mut state = finals_state_with_two_completed_heats()?;
    let node = &mut state.finals[0];
    // Mark Bravo as DQ in heat 1, and drop Delta's heat 1 result so it defaults to DNS.
    if let Some(bravo) = node.standings.iter_mut().find(|s| s.pilot_name == "Bravo") {
        for res in &mut bravo.heat_results {
            if res.heat_number == 1 {
                res.dq = true;
                res.position = None;
            }
        }
    }
    if let Some(delta) = node.standings.iter_mut().find(|s| s.pilot_name == "Delta") {
        delta.heat_results.retain(|r| r.heat_number != 1);
    }

    let rows = build_heat_editor_rows(node, 1);
    assert_eq!(
        rows,
        vec![
            HeatEditRow {
                pilot_name: "Alpha".to_owned(),
                outcome: HeatEditOutcome::Active,
            },
            HeatEditRow {
                pilot_name: "Charlie".to_owned(),
                outcome: HeatEditOutcome::Active,
            },
            HeatEditRow {
                pilot_name: "Bravo".to_owned(),
                outcome: HeatEditOutcome::Dq,
            },
            HeatEditRow {
                pilot_name: "Delta".to_owned(),
                outcome: HeatEditOutcome::Dns,
            },
        ]
    );
    Ok(())
}

#[test]
fn render_tui_heat_editor_displays_header_tags_points_and_legend() -> anyhow::Result<()> {
    let state = finals_state_with_two_completed_heats()?;
    let snapshot = SessionSnapshot {
        state,
        connection: ConnectionStatus::Connected("127.0.0.1:60003".to_owned()),
        alerts: Vec::new(),
        recent_logs: Vec::new(),
        local_ws_addr: SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 9000),
        firebase_enabled: false,
    };
    let rows = vec![
        HeatEditRow {
            pilot_name: "Delta".to_owned(),
            outcome: HeatEditOutcome::Active,
        },
        HeatEditRow {
            pilot_name: "Charlie".to_owned(),
            outcome: HeatEditOutcome::Active,
        },
        HeatEditRow {
            pilot_name: "Bravo".to_owned(),
            outcome: HeatEditOutcome::Dq,
        },
        HeatEditRow {
            pilot_name: "Alpha".to_owned(),
            outcome: HeatEditOutcome::Dns,
        },
    ];
    let ui = TuiUiState {
        modal: Some(expected_editor_modal(2, rows)),
        ..TuiUiState::default()
    };

    let rendered = render_to_text(&snapshot, &ui)?;
    let expected = [
        "A-Final — Heat 2/2",
        "#1",
        "10 pts",
        "#2",
        "8 pts",
        "DQ",
        "DNS",
        "0 pts",
        "[<-/->] Heat",
        "[X] DQ",
        "[N] DNS",
    ];
    assert!(expected.iter().all(|needle| rendered.contains(needle)));
    Ok(())
}

#[test]
fn pilot_manager_merge_requires_at_least_two_pilots() -> anyhow::Result<()> {
    let single = state_in_time_trials_with_pilots(1)?;
    let (ui_single, _) = handle_key_event(
        TuiUiState::default(),
        &single,
        key_press(KeyCode::Char('r')),
    );
    let (ui_guard, guard_act) = handle_key_event(ui_single, &single, key_press(KeyCode::Char('m')));
    assert_eq!(guard_act, TuiAction::None);
    assert_eq!(
        ui_guard.status_banner.as_deref(),
        Some("Need at least 2 pilots to merge")
    );
    assert_eq!(
        ui_guard.modal,
        Some(ActiveModal::PilotManager {
            selected: 0,
            merge_source: None,
        })
    );
    Ok(())
}

#[test]
fn pilot_manager_merge_flow_guards_dispatches_and_backs_out() -> anyhow::Result<()> {
    let tt = state_in_time_trials_with_pilots(3)?;
    let first = tt.time_trials[0].pilot_name.clone();
    let second = tt.time_trials[1].pilot_name.clone();

    let (ui_mgr, _) = handle_key_event(TuiUiState::default(), &tt, key_press(KeyCode::Char('r')));
    let (ui_merge, _) = handle_key_event(ui_mgr, &tt, key_press(KeyCode::Char('m')));
    assert_eq!(
        ui_merge.modal,
        Some(ActiveModal::PilotManager {
            selected: 0,
            merge_source: Some(first.clone()),
        })
    );

    let (ui_same, same_act) = handle_key_event(ui_merge.clone(), &tt, key_press(KeyCode::Enter));
    assert_eq!(same_act, TuiAction::None);
    assert_eq!(
        ui_same.status_banner.as_deref(),
        Some("Select a different target pilot")
    );

    let (ui_back, back_act) = handle_key_event(ui_same, &tt, key_press(KeyCode::Esc));
    assert_eq!(back_act, TuiAction::None);
    assert_eq!(
        ui_back.modal,
        Some(ActiveModal::PilotManager {
            selected: 0,
            merge_source: None,
        })
    );

    let (ui_target, _) = handle_key_event(ui_merge, &tt, key_press(KeyCode::Down));
    let (ui_done, merge_act) = handle_key_event(ui_target, &tt, key_press(KeyCode::Enter));
    assert_eq!(ui_done.modal, None);
    assert_eq!(
        merge_act,
        TuiAction::Dispatch(DirectorCommand::RenamePilot {
            from: first,
            to: second,
        })
    );
    Ok(())
}

#[test]
fn render_tui_pilot_manager_shows_merge_hints_and_active_header() -> anyhow::Result<()> {
    let tt = state_in_time_trials_with_pilots(3)?;
    let source = tt.time_trials[0].pilot_name.clone();
    let snapshot = SessionSnapshot {
        state: tt,
        connection: ConnectionStatus::Connected("127.0.0.1:60003".to_owned()),
        alerts: Vec::new(),
        recent_logs: Vec::new(),
        local_ws_addr: SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 9000),
        firebase_enabled: false,
    };

    let browse_ui = TuiUiState {
        modal: Some(ActiveModal::PilotManager {
            selected: 0,
            merge_source: None,
        }),
        ..TuiUiState::default()
    };
    let browse_text = render_to_text(&snapshot, &browse_ui)?;
    assert!(browse_text.contains("[M] Merge"));

    let merge_ui = TuiUiState {
        modal: Some(ActiveModal::PilotManager {
            selected: 1,
            merge_source: Some(source.clone()),
        }),
        ..TuiUiState::default()
    };
    let merge_text = render_to_text(&snapshot, &merge_ui)?;
    assert!(merge_text.contains(&format!(
        "Merge '{source}' into target pilot — [Enter] Merge  [Esc] Back"
    )));
    assert!(merge_text.contains("[SRC]"));
    Ok(())
}

#[test]
fn hotkey_hints_include_pilots_and_edit_heat() {
    assert!(hotkey_hints(EventPhase::TimeTrials).contains("[R] Pilots"));
    assert!(hotkey_hints(EventPhase::FinalsRunning).contains("[E] Edit Heat"));
}
