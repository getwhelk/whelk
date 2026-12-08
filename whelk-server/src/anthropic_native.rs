use std::collections::{BTreeMap, VecDeque};

use hyper::Uri;
use serde_json::{json, Map, Value};
use whelk_core::anthropic_wire::{decode, AnthropicEvent, Usage};

use crate::upstream::Upstream;

pub(crate) const DEFAULT_MAX_TOKENS: u64 = 4096;

const MAX_REMEMBERED_ROUNDS: usize = 4096;

const MAX_TOOL_NAME: usize = 64;

pub(crate) fn speaks_messages(upstream: &Upstream) -> bool {
    upstream
        .base_url
        .parse::<Uri>()
        .ok()
        .and_then(|uri| {
            uri.host()
                .map(|host| host.eq_ignore_ascii_case("api.anthropic.com"))
        })
        .unwrap_or(false)
}

#[derive(Default)]
pub(crate) struct ThinkingMemory {
    rounds: VecDeque<(String, Vec<Value>)>,
}

impl ThinkingMemory {
    pub(crate) fn remember(&mut self, tool_use_id: String, blocks: Vec<Value>) {
        if blocks.is_empty() || self.recall(&tool_use_id).is_some() {
            return;
        }
        if self.rounds.len() >= MAX_REMEMBERED_ROUNDS {
            self.rounds.pop_front();
        }
        self.rounds.push_back((tool_use_id, blocks));
    }

    pub(crate) fn recall(&self, tool_use_id: &str) -> Option<&[Value]> {
        self.rounds
            .iter()
            .find(|(id, _)| id == tool_use_id)
            .map(|(_, blocks)| blocks.as_slice())
    }
}

#[derive(Default, Clone, Debug)]
pub(crate) struct ToolNames {
    safe: BTreeMap<String, String>,
    original: BTreeMap<String, String>,
}

fn is_safe_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_TOOL_NAME
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

impl ToolNames {
    fn of(chat: &Value) -> Self {
        let declared = chat
            .get("tools")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|tool| tool.pointer("/function/name").and_then(Value::as_str));
        let called = chat
            .get("messages")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|message| message.get("tool_calls").and_then(Value::as_array))
            .flatten()
            .filter_map(|call| call.pointer("/function/name").and_then(Value::as_str));
        let named: Vec<&str> = declared.chain(called).collect();
        let mut names = ToolNames::default();
        for name in named.iter().filter(|name| is_safe_name(name)) {
            names.claim(name, name);
        }
        for name in named.iter().filter(|name| !is_safe_name(name)) {
            if !names.safe.contains_key(*name) {
                let safe = names.unused(name);
                names.claim(name, &safe);
            }
        }
        names
    }

    fn claim(&mut self, original: &str, safe: &str) {
        self.safe
            .entry(original.to_string())
            .or_insert_with(|| safe.to_string());
        self.original
            .entry(safe.to_string())
            .or_insert_with(|| original.to_string());
    }

    fn unused(&self, name: &str) -> String {
        let base: String = name
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let fits = |suffix: &str| {
            let room = MAX_TOOL_NAME - suffix.len();
            format!("{}{suffix}", &base[..base.len().min(room)])
        };
        let mut candidate = fits("");
        let mut n = 2;
        while self.original.contains_key(&candidate) {
            candidate = fits(&format!("_{n}"));
            n += 1;
        }
        candidate
    }

    fn to_safe(&self, name: &str) -> String {
        self.safe
            .get(name)
            .cloned()
            .unwrap_or_else(|| name.to_string())
    }

    fn to_original(&self, name: &str) -> String {
        self.original
            .get(name)
            .cloned()
            .unwrap_or_else(|| name.to_string())
    }
}

fn ephemeral() -> Value {
    json!({ "type": "ephemeral" })
}

