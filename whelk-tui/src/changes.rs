use crossterm::event::KeyCode;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph};
use ratatui::Frame;
use whelk_core::change_set::StageState;
use whelk_server_client::changes::{ChangesPane, Target};

use crate::theme::Ledger;

enum Input {
    Commit(String),
    Branch(String),
    Worktree(String),
}

impl Input {
    fn buffer(&mut self) -> &mut String {
        match self {
            Input::Commit(text) | Input::Branch(text) | Input::Worktree(text) => text,
        }
    }

    fn label(&self) -> &'static str {
        match self {
            Input::Commit(_) => "Commit message",
            Input::Branch(_) => "New branch",
            Input::Worktree(_) => "New worktree",
        }
    }
}

pub(crate) struct ChangesPanel {
    pane: ChangesPane,
    scroll: u16,
    input: Option<Input>,
    browse: Option<usize>,
    hunk: usize,
}

impl ChangesPanel {
    pub(crate) fn open(target: Target) -> Self {
        ChangesPanel {
            pane: ChangesPane::open(target),
            scroll: 0,
            input: None,
            browse: None,
            hunk: 0,
        }
    }

    pub(crate) fn drain(&mut self) -> bool {
        self.pane.drain()
    }

    pub(crate) fn key(&mut self, code: KeyCode) {
        if let Some(input) = self.input.as_mut() {
            match code {
                KeyCode::Char(typed) => input.buffer().push(typed),
                KeyCode::Backspace => {
                    input.buffer().pop();
                }
                KeyCode::Enter if !input.buffer().trim().is_empty() => match self.input.take() {
                    Some(Input::Commit(text)) => self.pane.commit(&text),
                    Some(Input::Branch(name)) => self.pane.create_ref(&name, false),
                    Some(Input::Worktree(name)) => self.pane.create_ref(&name, true),
                    None => {}
                },
                _ => {}
            }
            return;
        }
        if let Some(cursor) = self.browse {
            let shown = self.pane.shown_refs();
            match code {
                KeyCode::Char(typed) => {
                    self.pane.ref_search.push(typed);
                    self.browse = Some(0);
                }
                KeyCode::Backspace => {
                    self.pane.ref_search.pop();
                    self.browse = Some(0);
                }
                KeyCode::Up => self.browse = Some(cursor.saturating_sub(1)),
                KeyCode::Down => {
                    self.browse = Some((cursor + 1).min(shown.len().saturating_sub(1)))
                }
                KeyCode::Enter => {
                    if let Some(git_ref) = shown.get(cursor) {
                        if git_ref.kind == "branch" && !git_ref.current {
                            self.pane.switch_ref(&git_ref.name);
                        }
                    }
                    self.browse = None;
                    self.pane.ref_search.clear();
                }
                _ => {}
            }
            return;
        }
        let selected = self.pane.selected.unwrap_or(0);
        let last = self.pane.rows.len().saturating_sub(1);
        let hunks = self.pane.hunks().len();
        match code {
            KeyCode::Up => {
                self.hunk = 0;
                self.pane.select(selected.saturating_sub(1));
            }
            KeyCode::Down if self.pane.selected.is_none() => self.pane.select(0),
            KeyCode::Down => {
                self.hunk = 0;
                self.pane.select((selected + 1).min(last));
            }
            KeyCode::PageUp => self.scroll = self.scroll.saturating_sub(10),
            KeyCode::PageDown => self.scroll = self.scroll.saturating_add(10),
            KeyCode::Tab if hunks > 0 => self.hunk = (self.hunk + 1) % hunks,
            KeyCode::Char('a') if self.hunk < hunks => self.pane.accept_hunk(self.hunk as u32),
            KeyCode::Char('r') if self.hunk < hunks => self.pane.reject_hunk(self.hunk as u32),
            KeyCode::Char(' ') => self.pane.toggle(selected),
            KeyCode::Char('c') => self.input = Some(Input::Commit(String::new())),
            KeyCode::Char('b') => {
                self.pane.ref_search.clear();
                self.browse = Some(0);
            }
            KeyCode::Char('n') => self.input = Some(Input::Branch(String::new())),
            KeyCode::Char('w') => self.input = Some(Input::Worktree(String::new())),
            KeyCode::Char('p') => self.pane.open_pr(),
            KeyCode::Char('u') => self.pane.update(),
            _ => {}
        }
    }

