use std::collections::BTreeSet;

use serde_json::{json, Value};
use whelk_connectors::ConnectorRegistry;

use crate::skills::{self, SkillStore};

const SUPPORTED_PROTOCOL_VERSIONS: &[&str] = &["2024-11-05", "2025-03-26", "2025-06-18"];
const DEFAULT_PROTOCOL_VERSION: &str = "2025-06-18";

const METHOD_NOT_FOUND: i64 = -32601;
const INVALID_PARAMS: i64 = -32602;

pub type ToolScope<'a> = Option<&'a BTreeSet<String>>;

fn exposes(scope: ToolScope<'_>, name: &str) -> bool {
    match scope {
        None => true,
        Some(allowed) => allowed.contains(name),
    }
}

pub fn handle_rpc(
    registry: &ConnectorRegistry,
    scope: ToolScope<'_>,
    skills: &SkillStore,
    message: &Value,
) -> Option<Value> {
    let id = message.get("id").cloned();
    let method = message.get("method").and_then(Value::as_str).unwrap_or("");
    let params = message.get("params").cloned().unwrap_or_else(|| json!({}));

    let id = id?;

    let response = match method {
        "initialize" => ok(id, initialize_result(&params)),
        "ping" => ok(id, json!({})),
        "tools/list" => ok(id, json!({ "tools": tools_list(registry, scope) })),
        "tools/call" => match tools_call(registry, scope, &params) {
            Ok(result) => ok(id, result),
            Err((code, msg)) => err(id, code, msg),
        },
        "resources/list" => ok(id, skills::resources_list_result(skills)),
        "resources/read" => match resources_read(skills, &params) {
            Ok(result) => ok(id, result),
            Err((code, msg)) => err(id, code, msg),
        },
        "skills/list" => ok(id, skills::list_result(skills)),
        "skills/get" => match skills_get(skills, &params) {
            Ok(result) => ok(id, result),
            Err((code, msg)) => err(id, code, msg),
        },
        other => err(id, METHOD_NOT_FOUND, format!("unknown method: {other}")),
    };
    Some(response)
}

fn resources_read(skills: &SkillStore, params: &Value) -> Result<Value, (i64, String)> {
    let uri = params
        .get("uri")
        .and_then(Value::as_str)
        .ok_or((INVALID_PARAMS, "missing resource uri".to_string()))?;
    skills::resource_read_result(skills, uri).map_err(|e| (INVALID_PARAMS, e.to_string()))
}

fn skills_get(skills: &SkillStore, params: &Value) -> Result<Value, (i64, String)> {
    let id = params
        .get("id")
        .or_else(|| params.get("name"))
        .and_then(Value::as_str)
        .ok_or((INVALID_PARAMS, "missing skill id".to_string()))?;
    skills::get_result(skills, id).ok_or((
        INVALID_PARAMS,
        format!("no skill `{id}`. Call skills/list to see what the server serves."),
    ))
}

fn initialize_result(params: &Value) -> Value {
    let requested = params.get("protocolVersion").and_then(Value::as_str);
    let version = match requested {
        Some(v) if SUPPORTED_PROTOCOL_VERSIONS.contains(&v) => v,
        _ => DEFAULT_PROTOCOL_VERSION,
    };
    json!({
        "protocolVersion": version,
        "capabilities": {
            "tools": {},
            "resources": {},
            "experimental": skills::skills_capability(),
        },
        "serverInfo": { "name": "whelk-hub", "version": env!("CARGO_PKG_VERSION") },
    })
}

fn tools_list(registry: &ConnectorRegistry, scope: ToolScope<'_>) -> Vec<Value> {
    registry
        .advertised_tools()
        .into_iter()
        .filter(|tool| exposes(scope, &tool.name))
        .map(|tool| {
            json!({
                "name": tool.name,
                "description": tool.description,
                "inputSchema": tool.parameters_schema,
            })
        })
        .collect()
}

