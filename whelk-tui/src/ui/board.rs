use crossterm::event::KeyCode;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::Line;
use ratatui::widgets::{Paragraph, Wrap};
use ratatui::Frame;
use whelk_core::board::{board_cell_item, board_item_value, BoardCard};

use super::{hairline, now_ms, App, Overlay};

pub(super) struct BoardPanel {
    project: String,
    cards: Vec<BoardCard>,
    cursor: usize,
    typing: Option<String>,
}

fn targets(cards: &[BoardCard]) -> Vec<(usize, u32)> {
    let mut targets = Vec::new();
    for (index, card) in cards.iter().enumerate() {
        let count = match card.kind.as_str() {
            "checklist" => card.items.len(),
            "table" => card.rows.iter().map(Vec::len).sum(),
            _ => 0,
        };
        targets.extend((0..count as u32).map(|item| (index, item)));
    }
    targets
}

fn cell(card: &BoardCard, item: u32) -> Option<&String> {
    let width = card.columns.len().max(1);
    card.rows
        .get(item as usize / width)?
        .get(item as usize % width)
}

impl App {
    pub(super) fn toggle_board(&mut self) {
        if matches!(self.overlay, Some(Overlay::Board(_))) {
            self.overlay = None;
            return;
        }
        let project = self
            .current()
            .and_then(|it| self.record.store.project_for(&it.id).ok().flatten());
        let Some(project) = project else {
            self.notice = Some((
                "this chat is in no project, so it has no board.".to_string(),
                false,
            ));
            return;
        };
        let cards = whelk_record::archive::board(&self.record.store, &project);
        self.overlay = Some(Overlay::Board(BoardPanel {
            project,
            cards,
            cursor: 0,
            typing: None,
        }));
    }

    pub(super) fn board_key(&mut self, code: KeyCode) {
        let Some(Overlay::Board(panel)) = &mut self.overlay else {
            return;
        };
        let targets = targets(&panel.cards);
        let Some(&(index, item)) = targets.get(panel.cursor) else {
            return;
        };
        let card = panel.cards[index].clone();
        let value = match (&mut panel.typing, code) {
            (Some(text), KeyCode::Char(typed)) => {
                text.push(typed);
                None
            }
            (Some(text), KeyCode::Backspace) => {
                text.pop();
                None
            }
            (Some(_), KeyCode::Enter) => panel.typing.take(),
            (None, KeyCode::Up) => {
                panel.cursor = panel.cursor.saturating_sub(1);
                None
            }
            (None, KeyCode::Down) => {
                panel.cursor = (panel.cursor + 1).min(targets.len() - 1);
                None
            }
            (None, KeyCode::Char(' ')) if card.kind == "checklist" => {
                Some(board_item_value(!card.items[item as usize].done))
            }
            (None, KeyCode::Enter) if card.kind == "table" => {
                panel.typing = cell(&card, item).cloned();
                None
            }
            _ => None,
        };
        let Some(value) = value else {
            return;
        };
        let project = panel.project.clone();
        let edited =
            whelk_record::archive::edit_card(&mut self.record.store, &card, item, value, now_ms());
        let cards = whelk_record::archive::board(&self.record.store, &project);
        if let Some(Overlay::Board(panel)) = &mut self.overlay {
            panel.cards = cards;
        }
        if let Err(error) = edited {
            self.notice = Some((format!("the edit was not saved: {error}"), true));
        }
    }
}

pub(super) fn draw_board(frame: &mut Frame, area: Rect, app: &App, panel: &BoardPanel) {
    let ledger = app.ledger;
    let plain = Style::default().fg(ledger.foreground);
    let quiet = Style::default().fg(ledger.secondary);
    let chosen = targets(&panel.cards).get(panel.cursor).copied();
    let mut lines = vec![Line::styled(
        "  Up and Down pick, Space ticks, Enter edits a cell, Esc closes.",
        quiet,
    )];
    if panel.cards.is_empty() {
        lines.push(Line::styled(
            "  No cards yet. When an agent in this project pins a card, it shows here.",
            plain,
        ));
    }
    for (index, card) in panel.cards.iter().enumerate() {
        lines.push(Line::from(""));
        lines.push(Line::styled(
            format!("  {}", card.title),
            plain.add_modifier(Modifier::BOLD),
        ));
        let mark = |item: u32| {
            if chosen == Some((index, item)) {
                "\u{258c} "
            } else {
                "  "
            }
        };
        match card.kind.as_str() {
            "checklist" => {
                for (item, entry) in card.items.iter().enumerate() {
                    let tick = if entry.done { "[x]" } else { "[ ]" };
                    lines.push(Line::styled(
                        format!("{}{tick} {}", mark(item as u32), entry.text),
                        plain,
                    ));
                }
            }
            "table" => {
                lines.push(Line::styled(
                    format!("    {}", card.columns.join(" | ").to_uppercase()),
                    quiet,
                ));
                let width = card.columns.len() as u32;
                for (row, cells) in card.rows.iter().enumerate() {
                    for (column, text) in cells.iter().enumerate() {
                        let item = board_cell_item(width, row as u32, column as u32);
                        let shown = match &panel.typing {
                            Some(typed) if chosen == Some((index, item)) => {
                                format!("{typed}\u{2588}")
                            }
                            _ => text.clone(),
                        };
                        let name = card.columns.get(column).cloned().unwrap_or_default();
                        lines.push(Line::styled(
                            format!("{}row {} {name}: {shown}", mark(item), row + 1),
                            plain,
                        ));
                    }
                }
            }
            _ => {
                lines.push(Line::styled(format!("  {}", card.state), plain));
                lines.push(Line::styled(format!("  {}", card.line), quiet));
            }
        }
    }
    frame.render_widget(
        Paragraph::new(lines)
            .wrap(Wrap { trim: false })
            .block(hairline(ledger, " Board ")),
        area,
    );
}
