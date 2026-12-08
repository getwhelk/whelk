use super::*;

pub(crate) fn composer_hints(app: &App) -> &'static str {
    if let Some(watching) = &app.watching {
        if watching.awaiting_owner {
            "read-only  the owner has an approval to answer  Esc stop watching"
        } else {
            "read-only  Esc stop watching"
        }
    } else if app.approval_focus {
        "1-9 answer  Esc back to the message"
    } else if app.transcript.pending_permission.is_some() {
        "Tab answer the approval  ^K palette  ^W keys"
    } else if app.sending.is_some() || app.streaming.is_some() || app.agent_turn_running() {
        "Enter queue  Esc stop the turn  ^K palette  ^W keys"
    } else if app.can_arm_current() {
        "^K add a workspace  Alt-Enter new line  ^V detail  ^W keys"
    } else {
        "^K palette  Alt-Enter new line  ^V detail  ^W keys"
    }
}

pub(crate) fn composer_lines(app: &App, ledger: &Ledger) -> Vec<Line<'static>> {
    let plain = Style::default().fg(ledger.foreground);
    let caret = app.caret_at();
    let mut lines = Vec::new();
    let mut start = 0;
    for row in app.typed.split('\n') {
        let end = start + row.len();
        if (start..=end).contains(&caret) {
            let column = caret - start;
            let under = row[column..].chars().next();
            let rest = column + under.map_or(0, char::len_utf8);
            lines.push(Line::from(vec![
                Span::styled(row[..column].to_string(), plain),
                Span::styled(
                    under.map_or(" ".to_string(), String::from),
                    plain.add_modifier(Modifier::REVERSED),
                ),
                Span::styled(row[rest..].to_string(), plain),
            ]));
        } else {
            lines.push(Line::styled(row.to_string(), plain));
        }
        start = end + 1;
    }
    lines
}

pub(crate) fn draw_composer(frame: &mut Frame, area: Rect, app: &App) {
    let ledger = app.ledger;
    let quiet = Style::default().fg(ledger.secondary);
    let (lines, caret_row) = if app.watching.is_some() && app.typed.is_empty() {
        (
            vec![Line::styled(
                super::watch::READ_ONLY_SENTENCE,
                Style::default().fg(ledger.foreground),
            )],
            0,
        )
    } else if app.streaming.is_some() {
        (
            vec![Line::styled("waiting for the answer\u{2026}", quiet)],
            0,
        )
    } else if app.sending.is_some() {
        (vec![Line::styled("sending the turn\u{2026}", quiet)], 0)
    } else {
        let caret_row = app.typed[..app.caret_at()].matches('\n').count();
        (composer_lines(app, &ledger), caret_row)
    };
    let held = if app.pending.is_empty() {
        String::new()
    } else {
        let names: Vec<&str> = app
            .pending
            .iter()
            .map(|it| it.filename.as_deref().unwrap_or("file"))
            .collect();
        format!(" {} ", names.join(", "))
    };
    let hints = composer_hints(app);
    let workspace = app
        .current()
        .and_then(|conversation| app.armed.get(&conversation.id))
        .map(|session| session.workspace.trim())
        .filter(|workspace| !workspace.is_empty())
        .map(super::transcript::workspace_name);
    let title = if let Some(watching) = &app.watching {
        Line::from(vec![
            Span::styled(" Watching  ", quiet),
            Span::styled(
                watching.title.clone(),
                Style::default().fg(ledger.foreground),
            ),
            Span::styled(format!("  {hints} "), quiet),
        ])
    } else if let Some(workspace) = workspace {
        Line::from(vec![
            Span::styled(" Message  ", quiet),
            Span::styled(workspace, Style::default().fg(ledger.work)),
            Span::styled(format!("{held}  {hints} "), quiet),
        ])
    } else {
        Line::from(Span::styled(format!(" Message{held}  {hints} "), quiet))
    };
    let inside = area.height.saturating_sub(2).max(1) as usize;
    let scroll = caret_row.saturating_sub(inside - 1);
    frame.render_widget(
        Paragraph::new(lines)
            .wrap(Wrap { trim: false })
            .scroll((scroll.min(u16::MAX as usize) as u16, 0))
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .border_style(Style::default().fg(ledger.hairline))
                    .title(title),
            ),
        area,
    );
}

pub(crate) fn composer_height(app: &App) -> u16 {
    let lines = app.typed.split('\n').count().clamp(1, 6) as u16;
    lines + 2
}
