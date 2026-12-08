use std::collections::BTreeMap;
use std::sync::mpsc::{channel, Receiver, Sender};

use crossterm::event::KeyCode;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph, Wrap};
use ratatui::Frame;
use whelk_server_client::connector_setup::{
    self, BrainEpisode, BroughtPlugin, BrowserReport, CatalogPlugin, ConnectorList, ConnectorSetup,
    McpServer, MemoryEntry,
};
use whelk_server_client::HubStreamEnd;

use crate::theme::Ledger;

pub(crate) const READ_ONLY_NOTE: &str = "The operator sets connectors on the server.";
const NODE_NOTE: &str =
    "This connector needs Node on the server. Install Node there, then press r.";
const RESTART_NOTE: &str = "A change to the MCP servers applies after the server restarts.";

fn said(end: &whelk_server_client::HubStreamEnd) -> String {
    whelk_server_client::sentence_for_end(end)
}

pub(crate) fn changed_settings(
    connector: &ConnectorSetup,
    edits: &BTreeMap<String, String>,
) -> BTreeMap<String, String> {
    connector
        .fields
        .iter()
        .filter_map(|field| {
            let typed = edits.get(&field.setting)?;
            let changed = if field.secret {
                !typed.is_empty()
            } else {
                typed != &field.value
            };
            changed.then(|| (field.setting.clone(), typed.clone()))
        })
        .collect()
}

pub(crate) fn check_fields(
    connector: &ConnectorSetup,
    edits: &BTreeMap<String, String>,
) -> BTreeMap<String, String> {
    connector
        .fields
        .iter()
        .filter_map(|field| {
            let value = match edits.get(&field.setting) {
                Some(typed) => typed.clone(),
                None if field.secret => return None,
                None => field.value.clone(),
            };
            (!value.is_empty()).then(|| (field.setting.clone(), value))
        })
        .collect()
}

fn next_choice(choices: &[String], current: &str) -> String {
    match choices.iter().position(|choice| choice == current) {
        Some(index) => choices[(index + 1) % choices.len()].clone(),
        None => choices.first().cloned().unwrap_or_default(),
    }
}

fn frame_panel(
    frame: &mut Frame,
    area: Rect,
    ledger: Ledger,
    title: &str,
    list: Vec<Line<'static>>,
    detail: Vec<Line<'static>>,
    footer: Vec<Line<'static>>,
) {
    let hairline = Style::default().fg(ledger.hairline);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(hairline)
        .title(Span::styled(
            format!(" {title} "),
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
        .constraints([Constraint::Percentage(35), Constraint::Percentage(65)])
        .split(rows[0]);
    frame.render_widget(Paragraph::new(list).wrap(Wrap { trim: false }), panes[0]);
    let edge = Block::default()
        .borders(Borders::LEFT | Borders::TOP)
        .border_style(hairline);
    frame.render_widget(
        Paragraph::new(detail)
            .wrap(Wrap { trim: false })
            .block(edge),
        panes[1],
    );
    frame.render_widget(Paragraph::new(footer).wrap(Wrap { trim: false }), rows[1]);
}

fn status_line(status: &Option<(String, bool)>, ledger: Ledger) -> Line<'static> {
    match status {
        Some((said, failed)) => Line::styled(
            format!(" {said}"),
            Style::default().fg(if *failed {
                ledger.failure
            } else {
                ledger.foreground
            }),
        ),
        None => Line::from(""),
    }
}

fn marker(chosen: bool, ledger: Ledger) -> Span<'static> {
    Span::styled(
        if chosen { "\u{258c}" } else { " " },
        Style::default().fg(ledger.accent),
    )
}

enum SetupReply {
    Loaded(Result<Option<ConnectorList>, HubStreamEnd>),
    Catalog(Result<Vec<whelk_server_client::Connector>, HubStreamEnd>),
    Brought(Result<Vec<BroughtPlugin>, HubStreamEnd>),
    Saved(Result<String, String>),
    Detected(Option<BrowserReport>),
    Memory(Option<Vec<MemoryEntry>>),
    Forgot(Result<(u64, usize), String>),
    Brain(Option<Vec<BrainEpisode>>),
    ForgotBrain(Result<String, String>),
    Store(Result<Vec<CatalogPlugin>, HubStreamEnd>),
    Installed(Result<Vec<CatalogPlugin>, String>),
}

struct MemoryList {
    entries: Vec<MemoryEntry>,
    selected: usize,
}

struct BrainList {
    episodes: Vec<BrainEpisode>,
    selected: usize,
    confirming: bool,
}

struct StoreList {
    plugins: Vec<CatalogPlugin>,
    selected: usize,
    detail: bool,
}

enum Entry {
    Field(String),
    Github(String),
}

pub(crate) struct ConnectorSetupPanel {
    base: String,
    token: Option<String>,
    member: Option<String>,
    list: Option<ConnectorList>,
    catalog: Option<Vec<whelk_server_client::Connector>>,
    brought: Vec<BroughtPlugin>,
    loading: bool,
    selected: usize,
    field: usize,
    edits: BTreeMap<String, BTreeMap<String, String>>,
    entry: Option<Entry>,
    memory: Option<MemoryList>,
    brain: Option<BrainList>,
    store: Option<StoreList>,
    status: Option<(String, bool)>,
    sender: Sender<SetupReply>,
    replies: Receiver<SetupReply>,
}

impl ConnectorSetupPanel {
    pub(crate) fn open(base: String, token: Option<String>, member: Option<String>) -> Self {
        let (sender, replies) = channel();
        let panel = ConnectorSetupPanel {
            base,
            token,
            member,
            list: None,
            catalog: None,
            brought: Vec::new(),
            loading: true,
            selected: 0,
            field: 0,
            edits: BTreeMap::new(),
            entry: None,
            memory: None,
            brain: None,
            store: None,
            status: Some(("Reading the connectors.".to_string(), false)),
            sender,
            replies,
        };
        panel.load();
        panel
    }

    fn load(&self) {
        let (base, token, sender) = (self.base.clone(), self.token.clone(), self.sender.clone());
        std::thread::spawn(move || {
            let answer = connector_setup::operator_connectors(&base, token.as_deref());
            let _ = sender.send(SetupReply::Loaded(answer));
        });
        self.load_brought();
    }

    fn load_brought(&self) {
        let (base, token, sender) = (self.base.clone(), self.token.clone(), self.sender.clone());
        std::thread::spawn(move || {
            let plugins = connector_setup::brought_plugins(&base, token.as_deref());
            let _ = sender.send(SetupReply::Brought(plugins));
        });
    }

    fn load_store(&self) {
        let (base, token, sender) = (self.base.clone(), self.token.clone(), self.sender.clone());
        std::thread::spawn(move || {
            let plugins = connector_setup::plugin_catalog(&base, token.as_deref());
            let _ = sender.send(SetupReply::Store(plugins));
        });
    }

    fn install_selected(&mut self) {
        let Some(plugin) = self
            .store
            .as_ref()
            .and_then(|store| store.plugins.get(store.selected))
        else {
            return;
        };
        let id = plugin.id.clone();
        let install = !plugin.installed;
        let (base, token, sender) = (self.base.clone(), self.token.clone(), self.sender.clone());
        self.status = Some((
            if install { "Installing." } else { "Removing." }.to_string(),
            false,
        ));
        std::thread::spawn(move || {
            let result = if install {
                connector_setup::install_plugin(&base, token.as_deref(), &id)
            } else {
                connector_setup::uninstall_plugin(&base, token.as_deref(), &id)
            };
            let _ = sender.send(SetupReply::Installed(result.map_err(|end| said(&end))));
        });
    }

