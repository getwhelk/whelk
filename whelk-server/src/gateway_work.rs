use std::sync::Arc;

use serde_json::{json, Value};

use crate::approval::PolicyExt;
use crate::http::AppState;
use crate::model::run_worker;
use crate::session::Session;

pub const START: &str = "whelk.work.start";
pub const STATUS: &str = "whelk.work.status";
pub const RESULT: &str = "whelk.work.result";

const CALLER_PREFIX: &str = "mcp-gateway";

pub fn is_work_tool(name: &str) -> bool {
    matches!(name, START | STATUS | RESULT)
}

pub fn work_tools() -> Vec<Value> {
    vec![
        json!({
            "name": START,
            "description": "Start a Work session on this Whelk Server. It runs in the operator's workspace and asks the operator's own devices for any approval, never the caller. Returns a session id.",
            "inputSchema": { "type": "object", "properties": { "prompt": { "type": "string", "description": "the task for the agent to do" } }, "required": ["prompt"] },
        }),
        json!({
            "name": STATUS,
            "description": "Read whether a Work session this gateway started is working or idle.",
            "inputSchema": { "type": "object", "properties": { "session_id": { "type": "string" } }, "required": ["session_id"] },
        }),
        json!({
            "name": RESULT,
            "description": "Read the latest answer from a Work session this gateway started.",
            "inputSchema": { "type": "object", "properties": { "session_id": { "type": "string" } }, "required": ["session_id"] },
        }),
    ]
}

fn tool_result(text: String, is_error: bool) -> Value {
    json!({ "content": [ { "type": "text", "text": text } ], "isError": is_error })
}

pub fn call(state: &Arc<AppState>, caller: Option<&str>, name: &str, args: &Value) -> Value {
    match name {
        START => start(state, caller, args),
        STATUS => status(state, args),
        RESULT => read_result(state, args),
        _ => tool_result(format!("`{name}` is not a gateway Work tool."), true),
    }
}

fn start(state: &Arc<AppState>, caller: Option<&str>, args: &Value) -> Value {
    let prompt = args
        .get("prompt")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    if prompt.is_empty() {
        return tool_result(
            "`prompt` is required: say what the agent should do.".to_string(),
            true,
        );
    }
    if !state.proxy.enabled() {
        return tool_result(
            "this server has no upstreams, so it cannot run a Work session. Set WHELK_UPSTREAMS."
                .to_string(),
            true,
        );
    }
    let routes_code = state
        .proxy
        .routes
        .configured_tasks()
        .contains(&whelk_core::routing::RouterTask::Code);
    let model = if state
        .proxy
        .ladder
        .has(whelk_core::routing::RouterTask::Code)
        || routes_code
    {
        whelk_core::routing::server_route_model(whelk_core::routing::RouterTask::Code)
    } else {
        match state.model_host.report().model.filter(|m| !m.is_empty()) {
            Some(model) => model,
            None => {
                return tool_result(
                    "this server has no model set for the agent, so it cannot start a Work session."
                        .to_string(),
                    true,
                );
            }
        }
    };
    let model_endpoint = format!("http://{}/v1", state.config.bind);
    let workspace = state.gateway.workspace.to_string_lossy().into_owned();
    let created_by = Some(match caller {
        Some(caller) => format!("{CALLER_PREFIX}:{caller}"),
        None => CALLER_PREFIX.to_string(),
    });
    let (session, inbox) = state.sessions.create_owned(
        created_by,
        workspace,
        model_endpoint,
        Some(state.config.token.clone()),
        model,
        None,
    );
    session.set_agent(crate::agents::DEFAULT_ID);
    session.set_policy(crate::approval::ApprovalPolicy::standing());
    for id in crate::connectors::default_session_connectors() {
        session.set_connector_enabled(&id, true);
    }
    state.sessions.keep_if_persisting(&session);
    tokio::spawn(run_worker(
        session.clone(),
        inbox,
        state.turn_semaphore.clone(),
        state.plugin_manager.clone(),
    ));
    session.enqueue(prompt);
    tool_result(
        format!(
            "Started Work session {}. Read its status with whelk.work.status and its answer with whelk.work.result.",
            session.id
        ),
        false,
    )
}

fn gateway_session(state: &Arc<AppState>, args: &Value) -> Result<Arc<Session>, Value> {
    let id = args.get("session_id").and_then(Value::as_str).unwrap_or("");
    match state.sessions.get(id) {
        Some(session) if started_by_gateway(&session) => Ok(session),
        _ => Err(tool_result(
            format!("no Work session {id} that this gateway started."),
            true,
        )),
    }
}

fn started_by_gateway(session: &Session) -> bool {
    session
        .created_by
        .as_deref()
        .is_some_and(|by| by == CALLER_PREFIX || by.starts_with(&format!("{CALLER_PREFIX}:")))
}

fn status(state: &Arc<AppState>, args: &Value) -> Value {
    match gateway_session(state, args) {
        Ok(session) => {
            let word = if session.turn_active() {
                "working"
            } else {
                "idle"
            };
            tool_result(format!("Session {} is {word}.", session.id), false)
        }
        Err(refusal) => refusal,
    }
}

fn read_result(state: &Arc<AppState>, args: &Value) -> Value {
    match gateway_session(state, args) {
        Ok(session) => match session.final_answer() {
            Some(answer) => tool_result(answer, false),
            None => tool_result(
                "no answer yet; the session is still working.".to_string(),
                false,
            ),
        },
        Err(refusal) => refusal,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_three_work_tools_are_recognized_and_listed() {
        assert!(is_work_tool(START));
        assert!(is_work_tool(STATUS));
        assert!(is_work_tool(RESULT));
        assert!(!is_work_tool("weather.now"));
        let tools = work_tools();
        let names: Vec<&str> = tools
            .iter()
            .filter_map(|tool| tool["name"].as_str())
            .collect();
        assert_eq!(names, vec![START, STATUS, RESULT]);
    }
}
