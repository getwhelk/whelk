use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};

use crossterm::event::KeyCode;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph, Wrap};
use ratatui::Frame;
use whelk_server_client::health::{
    self, Health, ModelManager, PullState, UpdateStatus, RESTART_NOTE,
};

use crate::theme::Ledger;

const POLL: Duration = Duration::from_secs(2);
const BAR_WIDTH: usize = 20;

enum Reply {
    Health(Health),
    Served(Vec<String>),
    Manager(Option<ModelManager>),
    Update(Option<UpdateStatus>),
    Changed(Result<String, String>),
}

enum Input {
    Pull(String),
    Budget(String),
}

impl Input {
    fn buffer(&mut self) -> &mut String {
        match self {
            Input::Pull(text) | Input::Budget(text) => text,
        }
    }

    fn label(&self) -> &'static str {
        match self {
            Input::Pull(_) => "Pull model (owner/name or owner/name:quant)",
            Input::Budget(_) => "Disk budget in GB (empty for none)",
        }
    }
}

pub(crate) struct HealthPanel {
    base: String,
    token: Option<String>,
    health: Option<Health>,
    served: Vec<String>,
    manager: Option<ModelManager>,
    update: Option<UpdateStatus>,
    selected: usize,
    input: Option<Input>,
    confirming_delete: Option<String>,
    status: Option<(String, bool)>,
    polled_at: Instant,
    polling: bool,
    loaded: bool,
    sender: Sender<Reply>,
    replies: Receiver<Reply>,
}

impl HealthPanel {
    pub(crate) fn open(base: String, token: Option<String>) -> Self {
        let (sender, replies) = channel();
        let mut panel = HealthPanel {
            base,
            token,
            health: None,
            served: Vec::new(),
            manager: None,
            update: None,
            selected: 0,
            input: None,
            confirming_delete: None,
            status: Some(("Checking the server.".to_string(), false)),
            polled_at: Instant::now(),
            polling: false,
            loaded: false,
            sender,
            replies,
        };
        panel.load();
        panel
    }

    fn load(&mut self) {
        let (base, token, sender) = (self.base.clone(), self.token.clone(), self.sender.clone());
        std::thread::spawn(move || {
            let token = token.as_deref();
            let _ = sender.send(Reply::Health(health::check(&base, token)));
            let served = whelk_server_client::served_models_probe(&base, token)
                .map(|models| models.into_iter().map(|m| m.id).collect())
                .unwrap_or_default();
            let _ = sender.send(Reply::Served(served));
            let _ = sender.send(Reply::Update(health::operator_update(&base, token)));
            let _ = sender.send(Reply::Manager(health::operator_models(&base, token)));
        });
    }

    fn reload_manager(&mut self) {
        self.polling = true;
        self.polled_at = Instant::now();
        let (base, token, sender) = (self.base.clone(), self.token.clone(), self.sender.clone());
        std::thread::spawn(move || {
            let _ = sender.send(Reply::Manager(health::operator_models(
                &base,
                token.as_deref(),
            )));
        });
    }

    fn send(
        &mut self,
        status: &str,
        work: impl FnOnce(&str, Option<&str>) -> Result<String, String> + Send + 'static,
    ) {
        let (base, token, sender) = (self.base.clone(), self.token.clone(), self.sender.clone());
        self.status = Some((status.to_string(), false));
        std::thread::spawn(move || {
            let _ = sender.send(Reply::Changed(work(&base, token.as_deref())));
        });
    }

    pub(crate) fn is_operator(&self) -> bool {
        self.manager.is_some()
    }

    fn pulling(&self) -> bool {
        self.manager
            .as_ref()
            .is_some_and(|m| m.pulls.iter().any(|p| p.state == PullState::Running))
    }

    pub(crate) fn drain(&mut self) -> bool {
        let mut changed = false;
        while let Ok(reply) = self.replies.try_recv() {
            changed = true;
            match reply {
                Reply::Health(found) => {
                    self.status = None;
                    self.health = Some(found);
                }
                Reply::Served(models) => self.served = models,
                Reply::Manager(manager) => {
                    self.polling = false;
                    self.loaded = true;
                    if let Some(manager) = &manager {
                        self.selected = self.selected.min(manager.models.len().saturating_sub(1));
                    }
                    self.manager = manager;
                }
                Reply::Update(update) => self.update = update,
                Reply::Changed(Ok(said)) => {
                    self.status = Some((said, false));
                    self.reload_manager();
                }
                Reply::Changed(Err(said)) => self.status = Some((said, true)),
            }
        }
        if self.pulling() && !self.polling && self.polled_at.elapsed() >= POLL {
            self.reload_manager();
        }
        changed
    }

