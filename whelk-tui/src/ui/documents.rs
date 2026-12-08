use crossterm::event::KeyCode;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::Line;
use ratatui::widgets::{Paragraph, Wrap};
use ratatui::Frame;
use whelk_core::diff::PatchLineKind;
use whelk_core::doc_artifact::{calls_in, document_diff, DocumentArtifact};
use whelk_core::projection::TranscriptMessage;
use whelk_core::work_turn::MessageFold;

use super::{hairline, osc52_copy, prose_lines, text_lines, App, Overlay};

pub(super) struct DocumentsPanel {
    rows: Vec<DocumentArtifact>,
    selected: usize,
    open: Option<usize>,
    pane: u8,
}

impl App {
    pub(super) fn toggle_documents(&mut self) {
        if matches!(self.overlay, Some(Overlay::Documents(_))) {
            self.overlay = None;
            return;
        }
        self.overlay = Some(Overlay::Documents(DocumentsPanel {
            rows: whelk_record::archive::documents(&self.record.store, None),
            selected: 0,
            open: None,
            pane: 0,
        }));
    }

    pub(super) fn documents_key(&mut self, code: KeyCode) {
        let Some(Overlay::Documents(panel)) = &mut self.overlay else {
            return;
        };
        let count = panel
            .rows
            .get(panel.selected)
            .map_or(0, |it| it.revisions.len());
        match (panel.open, code) {
            (None, KeyCode::Up) => panel.selected = panel.selected.saturating_sub(1),
            (None, KeyCode::Down) if panel.selected + 1 < panel.rows.len() => panel.selected += 1,
            (None, KeyCode::Enter) if count > 0 => panel.open = Some(count - 1),
            (Some(_), KeyCode::Tab) => panel.pane = (panel.pane + 1) % 3,
            (Some(at), KeyCode::Left) => panel.open = Some(at.saturating_sub(1)),
            (Some(at), KeyCode::Right) if at + 1 < count => panel.open = Some(at + 1),
            (Some(at), KeyCode::Char('c')) => {
                let markdown = panel.rows[panel.selected].revisions[at].markdown.clone();
                let written = std::io::Write::write_all(
                    &mut std::io::stdout(),
                    osc52_copy(&markdown).as_bytes(),
                );
                self.notice = Some(match written {
                    Ok(()) => (
                        "the revision went to the clipboard, if this terminal accepts OSC 52."
                            .to_string(),
                        false,
                    ),
                    Err(error) => (format!("the revision was not copied: {error}"), true),
                });
            }
            _ => {}
        }
    }

    pub(super) fn document_card_lines(
        &self,
        message: &TranscriptMessage,
        fold: &MessageFold,
    ) -> Vec<Line<'static>> {
        let messages: &[TranscriptMessage] = match &fold.turn {
            Some(turn) => {
                let last = (turn.last_message as usize + 1).min(self.transcript.messages.len());
                &self.transcript.messages[(turn.first_message as usize).min(last)..last]
            }
            None if !fold.folded => std::slice::from_ref(message),
            None => &[],
        };
        calls_in(messages)
            .into_iter()
            .map(|call| {
                Line::styled(
                    format!(
                        "\u{258c} Document: {}. ^K, then Documents, reads it.",
                        call.title
                    ),
                    Style::default().fg(self.ledger.foreground),
                )
            })
            .collect()
    }
}

pub(super) fn draw_documents(frame: &mut Frame, area: Rect, app: &App, panel: &DocumentsPanel) {
    let ledger = app.ledger;
    let quiet = Style::default().fg(ledger.secondary);
    let mut lines = Vec::new();
    match panel.open.zip(panel.rows.get(panel.selected)) {
        Some((at, document)) => {
            let revision = &document.revisions[at];
            lines.push(Line::styled(
                format!(
                    "  {}, revision {} of {}",
                    document.title,
                    at + 1,
                    document.revisions.len()
                ),
                Style::default().fg(ledger.foreground),
            ));
            lines.push(Line::styled(
                "  Tab: preview, Markdown, changes. Left and Right: revision. c copies. Esc closes.",
                quiet,
            ));
            lines.push(Line::from(""));
            match panel.pane {
                0 => lines.extend(prose_lines(&revision.markdown, &ledger)),
                1 => lines.extend(text_lines(
                    &revision.markdown,
                    "  ",
                    Style::default().fg(ledger.foreground),
                )),
                _ => {
                    let earlier = at
                        .checked_sub(1)
                        .map_or(String::new(), |it| document.revisions[it].markdown.clone());
                    let (added, removed) = ledger.diff_colors();
                    for line in document_diff(earlier, revision.markdown.clone()) {
                        let (mark, color) = match line.kind {
                            PatchLineKind::Addition => ("+ ", added),
                            PatchLineKind::Deletion => ("- ", removed),
                            _ => ("  ", ledger.foreground),
                        };
                        lines.push(Line::styled(
                            format!("{mark}{}", line.text),
                            Style::default().fg(color),
                        ));
                    }
                }
            }
        }
        None if panel.rows.is_empty() => lines.push(Line::styled(
            "  No documents yet. When an agent writes one, it appears here.",
            quiet,
        )),
        None => {
            for (index, document) in panel.rows.iter().enumerate() {
                let mark = if index == panel.selected {
                    "\u{258c} "
                } else {
                    "  "
                };
                lines.push(Line::styled(
                    format!(
                        "{mark}{} ({} revisions)",
                        document.title,
                        document.revisions.len()
                    ),
                    Style::default().fg(ledger.foreground),
                ));
            }
            lines.push(Line::from(""));
            lines.push(Line::styled(
                "  Up and Down pick, Enter reads the one picked, Esc closes.",
                quiet,
            ));
        }
    }
    frame.render_widget(
        Paragraph::new(lines)
            .wrap(Wrap { trim: false })
            .block(hairline(ledger, " Documents ")),
        area,
    );
}
