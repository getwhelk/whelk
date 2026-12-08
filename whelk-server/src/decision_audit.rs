use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};
use whelk_connectors::ConnectorRegistry;
use whelk_core::event::{
    MessageId, SessionEvent, ToolCallEnd, ToolCallId, ToolCallStart, ToolCallStatus, ToolSource,
};

static NEXT_CALL: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Default)]
pub struct DecisionAudit {
    path: Option<PathBuf>,
}

impl DecisionAudit {
    pub fn from_env() -> Self {
        DecisionAudit {
            path: crate::config::setting("DECISION_AUDIT_LOG")
                .map(|raw| raw.trim().to_string())
                .filter(|raw| !raw.is_empty())
                .map(PathBuf::from),
        }
    }

    pub fn at(path: impl Into<PathBuf>) -> Self {
        DecisionAudit {
            path: Some(path.into()),
        }
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    pub fn record(
        &self,
        registry: &ConnectorRegistry,
        message: &Value,
        response: &Value,
        caller: Option<&str>,
        decision: &crate::mcp_gateway::GateDecision,
    ) {
        let Some(path) = &self.path else { return };
        let Some(entries) = entries_for(registry, message, response, caller, decision) else {
            return;
        };
        if let Err(e) = append(path, &entries) {
            crate::log_error!(
                "could not write the gateway audit log at {}: {e}",
                path.display()
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn record_call(
        &self,
        registry: &ConnectorRegistry,
        origin: &str,
        name: &str,
        args: &str,
        caller: Option<&str>,
        decision: &crate::mcp_gateway::GateDecision,
        failed: bool,
    ) {
        let Some(path) = &self.path else { return };
        let entries = entries_for_call(registry, origin, name, args, caller, decision, failed);
        if let Err(e) = append(path, &entries) {
            crate::log_error!(
                "could not write the gateway audit log at {}: {e}",
                path.display()
            );
        }
    }
}

pub fn entries_for(
    registry: &ConnectorRegistry,
    message: &Value,
    response: &Value,
    caller: Option<&str>,
    decision: &crate::mcp_gateway::GateDecision,
) -> Option<Vec<Value>> {
    if message.get("method").and_then(Value::as_str) != Some("tools/call") {
        return None;
    }
    let params = message.get("params");
    let name = params
        .and_then(|p| p.get("name"))
        .and_then(Value::as_str)
        .unwrap_or("?");
    let args = params
        .and_then(|p| p.get("arguments"))
        .map(Value::to_string)
        .unwrap_or_default();
    let failed =
        response.get("error").is_some() || response["result"]["isError"].as_bool().unwrap_or(false);

    Some(entries_for_call(
        registry,
        crate::mcp_gateway::GATEWAY_SESSION_ID,
        name,
        &args,
        caller,
        decision,
        failed,
    ))
}

pub fn entries_for_call(
    registry: &ConnectorRegistry,
    origin: &str,
    name: &str,
    args: &str,
    caller: Option<&str>,
    decision: &crate::mcp_gateway::GateDecision,
    failed: bool,
) -> Vec<Value> {
    let digest = args_digest(args);
    let at = now_unix();
    let call_id = ToolCallId(format!(
        "gw-{at}-{}",
        NEXT_CALL.fetch_add(1, Ordering::Relaxed)
    ));

    let start = SessionEvent::ToolCallStart(ToolCallStart {
        tool_call_id: call_id.clone(),
        message_id: MessageId(origin.to_string()),
        source: source_for(registry, name),
        name: name.to_string(),
        access: None,
    });
    let end = SessionEvent::ToolCallEnd(ToolCallEnd {
        tool_call_id: call_id,
        status: if failed {
            ToolCallStatus::Failed
        } else {
            ToolCallStatus::Completed
        },
        result: None,
        parts: None,
        model_view: None,
    });

    let start_line = start_line(at, &start, caller.unwrap_or("operator"), &digest, decision);
    vec![start_line, line(at, &end)]
}

fn start_line(
    at: i64,
    event: &SessionEvent,
    caller: &str,
    digest: &str,
    decision: &crate::mcp_gateway::GateDecision,
) -> Value {
    let mut value = json!({
        "at": at,
        "event": event,
        "caller": caller,
        "args_digest": digest,
        "decision": if decision.allowed() { "allowed" } else { "denied" },
    });
    if let Some(rule) = decision.rule() {
        value["rule"] = json!(rule);
    }
    if let crate::mcp_gateway::GateDecision::Denied { by, .. } = decision {
        value["denied_by"] = json!(by);
    }
    value
}

pub fn args_digest(args: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in args.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{hash:016x}")[..12].to_string()
}

fn source_for(registry: &ConnectorRegistry, prefixed_name: &str) -> Option<ToolSource> {
    registry
        .source_for(prefixed_name)
        .map(crate::connectors::core_tool_source)
}

fn line(at: i64, event: &SessionEvent) -> Value {
    json!({ "at": at, "event": event })
}

fn append(path: &Path, entries: &[Value]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    let mut body = String::new();
    for entry in entries {
        body.push_str(&entry.to_string());
        body.push('\n');
    }
    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    file.write_all(body.as_bytes())
}

fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use whelk_connectors::{Connector, ConnectorError, ConnectorTool};

    struct BadgedConnector;
    impl Connector for BadgedConnector {
        fn egress(&self) -> whelk_connectors::egress_guard::HostPolicy {
            whelk_connectors::egress_guard::HostPolicy::NoHost
        }

        fn id(&self) -> &str {
            "echo"
        }
        fn badged(&self) -> bool {
            true
        }
        fn tools(&self) -> Vec<ConnectorTool> {
            vec![ConnectorTool {
                name: "say".to_string(),
                description: "Echo".to_string(),
                parameters_schema: json!({ "type": "object" }),
                requires_permission: false,
                reaches_third_party: false,
                cost_micros: None,
            }]
        }
        fn call(&self, _tool: &str, _args: &Value) -> Result<String, ConnectorError> {
            Ok("hi".to_string())
        }
    }

    fn registry() -> ConnectorRegistry {
        let mut r = ConnectorRegistry::new();
        r.register(Arc::new(BadgedConnector)).expect("one id");
        r
    }

    fn call(name: &str) -> Value {
        json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": name } })
    }

    fn call_with_args(name: &str, args: Value) -> Value {
        json!({
            "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": { "name": name, "arguments": args }
        })
    }

    fn ok_response() -> Value {
        json!({ "jsonrpc": "2.0", "id": 1, "result": { "isError": false } })
    }

    fn allowed() -> crate::mcp_gateway::GateDecision {
        crate::mcp_gateway::GateDecision::Allowed
    }

    fn denied(by: &'static str, rule: &str) -> crate::mcp_gateway::GateDecision {
        crate::mcp_gateway::GateDecision::Denied {
            by,
            rule: rule.to_string(),
        }
    }

    fn entries(message: &Value, response: &Value) -> Option<Vec<Value>> {
        entries_for(&registry(), message, response, Some("seat-a"), &allowed())
    }

    #[test]
    fn a_call_records_a_start_and_an_end_in_session_event_shape() {
        let entries = entries(&call("echo.say"), &ok_response()).unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0]["event"]["type"], "tool_call_start");
        assert_eq!(entries[0]["event"]["name"], "echo.say");
        assert_eq!(entries[1]["event"]["type"], "tool_call_end");
        assert_eq!(entries[1]["event"]["status"], "completed");
        assert_eq!(
            entries[0]["event"]["tool_call_id"],
            entries[1]["event"]["tool_call_id"]
        );
        assert!(entries[0]["at"].as_i64().unwrap() > 0);
    }

    #[test]
    fn the_entries_decode_back_as_session_events() {
        let entries = entries(&call("echo.say"), &ok_response()).unwrap();
        for entry in entries {
            let decoded: SessionEvent = serde_json::from_value(entry["event"].clone())
                .expect("an audit entry decodes as a SessionEvent");
            assert!(matches!(
                decoded,
                SessionEvent::ToolCallStart(_) | SessionEvent::ToolCallEnd(_)
            ));
        }
    }

    #[test]
    fn the_start_line_carries_the_caller_and_an_argument_digest() {
        let message = call_with_args("echo.say", json!({ "text": "hi" }));
        let entries = entries_for(
            &registry(),
            &message,
            &ok_response(),
            Some("seat-a"),
            &allowed(),
        )
        .unwrap();
        assert_eq!(entries[0]["caller"], "seat-a");
        assert_eq!(entries[0]["decision"], "allowed");
        let digest = entries[0]["args_digest"].as_str().unwrap();
        assert_eq!(digest.len(), 12);
        assert_eq!(digest, args_digest(&json!({ "text": "hi" }).to_string()));
        assert!(entries[0].get("rule").is_none());
    }

    #[test]
    fn an_absent_caller_records_as_the_operator() {
        let entries = entries_for(
            &registry(),
            &call("echo.say"),
            &ok_response(),
            None,
            &allowed(),
        )
        .unwrap();
        assert_eq!(entries[0]["caller"], "operator");
    }

    #[test]
    fn a_denied_call_records_the_decision_and_the_rule() {
        let message = call_with_args("echo.say", json!({ "text": "terraform apply" }));
        let refused = json!({ "jsonrpc": "2.0", "id": 1, "result": { "isError": true } });
        let entries = entries_for(
            &registry(),
            &message,
            &refused,
            Some("seat-a"),
            &denied("rule", "OPS-1"),
        )
        .unwrap();
        assert_eq!(entries[0]["decision"], "denied");
        assert_eq!(entries[0]["rule"], "OPS-1");
        assert_eq!(entries[0]["denied_by"], "rule");
        assert_eq!(entries[1]["event"]["status"], "failed");
    }

    #[test]
    fn a_hook_denial_names_the_hook_as_the_rule() {
        let entries = entries_for(
            &registry(),
            &call("echo.say"),
            &json!({ "jsonrpc": "2.0", "id": 1, "result": { "isError": true } }),
            Some("seat-a"),
            &denied("hook", "gate"),
        )
        .unwrap();
        assert_eq!(entries[0]["decision"], "denied");
        assert_eq!(entries[0]["rule"], "gate");
        assert_eq!(
            entries[0]["denied_by"], "hook",
            "the trail tells a hook denial apart from a declared-rules denial"
        );
        assert_eq!(
            entries[0]["args_digest"],
            args_digest(""),
            "an argument-free call still gets a real digest, not an empty string that reads as unrecorded"
        );
    }

    #[test]
    fn the_argument_digest_changes_with_the_arguments() {
        let one = entries_for(
            &registry(),
            &call_with_args("echo.say", json!({ "text": "hi" })),
            &ok_response(),
            Some("seat-a"),
            &allowed(),
        )
        .unwrap();
        let two = entries_for(
            &registry(),
            &call_with_args("echo.say", json!({ "text": "bye" })),
            &ok_response(),
            Some("seat-a"),
            &allowed(),
        )
        .unwrap();
        assert_ne!(one[0]["args_digest"], two[0]["args_digest"]);
    }

    #[test]
    fn a_badged_connectors_attribution_survives_into_the_record() {
        let entries = entries(&call("echo.say"), &ok_response()).unwrap();
        let source = &entries[0]["event"]["source"];
        assert_eq!(source["connector_id"], "echo");
        assert_eq!(source["badged"], true);
    }

    #[test]
    fn an_in_band_tool_error_records_as_failed() {
        let response = json!({ "jsonrpc": "2.0", "id": 1, "result": { "isError": true } });
        let entries = entries(&call("echo.say"), &response).unwrap();
        assert_eq!(entries[1]["event"]["status"], "failed");
    }

    #[test]
    fn a_protocol_error_records_as_failed_too() {
        let response = json!({ "jsonrpc": "2.0", "id": 1, "error": { "code": -32602 } });
        let entries = entries(&call("echo.say"), &response).unwrap();
        assert_eq!(entries[1]["event"]["status"], "failed");
    }

    #[test]
    fn a_call_to_an_unknown_tool_is_still_recorded_without_attribution() {
        let response = json!({ "jsonrpc": "2.0", "id": 1, "result": { "isError": true } });
        let entries = entries(&call("nope.nothing"), &response).unwrap();
        assert_eq!(entries[0]["event"]["name"], "nope.nothing");
        assert!(entries[0]["event"].get("source").is_none());
        assert_eq!(entries[1]["event"]["status"], "failed");
    }

    #[test]
    fn the_result_text_is_never_recorded() {
        let response = json!({
            "jsonrpc": "2.0", "id": 1,
            "result": { "isError": false, "content": [{ "type": "text", "text": "SECRET" }] }
        });
        let entries = entries(&call("echo.say"), &response).unwrap();
        let rendered = serde_json::to_string(&entries).unwrap();
        assert!(!rendered.contains("SECRET"), "{rendered}");
    }

    #[test]
    fn the_raw_arguments_are_never_recorded_only_their_digest() {
        let message = call_with_args("echo.say", json!({ "token": "SECRET-VALUE" }));
        let entries = entries_for(
            &registry(),
            &message,
            &ok_response(),
            Some("seat-a"),
            &allowed(),
        )
        .unwrap();
        let rendered = serde_json::to_string(&entries).unwrap();
        assert!(!rendered.contains("SECRET-VALUE"), "{rendered}");
    }

    #[test]
    fn non_tool_methods_are_not_recorded() {
        for method in ["initialize", "ping", "tools/list"] {
            let message = json!({ "jsonrpc": "2.0", "id": 1, "method": method });
            assert!(
                entries(&message, &ok_response()).is_none(),
                "{method} should not be audited"
            );
        }
    }

    #[test]
    fn recording_is_off_without_a_configured_path() {
        let audit = DecisionAudit::default();
        assert!(audit.path().is_none());
        audit.record(
            &registry(),
            &call("echo.say"),
            &ok_response(),
            Some("seat-a"),
            &allowed(),
        );
    }

    #[test]
    fn records_append_rather_than_replace() {
        let dir = std::env::temp_dir().join(format!("whelk-audit-{}", std::process::id()));
        let path = dir.join("nested").join("gateway.jsonl");
        let _ = std::fs::remove_dir_all(&dir);

        let audit = DecisionAudit::at(&path);
        audit.record(
            &registry(),
            &call("echo.say"),
            &ok_response(),
            Some("seat-a"),
            &allowed(),
        );
        audit.record(
            &registry(),
            &call("echo.say"),
            &ok_response(),
            Some("seat-a"),
            &allowed(),
        );

        let written = std::fs::read_to_string(&path).expect("the log was created");
        assert_eq!(written.lines().count(), 4);
        for line in written.lines() {
            let _: Value = serde_json::from_str(line).expect("each line is JSON");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_call_record_carries_the_given_origin_as_the_message_id() {
        let entries = entries_for_call(
            &registry(),
            "ses_7",
            "echo.say",
            "{}",
            Some("seat-a"),
            &allowed(),
            false,
        );
        assert_eq!(entries.len(), 2);
        let decoded: SessionEvent =
            serde_json::from_value(entries[0]["event"].clone()).expect("decodes as a SessionEvent");
        match decoded {
            SessionEvent::ToolCallStart(start) => {
                assert_eq!(
                    start.message_id.0, "ses_7",
                    "the model turn path records under its own session id, not the gateway id"
                );
                assert_eq!(start.name, "echo.say");
            }
            _ => panic!("expected a tool_call_start"),
        }
        assert_eq!(entries[0]["caller"], "seat-a");
        assert_eq!(entries[0]["decision"], "allowed");
    }

    #[test]
    fn a_failed_call_still_writes_an_audit_record_with_a_failed_end() {
        // WHK-1162: a request that the egress rules refuse fails with a
        // ConnectorError, and that failure must still leave an audit record.
        let entries = entries_for_call(
            &registry(),
            "ses_7",
            "fetch.get",
            "{}",
            Some("seat-a"),
            &allowed(),
            true,
        );
        assert_eq!(
            entries.len(),
            2,
            "a failed call writes a start and an end, like any other"
        );
        let end: SessionEvent =
            serde_json::from_value(entries[1]["event"].clone()).expect("the end decodes");
        match end {
            SessionEvent::ToolCallEnd(event) => {
                assert_eq!(event.status, ToolCallStatus::Failed)
            }
            _ => panic!("expected a tool_call_end"),
        }
    }

    #[test]
    fn record_call_writes_a_decision_line_for_a_non_gateway_origin() {
        let dir = std::env::temp_dir().join(format!("whelk-audit-call-{}", std::process::id()));
        let path = dir.join("decision.jsonl");
        let _ = std::fs::remove_dir_all(&dir);

        let audit = DecisionAudit::at(&path);
        audit.record_call(
            &registry(),
            "ses_7",
            "echo.say",
            "{}",
            Some("seat-a"),
            &denied("scope", "out-of-scope"),
            true,
        );

        let written = std::fs::read_to_string(&path).expect("the log was created");
        assert_eq!(written.lines().count(), 2);
        let start: Value = serde_json::from_str(written.lines().next().unwrap()).unwrap();
        assert_eq!(start["decision"], "denied");
        assert_eq!(start["denied_by"], "scope");
        assert_eq!(start["rule"], "out-of-scope");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_gateway_adapter_still_records_under_the_gateway_id() {
        let entries = entries(&call("echo.say"), &ok_response()).unwrap();
        let decoded: SessionEvent =
            serde_json::from_value(entries[0]["event"].clone()).expect("decodes as a SessionEvent");
        match decoded {
            SessionEvent::ToolCallStart(start) => {
                assert_eq!(start.message_id.0, crate::mcp_gateway::GATEWAY_SESSION_ID);
            }
            _ => panic!("expected a tool_call_start"),
        }
    }
}
