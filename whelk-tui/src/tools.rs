use std::sync::mpsc::{channel, Receiver, Sender};

use crossterm::event::KeyCode;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph, Wrap};
use ratatui::Frame;
use whelk_server_client::tools::{self, ReviewedTool, ToolReview};

use crate::theme::Ledger;

enum Reply {
    Loaded(Result<ToolReview, String>),
    Changed(Result<ReviewedTool, String>),
}

enum Edit {
    Enabled(bool),
    Describe(String),
    Rollback(i64),
}

pub(crate) struct ToolsPanel {
    base: String,
    token: Option<String>,
    review: ToolReview,
    selected: usize,
    version: usize,
    draft: Option<String>,
    status: Option<(String, bool)>,
    sender: Sender<Reply>,
    replies: Receiver<Reply>,
}

impl ToolsPanel {
    pub(crate) fn open(base: String, token: Option<String>) -> Self {
        let (sender, replies) = channel();
        let panel = ToolsPanel {
            base,
            token,
            review: ToolReview::default(),
            selected: 0,
            version: 0,
            draft: None,
            status: Some(("Reading the tools.".to_string(), false)),
            sender,
            replies,
        };
        panel.load();
        panel
    }

    fn load(&self) {
        let (base, token, sender) = (self.base.clone(), self.token.clone(), self.sender.clone());
        std::thread::spawn(move || {
            let answer = tools::tool_review(&base, token.as_deref())
                .map_err(|end| whelk_server_client::sentence_for_end(&end));
            let _ = sender.send(Reply::Loaded(answer));
        });
    }

    fn send(&mut self, edit: Edit) {
        let Some(tool) = self.current() else {
            return;
        };
        let name = tool.name.clone();
        let (base, token, sender) = (self.base.clone(), self.token.clone(), self.sender.clone());
        self.status = Some(("Sending the change.".to_string(), false));
        std::thread::spawn(move || {
            let token = token.as_deref();
            let answer = match edit {
                Edit::Enabled(on) => tools::set_tool(&base, token, &name, on),
                Edit::Describe(text) => tools::describe_tool(&base, token, &name, &text),
                Edit::Rollback(version) => tools::rollback_tool(&base, token, &name, version),
            }
            .map_err(|end| whelk_server_client::sentence_for_end(&end));
            let _ = sender.send(Reply::Changed(answer));
        });
    }

    pub(crate) fn drain(&mut self) -> bool {
        let mut changed = false;
        while let Ok(reply) = self.replies.try_recv() {
            changed = true;
            match reply {
                Reply::Loaded(Ok(review)) => {
                    self.review = review;
                    self.selected = self.selected.min(self.review.tools.len().saturating_sub(1));
                    self.status = None;
                }
                Reply::Changed(Ok(tool)) => {
                    self.status = Some((format!("Saved {}.", tool.name), false));
                    tools::replace(&mut self.review, tool);
                    self.version = 0;
                }
                Reply::Loaded(Err(said)) | Reply::Changed(Err(said)) => {
                    self.status = Some((said, true));
                }
            }
        }
        changed
    }

    fn current(&self) -> Option<&ReviewedTool> {
        self.review.tools.get(self.selected)
    }

