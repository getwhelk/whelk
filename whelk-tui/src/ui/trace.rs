use crossterm::event::KeyCode;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::Line;
use ratatui::widgets::{Paragraph, Wrap};
use ratatui::Frame;
use whelk_server_client::traces::{self, RunTrace};

use super::{hairline, App, Overlay};

/// A read-only view of one run's trace: each turn, its tool calls with their
/// rung and outcome, the tokens, and any revert (WHK-1190). It reads
/// GET /session/:id/trace through the shared client.
pub(super) struct TracePanel {
    session_id: String,
    trace: Option<RunTrace>,
    error: Option<String>,
    scroll: u16,
}

impl App {
    pub(super) fn open_trace(&mut self, session_id: String) {
        let (base, token) = self.server_pair();
        let (trace, error) = match traces::trace(&base, token.as_deref(), &session_id) {
            Ok(trace) => (Some(trace), None),
            Err(end) => (None, Some(whelk_server_client::sentence_for_end(&end))),
        };
        self.overlay = Some(Overlay::Trace(TracePanel {
            session_id,
            trace,
            error,
            scroll: 0,
        }));
    }

    pub(super) fn trace_key(&mut self, code: KeyCode) {
        let Some(Overlay::Trace(panel)) = &mut self.overlay else {
            return;
        };
        match code {
            KeyCode::Up => panel.scroll = panel.scroll.saturating_sub(1),
            KeyCode::Down => panel.scroll = panel.scroll.saturating_add(1),
            KeyCode::Esc => self.overlay = None,
            _ => {}
        }
    }
}

pub(super) fn draw_trace(frame: &mut Frame, area: Rect, app: &App, panel: &TracePanel) {
    let ledger = app.ledger;
    let quiet = Style::default().fg(ledger.secondary);
    let body = Style::default().fg(ledger.foreground);
    let mut lines: Vec<Line> = Vec::new();

    if let Some(error) = &panel.error {
        lines.push(Line::styled(
            format!("  {error}"),
            Style::default().fg(ledger.failure),
        ));
    } else if let Some(trace) = &panel.trace {
        if trace.turns.is_empty() {
            lines.push(Line::styled("  No turns yet.", quiet));
        }
        for (index, turn) in trace.turns.iter().enumerate() {
            let model = turn.model.as_deref().unwrap_or("?");
            let stop = turn.stop_reason.as_deref().unwrap_or("-");
            let tokens = turn
                .total_tokens
                .map(|t| t.to_string())
                .unwrap_or_else(|| "-".to_string());
            lines.push(Line::styled(
                format!("  Turn {} — {model} · {stop} · {tokens} tokens", index + 1),
                body,
            ));
            for call in &turn.tool_calls {
                let rung = call.rung.as_deref().unwrap_or("-");
                let status = call.status.as_deref().unwrap_or("-");
                let duration = call
                    .duration_ms
                    .map(|d| format!("{d}ms"))
                    .unwrap_or_else(|| "-".to_string());
                let approval = if call.approval_requested {
                    " · approval"
                } else {
                    ""
                };
                lines.push(Line::styled(
                    format!(
                        "    {} · {rung} · {status} · {duration}{approval}",
                        call.name
                    ),
                    quiet,
                ));
            }
            for revert in &turn.reverts {
                lines.push(Line::styled(format!("    reverted {revert}"), quiet));
            }
            for error in &turn.errors {
                lines.push(Line::styled(
                    format!("    error: {error}"),
                    Style::default().fg(ledger.failure),
                ));
            }
        }
    } else {
        lines.push(Line::styled("  Loading...", quiet));
    }
    lines.push(Line::from(""));
    lines.push(Line::styled("  Up/Down scroll, Esc closes.", quiet));

    let title = format!(" Run trace — {} ", panel.session_id);
    frame.render_widget(
        Paragraph::new(lines)
            .wrap(Wrap { trim: false })
            .scroll((panel.scroll, 0))
            .block(hairline(ledger, &title)),
        area,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use whelk_server_client::fake::{Answer, FakeHub};

    fn hub_server(base_url: &str) -> whelk_record::store::Server {
        whelk_record::store::Server {
            id: whelk_record::mint_server_id(),
            name: "Studio".to_string(),
            base_url: base_url.to_string(),
            kind: whelk_record::store::KIND_WHELK_HUB.to_string(),
            dialect: "generic".to_string(),
            default_model: None,
            has_api_key: false,
            workspace: None,
            cached_models_json: None,
            created_at: 1_700_000_000_000,
            shared_from: None,
        }
    }

    #[test]
    fn the_panel_shows_a_run_trace_from_the_server() {
        let hub = FakeHub::start(|seen| match (seen.method.as_str(), seen.route()) {
            ("GET", "/session/ses_1/trace") => Answer::ok(json!({
                "session_id": "ses_1",
                "turns": [{
                    "message_id": "a1", "started_at_ms": 100, "model": "qwen",
                    "stop_reason": "natural", "tokens": {"total_tokens": 1280},
                    "tool_calls": [{"tool_call_id": "t1", "name": "write_file",
                        "status": "completed", "rung": "reversible_contained",
                        "duration_ms": 50, "approval_requested": true}],
                    "reverts": ["src/main.rs"]
                }]
            })),
            _ => Answer::ok(json!({})),
        });
        let mut app = super::super::tests::headless();
        app.record
            .store
            .upsert_server(&hub_server(hub.base_url()))
            .expect("the server row is written");

        app.open_trace("ses_1".to_string());
        let Some(Overlay::Trace(panel)) = &app.overlay else {
            panic!("the trace panel opens");
        };
        assert!(panel.error.is_none(), "{:?}", panel.error);
        let trace = panel.trace.as_ref().expect("a trace");
        assert_eq!(trace.turns.len(), 1);
        assert_eq!(
            trace.turns[0].tool_calls[0].rung.as_deref(),
            Some("reversible_contained")
        );
        assert_eq!(trace.turns[0].reverts, vec!["src/main.rs".to_string()]);
    }

    #[test]
    fn an_unreachable_server_shows_an_error_not_an_empty_panel() {
        let mut app = super::super::tests::headless();
        app.record
            .store
            .upsert_server(&hub_server("http://127.0.0.1:1"))
            .expect("the server row is written");
        app.open_trace("ses_1".to_string());
        let Some(Overlay::Trace(panel)) = &app.overlay else {
            panic!("the trace panel opens");
        };
        assert!(panel.trace.is_none());
        assert!(panel.error.is_some());
    }
}
