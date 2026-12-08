use std::collections::HashMap;

use crate::artifact::LoggedEvent;
use crate::diff::{PatchLine, PatchLineKind};
use crate::event::{SessionEvent, ToolCallStatus};

pub const DOCUMENT_WRITE: &str = "document_write";
pub const DOCUMENT_READ: &str = "document_read";
pub const DOCUMENT_LIST: &str = "document_list";

const DIFF_CELLS: usize = 4_000_000;

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct DocumentCall {
    pub document_id: String,
    pub title: String,
    pub markdown: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct DocumentRevision {
    pub title: String,
    pub markdown: String,
    pub message_id: String,
    pub tool_call_id: String,
    pub created_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct DocumentArtifact {
    pub conversation_id: String,
    pub document_id: String,
    pub title: String,
    pub revisions: Vec<DocumentRevision>,
}

#[uniffi::export]
pub fn document_call(name: String, arguments: String) -> Option<DocumentCall> {
    if name != DOCUMENT_WRITE {
        return None;
    }
    let args: serde_json::Value = serde_json::from_str(&arguments).ok()?;
    let text = |key: &str| args.get(key).and_then(|it| it.as_str()).map(str::trim);
    let title = text("title").filter(|it| !it.is_empty())?.to_string();
    let markdown = args.get("markdown")?.as_str()?.to_string();
    let document_id = text("document")
        .filter(|it| !it.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| slug(&title));
    Some(DocumentCall {
        document_id,
        title,
        markdown,
    })
}

pub fn slug(title: &str) -> String {
    let words: Vec<String> = title
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
        .collect();
    if words.is_empty() {
        "document".to_string()
    } else {
        words.join("-")
    }
}

#[derive(Default)]
pub struct DocumentFold {
    calls: HashMap<String, (String, String, String, i64)>,
    documents: Vec<DocumentArtifact>,
}

impl DocumentFold {
    pub fn apply(&mut self, conversation_id: &str, at_ms: i64, event: &SessionEvent) {
        match event {
            SessionEvent::ToolCallStart(start) if start.name == DOCUMENT_WRITE => {
                self.calls.insert(
                    start.tool_call_id.0.clone(),
                    (
                        conversation_id.to_string(),
                        start.message_id.0.clone(),
                        String::new(),
                        at_ms,
                    ),
                );
            }
            SessionEvent::ToolCallUpdate(update) => {
                if let Some(call) = self.calls.get_mut(&update.tool_call_id.0) {
                    call.2.push_str(&update.arguments_fragment);
                }
            }
            SessionEvent::ToolCallEnd(end) => {
                let Some((conversation, message, arguments, at)) =
                    self.calls.remove(&end.tool_call_id.0)
                else {
                    return;
                };
                if end.status != ToolCallStatus::Completed {
                    return;
                }
                if let Some(call) = document_call(DOCUMENT_WRITE.to_string(), arguments) {
                    self.add(conversation, call, message, end.tool_call_id.0.clone(), at);
                }
            }
            _ => {}
        }
    }

    fn add(
        &mut self,
        conversation_id: String,
        call: DocumentCall,
        message_id: String,
        tool_call_id: String,
        created_at_ms: i64,
    ) {
        let revision = DocumentRevision {
            title: call.title.clone(),
            markdown: call.markdown,
            message_id,
            tool_call_id,
            created_at_ms,
        };
        let found = self
            .documents
            .iter_mut()
            .find(|it| it.conversation_id == conversation_id && it.document_id == call.document_id);
        match found {
            Some(document) => {
                document.title = call.title;
                document.revisions.push(revision);
            }
            None => self.documents.push(DocumentArtifact {
                conversation_id,
                document_id: call.document_id,
                title: call.title,
                revisions: vec![revision],
            }),
        }
    }

    pub fn documents(self) -> Vec<DocumentArtifact> {
        self.documents
    }
}

pub fn calls_in(messages: &[crate::projection::TranscriptMessage]) -> Vec<DocumentCall> {
    messages
        .iter()
        .flat_map(|message| &message.segments)
        .filter_map(|segment| match segment {
            crate::projection::Segment::ToolCall(call)
                if call.status == Some(ToolCallStatus::Completed) =>
            {
                document_call(call.name.clone(), call.arguments.clone())
            }
            _ => None,
        })
        .fold(Vec::new(), |mut calls: Vec<DocumentCall>, call| {
            calls.retain(|it| it.document_id != call.document_id);
            calls.push(call);
            calls
        })
}

#[uniffi::export]
pub fn fold_documents(events: Vec<LoggedEvent>) -> Vec<DocumentArtifact> {
    let mut fold = DocumentFold::default();
    for row in &events {
        if let Ok(event) = serde_json::from_str::<SessionEvent>(&row.event_json) {
            fold.apply(&row.conversation_id, row.timestamp_ms, &event);
        }
    }
    let mut documents = fold.documents();
    documents.sort_by_key(|it| {
        std::cmp::Reverse(it.revisions.last().map_or(0, |last| last.created_at_ms))
    });
    documents
}

#[uniffi::export]
pub fn document_diff(old: String, new: String) -> Vec<PatchLine> {
    let a: Vec<&str> = old.lines().collect();
    let b: Vec<&str> = new.lines().collect();
    let line = |text: &str, kind| PatchLine {
        text: text.to_string(),
        kind,
    };
    if a.len() * b.len() > DIFF_CELLS {
        let removed = a.iter().map(|it| line(it, PatchLineKind::Deletion));
        return removed
            .chain(b.iter().map(|it| line(it, PatchLineKind::Addition)))
            .collect();
    }
    let mut lengths = vec![vec![0u32; b.len() + 1]; a.len() + 1];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            lengths[i][j] = if a[i] == b[j] {
                lengths[i + 1][j + 1] + 1
            } else {
                lengths[i + 1][j].max(lengths[i][j + 1])
            };
        }
    }
    let (mut i, mut j, mut lines) = (0, 0, Vec::new());
    while i < a.len() || j < b.len() {
        if i < a.len() && j < b.len() && a[i] == b[j] {
            lines.push(line(a[i], PatchLineKind::Context));
            (i, j) = (i + 1, j + 1);
        } else if j < b.len() && (i == a.len() || lengths[i][j + 1] >= lengths[i + 1][j]) {
            lines.push(line(b[j], PatchLineKind::Addition));
            j += 1;
        } else {
            lines.push(line(a[i], PatchLineKind::Deletion));
            i += 1;
        }
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(at: i64, json: &str) -> LoggedEvent {
        LoggedEvent {
            conversation_id: "c1".to_string(),
            timestamp_ms: at,
            event_json: json.to_string(),
        }
    }

    fn write(at: i64, call: &str, args: &str, status: &str) -> Vec<LoggedEvent> {
        let fragment = serde_json::to_string(args).unwrap();
        vec![
            row(
                at,
                &format!(
                    r#"{{"type":"tool_call_start","tool_call_id":"{call}","message_id":"a{at}","name":"document_write"}}"#
                ),
            ),
            row(
                at,
                &format!(
                    r#"{{"type":"tool_call_update","tool_call_id":"{call}","arguments_fragment":{fragment}}}"#
                ),
            ),
            row(
                at,
                &format!(
                    r#"{{"type":"tool_call_end","tool_call_id":"{call}","status":"{status}"}}"#
                ),
            ),
        ]
    }

    #[test]
    fn each_completed_write_is_a_revision_and_earlier_ones_stay_readable() {
        let mut events = write(
            1,
            "t1",
            r##"{"title":"Trip plan","markdown":"# Day one"}"##,
            "completed",
        );
        events.extend(write(
            2,
            "t2",
            r##"{"title":"Trip plan","markdown":"# Day one\nPorto"}"##,
            "completed",
        ));
        events.extend(write(
            3,
            "t3",
            r##"{"title":"Trip plan","markdown":"lost"}"##,
            "failed",
        ));
        let documents = fold_documents(events);
        assert_eq!(documents.len(), 1);
        let plan = &documents[0];
        assert_eq!(plan.document_id, "trip-plan");
        assert_eq!(plan.revisions.len(), 2, "a failed write is no revision");
        assert_eq!(plan.revisions[0].markdown, "# Day one");
        assert_eq!(plan.revisions[1].message_id, "a2");
    }

    #[test]
    fn a_named_document_keeps_its_id_when_its_title_changes() {
        let mut events = write(
            1,
            "t1",
            r#"{"document":"plan","title":"Plan","markdown":"a"}"#,
            "completed",
        );
        events.extend(write(
            2,
            "t2",
            r#"{"document":"plan","title":"Final plan","markdown":"b"}"#,
            "completed",
        ));
        let documents = fold_documents(events);
        assert_eq!(documents.len(), 1);
        assert_eq!(documents[0].title, "Final plan");
    }

    #[test]
    fn a_call_without_a_title_or_markdown_is_no_document() {
        assert_eq!(
            document_call(DOCUMENT_WRITE.into(), r#"{"markdown":"x"}"#.into()),
            None
        );
        assert_eq!(
            document_call(DOCUMENT_WRITE.into(), r#"{"title":"x"}"#.into()),
            None
        );
        assert_eq!(
            document_call("write_file".into(), r#"{"title":"x","markdown":""}"#.into()),
            None
        );
    }

    #[test]
    fn the_diff_marks_added_and_removed_lines_in_order() {
        let lines = document_diff("a\nb\nc".into(), "a\nc\nd".into());
        let kinds: Vec<(String, PatchLineKind)> = lines
            .into_iter()
            .map(|line| (line.text, line.kind))
            .collect();
        assert_eq!(
            kinds,
            vec![
                ("a".to_string(), PatchLineKind::Context),
                ("b".to_string(), PatchLineKind::Deletion),
                ("c".to_string(), PatchLineKind::Context),
                ("d".to_string(), PatchLineKind::Addition),
            ]
        );
    }

    #[test]
    fn a_diff_past_the_cell_limit_removes_the_old_text_and_adds_the_new() {
        let old: Vec<String> = (0..2001).map(|n| format!("same {n}")).collect();
        let mut new = old.clone();
        new.push("added".to_string());
        let lines = document_diff(old.join("\n"), new.join("\n"));
        assert_eq!(lines.len(), old.len() + new.len());
        assert!(lines[..old.len()]
            .iter()
            .all(|line| line.kind == PatchLineKind::Deletion));
        assert!(lines[old.len()..]
            .iter()
            .all(|line| line.kind == PatchLineKind::Addition));
        assert_eq!(lines.last().map(|line| line.text.as_str()), Some("added"));
    }
}
