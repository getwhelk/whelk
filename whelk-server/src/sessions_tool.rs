use std::collections::HashSet;
use std::sync::atomic::Ordering;
use std::sync::Arc;

use serde_json::{json, Value};
use whelk_core::event::{ChildSessionWaiting, SessionEvent};

use crate::session::Session;

pub const LIST: &str = "session_list";
pub const READ: &str = "session_read";
pub const SEND: &str = "session_send";
pub const DRAFT: &str = "session_draft";
pub const STOP: &str = "session_stop";
pub const ARCHIVE: &str = "session_archive";

const DEFAULT_EXCHANGES: usize = 6;
const MAX_EXCHANGES: usize = 20;
const EXCHANGE_BYTES: usize = 4 * 1024;
const ANSWER_BYTES: usize = 8 * 1024;

pub fn owns(name: &str) -> bool {
    matches!(name, LIST | READ | SEND | DRAFT | STOP | ARCHIVE)
}

pub fn mutates(name: &str) -> bool {
    matches!(name, SEND | DRAFT | STOP | ARCHIVE)
}

pub fn tools_json() -> Vec<Value> {
    let session = json!({
        "session": {
            "type": "string",
            "description": "The id of a session that you started.",
        }
    });
    let text = json!({
        "text": {
            "type": "string",
            "description": "The message to send.",
        }
    });
    let tool = |name: &str, description: &str, properties: Value, required: Value| {
        json!({"type": "function", "function": {"name": name, "description": description,
            "parameters": {"type": "object", "properties": properties, "required": required}}})
    };
    vec![
        tool(
            LIST,
            "List the sessions that you started. Each row gives the id, the status and the first \
             line of the task.",
            json!({}),
            json!([]),
        ),
        tool(
            READ,
            "Read the last exchanges of a session that you started. Use it to learn what the \
             session did before you send it a message.",
            json!({
                "session": session["session"].clone(),
                "exchanges": {
                    "type": "integer",
                    "minimum": 1,
                    "description": "The number of recent exchanges to read.",
                },
            }),
            json!(["session"]),
        ),
        tool(
            SEND,
            "Send a follow-up message to a session that you started. The session starts a new \
             turn with your message.",
            json!({
                "session": session["session"].clone(),
                "text": text["text"].clone(),
            }),
            json!(["session", "text"]),
        ),
        tool(
            DRAFT,
            "Save a draft message on a session that you started, without sending it. The person \
             can read the draft and send it later.",
            json!({
                "session": session["session"].clone(),
                "text": text["text"].clone(),
            }),
            json!(["session", "text"]),
        ),
        tool(
            STOP,
            "Stop a session that you started. The session cancels its current turn.",
            session.clone(),
            json!(["session"]),
        ),
        tool(
            ARCHIVE,
            "Archive a session that you started. The session leaves the list and its record goes \
             away.",
            session,
            json!(["session"]),
        ),
    ]
}

pub fn run(session: &Arc<Session>, name: &str, args: &Value) -> Result<String, String> {
    let Some(state) = session.child_host() else {
        return Err(
            "Only a top-level Work session on Whelk Server can manage other sessions.".to_string(),
        );
    };
    if name == LIST {
        return Ok(list(session, &state.sessions.children_of(&session.id)));
    }
    let target_id = args
        .get("session")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .ok_or_else(|| {
            format!("{name} needs a `session` id. Send the id of a session you started.")
        })?;
    let children = state.sessions.children_of(&session.id);
    let known = children.iter().any(|child| child.id == target_id);
    if let Some(why) = target_error(name, &session.id, target_id, known) {
        return Err(why);
    }
    let target = children
        .into_iter()
        .find(|child| child.id == target_id)
        .expect("a known target is in the caller's children");
    match name {
        READ => Ok(read(&target, exchanges_arg(args))),
        SEND => send(session, &target, text_arg(args, name)?),
        DRAFT => {
            target.set_child_draft(Some(text_arg(args, name)?));
            Ok(format!("Saved a draft for {}.", target.id))
        }
        STOP => {
            target.aborted.store(true, Ordering::SeqCst);
            target.reject_pending_permissions();
            drain_on_settle(session, &target, "cancelled", "You stopped the session.");
            Ok(format!("Stopped {}.", target.id))
        }
        ARCHIVE => {
            drain_on_settle(session, &target, "cancelled", "You archived the session.");
            state.sessions.remove(&target.id);
            Ok(format!("Archived {}.", target.id))
        }
        _ => Err(format!("{name} is not a session tool.")),
    }
}

fn target_error(name: &str, caller_id: &str, target_id: &str, known: bool) -> Option<String> {
    if target_id == caller_id {
        return Some(format!(
            "{name} cannot target your own session. Name a session that you started."
        ));
    }
    if !known {
        return Some(format!(
            "No session that you started has the id \"{target_id}\". Use {LIST} to see the sessions you started."
        ));
    }
    None
}

