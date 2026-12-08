use super::*;

pub(crate) fn move_offer_line() -> String {
    format!(
        "{} ^N adds a server. Esc dismisses.",
        whelk_server_client::move_offer::SENTENCE
    )
}
pub(crate) fn draw_status(frame: &mut Frame, area: Rect, app: &App) {
    let ledger = app.ledger;
    let title = app
        .current()
        .map(|conversation| conversation.title.clone())
        .unwrap_or_else(|| "Whelk".to_string());
    let armed = app
        .current()
        .is_some_and(|conversation| app.armed.contains_key(&conversation.id));
    let model = app
        .current()
        .and_then(|conversation| conversation.model_id.clone())
        .unwrap_or_default();

    let dot = || Span::styled("  \u{00b7}  ", Style::default().fg(ledger.hairline));
    let mut spans = vec![Span::styled(title, Style::default().fg(ledger.foreground))];
    if !armed && app.current().is_some() {
        spans.push(dot());
        spans.push(Span::styled(
            "k to add a workspace",
            Style::default().fg(ledger.accent),
        ));
    }
    if armed {
        if let Some(workspace) = app
            .current()
            .and_then(|conversation| app.armed.get(&conversation.id))
            .map(|session| session.workspace.trim())
            .filter(|workspace| !workspace.is_empty())
            .map(super::transcript::workspace_name)
        {
            spans.push(dot());
            spans.push(Span::styled(
                workspace,
                Style::default().fg(ledger.secondary),
            ));
        }
    }
    if let Some((failures, after_millis)) = app
        .current()
        .and_then(|conversation| app.armed.get(&conversation.id))
        .and_then(|session| session.reconnecting)
    {
        spans.push(dot());
        spans.push(Span::styled(
            reconnecting_words(failures, after_millis),
            Style::default().fg(ledger.failure),
        ));
    }
    if !model.is_empty() {
        spans.push(dot());
        spans.push(Span::styled(model, Style::default().fg(ledger.secondary)));
    }
    // The last answer's own word, not the model list's: a turn the server
    // routed to a cloud provider is badged, and a local one is not (RD-912).
    if app
        .current()
        .and_then(|conversation| app.answered.get(&conversation.id))
        .is_some_and(|answer| answer.cloud)
    {
        spans.push(Span::raw(" "));
        spans.push(Span::styled(
            " CLOUD ",
            Style::default().fg(ledger.seal_text).bg(ledger.seal),
        ));
    }
    spans.push(dot());
    spans.push(Span::styled(
        format!(
            "^K palette ({}/{})",
            (app.selected + 1).min(app.conversations.len()),
            app.conversations.len()
        ),
        Style::default().fg(ledger.secondary),
    ));
    if let Some(active) = app.sync_circle_exists() {
        spans.push(dot());
        let hint = if active {
            "sync circle waiting · ^K Sync to link this device"
        } else {
            "sync off · ^K Sync to set up"
        };
        spans.push(Span::styled(hint, Style::default().fg(ledger.accent)));
    }
    if app.transcript_scroll.is_some() {
        spans.push(dot());
        spans.push(Span::styled(
            "\u{2193} alt+End for the latest",
            Style::default().fg(ledger.accent),
        ));
    }
    if !app.needs_you.is_empty() {
        spans.push(dot());
        spans.push(Span::styled(
            format!(
                "\u{2691} {} other{} need{} you",
                app.needs_you.len(),
                if app.needs_you.len() == 1 { "" } else { "s" },
                if app.needs_you.len() == 1 { "s" } else { "" }
            ),
            Style::default().fg(ledger.accent),
        ));
    }
    if let Some(status) = app.sync_status() {
        spans.push(dot());
        let color = match status.phase {
            whelk_core::sync_status::SyncPhase::Offline => ledger.secondary,
            whelk_core::sync_status::SyncPhase::Error => ledger.failure,
            _ => ledger.secondary,
        };
        spans.push(Span::styled(
            crate::sync_worker::footer_label(status),
            Style::default().fg(color),
        ));
    }
    if let Some(summary) = app.away_summary() {
        spans.push(dot());
        spans.push(Span::styled(summary, Style::default().fg(ledger.accent)));
    }
    frame.render_widget(Paragraph::new(Line::from(spans)), area);
}
/// BEL, and the desktop notification most emulators forward (OSC 777), when a
/// permission request lands somewhere the person is not looking. The wake
/// push is impossible here; a ring is not.
pub(crate) fn reconnecting_words(failures: u32, after_millis: u64) -> String {
    format!(
        "reconnecting: try {} in {}s",
        failures + 1,
        after_millis.div_ceil(1000)
    )
}

pub(crate) fn ring_for_attention() {
    use std::io::Write;
    let mut out = stdout();
    let _ = out.write_all(b"\x07\x1b]777;notify;Whelk;A session needs you\x1b\\");
    let _ = out.flush();
}
pub(crate) fn connector_tier_label(tier: &str) -> Option<&'static str> {
    match tier {
        "unsigned" => Some("Unsigned"),
        "community" => Some("Community"),
        "verified" => Some("Verified"),
        _ => None,
    }
}
