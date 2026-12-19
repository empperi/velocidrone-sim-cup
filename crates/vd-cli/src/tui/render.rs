//! Pure `ratatui` rendering for the Race Director TUI.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Cell, Clear, Paragraph, Row, Table, Wrap};
use vd_core::{
    EventState, HeatLifecycle, PilotHeatState, collect_overall_standings, compute_final_sizes,
};
use vd_types::{
    DirectorAlert, EventPhase, FinalBracketNode, FinalIndex, FinalPilotStanding, FinalSlotOrigin,
    OverallStanding, RaceTimeMs, TimeTrialEntry, TimeTrialMetric,
};

use crate::session::{ConnectionStatus, SessionSnapshot};
use crate::tui::state::{ActiveModal, HeatEditOutcome, HeatEditRow, PendingAction, TuiUiState};

const MAX_DISPLAY_LOGS: usize = 8;
const MAX_DISPLAY_ALERTS: usize = 4;

/// Borrowed view model rendered by [`render_tui`] on every frame.
#[derive(Debug)]
pub struct TuiRenderModel<'a> {
    /// Latest immutable session snapshot from the async runner.
    pub snapshot: &'a SessionSnapshot,
    /// Current pure TUI modal, banner, and scroll state.
    pub ui: &'a TuiUiState,
}

/// Renders the entire Race Director TUI into `frame`.
pub fn render_tui(frame: &mut Frame<'_>, model: &TuiRenderModel<'_>) {
    let footer_height = compute_footer_height(frame.area(), model);
    let [top, body, footer] = Layout::vertical([
        Constraint::Length(3),
        Constraint::Min(8),
        Constraint::Length(footer_height),
    ])
    .areas(frame.area());

    render_status_bar(frame, top, model.snapshot);
    render_body(frame, body, model);
    render_footer(frame, footer, model);
    render_modal(frame, model);
}

fn compute_footer_height(area: Rect, model: &TuiRenderModel<'_>) -> u16 {
    let inner_width = area.width.saturating_sub(2).max(1);
    let hints_len = footer_hotkey_line(&model.snapshot.state).width();
    let hints_width = u16::try_from(hints_len).unwrap_or(u16::MAX);
    let hints_rows = hints_width.div_ceil(inner_width).max(1);
    let banner_rows = model.ui.status_banner.as_deref().map_or(0_u16, |banner| {
        let len = banner.chars().count().saturating_add(1);
        let bw = u16::try_from(len).unwrap_or(u16::MAX);
        bw.div_ceil(inner_width).max(1)
    });
    2_u16
        .saturating_add(hints_rows)
        .saturating_add(banner_rows)
        .min(6)
}

