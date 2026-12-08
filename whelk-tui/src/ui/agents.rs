use crossterm::event::KeyCode;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::Line;
use ratatui::widgets::{Paragraph, Wrap};
use ratatui::Frame;
use whelk_server_client::agents as client;
use whelk_server_client::agents::{Agent, Habit};
use whelk_server_client::connector_setup::MemoryEntry;

use super::{hairline, App, Overlay};

pub(super) struct AgentsPanel {
    rows: Vec<Agent>,
    selected: usize,
    open: Option<Detail>,
    input: Option<Input>,
    error: Option<String>,
}

struct Detail {
    agent: Agent,
    memory: Vec<MemoryEntry>,
    habits: Vec<Habit>,
    row: usize,
}

enum InputKind {
    NewAgent,
    AddMemory,
    EditSoul,
}

struct Input {
    kind: InputKind,
    buffer: String,
}

impl InputKind {
    fn label(&self) -> &'static str {
        match self {
            InputKind::NewAgent => "New agent name",
            InputKind::AddMemory => "Add a fact to remember",
            InputKind::EditSoul => "Instructions",
        }
    }
}

impl App {
    pub(super) fn server_pair(&self) -> (String, Option<String>) {
        match crate::arm::hub(&self.record.store).ok().flatten() {
            Some(server) => {
                let token = whelk_record::key::server_key(&server.id).ok().flatten();
                (server.base_url, token)
            }
            None => (String::new(), None),
        }
    }

    pub(super) fn toggle_agents(&mut self) {
        if matches!(self.overlay, Some(Overlay::Agents(_))) {
            self.overlay = None;
            return;
        }
        let (base, token) = self.server_pair();
        let (rows, error) = match client::agents(&base, token.as_deref()) {
            Ok(rows) => (rows, None),
            Err(end) => (
                Vec::new(),
                Some(whelk_server_client::sentence_for_end(&end)),
            ),
        };
        self.overlay = Some(Overlay::Agents(AgentsPanel {
            rows,
            selected: 0,
            open: None,
            input: None,
            error,
        }));
    }

    pub(super) fn agents_key(&mut self, code: KeyCode) {
        if self.agents_input_key(code) {
            return;
        }
        let Some(Overlay::Agents(panel)) = &self.overlay else {
            return;
        };
        match (panel.open.is_some(), code) {
            (false, KeyCode::Up) => self.agents_move(-1),
            (false, KeyCode::Down) => self.agents_move(1),
            (false, KeyCode::Enter) => self.agents_open_detail(),
            (false, KeyCode::Char('n')) => self.agents_begin(InputKind::NewAgent),
            (false, KeyCode::Char('c')) => self.agents_open_conversation(),
            (true, KeyCode::Up) => self.agents_detail_move(-1),
            (true, KeyCode::Down) => self.agents_detail_move(1),
            (true, KeyCode::Char('e')) => self.agents_begin(InputKind::EditSoul),
            (true, KeyCode::Char('m')) => self.agents_begin(InputKind::AddMemory),
            (true, KeyCode::Char('r')) => self.agents_run_habit(),
            (true, KeyCode::Char('p')) => self.agents_pause_habit(),
            (true, KeyCode::Char('f')) => self.agents_forget(),
            (true, KeyCode::Esc) => {
                if let Some(Overlay::Agents(panel)) = &mut self.overlay {
                    panel.open = None;
                }
            }
            _ => {}
        }
    }

    fn agents_input_key(&mut self, code: KeyCode) -> bool {
        let Some(Overlay::Agents(panel)) = &mut self.overlay else {
            return false;
        };
        let Some(input) = &mut panel.input else {
            return false;
        };
        match code {
            KeyCode::Char(ch) => input.buffer.push(ch),
            KeyCode::Backspace => {
                input.buffer.pop();
            }
            KeyCode::Esc => panel.input = None,
            KeyCode::Enter => self.agents_commit_input(),
            _ => {}
        }
        true
    }

    fn agents_begin(&mut self, kind: InputKind) {
        if let Some(Overlay::Agents(panel)) = &mut self.overlay {
            let buffer = match (&kind, &panel.open) {
                (InputKind::EditSoul, Some(detail)) => detail.agent.soul.clone(),
                _ => String::new(),
            };
            panel.input = Some(Input { kind, buffer });
        }
    }

