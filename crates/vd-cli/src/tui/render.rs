//! Pure `ratatui` rendering for the Race Director TUI.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Cell, Clear, Paragraph, Row, Table, Wrap};
use vd_core::{EventState, HeatLifecycle, PilotHeatState};
use vd_types::{
    DirectorAlert, EventPhase, FinalBracketNode, FinalPilotStanding, RaceTimeMs, TimeTrialEntry,
    TimeTrialMetric,
};

use crate::session::{ConnectionStatus, SessionSnapshot};
use crate::tui::state::{ActiveModal, PendingAction, TuiUiState, hotkey_hints};

const MAX_DISPLAY_LOGS: usize = 8;
const MAX_DISPLAY_ALERTS: usize = 4;

/// Borrowed view model rendered by [`render_tui`] on every frame.
#[derive(Debug)]
pub struct TuiRenderModel<'a> {
    /// Latest immutable session snapshot from the async runner.
    pub snapshot: &'a SessionSnapshot,
    /// Current pure TUI modal and banner state.
    pub ui: &'a TuiUiState,
}

/// Renders the entire Race Director TUI into `frame`.
pub fn render_tui(frame: &mut Frame<'_>, model: &TuiRenderModel<'_>) {
    let footer_height = if model.ui.status_banner.is_some() {
        4
    } else {
        3
    };
    let [top, body, footer] = Layout::vertical([
        Constraint::Length(3),
        Constraint::Min(8),
        Constraint::Length(footer_height),
    ])
    .areas(frame.area());

    render_status_bar(frame, top, model.snapshot);
    render_body(frame, body, model.snapshot);
    render_footer(frame, footer, model);
    render_modal(frame, model);
}

fn render_status_bar(frame: &mut Frame<'_>, area: Rect, snapshot: &SessionSnapshot) {
    let (conn_label, conn_color) = connection_badge(&snapshot.connection);
    let sink_label = if snapshot.firebase_enabled {
        "RTDB + LOCAL"
    } else {
        "LOCAL ONLY"
    };
    let line = Line::from(vec![
        Span::styled(
            format!(" {conn_label} "),
            Style::default().fg(conn_color).add_modifier(Modifier::BOLD),
        ),
        Span::raw(" | "),
        Span::styled(
            format!("Phase: {:?}", snapshot.state.phase),
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw(format!(
            " | WS: http://{} | Sink: {sink_label} | Track: {}",
            snapshot.local_ws_addr, snapshot.state.config.track_name
        )),
    ]);

    let title = format!(
        " {} ({}) ",
        snapshot.state.config.title, snapshot.state.config.event_id
    );
    let widget = Paragraph::new(line)
        .block(Block::default().borders(Borders::ALL).title(title))
        .wrap(Wrap { trim: true });
    frame.render_widget(widget, area);
}

fn connection_badge(status: &ConnectionStatus) -> (String, Color) {
    match status {
        ConnectionStatus::Connected(addr) => (format!("CONNECTED {addr}"), Color::Green),
        ConnectionStatus::Replaying => ("REPLAYING".to_owned(), Color::Cyan),
        ConnectionStatus::Connecting => ("CONNECTING".to_owned(), Color::Yellow),
        ConnectionStatus::Disconnected(reason) => (format!("DISCONNECTED ({reason})"), Color::Red),
    }
}

fn render_body(frame: &mut Frame<'_>, area: Rect, snapshot: &SessionSnapshot) {
    let [left, right] =
        Layout::horizontal([Constraint::Percentage(60), Constraint::Percentage(40)]).areas(area);
    render_left_pane(frame, left, &snapshot.state);
    render_right_pane(frame, right, snapshot);
}

fn render_left_pane(frame: &mut Frame<'_>, area: Rect, state: &EventState) {
    let [heat_area, standings_area] =
        Layout::vertical([Constraint::Percentage(45), Constraint::Percentage(55)]).areas(area);
    render_active_heat(frame, heat_area, state);
    render_standings(frame, standings_area, state);
}

fn render_active_heat(frame: &mut Frame<'_>, area: Rect, state: &EventState) {
    let mut pilots: Vec<&PilotHeatState> = state.heat_tracker.pilots.values().collect();
    pilots.sort_by(|a, b| {
        a.position
            .cmp(&b.position)
            .then_with(|| a.pilot_name.cmp(&b.pilot_name))
    });

    let rows = pilots.into_iter().map(active_heat_row);
    let header = Row::new(["Pos", "Pilot", "Lap", "Gate", "Time", "Status"]).style(
        Style::default()
            .fg(Color::Yellow)
            .add_modifier(Modifier::BOLD),
    );
    let widths = [
        Constraint::Length(4),
        Constraint::Min(14),
        Constraint::Length(5),
        Constraint::Length(6),
        Constraint::Length(11),
        Constraint::Length(8),
    ];
    let table = Table::new(rows, widths).header(header).block(
        Block::default()
            .borders(Borders::ALL)
            .title(active_heat_title(state)),
    );
    frame.render_widget(table, area);
}

fn active_heat_row(pilot: &PilotHeatState) -> Row<'static> {
    let status = if pilot.finished { "FIN" } else { "RUN" };
    Row::new([
        Cell::from(pilot.position.to_string()),
        Cell::from(pilot.pilot_name.clone()),
        Cell::from(pilot.last_lap.to_string()),
        Cell::from(pilot.last_gate.to_string()),
        Cell::from(format_race_time(pilot.last_time_ms)),
        Cell::from(status),
    ])
}