fn render_status_bar(frame: &mut Frame<'_>, area: Rect, snapshot: &SessionSnapshot) {
    let (conn_label, conn_color) = connection_badge(&snapshot.connection);
    let (phase_label, phase_style) = phase_badge(snapshot.state.phase);
    let sink_label = if snapshot.firebase_enabled {
        "RTDB + LOCAL"
    } else {
        "LOCAL ONLY"
    };
    let pilot_count = snapshot.state.time_trials.len();
    let line = Line::from(vec![
        Span::styled(
            format!(" {conn_label} "),
            Style::default().fg(conn_color).add_modifier(Modifier::BOLD),
        ),
        Span::raw(" | "),
        Span::styled(phase_label, phase_style),
        Span::raw(format!(
            " | {pilot_count} pilots | WS: http://{} | Sink: {sink_label} | Track: {}",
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

fn phase_badge(phase: EventPhase) -> (&'static str, Style) {
    match phase {
        EventPhase::LobbySetup => (
            " LOBBY SETUP ",
            Style::default()
                .fg(Color::White)
                .bg(Color::DarkGray)
                .add_modifier(Modifier::BOLD),
        ),
        EventPhase::TimeTrials => (
            " TIME TRIALS ",
            Style::default()
                .fg(Color::Black)
                .bg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ),
        EventPhase::BracketPreview => (
            " BRACKET PREVIEW ",
            Style::default()
                .fg(Color::Black)
                .bg(Color::Yellow)
                .add_modifier(Modifier::BOLD),
        ),
        EventPhase::FinalsRunning => (
            " FINALS ",
            Style::default()
                .fg(Color::Black)
                .bg(Color::Green)
                .add_modifier(Modifier::BOLD),
        ),
        EventPhase::EventCompleted => (
            " COMPLETED ",
            Style::default()
                .fg(Color::Black)
                .bg(Color::Magenta)
                .add_modifier(Modifier::BOLD),
        ),
    }
}

fn connection_badge(status: &ConnectionStatus) -> (String, Color) {
    match status {
        ConnectionStatus::Connected(addr) => (format!("CONNECTED {addr}"), Color::Green),
        ConnectionStatus::Replaying => ("REPLAYING".to_owned(), Color::Cyan),
        ConnectionStatus::Connecting => ("CONNECTING".to_owned(), Color::Yellow),
        ConnectionStatus::Disconnected(reason) => (format!("DISCONNECTED ({reason})"), Color::Red),
    }
}

fn render_body(frame: &mut Frame<'_>, area: Rect, model: &TuiRenderModel<'_>) {
    let [left, right] =
        Layout::horizontal([Constraint::Percentage(60), Constraint::Percentage(40)]).areas(area);
    render_left_pane(frame, left, model);
    render_right_pane(frame, right, model);
}

fn render_left_pane(frame: &mut Frame<'_>, area: Rect, model: &TuiRenderModel<'_>) {
    let [heat_area, standings_area] =
        Layout::vertical([Constraint::Percentage(45), Constraint::Percentage(55)]).areas(area);
    render_active_heat(frame, heat_area, model.snapshot);
    render_standings(
        frame,
        standings_area,
        &model.snapshot.state,
        model.ui.standings_scroll,
    );
}

fn render_active_heat(frame: &mut Frame<'_>, area: Rect, snapshot: &SessionSnapshot) {
    let state = &snapshot.state;
    if state.phase == EventPhase::FinalsRunning && state.all_finals_completed() {
        render_finals_complete_standings(frame, area, state);
        return;
    }
    let border_color = active_heat_border_color(snapshot);
    if state.phase == EventPhase::FinalsRunning && state.heat_tracker.pilots.is_empty() {
        render_call_to_grid(frame, area, state, border_color);
        return;
    }
    render_live_heat_table(frame, area, state, border_color);
}

fn render_finals_complete_standings(frame: &mut Frame<'_>, area: Rect, state: &EventState) {
    let standings = collect_overall_standings(&state.finals);
    let fastest_lap_ms = standings.iter().filter_map(|s| s.best_race_lap_ms).min();
    let rows = standings
        .iter()
        .map(|row| finals_complete_row(row, fastest_lap_ms));
    let header = Row::new(["Rank", "Pilot", "Final", "Pts", "Best Lap"]).style(
        Style::default()
            .fg(Color::Yellow)
            .add_modifier(Modifier::BOLD),
    );
    let widths = [
        Constraint::Length(5),
        Constraint::Min(14),
        Constraint::Length(8),
        Constraint::Length(5),
        Constraint::Length(13),
    ];
    let title = " ALL FINALS COMPLETE - FINAL RACE STANDINGS (PRESS [P] TO FINALIZE) ";
    let table = Table::new(rows, widths).header(header).block(
        Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(Color::Green))
            .title(title),
    );
    frame.render_widget(table, area);
}

fn finals_complete_row(row: &OverallStanding, fastest_lap_ms: Option<RaceTimeMs>) -> Row<'static> {
    let style = podium_style(row.overall_rank);
    let (lap_text, lap_style) = format_best_race_lap(row.best_race_lap_ms, fastest_lap_ms);
    Row::new([
        Cell::from(format!("#{}", row.overall_rank)).style(style),
        Cell::from(row.pilot_name.clone()).style(style),
        Cell::from(row.final_reached.display_name()),
        Cell::from(row.final_points.to_string()),
        Cell::from(lap_text).style(lap_style),
    ])
}

fn format_best_race_lap(lap: Option<RaceTimeMs>, fastest: Option<RaceTimeMs>) -> (String, Style) {
    let Some(ms) = lap else {
        return ("-".to_owned(), Style::default().fg(Color::DarkGray));
    };
    if fastest == Some(ms) {
        return (
            format!("{} *FL", format_race_time(ms)),
            Style::default()
                .fg(Color::Magenta)
                .add_modifier(Modifier::BOLD),
        );
    }
    (format_race_time(ms), Style::default())
}

fn active_heat_border_color(snapshot: &SessionSnapshot) -> Color {
    let has_mismatch = snapshot
        .alerts
        .iter()
        .any(|a| matches!(a, DirectorAlert::RosterMismatch { .. }));
    if has_mismatch {
        return Color::Red;
    }
    match snapshot.state.heat_tracker.lifecycle {
        HeatLifecycle::ReadyToCommit => Color::Green,
        HeatLifecycle::Countdown(_) => Color::Yellow,
        HeatLifecycle::Running => Color::Cyan,
        HeatLifecycle::Aborted => Color::Red,
        HeatLifecycle::Idle => Color::DarkGray,
    }
}

fn render_call_to_grid(frame: &mut Frame<'_>, area: Rect, state: &EventState, border_color: Color) {
    let Some(node) = state.active_final() else {
        render_live_heat_table(frame, area, state, border_color);
        return;
    };
    let rows = node.standings.iter().map(call_to_grid_row);
    let header = Row::new(["Seed", "Pilot", "TT", "Pts", "Origin"]).style(
        Style::default()
            .fg(Color::Yellow)
            .add_modifier(Modifier::BOLD),
    );
    let widths = [
        Constraint::Length(5),
        Constraint::Min(16),
        Constraint::Length(6),
        Constraint::Length(6),
        Constraint::Length(9),
    ];
    let title = format!(
        " UP NEXT - CALL TO GRID: {} Heat {}/{} ",
        node.label,
        state.current_heat_number(),
        node.heats_total
    );
    let table = Table::new(rows, widths).header(header).block(
        Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(Color::Cyan))
            .title(title),
    );
    frame.render_widget(table, area);
}

fn call_to_grid_row(row: &FinalPilotStanding) -> Row<'static> {
    let origin_cell = match row.origin {
        FinalSlotOrigin::BumpUp => Cell::from("BUMP-UP").style(
            Style::default()
                .fg(Color::Green)
                .add_modifier(Modifier::BOLD),
        ),
        FinalSlotOrigin::DirectSeed => {
            Cell::from("DIRECT").style(Style::default().fg(Color::DarkGray))
        }
    };
    Row::new([
        Cell::from(format!("#{}", row.rank_in_final)),
        Cell::from(row.pilot_name.clone()),
        Cell::from(format!("#{}", row.time_trial_rank)),
        Cell::from(row.total_points.to_string()),
        origin_cell,
    ])
}

fn render_live_heat_table(
    frame: &mut Frame<'_>,
    area: Rect,
    state: &EventState,
    border_color: Color,
) {
    let mut pilots: Vec<&PilotHeatState> = state.heat_tracker.pilots.values().collect();
    pilots.sort_by(|a, b| {
        a.position
            .cmp(&b.position)
            .then_with(|| a.pilot_name.cmp(&b.pilot_name))
    });
    let leader = pilots.first().copied();
    let rows = pilots
        .into_iter()
        .map(|pilot| active_heat_row(leader, pilot));
    let header = Row::new(["Pos", "Pilot", "Lap", "Gate", "Time", "Gap", "Status"]).style(
        Style::default()
            .fg(Color::Yellow)
            .add_modifier(Modifier::BOLD),
    );
    let widths = [
        Constraint::Length(4),
        Constraint::Min(14),
        Constraint::Length(5),
        Constraint::Length(6),
        Constraint::Length(10),
        Constraint::Length(10),
        Constraint::Length(6),
    ];
    let table = Table::new(rows, widths).header(header).block(
        Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(border_color))
            .title(active_heat_title(state)),
    );
    frame.render_widget(table, area);
}