    pub(crate) fn key(&mut self, code: KeyCode) {
        if let Some(input) = self.input.as_mut() {
            match code {
                KeyCode::Char(typed) => input.buffer().push(typed),
                KeyCode::Backspace => {
                    input.buffer().pop();
                }
                KeyCode::Enter => self.submit(),
                _ => {}
            }
            return;
        }
        if !matches!(code, KeyCode::Char('d')) {
            self.confirming_delete = None;
        }
        let last = self
            .manager
            .as_ref()
            .map_or(0, |m| m.models.len().saturating_sub(1));
        match code {
            KeyCode::Up => self.selected = self.selected.saturating_sub(1),
            KeyCode::Down => self.selected = (self.selected + 1).min(last),
            KeyCode::Char('r') => {
                self.status = Some(("Checking the server.".to_string(), false));
                self.load();
            }
            KeyCode::Char('p') if self.is_operator() => {
                self.input = Some(Input::Pull(String::new()))
            }
            KeyCode::Char('b') if self.is_operator() => {
                self.input = Some(Input::Budget(String::new()))
            }
            KeyCode::Char('s') if self.is_operator() => self.switch_selected(),
            KeyCode::Char('d') if self.is_operator() => self.delete_selected(),
            _ => {}
        }
    }

    fn selected_repo(&self) -> Option<String> {
        self.manager
            .as_ref()
            .and_then(|m| m.models.get(self.selected))
            .map(|model| model.repo.clone())
    }

    fn switch_selected(&mut self) {
        let Some(repo) = self.selected_repo() else {
            return;
        };
        let said = format!("{repo} is the model to serve. {RESTART_NOTE}");
        self.send("Writing the setting.", move |base, token| {
            health::switch_model(base, token, &repo)
                .map(|()| said)
                .map_err(|end| whelk_server_client::sentence_for_end(&end))
        });
    }

    fn delete_selected(&mut self) {
        let Some(repo) = self.selected_repo() else {
            return;
        };
        if self.confirming_delete.as_deref() != Some(repo.as_str()) {
            self.confirming_delete = Some(repo);
            return;
        }
        self.confirming_delete = None;
        self.send("Removing the model.", move |base, token| {
            health::delete_model(base, token, &repo)
                .map(|_| format!("{repo} is removed."))
                .map_err(|end| whelk_server_client::sentence_for_end(&end))
        });
    }

    fn submit(&mut self) {
        let Some(input) = self.input.take() else {
            return;
        };
        match input {
            Input::Pull(text) => {
                let (repo, quant) = match text.trim().split_once(':') {
                    Some((repo, quant)) => (repo.to_string(), Some(quant.to_string())),
                    None => (text.trim().to_string(), None),
                };
                if repo.is_empty() {
                    return;
                }
                self.send("Starting the pull.", move |base, token| {
                    health::pull_model(base, token, &repo, quant.as_deref())
                        .map(|()| format!("The pull of {repo} started."))
                        .map_err(|end| whelk_server_client::sentence_for_end(&end))
                });
            }
            Input::Budget(text) => {
                let empty = text.trim().is_empty();
                self.send("Writing the setting.", move |base, token| {
                    health::set_disk_budget(base, token, &text)
                        .map(|()| {
                            if empty {
                                format!("The disk budget is off. {RESTART_NOTE}")
                            } else {
                                format!("The disk budget is {} GB. {RESTART_NOTE}", text.trim())
                            }
                        })
                        .map_err(|end| whelk_server_client::sentence_for_end(&end))
                });
            }
        }
    }

