use serde_json::{json, Value};
use whelk_core::board::{
    card_content, card_id, is_card_tool, BoardFold, CARD_PIN, CARD_UNPIN, CARD_UPDATE,
};

use crate::session::{LoggedEvent, Session};

pub fn owns(name: &str) -> bool {
    is_card_tool(name)
}

pub fn tools_json() -> Vec<Value> {
    let content = json!({
        "card": {"type": "string", "description": "A short id for the card, such as launch-status."},
        "kind": {"type": "string", "enum": ["status", "checklist", "table"]},
        "title": {"type": "string"},
        "state": {"type": "string", "description": "For a status card: the state, such as On track."},
        "line": {"type": "string", "description": "For a status card: one line of detail."},
        "items": {"type": "array", "description": "For a checklist: each item, as text or {text, done}.",
            "items": {}},
        "columns": {"type": "array", "items": {"type": "string"}, "description": "For a table."},
        "rows": {"type": "array", "items": {"type": "array", "items": {"type": "string"}},
            "description": "For a table: each row, one string for each column."},
    });
    let tool = |name: &str, description: &str, properties: Value, required: Value| {
        json!({"type": "function", "function": {"name": name, "description": description,
            "parameters": {"type": "object", "properties": properties, "required": required}}})
    };
    vec![
        tool(
            CARD_PIN,
            "Pin a card to the project board: a status, a checklist or a table that the person \
             keeps. Use it for information that must stay current across sessions.",
            content.clone(),
            json!(["card", "kind", "title"]),
        ),
        tool(
            CARD_UPDATE,
            "Replace the content of a card that you pinned. Send the full new content. \
             The record keeps each revision.",
            content,
            json!(["card", "kind", "title"]),
        ),
        tool(
            CARD_UNPIN,
            "Remove a card that you pinned from the project board.",
            json!({"card": {"type": "string"}}),
            json!(["card"]),
        ),
    ]
}

pub fn run(session: &Session, name: &str, args: &Value) -> Result<String, String> {
    answer(&session.log_since(0), name, args)
}

pub fn answer(log: &[LoggedEvent], name: &str, args: &Value) -> Result<String, String> {
    let mut fold = BoardFold::default();
    for logged in log {
        fold.apply("", &logged.event);
    }
    let id = card_id(args)
        .ok_or_else(|| format!("{name} needs a card id. Send the call again with \"card\"."))?;
    let found = fold.cards().iter().find(|it| it.card_id == id);
    match (name, found) {
        (CARD_PIN, Some(_)) => Err(format!(
            "A card with the id \"{id}\" is already on the board. Use card_update to revise it."
        )),
        (CARD_UPDATE | CARD_UNPIN, None) => Err(format!(
            "No card on the board has the id \"{id}\". Use card_pin to pin it first."
        )),
        (CARD_UNPIN, Some(card)) => Ok(format!("Unpinned \"{}\".", card.title)),
        (_, found) => {
            let card = card_content("", args).ok_or_else(|| {
                "A card needs a kind (status, checklist or table) and a title.".to_string()
            })?;
            let revision = found.map_or(1, |it| it.revision + 1);
            Ok(format!("Pinned \"{}\", revision {revision}.", card.title))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use whelk_core::event::{
        MessageId, SessionEvent, ToolCallEnd, ToolCallId, ToolCallStart, ToolCallStatus,
        ToolCallUpdate,
    };

    fn called(id: &str, name: &str, args: Value) -> Vec<LoggedEvent> {
        let call = ToolCallId(id.to_string());
        let event = |event| LoggedEvent {
            seq: 0,
            at: 1,
            event,
        };
        vec![
            event(SessionEvent::ToolCallStart(ToolCallStart {
                tool_call_id: call.clone(),
                message_id: MessageId("a1".to_string()),
                name: name.to_string(),
                source: None,
                access: None,
            })),
            event(SessionEvent::ToolCallUpdate(ToolCallUpdate {
                tool_call_id: call.clone(),
                arguments_fragment: args.to_string(),
            })),
            event(SessionEvent::ToolCallEnd(ToolCallEnd {
                tool_call_id: call,
                status: ToolCallStatus::Completed,
                result: None,
                parts: None,
                model_view: None,
            })),
        ]
    }

    #[test]
    fn the_agent_pins_updates_and_unpins_a_card() {
        let card = json!({"card": "launch", "kind": "status", "title": "Launch", "state": "Late"});
        assert_eq!(
            answer(&[], CARD_PIN, &card).unwrap(),
            "Pinned \"Launch\", revision 1."
        );
        assert!(
            answer(&[], CARD_UPDATE, &card).is_err(),
            "nothing to update yet"
        );
        let log = called("t1", CARD_PIN, card.clone());
        assert!(
            answer(&log, CARD_PIN, &card).is_err(),
            "a pin never replaces a card"
        );
        assert!(answer(&log, CARD_UPDATE, &card)
            .unwrap()
            .ends_with("revision 2."));
        assert_eq!(
            answer(&log, CARD_UNPIN, &json!({"card": "launch"})).unwrap(),
            "Unpinned \"Launch\"."
        );
        let bad = json!({"card": "x", "kind": "chart", "title": "X"});
        assert!(answer(&[], CARD_PIN, &bad).is_err());
    }
}