    fn load_catalog(&self) {
        let base = self.base.clone();
        let token = self.token.clone();
        let member = self.member.clone();
        let sender = self.sender.clone();
        std::thread::spawn(move || {
            let connectors =
                whelk_server_client::hub_catalog(&base, token.as_deref(), member.as_deref());
            let _ = sender.send(SetupReply::Catalog(connectors));
        });
    }

    fn load_memory(&self) {
        let (base, token, sender) = (self.base.clone(), self.token.clone(), self.sender.clone());
        std::thread::spawn(move || {
            let answer = connector_setup::memory_entries(&base, token.as_deref());
            let _ = sender.send(SetupReply::Memory(answer));
        });
    }

    fn forget_selected(&mut self) {
        let Some(id) = self
            .memory
            .as_ref()
            .and_then(|m| m.entries.get(m.selected))
            .map(|entry| entry.id)
        else {
            return;
        };
        let (base, token, sender) = (self.base.clone(), self.token.clone(), self.sender.clone());
        self.status = Some(("Forgetting.".to_string(), false));
        std::thread::spawn(move || {
            let reply = match connector_setup::forget_memory(&base, token.as_deref(), id) {
                Ok(removed) => Ok((id, removed.len().saturating_sub(1))),
                Err(end) => Err(said(&end)),
            };
            let _ = sender.send(SetupReply::Forgot(reply));
        });
    }

    fn load_brain(&self) {
        let (base, token, sender) = (self.base.clone(), self.token.clone(), self.sender.clone());
        std::thread::spawn(move || {
            let answer = connector_setup::brain_episodes(&base, token.as_deref());
            let _ = sender.send(SetupReply::Brain(answer));
        });
    }

    fn forget_brain_selected(&mut self) {
        let Some(uuid) = self
            .brain
            .as_ref()
            .and_then(|b| b.episodes.get(b.selected))
            .map(|episode| episode.uuid.clone())
        else {
            return;
        };
        let (base, token, sender) = (self.base.clone(), self.token.clone(), self.sender.clone());
        self.status = Some(("Forgetting.".to_string(), false));
        std::thread::spawn(move || {
            let reply = match connector_setup::forget_brain_episode(&base, token.as_deref(), &uuid)
            {
                Ok(message) => Ok(message),
                Err(end) => Err(said(&end)),
            };
            let _ = sender.send(SetupReply::ForgotBrain(reply));
        });
    }

    fn spawn<F>(&mut self, working: &str, work: F)
    where
        F: FnOnce(&str, Option<&str>) -> Result<String, String> + Send + 'static,
    {
        let (base, token, sender) = (self.base.clone(), self.token.clone(), self.sender.clone());
        self.status = Some((working.to_string(), false));
        std::thread::spawn(move || {
            let _ = sender.send(SetupReply::Saved(work(&base, token.as_deref())));
        });
    }

    pub(crate) fn drain(&mut self) -> bool {
        let mut changed = false;
        while let Ok(reply) = self.replies.try_recv() {
            changed = true;
            match reply {
                SetupReply::Loaded(list) => match list {
                    Ok(Some(list)) => {
                        self.status = None;
                        self.loading = false;
                        self.selected = self.selected.min(list.connectors.len().saturating_sub(1));
                        self.list = Some(list);
                    }
                    Ok(None) => {
                        self.status = None;
                        self.list = None;
                        self.load_catalog();
                    }
                    Err(end) => {
                        self.loading = false;
                        self.list = None;
                        self.status = Some((said(&end), true));
                    }
                },
                SetupReply::Catalog(connectors) => match connectors {
                    Ok(connectors) => {
                        self.loading = false;
                        self.catalog = Some(connectors);
                    }
                    Err(end) => {
                        self.loading = false;
                        self.status = Some((said(&end), true));
                    }
                },
                SetupReply::Brought(plugins) => match plugins {
                    Ok(plugins) => self.brought = plugins,
                    Err(end) => self.status = Some((said(&end), true)),
                },
                SetupReply::Store(plugins) => match plugins {
                    Ok(plugins) => {
                        let selected = self
                            .store
                            .as_ref()
                            .map_or(0, |store| store.selected)
                            .min(plugins.len().saturating_sub(1));
                        let detail = self.store.as_ref().is_some_and(|store| store.detail);
                        self.store = Some(StoreList {
                            plugins,
                            selected,
                            detail,
                        });
                        self.status = None;
                    }
                    Err(end) => self.status = Some((said(&end), true)),
                },
                SetupReply::Installed(Ok(plugins)) => {
                    let selected = self
                        .store
                        .as_ref()
                        .map_or(0, |store| store.selected)
                        .min(plugins.len().saturating_sub(1));
                    let detail = self.store.as_ref().is_some_and(|store| store.detail);
                    self.store = Some(StoreList {
                        plugins,
                        selected,
                        detail,
                    });
                    self.status = Some(("Done.".to_string(), false));
                }
                SetupReply::Installed(Err(why)) => self.status = Some((why, true)),
                SetupReply::Saved(Ok(line)) => {
                    self.status = Some((line, false));
                    self.edits.clear();
                    self.load();
                }
                SetupReply::Saved(Err(line)) => self.status = Some((line, true)),
                SetupReply::Detected(report) => self.apply_detect(report),
                SetupReply::Memory(entries) => match entries {
                    Some(entries) => {
                        let selected = self
                            .memory
                            .as_ref()
                            .map_or(0, |m| m.selected)
                            .min(entries.len().saturating_sub(1));
                        self.memory = Some(MemoryList { entries, selected });
                        self.status = None;
                    }
                    None => {
                        self.memory = None;
                        self.status = Some((READ_ONLY_NOTE.to_string(), false));
                    }
                },
                SetupReply::Forgot(Ok((id, derived))) => {
                    self.status = Some((
                        if derived == 0 {
                            format!("Forgot memory {id}.")
                        } else {
                            format!("Forgot memory {id} and {derived} derived.")
                        },
                        false,
                    ));
                    self.load_memory();
                }
                SetupReply::Forgot(Err(line)) => self.status = Some((line, true)),
                SetupReply::Brain(episodes) => match episodes {
                    Some(episodes) => {
                        let selected = self
                            .brain
                            .as_ref()
                            .map_or(0, |b| b.selected)
                            .min(episodes.len().saturating_sub(1));
                        self.brain = Some(BrainList {
                            episodes,
                            selected,
                            confirming: false,
                        });
                        self.status = None;
                    }
                    None => {
                        self.brain = None;
                        self.status = Some((READ_ONLY_NOTE.to_string(), false));
                    }
                },
                SetupReply::ForgotBrain(Ok(message)) => {
                    if let Some(brain) = &mut self.brain {
                        brain.confirming = false;
                    }
                    self.status = Some((
                        if message.is_empty() {
                            "Forgot the memory from the org brain.".to_string()
                        } else {
                            message
                        },
                        false,
                    ));
                    self.load_brain();
                }
                SetupReply::ForgotBrain(Err(line)) => {
                    if let Some(brain) = &mut self.brain {
                        brain.confirming = false;
                    }
                    self.status = Some((line, true));
                }
            }
        }
        changed
    }