fn active_heat_row(leader: Option<&PilotHeatState>, pilot: &PilotHeatState) -> Row<'static> {
    let pos_style = podium_style(pilot.position);
    let status_cell = if pilot.finished {
        Cell::from("FIN").style(
            Style::default()
                .fg(Color::Green)
                .add_modifier(Modifier::BOLD),
        )
    } else {
        Cell::from("RUN").style(Style::default().fg(Color::Cyan))
    };
    Row::new([
        Cell::from(format!("P{}", pilot.position)).style(pos_style),
        Cell::from(pilot.pilot_name.clone()).style(pos_style),
        Cell::from(pilot.last_lap.to_string()),
        Cell::from(pilot.last_gate.to_string()),
        Cell::from(format_race_time(pilot.last_time_ms)),
        Cell::from(format_tui_gap(leader, pilot)),
        status_cell,
    ])
}

fn podium_style(position: u32) -> Style {
    match position {
        1 => Style::default()
            .fg(Color::Yellow)
            .add_modifier(Modifier::BOLD),
        2 => Style::default()
            .fg(Color::White)
            .add_modifier(Modifier::BOLD),
        3 => Style::default().fg(Color::Cyan),
        _ => Style::default(),
    }
}

fn format_tui_gap(leader: Option<&PilotHeatState>, pilot: &PilotHeatState) -> String {
    let Some(first) = leader else {
        return "-".to_owned();
    };
    if pilot.position <= 1 || std::ptr::eq(first, pilot) {
        return "LEADER".to_owned();
    }
    if first.last_lap > pilot.last_lap {
        return format!("+{}L", first.last_lap - pilot.last_lap);
    }
    let lead_ms = first.last_time_ms.as_millis();
    let pilot_ms = pilot.last_time_ms.as_millis();
    if pilot_ms >= lead_ms {
        return format!(
            "+{}",
            format_race_time(RaceTimeMs::from_millis(pilot_ms - lead_ms))
        );
    }
    "-".to_owned()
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
        HeatLifecycle::ReadyToCommit => "READY TO COMMIT - PRESS [Space]".to_owned(),
        HeatLifecycle::Aborted => "Aborted".to_owned(),
    }
}