    fn agents_move(&mut self, delta: isize) {
        if let Some(Overlay::Agents(panel)) = &mut self.overlay {
            let count = panel.rows.len();
            if count == 0 {
                return;
            }
            let next = panel.selected as isize + delta;
            panel.selected = next.clamp(0, count as isize - 1) as usize;
        }
    }

    fn agents_detail_move(&mut self, delta: isize) {
        if let Some(Overlay::Agents(panel)) = &mut self.overlay {
            if let Some(detail) = &mut panel.open {
                let count = detail.habits.len() + detail.memory.len();
                if count == 0 {
                    return;
                }
                let next = detail.row as isize + delta;
                detail.row = next.clamp(0, count as isize - 1) as usize;
            }
        }
    }

    fn selected_agent_id(&self) -> Option<String> {
        if let Some(Overlay::Agents(panel)) = &self.overlay {
            return panel.rows.get(panel.selected).map(|a| a.id.clone());
        }
        None
    }

    fn agents_open_detail(&mut self) {
        let (base, token) = self.server_pair();
        let Some(id) = self.selected_agent_id() else {
            return;
        };
        let Some(agent) = self.overlay.as_ref().and_then(|o| match o {
            Overlay::Agents(panel) => panel.rows.iter().find(|a| a.id == id).cloned(),
            _ => None,
        }) else {
            return;
        };
        let memory = client::agent_memory(&base, token.as_deref(), &id).unwrap_or_default();
        let habits = client::habits(&base, token.as_deref(), &id).unwrap_or_default();
        if let Some(Overlay::Agents(panel)) = &mut self.overlay {
            panel.open = Some(Detail {
                agent,
                memory,
                habits,
                row: 0,
            });
        }
    }

    fn agents_reload_detail(&mut self) {
        let (base, token) = self.server_pair();
        let id = match &self.overlay {
            Some(Overlay::Agents(panel)) => panel.open.as_ref().map(|d| d.agent.id.clone()),
            _ => None,
        };
        let Some(id) = id else { return };
        let memory = client::agent_memory(&base, token.as_deref(), &id).unwrap_or_default();
        let habits = client::habits(&base, token.as_deref(), &id).unwrap_or_default();
        if let Some(Overlay::Agents(panel)) = &mut self.overlay {
            if let Some(detail) = &mut panel.open {
                let count = habits.len() + memory.len();
                detail.memory = memory;
                detail.habits = habits;
                detail.row = detail.row.min(count.saturating_sub(1));
            }
        }
    }

    fn agents_run_habit(&mut self) {
        let (base, token) = self.server_pair();
        let target = self.detail_habit_at_row();
        if let Some((id, habit)) = target {
            match client::run_habit(&base, token.as_deref(), &id, &habit) {
                Ok(()) => self.notice = Some(("running the habit now.".to_string(), false)),
                Err(end) => self.notice = Some((whelk_server_client::sentence_for_end(&end), true)),
            }
        }
    }

    fn agents_pause_habit(&mut self) {
        let (base, token) = self.server_pair();
        let paused = self.detail_habit_paused();
        let target = self.detail_habit_at_row();
        if let Some((id, habit)) = target {
            if let Err(end) = client::pause_habit(&base, token.as_deref(), &id, &habit, !paused) {
                self.notice = Some((whelk_server_client::sentence_for_end(&end), true));
            } else {
                self.agents_reload_detail();
            }
        }
    }

    fn agents_forget(&mut self) {
        let (base, token) = self.server_pair();
        let id = match &self.overlay {
            Some(Overlay::Agents(panel)) => panel.open.as_ref().map(|d| d.agent.id.clone()),
            _ => None,
        };
        let Some(id) = id else { return };
        let outcome = match self.detail_row_target() {
            Some(RowTarget::Habit(habit)) => {
                client::forget_habit(&base, token.as_deref(), &id, &habit)
            }
            Some(RowTarget::Memory(entry)) => {
                client::forget_memory(&base, token.as_deref(), &id, entry)
            }
            None => return,
        };
        match outcome {
            Ok(()) => self.agents_reload_detail(),
            Err(end) => self.notice = Some((whelk_server_client::sentence_for_end(&end), true)),
        }
    }