fn tools_call(
    registry: &ConnectorRegistry,
    scope: ToolScope<'_>,
    params: &Value,
) -> Result<Value, (i64, String)> {
    let name = params
        .get("name")
        .and_then(Value::as_str)
        .ok_or((INVALID_PARAMS, "missing tool name".to_string()))?;
    let args = params
        .get("arguments")
        .cloned()
        .unwrap_or_else(|| json!({}));

    if let Some(refusal) = crate::managed_policy::refuses_tool(name) {
        return Ok(tool_result(refusal, true));
    }
    if !exposes(scope, name) {
        return Ok(tool_result(
            format!("`{name}` is not exposed by this gateway."),
            true,
        ));
    }

    // The gateway is a network surface for external MCP clients and has no
    // per-repo workspace, so a connector that needs one (github push) has
    // nothing to act on here; pass the current directory (WHK-1109).
    let workspace = std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from("."));
    match registry.dispatch(name, &args, &workspace) {
        Ok(text) => Ok(tool_result(crate::redact::apply(&text).0, false)),
        Err(e) => Ok(tool_result(crate::redact::apply(&e.to_string()).0, true)),
    }
}

pub const GATEWAY_SESSION_ID: &str = "mcp-gateway";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GateDecision {
    Allowed,
    Denied { by: &'static str, rule: String },
}

impl GateDecision {
    pub fn allowed(&self) -> bool {
        matches!(self, GateDecision::Allowed)
    }

    pub fn rule(&self) -> Option<&str> {
        match self {
            GateDecision::Allowed => None,
            GateDecision::Denied { rule, .. } => Some(rule),
        }
    }
}

pub struct GateOutcome {
    pub refusal: Option<Value>,
    pub decision: GateDecision,
}

impl GateOutcome {
    fn allowed() -> Self {
        GateOutcome {
            refusal: None,
            decision: GateDecision::Allowed,
        }
    }
}

pub async fn gate(
    engine: &crate::rules::RuleEngine,
    hooks: &crate::hooks::HookSet,
    registry: &ConnectorRegistry,
    workspace: &str,
    message: &Value,
) -> GateOutcome {
    if message.get("method").and_then(Value::as_str) != Some("tools/call") {
        return GateOutcome::allowed();
    }
    let (Some(id), Some(params)) = (message.get("id").cloned(), message.get("params")) else {
        return GateOutcome::allowed();
    };
    let Some(name) = params.get("name").and_then(Value::as_str) else {
        return GateOutcome::allowed();
    };
    let args = params
        .get("arguments")
        .cloned()
        .unwrap_or_else(|| json!({}));

    let verdict = engine.judge(crate::rules::Call {
        tool: name,
        args: &args,
        reaches_third_party: registry.reaches_third_party(name),
        price_micros: None,
    });
    let asker = crate::gate::Asker {
        session_id: GATEWAY_SESSION_ID,
        workspace,
        can_ask: false,
    };
    let (decision, _ran) = crate::gate::decide(verdict, hooks, &asker, name, &args).await;
    let (text, by, rule) = match decision {
        crate::gate::Decision::Proceed(_) => return GateOutcome::allowed(),
        crate::gate::Decision::Unanswerable { rule, why } => (
            format!(
                "Denied by rule {rule}. {why} A gateway call has nobody to answer a \
                 permission card, so a rule that asks refuses here."
            ),
            "rule",
            rule,
        ),
        crate::gate::Decision::Blocked { by, rule, why } => {
            (format!("Denied by {by} {rule}. {why}"), by, rule)
        }
    };
    GateOutcome {
        refusal: Some(ok(id, tool_result(text, true))),
        decision: GateDecision::Denied { by, rule },
    }
}

fn tool_result(text: String, is_error: bool) -> Value {
    json!({
        "content": [{ "type": "text", "text": text }],
        "isError": is_error,
    })
}

fn ok(id: Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

fn err(id: Value, code: i64, message: impl Into<String>) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message.into() } })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use whelk_connectors::{Connector, ConnectorError, ConnectorTool};

    struct EchoConnector;

    impl Connector for EchoConnector {
        fn egress(&self) -> whelk_connectors::egress_guard::HostPolicy {
            whelk_connectors::egress_guard::HostPolicy::NoHost
        }

        fn id(&self) -> &str {
            "echo"
        }
        fn badged(&self) -> bool {
            false
        }
        fn tools(&self) -> Vec<ConnectorTool> {
            vec![
                ConnectorTool {
                    name: "say".to_string(),
                    description: "Echo the text back".to_string(),
                    parameters_schema: json!({
                        "type": "object",
                        "properties": { "text": { "type": "string" } },
                        "required": ["text"],
                    }),
                    requires_permission: false,
                    reaches_third_party: false,
                    cost_micros: None,
                },
                ConnectorTool {
                    name: "boom".to_string(),
                    description: "Always fails".to_string(),
                    parameters_schema: json!({ "type": "object" }),
                    requires_permission: false,
                    reaches_third_party: false,
                    cost_micros: None,
                },
            ]
        }
        fn call(&self, tool: &str, args: &Value) -> Result<String, ConnectorError> {
            match tool {
                "say" => Ok(args
                    .get("text")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string()),
                "boom" => Err(ConnectorError::Failed("kaboom".to_string())),
                other => Err(ConnectorError::UnknownTool(other.to_string())),
            }
        }
    }

    fn registry() -> ConnectorRegistry {
        let mut r = ConnectorRegistry::new();
        r.register(Arc::new(EchoConnector)).expect("one id");
        r
    }

    fn empty_skills() -> SkillStore {
        SkillStore::open(std::env::temp_dir().join("whelk-gateway-no-skills"))
    }

    struct SkillFixture {
        root: std::path::PathBuf,
    }

    impl SkillFixture {
        fn new() -> Self {
            use std::sync::atomic::{AtomicU32, Ordering};
            static COUNTER: AtomicU32 = AtomicU32::new(0);
            let n = COUNTER.fetch_add(1, Ordering::Relaxed);
            let root = std::env::temp_dir().join(format!(
                "whelk-gateway-skills-{}-{}",
                std::process::id(),
                n
            ));
            let dir = root.join("pr-review");
            std::fs::create_dir_all(dir.join("references")).expect("make skill dir");
            std::fs::write(
                dir.join("SKILL.md"),
                "---\nname: PR review\nversion: 1.0.0\ndescription: Review a diff.\n---\n\nRead the diff.\n",
            )
            .expect("write SKILL.md");
            std::fs::write(root.join("secret.txt"), "do not serve me\n").expect("write secret");
            SkillFixture { root }
        }

        fn store(&self) -> SkillStore {
            SkillStore::open(&self.root)
        }
    }

    impl Drop for SkillFixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    fn call(registry: &ConnectorRegistry, scope: ToolScope<'_>, message: &Value) -> Option<Value> {
        handle_rpc(registry, scope, &empty_skills(), message)
    }

    #[test]
    fn initialize_advertises_resources_and_the_skills_extension() {
        let resp = handle_rpc(
            &registry(),
            None,
            &empty_skills(),
            &req(1, "initialize", json!({})),
        )
        .unwrap();
        let caps = &resp["result"]["capabilities"];
        assert!(caps["resources"].is_object());
        assert!(caps["experimental"]["io.modelcontextprotocol/skills"].is_object());
    }

    #[test]
    fn skills_list_returns_the_shipped_skill_and_resources_read_serves_its_skill_file() {
        let fixture = SkillFixture::new();
        let store = fixture.store();

        let listed =
            handle_rpc(&registry(), None, &store, &req(2, "skills/list", json!({}))).unwrap();
        let skills = listed["result"]["skills"].as_array().unwrap();
        assert_eq!(skills.len(), 1);
        assert_eq!(skills[0]["id"], "pr-review");
        assert_eq!(skills[0]["version"], "1.0.0");
        let uri = skills[0]["skill"].as_str().unwrap().to_string();

        let read = handle_rpc(
            &registry(),
            None,
            &store,
            &req(3, "resources/read", json!({ "uri": uri })),
        )
        .unwrap();
        let text = read["result"]["contents"][0]["text"].as_str().unwrap();
        assert!(text.contains("Read the diff."), "{read}");
        assert_eq!(read["result"]["contents"][0]["mimeType"], "text/markdown");
    }

    #[test]
    fn skills_get_returns_the_skill_metadata_and_its_instructions() {
        let fixture = SkillFixture::new();
        let store = fixture.store();
        let resp = handle_rpc(
            &registry(),
            None,
            &store,
            &req(4, "skills/get", json!({ "id": "pr-review" })),
        )
        .unwrap();
        assert_eq!(resp["result"]["name"], "PR review");
        assert!(resp["result"]["instructions"]
            .as_str()
            .unwrap()
            .contains("Read the diff."));
    }

    #[test]
    fn resources_read_refuses_a_path_outside_the_skills_directory() {
        let fixture = SkillFixture::new();
        let store = fixture.store();
        let resp = handle_rpc(
            &registry(),
            None,
            &store,
            &req(
                5,
                "resources/read",
                json!({ "uri": "skill://pr-review/../secret.txt" }),
            ),
        )
        .unwrap();
        assert_eq!(resp["error"]["code"], INVALID_PARAMS);
        assert!(resp["error"]["message"]
            .as_str()
            .unwrap()
            .contains("leaves the skills directory"));
    }

    fn req(id: i64, method: &str, params: Value) -> Value {
        json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })
    }

    #[test]
    fn initialize_advertises_tools_capability_and_echoes_known_version() {
        let resp = call(
            &registry(),
            None,
            &req(1, "initialize", json!({ "protocolVersion": "2024-11-05" })),
        )
        .unwrap();
        let result = &resp["result"];
        assert_eq!(result["protocolVersion"], "2024-11-05");
        assert!(result["capabilities"]["tools"].is_object());
        assert_eq!(result["serverInfo"]["name"], "whelk-hub");
    }

    #[test]
    fn initialize_falls_back_to_default_for_an_unknown_version() {
        let resp = call(
            &registry(),
            None,
            &req(1, "initialize", json!({ "protocolVersion": "1999-01-01" })),
        )
        .unwrap();
        assert_eq!(resp["result"]["protocolVersion"], DEFAULT_PROTOCOL_VERSION);
    }

    #[test]
    fn tools_list_returns_prefixed_tools_in_mcp_shape() {
        let resp = call(&registry(), None, &req(2, "tools/list", json!({}))).unwrap();
        let tools = resp["result"]["tools"].as_array().unwrap();
        let names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
        assert!(names.contains(&"echo.say"));
        assert!(names.contains(&"echo.boom"));
        let say = tools.iter().find(|t| t["name"] == "echo.say").unwrap();
        assert_eq!(say["inputSchema"]["type"], "object");
    }

    fn scope(names: &[&str]) -> BTreeSet<String> {
        names.iter().map(|n| n.to_string()).collect()
    }

    #[test]
    fn a_scope_narrows_what_tools_list_advertises() {
        let allowed = scope(&["echo.say"]);
        let resp = call(
            &registry(),
            Some(&allowed),
            &req(2, "tools/list", json!({})),
        )
        .unwrap();
        let names: Vec<&str> = resp["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, vec!["echo.say"]);
    }

    #[test]
    fn a_scope_denies_an_out_of_scope_call_even_when_named_directly() {
        let allowed = scope(&["echo.say"]);
        let resp = call(
            &registry(),
            Some(&allowed),
            &req(3, "tools/call", json!({ "name": "echo.boom" })),
        )
        .unwrap();
        assert_eq!(resp["result"]["isError"], true);
        assert!(
            resp["result"]["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("not exposed"),
            "{resp}"
        );
        let ok = call(
            &registry(),
            Some(&allowed),
            &req(
                4,
                "tools/call",
                json!({ "name": "echo.say", "arguments": { "text": "hi" } }),
            ),
        )
        .unwrap();
        assert_eq!(ok["result"]["isError"], false);
    }

    #[test]
    fn an_empty_scope_exposes_nothing_fail_closed() {
        let allowed = scope(&[]);
        let listed = call(
            &registry(),
            Some(&allowed),
            &req(2, "tools/list", json!({})),
        )
        .unwrap();
        assert!(listed["result"]["tools"].as_array().unwrap().is_empty());

        let called = call(
            &registry(),
            Some(&allowed),
            &req(3, "tools/call", json!({ "name": "echo.say" })),
        )
        .unwrap();
        assert_eq!(called["result"]["isError"], true);
    }

    fn rule_engine(rules_json: &str) -> crate::rules::RuleEngine {
        let set = crate::rules::Ruleset::from_json(rules_json).expect("valid ruleset");
        crate::rules::RuleEngine::new(Arc::new(set))
    }

    fn no_hooks() -> crate::hooks::HookSet {
        crate::hooks::HookSet::default()
    }

    #[tokio::test]
    async fn a_rule_that_blocks_refuses_before_the_dispatch_and_one_that_allows_does_not() {
        let engine = rule_engine(
            r#"{"rules":[{"id":"OPS-1","tool":"echo.say","contains":"terraform",
                "verdict":"block","why":"Not from an agent."}]}"#,
        );
        let hooks = no_hooks();
        let blocked = req(
            7,
            "tools/call",
            json!({ "name": "echo.say", "arguments": { "text": "terraform apply" } }),
        );
        let outcome = gate(&engine, &hooks, &registry(), "/tmp/w", &blocked).await;
        let refusal = outcome.refusal.expect("refused");
        assert_eq!(refusal["result"]["isError"], true);
        let text = refusal["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.starts_with("Denied by rule OPS-1."), "{text}");
        assert_eq!(
            outcome.decision,
            GateDecision::Denied {
                by: "rule",
                rule: "OPS-1".to_string()
            }
        );

        let allowed = req(
            8,
            "tools/call",
            json!({ "name": "echo.say", "arguments": { "text": "hi" } }),
        );
        let outcome = gate(&engine, &hooks, &registry(), "/tmp/w", &allowed).await;
        assert!(outcome.refusal.is_none());
        assert!(outcome.decision.allowed());

        let listed = gate(
            &engine,
            &hooks,
            &registry(),
            "/tmp/w",
            &req(9, "tools/list", json!({})),
        )
        .await;
        assert!(listed.refusal.is_none());
        assert!(listed.decision.allowed());
    }

    #[tokio::test]
    async fn an_asking_rule_refuses_at_the_gateway_without_running_a_hook() {
        let engine = rule_engine(
            r#"{"rules":[{"id":"ASK-1","tool":"echo.say","contains":"send",
                "verdict":"ask","why":"This sends a message."}]}"#,
        );
        let call = req(
            11,
            "tools/call",
            json!({ "name": "echo.say", "arguments": { "text": "send it" } }),
        );
        let outcome = gate(&engine, &hook_set("exit 2"), &registry(), "/tmp/w", &call).await;
        let refusal = outcome.refusal.expect("an unanswerable ask is refused");
        let text = refusal["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.starts_with("Denied by rule ASK-1."), "{text}");
        assert!(text.contains("nobody to answer"), "{text}");
        assert_eq!(
            outcome.decision,
            GateDecision::Denied {
                by: "rule",
                rule: "ASK-1".to_string()
            }
        );
    }

    fn hook_set(script: &str) -> crate::hooks::HookSet {
        crate::hooks::HookSet::from_json(&format!(
            r#"{{"hooks":[{{"id":"gate","event":"pre_tool_call","matcher":"*",
                "command":["/bin/sh","-c","{script}"],"timeout_ms":4000}}]}}"#
        ))
        .expect("valid hookset")
    }

    #[tokio::test]
    async fn a_pre_tool_hook_that_refuses_denies_the_call_before_dispatch() {
        let engine = rule_engine(r#"{"rules":[]}"#);
        let hooks = hook_set("exit 2");
        let call = req(
            10,
            "tools/call",
            json!({ "name": "echo.say", "arguments": { "text": "hi" } }),
        );
        let outcome = gate(&engine, &hooks, &registry(), "/tmp/w", &call).await;
        let refusal = outcome.refusal.expect("the hook refused the call");
        assert_eq!(refusal["result"]["isError"], true);
        let text = refusal["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.starts_with("Denied by hook gate."), "{text}");
        assert_eq!(
            outcome.decision,
            GateDecision::Denied {
                by: "hook",
                rule: "gate".to_string()
            }
        );
    }

    #[tokio::test]
    async fn a_pre_tool_hook_sees_the_arguments_and_can_allow() {
        let engine = rule_engine(r#"{"rules":[]}"#);
        let hooks = hook_set("grep -q terraform && exit 2 || exit 0");
        let benign = req(
            11,
            "tools/call",
            json!({ "name": "echo.say", "arguments": { "text": "hello" } }),
        );
        let outcome = gate(&engine, &hooks, &registry(), "/tmp/w", &benign).await;
        assert!(
            outcome.refusal.is_none(),
            "a benign call should pass the hook: {:?}",
            outcome.refusal
        );
        assert!(outcome.decision.allowed());

        let hot = req(
            12,
            "tools/call",
            json!({ "name": "echo.say", "arguments": { "text": "terraform apply" } }),
        );
        let outcome = gate(&engine, &hooks, &registry(), "/tmp/w", &hot).await;
        assert!(
            outcome.refusal.is_some(),
            "the hook received the arguments and should have refused"
        );
        assert_eq!(outcome.decision.rule(), Some("gate"));
    }

    #[test]
    fn tools_call_dispatches_and_wraps_the_result() {
        let resp = call(
            &registry(),
            None,
            &req(
                3,
                "tools/call",
                json!({ "name": "echo.say", "arguments": { "text": "hi" } }),
            ),
        )
        .unwrap();
        let result = &resp["result"];
        assert_eq!(result["isError"], false);
        assert_eq!(result["content"][0]["type"], "text");
        assert_eq!(result["content"][0]["text"], "hi");
    }

    #[test]
    fn a_tool_failure_is_reported_in_band_not_as_a_protocol_error() {
        let resp = call(
            &registry(),
            None,
            &req(4, "tools/call", json!({ "name": "echo.boom" })),
        )
        .unwrap();
        assert!(resp.get("error").is_none());
        assert_eq!(resp["result"]["isError"], true);
        assert!(resp["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("kaboom"));
    }

    #[test]
    fn an_unknown_tool_is_an_in_band_tool_error() {
        let resp = call(
            &registry(),
            None,
            &req(5, "tools/call", json!({ "name": "echo.nope" })),
        )
        .unwrap();
        assert_eq!(resp["result"]["isError"], true);
    }

    #[test]
    fn a_missing_tool_name_is_a_json_rpc_invalid_params_error() {
        let resp = call(&registry(), None, &req(6, "tools/call", json!({}))).unwrap();
        assert_eq!(resp["error"]["code"], INVALID_PARAMS);
    }

    #[test]
    fn an_unknown_method_is_method_not_found() {
        let resp = call(&registry(), None, &req(7, "prompts/list", json!({}))).unwrap();
        assert_eq!(resp["error"]["code"], METHOD_NOT_FOUND);
    }

    #[test]
    fn ping_returns_an_empty_result() {
        let resp = call(&registry(), None, &req(8, "ping", json!({}))).unwrap();
        assert!(resp["result"].is_object());
        assert!(resp.get("error").is_none());
    }

    #[test]
    fn a_notification_gets_no_response() {
        let msg = json!({ "jsonrpc": "2.0", "method": "notifications/initialized" });
        assert!(call(&registry(), None, &msg).is_none());
    }
}