    pub(crate) fn draw(&self, frame: &mut Frame, area: Rect, ledger: Ledger) {
        let branch = match &self.pane.set {
            Some(Ok(set)) => set.branch.clone().unwrap_or_default(),
            _ => String::new(),
        };
        let hairline = Style::default().fg(ledger.hairline);
        let title = Span::styled(
            format!(" Changes {branch} "),
            Style::default().fg(ledger.secondary),
        );
        let block = Block::default()
            .borders(Borders::ALL)
            .border_style(hairline)
            .title(title);
        let inner = block.inner(area);
        frame.render_widget(block, area);
        let rows = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Min(3), Constraint::Length(2)])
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
        frame.render_widget(Paragraph::new(self.tree_lines(ledger)), panes[0]);
        let edge = Block::default()
            .borders(Borders::LEFT | Borders::TOP)
            .border_style(hairline);
        let body = if self.browse.is_some() {
            self.refs_lines(ledger)
        } else {
            self.diff_lines(ledger)
        };
        let diff = Paragraph::new(body).scroll((self.scroll, 0)).block(edge);
        frame.render_widget(diff, panes[1]);
        frame.render_widget(Paragraph::new(self.footer(ledger)), rows[1]);
    }

    fn tree_lines(&self, ledger: Ledger) -> Vec<Line<'static>> {
        let secondary = Style::default().fg(ledger.secondary);
        if let Some(said) = self.pane.empty_sentence() {
            return vec![Line::styled(format!(" {said}"), secondary)];
        }
        let lines = self.pane.rows.iter().enumerate().map(|(index, row)| {
            let mark = match row.stage {
                StageState::Staged => "[x]",
                StageState::Partial => "[-]",
                StageState::Unstaged => "[ ]",
            };
            let chosen = self.pane.selected == Some(index);
            let slash = if row.folder { "/" } else { "" };
            let text = Style::default().fg(ledger.foreground);
            Line::from(vec![
                Span::styled(
                    if chosen { "\u{258c}" } else { " " },
                    Style::default().fg(ledger.accent),
                ),
                Span::styled(
                    format!("{}{mark} ", "  ".repeat(row.depth as usize)),
                    secondary,
                ),
                Span::styled(
                    format!("{}{slash}", row.name),
                    if chosen {
                        text.add_modifier(Modifier::BOLD)
                    } else {
                        text
                    },
                ),
                Span::styled(format!(" {}", row.status), secondary),
            ])
        });
        lines.collect()
    }

    fn refs_lines(&self, ledger: Ledger) -> Vec<Line<'static>> {
        let secondary = Style::default().fg(ledger.secondary);
        let cursor = self.browse.unwrap_or(0);
        let mut lines = vec![Line::from(vec![
            Span::styled(" Find: ", secondary),
            Span::styled(
                self.pane.ref_search.clone(),
                Style::default().fg(ledger.foreground),
            ),
        ])];
        let shown = self.pane.shown_refs();
        if shown.is_empty() {
            lines.push(Line::styled(" No branch matches.", secondary));
        }
        for (index, git_ref) in shown.iter().enumerate() {
            let here = index == cursor;
            let mark = if git_ref.current {
                "*"
            } else if here {
                "\u{258c}"
            } else {
                " "
            };
            let text = Style::default().fg(ledger.foreground);
            lines.push(Line::from(vec![
                Span::styled(format!(" {mark} "), Style::default().fg(ledger.accent)),
                Span::styled(
                    git_ref.name.clone(),
                    if here {
                        text.add_modifier(Modifier::BOLD)
                    } else {
                        text
                    },
                ),
                Span::styled(format!("  {}", git_ref.kind), secondary),
            ]));
        }
        lines
    }

    fn diff_lines(&self, ledger: Ledger) -> Vec<Line<'static>> {
        let secondary = Style::default().fg(ledger.secondary);
        match &self.pane.diff {
            None => Vec::new(),
            Some(Err(sentence)) => vec![Line::styled(format!(" {sentence}"), secondary)],
            Some(Ok(patch)) => {
                let hunks = self.pane.hunks();
                if hunks.is_empty() {
                    return crate::ui::transcript::diff_lines(patch, &ledger, usize::MAX);
                }
                let mut lines = Vec::new();
                for hunk in &hunks {
                    let current = hunk.index as usize == self.hunk;
                    let mark = if current { "\u{258c}" } else { " " };
                    lines.push(Line::styled(
                        format!(" {mark} hunk {} (a accept, r reject)", hunk.index + 1),
                        Style::default().fg(if current {
                            ledger.accent
                        } else {
                            ledger.secondary
                        }),
                    ));
                    let start = hunk.patch.find(&hunk.header).unwrap_or(0);
                    lines.extend(crate::ui::transcript::diff_lines(
                        &hunk.patch[start..],
                        &ledger,
                        usize::MAX,
                    ));
                }
                lines
            }
        }
    }

    fn footer(&self, ledger: Ledger) -> Vec<Line<'static>> {
        let secondary = Style::default().fg(ledger.secondary);
        let first = match (&self.input, &self.pane.status) {
            (Some(input), _) => Line::from(vec![
                Span::styled(format!(" {}: ", input.label()), secondary),
                Span::styled(
                    match input {
                        Input::Commit(text) | Input::Branch(text) | Input::Worktree(text) => {
                            text.clone()
                        }
                    },
                    Style::default().fg(ledger.foreground),
                ),
            ]),
            (None, Some((said, failed))) => {
                let color = if *failed {
                    ledger.failure
                } else {
                    ledger.foreground
                };
                Line::styled(format!(" {said}"), Style::default().fg(color))
            }
            (None, None) => Line::from(""),
        };
        let keys = if self.input.is_some() {
            " Enter confirms, Esc closes.".to_string()
        } else if self.browse.is_some() {
            " Type to find, Up and Down move, Enter switches, Esc closes.".to_string()
        } else if self.pane.hunks().is_empty() {
            " Space stages, b branches, n new branch, w new worktree, c commits, p opens a pull request, u updates from the upstream, Esc closes.".to_string()
        } else {
            " Space stages, Tab moves a hunk, a accepts, r rejects, b branches, n new branch, w new worktree, c commits, p PR, u updates, Esc closes.".to_string()
        };
        vec![first, Line::styled(keys, secondary)]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};
    use whelk_server_client::fake::{Answer, FakeHub};

    #[test]
    fn the_panel_updates_from_the_upstream_through_the_server() {
        let hub = FakeHub::start(|seen| match (seen.method.as_str(), seen.route()) {
            ("POST", "/session/s1/changes/update") => Answer::ok(serde_json::json!({
                "updated": false,
                "said": "Already current with origin/main."
            })),
            ("GET", "/session/s1/changes") => {
                Answer::ok(serde_json::json!({ "branch": "feature/x", "files": [] }))
            }
            ("GET", "/session/s1/changes/refs") => Answer::ok(serde_json::json!({ "refs": [] })),
            _ => Answer::Json(404, serde_json::json!({ "error": "no such route" })),
        });
        let mut panel = ChangesPanel::open(Target {
            base: hub.base_url().to_string(),
            token: Some("t".to_string()),
            member: None,
            session: "s1".to_string(),
        });
        panel.key(KeyCode::Char('u'));
        let seen = hub.wait_for(Duration::from_secs(5), |s| {
            s.route() == "/session/s1/changes/update"
        });
        assert!(seen.is_some(), "the update reached the server");
        let shows_sentence = |p: &ChangesPanel| {
            p.pane
                .status
                .as_ref()
                .is_some_and(|(said, _)| said.contains("Already current"))
        };
        let deadline = Instant::now() + Duration::from_secs(5);
        while !shows_sentence(&panel) && Instant::now() < deadline {
            panel.drain();
            std::thread::sleep(Duration::from_millis(10));
        }
        let (said, failed) = panel.pane.status.clone().expect("a sentence");
        assert!(
            said.contains("Already current"),
            "shows the server sentence"
        );
        assert!(!failed);
    }
}