    pub(crate) fn key(&mut self, code: KeyCode) {
        if let Some(draft) = self.draft.as_mut() {
            match code {
                KeyCode::Char(typed) => draft.push(typed),
                KeyCode::Backspace => {
                    draft.pop();
                }
                KeyCode::Enter if !draft.trim().is_empty() => {
                    let text = self.draft.take().unwrap_or_default();
                    self.send(Edit::Describe(text));
                }
                _ => {}
            }
            return;
        }
        let last = self.review.tools.len().saturating_sub(1);
        let versions = self.current().map_or(0, |t| t.versions.len());
        match code {
            KeyCode::Up => {
                self.selected = self.selected.saturating_sub(1);
                self.version = 0;
            }
            KeyCode::Down => {
                self.selected = (self.selected + 1).min(last);
                self.version = 0;
            }
            KeyCode::Char(' ') => {
                if let Some(on) = self.current().map(|t| !t.enabled) {
                    self.send(Edit::Enabled(on));
                }
            }
            KeyCode::Char('e') => {
                self.draft = self.current().map(|t| t.description.clone());
            }
            KeyCode::Char('v') if versions > 0 => self.version = (self.version + 1) % versions,
            KeyCode::Char('b') => {
                let target = self
                    .current()
                    .and_then(|t| t.versions.iter().rev().nth(self.version))
                    .map(|v| v.version);
                if let Some(version) = target {
                    self.send(Edit::Rollback(version));
                }
            }
            KeyCode::Char('r') => {
                self.status = Some(("Reading the tools.".to_string(), false));
                self.load();
            }
            _ => {}
        }
    }