    fn agents_open_conversation(&mut self) {
        let (base, token) = self.server_pair();
        let Some(id) = self.selected_agent_id() else {
            return;
        };
        match client::open_conversation(&base, token.as_deref(), &id) {
            Ok(_) => {
                self.notice = Some((
                    "the agent's chat is ready on the server.".to_string(),
                    false,
                ))
            }
            Err(end) => self.notice = Some((whelk_server_client::sentence_for_end(&end), true)),
        }
    }

    fn agents_commit_input(&mut self) {
        let (base, token) = self.server_pair();
        let (kind_buffer, agent_id) = match &self.overlay {
            Some(Overlay::Agents(panel)) => {
                let input = panel.input.as_ref();
                (
                    input.map(|i| (kind_tag(&i.kind), i.buffer.clone())),
                    panel.open.as_ref().map(|d| d.agent.id.clone()),
                )
            }
            _ => (None, None),
        };
        let Some((tag, buffer)) = kind_buffer else {
            return;
        };
        let text = buffer.trim().to_string();
        let result = match tag {
            0 if !text.is_empty() => {
                client::create_agent(&base, token.as_deref(), &text, "", "").map(|_| ())
            }
            1 => match &agent_id {
                Some(id) if !text.is_empty() => {
                    client::add_memory(&base, token.as_deref(), id, &text)
                }
                _ => Ok(()),
            },
            2 => match &agent_id {
                Some(id) => client::update_soul(&base, token.as_deref(), id, &text).map(|_| ()),
                None => Ok(()),
            },
            _ => Ok(()),
        };
        if let Some(Overlay::Agents(panel)) = &mut self.overlay {
            panel.input = None;
        }
        match result {
            Ok(()) => {
                if tag == 0 {
                    self.refresh_agents();
                } else if tag == 2 {
                    if let Some(Overlay::Agents(panel)) = &mut self.overlay {
                        if let Some(detail) = &mut panel.open {
                            detail.agent.soul = text;
                        }
                    }
                } else {
                    self.agents_reload_detail();
                }
            }
            Err(end) => self.notice = Some((whelk_server_client::sentence_for_end(&end), true)),
        }
    }

    fn refresh_agents(&mut self) {
        let (base, token) = self.server_pair();
        if let Ok(rows) = client::agents(&base, token.as_deref()) {
            if let Some(Overlay::Agents(panel)) = &mut self.overlay {
                panel.rows = rows;
                panel.selected = panel.selected.min(panel.rows.len().saturating_sub(1));
            }
        }
    }

    fn detail_habit_at_row(&self) -> Option<(String, String)> {
        match (&self.overlay, self.detail_row_target()) {
            (Some(Overlay::Agents(panel)), Some(RowTarget::Habit(habit))) => {
                panel.open.as_ref().map(|d| (d.agent.id.clone(), habit))
            }
            _ => None,
        }
    }

    fn detail_habit_paused(&self) -> bool {
        if let (Some(Overlay::Agents(panel)), Some(RowTarget::Habit(habit))) =
            (&self.overlay, self.detail_row_target())
        {
            if let Some(detail) = &panel.open {
                return detail
                    .habits
                    .iter()
                    .find(|h| h.id == habit)
                    .map(|h| h.paused)
                    .unwrap_or(false);
            }
        }
        false
    }

    fn detail_row_target(&self) -> Option<RowTarget> {
        let Some(Overlay::Agents(panel)) = &self.overlay else {
            return None;
        };
        let detail = panel.open.as_ref()?;
        if detail.row < detail.habits.len() {
            return Some(RowTarget::Habit(detail.habits[detail.row].id.clone()));
        }
        let memory_index = detail.row - detail.habits.len();
        detail
            .memory
            .get(memory_index)
            .map(|entry| RowTarget::Memory(entry.id))
    }
}

enum RowTarget {
    Habit(String),
    Memory(u64),
}

fn kind_tag(kind: &InputKind) -> u8 {
    match kind {
        InputKind::NewAgent => 0,
        InputKind::AddMemory => 1,
        InputKind::EditSoul => 2,
    }
}

