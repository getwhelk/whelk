use crate::event::{ErrorReason, SessionError};
use crate::openai_chat::{
    endpoint_url, failure_error, header, ChatFailure, ListedModel, WireHeader, WireRequest,
};
use crate::reasoning::{anthropic_max_tokens, anthropic_thinking, ReasoningEffort};
use serde_json::{json, Map, Value};

pub const ANTHROPIC_VERSION: &str = "2023-06-01";
pub const DEFAULT_MAX_TOKENS: i64 = 4096;

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AnthropicImage {
    pub media_type: String,
    pub base64: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AnthropicWireMessage {
    pub role: String,
    pub content: String,
    pub images: Vec<AnthropicImage>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AnthropicWireTurn {
    pub base_url: String,
    pub api_key: Option<String>,
    pub prompt_caching: bool,
    pub model: String,
    pub system_prompt: Option<String>,
    pub messages: Vec<AnthropicWireMessage>,
    pub max_tokens: Option<i64>,
    pub reasoning_effort: Option<ReasoningEffort>,
}

fn ephemeral() -> Value {
    json!({ "type": "ephemeral" })
}

fn wire_message(message: &AnthropicWireMessage) -> Value {
    if message.images.is_empty() {
        return json!({ "role": message.role, "content": message.content });
    }
    let text =
        (!message.content.is_empty()).then(|| json!({ "type": "text", "text": message.content }));
    let blocks: Vec<Value> = text
        .into_iter()
        .chain(message.images.iter().map(|image| {
            json!({
                "type": "image",
                "source": { "type": "base64", "media_type": image.media_type, "data": image.base64 },
            })
        }))
        .collect();
    json!({ "role": message.role, "content": blocks })
}

fn marked_for_cache(mut message: Value) -> Value {
    let marked = match message.get_mut("content") {
        Some(Value::String(text)) if !text.is_empty() => {
            json!([{ "type": "text", "text": text, "cache_control": ephemeral() }])
        }
        Some(Value::Array(blocks)) if !blocks.is_empty() => {
            if let Some(Value::Object(last)) = blocks.last_mut() {
                last.insert("cache_control".into(), ephemeral());
            }
            return message;
        }
        _ => return message,
    };
    message["content"] = marked;
    message
}

pub fn anthropic_body(turn: &AnthropicWireTurn) -> Value {
    let system_text = turn
        .system_prompt
        .iter()
        .chain(
            turn.messages
                .iter()
                .filter(|it| it.role == "system")
                .map(|it| &it.content),
        )
        .filter(|it| !it.is_empty())
        .cloned()
        .collect::<Vec<_>>()
        .join("\n\n");
    let mut messages: Vec<Value> = turn
        .messages
        .iter()
        .filter(|it| matches!(it.role.as_str(), "user" | "assistant"))
        .map(wire_message)
        .collect();
    if turn.prompt_caching {
        if let Some(last) = messages.pop() {
            messages.push(marked_for_cache(last));
        }
    }
    let requested_max = turn.max_tokens.unwrap_or(DEFAULT_MAX_TOKENS);
    let mut body = Map::new();
    body.insert("model".into(), json!(turn.model));
    match turn.reasoning_effort {
        Some(effort) => {
            body.insert("thinking".into(), anthropic_thinking(effort));
            body.insert(
                "max_tokens".into(),
                json!(anthropic_max_tokens(requested_max, effort)),
            );
        }
        None => {
            body.insert("max_tokens".into(), json!(requested_max));
        }
    }
    if !system_text.is_empty() {
        let system = if turn.prompt_caching {
            json!([{ "type": "text", "text": system_text, "cache_control": ephemeral() }])
        } else {
            json!(system_text)
        };
        body.insert("system".into(), system);
    }
    body.insert("messages".into(), Value::Array(messages));
    body.insert("stream".into(), Value::Bool(true));
    Value::Object(body)
}

fn headers(api_key: Option<&str>, accept: &str) -> Vec<WireHeader> {
    let mut headers = vec![
        header("Accept", accept),
        header("anthropic-version", ANTHROPIC_VERSION),
    ];
    headers.extend(
        api_key
            .map(str::trim)
            .filter(|key| !key.is_empty())
            .map(|key| header("x-api-key", key)),
    );
    headers
}

#[uniffi::export]
pub fn anthropic_chat_request(turn: AnthropicWireTurn) -> Option<WireRequest> {
    let url = endpoint_url(&turn.base_url, "messages", "v1")?;
    let mut headers = headers(turn.api_key.as_deref(), "text/event-stream");
    headers.push(header("Content-Type", "application/json"));
    Some(WireRequest {
        url,
        method: "POST".into(),
        headers,
        body: Some(anthropic_body(&turn).to_string()),
    })
}

#[uniffi::export]
pub fn anthropic_models_request(base_url: String, api_key: Option<String>) -> Option<WireRequest> {
    Some(WireRequest {
        url: endpoint_url(&base_url, "models", "v1")?,
        method: "GET".into(),
        headers: headers(api_key.as_deref(), "application/json"),
        body: None,
    })
}

#[uniffi::export]
pub fn anthropic_models_from_body(body: Vec<u8>) -> Option<Vec<ListedModel>> {
    let value: Value = serde_json::from_slice(&body).ok()?;
    let listed = value
        .get("data")
        .and_then(Value::as_array)
        .map(|data| {
            data.iter()
                .filter_map(|entry| entry.get("id").and_then(Value::as_str))
                .map(|id| ListedModel {
                    id: id.to_string(),
                    owned_by: Some("anthropic".into()),
                    exposure: None,
                    reasoning: crate::reasoning::is_reasoning_model(id.to_string()),
                })
                .collect()
        })
        .unwrap_or_default();
    Some(listed)
}

pub fn anthropic_failure_error(
    failure: &ChatFailure,
    message_id: Option<String>,
    attempts: u32,
) -> SessionError {
    failure_error(
        failure,
        message_id,
        attempts,
        ErrorReason::CloudFailedUnclassified,
    )
}

#[uniffi::export]
pub fn anthropic_failure_error_json(
    failure: ChatFailure,
    message_id: Option<String>,
    attempts: u32,
) -> String {
    serde_json::to_string(&anthropic_failure_error(&failure, message_id, attempts))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn turn(
        reasoning_effort: Option<ReasoningEffort>,
        max_tokens: Option<i64>,
    ) -> AnthropicWireTurn {
        AnthropicWireTurn {
            base_url: "https://api.anthropic.com".into(),
            api_key: None,
            prompt_caching: false,
            model: "claude".into(),
            system_prompt: None,
            messages: vec![AnthropicWireMessage {
                role: "user".into(),
                content: "hello".into(),
                images: Vec::new(),
            }],
            max_tokens,
            reasoning_effort,
        }
    }

    #[test]
    fn a_reasoning_effort_adds_a_thinking_block() {
        let body = anthropic_body(&turn(Some(ReasoningEffort::High), None));
        assert_eq!(
            body["thinking"],
            json!({ "type": "enabled", "budget_tokens": 32768 })
        );
    }

    #[test]
    fn thinking_raises_max_tokens_above_the_budget() {
        let body = anthropic_body(&turn(Some(ReasoningEffort::Medium), Some(4096)));
        assert_eq!(body["max_tokens"], json!(4096 + 16384));
    }

    #[test]
    fn no_effort_leaves_the_thinking_block_out() {
        let body = anthropic_body(&turn(None, Some(4096)));
        assert!(body.get("thinking").is_none());
        assert_eq!(body["max_tokens"], json!(4096));
    }
}