fn active_heat_title(state: &EventState) -> String {
    let scope = state.active_final().map_or_else(
        || format!("Heat #{}", state.current_heat_number()),
        |node| {
            format!(
                "{} Heat {}/{}",
                node.label,
                state.current_heat_number(),
                node.heats_total
            )
        },
    );
    let lifecycle = format_lifecycle(state.heat_tracker.lifecycle);
    let non_host = if !state.heat_tracker.racestatus_seen
        && (!state.heat_tracker.pilots.is_empty() || !state.time_trials.is_empty())
    {
        " [NON-HOST]"
    } else {
        ""
    };
    format!(" Active Heat - {scope} [{lifecycle}]{non_host} ")
}

fn format_lifecycle(lifecycle: HeatLifecycle) -> String {
    match lifecycle {
        HeatLifecycle::Idle => "Idle".to_owned(),
        HeatLifecycle::Countdown(n) => format!("Countdown {n}"),
        HeatLifecycle::Running => "Running".to_owned(),
        HeatLifecycle::ReadyToCommit => "ReadyToCommit".to_owned(),
        HeatLifecycle::Aborted => "Aborted".to_owned(),
    }
}

fn render_standings(frame: &mut Frame<'_>, area: Rect, state: &EventState) {
    match state.phase {
        EventPhase::FinalsRunning | EventPhase::EventCompleted => {
            render_final_standings(frame, area, state);
        }
        EventPhase::LobbySetup | EventPhase::TimeTrials | EventPhase::BracketPreview => {
            render_time_trial_standings(frame, area, &state.time_trials);
        }
    }
}

fn render_time_trial_standings(frame: &mut Frame<'_>, area: Rect, entries: &[TimeTrialEntry]) {
    let rows = entries.iter().map(time_trial_row);
    let header = Row::new(["Rank", "Pilot", "Metric", "Best Lap", "Runs"]).style(
        Style::default()
            .fg(Color::Cyan)
            .add_modifier(Modifier::BOLD),
    );
    let widths = [
        Constraint::Length(5),
        Constraint::Min(14),
        Constraint::Length(16),
        Constraint::Length(11),
        Constraint::Length(6),
    ];
    let table = Table::new(rows, widths).header(header).block(
        Block::default()
            .borders(Borders::ALL)
            .title(" Time Trial Standings "),
    );
    frame.render_widget(table, area);
}

fn time_trial_row(entry: &TimeTrialEntry) -> Row<'static> {
    let best_lap = entry
        .best_lap_ms
        .map_or_else(|| "-".to_owned(), format_race_time);
    Row::new([
        Cell::from(entry.rank.to_string()),
        Cell::from(entry.pilot_name.clone()),
        Cell::from(format_tt_metric(entry.metric)),
        Cell::from(best_lap),
        Cell::from(entry.runs_count.to_string()),
    ])
}

