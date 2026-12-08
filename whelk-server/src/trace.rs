use std::collections::HashMap;

use serde::Serialize;

use whelk_core::event::{
    ActionReversibility, Role, SessionEvent, StopReason, TokenUsage, ToolCallStatus,
};

use crate::session::LoggedEvent;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct DevTrace {
    pub session_id: String,
    pub turns: Vec<TraceTurn>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct TraceTurn {
    pub message_id: String,
    pub started_at_ms: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ended_at_ms: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub server: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stop_reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tokens: Option<TokenUsage>,
    pub tool_calls: Vec<TraceToolCall>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub errors: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub reverts: Vec<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct TraceToolCall {
    pub tool_call_id: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub connector: Option<String>,
    pub started_at_ms: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ended_at_ms: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rung: Option<String>,
    #[serde(skip_serializing_if = "is_false")]
    pub approval_requested: bool,
}

fn is_false(value: &bool) -> bool {
    !*value
}

fn status_word(status: ToolCallStatus) -> &'static str {
    match status {
        ToolCallStatus::Completed => "completed",
        ToolCallStatus::Failed => "failed",
        ToolCallStatus::Cancelled => "cancelled",
        ToolCallStatus::Unknown => "unknown",
    }
}

fn rung_word(reversibility: ActionReversibility) -> &'static str {
    match reversibility {
        ActionReversibility::Read => "read",
        ActionReversibility::ReversibleContained => "reversible_contained",
        ActionReversibility::ReversibleWide => "reversible_wide",
        ActionReversibility::HardToReverse => "hard_to_reverse",
        ActionReversibility::Never => "never",
        ActionReversibility::Unknown => "unknown",
    }
}

fn stop_reason_word(reason: StopReason) -> &'static str {
    match reason {
        StopReason::Natural => "natural",
        StopReason::Length => "length",
        StopReason::ToolUse => "tool_use",
        StopReason::Cancelled => "cancelled",
        StopReason::Error => "error",
        StopReason::Unknown => "unknown",
    }
}