    fn apply_detect(&mut self, report: Option<BrowserReport>) {
        let Some(report) = report else {
            self.status = Some(("The server did not answer the detect.".to_string(), true));
            return;
        };
        let setting = self
            .current()
            .and_then(|c| c.fields.iter().find(|f| !f.secret && f.choices.is_empty()))
            .map(|f| f.setting.clone());
        let id = self.current().map(|c| c.id.clone());
        if let (Some(id), Some(setting), Some(path)) = (id, setting, report.browser.clone()) {
            self.edits.entry(id).or_default().insert(setting, path);
        }
        let found = report.browser.as_deref().unwrap_or("no browser");
        self.status = Some((
            format!(
                "Found {found}. Node {}. safaridriver {}. Press s to save.",
                if report.node { "present" } else { "missing" },
                if report.safaridriver {
                    "present"
                } else {
                    "missing"
                },
            ),
            false,
        ));
    }

    fn current(&self) -> Option<&ConnectorSetup> {
        self.list.as_ref()?.connectors.get(self.selected)
    }

    fn shown_value(&self, connector: &ConnectorSetup, index: usize) -> String {
        let field = &connector.fields[index];
        let typed = self
            .edits
            .get(&connector.id)
            .and_then(|e| e.get(&field.setting));
        match (field.secret, typed) {
            (true, Some(typed)) if !typed.is_empty() => "(typed, not saved)".to_string(),
            (true, _) if field.set => "(set)".to_string(),
            (true, _) => "(not set)".to_string(),
            (false, Some(typed)) => typed.clone(),
            (false, None) => field.value.clone(),
        }
    }

    fn begin_entry(&mut self) {
        let Some(connector) = self.current() else {
            return;
        };
        let Some(field) = connector.fields.get(self.field) else {
            return;
        };
        let id = connector.id.clone();
        let setting = field.setting.clone();
        if !field.choices.is_empty() {
            let current = self
                .edits
                .get(&id)
                .and_then(|e| e.get(&setting))
                .cloned()
                .unwrap_or_else(|| field.value.clone());
            let next = next_choice(&field.choices, &current);
            self.edits.entry(id).or_default().insert(setting, next);
            return;
        }
        let start = if field.secret {
            String::new()
        } else {
            self.edits
                .get(&id)
                .and_then(|e| e.get(&setting))
                .cloned()
                .unwrap_or_else(|| field.value.clone())
        };
        self.entry = Some(Entry::Field(start));
    }

    fn finish_entry(&mut self) {
        let Some(entry) = self.entry.take() else {
            return;
        };
        match entry {
            Entry::Field(text) => {
                let target = self.current().and_then(|c| {
                    c.fields
                        .get(self.field)
                        .map(|f| (c.id.clone(), f.setting.clone()))
                });
                if let Some((id, setting)) = target {
                    self.edits.entry(id).or_default().insert(setting, text);
                }
            }
            Entry::Github(text) if !text.trim().is_empty() => {
                self.spawn("Connecting GitHub.", move |base, token| {
                    connector_setup::connect_github(base, token, text.trim())
                        .map(|_| "GitHub is connected.".to_string())
                        .map_err(|end| said(&end))
                });
            }
            Entry::Github(_) => {}
        }
    }

    fn save(&mut self) {
        let Some(connector) = self.current() else {
            return;
        };
        let changes = changed_settings(
            connector,
            self.edits.get(&connector.id).unwrap_or(&BTreeMap::new()),
        );
        if changes.is_empty() {
            self.status = Some(("Nothing changed.".to_string(), false));
            return;
        }
        self.spawn("Saving.", move |base, token| {
            connector_setup::save_settings(base, token, &changes)
                .map(|_| "Saved.".to_string())
                .map_err(|end| said(&end))
        });
    }

    fn check(&mut self) {
        let Some(connector) = self.current().filter(|c| c.checkable) else {
            return;
        };
        let id = connector.id.clone();
        let fields = check_fields(
            connector,
            self.edits.get(&connector.id).unwrap_or(&BTreeMap::new()),
        );
        self.spawn(
            "Checking.",
            move |base, token| match connector_setup::check_connector(base, token, &id, &fields) {
                Ok(result) if result.ok => Ok(format!("The check passed. {}", result.detail)),
                Ok(result) => Err(format!("The check failed. {}", result.detail)),
                Err(end) => Err(said(&end)),
            },
        );
    }

    fn detect(&mut self) {
        let (base, token, sender) = (self.base.clone(), self.token.clone(), self.sender.clone());
        self.status = Some(("Looking for a browser.".to_string(), false));
        std::thread::spawn(move || {
            let _ = sender.send(SetupReply::Detected(connector_setup::browser_detect(
                &base,
                token.as_deref(),
            )));
        });
    }

    pub(crate) fn esc(&mut self) -> bool {
        if let Some(store) = &mut self.store {
            if store.detail {
                store.detail = false;
                self.status = None;
                return true;
            }
            self.store = None;
            self.status = None;
            return true;
        }
        if let Some(brain) = &mut self.brain {
            if brain.confirming {
                brain.confirming = false;
                self.status = None;
                return true;
            }
            self.brain = None;
            self.status = None;
            return true;
        }
        if self.memory.is_some() {
            self.memory = None;
            self.status = None;
            return true;
        }
        false
    }

    pub(crate) fn key(&mut self, code: KeyCode) {
        if let Some(entry) = self.entry.as_mut() {
            let (Entry::Field(text) | Entry::Github(text)) = entry;
            match code {
                KeyCode::Char(typed) => text.push(typed),
                KeyCode::Backspace => {
                    text.pop();
                }
                KeyCode::Enter => self.finish_entry(),
                _ => {}
            }
            return;
        }
        if let Some(store) = &mut self.store {
            match code {
                KeyCode::Up => store.selected = store.selected.saturating_sub(1),
                KeyCode::Down if !store.plugins.is_empty() => {
                    store.selected = (store.selected + 1).min(store.plugins.len() - 1);
                }
                KeyCode::Enter => store.detail = !store.detail,
                KeyCode::Char('i') => self.install_selected(),
                KeyCode::Char('r') => {
                    self.status = Some(("Reading the plugin store.".to_string(), false));
                    self.load_store();
                }
                _ => {}
            }
            return;
        }
        if let Some(brain) = &mut self.brain {
            if brain.confirming {
                match code {
                    KeyCode::Char('y') => self.forget_brain_selected(),
                    KeyCode::Char('n') => {
                        brain.confirming = false;
                        self.status = None;
                    }
                    _ => {}
                }
                return;
            }
            match code {
                KeyCode::Up => brain.selected = brain.selected.saturating_sub(1),
                KeyCode::Down if !brain.episodes.is_empty() => {
                    brain.selected = (brain.selected + 1).min(brain.episodes.len() - 1);
                }
                KeyCode::Char('f') if !brain.episodes.is_empty() => {
                    brain.confirming = true;
                    self.status = Some((
                        "This removes the memory for everyone on this server. You cannot undo it. Press y to forget, n cancels.".to_string(),
                        false,
                    ));
                }
                KeyCode::Char('r') => {
                    self.status = Some(("Reading the org brain.".to_string(), false));
                    self.load_brain();
                }
                _ => {}
            }
            return;
        }
        if let Some(memory) = &mut self.memory {
            match code {
                KeyCode::Up => memory.selected = memory.selected.saturating_sub(1),
                KeyCode::Down if !memory.entries.is_empty() => {
                    memory.selected = (memory.selected + 1).min(memory.entries.len() - 1);
                }
                KeyCode::Char('f') => self.forget_selected(),
                KeyCode::Char('r') => {
                    self.status = Some(("Reading the memories.".to_string(), false));
                    self.load_memory();
                }
                _ => {}
            }
            return;
        }
        let Some(list) = &self.list else {
            if code == KeyCode::Char('r') {
                self.loading = true;
                self.catalog = None;
                self.load();
            }
            return;
        };
        let last = list.connectors.len().saturating_sub(1);
        let fields = self.current().map_or(0, |c| c.fields.len());
        let flow = self.current().map(|c| c.flow.clone()).unwrap_or_default();
        match code {
            KeyCode::Up => {
                self.selected = self.selected.saturating_sub(1);
                self.field = 0;
            }
            KeyCode::Down => {
                self.selected = (self.selected + 1).min(last);
                self.field = 0;
            }
            KeyCode::Tab if fields > 0 => self.field = (self.field + 1) % fields,
            KeyCode::Enter => self.begin_entry(),
            KeyCode::Char('s') => self.save(),
            KeyCode::Char('c') => self.check(),
            KeyCode::Char('g') if flow == "github_token" => {
                self.entry = Some(Entry::Github(String::new()));
            }
            KeyCode::Char('d') if flow == "browser" => self.detect(),
            KeyCode::Char('v')
                if self
                    .current()
                    .is_some_and(|c| c.id == "memory" && c.state == "ready") =>
            {
                self.status = Some(("Reading the memories.".to_string(), false));
                self.load_memory();
            }
            KeyCode::Char('b') => {
                self.status = Some(("Reading the org brain.".to_string(), false));
                self.load_brain();
            }
            KeyCode::Char('p') => {
                self.status = Some(("Reading the plugin store.".to_string(), false));
                self.load_store();
            }
            KeyCode::Char('r') => {
                self.status = Some(("Reading the connectors.".to_string(), false));
                self.load();
            }
            _ => {}
        }
    }

