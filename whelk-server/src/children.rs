use std::collections::HashSet;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;
use tokio::sync::Semaphore;
use whelk_core::event::{
    ChildSessionEnd, ChildSessionStart, SessionEvent, ToolCallId, ToolCallStatus, TurnAccepted,
};

use crate::session::Session;

pub const TOOL: &str = "delegate";
pub const MAX_CHILDREN: usize = 8;
pub const TIMEOUT: Duration = Duration::from_secs(2 * 60 * 60);
const DEFAULT_ROUNDS: usize = 12;
const ANSWER_BYTES: usize = 16 * 1024;
const ABORT_POLL: Duration = Duration::from_millis(250);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChildSpec {
    pub prompt: String,
    pub tools: Vec<String>,
    pub rounds: usize,
    pub tokens: Option<u64>,
}

pub fn tool_json() -> Value {
    serde_json::json!({
        "type": "function",
        "function": {
            "name": TOOL,
            "description": format!(
                "Start up to {MAX_CHILDREN} child sessions that work in parallel, and wait for each final answer. \
                 Each child starts with no history: give it a complete prompt. \
                 A child may use only the tools you name for it, and only tools you have. \
                 A child cannot start children of its own. \
                 Use it for independent work, such as audits, reviews or searches."
            ),
            "parameters": {
                "type": "object",
                "properties": {
                    "children": {
                        "type": "array",
                        "minItems": 1,
                        "maxItems": MAX_CHILDREN,
                        "items": {
                            "type": "object",
                            "properties": {
                                "prompt": { "type": "string", "description": "The whole task for the child." },
                                "tools": {
                                    "type": "array",
                                    "items": { "type": "string" },
                                    "description": "The tool names the child may use. An empty list gives it no tools."
                                },
                                "max_rounds": { "type": "integer", "minimum": 1, "description": "The most model rounds the child may take." },
                                "max_tokens": { "type": "integer", "minimum": 1, "description": "The most prompt and completion tokens the child may use over every round." }
                            },
                            "required": ["prompt", "tools"]
                        }
                    }
                },
                "required": ["children"]
            }
        }
    })
}

pub fn parse(
    args: &Value,
    offered: &HashSet<String>,
    parent_rounds: usize,
) -> Result<Vec<ChildSpec>, String> {
    let Some(rows) = args.get("children").and_then(Value::as_array) else {
        return Err(format!(
            "{TOOL} needs a `children` array. Send one object for each child, with a `prompt` and a `tools` list."
        ));
    };
    if rows.is_empty() || rows.len() > MAX_CHILDREN {
        return Err(format!(
            "{TOOL} takes 1 to {MAX_CHILDREN} children, and this call named {}. Split the work into at most {MAX_CHILDREN} parts.",
            rows.len()
        ));
    }
    rows.iter()
        .enumerate()
        .map(|(index, row)| {
            child_spec(&format!("child {}", index + 1), row, offered, parent_rounds)
        })
        .collect()
}

pub(crate) fn child_spec(
    label: &str,
    row: &Value,
    offered: &HashSet<String>,
    parent_rounds: usize,
) -> Result<ChildSpec, String> {
    let prompt = row
        .get("prompt")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .ok_or_else(|| format!("{label} has no `prompt`. Give it its whole task."))?;
    let Some(names) = row.get("tools").and_then(Value::as_array) else {
        return Err(format!(
            "{label} has no `tools` list. Name the tools it may use, or send an empty list."
        ));
    };
    let mut tools = Vec::new();
    for name in names {
        let Some(name) = name.as_str() else {
            return Err(format!("{label} names a tool that is not a string."));
        };
        if name == TOOL {
            return Err(format!(
                "{label} names `{TOOL}`, and a child cannot start children of its own. Remove it from the list."
            ));
        }
        if !offered.contains(name) {
            return Err(format!(
                "{label} names `{name}`, which this session does not have. A child may use only tools this session has."
            ));
        }
        if !tools.iter().any(|t| t == name) {
            tools.push(name.to_string());
        }
    }
    let rounds = row
        .get("max_rounds")
        .and_then(Value::as_u64)
        .map_or(DEFAULT_ROUNDS, |n| n as usize)
        .clamp(1, parent_rounds.max(1));
    let tokens = row
        .get("max_tokens")
        .and_then(Value::as_u64)
        .filter(|n| *n > 0);
    Ok(ChildSpec {
        prompt: prompt.to_string(),
        tools,
        rounds,
        tokens,
    })
}