fn render_final_standings(frame: &mut Frame<'_>, area: Rect, state: &EventState) {
    let active = state.active_final().or_else(|| state.finals.first());
    let title = active.map_or_else(
        || " Final Standings ".to_owned(),
        |node| format!(" Final Standings - {} ", node.label),
    );
    let standings = active.map_or(&[][..], |node| node.standings.as_slice());
    let rows = standings.iter().map(final_standing_row);
    let header = Row::new(["Rank", "Pilot", "Points", "TT"]).style(
        Style::default()
            .fg(Color::Cyan)
            .add_modifier(Modifier::BOLD),
    );
    let widths = [
        Constraint::Length(5),
        Constraint::Min(16),
        Constraint::Length(8),
        Constraint::Length(6),
    ];
    let table = Table::new(rows, widths)
        .header(header)
        .block(Block::default().borders(Borders::ALL).title(title));
    frame.render_widget(table, area);
}

fn final_standing_row(row: &FinalPilotStanding) -> Row<'static> {
    let marker = if row.advanced { " ^" } else { "" };
    Row::new([
        Cell::from(row.rank_in_final.to_string()),
        Cell::from(format!("{}{marker}", row.pilot_name)),
        Cell::from(row.total_points.to_string()),
        Cell::from(format!("#{}", row.time_trial_rank)),
    ])
}

fn render_right_pane(frame: &mut Frame<'_>, area: Rect, snapshot: &SessionSnapshot) {
    let [bracket_area, alerts_area, logs_area] = Layout::vertical([
        Constraint::Percentage(45),
        Constraint::Percentage(25),
        Constraint::Percentage(30),
    ])
    .areas(area);

    render_bracket_panel(frame, bracket_area, &snapshot.state);
    render_alerts_panel(frame, alerts_area, &snapshot.alerts);
    render_logs_panel(frame, logs_area, &snapshot.recent_logs);
}

fn render_bracket_panel(frame: &mut Frame<'_>, area: Rect, state: &EventState) {
    let title = if state.phase == EventPhase::BracketPreview {
        format!(
            " Finals Bracket (Group Size: {}) ",
            state.config.finals.target_group_size
        )
    } else {
        " Finals Bracket ".to_owned()
    };
    let lines = build_bracket_lines(state);
    let widget = Paragraph::new(lines)
        .block(Block::default().borders(Borders::ALL).title(title))
        .wrap(Wrap { trim: false });
    frame.render_widget(widget, area);
}

fn build_bracket_lines(state: &EventState) -> Vec<Line<'static>> {
    if state.finals.is_empty() {
        return vec![Line::from("No bracket seeded yet.")];
    }
    state
        .finals
        .iter()
        .flat_map(|node| bracket_node_lines(node, state.active_final_index))
        .collect()
}

fn bracket_node_lines(
    node: &FinalBracketNode,
    active_final_index: Option<vd_types::FinalIndex>,
) -> Vec<Line<'static>> {
    let is_active = active_final_index == Some(node.final_index);
    let marker = if is_active { "> " } else { "  " };
    let advance = if node.advance_count > 0 {
        format!(" [top {} up]", node.advance_count)
    } else {
        String::new()
    };
    let header_style = if is_active {
        Style::default()
            .fg(Color::Yellow)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default().add_modifier(Modifier::BOLD)
    };
    let header = Line::from(Span::styled(
        format!(
            "{marker}{} ({}/{}){advance}",
            node.label, node.heats_completed, node.heats_total
        ),
        header_style,
    ));

    let pilots = node.standings.iter().map(|s| {
        let up = if s.advanced { " ^" } else { "" };
        Line::from(format!(
            "   {}. {} ({} pts){up}",
            s.rank_in_final, s.pilot_name, s.total_points
        ))
    });
    std::iter::once(header).chain(pilots).collect()
}

fn render_alerts_panel(frame: &mut Frame<'_>, area: Rect, alerts: &[DirectorAlert]) {
    let border_color = highest_alert_color(alerts);
    let lines = if alerts.is_empty() {
        vec![Line::from("No active alerts.")]
    } else {
        alerts
            .iter()
            .rev()
            .take(MAX_DISPLAY_ALERTS)
            .map(render_alert_line)
            .collect()
    };
    let widget = Paragraph::new(lines)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(border_color))
                .title(" Director Alerts "),
        )
        .wrap(Wrap { trim: true });
    frame.render_widget(widget, area);
}