fn visible_window<T>(items: &[T], scroll: usize, visible_rows: usize) -> (usize, usize) {
    if items.is_empty() || visible_rows == 0 {
        return (0, 0);
    }
    let max_start = items.len().saturating_sub(visible_rows);
    let start = scroll.min(max_start);
    let end = (start + visible_rows).min(items.len());
    (start, end)
}

fn scroll_suffix(total: usize, start: usize, end: usize, hint: &str) -> String {
    if end.saturating_sub(start) >= total || total == 0 {
        return String::new();
    }
    format!(" (rows {}-{} of {total} {hint})", start + 1, end)
}

fn render_standings(frame: &mut Frame<'_>, area: Rect, state: &EventState, scroll: usize) {
    match state.phase {
        EventPhase::FinalsRunning | EventPhase::EventCompleted => {
            render_final_standings(frame, area, state, scroll);
        }
        EventPhase::LobbySetup | EventPhase::TimeTrials | EventPhase::BracketPreview => {
            render_time_trial_standings(frame, area, &state.time_trials, scroll);
        }
    }
}

fn render_time_trial_standings(
    frame: &mut Frame<'_>,
    area: Rect,
    entries: &[TimeTrialEntry],
    scroll: usize,
) {
    let visible_rows = usize::from(area.height.saturating_sub(3));
    let (start, end) = visible_window(entries, scroll, visible_rows);
    let rows = entries
        .get(start..end)
        .unwrap_or(&[])
        .iter()
        .map(time_trial_row);
    let suffix = scroll_suffix(entries.len(), start, end, "Up/Dn");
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
            .title(format!(" Time Trial Standings{suffix} ")),
    );
    frame.render_widget(table, area);
}

fn time_trial_row(entry: &TimeTrialEntry) -> Row<'static> {
    let best_lap = entry
        .best_lap_ms
        .map_or_else(|| "-".to_owned(), format_race_time);
    let style = podium_style(entry.rank);
    Row::new([
        Cell::from(format!("#{}", entry.rank)).style(style),
        Cell::from(entry.pilot_name.clone()).style(style),
        Cell::from(format_tt_metric(entry.metric)),
        Cell::from(best_lap),
        Cell::from(entry.runs_count.to_string()),
    ])
}

fn render_final_standings(frame: &mut Frame<'_>, area: Rect, state: &EventState, scroll: usize) {
    let active = state.active_final().or_else(|| state.finals.first());
    let standings = active.map_or(&[][..], |node| node.standings.as_slice());
    let visible_rows = usize::from(area.height.saturating_sub(3));
    let (start, end) = visible_window(standings, scroll, visible_rows);
    let suffix = scroll_suffix(standings.len(), start, end, "Up/Dn");
    let title = active.map_or_else(
        || " Final Standings ".to_owned(),
        |node| format!(" Final Standings - {}{suffix} ", node.label),
    );
    let rows = standings
        .get(start..end)
        .unwrap_or(&[])
        .iter()
        .map(final_standing_row);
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
    let style = if row.advanced {
        Style::default()
            .fg(Color::Green)
            .add_modifier(Modifier::BOLD)
    } else {
        podium_style(row.rank_in_final)
    };
    Row::new([
        Cell::from(row.rank_in_final.to_string()).style(style),
        Cell::from(format!("{}{marker}", row.pilot_name)).style(style),
        Cell::from(row.total_points.to_string()),
        Cell::from(format!("#{}", row.time_trial_rank)),
    ])
}

fn render_right_pane(frame: &mut Frame<'_>, area: Rect, model: &TuiRenderModel<'_>) {
    let [bracket_area, alerts_area, logs_area] = Layout::vertical([
        Constraint::Percentage(45),
        Constraint::Percentage(25),
        Constraint::Percentage(30),
    ])
    .areas(area);

    render_bracket_panel(
        frame,
        bracket_area,
        &model.snapshot.state,
        model.ui.bracket_scroll,
    );
    render_alerts_panel(frame, alerts_area, &model.snapshot.alerts);
    render_logs_panel(frame, logs_area, &model.snapshot.recent_logs);
}

fn render_bracket_panel(frame: &mut Frame<'_>, area: Rect, state: &EventState, scroll: usize) {
    let all_lines = build_bracket_lines(state);
    let visible_rows = usize::from(area.height.saturating_sub(2));
    let (start, end) = visible_window(&all_lines, scroll, visible_rows);
    let suffix = scroll_suffix(all_lines.len(), start, end, "PgUp/PgDn");
    let title = if state.phase == EventPhase::BracketPreview {
        format!(
            " Finals Bracket (Size: {}, Heats: {}){suffix} ",
            state.config.finals.target_group_size, state.config.finals.heats_per_final
        )
    } else {
        format!(" Finals Bracket{suffix} ")
    };
    let visible_lines = all_lines.get(start..end).unwrap_or(&[]).to_vec();
    let widget = Paragraph::new(visible_lines)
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
        sanitize_tui_text(&text),
        Style::default().fg(color).add_modifier(Modifier::BOLD),
    ))
}