    pub(crate) fn draw(&self, frame: &mut Frame, area: Rect, ledger: Ledger) {
        if self.brain.is_some() {
            frame_panel(
                frame,
                area,
                ledger,
                "Org brain",
                self.brain_list_lines(ledger),
                self.brain_detail_lines(ledger),
                self.brain_footer(ledger),
            );
            return;
        }
        if self.memory.is_some() {
            frame_panel(
                frame,
                area,
                ledger,
                "Memory",
                self.memory_list_lines(ledger),
                self.memory_detail_lines(ledger),
                self.memory_footer(ledger),
            );
            return;
        }
        if self.store.is_some() {
            frame_panel(
                frame,
                area,
                ledger,
                "Plugin store",
                self.store_list_lines(ledger),
                self.store_detail_lines(ledger),
                self.store_footer(ledger),
            );
            return;
        }
        frame_panel(
            frame,
            area,
            ledger,
            "Connector setup",
            self.list_lines(ledger),
            self.detail_lines(ledger),
            self.footer(ledger),
        );
    }

    fn memory_list_lines(&self, ledger: Ledger) -> Vec<Line<'static>> {
        let text = Style::default().fg(ledger.foreground);
        let secondary = Style::default().fg(ledger.secondary);
        let Some(memory) = &self.memory else {
            return Vec::new();
        };
        if memory.entries.is_empty() {
            return vec![Line::styled(" No memories yet.".to_string(), secondary)];
        }
        memory
            .entries
            .iter()
            .enumerate()
            .map(|(index, entry)| {
                let chosen = index == memory.selected;
                Line::from(vec![
                    marker(chosen, ledger),
                    Span::styled(format!("#{} ", entry.id), secondary),
                    Span::styled(
                        entry.text.clone(),
                        if chosen {
                            text.add_modifier(Modifier::BOLD)
                        } else {
                            text
                        },
                    ),
                ])
            })
            .collect()
    }

    fn memory_detail_lines(&self, ledger: Ledger) -> Vec<Line<'static>> {
        let text = Style::default().fg(ledger.foreground);
        let secondary = Style::default().fg(ledger.secondary);
        let entry = self.memory.as_ref().and_then(|m| m.entries.get(m.selected));
        let Some(entry) = entry else {
            return vec![Line::styled(
                " The agent saves a memory when you ask it to remember something.".to_string(),
                secondary,
            )];
        };
        let mut lines = vec![Line::styled(format!(" {}", entry.text), text)];
        lines.push(Line::from(""));
        lines.push(Line::styled(format!(" id {}", entry.id), secondary));
        if let Some(parent) = entry.parent_id {
            lines.push(Line::styled(format!(" derived from #{parent}"), secondary));
        }
        if !entry.tags.is_empty() {
            lines.push(Line::styled(
                format!(" tags: {}", entry.tags.join(", ")),
                secondary,
            ));
        }
        lines
    }

    fn memory_footer(&self, ledger: Ledger) -> Vec<Line<'static>> {
        let secondary = Style::default().fg(ledger.secondary);
        vec![
            status_line(&self.status, ledger),
            Line::styled(
                " f forgets it and anything derived from it, r reads again, Esc goes back."
                    .to_string(),
                secondary,
            ),
        ]
    }

    fn store_list_lines(&self, ledger: Ledger) -> Vec<Line<'static>> {
        let text = Style::default().fg(ledger.foreground);
        let secondary = Style::default().fg(ledger.secondary);
        let Some(store) = &self.store else {
            return Vec::new();
        };
        if store.plugins.is_empty() {
            return vec![Line::styled(
                " No plugins are in the catalog.".to_string(),
                secondary,
            )];
        }
        store
            .plugins
            .iter()
            .enumerate()
            .map(|(index, plugin)| {
                let chosen = index == store.selected;
                let state = if plugin.installed { " [installed]" } else { "" };
                Line::from(vec![
                    marker(chosen, ledger),
                    Span::styled(
                        plugin.name.clone(),
                        if chosen {
                            text.add_modifier(Modifier::BOLD)
                        } else {
                            text
                        },
                    ),
                    Span::styled(state.to_string(), secondary),
                ])
            })
            .collect()
    }

    fn store_detail_lines(&self, ledger: Ledger) -> Vec<Line<'static>> {
        let text = Style::default().fg(ledger.foreground);
        let secondary = Style::default().fg(ledger.secondary);
        let plugin = self
            .store
            .as_ref()
            .and_then(|store| store.plugins.get(store.selected));
        let Some(plugin) = plugin else {
            return vec![Line::styled(
                " The store lists the plugins this server can install.".to_string(),
                secondary,
            )];
        };
        let mut lines = vec![Line::styled(format!(" {}", plugin.summary), text)];
        lines.push(Line::from(""));
        lines.push(Line::styled(format!(" by {}", plugin.publisher), secondary));
        if let Some(badge) = connector_setup::boundary_badge(plugin.boundary.as_deref()) {
            lines.push(Line::styled(format!(" {badge}"), secondary));
        }
        lines.push(Line::styled(format!(" trust: {}", plugin.tier), secondary));
        let license = if plugin.paid {
            format!("{} (needs Enterprise)", plugin.license)
        } else {
            plugin.license.clone()
        };
        lines.push(Line::styled(format!(" license: {license}"), secondary));
        if plugin.reaches.is_empty() {
            lines.push(Line::styled(
                " reaches: no third-party host".to_string(),
                secondary,
            ));
        } else {
            lines.push(Line::styled(" reaches:".to_string(), secondary));
            for host in &plugin.reaches {
                lines.push(Line::styled(format!("   {host}"), secondary));
            }
        }
        lines.push(Line::from(""));
        lines.push(Line::styled(
            if plugin.installed {
                " Installed. Press i to remove it.".to_string()
            } else {
                " Press i to install it with the egress above.".to_string()
            },
            text,
        ));
        lines
    }

    fn store_footer(&self, ledger: Ledger) -> Vec<Line<'static>> {
        let secondary = Style::default().fg(ledger.secondary);
        vec![
            status_line(&self.status, ledger),
            Line::styled(
                " i installs or removes, Enter shows detail, r reads again, Esc goes back."
                    .to_string(),
                secondary,
            ),
        ]
    }

    fn brain_list_lines(&self, ledger: Ledger) -> Vec<Line<'static>> {
        let text = Style::default().fg(ledger.foreground);
        let secondary = Style::default().fg(ledger.secondary);
        let Some(brain) = &self.brain else {
            return Vec::new();
        };
        if brain.episodes.is_empty() {
            return vec![Line::styled(
                " No memories in the org brain yet.".to_string(),
                secondary,
            )];
        }
        brain
            .episodes
            .iter()
            .enumerate()
            .map(|(index, episode)| {
                let chosen = index == brain.selected;
                let mut spans = vec![marker(chosen, ledger)];
                if !episode.label.is_empty() {
                    spans.push(Span::styled(format!("{} ", episode.label), secondary));
                }
                spans.push(Span::styled(
                    episode.text.clone(),
                    if chosen {
                        text.add_modifier(Modifier::BOLD)
                    } else {
                        text
                    },
                ));
                Line::from(spans)
            })
            .collect()
    }

    fn brain_detail_lines(&self, ledger: Ledger) -> Vec<Line<'static>> {
        let text = Style::default().fg(ledger.foreground);
        let secondary = Style::default().fg(ledger.secondary);
        let episode = self.brain.as_ref().and_then(|b| b.episodes.get(b.selected));
        let Some(episode) = episode else {
            return vec![Line::styled(
                " The org brain lives on this server and everyone on it shares its memories."
                    .to_string(),
                secondary,
            )];
        };
        let mut lines = vec![Line::styled(format!(" {}", episode.text), text)];
        lines.push(Line::from(""));
        if !episode.label.is_empty() {
            lines.push(Line::styled(format!(" {}", episode.label), secondary));
        }
        lines.push(Line::styled(
            " Forget removes this memory for everyone on this server. You cannot undo it."
                .to_string(),
            secondary,
        ));
        lines
    }

    fn brain_footer(&self, ledger: Ledger) -> Vec<Line<'static>> {
        let secondary = Style::default().fg(ledger.secondary);
        let keys = if self.brain.as_ref().is_some_and(|b| b.confirming) {
            " Press y to forget for everyone, n cancels."
        } else {
            " f forgets it for everyone, r reads again, Esc goes back."
        };
        vec![
            status_line(&self.status, ledger),
            Line::styled(keys.to_string(), secondary),
        ]
    }

    fn list_lines(&self, ledger: Ledger) -> Vec<Line<'static>> {
        let text = Style::default().fg(ledger.foreground);
        let secondary = Style::default().fg(ledger.secondary);
        let Some(list) = &self.list else {
            if self.loading {
                return vec![Line::styled(" Reading the connectors.".to_string(), text)];
            }
            return self.member_lines(ledger);
        };
        let mut lines: Vec<Line<'static>> = list
            .connectors
            .iter()
            .enumerate()
            .map(|(index, connector)| {
                let chosen = index == self.selected;
                Line::from(vec![
                    marker(chosen, ledger),
                    Span::styled(
                        connector.display_name.clone(),
                        if chosen {
                            text.add_modifier(Modifier::BOLD)
                        } else {
                            text
                        },
                    ),
                    Span::styled(format!("  {}", connector.state), secondary),
                ])
            })
            .collect();
        lines.extend(self.brought_lines(ledger));
        lines
    }

    fn brought_lines(&self, ledger: Ledger) -> Vec<Line<'static>> {
        let text = Style::default().fg(ledger.foreground);
        let secondary = Style::default().fg(ledger.secondary);
        if self.brought.is_empty() {
            return Vec::new();
        }
        let mut lines = vec![Line::from(""), Line::styled(" BROUGHT PLUGINS", secondary)];
        for plugin in &self.brought {
            let mut spans = vec![Span::styled(format!(" {}", plugin.id), text)];
            if let Some(badge) = connector_setup::boundary_badge(plugin.boundary.as_deref()) {
                spans.push(Span::styled(format!("  {badge}"), secondary));
            }
            lines.push(Line::from(spans));
        }
        lines
    }

    fn member_lines(&self, ledger: Ledger) -> Vec<Line<'static>> {
        let text = Style::default().fg(ledger.foreground);
        let secondary = Style::default().fg(ledger.secondary);
        let Some(catalog) = &self.catalog else {
            return vec![Line::styled(READ_ONLY_NOTE.to_string(), text)];
        };
        if catalog.is_empty() {
            return vec![Line::styled(
                " This server offers no connectors yet. The operator turns connectors on and off on the server."
                    .to_string(),
                text,
            )];
        }
        catalog
            .iter()
            .flat_map(|connector| {
                let mut lines = vec![Line::from(vec![
                    Span::styled(format!(" {}", connector.display_name), text),
                    Span::styled(if connector.enabled { "  on" } else { "  off" }, secondary),
                ])];
                if connector.badged {
                    lines.push(Line::styled(" Leaves your network".to_string(), secondary));
                }
                lines
            })
            .collect()
    }

    fn member_detail_lines(&self, ledger: Ledger) -> Vec<Line<'static>> {
        let secondary = Style::default().fg(ledger.secondary);
        if self.catalog.as_ref().is_none_or(Vec::is_empty) {
            return Vec::new();
        }
        vec![Line::styled(
            " These are the connectors this server has. The operator turns them on and off on the server. Turn an enabled one on for a chat from its Connectors panel."
                .to_string(),
            secondary,
        )]
    }

    fn detail_lines(&self, ledger: Ledger) -> Vec<Line<'static>> {
        let text = Style::default().fg(ledger.foreground);
        let secondary = Style::default().fg(ledger.secondary);
        let Some(connector) = self.current() else {
            return self.member_detail_lines(ledger);
        };
        let mut lines = vec![Line::styled(
            format!(" {}", connector.display_name),
            text.add_modifier(Modifier::BOLD),
        )];
        if connector.badged {
            lines.push(Line::styled(
                " This connector reaches a third party.".to_string(),
                secondary,
            ));
        }
        lines.push(Line::styled(format!(" {}", connector.state_line()), text));
        let node_missing = self.list.as_ref().is_some_and(|l| !l.node_present);
        if connector.needs_node && node_missing {
            lines.push(Line::styled(format!(" {NODE_NOTE}"), text));
        }
        if !connector.guide.is_empty() {
            lines.push(Line::from(""));
            lines.push(Line::styled(" HOW TO SET IT UP".to_string(), secondary));
            for (index, step) in connector.guide.iter().enumerate() {
                lines.push(Line::styled(format!(" {}. {step}", index + 1), text));
            }
        }
        if !connector.fields.is_empty() {
            lines.push(Line::from(""));
            lines.push(Line::styled(" FIELDS".to_string(), secondary));
        }
        for (index, field) in connector.fields.iter().enumerate() {
            let mut value = self.shown_value(connector, index);
            if value.is_empty() {
                value = field.placeholder.clone();
            }
            lines.push(Line::from(vec![
                marker(index == self.field, ledger),
                Span::styled(format!("{}: ", field.label), secondary),
                Span::styled(value, text),
            ]));
        }
        lines
    }

    fn footer(&self, ledger: Ledger) -> Vec<Line<'static>> {
        let secondary = Style::default().fg(ledger.secondary);
        let first = match &self.entry {
            Some(Entry::Field(text)) => Line::from(vec![
                Span::styled(" Value: ", secondary),
                Span::styled(text.clone(), Style::default().fg(ledger.foreground)),
            ]),
            Some(Entry::Github(text)) => Line::from(vec![
                Span::styled(" GitHub token: ", secondary),
                Span::styled("*".repeat(text.chars().count()), secondary),
            ]),
            None => status_line(&self.status, ledger),
        };
        let keys = if self.entry.is_some() {
            " Enter keeps it, Esc closes."
        } else if self.list.is_none() {
            " r reads again, Esc closes."
        } else if self
            .current()
            .is_some_and(|c| c.id == "memory" && c.state == "ready")
        {
            " v views memory, b views org brain, p opens the plugin store, Tab picks a field, Enter edits, s saves, c checks, r reads again, Esc closes."
        } else {
            " b views org brain, p opens the plugin store, Tab picks a field, Enter edits, s saves, c checks, g connects GitHub, d detects, r reads again, Esc closes."
        };
        vec![first, Line::styled(keys, secondary)]
    }
}