pub(super) fn draw_agents(frame: &mut Frame, area: Rect, app: &App, panel: &AgentsPanel) {
    let ledger = app.ledger;
    let quiet = Style::default().fg(ledger.secondary);
    let body = Style::default().fg(ledger.foreground);
    let mut lines = Vec::new();

    if let Some(input) = &panel.input {
        lines.push(Line::styled(format!("  {}:", input.kind.label()), quiet));
        lines.push(Line::styled(format!("  {}\u{2588}", input.buffer), body));
        lines.push(Line::from(""));
        lines.push(Line::styled("  Enter saves, Esc cancels.", quiet));
        render(frame, area, ledger, lines);
        return;
    }

    if let Some(error) = &panel.error {
        lines.push(Line::styled(
            format!("  {error}"),
            Style::default().fg(ledger.failure),
        ));
    }

    match &panel.open {
        Some(detail) => {
            lines.push(Line::styled(format!("  {}", detail.agent.name), body));
            lines.push(Line::from(""));
            lines.push(Line::styled("  Instructions", quiet));
            if detail.agent.soul.is_empty() {
                lines.push(Line::styled("    none yet", quiet));
            } else {
                for line in detail.agent.soul.lines() {
                    lines.push(Line::styled(format!("    {line}"), body));
                }
            }
            lines.push(Line::from(""));
            lines.push(Line::styled("  Habits", quiet));
            if detail.habits.is_empty() {
                lines.push(Line::styled("    none yet", quiet));
            }
            for (index, habit) in detail.habits.iter().enumerate() {
                let mark = if index == detail.row {
                    "\u{258c} "
                } else {
                    "  "
                };
                let state = if habit.paused { " (paused)" } else { "" };
                lines.push(Line::styled(
                    format!(
                        "  {mark}{} \u{2014} {}{state}",
                        habit.prompt,
                        habit.cadence.line()
                    ),
                    body,
                ));
                if let Some(outcome) = habit.outcome_line() {
                    lines.push(Line::styled(format!("      {outcome}"), quiet));
                }
            }
            lines.push(Line::from(""));
            lines.push(Line::styled("  Memory", quiet));
            if detail.memory.is_empty() {
                lines.push(Line::styled("    none yet", quiet));
            }
            for (index, entry) in detail.memory.iter().enumerate() {
                let row = detail.habits.len() + index;
                let mark = if row == detail.row { "\u{258c} " } else { "  " };
                lines.push(Line::styled(format!("  {mark}{}", entry.text), body));
            }
            lines.push(Line::from(""));
            lines.push(Line::styled(
                "  Up/Down pick. r runs, p pauses, f forgets. e edits instructions, m adds memory. Esc backs out.",
                quiet,
            ));
        }
        None if panel.rows.is_empty() => {
            lines.push(Line::styled("  No agents on this server yet.", quiet));
            lines.push(Line::from(""));
            lines.push(Line::styled("  n adds an agent. Esc closes.", quiet));
        }
        None => {
            for (index, agent) in panel.rows.iter().enumerate() {
                let mark = if index == panel.selected {
                    "\u{258c} "
                } else {
                    "  "
                };
                let mascot = if agent.mascot.is_empty() {
                    String::new()
                } else {
                    format!("{} ", agent.mascot)
                };
                lines.push(Line::styled(format!("{mark}{mascot}{}", agent.name), body));
            }
            lines.push(Line::from(""));
            lines.push(Line::styled(
                "  Up/Down pick, Enter opens, c opens its chat, n adds. Esc closes.",
                quiet,
            ));
        }
    }
    render(frame, area, ledger, lines);
}

