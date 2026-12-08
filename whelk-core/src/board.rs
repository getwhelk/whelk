use std::collections::HashMap;

use serde_json::Value;

use crate::artifact::LoggedEvent;
use crate::event::{CardEdit, Role, SessionEvent, ToolCallStatus};

pub const CARD_PIN: &str = "card_pin";
pub const CARD_UPDATE: &str = "card_update";
pub const CARD_UNPIN: &str = "card_unpin";
pub const ITEM_DONE: &str = "done";
pub const ITEM_OPEN: &str = "open";

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct BoardItem {
    pub text: String,
    pub done: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct BoardCard {
    pub conversation_id: String,
    pub card_id: String,
    pub kind: String,
    pub title: String,
    pub state: String,
    pub line: String,
    pub items: Vec<BoardItem>,
    pub columns: Vec<String>,
    pub rows: Vec<Vec<String>>,
    pub revision: u32,
}

pub fn is_card_tool(name: &str) -> bool {
    matches!(name, CARD_PIN | CARD_UPDATE | CARD_UNPIN)
}

pub fn card_id(args: &Value) -> Option<String> {
    let id = args.get("card")?.as_str()?.trim();
    (!id.is_empty()).then(|| id.to_string())
}

pub fn card_content(conversation_id: &str, args: &Value) -> Option<BoardCard> {
    let text = |key: &str| {
        args.get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string()
    };
    let strings = |value: &Value| -> Vec<String> {
        value
            .as_array()
            .map(|list| {
                list.iter()
                    .map(|it| it.as_str().map_or_else(|| it.to_string(), str::to_string))
                    .collect()
            })
            .unwrap_or_default()
    };
    let kind = text("kind");
    if !matches!(kind.as_str(), "status" | "checklist" | "table") || text("title").is_empty() {
        return None;
    }
    let items = args
        .get("items")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .map(|item| BoardItem {
                    text: item
                        .get("text")
                        .and_then(Value::as_str)
                        .or_else(|| item.as_str())
                        .unwrap_or_default()
                        .to_string(),
                    done: item.get("done").and_then(Value::as_bool).unwrap_or(false),
                })
                .collect()
        })
        .unwrap_or_default();
    Some(BoardCard {
        conversation_id: conversation_id.to_string(),
        card_id: card_id(args)?,
        kind,
        title: text("title"),
        state: text("state"),
        line: text("line"),
        items,
        columns: strings(args.get("columns").unwrap_or(&Value::Null)),
        rows: args
            .get("rows")
            .and_then(Value::as_array)
            .map(|rows| rows.iter().map(strings).collect())
            .unwrap_or_default(),
        revision: 1,
    })
}

#[derive(Default)]
pub struct BoardFold {
    calls: HashMap<String, (String, String)>,
    cards: Vec<BoardCard>,
    notes: Vec<String>,
}

impl BoardFold {
    pub fn apply(&mut self, conversation_id: &str, event: &SessionEvent) {
        match event {
            SessionEvent::MessageStart(start) if start.role == Role::Assistant => {
                self.notes.clear()
            }
            SessionEvent::ToolCallStart(start) if is_card_tool(&start.name) => {
                self.notes.clear();
                self.calls.insert(
                    start.tool_call_id.0.clone(),
                    (start.name.clone(), String::new()),
                );
            }
            SessionEvent::ToolCallUpdate(update) => {
                if let Some(call) = self.calls.get_mut(&update.tool_call_id.0) {
                    call.1.push_str(&update.arguments_fragment);
                }
            }
            SessionEvent::ToolCallEnd(end) => {
                if let Some((name, arguments)) = self.calls.remove(&end.tool_call_id.0) {
                    if end.status == ToolCallStatus::Completed {
                        let args = serde_json::from_str(&arguments).unwrap_or(Value::Null);
                        self.call(conversation_id, &name, &args);
                    }
                }
            }
            SessionEvent::CardEdit(edit) => self.edit(conversation_id, edit),
            _ => {}
        }
    }

    fn position(&self, conversation_id: &str, card: &str) -> Option<usize> {
        self.cards
            .iter()
            .position(|it| it.conversation_id == conversation_id && it.card_id == card)
    }

    fn call(&mut self, conversation_id: &str, name: &str, args: &Value) {
        let Some(id) = card_id(args) else {
            return;
        };
        let found = self.position(conversation_id, &id);
        match (name, found, card_content(conversation_id, args)) {
            (CARD_UNPIN, Some(index), _) => {
                self.cards.remove(index);
            }
            (CARD_PIN | CARD_UPDATE, Some(index), Some(mut card)) => {
                card.revision = self.cards[index].revision + 1;
                self.cards[index] = card;
            }
            (CARD_PIN, None, Some(card)) => self.cards.push(card),
            _ => {}
        }
    }

    fn edit(&mut self, conversation_id: &str, edit: &CardEdit) {
        let Some(index) = self.position(conversation_id, &edit.card_id) else {
            return;
        };
        let card = &mut self.cards[index];
        let item = edit.item as usize;
        let note = if card.kind == "checklist" {
            let Some(entry) = card.items.get_mut(item) else {
                return;
            };
            entry.done = edit.value == ITEM_DONE;
            let verb = if entry.done { "ticked" } else { "cleared" };
            format!(
                "In \"{}\", the person {verb} \"{}\".",
                card.title, entry.text
            )
        } else {
            let width = card.columns.len().max(1);
            let (row, column) = (item / width, item % width);
            let Some(cell) = card.rows.get_mut(row).and_then(|it| it.get_mut(column)) else {
                return;
            };
            *cell = edit.value.clone();
            let name = card.columns.get(column).cloned().unwrap_or_default();
            format!(
                "In \"{}\", the person set {name} in row {} to \"{}\".",
                card.title,
                row + 1,
                edit.value
            )
        };
        self.notes.push(note);
    }