enum McpReply {
    Loaded(Option<Vec<McpServer>>),
    Changed(Result<String, String>),
}

struct AddForm {
    step: usize,
    id: String,
    url: String,
    bearer: String,
    seats: bool,
}

const ADD_PROMPTS: [&str; 4] = ["Id", "URL", "Bearer token, optional", "Seats, y or n"];

impl AddForm {
    fn buffer(&mut self) -> Option<&mut String> {
        match self.step {
            0 => Some(&mut self.id),
            1 => Some(&mut self.url),
            2 => Some(&mut self.bearer),
            _ => None,
        }
    }
}

pub(crate) struct McpPanel {
    base: String,
    token: Option<String>,
    servers: Option<Vec<McpServer>>,
    loading: bool,
    selected: usize,
    form: Option<AddForm>,
    removing: bool,
    status: Option<(String, bool)>,
    sender: Sender<McpReply>,
    replies: Receiver<McpReply>,
}

impl McpPanel {
    pub(crate) fn open(base: String, token: Option<String>) -> Self {
        let (sender, replies) = channel();
        let panel = McpPanel {
            base,
            token,
            servers: None,
            loading: true,
            selected: 0,
            form: None,
            removing: false,
            status: Some(("Reading the MCP servers.".to_string(), false)),
            sender,
            replies,
        };
        panel.load();
        panel
    }