fn sanitize_tui_text(raw: &str) -> String {
    raw.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn render_logs_panel(frame: &mut Frame<'_>, area: Rect, recent_logs: &[String]) {
    let skip_count = recent_logs.len().saturating_sub(MAX_DISPLAY_LOGS);
    let lines: Vec<Line<'static>> = recent_logs
        .iter()
        .skip(skip_count)
        .map(|entry| Line::from(sanitize_tui_text(entry)))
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

fn keycap_span(key: &str, highlight: bool) -> Span<'static> {
    if highlight {
        return Span::styled(
            format!(" [{key}] "),
            Style::default()
                .fg(Color::Black)
                .bg(Color::Green)
                .add_modifier(Modifier::BOLD),
        );
    }
    Span::styled(
        format!("[{key}]"),
        Style::default()
            .fg(Color::Cyan)
            .add_modifier(Modifier::BOLD),
    )
}

fn build_keycap_line(items: &[(&str, &str, bool)]) -> Line<'static> {
    let mut spans = vec![Span::raw(" ")];
    for (idx, (key, label, highlight)) in items.iter().enumerate() {
        if idx > 0 {
            spans.push(Span::raw(" "));
        }
        spans.push(keycap_span(key, *highlight));
        spans.push(Span::raw(format!(" {label}")));
    }
    Line::from(spans)
}

fn footer_hotkey_line(state: &EventState) -> Line<'static> {
    let commit_ready = state.heat_tracker.lifecycle == HeatLifecycle::ReadyToCommit;
    let ready_to_finalize =
        state.phase == EventPhase::FinalsRunning && state.all_finals_completed();
    match state.phase {
        EventPhase::LobbySetup => {
            build_keycap_line(&[("P", "Start Time Trials", false), ("Q", "Quit", false)])
        }
        EventPhase::TimeTrials => build_keycap_line(&[
            ("Space", "Commit", commit_ready),
            ("D", "Discard", false),
            ("C", "Cut", false),
            ("P", "Close TT", false),
            ("R", "Pilots", false),
            ("Up/Dn", "Scroll", false),
            ("Q", "Quit", false),
        ]),
        EventPhase::BracketPreview => build_keycap_line(&[
            ("Space/P", "Confirm", false),
            ("R", "Size (4..6)", false),
            ("H", "Heats (1..5)", false),
            ("B", "Reopen TT", false),
            ("PgUp/Dn", "Scroll", false),
            ("Q", "Quit", false),
        ]),
        EventPhase::FinalsRunning => build_keycap_line(&[
            ("Space", "Commit", commit_ready),
            ("F", "Force", false),
            ("E", "Edit Heat", false),
            ("D", "Discard", false),
            ("C", "Cut", false),
            ("P", "Finalize", ready_to_finalize),
            ("Up/Dn", "Scroll", false),
            ("Q", "Quit", false),
        ]),
        EventPhase::EventCompleted => build_keycap_line(&[
            ("Up/Dn", "Scroll", false),
            ("Q", "Quit (Event Completed)", false),
        ]),
    }
}

fn render_footer(frame: &mut Frame<'_>, area: Rect, model: &TuiRenderModel<'_>) {
    let hints_line = footer_hotkey_line(&model.snapshot.state);
    let lines = match &model.ui.status_banner {
        Some(banner) => vec![
            Line::from(Span::styled(
                format!(" {banner}"),
                Style::default()
                    .fg(Color::Yellow)
                    .add_modifier(Modifier::BOLD),
            )),
            hints_line,
        ],
        None => vec![hints_line],
    };
    let widget = Paragraph::new(lines)
        .block(Block::default().borders(Borders::ALL).title(" Controls "))
        .wrap(Wrap { trim: true });
    frame.render_widget(widget, area);
}

fn open_modal_popup(frame: &mut Frame<'_>, width: u16, height: u16) -> Rect {
    let popup = centered_fixed_rect(width, height, frame.area());
    frame.render_widget(Clear, popup);
    popup
}

