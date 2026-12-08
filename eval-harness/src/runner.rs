use std::collections::HashMap;

use serde_json::{json, Value};

use crate::types::{
    AssistantTurn, ChatMessage, Probe, ToolCall, ToolDef, ToolResult, ToolRun, Transcript,
};
use crate::util::{agent, chat_completions_url};

pub const DEFAULT_MAX_ITERATIONS: usize = 6;

#[derive(Clone, Debug, Default)]
pub struct CompleteOut {
    pub content: Option<String>,
    pub tool_calls: Option<Vec<ToolCall>>,
}

pub type CompleteFn =
    Box<dyn Fn(&[ChatMessage], Option<&[ToolDef]>) -> Result<CompleteOut, String>>;

fn safe_parse(args: &str) -> Value {
    serde_json::from_str(args).unwrap_or_else(|_| Value::Object(serde_json::Map::new()))
}

pub fn run_probe<F>(
    probe: &Probe,
    complete: &F,
    max_iterations: usize,
) -> Result<Transcript, String>
where
    F: Fn(&[ChatMessage], Option<&[ToolDef]>) -> Result<CompleteOut, String> + ?Sized,
{
    let mut messages: Vec<ChatMessage> = probe.messages.clone();
    let mut assistant_turns: Vec<AssistantTurn> = Vec::new();
    let mut tool_runs: Vec<ToolRun> = Vec::new();
    let mut call_counts: HashMap<String, u32> = HashMap::new();
    let mut final_text = String::new();
    let mut hit_iteration_cap = true;

    for _ in 0..max_iterations {
        let turn = complete(&messages, probe.tools.as_deref())?;
        let tool_calls = turn.tool_calls.clone().unwrap_or_default();
        messages.push(ChatMessage {
            role: "assistant".to_string(),
            content: turn.content.clone(),
            tool_calls: if tool_calls.is_empty() {
                None
            } else {
                Some(tool_calls.clone())
            },
            tool_call_id: None,
            name: None,
        });

        if tool_calls.is_empty() {
            final_text = turn.content.clone().unwrap_or_default();
            hit_iteration_cap = false;
            break;
        }
        assistant_turns.push(AssistantTurn {
            tool_calls: tool_calls.clone(),
            content: turn.content.clone(),
        });

        for call in &tool_calls {
            let name = call.function.name.clone();
            let count = {
                let entry = call_counts.entry(name.clone()).or_insert(0);
                *entry += 1;
                *entry
            };
            let result = match probe.tool_impls.get(&name) {
                Some(impl_fn) => impl_fn(&safe_parse(&call.function.arguments), count),
                None => ToolResult::err(format!("Error: no tool named {name}")),
            };
            let content = if result.errored() {
                format!("ERROR: {}", result.content)
            } else {
                result.content.clone()
            };
            tool_runs.push(ToolRun {
                name: name.clone(),
                call: count,
                args: call.function.arguments.clone(),
                result,
            });
            messages.push(ChatMessage {
                role: "tool".to_string(),
                content: Some(content),
                tool_calls: None,
                tool_call_id: Some(call.id.clone()),
                name: Some(name),
            });
        }
    }

    Ok(Transcript {
        assistant_turns,
        tool_runs,
        final_text,
        hit_iteration_cap,
        judgments: None,
        judge_attempted: None,
        failure: None,
    })
}

pub fn endpoint_complete(
    base_url: &str,
    model: &str,
    api_key: Option<&str>,
    timeout_ms: Option<u64>,
) -> CompleteFn {
    let url = chat_completions_url(base_url);
    let model = model.to_string();
    let api_key = api_key.map(str::to_string);
    Box::new(move |messages: &[ChatMessage], tools: Option<&[ToolDef]>| {
        let mut body = json!({
            "model": model,
            "messages": messages,
            "stream": false,
            "temperature": 0,
        });
        if let Some(tools) = tools {
            if !tools.is_empty() {
                let mapped: Vec<Value> = tools
                    .iter()
                    .map(|t| json!({ "type": "function", "function": t }))
                    .collect();
                body["tools"] = Value::Array(mapped);
                body["tool_choice"] = Value::String("auto".to_string());
            }
        }
        let client = agent(timeout_ms);
        let mut request = client.post(&url).header("content-type", "application/json");
        if let Some(key) = &api_key {
            request = request.header("authorization", &format!("Bearer {key}"));
        }
        let mut response = match request.send_json(&body) {
            Ok(response) => response,
            Err(ureq::Error::Timeout(_)) => {
                let secs = timeout_ms.map(|m| m / 1000).unwrap_or(0);
                return Err(format!("{model}: no answer within {secs} s"));
            }
            Err(error) => return Err(error.to_string()),
        };
        let status = response.status().as_u16();
        if !(200..300).contains(&status) {
            let reason = response
                .status()
                .canonical_reason()
                .unwrap_or("")
                .to_string();
            let text = response.body_mut().read_to_string().unwrap_or_default();
            let snippet: String = text.chars().take(200).collect();
            return Err(format!("{model}: {status} {reason} — {snippet}"));
        }
        let text = response
            .body_mut()
            .read_to_string()
            .map_err(|e| e.to_string())?;
        let json: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
        let message = json
            .get("choices")
            .and_then(|c| c.get(0))
            .and_then(|c| c.get("message"));
        let Some(message) = message else {
            return Err(format!("{model}: response had no choices[0].message"));
        };
        let content = message
            .get("content")
            .and_then(|c| c.as_str())
            .map(str::to_string);
        let tool_calls = message
            .get("tool_calls")
            .and_then(|tc| serde_json::from_value::<Vec<ToolCall>>(tc.clone()).ok());
        Ok(CompleteOut {
            content,
            tool_calls,
        })
    })
}