    fn load(&self) {
        let (base, token, sender) = (self.base.clone(), self.token.clone(), self.sender.clone());
        std::thread::spawn(move || {
            let _ = sender.send(McpReply::Loaded(connector_setup::mcp_servers(
                &base,
                token.as_deref(),
            )));
        });
    }

    fn spawn<F>(&mut self, working: &str, work: F)
    where
        F: FnOnce(&str, Option<&str>) -> Result<String, String> + Send + 'static,
    {
        let (base, token, sender) = (self.base.clone(), self.token.clone(), self.sender.clone());
        self.status = Some((working.to_string(), false));
        std::thread::spawn(move || {
            let _ = sender.send(McpReply::Changed(work(&base, token.as_deref())));
        });
    }

    pub(crate) fn drain(&mut self) -> bool {
        let mut changed = false;
        while let Ok(reply) = self.replies.try_recv() {
            changed = true;
            match reply {
                McpReply::Loaded(servers) => {
                    self.loading = false;
                    self.status = None;
                    if let Some(servers) = &servers {
                        self.selected = self.selected.min(servers.len().saturating_sub(1));
                    }
                    self.servers = servers;
                }
                McpReply::Changed(Ok(line)) => {
                    self.status = Some((format!("{line} {RESTART_NOTE}"), false));
                    self.load();
                }
                McpReply::Changed(Err(line)) => self.status = Some((line, true)),
            }
        }
        changed
    }

    fn current(&self) -> Option<&McpServer> {
        self.servers.as_ref()?.get(self.selected)
    }

    fn submit(&mut self) {
        let Some(form) = self.form.take() else {
            return;
        };
        if form.id.trim().is_empty() || form.url.trim().is_empty() {
            self.status = Some(("An MCP server needs an id and a URL.".to_string(), true));
            return;
        }
        self.spawn("Adding the server.", move |base, token| {
            let bearer = Some(form.bearer.as_str()).filter(|b| !b.trim().is_empty());
            connector_setup::add_mcp_server(
                base,
                token,
                form.id.trim(),
                form.url.trim(),
                bearer,
                form.seats,
            )
            .map(|_| "Added.".to_string())
            .map_err(|end| said(&end))
        });
    }

    fn form_key(&mut self, code: KeyCode) {
        let Some(form) = self.form.as_mut() else {
            return;
        };
        match code {
            KeyCode::Char(typed) => match form.buffer() {
                Some(buffer) => buffer.push(typed),
                None => match typed {
                    'y' => form.seats = true,
                    'n' => form.seats = false,
                    _ => {}
                },
            },
            KeyCode::Backspace => {
                if let Some(buffer) = form.buffer() {
                    buffer.pop();
                }
            }
            KeyCode::Enter if form.step + 1 < ADD_PROMPTS.len() => form.step += 1,
            KeyCode::Enter => self.submit(),
            _ => {}
        }
    }

    pub(crate) fn key(&mut self, code: KeyCode) {
        if self.form.is_some() {
            self.form_key(code);
            return;
        }
        if self.removing {
            self.removing = false;
            if code == KeyCode::Char('y') {
                if let Some(id) = self.current().map(|s| s.id.clone()) {
                    self.spawn("Removing the server.", move |base, token| {
                        connector_setup::remove_mcp_server(base, token, &id)
                            .map(|_| "Removed.".to_string())
                            .map_err(|end| said(&end))
                    });
                }
            }
            return;
        }
        let Some(servers) = &self.servers else {
            if code == KeyCode::Char('r') {
                self.loading = true;
                self.load();
            }
            return;
        };
        let last = servers.len().saturating_sub(1);
        match code {
            KeyCode::Up => self.selected = self.selected.saturating_sub(1),
            KeyCode::Down => self.selected = (self.selected + 1).min(last),
            KeyCode::Char('a') => {
                self.form = Some(AddForm {
                    step: 0,
                    id: String::new(),
                    url: String::new(),
                    bearer: String::new(),
                    seats: false,
                });
            }
            KeyCode::Char('x') if self.current().is_some() => self.removing = true,
            KeyCode::Char('r') => {
                self.status = Some(("Reading the MCP servers.".to_string(), false));
                self.load();
            }
            _ => {}
        }
    }