fn render_modal(frame: &mut Frame<'_>, model: &TuiRenderModel<'_>) {
    let Some(active_modal) = &model.ui.modal else {
        return;
    };
    match active_modal {
        ActiveModal::Confirm(pending) => {
            let popup = open_modal_popup(frame, 64, 8);
            render_confirm_modal(frame, popup, pending);
        }
        ActiveModal::PilotManager {
            selected,
            merge_source,
        } => {
            let popup = open_modal_popup(frame, 76, 16);
            let entries = &model.snapshot.state.time_trials;
            render_pilot_manager_modal(frame, popup, entries, *selected, merge_source.as_deref());
        }
        ActiveModal::GroupSizePicker { current } => {
            let popup = open_modal_popup(frame, 76, 11);
            let pilot_count = model.snapshot.state.time_trials.len();
            render_group_size_modal(frame, popup, pilot_count, *current);
        }
        ActiveModal::HeatsPerFinalPicker { current } => {
            let popup = open_modal_popup(frame, 74, 11);
            let finals_count = model.snapshot.state.finals.len();
            render_heats_per_final_modal(frame, popup, finals_count, *current);
        }
        ActiveModal::HeatEditor {
            final_index,
            heat_number,
            rows,
            selected,
        } => {
            let height = u16::try_from(rows.len())
                .unwrap_or(u16::MAX)
                .saturating_add(7)
                .clamp(11, 20);
            let popup = open_modal_popup(frame, 98, height);
            render_heat_editor_modal(
                frame,
                popup,
                &model.snapshot.state,
                *final_index,
                *heat_number,
                rows,
                *selected,
            );
        }
    }
}

fn confirm_severity_color(pending: &PendingAction) -> Color {
    match pending {
        PendingAction::DiscardHeat | PendingAction::Quit => Color::Red,
        PendingAction::FinalizeEvent => Color::Green,
        PendingAction::CutHeatShort
        | PendingAction::CloseTimeTrials
        | PendingAction::ReopenTimeTrials => Color::Yellow,
    }
}

fn render_confirm_modal(frame: &mut Frame<'_>, area: Rect, pending: &PendingAction) {
    let color = confirm_severity_color(pending);
    let lines = vec![
        Line::from(""),
        Line::from(Span::styled(
            format!("  {}", confirm_prompt(pending)),
            Style::default().add_modifier(Modifier::BOLD),
        )),
        Line::from(""),
        Line::from(vec![
            Span::raw("  "),
            Span::styled(
                " [Y / Enter] Confirm ",
                Style::default()
                    .fg(Color::Black)
                    .bg(color)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::raw("   "),
            Span::styled(" [N / Esc] Cancel ", Style::default().fg(Color::DarkGray)),
        ]),
    ];
    let widget = Paragraph::new(lines)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(color))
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
    merge_source: Option<&str>,
) {
    let max_idx = entries.len().saturating_sub(1);
    let bounded = selected.min(max_idx);
    let visible_rows = usize::from(area.height.saturating_sub(6)).max(1);
    let scroll_start = bounded.saturating_sub(visible_rows.saturating_sub(1));
    let (start, end) = visible_window(entries, scroll_start, visible_rows);

    let mut lines = vec![pilot_manager_header_line(merge_source), Line::from("")];
    lines.extend(
        entries
            .get(start..end)
            .unwrap_or(&[])
            .iter()
            .enumerate()
            .map(|(rel_idx, entry)| {
                let idx = start + rel_idx;
                pilot_manager_row_line(entry, idx == bounded, merge_source)
            }),
    );
    lines.push(Line::from(""));
    lines.push(pilot_manager_footer_line(merge_source));

    let title = if merge_source.is_some() {
        " Pilot Roster Manager (Merge) "
    } else {
        " Pilot Roster Manager "
    };
    let widget = Paragraph::new(lines)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(Color::Cyan))
                .title(title),
        )
        .wrap(Wrap { trim: false });
    frame.render_widget(widget, area);
}

fn pilot_manager_header_line(merge_source: Option<&str>) -> Line<'static> {
    let text = match merge_source {
        Some(from) => format!("  Merge '{from}' into target pilot — [Enter] Merge  [Esc] Back"),
        None => "  Select a pilot to remove or merge from Time Trials:".to_owned(),
    };
    Line::from(Span::styled(
        text,
        Style::default().add_modifier(Modifier::BOLD),
    ))
}

fn pilot_manager_footer_line(merge_source: Option<&str>) -> Line<'static> {
    if merge_source.is_some() {
        return Line::from(vec![
            Span::raw("  "),
            keycap_span("Up/Dn", false),
            Span::raw(" Select Target   "),
            Span::styled(
                " [Enter] Merge ",
                Style::default()
                    .fg(Color::Black)
                    .bg(Color::Green)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::raw("   "),
            keycap_span("Esc", false),
            Span::raw(" Back"),
        ]);
    }
    Line::from(vec![
        Span::raw("  "),
        keycap_span("Up/Dn", false),
        Span::raw(" Move   "),
        keycap_span("M", false),
        Span::raw(" Merge   "),
        Span::styled(
            " [Enter / Del] Remove ",
            Style::default()
                .fg(Color::Black)
                .bg(Color::Red)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw("   "),
        keycap_span("Esc", false),
        Span::raw(" Close"),
    ])
}

fn pilot_manager_row_line(
    entry: &TimeTrialEntry,
    is_selected: bool,
    merge_source: Option<&str>,
) -> Line<'static> {
    let marker = if is_selected { "> " } else { "  " };
    let source_tag = if merge_source == Some(entry.pilot_name.as_str()) {
        " [SRC]"
    } else {
        ""
    };
    let style = if is_selected {
        Style::default()
            .fg(Color::Yellow)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default()
    };
    Line::from(Span::styled(
        format!(
            "  {marker}#{} {} ({}, {} runs){source_tag}",
            entry.rank,
            entry.pilot_name,
            format_tt_metric(entry.metric),
            entry.runs_count
        ),
        style,
    ))
}