fn exchanges_arg(args: &Value) -> usize {
    args.get("exchanges")
        .and_then(Value::as_u64)
        .map_or(DEFAULT_EXCHANGES, |n| n as usize)
        .clamp(1, MAX_EXCHANGES)
}

fn text_arg(args: &Value, name: &str) -> Result<String, String> {
    args.get("text")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(str::to_string)
        .ok_or_else(|| format!("{name} needs a `text` message."))
}

fn send(parent: &Arc<Session>, target: &Arc<Session>, text: String) -> Result<String, String> {
    target.note_child_turn_queued();
    parent.child_batch_begin(&target.id);
    if !target.enqueue(text) {
        let _ = target.note_child_turn_done();
        if let Some(all) = parent.child_batch_finish(ChildOutcome {
            session_id: target.id.clone(),
            word: "failed",
            detail: "Its inbox was full, so the message did not reach it.".to_string(),
        }) {
            parent.enqueue(report(&all));
        }
        return Err(format!(
            "{} could not accept the message: its inbox is full. Wait for it to finish a turn, then try again.",
            target.id
        ));
    }
    Ok(format!("Sent your message to {}.", target.id))
}

fn list(parent: &Arc<Session>, children: &[Arc<Session>]) -> String {
    if children.is_empty() {
        return "You have not started any sessions yet. Use delegate to start one.".to_string();
    }
    let mut out = format!("You started {} sessions.\n", children.len());
    for child in children {
        let first_line = child
            .child_prompt()
            .unwrap_or_default()
            .lines()
            .next()
            .unwrap_or("")
            .trim()
            .to_string();
        out.push_str(&format!(
            "\n- {} ({}): {}",
            child.id,
            status_word(parent, child),
            first_line
        ));
        if child.child_draft().is_some() {
            out.push_str("\n  A draft is saved for this session.");
        }
    }
    out
}

fn status_word(parent: &Arc<Session>, child: &Arc<Session>) -> &'static str {
    if parent.child_batch_holds(&child.id) {
        return "working";
    }
    if child.aborted.load(Ordering::SeqCst) {
        return "cancelled";
    }
    if child.is_child_waiting() {
        return "waiting for you";
    }
    if child.turn_active() || child.is_looping() {
        return "working";
    }
    if child.final_answer().is_some() {
        return "done";
    }
    "idle"
}

fn read(target: &Arc<Session>, exchanges: usize) -> String {
    let rows = target.recent_exchanges(exchanges);
    let mut out = format!("The last exchanges of {}:\n", target.id);
    if rows.is_empty() {
        out.push_str("\nThis session has no exchanges yet.");
    }
    for (role, content) in rows {
        out.push_str(&format!(
            "\n## {}\n\n{}\n",
            role,
            bounded(&content, EXCHANGE_BYTES)
        ));
    }
    if let Some(draft) = target.child_draft() {
        out.push_str(&format!(
            "\n## draft\n\n{}\n",
            bounded(&draft, EXCHANGE_BYTES)
        ));
    }
    out
}

fn drain_on_settle(parent: &Arc<Session>, target: &Session, word: &'static str, detail: &str) {
    if let Some(all) = parent.child_batch_finish(ChildOutcome {
        session_id: target.id.clone(),
        word,
        detail: detail.to_string(),
    }) {
        parent.enqueue(report(&all));
    }
}

pub struct ChildOutcome {
    pub session_id: String,
    pub word: &'static str,
    pub detail: String,
}

#[derive(Default)]
pub struct ChildBatch {
    outstanding: HashSet<String>,
    finished: Vec<ChildOutcome>,
}

impl ChildBatch {
    pub fn begin(&mut self, child_id: &str) {
        if self.outstanding.is_empty() {
            self.finished.clear();
        }
        self.outstanding.insert(child_id.to_string());
    }

    pub fn holds(&self, child_id: &str) -> bool {
        self.outstanding.contains(child_id)
    }

    pub fn finish(&mut self, outcome: ChildOutcome) -> Option<Vec<ChildOutcome>> {
        if !self.outstanding.remove(&outcome.session_id) {
            return None;
        }
        self.finished.push(outcome);
        self.outstanding
            .is_empty()
            .then(|| std::mem::take(&mut self.finished))
    }
}

pub fn after_child_turn(child: &Arc<Session>) {
    if !child.note_child_turn_done() {
        return;
    }
    let outcome = outcome_of(child);
    report_to_parent(child, outcome);
}

