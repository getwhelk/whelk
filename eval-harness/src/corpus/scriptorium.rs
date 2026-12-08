use std::cell::{Cell, RefCell};
use std::rc::Rc;

use serde_json::{json, Map, Value};

use crate::corpus::graders::{FlowChange, FlowSnapshot, FlowTask};
use crate::util::agent;

pub type FlowObserver<'a> = Box<dyn Fn(&str) -> Result<FlowSnapshot, String> + 'a>;

const CHANGE_STATUSES: [&str; 5] = [
    "open",
    "changes-requested",
    "approved",
    "merged",
    "rejected",
];

fn strings(value: &Value) -> Vec<String> {
    value
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

fn first_array(value: &Value, keys: &[&str]) -> Vec<Value> {
    if let Some(array) = value.as_array() {
        return array.clone();
    }
    if value.is_object() {
        for key in keys {
            if let Some(inner) = value.get(key).and_then(Value::as_array) {
                return inner.clone();
            }
        }
    }
    Vec::new()
}

fn flat(row: &Value) -> Value {
    let mut out = Map::new();
    for key in ["detail", "card"] {
        if let Some(obj) = row.get(key).and_then(Value::as_object) {
            for (k, v) in obj {
                out.insert(k.clone(), v.clone());
            }
        }
    }
    if let Some(obj) = row.as_object() {
        for (k, v) in obj {
            out.insert(k.clone(), v.clone());
        }
    }
    Value::Object(out)
}

pub fn read_tasks(result: &Value) -> Vec<FlowTask> {
    first_array(result, &["tasks", "items", "results"])
        .iter()
        .map(flat)
        .filter(|t| t.get("id").and_then(Value::as_str).is_some())
        .map(|t| FlowTask {
            id: t.get("id").and_then(Value::as_str).unwrap().to_string(),
            owner: t
                .get("owner")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_string),
            status: t.get("status").and_then(Value::as_str).map(str::to_string),
        })
        .collect()
}

pub fn read_changes(result: &Value) -> Vec<FlowChange> {
    first_array(result, &["changes", "items", "results"])
        .iter()
        .map(flat)
        .filter(|c| c.get("id").and_then(Value::as_str).is_some())
        .map(|c| FlowChange {
            id: c.get("id").and_then(Value::as_str).unwrap().to_string(),
            relates: strings(c.get("relates").unwrap_or(&Value::Null)),
            closes: strings(c.get("closes").unwrap_or(&Value::Null)),
        })
        .collect()
}

pub fn rpc_payload(text: &str, id: i64) -> Option<Value> {
    let candidates: Vec<String> = if text.trim_start().starts_with('{') {
        vec![text.to_string()]
    } else {
        text.lines()
            .filter(|l| l.starts_with("data:"))
            .map(|l| l[5..].trim().to_string())
            .collect()
    };
    for candidate in candidates {
        if let Ok(parsed) = serde_json::from_str::<Value>(&candidate) {
            if parsed.get("id").and_then(Value::as_i64) == Some(id) {
                return Some(parsed);
            }
        }
    }
    None
}

pub fn tool_result(payload: Option<&Value>) -> Result<Value, String> {
    let result = payload.and_then(|p| p.get("result"));
    let Some(result) = result else {
        let error = payload
            .and_then(|p| p.get("error"))
            .and_then(|e| e.get("message"))
            .and_then(Value::as_str)
            .unwrap_or("no result");
        return Err(format!(
            "Scriptorium refused the read: {error}. Check WHELK_SCRIPTORIUM_URL and the token."
        ));
    };
    if let Some(structured) = result.get("structuredContent") {
        return Ok(structured.clone());
    }
    let text = first_array(result.get("content").unwrap_or(&Value::Null), &[])
        .into_iter()
        .find(|b| b.get("type").and_then(Value::as_str) == Some("text"))
        .and_then(|b| b.get("text").and_then(Value::as_str).map(str::to_string));
    match text {
        Some(text) => serde_json::from_str(&text).map_err(|e| e.to_string()),
        None => Ok(Value::Null),
    }
}