pub fn concurrency(slots: Option<usize>, max_turns: usize, children: usize) -> usize {
    slots
        .unwrap_or(max_turns)
        .min(max_turns)
        .min(children)
        .max(1)
}

pub(crate) struct Outcome {
    pub status: ToolCallStatus,
    pub answer: Option<String>,
    pub reason: Option<String>,
}

struct AbortOnDrop {
    children: Vec<Arc<Session>>,
    settled: bool,
}

impl AbortOnDrop {
    fn abort(&self) {
        for child in &self.children {
            child.aborted.store(true, Ordering::SeqCst);
            child.reject_pending_permissions();
        }
    }
}

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        if !self.settled {
            self.abort();
        }
    }
}

pub type Running<'a> =
    std::pin::Pin<Box<dyn std::future::Future<Output = Result<String, String>> + Send + 'a>>;

pub fn run<'a>(
    parent: &'a Arc<Session>,
    tool_call_id: &'a str,
    args: &'a Value,
    offered: HashSet<String>,
    connectors: Option<HashSet<String>>,
) -> Running<'a> {
    Box::pin(start(parent, tool_call_id, args, offered, connectors))
}

async fn start(
    parent: &Arc<Session>,
    tool_call_id: &str,
    args: &Value,
    offered: HashSet<String>,
    connectors: Option<HashSet<String>>,
) -> Result<String, String> {
    let specs = parse(args, &offered, parent.tool_rounds())?;
    let fan = fan_out(parent, tool_call_id, &specs, connectors).await?;
    Ok(merged(&fan.children, &fan.outcomes, fan.bound))
}

/// The result of a fan-out: the spawned children, each child's outcome in the
/// same order as the specs, and the concurrency that was actually used.
pub(crate) struct FanOut {
    pub children: Vec<Arc<Session>>,
    pub outcomes: Vec<Option<Outcome>>,
    pub bound: usize,
}