fn text_of(content: &Value) -> String {
    match content {
        Value::String(text) => text.clone(),
        Value::Array(parts) => parts
            .iter()
            .filter_map(|part| part.get("text").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

fn text_block(text: &str) -> Option<Value> {
    (!text.trim().is_empty()).then(|| json!({ "type": "text", "text": text }))
}

fn image_block(url: &str) -> Value {
    let inline = url
        .strip_prefix("data:")
        .and_then(|rest| rest.split_once(";base64,"));
    match inline {
        Some((media_type, data)) => json!({
            "type": "image",
            "source": { "type": "base64", "media_type": media_type, "data": data },
        }),
        None => json!({ "type": "image", "source": { "type": "url", "url": url } }),
    }
}

fn user_blocks(content: &Value) -> Vec<Value> {
    let Value::Array(parts) = content else {
        return text_block(&text_of(content)).into_iter().collect();
    };
    parts
        .iter()
        .filter_map(|part| match part.get("type").and_then(Value::as_str) {
            Some("text") => part
                .get("text")
                .and_then(Value::as_str)
                .and_then(text_block),
            Some("image_url") => part
                .pointer("/image_url/url")
                .or_else(|| part.get("image_url"))
                .and_then(Value::as_str)
                .map(image_block),
            _ => None,
        })
        .collect()
}

fn assistant_blocks(message: &Value, memory: &ThinkingMemory, names: &ToolNames) -> Vec<Value> {
    let calls: Vec<&Value> = message
        .get("tool_calls")
        .and_then(Value::as_array)
        .map(|calls| calls.iter().collect())
        .unwrap_or_default();
    let mut blocks: Vec<Value> = calls
        .first()
        .and_then(|call| call.get("id").and_then(Value::as_str))
        .and_then(|id| memory.recall(id))
        .map(<[Value]>::to_vec)
        .unwrap_or_default();
    blocks.extend(text_block(&text_of(
        message.get("content").unwrap_or(&Value::Null),
    )));
    for call in calls {
        let arguments = call
            .pointer("/function/arguments")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let input = serde_json::from_str::<Value>(arguments)
            .ok()
            .filter(Value::is_object)
            .unwrap_or_else(|| json!({}));
        blocks.push(json!({
            "type": "tool_use",
            "id": call.get("id").cloned().unwrap_or(Value::Null),
            "name": names.to_safe(call.pointer("/function/name").and_then(Value::as_str).unwrap_or_default()),
            "input": input,
        }));
    }
    blocks
}

fn tool_result_block(message: &Value) -> Value {
    let mut block = json!({
        "type": "tool_result",
        "tool_use_id": message.get("tool_call_id").cloned().unwrap_or(Value::Null),
    });
    let content = text_of(message.get("content").unwrap_or(&Value::Null));
    if !content.is_empty() {
        block["content"] = Value::String(content);
    }
    block
}

fn push_turn(turns: &mut Vec<(&'static str, Vec<Value>)>, role: &'static str, blocks: Vec<Value>) {
    if blocks.is_empty() {
        return;
    }
    match turns.last_mut() {
        Some((last, existing)) if *last == role => existing.extend(blocks),
        _ => turns.push((role, blocks)),
    }
}

fn tool_choice(chat: &Value, names: &ToolNames) -> Option<Value> {
    let mut choice = match chat.get("tool_choice") {
        Some(Value::String(mode)) => match mode.as_str() {
            "none" => json!({ "type": "none" }),
            "required" => json!({ "type": "any" }),
            _ => json!({ "type": "auto" }),
        },
        Some(Value::Object(named)) => match named
            .get("function")
            .and_then(|f| f.get("name"))
            .and_then(Value::as_str)
        {
            Some(name) => json!({ "type": "tool", "name": names.to_safe(name) }),
            None => json!({ "type": "auto" }),
        },
        _ if chat.get("parallel_tool_calls") == Some(&Value::Bool(false)) => {
            json!({ "type": "auto" })
        }
        _ => return None,
    };
    if chat.get("parallel_tool_calls") == Some(&Value::Bool(false)) {
        choice["disable_parallel_tool_use"] = Value::Bool(true);
    }
    Some(choice)
}

fn tools(chat: &Value, names: &ToolNames) -> Vec<Value> {
    let mut tools: Vec<Value> = chat
        .get("tools")
        .and_then(Value::as_array)
        .map(|tools| {
            tools
                .iter()
                .filter_map(|tool| tool.get("function"))
                .map(|function| {
                    let mut tool = Map::new();
                    tool.insert(
                        "name".into(),
                        Value::String(
                            names.to_safe(
                                function
                                    .get("name")
                                    .and_then(Value::as_str)
                                    .unwrap_or_default(),
                            ),
                        ),
                    );
                    if let Some(description) = function.get("description") {
                        tool.insert("description".into(), description.clone());
                    }
                    tool.insert(
                        "input_schema".into(),
                        function
                            .get("parameters")
                            .cloned()
                            .unwrap_or_else(|| json!({ "type": "object", "properties": {} })),
                    );
                    Value::Object(tool)
                })
                .collect()
        })
        .unwrap_or_default();
    if let Some(last) = tools.last_mut() {
        last["cache_control"] = ephemeral();
    }
    tools
}

pub(crate) fn messages_request(chat: &Value, memory: &ThinkingMemory) -> (Value, ToolNames) {
    let names = ToolNames::of(chat);
    let messages = chat
        .get("messages")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();
    let mut system: Vec<String> = Vec::new();
    let mut turns: Vec<(&'static str, Vec<Value>)> = Vec::new();
    for message in messages {
        let content = message.get("content").unwrap_or(&Value::Null);
        match message.get("role").and_then(Value::as_str) {
            Some("system" | "developer") => {
                let text = text_of(content);
                if !text.trim().is_empty() {
                    system.push(text);
                }
            }
            Some("assistant") => push_turn(
                &mut turns,
                "assistant",
                assistant_blocks(message, memory, &names),
            ),
            Some("tool") => push_turn(&mut turns, "user", vec![tool_result_block(message)]),
            _ => push_turn(&mut turns, "user", user_blocks(content)),
        }
    }

    let effort = chat
        .get("reasoning_effort")
        .and_then(Value::as_str)
        .and_then(whelk_core::reasoning::reasoning_effort_from_str);
    let requested_max = chat
        .get("max_completion_tokens")
        .or_else(|| chat.get("max_tokens"))
        .and_then(Value::as_u64)
        .unwrap_or(DEFAULT_MAX_TOKENS);
    let mut body = Map::new();
    body.insert(
        "model".into(),
        chat.get("model").cloned().unwrap_or(Value::Null),
    );
    match effort {
        Some(level) => {
            let budget = whelk_core::reasoning::reasoning_effort_budget(level) as u64;
            body.insert("max_tokens".into(), json!(requested_max + budget));
            body.insert(
                "thinking".into(),
                whelk_core::reasoning::anthropic_thinking(level),
            );
        }
        None => {
            body.insert("max_tokens".into(), json!(requested_max));
        }
    }
    if !system.is_empty() {
        body.insert(
            "system".into(),
            json!([{ "type": "text", "text": system.join("\n\n"), "cache_control": ephemeral() }]),
        );
    }
    body.insert(
        "messages".into(),
        Value::Array(
            turns
                .into_iter()
                .map(|(role, content)| json!({ "role": role, "content": content }))
                .collect(),
        ),
    );
    let tools = tools(chat, &names);
    if !tools.is_empty() {
        body.insert("tools".into(), Value::Array(tools));
        if let Some(choice) = tool_choice(chat, &names) {
            body.insert("tool_choice".into(), choice);
        }
    }
    for key in ["top_p", "stream"] {
        if key == "top_p" && effort.is_some() {
            continue;
        }
        if let Some(value) = chat.get(key) {
            body.insert(key.into(), value.clone());
        }
    }
    if effort.is_none() {
        if let Some(temperature) = chat.get("temperature").and_then(Value::as_f64) {
            body.insert("temperature".into(), json!(temperature.clamp(0.0, 1.0)));
        }
    }
    match chat.get("stop") {
        Some(Value::String(stop)) => {
            body.insert("stop_sequences".into(), json!([stop]));
        }
        Some(Value::Array(stops)) if !stops.is_empty() => {
            body.insert("stop_sequences".into(), Value::Array(stops.clone()));
        }
        _ => {}
    }
    body.insert("cache_control".into(), ephemeral());
    (Value::Object(body), names)
}

pub(crate) fn wants_stream(chat: &Value) -> bool {
    chat.get("stream") == Some(&Value::Bool(true))
}

pub(crate) fn wants_usage(chat: &Value) -> bool {
    chat.pointer("/stream_options/include_usage") == Some(&Value::Bool(true))
}

fn finish_reason(stop_reason: &str) -> &'static str {
    match stop_reason {
        "max_tokens" | "model_context_window_exceeded" => "length",
        "tool_use" => "tool_calls",
        "refusal" => "content_filter",
        _ => "stop",
    }
}

#[derive(Default, Clone, Copy)]
struct Tokens {
    prompt: i64,
    cached: i64,
    completion: i64,
}

impl Tokens {
    fn absorb(&mut self, usage: &Usage) {
        let prompt = usage.input_tokens.unwrap_or(0)
            + usage.cache_read_input_tokens.unwrap_or(0)
            + usage.cache_creation_input_tokens.unwrap_or(0);
        if prompt > 0 {
            self.prompt = prompt;
            self.cached = usage.cache_read_input_tokens.unwrap_or(0);
        }
        if let Some(output) = usage.output_tokens {
            self.completion = output;
        }
    }

    fn wire(&self) -> Value {
        json!({
            "prompt_tokens": self.prompt,
            "completion_tokens": self.completion,
            "total_tokens": self.prompt + self.completion,
            "prompt_tokens_details": { "cached_tokens": self.cached },
        })
    }
}

enum Open {
    Text,
    Tool(usize),
    Thinking(usize),
    Other,
}

pub(crate) struct ChunkEncoder {
    id: String,
    model: String,
    include_usage: bool,
    open: BTreeMap<i64, Open>,
    tool_ids: Vec<String>,
    thinking: Vec<Value>,
    tokens: Tokens,
    names: ToolNames,
    done: bool,
}

impl ChunkEncoder {
    pub(crate) fn new(model: &str, include_usage: bool, names: ToolNames) -> Self {
        ChunkEncoder {
            id: String::new(),
            model: model.to_string(),
            include_usage,
            open: BTreeMap::new(),
            tool_ids: Vec::new(),
            thinking: Vec::new(),
            tokens: Tokens::default(),
            names,
            done: false,
        }
    }

    fn chunk(&self, delta: Value, finish: Option<&str>) -> String {
        frame(&json!({
            "id": self.id,
            "object": "chat.completion.chunk",
            "model": self.model,
            "choices": [{ "index": 0, "delta": delta, "finish_reason": finish }],
        }))
    }

    pub(crate) fn feed(&mut self, data: &str) -> Vec<String> {
        if self.done {
            return Vec::new();
        }
        let Some(event) = decode(data) else {
            return Vec::new();
        };
        match event {
            AnthropicEvent::MessageStart(start) => {
                self.id = start.message.id.unwrap_or_default();
                if let Some(model) = start.message.model {
                    self.model = model;
                }
                if let Some(usage) = &start.message.usage {
                    self.tokens.absorb(usage);
                }
                vec![self.chunk(json!({ "role": "assistant", "content": "" }), None)]
            }
            AnthropicEvent::ContentBlockStart(start) => {
                let block = start.content_block;
                match block.type_.as_str() {
                    "text" => {
                        self.open.insert(start.index, Open::Text);
                        Vec::new()
                    }
                    "tool_use" => {
                        let position = self.tool_ids.len();
                        let id = block.id.unwrap_or_default();
                        self.tool_ids.push(id.clone());
                        self.open.insert(start.index, Open::Tool(position));
                        vec![self.chunk(
                            json!({ "tool_calls": [{
                                "index": position,
                                "id": id,
                                "type": "function",
                                "function": { "name": self.names.to_original(&block.name.unwrap_or_default()), "arguments": "" },
                            }] }),
                            None,
                        )]
                    }
                    "thinking" => {
                        self.thinking
                            .push(json!({ "type": "thinking", "thinking": "", "signature": "" }));
                        self.open
                            .insert(start.index, Open::Thinking(self.thinking.len() - 1));
                        Vec::new()
                    }
                    "redacted_thinking" => {
                        self.thinking.push(
                            json!({ "type": "redacted_thinking", "data": block.data.unwrap_or_default() }),
                        );
                        self.open.insert(start.index, Open::Other);
                        Vec::new()
                    }
                    _ => {
                        self.open.insert(start.index, Open::Other);
                        Vec::new()
                    }
                }
            }
            AnthropicEvent::ContentBlockDelta(delta) => {
                let piece = delta.delta;
                match self.open.get(&delta.index) {
                    Some(Open::Text) => piece
                        .text
                        .filter(|text| !text.is_empty())
                        .map(|text| self.chunk(json!({ "content": text }), None))
                        .into_iter()
                        .collect(),
                    Some(Open::Tool(position)) => piece
                        .partial_json
                        .filter(|json| !json.is_empty())
                        .map(|fragment| {
                            self.chunk(
                                json!({ "tool_calls": [{
                                    "index": position,
                                    "function": { "arguments": fragment },
                                }] }),
                                None,
                            )
                        })
                        .into_iter()
                        .collect(),
                    Some(Open::Thinking(slot)) => {
                        let slot = *slot;
                        if let Some(signature) = piece.signature {
                            if let Some(Value::String(existing)) =
                                self.thinking[slot].get_mut("signature")
                            {
                                existing.push_str(&signature);
                            }
                        }
                        match piece.thinking.filter(|text| !text.is_empty()) {
                            Some(text) => {
                                if let Some(Value::String(existing)) =
                                    self.thinking[slot].get_mut("thinking")
                                {
                                    existing.push_str(&text);
                                }
                                vec![self.chunk(json!({ "reasoning_content": text }), None)]
                            }
                            None => Vec::new(),
                        }
                    }
                    _ => Vec::new(),
                }
            }
            AnthropicEvent::MessageDelta(delta) => {
                if let Some(usage) = &delta.usage {
                    self.tokens.absorb(usage);
                }
                let finish = finish_reason(delta.delta.stop_reason.as_deref().unwrap_or_default());
                vec![self.chunk(json!({}), Some(finish))]
            }
            AnthropicEvent::MessageStop => {
                self.done = true;
                let mut frames = Vec::new();
                if self.include_usage {
                    frames.push(frame(&json!({
                        "id": self.id,
                        "object": "chat.completion.chunk",
                        "model": self.model,
                        "choices": [],
                        "usage": self.tokens.wire(),
                    })));
                }
                frames.push("data: [DONE]\n\n".to_string());
                frames
            }
            AnthropicEvent::Error(error) => {
                self.done = true;
                vec![frame(&json!({ "error": {
                    "message": error.error.message.unwrap_or_default(),
                    "type": error.error.type_.unwrap_or_default(),
                } }))]
            }
            AnthropicEvent::ContentBlockStop | AnthropicEvent::Ignored => Vec::new(),
        }
    }

    pub(crate) fn round(&self) -> Option<(String, Vec<Value>)> {
        let first = self.tool_ids.first()?;
        (!self.thinking.is_empty()).then(|| (first.clone(), self.thinking.clone()))
    }
}

fn frame(value: &Value) -> String {
    format!("data: {value}\n\n")
}

pub(crate) fn round_of(message: &Value) -> Option<(String, Vec<Value>)> {
    let content = message.get("content").and_then(Value::as_array)?;
    let thinking: Vec<Value> = content
        .iter()
        .filter(|block| {
            matches!(
                block.get("type").and_then(Value::as_str),
                Some("thinking" | "redacted_thinking")
            )
        })
        .cloned()
        .collect();
    let first = content
        .iter()
        .find(|block| block.get("type").and_then(Value::as_str) == Some("tool_use"))?
        .get("id")?
        .as_str()?;
    (!thinking.is_empty()).then(|| (first.to_string(), thinking))
}

pub(crate) fn completion_json(message: &Value, names: &ToolNames) -> Value {
    let content = message
        .get("content")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();
    let of_type = |kind: &'static str| {
        content
            .iter()
            .filter(move |block| block.get("type").and_then(Value::as_str) == Some(kind))
    };
    let text: String = of_type("text")
        .filter_map(|block| block.get("text").and_then(Value::as_str))
        .collect();
    let tool_calls: Vec<Value> = of_type("tool_use")
        .map(|block| {
            json!({
                "id": block.get("id").cloned().unwrap_or(Value::Null),
                "type": "function",
                "function": {
                    "name": names.to_original(block.get("name").and_then(Value::as_str).unwrap_or_default()),
                    "arguments": block.get("input").cloned().unwrap_or_else(|| json!({})).to_string(),
                },
            })
        })
        .collect();
    let mut reply = json!({ "role": "assistant", "content": text });
    if !tool_calls.is_empty() {
        reply["tool_calls"] = Value::Array(tool_calls);
    }
    let mut tokens = Tokens::default();
    if let Some(usage) = message
        .get("usage")
        .and_then(|usage| serde_json::from_value::<Usage>(usage.clone()).ok())
    {
        tokens.absorb(&usage);
    }
    json!({
        "id": message.get("id").cloned().unwrap_or(Value::Null),
        "object": "chat.completion",
        "model": message.get("model").cloned().unwrap_or(Value::Null),
        "choices": [{
            "index": 0,
            "message": reply,
            "finish_reason": finish_reason(
                message.get("stop_reason").and_then(Value::as_str).unwrap_or_default()
            ),
        }],
        "usage": tokens.wire(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use whelk_core::sse::ServerSentEvent;
    use whelk_core::{ChatStreamMapper, MessageId, Outcome, SessionEvent};

    fn upstream(url: &str) -> Upstream {
        Upstream {
            name: "anthropic".into(),
            base_url: url.into(),
            exposure: crate::upstream::Exposure::Cloud,
            api_key: Some("sk-test".into()),
        }
    }

    fn work_turn() -> Value {
        json!({
            "model": "claude-opus-5-5",
            "messages": [
                { "role": "system", "content": "You are the agent." },
                { "role": "user", "content": "Read the file." },
                { "role": "assistant", "content": "", "tool_calls": [
                    { "id": "toolu_1", "type": "function",
                      "function": { "name": "read_file", "arguments": "{\"path\":\"a.txt\"}" } },
                    { "id": "toolu_2", "type": "function",
                      "function": { "name": "list_dir", "arguments": "" } },
                ] },
                { "role": "tool", "tool_call_id": "toolu_1", "content": "hello" },
                { "role": "tool", "tool_call_id": "toolu_2", "content": "a.txt" },
                { "role": "user", "content": "Now summarize." },
            ],
            "tools": [
                { "type": "function", "function": { "name": "read_file", "description": "Read.",
                  "parameters": { "type": "object", "properties": { "path": { "type": "string" } } } } },
                { "type": "function", "function": { "name": "list_dir", "description": "List.",
                  "parameters": { "type": "object", "properties": {} } } },
            ],
            "tool_choice": "auto",
            "stream": true,
            "stream_options": { "include_usage": true },
            "max_tokens": 2048,
        })
    }

    #[test]
    fn only_the_anthropic_host_speaks_the_messages_api() {
        assert!(speaks_messages(&upstream("https://api.anthropic.com/v1")));
        assert!(!speaks_messages(&upstream("https://api.openai.com/v1")));
        assert!(!speaks_messages(&upstream("http://127.0.0.1:1234/v1")));
        assert!(!speaks_messages(&upstream(
            "https://api.anthropic.com.example.net/v1"
        )));
    }

    #[test]
    fn a_work_turn_marks_the_tools_the_system_and_the_trailing_turn_for_the_cache() {
        let body = messages_request(&work_turn(), &ThinkingMemory::default()).0;
        assert_eq!(body["cache_control"], json!({ "type": "ephemeral" }));
        assert_eq!(
            body["system"][0]["cache_control"],
            json!({ "type": "ephemeral" })
        );
        assert_eq!(body["system"][0]["text"], "You are the agent.");
        assert_eq!(
            body["tools"][1]["cache_control"],
            json!({ "type": "ephemeral" })
        );
        assert!(body["tools"][0].get("cache_control").is_none());
        assert_eq!(
            body["tools"][0]["input_schema"]["properties"]["path"]["type"],
            "string"
        );
        let marks = body.to_string().matches("\"cache_control\"").count();
        assert!(
            marks <= 4,
            "the API takes at most four breakpoints, got {marks}"
        );
    }

    #[test]
    fn a_work_turn_becomes_alternating_messages_with_tool_results_in_one_user_turn() {
        let body = messages_request(&work_turn(), &ThinkingMemory::default()).0;
        let roles: Vec<&str> = body["messages"]
            .as_array()
            .unwrap()
            .iter()
            .map(|message| message["role"].as_str().unwrap())
            .collect();
        assert_eq!(roles, ["user", "assistant", "user"]);
        let assistant = &body["messages"][1]["content"];
        assert_eq!(assistant[0]["type"], "tool_use");
        assert_eq!(assistant[0]["input"], json!({ "path": "a.txt" }));
        assert_eq!(assistant[1]["input"], json!({}));
        let results = &body["messages"][2]["content"];
        assert_eq!(results[0]["type"], "tool_result");
        assert_eq!(results[0]["tool_use_id"], "toolu_1");
        assert_eq!(results[1]["tool_use_id"], "toolu_2");
        assert_eq!(
            results[2],
            json!({ "type": "text", "text": "Now summarize." })
        );
        assert_eq!(body["max_tokens"], 2048);
        assert_eq!(body["tool_choice"], json!({ "type": "auto" }));
        assert!(body.get("stream_options").is_none());
    }

    #[test]
    fn a_remembered_round_goes_back_with_its_thinking_first() {
        let mut memory = ThinkingMemory::default();
        let thinking = json!({ "type": "thinking", "thinking": "", "signature": "sig" });
        memory.remember("toolu_1".into(), vec![thinking.clone()]);
        let body = messages_request(&work_turn(), &memory).0;
        assert_eq!(body["messages"][1]["content"][0], thinking);
        assert_eq!(body["messages"][1]["content"][1]["type"], "tool_use");
    }

    #[test]
    fn the_same_turn_translates_to_the_same_bytes_so_the_prefix_stays_cached() {
        let memory = ThinkingMemory::default();
        assert_eq!(
            messages_request(&work_turn(), &memory).0.to_string(),
            messages_request(&work_turn(), &memory).0.to_string()
        );
    }

    #[test]
    fn a_plain_chat_has_no_tools_and_takes_the_default_answer_limit() {
        let body = messages_request(
            &json!({
                "model": "claude-sonnet-5-5",
                "messages": [
                    { "role": "user", "content": [
                        { "type": "text", "text": "What is this?" },
                        { "type": "image_url", "image_url": { "url": "data:image/png;base64,AAAA" } },
                    ] },
                ],
                "stop": "END",
                "temperature": 1.4,
            }),
            &ThinkingMemory::default(),
        )
        .0;
        assert!(body.get("tools").is_none());
        assert!(body.get("system").is_none());
        assert_eq!(body["max_tokens"], DEFAULT_MAX_TOKENS);
        assert_eq!(body["stop_sequences"], json!(["END"]));
        assert_eq!(body["temperature"], 1.0);
        assert_eq!(
            body["messages"][0]["content"][1]["source"],
            json!({ "type": "base64", "media_type": "image/png", "data": "AAAA" })
        );
    }

    #[test]
    fn a_reasoning_effort_becomes_a_thinking_block_with_room_above_the_budget() {
        let body = messages_request(
            &json!({
                "model": "claude-sonnet-5-5",
                "messages": [{ "role": "user", "content": "think hard" }],
                "max_tokens": 4096,
                "reasoning_effort": "high",
                "temperature": 0.7,
            }),
            &ThinkingMemory::default(),
        )
        .0;
        assert_eq!(
            body["thinking"],
            json!({ "type": "enabled", "budget_tokens": 32768 })
        );
        assert_eq!(body["max_tokens"], json!(4096u64 + 32768));
        assert!(body.get("temperature").is_none());
    }

    #[test]
    fn an_unknown_reasoning_effort_stays_a_plain_chat() {
        let body = messages_request(
            &json!({
                "model": "claude-sonnet-5-5",
                "messages": [{ "role": "user", "content": "hi" }],
                "reasoning_effort": "turbo",
                "temperature": 0.5,
            }),
            &ThinkingMemory::default(),
        )
        .0;
        assert!(body.get("thinking").is_none());
        assert_eq!(body["max_tokens"], DEFAULT_MAX_TOKENS);
        assert_eq!(body["temperature"], 0.5);
    }

    #[test]
    fn the_memory_forgets_the_oldest_round_when_full() {
        let mut memory = ThinkingMemory::default();
        for n in 0..=MAX_REMEMBERED_ROUNDS {
            memory.remember(format!("toolu_{n}"), vec![json!({ "type": "thinking" })]);
        }
        assert!(memory.recall("toolu_0").is_none());
        assert!(memory
            .recall(&format!("toolu_{MAX_REMEMBERED_ROUNDS}"))
            .is_some());
    }

    const STREAM: &[&str] = &[
        r#"{"type":"message_start","message":{"id":"msg_1","model":"claude-opus-5-5","usage":{"input_tokens":12,"cache_read_input_tokens":3000,"cache_creation_input_tokens":40,"output_tokens":1}}}"#,
        r#"{"type":"content_block_start","index":0,"content_block":{"type":"thinking","thinking":"","signature":""}}"#,
        r#"{"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"Plan."}}"#,
        r#"{"type":"content_block_delta","index":0,"delta":{"type":"signature_delta","signature":"sig-1"}}"#,
        r#"{"type":"content_block_stop","index":0}"#,
        r#"{"type":"content_block_start","index":1,"content_block":{"type":"text","text":""}}"#,
        r#"{"type":"content_block_delta","index":1,"delta":{"type":"text_delta","text":"Reading it."}}"#,
        r#"{"type":"content_block_stop","index":1}"#,
        r#"{"type":"ping"}"#,
        r#"{"type":"content_block_start","index":2,"content_block":{"type":"tool_use","id":"toolu_9","name":"read_file","input":{}}}"#,
        r#"{"type":"content_block_delta","index":2,"delta":{"type":"input_json_delta","partial_json":"{\"path\":"}}"#,
        r#"{"type":"content_block_delta","index":2,"delta":{"type":"input_json_delta","partial_json":"\"a.txt\"}"}}"#,
        r#"{"type":"content_block_stop","index":2}"#,
        r#"{"type":"message_delta","delta":{"stop_reason":"tool_use"},"usage":{"output_tokens":30}}"#,
        r#"{"type":"message_stop"}"#,
    ];

    fn encode(include_usage: bool) -> (ChunkEncoder, Vec<String>) {
        let mut encoder = ChunkEncoder::new("claude-opus-5-5", include_usage, ToolNames::default());
        let frames = STREAM.iter().flat_map(|data| encoder.feed(data)).collect();
        (encoder, frames)
    }

    fn events_of(frames: &[String]) -> Vec<SessionEvent> {
        let mut mapper = ChatStreamMapper::new(MessageId::from("m1"), "claude-opus-5-5");
        let mut events: Vec<SessionEvent> = frames
            .iter()
            .flat_map(|frame| {
                mapper.map(&ServerSentEvent {
                    event: None,
                    data: frame.strip_prefix("data: ").unwrap().trim_end().to_string(),
                    last_event_id: None,
                    retry: None,
                })
            })
            .collect();
        assert!(mapper.saw_done());
        assert_eq!(mapper.finish_reason(), Some("tool_calls"));
        events.extend(mapper.finish(Outcome::Completed));
        events
    }

    #[test]
    fn the_native_stream_reaches_the_chat_mapper_as_text_reasoning_a_tool_call_and_usage() {
        let (_, frames) = encode(true);
        let events = events_of(&frames);
        let json = serde_json::to_string(&events).unwrap();
        assert!(json.contains("Reading it."), "{json}");
        assert!(json.contains("Plan."), "{json}");
        assert!(json.contains("read_file"), "{json}");
        assert!(json.contains("toolu_9"), "{json}");
        let arguments: String = events
            .iter()
            .filter_map(|event| match event {
                SessionEvent::ToolCallUpdate(update) => Some(update.arguments_fragment.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(arguments, r#"{"path":"a.txt"}"#);
        let usage = frames
            .iter()
            .find(|frame| frame.contains("\"usage\""))
            .expect("a usage chunk");
        assert!(usage.contains(r#""prompt_tokens":3052"#), "{usage}");
        assert!(usage.contains(r#""cached_tokens":3000"#), "{usage}");
        assert!(usage.contains(r#""completion_tokens":30"#), "{usage}");
    }

    #[test]
    fn the_usage_chunk_is_sent_only_when_asked() {
        let (_, frames) = encode(false);
        assert!(!frames.iter().any(|frame| frame.contains("\"usage\"")));
        assert_eq!(frames.last().unwrap(), "data: [DONE]\n\n");
    }

    #[test]
    fn the_stream_remembers_its_thinking_under_the_first_tool_call() {
        let (encoder, _) = encode(false);
        let (id, blocks) = encoder.round().expect("a round with thinking");
        assert_eq!(id, "toolu_9");
        assert_eq!(
            blocks,
            vec![json!({ "type": "thinking", "thinking": "Plan.", "signature": "sig-1" })]
        );
    }

    #[test]
    fn an_error_event_becomes_an_error_chunk_the_chat_mapper_reports() {
        let mut encoder = ChunkEncoder::new("claude-opus-5-5", false, ToolNames::default());
        encoder.feed(STREAM[0]);
        let frames = encoder
            .feed(r#"{"type":"error","error":{"type":"overloaded_error","message":"Overloaded"}}"#);
        assert_eq!(frames.len(), 1);
        assert!(frames[0].contains("Overloaded"));
        assert!(encoder.feed(STREAM[14]).is_empty());
    }

    #[test]
    fn a_whole_message_becomes_a_chat_completion() {
        let message = json!({
            "id": "msg_2",
            "model": "claude-opus-5-5",
            "stop_reason": "tool_use",
            "content": [
                { "type": "thinking", "thinking": "", "signature": "s" },
                { "type": "text", "text": "Sure." },
                { "type": "tool_use", "id": "toolu_3", "name": "grep", "input": { "q": "x" } },
            ],
            "usage": { "input_tokens": 5, "cache_read_input_tokens": 100, "output_tokens": 7 },
        });
        let reply = completion_json(&message, &ToolNames::default());
        assert_eq!(reply["choices"][0]["message"]["content"], "Sure.");
        assert_eq!(reply["choices"][0]["finish_reason"], "tool_calls");
        assert_eq!(
            reply["choices"][0]["message"]["tool_calls"][0]["function"]["arguments"],
            r#"{"q":"x"}"#
        );
        assert_eq!(reply["usage"]["prompt_tokens"], 105);
        assert_eq!(
            reply["usage"]["prompt_tokens_details"]["cached_tokens"],
            100
        );
        let (id, blocks) = round_of(&message).unwrap();
        assert_eq!(id, "toolu_3");
        assert_eq!(blocks.len(), 1);
    }

    #[test]
    fn a_dotted_connector_tool_round_trips_under_a_safe_name() {
        let chat = json!({
            "model": "claude-opus-5-5",
            "messages": [
                { "role": "user", "content": "Search." },
                { "role": "assistant", "content": "", "tool_calls": [
                    { "id": "toolu_1", "type": "function",
                      "function": { "name": "searxng.search", "arguments": "{}" } },
                ] },
                { "role": "tool", "tool_call_id": "toolu_1", "content": "none" },
            ],
            "tools": [
                { "type": "function", "function": { "name": "searxng_search", "parameters": {} } },
                { "type": "function", "function": { "name": "searxng.search", "parameters": {} } },
            ],
            "tool_choice": { "type": "function", "function": { "name": "searxng.search" } },
            "stream": true,
        });
        let (body, names) = messages_request(&chat, &ThinkingMemory::default());
        assert_eq!(body["tools"][0]["name"], "searxng_search");
        assert_eq!(body["tools"][1]["name"], "searxng_search_2");
        assert_eq!(
            body["messages"][1]["content"][0]["name"],
            "searxng_search_2"
        );
        assert_eq!(body["tool_choice"]["name"], "searxng_search_2");
        let wire = body.to_string();
        assert!(!wire.contains("searxng.search"), "{wire}");

        let mut encoder = ChunkEncoder::new("claude-opus-5-5", false, names.clone());
        let frames: Vec<String> = [
            STREAM[0],
            r#"{"type":"content_block_start","index":0,"content_block":{"type":"tool_use","id":"toolu_2","name":"searxng_search_2","input":{}}}"#,
            r#"{"type":"message_delta","delta":{"stop_reason":"tool_use"},"usage":{"output_tokens":3}}"#,
            r#"{"type":"message_stop"}"#,
        ]
        .iter()
        .flat_map(|data| encoder.feed(data))
        .collect();
        let events = serde_json::to_string(&events_of(&frames)).unwrap();
        assert!(events.contains(r#""searxng.search""#), "{events}");
        assert!(!events.contains("searxng_search_2"), "{events}");

        let reply = completion_json(
            &json!({ "content": [
                { "type": "tool_use", "id": "toolu_3", "name": "searxng_search", "input": {} },
                { "type": "tool_use", "id": "toolu_4", "name": "searxng_search_2", "input": {} },
            ] }),
            &names,
        );
        let calls = &reply["choices"][0]["message"]["tool_calls"];
        assert_eq!(calls[0]["function"]["name"], "searxng_search");
        assert_eq!(calls[1]["function"]["name"], "searxng.search");
    }

    #[test]
    fn a_long_unsafe_name_is_cut_to_the_api_limit_and_stays_unique() {
        let long = format!("{}.tool", "x".repeat(80));
        let other = format!("{}.tool2", "x".repeat(80));
        let chat = json!({
            "tools": [
                { "type": "function", "function": { "name": long } },
                { "type": "function", "function": { "name": other } },
            ],
        });
        let names = ToolNames::of(&chat);
        let first = names.to_safe(&long);
        let second = names.to_safe(&other);
        assert!(is_safe_name(&first) && is_safe_name(&second));
        assert_ne!(first, second);
        assert_eq!(names.to_original(&first), long);
        assert_eq!(names.to_original(&second), other);
    }
}