fn highest_alert_color(alerts: &[DirectorAlert]) -> Color {
    if alerts.iter().any(|a| {
        matches!(
            a,
            DirectorAlert::RosterMismatch { .. }
                | DirectorAlert::VelocidroneDisconnected { .. }
                | DirectorAlert::SinkError { .. }
        )
    }) {
        return Color::Red;
    }
    if alerts.iter().any(|a| {
        matches!(
            a,
            DirectorAlert::HighFrameRateSuspectedImu { .. }
                | DirectorAlert::HeatAborted
                | DirectorAlert::UncommittedHeatPending { .. }
        )
    }) {
        return Color::Yellow;
    }
    if alerts
        .iter()
        .any(|a| matches!(a, DirectorAlert::HeatReadyToCommit { .. }))
    {
        return Color::Green;
    }
    Color::DarkGray
}

fn render_alert_line(alert: &DirectorAlert) -> Line<'static> {
    let (text, color) = match alert {
        DirectorAlert::RosterMismatch {
            expected_missing,
            unexpected_active,
        } => (
            format!(
                "ROSTER MISMATCH! Missing: [{}] Unexpected: [{}] (Press [F] to Force Commit)",
                expected_missing.join(", "),
                unexpected_active.join(", ")
            ),
            Color::Red,
        ),
        DirectorAlert::HeatReadyToCommit { heat_number } => (
            format!("Heat #{heat_number} READY TO COMMIT ([Space])"),
            Color::Green,
        ),
        DirectorAlert::UncommittedHeatPending { heat_number } => (
            format!("Heat #{heat_number} UNCOMMITTED PENDING ([Space]/[F] commit or [D] discard)"),
            Color::Yellow,
        ),
        DirectorAlert::HeatAborted => ("Heat aborted".to_owned(), Color::Yellow),
        DirectorAlert::VelocidroneDisconnected { reason } => {
            (format!("Disconnected: {reason}"), Color::Red)
        }
        DirectorAlert::HighFrameRateSuspectedImu { measured_hz } => (
            format!("WARNING: High FPS ({measured_hz:.1} Hz) - disable Websocket IMU"),
            Color::Yellow,
        ),
        DirectorAlert::SinkError { sink, message } => {
            (format!("SINK ERROR ({sink}): {message}"), Color::Red)
        }
    };
    Line::from(Span::styled(
        text,
        Style::default().fg(color).add_modifier(Modifier::BOLD),
    ))
}

fn render_logs_panel(frame: &mut Frame<'_>, area: Rect, recent_logs: &[String]) {
    let skip_count = recent_logs.len().saturating_sub(MAX_DISPLAY_LOGS);
    let lines: Vec<Line<'static>> = recent_logs
        .iter()
        .skip(skip_count)
        .map(|entry| Line::from(entry.clone()))
        .collect();
    let widget = Paragraph::new(lines)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .title(" Session Logs "),
        )
        .wrap(Wrap { trim: true });
    frame.render_widget(widget, area);
}

fn render_footer(frame: &mut Frame<'_>, area: Rect, model: &TuiRenderModel<'_>) {
    let hints = hotkey_hints(model.snapshot.state.phase);
    let lines = match &model.ui.status_banner {
        Some(banner) => vec![
            Line::from(Span::styled(
                format!(" {banner}"),
                Style::default()
                    .fg(Color::Yellow)
                    .add_modifier(Modifier::BOLD),
            )),
            Line::from(format!(" {hints}")),
        ],
        None => vec![Line::from(format!(" {hints}"))],
    };
    let widget = Paragraph::new(lines)
        .block(Block::default().borders(Borders::ALL).title(" Controls "))
        .wrap(Wrap { trim: true });
    frame.render_widget(widget, area);
}

fn render_modal(frame: &mut Frame<'_>, model: &TuiRenderModel<'_>) {
    let Some(active_modal) = &model.ui.modal else {
        return;
    };
    let popup = centered_rect(60, 45, frame.area());
    frame.render_widget(Clear, popup);

    match active_modal {
        ActiveModal::Confirm(pending) => render_confirm_modal(frame, popup, pending),
        ActiveModal::PilotManager { selected } => {
            render_pilot_manager_modal(frame, popup, &model.snapshot.state.time_trials, *selected);
        }
        ActiveModal::GroupSizePicker { current } => {
            render_group_size_modal(frame, popup, *current);
        }
    }
}

