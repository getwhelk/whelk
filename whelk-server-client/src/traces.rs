use serde_json::Value;

use crate::{get, probe_agent, HubStreamEnd};

/// A run trace read from the server, the client side of GET
/// /session/:id/trace. It folds the session log into turns and tool calls, so
/// the Terminal and the Linux client can show what a run did (WHK-1190).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunTrace {
    pub session_id: String,
    pub turns: Vec<TraceTurn>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TraceTurn {
    pub model: Option<String>,
    pub server: Option<String>,
    pub stop_reason: Option<String>,
    pub total_tokens: Option<i64>,
    pub tool_calls: Vec<TraceToolCall>,
    pub errors: Vec<String>,
    pub reverts: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TraceToolCall {
    pub name: String,
    pub connector: Option<String>,
    pub duration_ms: Option<i64>,
    pub status: Option<String>,
    pub rung: Option<String>,
    pub approval_requested: bool,
}

fn string_list(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

fn parse_tool_call(value: &Value) -> Option<TraceToolCall> {
    let name = value.get("name")?.as_str()?.to_string();
    Some(TraceToolCall {
        name,
        connector: value
            .get("connector")
            .and_then(Value::as_str)
            .map(str::to_string),
        duration_ms: value.get("duration_ms").and_then(Value::as_i64),
        status: value
            .get("status")
            .and_then(Value::as_str)
            .map(str::to_string),
        rung: value
            .get("rung")
            .and_then(Value::as_str)
            .map(str::to_string),
        approval_requested: value
            .get("approval_requested")
            .and_then(Value::as_bool)
            .unwrap_or(false),
    })
}

fn parse_turn(value: &Value) -> TraceTurn {
    TraceTurn {
        model: value
            .get("model")
            .and_then(Value::as_str)
            .map(str::to_string),
        server: value
            .get("server")
            .and_then(Value::as_str)
            .map(str::to_string),
        stop_reason: value
            .get("stop_reason")
            .and_then(Value::as_str)
            .map(str::to_string),
        total_tokens: value
            .get("tokens")
            .and_then(|t| t.get("total_tokens"))
            .and_then(Value::as_i64),
        tool_calls: value
            .get("tool_calls")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(parse_tool_call).collect())
            .unwrap_or_default(),
        errors: string_list(value.get("errors")),
        reverts: string_list(value.get("reverts")),
    }
}

pub fn parse_trace(body: &str) -> RunTrace {
    let value: Value = serde_json::from_str(body).unwrap_or(Value::Null);
    RunTrace {
        session_id: value
            .get("session_id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        turns: value
            .get("turns")
            .and_then(Value::as_array)
            .map(|a| a.iter().map(parse_turn).collect())
            .unwrap_or_default(),
    }
}

pub fn trace(
    base_url: &str,
    token: Option<&str>,
    session_id: &str,
) -> Result<RunTrace, HubStreamEnd> {
    Ok(parse_trace(&get(
        &probe_agent(),
        base_url,
        token,
        &format!("session/{session_id}/trace"),
    )?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::{Answer, FakeHub};
    use serde_json::json;

    #[test]
    fn the_trace_reads_back_its_turns_and_tool_calls() {
        let hub = FakeHub::start(|seen| match (seen.method.as_str(), seen.route()) {
            ("GET", "/session/ses_1/trace") => Answer::ok(json!({
                "session_id": "ses_1",
                "turns": [{
                    "message_id": "a1",
                    "started_at_ms": 100,
                    "model": "qwen",
                    "server": "lmstudio",
                    "stop_reason": "natural",
                    "tokens": { "total_tokens": 1280 },
                    "tool_calls": [{
                        "tool_call_id": "t1",
                        "name": "write_file",
                        "duration_ms": 50,
                        "status": "completed",
                        "rung": "reversible_contained",
                        "approval_requested": true
                    }],
                    "reverts": ["src/main.rs"]
                }]
            })),
            _ => Answer::ok(json!({})),
        });
        let got = trace(hub.base_url(), None, "ses_1").expect("a trace");
        assert_eq!(got.session_id, "ses_1");
        assert_eq!(got.turns.len(), 1);
        let turn = &got.turns[0];
        assert_eq!(turn.model.as_deref(), Some("qwen"));
        assert_eq!(turn.stop_reason.as_deref(), Some("natural"));
        assert_eq!(turn.total_tokens, Some(1280));
        assert_eq!(turn.reverts, vec!["src/main.rs".to_string()]);
        assert_eq!(turn.tool_calls.len(), 1);
        let call = &turn.tool_calls[0];
        assert_eq!(call.name, "write_file");
        assert_eq!(call.rung.as_deref(), Some("reversible_contained"));
        assert_eq!(call.duration_ms, Some(50));
        assert!(call.approval_requested);
    }

    #[test]
    fn an_unreachable_server_is_an_error_not_an_empty_trace() {
        let result = trace("http://127.0.0.1:1", None, "ses_1");
        assert!(result.is_err());
    }
}