/// Spawn one fresh child per spec, run each on its own context through the
/// same per-tool gate, and wait for every final answer. The `delegate` tool
/// and the `fleet` orchestrator both build on this, so neither re-rolls the
/// parallel machinery, the abort-on-drop guard, or the child-session events.
pub(crate) async fn fan_out(
    parent: &Arc<Session>,
    tool_call_id: &str,
    specs: &[ChildSpec],
    connectors: Option<HashSet<String>>,
) -> Result<FanOut, String> {
    let Some(state) = parent.child_host() else {
        return Err(
            "child sessions are not available in this session: only a top-level Work session on Whelk Server can start them."
                .to_string(),
        );
    };
    if !parent.can_start_children() {
        return Err(
            "child sessions are not available in a child session. Do the work in this session."
                .to_string(),
        );
    }
    let slots = crate::model::serving_slots(parent).await;
    let bound = concurrency(slots, state.config.max_concurrent_turns, specs.len());

    let mut inboxes = Vec::new();
    let children: Vec<Arc<Session>> = specs
        .iter()
        .map(|spec| {
            let (child, inbox) = state.sessions.create_child(parent);
            inboxes.push(inbox);
            child.set_child_host(&state);
            child.limit_as_child(
                parent,
                spec.tools.iter().cloned().collect(),
                connectors.clone(),
                spec.rounds,
                spec.tokens,
            );
            if parent.is_hosted() {
                child.mark_hosted();
            } else if parent.is_personal() {
                child.keep_personal();
            }
            parent.emit(SessionEvent::ChildSessionStart(ChildSessionStart {
                tool_call_id: ToolCallId(tool_call_id.to_string()),
                session_id: child.id.clone(),
                prompt: spec.prompt.clone(),
                tools: spec.tools.clone(),
            }));
            child
        })
        .collect();
    let mut guard = AbortOnDrop {
        children: children.clone(),
        settled: false,
    };

    let gate = Arc::new(Semaphore::new(bound));
    let mut running = tokio::task::JoinSet::new();
    for (index, ((child, spec), inbox)) in children.iter().zip(specs).zip(inboxes).enumerate() {
        let child = child.clone();
        let prompt = spec.prompt.clone();
        let gate = gate.clone();
        let turns = state.turn_semaphore.clone();
        let plugin_manager = state.plugin_manager.clone();
        running.spawn(async move {
            let slot = gate.acquire_owned().await;
            let outcome = drive(&child, prompt, &turns).await;
            drop(slot);
            tokio::spawn(crate::model::run_worker(
                child,
                inbox,
                turns,
                plugin_manager,
            ));
            (index, outcome)
        });
    }

    let mut outcomes: Vec<Option<Outcome>> = (0..children.len()).map(|_| None).collect();
    loop {
        tokio::select! {
            joined = running.join_next() => match joined {
                None => break,
                Some(Ok((index, outcome))) => {
                    parent.emit(SessionEvent::ChildSessionEnd(ChildSessionEnd {
                        session_id: children[index].id.clone(),
                        status: outcome.status,
                        answer: outcome.answer.clone(),
                    }));
                    outcomes[index] = Some(outcome);
                }
                Some(Err(_)) => {}
            },
            _ = tokio::time::sleep(ABORT_POLL) => {
                if parent.aborted.load(Ordering::SeqCst) {
                    guard.abort();
                }
            }
        }
    }
    guard.settled = true;
    Ok(FanOut {
        children,
        outcomes,
        bound,
    })
}

async fn drive(child: &Arc<Session>, prompt: String, turns: &Semaphore) -> Outcome {
    if child.aborted.load(Ordering::SeqCst) {
        return Outcome {
            status: ToolCallStatus::Cancelled,
            answer: None,
            reason: Some("It was cancelled before it started.".to_string()),
        };
    }
    child.push_user(prompt);
    child.emit(SessionEvent::TurnAccepted(TurnAccepted {
        model: Some(child.model()),
    }));
    crate::model::run_turn(child.clone(), turns).await;
    if child.aborted.load(Ordering::SeqCst) {
        return Outcome {
            status: ToolCallStatus::Cancelled,
            answer: None,
            reason: Some("It was cancelled.".to_string()),
        };
    }
    match child.final_answer() {
        Some(answer) => Outcome {
            status: ToolCallStatus::Completed,
            answer: Some(bounded(&answer)),
            reason: None,
        },
        None => Outcome {
            status: ToolCallStatus::Failed,
            answer: None,
            reason: Some(
                child
                    .last_error()
                    .unwrap_or_else(|| "It stopped without an answer.".to_string()),
            ),
        },
    }
}

fn bounded(answer: &str) -> String {
    if answer.len() <= ANSWER_BYTES {
        return answer.to_string();
    }
    let mut cut = ANSWER_BYTES;
    while !answer.is_char_boundary(cut) {
        cut -= 1;
    }
    format!(
        "{}\n[The answer was cut at {ANSWER_BYTES} bytes. Its whole text is in the child session.]",
        &answer[..cut]
    )
}