    pub fn cards(&self) -> &[BoardCard] {
        &self.cards
    }

    pub fn into_cards(self) -> Vec<BoardCard> {
        self.cards
    }
}

fn folded(events: &[LoggedEvent]) -> BoardFold {
    let mut fold = BoardFold::default();
    for row in events {
        if let Ok(event) = serde_json::from_str::<SessionEvent>(&row.event_json) {
            fold.apply(&row.conversation_id, &event);
        }
    }
    fold
}

#[uniffi::export]
pub fn fold_board(events: Vec<LoggedEvent>) -> Vec<BoardCard> {
    folded(&events).into_cards()
}

#[uniffi::export]
pub fn board_edit_note(events: Vec<LoggedEvent>) -> Option<String> {
    let notes = folded(&events).notes;
    (!notes.is_empty()).then(|| {
        format!(
            "The person changed the board since your last turn:\n- {}",
            notes.join("\n- ")
        )
    })
}

#[uniffi::export]
pub fn board_item_value(done: bool) -> String {
    if done { ITEM_DONE } else { ITEM_OPEN }.to_string()
}

#[uniffi::export]
pub fn board_cell_item(columns: u32, row: u32, column: u32) -> u32 {
    row * columns.max(1) + column
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(conversation: &str, json: &str) -> LoggedEvent {
        LoggedEvent {
            conversation_id: conversation.to_string(),
            timestamp_ms: 1,
            event_json: json.to_string(),
        }
    }

    fn call(id: &str, name: &str, args: Value) -> Vec<LoggedEvent> {
        let fragment = serde_json::to_string(&args.to_string()).unwrap();
        vec![
            row(
                "c1",
                &format!(
                    r#"{{"type":"tool_call_start","tool_call_id":"{id}","message_id":"a","name":"{name}"}}"#
                ),
            ),
            row(
                "c1",
                &format!(
                    r#"{{"type":"tool_call_update","tool_call_id":"{id}","arguments_fragment":{fragment}}}"#
                ),
            ),
            row(
                "c1",
                &format!(
                    r#"{{"type":"tool_call_end","tool_call_id":"{id}","status":"completed"}}"#
                ),
            ),
        ]
    }

    fn edit(card: &str, item: u32, value: &str) -> LoggedEvent {
        row(
            "c1",
            &format!(
                r#"{{"type":"card_edit","card_id":"{card}","item":{item},"value":"{value}"}}"#
            ),
        )
    }

    fn launch() -> Value {
        serde_json::json!({"card": "launch", "kind": "checklist", "title": "Launch",
            "items": ["Write docs", {"text": "Ship", "done": true}]})
    }

    #[test]
    fn a_pinned_card_is_revised_by_an_update_and_leaves_on_unpin() {
        let mut events = call("t1", CARD_PIN, launch());
        events.extend(call(
            "t2",
            CARD_UPDATE,
            serde_json::json!({"card": "launch",
            "kind": "status", "title": "Launch", "state": "On track", "line": "Docs next"}),
        ));
        let cards = fold_board(events.clone());
        assert_eq!(cards.len(), 1);
        assert_eq!(
            (cards[0].revision, cards[0].state.as_str()),
            (2, "On track")
        );
        events.extend(call(
            "t3",
            CARD_UNPIN,
            serde_json::json!({"card": "launch"}),
        ));
        assert!(fold_board(events).is_empty());
    }

    #[test]
    fn a_person_ticks_an_item_and_edits_a_cell_and_the_agent_hears_of_it() {
        let mut events = call("t1", CARD_PIN, launch());
        events.extend(call(
            "t2",
            CARD_PIN,
            serde_json::json!({"card": "budget", "kind": "table",
            "title": "Budget", "columns": ["Item", "Cost"], "rows": [["Venue", "100"]]}),
        ));
        events.push(edit("launch", 0, ITEM_DONE));
        events.push(edit("budget", board_cell_item(2, 0, 1), "120"));
        let cards = fold_board(events.clone());
        assert!(cards[0].items[0].done);
        assert_eq!(cards[1].rows[0][1], "120");
        let note = board_edit_note(events.clone()).unwrap();
        assert!(note.contains("ticked \"Write docs\""), "{note}");
        assert!(note.contains("set Cost in row 1 to \"120\""), "{note}");

        events.push(row(
            "c1",
            r#"{"type":"message_start","message_id":"a2","role":"assistant"}"#,
        ));
        assert_eq!(
            board_edit_note(events),
            None,
            "the agent has seen the edits"
        );
    }

    #[test]
    fn an_edit_out_of_range_or_for_another_conversation_changes_nothing() {
        let mut events = call("t1", CARD_PIN, launch());
        events.push(edit("launch", 9, ITEM_DONE));
        events.push(LoggedEvent {
            conversation_id: "c2".into(),
            ..edit("launch", 0, ITEM_DONE)
        });
        assert!(!fold_board(events.clone())[0].items[0].done);
        assert_eq!(board_edit_note(events), None);
    }

    #[test]
    fn a_card_without_a_known_kind_or_a_title_is_not_pinned() {
        let events = call(
            "t1",
            CARD_PIN,
            serde_json::json!({"card": "x", "kind": "chart", "title": "X"}),
        );
        assert!(fold_board(events).is_empty());
    }
}