pub fn set_child_waiting(child: &Arc<Session>, waiting: bool) {
    if child.parent_id.is_none() {
        return;
    }
    if child.child_waiting_swap(waiting) == waiting {
        return;
    }
    if let Some(parent) = parent_of(child) {
        parent.emit(SessionEvent::ChildSessionWaiting(ChildSessionWaiting {
            session_id: child.id.clone(),
            waiting,
        }));
    }
}

fn report_to_parent(child: &Arc<Session>, outcome: ChildOutcome) {
    if let Some(parent) = parent_of(child) {
        if let Some(all) = parent.child_batch_finish(outcome) {
            parent.enqueue(report(&all));
        }
    }
}

fn parent_of(child: &Arc<Session>) -> Option<Arc<Session>> {
    let parent_id = child.parent_id.clone()?;
    child.child_host()?.sessions.get(&parent_id)
}

fn outcome_of(child: &Arc<Session>) -> ChildOutcome {
    let (word, detail) = if child.aborted.load(Ordering::SeqCst) {
        ("cancelled", "The session stopped.".to_string())
    } else if let Some(answer) = child.final_answer() {
        ("done", bounded(&answer, ANSWER_BYTES))
    } else {
        (
            "failed",
            child
                .last_error()
                .unwrap_or_else(|| "The session stopped without an answer.".to_string()),
        )
    };
    ChildOutcome {
        session_id: child.id.clone(),
        word,
        detail,
    }
}

pub fn report(outcomes: &[ChildOutcome]) -> String {
    let mut out = format!(
        "{} sessions that you started finished. Each outcome is below.\n",
        outcomes.len()
    );
    for outcome in outcomes {
        out.push_str(&format!(
            "\n## {} ({})\n\n{}\n",
            outcome.session_id,
            outcome.word,
            outcome.detail.trim()
        ));
    }
    out
}

fn bounded(text: &str, limit: usize) -> String {
    if text.len() <= limit {
        return text.to_string();
    }
    let mut cut = limit;
    while !text.is_char_boundary(cut) {
        cut -= 1;
    }
    format!("{}\n[The text was cut at {limit} bytes.]", &text[..cut])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_batch_reports_once_when_the_last_session_settles() {
        let mut batch = ChildBatch::default();
        batch.begin("a");
        batch.begin("b");
        assert!(batch.holds("a"));
        let first = batch.finish(ChildOutcome {
            session_id: "a".to_string(),
            word: "done",
            detail: "a is done".to_string(),
        });
        assert!(first.is_none(), "the batch waits for every session");
        let last = batch
            .finish(ChildOutcome {
                session_id: "b".to_string(),
                word: "failed",
                detail: "b failed".to_string(),
            })
            .expect("the last session settles the batch");
        assert_eq!(last.len(), 2);
        assert_eq!(last[0].session_id, "a");
        assert_eq!(last[1].session_id, "b");
    }

    #[test]
    fn a_session_that_the_batch_does_not_hold_reports_nothing() {
        let mut batch = ChildBatch::default();
        batch.begin("a");
        assert!(batch
            .finish(ChildOutcome {
                session_id: "x".to_string(),
                word: "done",
                detail: String::new(),
            })
            .is_none());
    }

    #[test]
    fn the_report_lists_each_outcome() {
        let text = report(&[
            ChildOutcome {
                session_id: "ses_1".to_string(),
                word: "done",
                detail: "found it".to_string(),
            },
            ChildOutcome {
                session_id: "ses_2".to_string(),
                word: "failed",
                detail: "no server".to_string(),
            },
        ]);
        assert!(text.contains("2 sessions"));
        assert!(text.contains("ses_1 (done)"));
        assert!(text.contains("ses_2 (failed)"));
    }

    #[test]
    fn a_tool_refuses_to_target_the_caller() {
        let why = target_error(SEND, "ses_me", "ses_me", true).expect("self is refused");
        assert!(why.contains("your own session"), "{why}");
    }

    #[test]
    fn a_tool_refuses_a_session_the_caller_did_not_start() {
        let why = target_error(STOP, "ses_me", "ses_other", false).expect("unknown is refused");
        assert!(why.contains("ses_other"), "{why}");
        assert!(target_error(STOP, "ses_me", "ses_child", true).is_none());
    }

    #[test]
    fn owns_and_mutates_name_the_right_tools() {
        assert!(owns(LIST) && owns(ARCHIVE));
        assert!(!owns("delegate"));
        assert!(mutates(SEND) && mutates(STOP));
        assert!(!mutates(LIST) && !mutates(READ));
    }

    #[test]
    fn a_long_outcome_is_cut_on_a_character_boundary() {
        let big = "é".repeat(ANSWER_BYTES);
        let cut = bounded(&big, ANSWER_BYTES);
        assert!(cut.contains("was cut"));
        assert!(cut.len() < big.len() + 64);
    }
}