    pub(crate) fn draw(&self, frame: &mut Frame, area: Rect, ledger: Ledger) {
        let block = Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(ledger.hairline))
            .title(Span::styled(
                " Server health ",
                Style::default().fg(ledger.secondary),
            ));
        let inner = block.inner(area);
        frame.render_widget(block, area);
        frame.render_widget(
            Paragraph::new(self.lines(ledger)).wrap(Wrap { trim: false }),
            inner,
        );
    }

    pub(crate) fn lines(&self, ledger: Ledger) -> Vec<Line<'static>> {
        let secondary = Style::default().fg(ledger.secondary);
        let text = Style::default().fg(ledger.foreground);
        let mut lines = Vec::new();
        match &self.health {
            None => lines.push(Line::styled(" Checking the server.".to_string(), text)),
            Some(Health::Down { sentence, .. }) => {
                lines.push(Line::styled(
                    " Server: not reachable.".to_string(),
                    Style::default().fg(ledger.failure),
                ));
                lines.push(Line::styled(format!(" {sentence}"), text));
            }
            Some(Health::Up(found)) => {
                for line in health::health_lines(found) {
                    lines.push(Line::styled(format!(" {line}"), text));
                }
            }
        }
        if let Some(update) = &self.update {
            for line in update.lines() {
                lines.push(Line::styled(format!(" {line}"), text));
            }
        }
        lines.push(Line::from(""));
        lines.push(Line::styled(" MODELS".to_string(), secondary));
        match &self.manager {
            Some(manager) => self.operator_lines(manager, ledger, &mut lines),
            None => self.member_lines(ledger, &mut lines),
        }
        lines.push(Line::from(""));
        lines.extend(self.footer(ledger));
        lines
    }

    fn member_lines(&self, ledger: Ledger, lines: &mut Vec<Line<'static>>) {
        let secondary = Style::default().fg(ledger.secondary);
        let text = Style::default().fg(ledger.foreground);
        if self.served.is_empty() {
            lines.push(Line::styled(" No model is listed.".to_string(), text));
        }
        for id in &self.served {
            lines.push(Line::styled(format!("   {id}"), text));
        }
        if self.health.is_some() {
            lines.push(Line::styled(
                " The operator manages the models. This device holds no operator token."
                    .to_string(),
                secondary,
            ));
        }
    }

    fn operator_lines(
        &self,
        manager: &ModelManager,
        ledger: Ledger,
        lines: &mut Vec<Line<'static>>,
    ) {
        let secondary = Style::default().fg(ledger.secondary);
        let text = Style::default().fg(ledger.foreground);
        if manager.models.is_empty() {
            lines.push(Line::styled(" No model is pulled yet.".to_string(), text));
        }
        for (index, model) in manager.models.iter().enumerate() {
            let chosen = index == self.selected;
            let active = manager.active.as_deref() == Some(model.repo.as_str());
            let mut spans = vec![
                Span::styled(
                    if chosen { "\u{258c}" } else { " " },
                    Style::default().fg(ledger.accent),
                ),
                Span::styled(
                    model.repo.clone(),
                    if chosen {
                        text.add_modifier(Modifier::BOLD)
                    } else {
                        text
                    },
                ),
                Span::styled(
                    format!("  {}  {}", model.commit, health::format_bytes(model.bytes)),
                    secondary,
                ),
            ];
            if model.verified {
                spans.push(Span::styled(
                    "  SHA-256 checked",
                    Style::default().fg(ledger.success),
                ));
            }
            if active {
                spans.push(Span::styled("  active", Style::default().fg(ledger.accent)));
            }
            lines.push(Line::from(spans));
        }
        for pull in &manager.pulls {
            let bar = pull_bar(pull.percent());
            let style = match pull.state {
                PullState::Failed => Style::default().fg(ledger.failure),
                _ => text,
            };
            lines.push(Line::styled(format!(" {bar} {}", pull.line()), style));
        }
        let budget = self
            .health
            .as_ref()
            .and_then(|h| match h {
                Health::Up(found) => found.disk.as_ref(),
                Health::Down { .. } => None,
            })
            .and_then(|disk| disk.budget_bytes);
        lines.push(Line::styled(
            match budget {
                Some(bytes) => format!(" Disk budget: {}.", health::format_bytes(bytes)),
                None => " Disk budget: none.".to_string(),
            },
            secondary,
        ));
    }

    fn footer(&self, ledger: Ledger) -> Vec<Line<'static>> {
        let secondary = Style::default().fg(ledger.secondary);
        let first = match (&self.input, &self.confirming_delete, &self.status) {
            (Some(input), _, _) => {
                let mut input_text = match input {
                    Input::Pull(t) | Input::Budget(t) => t.clone(),
                };
                input_text.push('\u{258f}');
                Line::from(vec![
                    Span::styled(format!(" {}: ", input.label()), secondary),
                    Span::styled(input_text, Style::default().fg(ledger.foreground)),
                ])
            }
            (None, Some(repo), _) => Line::styled(
                format!(" Press d again to remove {repo}."),
                Style::default().fg(ledger.failure),
            ),
            (None, None, Some((said, failed))) => Line::styled(
                format!(" {said}"),
                Style::default().fg(if *failed {
                    ledger.failure
                } else {
                    ledger.foreground
                }),
            ),
            (None, None, None) => Line::from(""),
        };
        let keys = if self.input.is_some() {
            " Enter sends, Esc closes."
        } else if self.is_operator() {
            " p pulls, s serves the model, d removes, b sets the disk budget, r checks again, Esc closes."
        } else {
            " r checks again, Esc closes."
        };
        vec![first, Line::styled(keys, secondary)]
    }
}