fn render_heat_editor_modal(
    frame: &mut Frame<'_>,
    area: Rect,
    state: &EventState,
    final_index: FinalIndex,
    heat_number: u8,
    rows: &[HeatEditRow],
    selected: usize,
) {
    let node = state.finals.get(usize::from(final_index.as_u8()));
    let final_label = node.map_or("Final", |n| n.label.as_str());
    let heats_completed = node.map_or(heat_number, |n| n.heats_completed.max(heat_number));
    let bounded = selected.min(rows.len().saturating_sub(1));
    let visible_rows = usize::from(area.height.saturating_sub(6)).max(1);
    let scroll_start = bounded.saturating_sub(visible_rows.saturating_sub(1));
    let (start, end) = visible_window(rows, scroll_start, visible_rows);

    let header = format!("  {final_label} — Heat {heat_number}/{heats_completed}");
    let mut lines = vec![
        Line::from(Span::styled(
            header,
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD),
        )),
        Line::from(""),
    ];
    let preview_lines = build_heat_editor_preview_lines(
        rows,
        &state.config.finals.points_table,
        bounded,
        start,
        end,
    );
    lines.extend(preview_lines);
    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        "  [<-/->] Heat  [Up/Dn] Select  [U/I or K/J] Move  [X] DQ  [N] DNS  [Enter] Save  [Esc] Cancel",
        Style::default().fg(Color::Cyan),
    )));

    let widget = Paragraph::new(lines)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(Color::Cyan))
                .title(format!(" Heat Editor - {final_label} ")),
        )
        .wrap(Wrap { trim: false });
    frame.render_widget(widget, area);
}

fn build_heat_editor_preview_lines(
    rows: &[HeatEditRow],
    points_table: &[u32],
    selected: usize,
    start: usize,
    end: usize,
) -> Vec<Line<'static>> {
    let mut active_rank = 0_usize;
    rows.iter()
        .enumerate()
        .filter_map(|(idx, row)| {
            let current_active_idx = if row.outcome == HeatEditOutcome::Active {
                let rank_idx = active_rank;
                active_rank = active_rank.saturating_add(1);
                Some(rank_idx)
            } else {
                None
            };
            if idx < start || idx >= end {
                return None;
            }
            Some(heat_editor_row_line(
                row,
                current_active_idx,
                points_table,
                idx == selected,
            ))
        })
        .collect()
}

fn heat_editor_row_line(
    row: &HeatEditRow,
    active_rank_idx: Option<usize>,
    points_table: &[u32],
    is_selected: bool,
) -> Line<'static> {
    let marker = if is_selected { "> " } else { "  " };
    let (tag, points, tag_color) =
        heat_editor_outcome_preview(row.outcome, active_rank_idx, points_table);
    let base_style = if is_selected {
        Style::default()
            .fg(Color::Yellow)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default()
    };
    let tag_style = if is_selected {
        base_style
    } else {
        Style::default().fg(tag_color).add_modifier(Modifier::BOLD)
    };
    Line::from(vec![
        Span::styled(format!("  {marker}"), base_style),
        Span::styled(format!("{tag:<4}"), tag_style),
        Span::styled(format!(" {:<24} ", row.pilot_name), base_style),
        Span::styled(format!("{points} pts"), base_style),
    ])
}

fn heat_editor_outcome_preview(
    outcome: HeatEditOutcome,
    active_rank_idx: Option<usize>,
    points_table: &[u32],
) -> (String, u32, Color) {
    match outcome {
        HeatEditOutcome::Active => {
            let rank_idx = active_rank_idx.unwrap_or(0);
            let pts = points_table.get(rank_idx).copied().unwrap_or(0);
            (
                format!("#{}", rank_idx.saturating_add(1)),
                pts,
                Color::Green,
            )
        }
        HeatEditOutcome::Dq => ("DQ".to_owned(), 0, Color::Red),
        HeatEditOutcome::Dns => ("DNS".to_owned(), 0, Color::DarkGray),
    }
}