fn render(frame: &mut Frame, area: Rect, ledger: crate::theme::Ledger, lines: Vec<Line<'static>>) {
    frame.render_widget(
        Paragraph::new(lines)
            .wrap(Wrap { trim: false })
            .block(hairline(ledger, " Agents ")),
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

    fn agent_fake() -> FakeHub {
        FakeHub::start(|seen| match (seen.method.as_str(), seen.route()) {
            ("GET", "/agents") => Answer::ok(json!({
                "agents": [{"id": "tuck", "name": "Tuck", "mascot": "crab", "soul": "Be careful."}]
            })),
            ("GET", "/agents/tuck/habits") => Answer::ok(json!({
                "habits": [{"id": "morning", "agent": "tuck", "prompt": "what is due",
                    "cadence": {"every": "daily"}, "paused": false}]
            })),
            ("GET", "/agents/tuck/memory") => Answer::ok(json!({"memory": []})),
            ("POST", "/agents") => Answer::ok(json!({"id": "scout", "name": "Scout"})),
            ("PUT", "/agents/tuck") => {
                let soul = seen.json()["soul"].as_str().unwrap_or("").to_string();
                Answer::ok(json!({"id": "tuck", "name": "Tuck", "soul": soul}))
            }
            ("POST", "/agents/tuck/habits/morning/pause") => {
                let paused = seen.json()["paused"].as_bool().unwrap_or(false);
                Answer::ok(json!({"id": "morning", "agent": "tuck", "prompt": "p",
                    "cadence": {"every": "daily"}, "paused": paused}))
            }
            ("POST", "/agents/tuck/memory") => Answer::ok(json!({"ok": true})),
            _ => Answer::ok(json!({})),
        })
    }

    #[test]
    fn the_panel_lists_opens_pauses_and_adds_memory_against_a_server() {
        let hub = agent_fake();
        let mut app = super::super::tests::headless();
        app.record
            .store
            .upsert_server(&hub_server(hub.base_url()))
            .expect("the server row is written");

        app.toggle_agents();
        let Some(Overlay::Agents(panel)) = &app.overlay else {
            panic!("the agents panel opens");
        };
        assert_eq!(panel.rows.len(), 1, "the list reads back from the server");
        assert_eq!(panel.rows[0].id, "tuck");
        assert!(panel.error.is_none());

        app.agents_begin(InputKind::NewAgent);
        if let Some(Overlay::Agents(panel)) = &mut app.overlay {
            panel.input.as_mut().expect("the name input opens").buffer = "Scout".to_string();
        }
        app.agents_commit_input();
        let created = hub
            .seen()
            .into_iter()
            .find(|seen| seen.method == "POST" && seen.route() == "/agents")
            .expect("the new agent reaches the server");
        assert_eq!(created.json()["name"], "Scout");

        app.agents_open_detail();
        let Some(Overlay::Agents(panel)) = &app.overlay else {
            panic!("the detail opens");
        };
        let detail = panel.open.as_ref().expect("a detail is open");
        assert_eq!(detail.habits.len(), 1, "the habits load into the detail");
        assert!(!detail.habits[0].paused);

        app.agents_pause_habit();
        let paused_sent: Vec<bool> = hub
            .seen()
            .iter()
            .filter(|seen| seen.route() == "/agents/tuck/habits/morning/pause")
            .map(|seen| seen.json()["paused"].as_bool().expect("a boolean"))
            .collect();
        assert_eq!(
            paused_sent,
            vec![true],
            "pausing a running habit sends paused=true to the server"
        );

        app.agents_begin(InputKind::AddMemory);
        if let Some(Overlay::Agents(panel)) = &mut app.overlay {
            panel.input.as_mut().expect("the input opens").buffer = "remember this".to_string();
        }
        app.agents_commit_input();
        let added = hub
            .seen()
            .into_iter()
            .find(|seen| {
                seen.method == "POST"
                    && seen.route() == "/agents/tuck/memory"
                    && seen.json()["text"] == "remember this"
            })
            .expect("the added memory reaches the server with its text");
        assert_eq!(added.json()["text"], "remember this");

        app.agents_begin(InputKind::EditSoul);
        if let Some(Overlay::Agents(panel)) = &mut app.overlay {
            panel
                .input
                .as_mut()
                .expect("the instructions input opens")
                .buffer = "Be bold.".to_string();
        }
        app.agents_commit_input();
        let edited = hub
            .seen()
            .into_iter()
            .find(|seen| seen.method == "PUT" && seen.route() == "/agents/tuck")
            .expect("the edited instructions reach the server");
        assert_eq!(edited.json()["soul"], "Be bold.");
        let Some(Overlay::Agents(panel)) = &app.overlay else {
            panic!("the detail stays open");
        };
        assert_eq!(
            panel.open.as_ref().expect("a detail is open").agent.soul,
            "Be bold.",
            "the detail shows the saved instructions"
        );
    }

    #[test]
    fn a_server_that_cannot_be_reached_shows_an_error_not_an_empty_list() {
        let mut app = super::super::tests::headless();
        app.record
            .store
            .upsert_server(&hub_server("http://127.0.0.1:1"))
            .expect("the server row is written");

        app.toggle_agents();
        let Some(Overlay::Agents(panel)) = &app.overlay else {
            panic!("the agents panel opens");
        };
        assert!(panel.rows.is_empty());
        assert!(
            panel.error.is_some(),
            "an unreachable server reads as an error, not as no agents"
        );
    }
}
