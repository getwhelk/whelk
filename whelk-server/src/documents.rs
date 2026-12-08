use serde_json::{json, Value};
use whelk_core::doc_artifact::{
    document_call, DocumentArtifact, DocumentFold, DOCUMENT_LIST, DOCUMENT_READ, DOCUMENT_WRITE,
};

use crate::session::{LoggedEvent, Session};

pub fn owns(name: &str) -> bool {
    matches!(name, DOCUMENT_WRITE | DOCUMENT_READ | DOCUMENT_LIST)
}

pub fn writes(name: &str) -> bool {
    name == DOCUMENT_WRITE
}

pub fn tools_json() -> Vec<Value> {
    let tool = |name: &str, description: &str, properties: Value, required: Value| {
        json!({
            "type": "function",
            "function": {
                "name": name,
                "description": description,
                "parameters": {"type": "object", "properties": properties, "required": required},
            }
        })
    };
    let id = json!({"type": "string", "description": "The document id. document_list gives it."});
    vec![
        tool(
            DOCUMENT_WRITE,
            "Write a Markdown document, such as a report or a plan, that the person keeps. \
             To revise a document, write it again with the same document id and the full new text. \
             The record keeps each revision.",
            json!({
                "document": id,
                "title": {"type": "string", "description": "The title of the document."},
                "markdown": {"type": "string", "description": "The full text, in Markdown."},
            }),
            json!(["title", "markdown"]),
        ),
        tool(
            DOCUMENT_READ,
            "Read a document of this session. Give a revision number to read an earlier revision.",
            json!({"document": id, "revision": {"type": "integer", "minimum": 1}}),
            json!(["document"]),
        ),
        tool(
            DOCUMENT_LIST,
            "List the documents of this session, with the id, title and revision count of each.",
            json!({}),
            json!([]),
        ),
    ]
}

pub fn run(session: &Session, name: &str, args: &Value) -> Result<String, String> {
    answer(&session.log_since(0), name, args)
}

pub fn answer(log: &[LoggedEvent], name: &str, args: &Value) -> Result<String, String> {
    let documents = fold(log);
    match name {
        DOCUMENT_WRITE => write(&documents, args),
        DOCUMENT_READ => read(&documents, args),
        _ => Ok(list(&documents)),
    }
}

fn fold(log: &[LoggedEvent]) -> Vec<DocumentArtifact> {
    let mut fold = DocumentFold::default();
    for logged in log {
        fold.apply("", logged.at, &logged.event);
    }
    fold.documents()
}

fn write(documents: &[DocumentArtifact], args: &Value) -> Result<String, String> {
    let call = document_call(DOCUMENT_WRITE.to_string(), args.to_string()).ok_or_else(|| {
        "document_write needs a title and the full text in markdown. Send the call again with both."
            .to_string()
    })?;
    let revision = documents
        .iter()
        .find(|it| it.document_id == call.document_id)
        .map_or(1, |it| it.revisions.len() + 1);
    Ok(format!(
        "Saved revision {revision} of \"{}\" (document id {}).",
        call.title, call.document_id
    ))
}

fn read(documents: &[DocumentArtifact], args: &Value) -> Result<String, String> {
    let id = args
        .get("document")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let document = documents
        .iter()
        .find(|it| it.document_id == id)
        .ok_or_else(|| {
            format!("No document has the id \"{id}\". Call document_list to see the ids.")
        })?;
    let count = document.revisions.len();
    let wanted = args
        .get("revision")
        .and_then(Value::as_u64)
        .map_or(count, |it| it as usize);
    let revision = wanted
        .checked_sub(1)
        .and_then(|index| document.revisions.get(index))
        .ok_or_else(|| format!("\"{}\" has revisions 1 to {count}.", document.title))?;
    Ok(format!(
        "# {} (revision {wanted} of {count})\n\n{}",
        revision.title, revision.markdown
    ))
}

fn list(documents: &[DocumentArtifact]) -> String {
    if documents.is_empty() {
        return "This session has no documents yet.".to_string();
    }
    documents
        .iter()
        .map(|it| {
            format!(
                "{}: \"{}\", {} revision(s)",
                it.document_id,
                it.title,
                it.revisions.len()
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use whelk_core::event::{
        MessageId, SessionEvent, ToolCallEnd, ToolCallId, ToolCallStart, ToolCallStatus,
        ToolCallUpdate,
    };

    fn written(id: &str, args: Value) -> Vec<LoggedEvent> {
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
                name: DOCUMENT_WRITE.to_string(),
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
    fn the_agent_writes_revises_lists_and_reads_its_documents() {
        let first = json!({"title": "Plan", "markdown": "one"});
        let mut log = written("t1", first.clone());
        assert_eq!(
            answer(&[], DOCUMENT_WRITE, &first).unwrap(),
            "Saved revision 1 of \"Plan\" (document id plan)."
        );
        let second = json!({"document": "plan", "title": "Plan", "markdown": "two"});
        assert!(answer(&log, DOCUMENT_WRITE, &second)
            .unwrap()
            .contains("revision 2"));
        log.extend(written("t2", second));

        assert_eq!(
            answer(&log, DOCUMENT_LIST, &json!({})).unwrap(),
            "plan: \"Plan\", 2 revision(s)"
        );
        let latest = answer(&log, DOCUMENT_READ, &json!({"document": "plan"})).unwrap();
        assert!(
            latest.ends_with("two") && latest.contains("revision 2 of 2"),
            "{latest}"
        );
        let earlier = answer(
            &log,
            DOCUMENT_READ,
            &json!({"document": "plan", "revision": 1}),
        );
        assert!(earlier.unwrap().ends_with("one"));
        assert!(answer(
            &log,
            DOCUMENT_READ,
            &json!({"document": "plan", "revision": 3})
        )
        .is_err());
        assert!(answer(&log, DOCUMENT_READ, &json!({"document": "nope"})).is_err());
        assert!(answer(&log, DOCUMENT_WRITE, &json!({"title": "No text"})).is_err());
    }
}