fn render_confirm_modal(frame: &mut Frame<'_>, area: Rect, pending: &PendingAction) {
    let lines = vec![
        Line::from(""),
        Line::from(Span::styled(
            confirm_prompt(pending),
            Style::default().add_modifier(Modifier::BOLD),
        )),
        Line::from(""),
        Line::from("Press [Y] or [Enter] to confirm, [N] or [Esc] to cancel."),
    ];
    let widget = Paragraph::new(lines)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(Color::Yellow))
                .title(" Confirm Action "),
        )
        .wrap(Wrap { trim: false });
    frame.render_widget(widget, area);
}

fn confirm_prompt(pending: &PendingAction) -> &'static str {
    match pending {
        PendingAction::DiscardHeat => "Discard current active or pending heat?",
        PendingAction::CutHeatShort => "Cut running heat short and score active pilots?",
        PendingAction::CloseTimeTrials => "Close Time Trials and generate Finals bracket?",
        PendingAction::ReopenTimeTrials => "Reopen Time Trials and discard bracket preview?",
        PendingAction::FinalizeEvent => "Finalize event and export official EventResult?",
        PendingAction::Quit => "Exit vd-cli and shut down local live server?",
    }
}

fn render_pilot_manager_modal(
    frame: &mut Frame<'_>,
    area: Rect,
    entries: &[TimeTrialEntry],
    selected: usize,
) {
    let mut lines = vec![
        Line::from("Select pilot to remove ([Up/Down] move, [Del/Enter] remove, [Esc] close):"),
        Line::from(""),
    ];
    let max_idx = entries.len().saturating_sub(1);
    let bounded = selected.min(max_idx);
    lines.extend(entries.iter().enumerate().map(|(idx, entry)| {
        let marker = if idx == bounded { "> " } else { "  " };
        let style = if idx == bounded {
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default()
        };
        Line::from(Span::styled(
            format!("{marker}#{} {}", entry.rank, entry.pilot_name),
            style,
        ))
    }));
    let widget = Paragraph::new(lines)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(Color::Cyan))
                .title(" Pilot Roster Manager "),
        )
        .wrap(Wrap { trim: false });
    frame.render_widget(widget, area);
}

fn render_group_size_modal(frame: &mut Frame<'_>, area: Rect, current: u8) {
    let lines = vec![
        Line::from(""),
        Line::from(Span::styled(
            format!("Selected Group Size: {current} pilots per Final"),
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        )),
        Line::from(""),
        Line::from(
            "Press [4], [5], [6] or [Left/Right] to choose, [Enter] to apply, [Esc] to cancel.",
        ),
    ];
    let widget = Paragraph::new(lines)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(Color::Cyan))
                .title(" Finals Group Size Picker "),
        )
        .wrap(Wrap { trim: false });
    frame.render_widget(widget, area);
}

fn centered_rect(percent_x: u16, percent_y: u16, area: Rect) -> Rect {
    let pad_y = 100_u16.saturating_sub(percent_y) / 2;
    let [_, mid_y, _] = Layout::vertical([
        Constraint::Percentage(pad_y),
        Constraint::Percentage(percent_y),
        Constraint::Percentage(pad_y),
    ])
    .areas(area);

    let pad_x = 100_u16.saturating_sub(percent_x) / 2;
    let [_, center, _] = Layout::horizontal([
        Constraint::Percentage(pad_x),
        Constraint::Percentage(percent_x),
        Constraint::Percentage(pad_x),
    ])
    .areas(mid_y);
    center
}

fn format_tt_metric(metric: TimeTrialMetric) -> String {
    match metric {
        TimeTrialMetric::ThreeConsecutive { total_ms } => {
            format!("3-Lap {}", format_race_time(total_ms))
        }
        TimeTrialMetric::TwoConsecutive { total_ms } => {
            format!("2-Lap {}", format_race_time(total_ms))
        }
        TimeTrialMetric::SingleLap { best_lap_ms } => {
            format!("1-Lap {}", format_race_time(best_lap_ms))
        }
        TimeTrialMetric::FurthestGate { lap, gate, .. } => format!("L{lap} G{gate}"),
    }
}

fn format_race_time(ms: RaceTimeMs) -> String {
    let total_ms = ms.as_millis();
    let secs = total_ms / 1_000;
    let rem_ms = total_ms % 1_000;
    let mins = secs / 60;
    let rem_secs = secs % 60;
    if mins > 0 {
        format!("{mins}:{rem_secs:02}.{rem_ms:03}")
    } else {
        format!("{rem_secs}.{rem_ms:03}s")
    }
}