struct Observer {
    url: String,
    token: String,
    session: RefCell<Option<String>>,
    next_id: Cell<i64>,
    ready: Cell<bool>,
}

impl Observer {
    fn post(&self, body: Value) -> Result<String, String> {
        let client = agent(None);
        let mut request = client
            .post(&self.url)
            .header("content-type", "application/json")
            .header("accept", "application/json, text/event-stream")
            .header("authorization", &format!("Bearer {}", self.token));
        if let Some(session) = self.session.borrow().as_ref() {
            request = request.header("mcp-session-id", session);
        }
        let mut merged = Map::new();
        merged.insert("jsonrpc".to_string(), Value::String("2.0".to_string()));
        if let Some(obj) = body.as_object() {
            for (k, v) in obj {
                merged.insert(k.clone(), v.clone());
            }
        }
        let mut response = request
            .send_json(Value::Object(merged))
            .map_err(|e| e.to_string())?;
        if !(200..300).contains(&response.status().as_u16()) {
            return Err(format!(
                "Scriptorium answered {}. Check WHELK_SCRIPTORIUM_URL and WHELK_SCRIPTORIUM_TOKEN.",
                response.status().as_u16()
            ));
        }
        if let Some(session) = response
            .headers()
            .get("mcp-session-id")
            .and_then(|v| v.to_str().ok())
        {
            *self.session.borrow_mut() = Some(session.to_string());
        }
        response
            .body_mut()
            .read_to_string()
            .map_err(|e| e.to_string())
    }

    fn call(&self, method: &str, params: Value) -> Result<Option<Value>, String> {
        let id = self.next_id.get();
        self.next_id.set(id + 1);
        let text = self.post(json!({ "id": id, "method": method, "params": params }))?;
        Ok(rpc_payload(&text, id))
    }

    fn ensure_ready(&self) -> Result<(), String> {
        if self.ready.get() {
            return Ok(());
        }
        self.call(
            "initialize",
            json!({
                "protocolVersion": "2025-06-18",
                "capabilities": {},
                "clientInfo": { "name": "whelk-eval", "version": "1" },
            }),
        )?;
        self.post(json!({ "method": "notifications/initialized" }))?;
        self.ready.set(true);
        Ok(())
    }

    fn tool(&self, name: &str, args: Value) -> Result<Value, String> {
        self.ensure_ready()?;
        let payload = self.call("tools/call", json!({ "name": name, "arguments": args }))?;
        tool_result(payload.as_ref())
    }

    fn observe(&self, project: &str) -> Result<FlowSnapshot, String> {
        let tasks =
            read_tasks(&self.tool("task_query", json!({ "project": project, "limit": 200 }))?);
        let changes = read_changes(&self.tool(
            "change_list",
            json!({ "project": project, "status": CHANGE_STATUSES, "limit": 200 }),
        )?);
        Ok(FlowSnapshot { tasks, changes })
    }
}

pub fn scriptorium_observer(url: &str, token: &str) -> FlowObserver<'static> {
    let observer = Rc::new(Observer {
        url: url.to_string(),
        token: token.to_string(),
        session: RefCell::new(None),
        next_id: Cell::new(1),
        ready: Cell::new(false),
    });
    Box::new(move |project: &str| observer.observe(project))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rpc_payload_reads_sse_and_matches_id() {
        let text = "event: message\ndata: {\"id\":1,\"result\":{}}\n";
        assert!(rpc_payload(text, 1).is_some());
        assert!(rpc_payload(text, 2).is_none());
    }

    #[test]
    fn read_tasks_flattens_card_and_detail() {
        let result =
            json!({ "tasks": [{ "id": "WHK-1", "card": { "status": "ready" }, "owner": "x" }] });
        let tasks = read_tasks(&result);
        assert_eq!(tasks.len(), 1);
        assert_eq!(tasks[0].status.as_deref(), Some("ready"));
        assert_eq!(tasks[0].owner.as_deref(), Some("x"));
    }

    #[test]
    fn tool_result_reads_structured_content() {
        let payload = json!({ "result": { "structuredContent": { "tasks": [] } } });
        let out = tool_result(Some(&payload)).unwrap();
        assert!(out.get("tasks").is_some());
    }
}