pub fn fold(session_id: &str, log: &[LoggedEvent]) -> DevTrace {
    let mut turns: Vec<TraceTurn> = Vec::new();
    let mut turn_of_message: HashMap<String, usize> = HashMap::new();
    let mut tool_location: HashMap<String, (usize, usize)> = HashMap::new();
    // A permission card can be logged before or after the tool call it gates,
    // so hold each tool's rung and approval by id and apply it whenever the
    // call appears.
    let mut pending_rung: HashMap<String, Option<String>> = HashMap::new();

    for logged in log {
        let at = logged.at;
        match &logged.event {
            SessionEvent::MessageStart(message) if message.role == Role::Assistant => {
                let id = message.message_id.0.clone();
                turn_of_message.insert(id.clone(), turns.len());
                turns.push(TraceTurn {
                    message_id: id,
                    started_at_ms: at,
                    ended_at_ms: None,
                    model: message.model.clone(),
                    server: message.server.clone(),
                    stop_reason: None,
                    tokens: None,
                    tool_calls: Vec::new(),
                    errors: Vec::new(),
                    reverts: Vec::new(),
                });
            }
            SessionEvent::ToolCallStart(call) => {
                let Some(&turn_index) = turn_of_message.get(&call.message_id.0) else {
                    continue;
                };
                let turn = &mut turns[turn_index];
                tool_location.insert(
                    call.tool_call_id.0.clone(),
                    (turn_index, turn.tool_calls.len()),
                );
                let pending = pending_rung.remove(&call.tool_call_id.0);
                turn.tool_calls.push(TraceToolCall {
                    tool_call_id: call.tool_call_id.0.clone(),
                    name: call.name.clone(),
                    connector: call
                        .source
                        .as_ref()
                        .map(|source| source.connector_id.clone()),
                    started_at_ms: at,
                    ended_at_ms: None,
                    duration_ms: None,
                    status: None,
                    rung: pending.as_ref().and_then(|rung| rung.clone()),
                    approval_requested: pending.is_some(),
                });
            }
            SessionEvent::ToolCallEnd(end) => {
                let Some(&(turn_index, tool_index)) = tool_location.get(&end.tool_call_id.0) else {
                    continue;
                };
                let call = &mut turns[turn_index].tool_calls[tool_index];
                call.ended_at_ms = Some(at);
                call.duration_ms = Some(at - call.started_at_ms);
                call.status = Some(status_word(end.status).to_string());
            }
            SessionEvent::MessageEnd(end) => {
                if let Some(&turn_index) = turn_of_message.get(&end.message_id.0) {
                    let turn = &mut turns[turn_index];
                    turn.ended_at_ms = Some(at);
                    turn.stop_reason = Some(stop_reason_word(end.stop_reason).to_string());
                    turn.tokens = end.usage.clone();
                }
            }
            SessionEvent::PermissionRequest(request) => {
                let Some(tool_call_id) = request.tool_call_id.as_ref() else {
                    continue;
                };
                let rung = request.reversibility.map(|r| rung_word(r).to_string());
                match tool_location.get(&tool_call_id.0) {
                    Some(&(turn_index, tool_index)) => {
                        let call = &mut turns[turn_index].tool_calls[tool_index];
                        call.rung = rung;
                        call.approval_requested = true;
                    }
                    None => {
                        pending_rung.insert(tool_call_id.0.clone(), rung);
                    }
                }
            }
            SessionEvent::HunkReverted(revert) => {
                if let Some(turn) = turns.last_mut() {
                    turn.reverts.push(revert.path.clone());
                }
            }
            SessionEvent::Error(error) => {
                if let Some(turn) = turns.last_mut() {
                    turn.errors.push(error.display_message());
                }
            }
            _ => {}
        }
    }

    DevTrace {
        session_id: session_id.to_string(),
        turns,
    }
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Metrics {
    pub sessions: usize,
    pub turns: usize,
    pub tool_calls: usize,
    pub errors: usize,
    pub prompt_tokens: i64,
    pub completion_tokens: i64,
    pub total_tokens: i64,
    pub tool_calls_by_name: std::collections::BTreeMap<String, usize>,
    pub tool_outcomes: std::collections::BTreeMap<String, usize>,
    pub turn_stop_reasons: std::collections::BTreeMap<String, usize>,
    pub schema_retries_by_backend: std::collections::BTreeMap<String, usize>,
}

pub fn metrics(traces: &[DevTrace]) -> Metrics {
    let mut m = Metrics {
        sessions: traces.len(),
        ..Metrics::default()
    };
    for trace in traces {
        m.turns += trace.turns.len();
        for turn in &trace.turns {
            m.errors += turn.errors.len();
            if let Some(reason) = &turn.stop_reason {
                *m.turn_stop_reasons.entry(reason.clone()).or_default() += 1;
            }
            if turn
                .errors
                .iter()
                .any(|error| error.contains(crate::model::SCHEMA_RETRY_NOTICE))
            {
                let backend = turn
                    .server
                    .clone()
                    .or_else(|| turn.model.clone())
                    .unwrap_or_else(|| "unknown".to_string());
                *m.schema_retries_by_backend.entry(backend).or_default() += 1;
            }
            if let Some(usage) = &turn.tokens {
                m.prompt_tokens += usage.prompt_tokens.unwrap_or(0);
                m.completion_tokens += usage.completion_tokens.unwrap_or(0);
                m.total_tokens += usage.total_tokens.unwrap_or(0);
            }
            for call in &turn.tool_calls {
                m.tool_calls += 1;
                *m.tool_calls_by_name.entry(call.name.clone()).or_default() += 1;
                if let Some(status) = &call.status {
                    *m.tool_outcomes.entry(status.clone()).or_default() += 1;
                }
            }
        }
    }
    m
}

pub const SETTING: &str = "WHELK_SERVER_DEV_TRACES";

pub fn enabled() -> bool {
    enabled_from(std::env::var(SETTING).ok())
}

pub fn enabled_from(value: Option<String>) -> bool {
    crate::config::flag_is_on(value.as_deref())
}

#[cfg(test)]
mod tests {
    use super::*;

    use whelk_core::event::{
        ErrorCode, ErrorReason, HunkReverted, MessageEnd, MessageStart, PermissionRequest,
        PermissionRequestId, SessionError, StopReason, ToolCallEnd, ToolCallId, ToolCallStart,
    };

    fn card(request_id: &str, tool_call_id: &str, rung: ActionReversibility) -> PermissionRequest {
        PermissionRequest {
            request_id: PermissionRequestId(request_id.to_string()),
            tool_call_id: Some(ToolCallId(tool_call_id.to_string())),
            title: "Allow write_file?".to_string(),
            detail: None,
            options: vec![],
            kind: Some("write_file".to_string()),
            patterns: None,
            always_scope: None,
            working_directory: None,
            agent: None,
            reversibility: Some(rung),
            anchor: None,
        }
    }

    fn tool_start(id: &str, message: &str, name: &str, at: i64) -> LoggedEvent {
        logged(
            at,
            at,
            SessionEvent::ToolCallStart(ToolCallStart {
                tool_call_id: ToolCallId(id.to_string()),
                message_id: whelk_core::event::MessageId(message.to_string()),
                name: name.to_string(),
                source: None,
                access: None,
            }),
        )
    }

    fn logged(seq: i64, at: i64, event: SessionEvent) -> LoggedEvent {
        LoggedEvent { seq, at, event }
    }

    fn assistant_start(id: &str, at: i64) -> LoggedEvent {
        logged(
            at,
            at,
            SessionEvent::MessageStart(MessageStart {
                message_id: whelk_core::event::MessageId(id.to_string()),
                role: Role::Assistant,
                model: Some("qwen".to_string()),
                server: Some("lmstudio".to_string()),
                supersedes: None,
                access: None,
            }),
        )
    }

    #[test]
    fn a_turn_folds_its_model_route_tool_calls_and_tokens() {
        let log = vec![
            assistant_start("a1", 100),
            logged(
                101,
                110,
                SessionEvent::ToolCallStart(ToolCallStart {
                    tool_call_id: whelk_core::event::ToolCallId("t1".to_string()),
                    message_id: whelk_core::event::MessageId("a1".to_string()),
                    name: "read_file".to_string(),
                    source: None,
                    access: None,
                }),
            ),
            logged(
                102,
                160,
                SessionEvent::ToolCallEnd(ToolCallEnd {
                    tool_call_id: whelk_core::event::ToolCallId("t1".to_string()),
                    status: ToolCallStatus::Completed,
                    result: None,
                    parts: None,
                    model_view: None,
                }),
            ),
            logged(
                103,
                200,
                SessionEvent::MessageEnd(MessageEnd {
                    message_id: whelk_core::event::MessageId("a1".to_string()),
                    stop_reason: StopReason::Natural,
                    usage: Some(TokenUsage {
                        prompt_tokens: Some(1200),
                        completion_tokens: Some(80),
                        total_tokens: Some(1280),
                    }),
                }),
            ),
        ];
        let trace = fold("ses_1", &log);
        assert_eq!(trace.turns.len(), 1);
        let turn = &trace.turns[0];
        assert_eq!(turn.model.as_deref(), Some("qwen"));
        assert_eq!(turn.server.as_deref(), Some("lmstudio"));
        assert_eq!(turn.started_at_ms, 100);
        assert_eq!(turn.ended_at_ms, Some(200));
        assert_eq!(turn.tool_calls.len(), 1);
        assert_eq!(turn.tool_calls[0].name, "read_file");
        assert_eq!(turn.tool_calls[0].duration_ms, Some(50));
        assert_eq!(turn.tool_calls[0].status.as_deref(), Some("completed"));
        assert_eq!(
            turn.tokens.as_ref().and_then(|u| u.total_tokens),
            Some(1280)
        );
    }

    #[test]
    fn a_tool_call_carries_its_rung_and_approval_whether_the_card_is_before_or_after() {
        // t1: the card is logged before the tool runs; t2: after.
        let log = vec![
            assistant_start("a1", 100),
            logged(
                101,
                105,
                SessionEvent::PermissionRequest(card(
                    "p1",
                    "t1",
                    ActionReversibility::ReversibleContained,
                )),
            ),
            tool_start("t1", "a1", "write_file", 110),
            tool_start("t2", "a1", "send_email", 120),
            logged(
                104,
                125,
                SessionEvent::PermissionRequest(card(
                    "p2",
                    "t2",
                    ActionReversibility::ReversibleWide,
                )),
            ),
        ];
        let trace = fold("ses_1", &log);
        let calls = &trace.turns[0].tool_calls;
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0].rung.as_deref(), Some("reversible_contained"));
        assert!(calls[0].approval_requested);
        assert_eq!(calls[1].rung.as_deref(), Some("reversible_wide"));
        assert!(calls[1].approval_requested);
    }

    #[test]
    fn a_revert_attaches_to_the_turn_in_flight() {
        let log = vec![
            assistant_start("a1", 100),
            logged(
                101,
                150,
                SessionEvent::HunkReverted(HunkReverted {
                    path: "src/main.rs".to_string(),
                    header: "@@ -1 +1 @@".to_string(),
                }),
            ),
        ];
        let trace = fold("ses_1", &log);
        assert_eq!(trace.turns[0].reverts, vec!["src/main.rs".to_string()]);
    }

    #[test]
    fn metrics_aggregate_turns_tool_calls_and_tokens_across_sessions() {
        let one = DevTrace {
            session_id: "s1".to_string(),
            turns: vec![TraceTurn {
                message_id: "a1".to_string(),
                started_at_ms: 0,
                ended_at_ms: Some(10),
                model: None,
                server: None,
                stop_reason: Some("natural".to_string()),
                tokens: Some(TokenUsage {
                    prompt_tokens: Some(100),
                    completion_tokens: Some(20),
                    total_tokens: Some(120),
                }),
                tool_calls: vec![TraceToolCall {
                    tool_call_id: "t1".to_string(),
                    name: "read_file".to_string(),
                    connector: None,
                    started_at_ms: 1,
                    ended_at_ms: Some(2),
                    duration_ms: Some(1),
                    status: Some("completed".to_string()),
                    rung: None,
                    approval_requested: false,
                }],
                errors: vec![],
                reverts: vec![],
            }],
        };
        let two = DevTrace {
            session_id: "s2".to_string(),
            turns: vec![TraceTurn {
                message_id: "a2".to_string(),
                started_at_ms: 0,
                ended_at_ms: Some(5),
                model: None,
                server: None,
                stop_reason: Some("natural".to_string()),
                tokens: Some(TokenUsage {
                    prompt_tokens: Some(50),
                    completion_tokens: Some(10),
                    total_tokens: Some(60),
                }),
                tool_calls: vec![TraceToolCall {
                    tool_call_id: "t2".to_string(),
                    name: "read_file".to_string(),
                    connector: None,
                    started_at_ms: 1,
                    ended_at_ms: Some(2),
                    duration_ms: Some(1),
                    status: Some("failed".to_string()),
                    rung: None,
                    approval_requested: false,
                }],
                errors: vec!["boom".to_string()],
                reverts: vec![],
            }],
        };
        let m = metrics(&[one, two]);
        assert_eq!(m.sessions, 2);
        assert_eq!(m.turns, 2);
        assert_eq!(m.tool_calls, 2);
        assert_eq!(m.errors, 1);
        assert_eq!(m.total_tokens, 180);
        assert_eq!(m.prompt_tokens, 150);
        assert_eq!(m.tool_calls_by_name.get("read_file"), Some(&2));
        assert_eq!(m.tool_outcomes.get("completed"), Some(&1));
        assert_eq!(m.tool_outcomes.get("failed"), Some(&1));
        assert_eq!(m.turn_stop_reasons.get("natural"), Some(&2));
    }

    #[test]
    fn a_schema_retry_counts_against_its_backend() {
        let turn = |server: &str, errors: Vec<String>| TraceTurn {
            message_id: "a".to_string(),
            started_at_ms: 0,
            ended_at_ms: Some(1),
            model: Some("qwen".to_string()),
            server: Some(server.to_string()),
            stop_reason: Some("tool_use".to_string()),
            tokens: None,
            tool_calls: vec![],
            errors,
            reverts: vec![],
        };
        let trace = DevTrace {
            session_id: "s".to_string(),
            turns: vec![
                turn(
                    "lmstudio",
                    vec![crate::model::SCHEMA_RETRY_NOTICE.to_string()],
                ),
                turn(
                    "lmstudio",
                    vec![crate::model::SCHEMA_RETRY_NOTICE.to_string()],
                ),
                turn("ollama", vec!["unrelated".to_string()]),
            ],
        };
        let m = metrics(&[trace]);
        assert_eq!(m.schema_retries_by_backend.get("lmstudio"), Some(&2));
        assert_eq!(m.schema_retries_by_backend.get("ollama"), None);
    }

    #[test]
    fn the_trace_endpoint_is_off_unless_the_switch_turns_it_on() {
        assert!(!enabled_from(None), "off by default");
        for off in ["0", "false", "no", "off", "", "  "] {
            assert!(!enabled_from(Some(off.to_string())), "{off:?} stays off");
        }
        for on in ["1", "true", "yes", "on", " ON "] {
            assert!(enabled_from(Some(on.to_string())), "{on:?} turns it on");
        }
    }

    #[test]
    fn an_error_attaches_to_the_turn_in_flight() {
        let log = vec![
            assistant_start("a1", 100),
            logged(
                101,
                120,
                SessionEvent::Error(SessionError {
                    code: ErrorCode::Server,
                    message: String::new(),
                    underlying: None,
                    message_id: None,
                    retry_after: None,
                    message_key: Some(ErrorReason::ConnectorOff),
                    message_args: Some(std::collections::BTreeMap::from([
                        ("connector".to_string(), "weather".to_string()),
                        ("name".to_string(), "Weather".to_string()),
                    ])),
                }),
            ),
        ];
        let trace = fold("ses_1", &log);
        assert_eq!(trace.turns.len(), 1);
        assert_eq!(trace.turns[0].errors.len(), 1);
        assert!(trace.turns[0].errors[0].contains("Weather"));
    }
}