fn format_bracket_split_preview(pilot_count: usize, group_size: u8) -> String {
    if pilot_count == 0 {
        return "No Time Trial pilots seeded yet.".to_owned();
    }
    let Ok(sizes) = compute_final_sizes(pilot_count, group_size) else {
        return format!("Preview unavailable for {pilot_count} pilots.");
    };
    let advance_k = group_size / 2;
    let parts: Vec<String> = sizes
        .iter()
        .enumerate()
        .map(|(idx, size)| {
            let letter =
                u8::try_from(idx).map_or('Z', |n| char::from(b'A'.saturating_add(n.min(25))));
            format!("{letter}-Final ({size})")
        })
        .collect();
    format!(
        "Preview ({pilot_count} pilots): {} | top {advance_k} bump up",
        parts.join(", ")
    )
}

fn group_option_pill(size: u8, current: u8) -> Span<'static> {
    let label = format!(" [{size}] {size} pilots ");
    if size == current {
        return Span::styled(
            label,
            Style::default()
                .fg(Color::Black)
                .bg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        );
    }
    Span::styled(label, Style::default().fg(Color::Gray))
}

fn render_group_size_modal(frame: &mut Frame<'_>, area: Rect, pilot_count: usize, current: u8) {
    let preview = format_bracket_split_preview(pilot_count, current);
    let lines = vec![
        Line::from(""),
        Line::from(vec![
            Span::raw("  "),
            group_option_pill(4, current),
            Span::raw("  "),
            group_option_pill(5, current),
            Span::raw("  "),
            group_option_pill(6, current),
        ]),
        Line::from(""),
        Line::from(Span::styled(
            format!("  {preview}"),
            Style::default().fg(Color::Yellow),
        )),
        Line::from(""),
        Line::from(vec![
            Span::raw("  "),
            keycap_span("4/5/6", false),
            Span::raw(" Apply Now   "),
            keycap_span("Left/Right", false),
            Span::raw(" Preview   "),
            Span::styled(
                " [Enter] Apply ",
                Style::default()
                    .fg(Color::Black)
                    .bg(Color::Green)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::raw("   "),
            keycap_span("Esc", false),
            Span::raw(" Cancel"),
        ]),
    ];
    let widget = Paragraph::new(lines)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(Color::Cyan))
                .title(" Finals Group Size Picker "),
        )
        .wrap(Wrap { trim: true });
    frame.render_widget(widget, area);
}

fn heats_option_pill(heats: u8, current: u8) -> Span<'static> {
    let label = format!(" [{heats}] {heats}h ");
    if heats == current {
        return Span::styled(
            label,
            Style::default()
                .fg(Color::Black)
                .bg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        );
    }
    Span::styled(label, Style::default().fg(Color::Gray))
}

fn heats_pills_line(current: u8) -> Line<'static> {
    let mut spans = vec![Span::raw("  ")];
    for heats in 1..=5 {
        if heats > 1 {
            spans.push(Span::raw("  "));
        }
        spans.push(heats_option_pill(heats, current));
    }
    Line::from(spans)
}

fn render_heats_per_final_modal(
    frame: &mut Frame<'_>,
    area: Rect,
    finals_count: usize,
    current: u8,
) {
    let total_heats = finals_count.saturating_mul(usize::from(current));
    let preview = format!(
        "Preview: {finals_count} Final(s) x {current} heat(s) = {total_heats} total Finals heats"
    );
    let lines = vec![
        Line::from(""),
        heats_pills_line(current),
        Line::from(""),
        Line::from(Span::styled(
            format!("  {preview}"),
            Style::default().fg(Color::Yellow),
        )),
        Line::from(""),
        Line::from(vec![
            Span::raw("  "),
            keycap_span("1-5", false),
            Span::raw(" Apply Now   "),
            keycap_span("Left/Right", false),
            Span::raw(" Preview   "),
            Span::styled(
                " [Enter] Apply ",
                Style::default()
                    .fg(Color::Black)
                    .bg(Color::Green)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::raw("   "),
            keycap_span("Esc", false),
            Span::raw(" Cancel"),
        ]),
    ];
    let widget = Paragraph::new(lines)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(Color::Cyan))
                .title(" Heats Per Final Picker "),
        )
        .wrap(Wrap { trim: true });
    frame.render_widget(widget, area);
}

fn centered_fixed_rect(width: u16, height: u16, area: Rect) -> Rect {
    let w = width
        .min(area.width.saturating_sub(2))
        .max(area.width.min(20));
    let h = height
        .min(area.height.saturating_sub(2))
        .max(area.height.min(6));
    let x = area.x.saturating_add(area.width.saturating_sub(w) / 2);
    let y = area.y.saturating_add(area.height.saturating_sub(h) / 2);
    Rect::new(x, y, w, h)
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