fn pull_bar(percent: u8) -> String {
    let filled = BAR_WIDTH * usize::from(percent.min(100)) / 100;
    format!(
        "[{}{}]",
        "\u{2588}".repeat(filled),
        "\u{2591}".repeat(BAR_WIDTH - filled)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use whelk_server_client::fake::{FakeHub, OPERATOR_TOKEN};

    fn settled(base: &str, token: &str) -> HealthPanel {
        let mut panel = HealthPanel::open(base.to_string(), Some(token.to_string()));
        let deadline = Instant::now() + Duration::from_secs(5);
        while !panel.loaded && Instant::now() < deadline {
            panel.drain();
            std::thread::sleep(Duration::from_millis(10));
        }
        panel
    }

    fn text(panel: &HealthPanel) -> String {
        panel
            .lines(crate::theme::DARK)
            .iter()
            .map(|line| {
                line.spans
                    .iter()
                    .map(|s| s.content.to_string())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn a_down_server_shows_a_custody_sentence_and_no_transport_detail() {
        let closed = std::net::TcpListener::bind("127.0.0.1:0").expect("a port");
        let base = format!("http://{}", closed.local_addr().expect("address"));
        drop(closed);
        let mut panel = HealthPanel::open(base, Some("member".to_string()));
        let deadline = Instant::now() + Duration::from_secs(5);
        while panel.health.is_none() && Instant::now() < deadline {
            panel.drain();
            std::thread::sleep(Duration::from_millis(10));
        }
        let shown = text(&panel);
        assert!(shown.contains("not reachable"), "{shown}");
        assert!(shown.contains("FileVault"), "{shown}");
        assert!(!shown.contains("os error"), "{shown}");
    }

    #[test]
    fn the_model_list_and_pull_progress_render_for_the_operator() {
        let hub = FakeHub::whelk_server(&["acme/coder-7b"], Vec::new());
        let panel = settled(hub.base_url(), OPERATOR_TOKEN);
        let shown = text(&panel);
        assert!(shown.contains("Model: acme/coder-7b is ready."), "{shown}");
        assert!(shown.contains("acme/coder-7b"), "{shown}");
        assert!(shown.contains("SHA-256 checked"), "{shown}");
        assert!(shown.contains("active"), "{shown}");
        assert!(
            shown.contains("acme/big-70b: 2.0 GB of 8.0 GB (25%)."),
            "{shown}"
        );
        assert!(shown.contains("p pulls"), "{shown}");
    }

    #[test]
    fn the_update_nudge_shows_for_the_operator_and_hides_for_a_member() {
        let hub = FakeHub::whelk_server(&["acme/coder-7b"], Vec::new());
        let shown = text(&settled(hub.base_url(), OPERATOR_TOKEN));
        assert!(
            shown.contains("An update is available: 2026.11.0."),
            "{shown}"
        );
        assert!(shown.contains("Automatic updates: off."), "{shown}");
        let shown = text(&settled(hub.base_url(), "member"));
        assert!(!shown.contains("update is available"), "{shown}");
        assert!(!shown.contains("Automatic updates"), "{shown}");
    }

    #[test]
    fn a_member_device_sees_the_list_and_no_management_controls() {
        let hub = FakeHub::whelk_server(&["acme/coder-7b"], Vec::new());
        let mut panel = settled(hub.base_url(), "member");
        let shown = text(&panel);
        assert!(shown.contains("acme/coder-7b"), "{shown}");
        assert!(!shown.contains("p pulls"), "{shown}");
        assert!(!shown.contains("SHA-256"), "{shown}");
        panel.key(KeyCode::Char('p'));
        assert!(panel.input.is_none());
        panel.key(KeyCode::Char('d'));
        assert!(panel.confirming_delete.is_none());
    }

    #[test]
    fn a_delete_needs_a_second_press() {
        let hub = FakeHub::whelk_server(&[], Vec::new());
        let mut panel = settled(hub.base_url(), OPERATOR_TOKEN);
        panel.key(KeyCode::Char('d'));
        assert_eq!(panel.confirming_delete.as_deref(), Some("acme/coder-7b"));
        assert!(!hub.seen().iter().any(|s| s.method == "DELETE"));
    }
}