fn merged(children: &[Arc<Session>], outcomes: &[Option<Outcome>], bound: usize) -> String {
    let mut out = format!(
        "{} child sessions finished, with at most {bound} running at one time.\n",
        children.len()
    );
    for (number, (child, outcome)) in children.iter().zip(outcomes).enumerate() {
        let (word, body) = match outcome {
            Some(Outcome {
                status: ToolCallStatus::Completed,
                answer,
                ..
            }) => ("completed", answer.clone().unwrap_or_default()),
            Some(Outcome { status, reason, .. }) => (
                if *status == ToolCallStatus::Cancelled {
                    "cancelled"
                } else {
                    "failed"
                },
                reason.clone().unwrap_or_default(),
            ),
            None => ("failed", "Its task stopped before it reported.".to_string()),
        };
        out.push_str(&format!(
            "\n## Child {} ({}): {word}\n\n{}\n",
            number + 1,
            child.id,
            body.trim()
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn offered() -> HashSet<String> {
        ["read_file", "grep", "write_file"]
            .into_iter()
            .map(str::to_string)
            .collect()
    }

    #[test]
    fn a_child_takes_its_prompt_tools_and_budget() {
        let args = serde_json::json!({ "children": [
            { "prompt": " audit src ", "tools": ["read_file", "grep", "grep"], "max_rounds": 4, "max_tokens": 9000 },
            { "prompt": "audit docs", "tools": [] }
        ]});
        let specs = parse(&args, &offered(), 8).unwrap();
        assert_eq!(
            specs[0],
            ChildSpec {
                prompt: "audit src".to_string(),
                tools: vec!["read_file".to_string(), "grep".to_string()],
                rounds: 4,
                tokens: Some(9000),
            }
        );
        assert_eq!(
            specs[1].rounds, 8,
            "the default is held to the parent's rounds"
        );
        assert!(specs[1].tools.is_empty());
    }

    #[test]
    fn a_child_never_gets_more_rounds_than_its_parent() {
        let args = serde_json::json!({ "children": [
            { "prompt": "p", "tools": [], "max_rounds": 500 }
        ]});
        assert_eq!(parse(&args, &offered(), 20).unwrap()[0].rounds, 20);
    }

    #[test]
    fn a_tool_the_parent_lacks_is_refused_and_named() {
        let args = serde_json::json!({ "children": [
            { "prompt": "p", "tools": ["bash"] }
        ]});
        let why = parse(&args, &offered(), 8).unwrap_err();
        assert!(why.contains("`bash`"), "{why}");
    }

    #[test]
    fn a_child_cannot_be_given_the_tool_that_starts_children() {
        let mut offered = offered();
        offered.insert(TOOL.to_string());
        let args = serde_json::json!({ "children": [
            { "prompt": "p", "tools": [TOOL] }
        ]});
        assert!(parse(&args, &offered, 8).is_err());
    }

    #[test]
    fn too_many_or_no_children_are_refused() {
        let many: Vec<Value> = (0..=MAX_CHILDREN)
            .map(|_| serde_json::json!({ "prompt": "p", "tools": [] }))
            .collect();
        assert!(parse(&serde_json::json!({ "children": many }), &offered(), 8).is_err());
        assert!(parse(&serde_json::json!({ "children": [] }), &offered(), 8).is_err());
        assert!(parse(&serde_json::json!({}), &offered(), 8).is_err());
    }

    #[test]
    fn concurrency_is_held_to_the_engine_slots_and_the_server_turns() {
        assert_eq!(concurrency(Some(2), 4, 3), 2);
        assert_eq!(concurrency(Some(16), 4, 3), 3);
        assert_eq!(concurrency(None, 4, 8), 4);
        assert_eq!(concurrency(Some(0), 4, 3), 1);
    }

    #[test]
    fn a_long_answer_is_cut_on_a_character_boundary_and_says_so() {
        let answer = "é".repeat(ANSWER_BYTES);
        let cut = bounded(&answer);
        assert!(cut.contains("was cut"));
        assert!(cut.len() < answer.len());
    }
}