    pub(crate) fn draw(&self, frame: &mut Frame, area: Rect, ledger: Ledger) {
        frame_panel(
            frame,
            area,
            ledger,
            "MCP servers",
            self.list_lines(ledger),
            self.detail_lines(ledger),
            self.footer(ledger),
        );
    }

    fn list_lines(&self, ledger: Ledger) -> Vec<Line<'static>> {
        let text = Style::default().fg(ledger.foreground);
        let secondary = Style::default().fg(ledger.secondary);
        let Some(servers) = &self.servers else {
            let note = if self.loading {
                " Reading the MCP servers."
            } else {
                READ_ONLY_NOTE
            };
            return vec![Line::styled(note.to_string(), text)];
        };
        if servers.is_empty() {
            return vec![Line::styled(" No MCP server is set.".to_string(), text)];
        }
        servers
            .iter()
            .enumerate()
            .map(|(index, server)| {
                let chosen = index == self.selected;
                Line::from(vec![
                    marker(chosen, ledger),
                    Span::styled(
                        server.id.clone(),
                        if chosen {
                            text.add_modifier(Modifier::BOLD)
                        } else {
                            text
                        },
                    ),
                    Span::styled(if server.healthy { "  ok" } else { "  problem" }, secondary),
                ])
            })
            .collect()
    }

    fn detail_lines(&self, ledger: Ledger) -> Vec<Line<'static>> {
        let text = Style::default().fg(ledger.foreground);
        let secondary = Style::default().fg(ledger.secondary);
        let mut lines = Vec::new();
        if let Some(server) = self.current() {
            lines.push(Line::styled(format!(" {}", server.url), text));
            lines.push(Line::styled(
                format!(
                    " Seats {}. Bearer {}.",
                    if server.seats { "on" } else { "off" },
                    if server.has_bearer { "set" } else { "not set" },
                ),
                text,
            ));
            if let Some(problem) = &server.problem {
                lines.push(Line::styled(
                    format!(" {problem}"),
                    Style::default().fg(ledger.failure),
                ));
            }
            lines.push(Line::from(""));
        }
        lines.push(Line::styled(format!(" {RESTART_NOTE}"), secondary));
        lines
    }

    fn footer(&self, ledger: Ledger) -> Vec<Line<'static>> {
        let secondary = Style::default().fg(ledger.secondary);
        let (first, keys) = if let Some(form) = &self.form {
            let value = match form.step {
                0 => form.id.clone(),
                1 => form.url.clone(),
                2 => "*".repeat(form.bearer.chars().count()),
                _ => if form.seats { "y" } else { "n" }.to_string(),
            };
            (
                Line::from(vec![
                    Span::styled(format!(" {}: ", ADD_PROMPTS[form.step]), secondary),
                    Span::styled(value, Style::default().fg(ledger.foreground)),
                ]),
                " Enter moves on and adds at the last step, Esc closes.",
            )
        } else if self.removing {
            (
                Line::styled(
                    " Remove this server? Press y to confirm.".to_string(),
                    Style::default().fg(ledger.foreground),
                ),
                " Any other key keeps it, Esc closes.",
            )
        } else {
            (
                status_line(&self.status, ledger),
                " a adds, x removes, r reads again, Esc closes.",
            )
        };
        vec![first, Line::styled(keys, secondary)]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use connector_setup::SetupField;

    fn plain(lines: &[Line<'_>]) -> Vec<String> {
        lines
            .iter()
            .map(|line| line.spans.iter().map(|s| s.content.to_string()).collect())
            .collect()
    }

    fn field(setting: &str, secret: bool, value: &str) -> SetupField {
        SetupField {
            setting: setting.to_string(),
            label: setting.to_string(),
            secret,
            placeholder: String::new(),
            choices: Vec::new(),
            set: false,
            value: value.to_string(),
        }
    }

    fn connector() -> ConnectorSetup {
        ConnectorSetup {
            id: "web_search".to_string(),
            display_name: "Web search".to_string(),
            badged: true,
            flow: "settings".to_string(),
            checkable: true,
            fields: vec![field("url", false, "http://a"), field("key", true, "")],
            guide: vec!["Open the page.".to_string()],
            state: "ready".to_string(),
            reason: None,
            needs_node: false,
        }
    }

    fn edits(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn save_sends_a_secret_only_when_typed_and_a_plain_field_only_when_it_differs() {
        let c = connector();
        let same = changed_settings(&c, &edits(&[("url", "http://a"), ("key", "")]));
        assert!(same.is_empty());
        let changed = changed_settings(&c, &edits(&[("url", "http://b"), ("key", "k")]));
        assert_eq!(changed, edits(&[("url", "http://b"), ("key", "k")]));
    }

    #[test]
    fn check_uses_current_values_and_skips_an_untyped_secret() {
        let c = connector();
        assert_eq!(check_fields(&c, &edits(&[])), edits(&[("url", "http://a")]));
    }

    #[test]
    fn a_choice_cycles_and_wraps() {
        let choices = vec!["a".to_string(), "b".to_string()];
        assert_eq!(next_choice(&choices, "a"), "b");
        assert_eq!(next_choice(&choices, "b"), "a");
        assert_eq!(next_choice(&choices, "zzz"), "a");
    }

    #[test]
    fn the_detail_shows_the_badge_and_a_numbered_guide() {
        let mut panel = ConnectorSetupPanel::open("http://127.0.0.1:9".to_string(), None, None);
        panel.list = Some(ConnectorList {
            connectors: vec![connector()],
            node_present: true,
        });
        let lines = plain(&panel.detail_lines(crate::theme::DARK));
        assert!(lines.iter().any(|l| l.contains("reaches a third party")));
        assert!(lines.iter().any(|l| l.contains("1. Open the page.")));
    }

    #[test]
    fn a_boundary_maps_to_the_badge_text_and_an_unknown_one_shows_none() {
        assert_eq!(
            connector_setup::boundary_badge(Some("local")),
            Some("Private by Whelk")
        );
        assert_eq!(
            connector_setup::boundary_badge(Some("your_network")),
            Some("Private by Whelk")
        );
        assert_eq!(
            connector_setup::boundary_badge(Some("cloud")),
            Some("cloud")
        );
        assert_eq!(connector_setup::boundary_badge(None), None);
    }

    #[test]
    fn the_store_detail_shows_the_badge_the_egress_and_the_install_hint() {
        let mut panel = ConnectorSetupPanel::open("http://127.0.0.1:9".to_string(), None, None);
        panel.store = Some(StoreList {
            plugins: vec![CatalogPlugin {
                id: "searxng".to_string(),
                name: "SearXNG".to_string(),
                summary: "Private web search".to_string(),
                publisher: "Whelk".to_string(),
                boundary: Some("local".to_string()),
                tier: "verified".to_string(),
                license: "apache".to_string(),
                paid: false,
                installed: false,
                enabled: false,
                reaches: vec!["duckduckgo.com".to_string()],
            }],
            selected: 0,
            detail: true,
        });
        let list = plain(&panel.store_list_lines(crate::theme::DARK));
        assert!(list.iter().any(|l| l.contains("SearXNG")));
        let detail = plain(&panel.store_detail_lines(crate::theme::DARK));
        assert!(detail.iter().any(|l| l.contains("Private by Whelk")));
        assert!(detail.iter().any(|l| l.contains("duckduckgo.com")));
        assert!(detail.iter().any(|l| l.contains("Press i to install")));
    }

    #[test]
    fn the_brought_list_tags_each_plugin_with_its_boundary_badge() {
        let mut panel = ConnectorSetupPanel::open("http://127.0.0.1:9".to_string(), None, None);
        panel.brought = vec![
            BroughtPlugin {
                id: "acme".to_string(),
                transport: "remote".to_string(),
                served: true,
                boundary: Some("cloud".to_string()),
            },
            BroughtPlugin {
                id: "notes".to_string(),
                transport: "stdio".to_string(),
                served: true,
                boundary: Some("local".to_string()),
            },
            BroughtPlugin {
                id: "legacy".to_string(),
                transport: "remote".to_string(),
                served: true,
                boundary: None,
            },
        ];
        let lines = plain(&panel.brought_lines(crate::theme::DARK));
        assert!(lines.iter().any(|l| l.contains("BROUGHT PLUGINS")));
        assert!(lines
            .iter()
            .any(|l| l.contains("acme") && l.contains("cloud")));
        assert!(lines
            .iter()
            .any(|l| l.contains("notes") && l.contains("Private by Whelk")));
        assert!(lines.iter().any(|l| l.contains("legacy")
            && !l.contains("Private by Whelk")
            && !l.contains("cloud")));
    }

    fn member_connector(id: &str, enabled: bool, badged: bool) -> whelk_server_client::Connector {
        whelk_server_client::Connector {
            id: id.to_string(),
            display_name: id.to_string(),
            badged,
            egress: whelk_core::connector_egress::ConnectorEgress::NoHost,
            enabled,
            auth: "none".to_string(),
            cost_micros: None,
            access: None,
        }
    }

    #[test]
    fn a_member_sees_the_server_catalog_with_state_and_the_network_note() {
        let mut panel = ConnectorSetupPanel::open("http://127.0.0.1:9".to_string(), None, None);
        panel
            .sender
            .send(SetupReply::Loaded(Ok(None)))
            .expect("the operator read returns nothing to a member");
        panel.drain();
        panel
            .sender
            .send(SetupReply::Catalog(Ok(vec![
                member_connector("weather", true, true),
                member_connector("files", false, false),
            ])))
            .expect("the catalog arrives");
        panel.drain();
        assert!(!panel.loading, "the panel is no longer reading");
        let lines = plain(&panel.list_lines(crate::theme::DARK));
        assert!(
            lines
                .iter()
                .any(|l| l.contains("weather") && l.contains("on")),
            "an enabled connector shows on: {lines:?}"
        );
        assert!(
            lines
                .iter()
                .any(|l| l.contains("files") && l.contains("off")),
            "a connector the server did not enable shows off: {lines:?}"
        );
        assert!(
            lines.iter().any(|l| l.contains("Leaves your network")),
            "a badged connector says it leaves the network: {lines:?}"
        );
        let detail = plain(&panel.detail_lines(crate::theme::DARK));
        assert!(
            detail.iter().any(|l| l.contains("Connectors panel")),
            "the detail points a member to the Connectors panel: {detail:?}"
        );
    }

    #[test]
    fn a_member_on_a_server_with_no_connectors_sees_the_empty_note() {
        let mut panel = ConnectorSetupPanel::open("http://127.0.0.1:9".to_string(), None, None);
        panel.sender.send(SetupReply::Loaded(Ok(None))).unwrap();
        panel.drain();
        panel
            .sender
            .send(SetupReply::Catalog(Ok(Vec::new())))
            .unwrap();
        panel.drain();
        let lines = plain(&panel.list_lines(crate::theme::DARK));
        assert!(
            lines.iter().any(|l| l.contains("offers no connectors yet")),
            "the empty catalog is not a dead end: {lines:?}"
        );
    }

    fn mem(id: u64, text: &str, parent: Option<u64>) -> MemoryEntry {
        MemoryEntry {
            id,
            text: text.to_string(),
            tags: Vec::new(),
            parent_id: parent,
            created_at: 0,
        }
    }

    #[test]
    fn the_memory_view_lists_entries_selects_and_esc_returns() {
        let mut panel = ConnectorSetupPanel::open("http://127.0.0.1:9".to_string(), None, None);
        panel.memory = Some(MemoryList {
            entries: vec![mem(2, "child", Some(1)), mem(1, "root", None)],
            selected: 0,
        });
        let lines = plain(&panel.memory_list_lines(crate::theme::DARK));
        assert!(lines
            .iter()
            .any(|l| l.contains("#2") && l.contains("child")));

        panel.key(KeyCode::Down);
        assert_eq!(panel.memory.as_ref().unwrap().selected, 1);
        let detail = plain(&panel.memory_detail_lines(crate::theme::DARK));
        assert!(detail.iter().any(|l| l.contains("root")));

        assert!(panel.esc(), "Esc leaves memory mode");
        assert!(panel.memory.is_none());
        assert!(
            !panel.esc(),
            "a second Esc is for the caller to close the overlay"
        );
    }

    #[test]
    fn a_forget_reports_the_derived_count() {
        let mut panel = ConnectorSetupPanel::open("http://127.0.0.1:9".to_string(), None, None);
        panel.memory = Some(MemoryList {
            entries: vec![mem(1, "root", None)],
            selected: 0,
        });
        panel.sender.send(SetupReply::Forgot(Ok((1, 2)))).unwrap();
        panel.drain();
        let (said, failed) = panel.status.clone().expect("a status");
        assert!(said.contains("2 derived"), "{said}");
        assert!(!failed);
    }

    fn episode(uuid: &str, text: &str, label: &str) -> BrainEpisode {
        BrainEpisode {
            uuid: uuid.to_string(),
            text: text.to_string(),
            label: label.to_string(),
        }
    }

    #[test]
    fn the_brain_view_lists_episodes_and_shows_the_label() {
        let mut panel = ConnectorSetupPanel::open("http://127.0.0.1:9".to_string(), None, None);
        panel.brain = Some(BrainList {
            episodes: vec![
                episode("3f2a9c1d", "The release train cuts on the 1st.", "open"),
                episode("0badc0de", "Payroll moves to Gusto in Q4.", "finance"),
            ],
            selected: 0,
            confirming: false,
        });
        let lines = plain(&panel.brain_list_lines(crate::theme::DARK));
        assert!(lines
            .iter()
            .any(|l| l.contains("open") && l.contains("release train")));

        panel.key(KeyCode::Down);
        assert_eq!(panel.brain.as_ref().unwrap().selected, 1);
        assert!(panel.esc(), "Esc leaves the org brain view");
        assert!(panel.brain.is_none());
    }

    #[test]
    fn a_brain_forget_asks_before_it_deletes() {
        let mut panel = ConnectorSetupPanel::open("http://127.0.0.1:9".to_string(), None, None);
        panel.brain = Some(BrainList {
            episodes: vec![episode("3f2a9c1d", "root", "open")],
            selected: 0,
            confirming: false,
        });
        panel.key(KeyCode::Char('f'));
        assert!(panel.brain.as_ref().unwrap().confirming, "f asks first");
        let (said, _) = panel.status.clone().expect("a status");
        assert!(said.contains("everyone on this server"), "{said}");

        panel.key(KeyCode::Char('n'));
        assert!(!panel.brain.as_ref().unwrap().confirming, "n cancels");

        panel
            .sender
            .send(SetupReply::ForgotBrain(Ok(String::new())))
            .unwrap();
        panel.drain();
        let (said, failed) = panel.status.clone().expect("a status");
        assert!(said.contains("org brain"), "{said}");
        assert!(!failed);
    }
}