    pub(crate) fn draw(&self, frame: &mut Frame, area: Rect, ledger: Ledger) {
        let hairline = Style::default().fg(ledger.hairline);
        let block = Block::default()
            .borders(Borders::ALL)
            .border_style(hairline)
            .title(Span::styled(
                " Tools ",
                Style::default().fg(ledger.secondary),
            ));
        let inner = block.inner(area);
        frame.render_widget(block, area);
        let rows = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Min(3), Constraint::Length(3)])
            .split(inner);
        let direction = if inner.width >= 90 {
            Direction::Horizontal
        } else {
            Direction::Vertical
        };
        let panes = Layout::default()
            .direction(direction)
            .constraints([Constraint::Percentage(40), Constraint::Percentage(60)])
            .split(rows[0]);
        frame.render_widget(
            Paragraph::new(self.list_lines(ledger)).wrap(Wrap { trim: false }),
            panes[0],
        );
        let edge = Block::default()
            .borders(Borders::LEFT | Borders::TOP)
            .border_style(hairline);
        frame.render_widget(
            Paragraph::new(self.detail_lines(ledger))
                .wrap(Wrap { trim: false })
                .block(edge),
            panes[1],
        );
        frame.render_widget(
            Paragraph::new(self.footer(ledger)).wrap(Wrap { trim: false }),
            rows[1],
        );
    }

    fn list_lines(&self, ledger: Ledger) -> Vec<Line<'static>> {
        let secondary = Style::default().fg(ledger.secondary);
        let text = Style::default().fg(ledger.foreground);
        let mut lines: Vec<Line<'static>> = self
            .review
            .tools
            .iter()
            .enumerate()
            .map(|(index, tool)| {
                let chosen = index == self.selected;
                Line::from(vec![
                    Span::styled(
                        if chosen { "\u{258c}" } else { " " },
                        Style::default().fg(ledger.accent),
                    ),
                    Span::styled(if tool.enabled { "on  " } else { "off " }, secondary),
                    Span::styled(
                        tool.name.clone(),
                        if chosen {
                            text.add_modifier(Modifier::BOLD)
                        } else {
                            text
                        },
                    ),
                ])
            })
            .collect();
        for source in &self.review.sources {
            let drafting = if source.drafting {
                " Your model is drafting the descriptions."
            } else {
                ""
            };
            lines.push(Line::styled(
                format!(" {} at {}.{drafting}", source.title, source.base_url),
                text,
            ));
        }
        lines.push(Line::from(""));
        lines.push(Line::styled(format!(" {}", tools::RULE), text));
        lines
    }

    fn detail_lines(&self, ledger: Ledger) -> Vec<Line<'static>> {
        let secondary = Style::default().fg(ledger.secondary);
        let text = Style::default().fg(ledger.foreground);
        let Some(tool) = self.current() else {
            return vec![Line::styled(
                " No brought tool is known yet.".to_string(),
                text,
            )];
        };
        let (added, removed) = ledger.diff_colors();
        let mut lines = vec![
            Line::styled(format!(" {}", tools::origin_label(tool)), secondary),
            Line::styled(
                format!(
                    " {} for Work sessions. {}",
                    if tool.enabled { "On" } else { "Off" },
                    tools::LADDER_NOTE
                ),
                text,
            ),
            Line::from(""),
            Line::styled(" WHAT THE MODEL READS".to_string(), secondary),
            Line::styled(format!(" {}", tool.description), text),
            Line::from(""),
            Line::styled(" VERSIONS".to_string(), secondary),
        ];
        for (index, version) in tool.versions.iter().rev().enumerate() {
            let mark = if index == self.version {
                "\u{258c}"
            } else {
                " "
            };
            lines.push(Line::from(vec![
                Span::styled(mark, Style::default().fg(ledger.accent)),
                Span::styled(tools::version_heading(version), secondary),
            ]));
            for line in &version.diff {
                let (op, said) = (&line.op, &line.text);
                let color = match op.as_str() {
                    tools::ADDED => added,
                    tools::REMOVED => removed,
                    _ => ledger.secondary,
                };
                lines.push(Line::from(vec![
                    Span::styled(
                        format!(" {} ", tools::diff_marker(op)),
                        Style::default().fg(color),
                    ),
                    Span::styled(said.clone(), text),
                ]));
            }
        }
        lines
    }

    fn footer(&self, ledger: Ledger) -> Vec<Line<'static>> {
        let secondary = Style::default().fg(ledger.secondary);
        let first = match (&self.draft, &self.status) {
            (Some(draft), _) => Line::from(vec![
                Span::styled(" Description: ", secondary),
                Span::styled(draft.clone(), Style::default().fg(ledger.foreground)),
            ]),
            (None, Some((said, failed))) => Line::styled(
                format!(" {said}"),
                Style::default().fg(if *failed {
                    ledger.failure
                } else {
                    ledger.foreground
                }),
            ),
            (None, None) => Line::from(""),
        };
        let keys = if self.draft.is_some() {
            " Enter saves a new version, Esc closes."
        } else {
            " Space turns on or off, e edits, v picks a version, b rolls back to it, r reads again, Esc closes."
        };
        vec![first, Line::styled(keys, secondary)]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn panel() -> ToolsPanel {
        let mut panel = ToolsPanel::open("http://127.0.0.1:9".to_string(), None);
        let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../WhelkKit/Tests/WhelkKitTests/Fixtures/wire/tools.json");
        let value = serde_json::from_str(&std::fs::read_to_string(fixture).unwrap()).unwrap();
        panel.review = tools::review_from(&value).unwrap();
        panel
    }

    #[test]
    fn the_detail_shows_the_versions_newest_first_with_their_diff() {
        let mut panel = panel();
        panel.key(KeyCode::Down);
        let lines: Vec<String> = panel
            .detail_lines(crate::theme::DARK)
            .iter()
            .map(|line| line.spans.iter().map(|s| s.content.to_string()).collect())
            .collect();
        let edited = lines
            .iter()
            .position(|l| l.contains("Version 2, edited"))
            .unwrap();
        let origin = lines
            .iter()
            .position(|l| l.contains("Version 1, from the source"))
            .unwrap();
        assert!(edited < origin, "{lines:?}");
        assert!(lines.iter().any(|l| l.contains(" + Read one task.")));
        assert!(lines
            .iter()
            .any(|l| l.contains(" - read as the server says it")));
    }

    #[test]
    fn an_edit_starts_from_the_current_description() {
        let mut panel = panel();
        panel.key(KeyCode::Down);
        panel.key(KeyCode::Char('e'));
        assert_eq!(panel.draft.as_deref(), Some("Read one task."));
        panel.key(KeyCode::Char('!'));
        assert_eq!(panel.draft.as_deref(), Some("Read one task.!"));
    }
}
