//! An Anthropic Messages API ingress (WHK-1823). It lets a tool that speaks
//! the Anthropic Messages API, such as Claude Code, point at Whelk Server.
//!
//! The ingress is a translation only. It maps an incoming Anthropic request to
//! the server's OpenAI-compatible `/v1/chat/completions` body, and it maps the
//! OpenAI streaming reply back to Anthropic server-sent events. It holds no
//! model and meters nothing (tenet 6). The operator still names the endpoint
//! (tenet 3); this module never names a host.
//!
//! The existing `whelk-core` Anthropic code is the cloud exit (the app talks
//! to Anthropic). This is the opposite direction, so it is its own module and
//! lives in the server.

use serde_json::{json, Map, Value};

/// Map an Anthropic Messages request body to an OpenAI chat-completions body.
/// The caller sends the result to the server's own `/chat/completions` path.
pub fn openai_request_from_anthropic(body: &Value) -> Result<Value, String> {
    let obj = body
        .as_object()
        .ok_or_else(|| "the request body must be a JSON object".to_string())?;
    let model = obj
        .get("model")
        .and_then(Value::as_str)
        .filter(|m| !m.is_empty())
        .ok_or_else(|| "the request needs a `model`".to_string())?;

    let mut messages: Vec<Value> = Vec::new();
    if let Some(system) = obj.get("system") {
        if let Some(text) = system_text(system) {
            if !text.is_empty() {
                messages.push(json!({ "role": "system", "content": text }));
            }
        }
    }
    let rows = obj
        .get("messages")
        .and_then(Value::as_array)
        .ok_or_else(|| "the request needs a `messages` array".to_string())?;
    for row in rows {
        append_message(row, &mut messages)?;
    }

    let mut out = Map::new();
    out.insert("model".into(), json!(model));
    out.insert("messages".into(), Value::Array(messages));
    out.insert("stream".into(), json!(streaming(obj)));
    if let Some(max) = obj.get("max_tokens").and_then(Value::as_i64) {
        out.insert("max_tokens".into(), json!(max));
    }
    for key in ["temperature", "top_p"] {
        if let Some(v) = obj.get(key) {
            out.insert(key.into(), v.clone());
        }
    }
    if let Some(stop) = obj.get("stop_sequences") {
        out.insert("stop".into(), stop.clone());
    }
    if let Some(tools) = obj.get("tools").and_then(Value::as_array) {
        let mapped: Vec<Value> = tools.iter().filter_map(tool_to_openai).collect();
        if !mapped.is_empty() {
            out.insert("tools".into(), Value::Array(mapped));
        }
    }
    if let Some(choice) = obj.get("tool_choice") {
        if let Some(mapped) = tool_choice_to_openai(choice) {
            out.insert("tool_choice".into(), mapped);
        }
    }
    Ok(Value::Object(out))
}

/// Whether the client asked for a stream. Anthropic defaults to a single JSON
/// reply, so the ingress streams only when `stream` is true.
pub fn streaming(body: &Map<String, Value>) -> bool {
    body.get("stream").and_then(Value::as_bool).unwrap_or(false)
}

/// The system prompt, which Anthropic sends as a string or as an array of text
/// blocks.
fn system_text(system: &Value) -> Option<String> {
    match system {
        Value::String(text) => Some(text.clone()),
        Value::Array(blocks) => {
            let joined = blocks
                .iter()
                .filter_map(|b| b.get("text").and_then(Value::as_str))
                .collect::<Vec<_>>()
                .join("\n\n");
            Some(joined)
        }
        _ => None,
    }
}

fn append_message(row: &Value, out: &mut Vec<Value>) -> Result<(), String> {
    let role = row.get("role").and_then(Value::as_str).unwrap_or("user");
    let content = row
        .get("content")
        .ok_or_else(|| "a message has no `content`".to_string())?;

    // The simple form: content is a string.
    if let Some(text) = content.as_str() {
        out.push(json!({ "role": role, "content": text }));
        return Ok(());
    }
    let Some(blocks) = content.as_array() else {
        return Err("a message `content` must be a string or an array of blocks".to_string());
    };

    // An assistant turn carries text and tool_use blocks. A user turn carries
    // text, images and tool_result blocks. A tool_result maps to its own
    // OpenAI `tool` message, so split the blocks accordingly.
    let mut text_parts: Vec<Value> = Vec::new();
    let mut tool_calls: Vec<Value> = Vec::new();
    let mut tool_results: Vec<Value> = Vec::new();
    let mut plain_text = String::new();
    let mut only_plain_text = true;

    for block in blocks {
        let kind = block.get("type").and_then(Value::as_str).unwrap_or("");
        match kind {
            "text" => {
                let text = block.get("text").and_then(Value::as_str).unwrap_or("");
                if !plain_text.is_empty() {
                    plain_text.push('\n');
                }
                plain_text.push_str(text);
                text_parts.push(json!({ "type": "text", "text": text }));
            }
            "image" => {
                only_plain_text = false;
                if let Some(part) = image_to_openai(block) {
                    text_parts.push(part);
                }
            }
            "tool_use" => {
                tool_calls.push(json!({
                    "id": block.get("id").and_then(Value::as_str).unwrap_or(""),
                    "type": "function",
                    "function": {
                        "name": block.get("name").and_then(Value::as_str).unwrap_or(""),
                        "arguments": block.get("input").map(ToString::to_string).unwrap_or_else(|| "{}".to_string()),
                    }
                }));
            }
            "tool_result" => {
                tool_results.push(json!({
                    "role": "tool",
                    "tool_call_id": block.get("tool_use_id").and_then(Value::as_str).unwrap_or(""),
                    "content": tool_result_text(block),
                }));
            }
            _ => {}
        }
    }

    if !tool_calls.is_empty() {
        let mut msg = Map::new();
        msg.insert("role".into(), json!("assistant"));
        if !plain_text.is_empty() {
            msg.insert("content".into(), json!(plain_text));
        } else {
            msg.insert("content".into(), Value::Null);
        }
        msg.insert("tool_calls".into(), Value::Array(tool_calls));
        out.push(Value::Object(msg));
    } else if !text_parts.is_empty() {
        let content = if only_plain_text {
            json!(plain_text)
        } else {
            Value::Array(text_parts)
        };
        out.push(json!({ "role": role, "content": content }));
    }
    out.extend(tool_results);
    Ok(())
}

fn tool_result_text(block: &Value) -> String {
    match block.get("content") {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Array(parts)) => parts
            .iter()
            .filter_map(|p| p.get("text").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

fn image_to_openai(block: &Value) -> Option<Value> {
    let source = block.get("source")?;
    let media_type = source.get("media_type").and_then(Value::as_str)?;
    let data = source.get("data").and_then(Value::as_str)?;
    Some(json!({
        "type": "image_url",
        "image_url": { "url": format!("data:{media_type};base64,{data}") }
    }))
}

fn tool_to_openai(tool: &Value) -> Option<Value> {
    let name = tool.get("name").and_then(Value::as_str)?;
    let mut function = Map::new();
    function.insert("name".into(), json!(name));
    if let Some(desc) = tool.get("description").and_then(Value::as_str) {
        function.insert("description".into(), json!(desc));
    }
    if let Some(schema) = tool.get("input_schema") {
        function.insert("parameters".into(), schema.clone());
    }
    Some(json!({ "type": "function", "function": Value::Object(function) }))
}

fn tool_choice_to_openai(choice: &Value) -> Option<Value> {
    let kind = choice.get("type").and_then(Value::as_str)?;
    Some(match kind {
        "auto" => json!("auto"),
        "any" => json!("required"),
        "tool" => json!({
            "type": "function",
            "function": { "name": choice.get("name").and_then(Value::as_str).unwrap_or("") }
        }),
        _ => return None,
    })
}

/// A mapped stop reason, Anthropic spelling.
fn stop_reason(openai: &str) -> &'static str {
    match openai {
        "length" => "max_tokens",
        "tool_calls" => "tool_use",
        "content_filter" => "stop_sequence",
        _ => "end_turn",
    }
}

/// Encodes an OpenAI chat-completions stream into Anthropic Messages events.
/// It frames the reply the way the Anthropic API does: one message_start, a
/// content block per text run and per tool call, a message_delta with the stop
/// reason and the output tokens, and a message_stop.
pub struct StreamEncoder {
    message_id: String,
    model: String,
    started: bool,
    next_index: i64,
    text_index: Option<i64>,
    tool_index: std::collections::HashMap<i64, i64>,
    finish: Option<String>,
    input_tokens: i64,
    output_tokens: i64,
    stopped: bool,
}

impl StreamEncoder {
    pub fn new(message_id: impl Into<String>, model: impl Into<String>) -> Self {
        StreamEncoder {
            message_id: message_id.into(),
            model: model.into(),
            started: false,
            next_index: 0,
            text_index: None,
            tool_index: std::collections::HashMap::new(),
            finish: None,
            input_tokens: 0,
            output_tokens: 0,
            stopped: false,
        }
    }

    fn start_events(&mut self) -> Vec<Value> {
        if self.started {
            return Vec::new();
        }
        self.started = true;
        vec![json!({
            "type": "message_start",
            "message": {
                "id": self.message_id,
                "type": "message",
                "role": "assistant",
                "model": self.model,
                "content": [],
                "stop_reason": Value::Null,
                "stop_sequence": Value::Null,
                "usage": { "input_tokens": self.input_tokens, "output_tokens": 0 }
            }
        })]
    }

    /// Feed one OpenAI chunk (the JSON after `data: `). Returns the Anthropic
    /// events it produces, in order.
    pub fn push(&mut self, chunk: &Value) -> Vec<Value> {
        if self.stopped {
            return Vec::new();
        }
        let mut events = self.start_events();
        self.absorb_usage(chunk.get("usage"));
        let Some(choice) = chunk
            .get("choices")
            .and_then(Value::as_array)
            .and_then(|c| c.first())
        else {
            return events;
        };
        let delta = choice.get("delta").cloned().unwrap_or(Value::Null);
        if let Some(text) = delta.get("content").and_then(Value::as_str) {
            if !text.is_empty() {
                events.extend(self.text_delta(text));
            }
        }
        if let Some(calls) = delta.get("tool_calls").and_then(Value::as_array) {
            for call in calls {
                events.extend(self.tool_delta(call));
            }
        }
        if let Some(reason) = choice.get("finish_reason").and_then(Value::as_str) {
            self.finish = Some(reason.to_string());
        }
        events
    }

    fn absorb_usage(&mut self, usage: Option<&Value>) {
        let Some(usage) = usage else { return };
        if let Some(input) = usage.get("prompt_tokens").and_then(Value::as_i64) {
            self.input_tokens = input.max(self.input_tokens);
        }
        if let Some(output) = usage.get("completion_tokens").and_then(Value::as_i64) {
            self.output_tokens = output.max(self.output_tokens);
        }
    }

    fn text_delta(&mut self, text: &str) -> Vec<Value> {
        let mut events = Vec::new();
        let index = match self.text_index {
            Some(index) => index,
            None => {
                let index = self.next_index;
                self.next_index += 1;
                self.text_index = Some(index);
                events.push(json!({
                    "type": "content_block_start",
                    "index": index,
                    "content_block": { "type": "text", "text": "" }
                }));
                index
            }
        };
        events.push(json!({
            "type": "content_block_delta",
            "index": index,
            "delta": { "type": "text_delta", "text": text }
        }));
        events
    }

    fn tool_delta(&mut self, call: &Value) -> Vec<Value> {
        let openai_index = call.get("index").and_then(Value::as_i64).unwrap_or(0);
        let mut events = Vec::new();
        let index = match self.tool_index.get(&openai_index) {
            Some(index) => *index,
            None => {
                // A new tool call closes an open text block, because Anthropic
                // frames one content block at a time.
                if let Some(text) = self.text_index.take() {
                    events.push(json!({ "type": "content_block_stop", "index": text }));
                }
                let index = self.next_index;
                self.next_index += 1;
                self.tool_index.insert(openai_index, index);
                let id = call
                    .get("id")
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .unwrap_or_else(|| format!("{}-tool-{index}", self.message_id));
                let name = call
                    .get("function")
                    .and_then(|f| f.get("name"))
                    .and_then(Value::as_str)
                    .unwrap_or("");
                events.push(json!({
                    "type": "content_block_start",
                    "index": index,
                    "content_block": { "type": "tool_use", "id": id, "name": name, "input": {} }
                }));
                index
            }
        };
        if let Some(fragment) = call
            .get("function")
            .and_then(|f| f.get("arguments"))
            .and_then(Value::as_str)
            .filter(|f| !f.is_empty())
        {
            events.push(json!({
                "type": "content_block_delta",
                "index": index,
                "delta": { "type": "input_json_delta", "partial_json": fragment }
            }));
        }
        events
    }

    /// Close every open block and emit the final message events.
    pub fn finish(&mut self) -> Vec<Value> {
        if self.stopped {
            return Vec::new();
        }
        let mut events = self.start_events();
        if let Some(index) = self.text_index.take() {
            events.push(json!({ "type": "content_block_stop", "index": index }));
        }
        let mut tool_indices: Vec<i64> = self.tool_index.values().copied().collect();
        tool_indices.sort_unstable();
        for index in tool_indices {
            events.push(json!({ "type": "content_block_stop", "index": index }));
        }
        self.tool_index.clear();
        let reason = stop_reason(self.finish.as_deref().unwrap_or("stop"));
        events.push(json!({
            "type": "message_delta",
            "delta": { "stop_reason": reason, "stop_sequence": Value::Null },
            "usage": { "output_tokens": self.output_tokens }
        }));
        events.push(json!({ "type": "message_stop" }));
        self.stopped = true;
        events
    }

    /// The single non-streaming reply, assembled from the whole OpenAI stream.
    /// Anthropic returns one message object when the client did not ask to
    /// stream.
    pub fn message_body(message_id: &str, model: &str, chunks: &[Value]) -> Value {
        let mut encoder = StreamEncoder::new(message_id, model);
        let mut text = String::new();
        let mut tools: Vec<(String, String, String)> = Vec::new();
        for chunk in chunks {
            for event in encoder.push(chunk) {
                collect(&event, &mut text, &mut tools);
            }
        }
        for event in encoder.finish() {
            collect(&event, &mut text, &mut tools);
        }
        let mut content: Vec<Value> = Vec::new();
        if !text.is_empty() {
            content.push(json!({ "type": "text", "text": text }));
        }
        for (id, name, args) in tools {
            let input: Value = serde_json::from_str(&args).unwrap_or_else(|_| json!({}));
            content.push(json!({ "type": "tool_use", "id": id, "name": name, "input": input }));
        }
        json!({
            "id": message_id,
            "type": "message",
            "role": "assistant",
            "model": model,
            "content": content,
            "stop_reason": stop_reason(encoder.finish.as_deref().unwrap_or("stop")),
            "stop_sequence": Value::Null,
            "usage": { "input_tokens": encoder.input_tokens, "output_tokens": encoder.output_tokens }
        })
    }
}

fn collect(event: &Value, text: &mut String, tools: &mut Vec<(String, String, String)>) {
    match event.get("type").and_then(Value::as_str) {
        Some("content_block_start") => {
            if let Some(block) = event.get("content_block") {
                if block.get("type").and_then(Value::as_str) == Some("tool_use") {
                    tools.push((
                        block
                            .get("id")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string(),
                        block
                            .get("name")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string(),
                        String::new(),
                    ));
                }
            }
        }
        Some("content_block_delta") => {
            if let Some(delta) = event.get("delta") {
                match delta.get("type").and_then(Value::as_str) {
                    Some("text_delta") => {
                        text.push_str(delta.get("text").and_then(Value::as_str).unwrap_or(""));
                    }
                    Some("input_json_delta") => {
                        if let Some(last) = tools.last_mut() {
                            last.2.push_str(
                                delta
                                    .get("partial_json")
                                    .and_then(Value::as_str)
                                    .unwrap_or(""),
                            );
                        }
                    }
                    _ => {}
                }
            }
        }
        _ => {}
    }
}

/// Format one Anthropic event as a server-sent event, with the named event
/// line the Anthropic API sends and the JSON data line.
pub fn sse(event: &Value) -> String {
    let name = event
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or("message");
    format!("event: {name}\ndata: {event}\n\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chunk(delta: Value, finish: Option<&str>) -> Value {
        json!({
            "id": "c",
            "object": "chat.completion.chunk",
            "model": "m",
            "choices": [{ "index": 0, "delta": delta, "finish_reason": finish }]
        })
    }

    #[test]
    fn a_string_message_and_system_map_to_openai() {
        let body = json!({
            "model": "qwen",
            "system": "be brief",
            "max_tokens": 100,
            "messages": [{ "role": "user", "content": "hi" }]
        });
        let out = openai_request_from_anthropic(&body).unwrap();
        assert_eq!(out["model"], "qwen");
        assert_eq!(out["max_tokens"], 100);
        assert_eq!(out["messages"][0]["role"], "system");
        assert_eq!(out["messages"][0]["content"], "be brief");
        assert_eq!(out["messages"][1]["role"], "user");
        assert_eq!(out["messages"][1]["content"], "hi");
    }

    #[test]
    fn a_missing_model_or_messages_is_refused() {
        assert!(openai_request_from_anthropic(&json!({ "messages": [] })).is_err());
        assert!(openai_request_from_anthropic(&json!({ "model": "m" })).is_err());
    }

    #[test]
    fn tools_and_tool_choice_map_to_openai() {
        let body = json!({
            "model": "m",
            "messages": [{ "role": "user", "content": "x" }],
            "tools": [{ "name": "read", "description": "read a file", "input_schema": { "type": "object" } }],
            "tool_choice": { "type": "any" }
        });
        let out = openai_request_from_anthropic(&body).unwrap();
        assert_eq!(out["tools"][0]["type"], "function");
        assert_eq!(out["tools"][0]["function"]["name"], "read");
        assert_eq!(out["tools"][0]["function"]["parameters"]["type"], "object");
        assert_eq!(out["tool_choice"], "required");
    }

    #[test]
    fn an_assistant_tool_use_and_a_user_tool_result_round_trip() {
        let body = json!({
            "model": "m",
            "messages": [
                { "role": "assistant", "content": [
                    { "type": "text", "text": "I will read it" },
                    { "type": "tool_use", "id": "t1", "name": "read", "input": { "path": "a.rs" } }
                ]},
                { "role": "user", "content": [
                    { "type": "tool_result", "tool_use_id": "t1", "content": "file body" }
                ]}
            ]
        });
        let out = openai_request_from_anthropic(&body).unwrap();
        let msgs = out["messages"].as_array().unwrap();
        assert_eq!(msgs[0]["role"], "assistant");
        assert_eq!(msgs[0]["content"], "I will read it");
        assert_eq!(msgs[0]["tool_calls"][0]["id"], "t1");
        assert_eq!(msgs[0]["tool_calls"][0]["function"]["name"], "read");
        assert_eq!(
            msgs[0]["tool_calls"][0]["function"]["arguments"],
            "{\"path\":\"a.rs\"}"
        );
        assert_eq!(msgs[1]["role"], "tool");
        assert_eq!(msgs[1]["tool_call_id"], "t1");
        assert_eq!(msgs[1]["content"], "file body");
    }

    #[test]
    fn a_text_stream_frames_one_text_block() {
        let mut enc = StreamEncoder::new("m1", "qwen");
        let mut events: Vec<Value> = Vec::new();
        events.extend(enc.push(&chunk(json!({ "role": "assistant", "content": "" }), None)));
        events.extend(enc.push(&chunk(json!({ "content": "Hel" }), None)));
        events.extend(enc.push(&chunk(json!({ "content": "lo" }), Some("stop"))));
        events.extend(enc.finish());
        let types: Vec<&str> = events.iter().map(|e| e["type"].as_str().unwrap()).collect();
        assert_eq!(
            types,
            [
                "message_start",
                "content_block_start",
                "content_block_delta",
                "content_block_delta",
                "content_block_stop",
                "message_delta",
                "message_stop"
            ]
        );
        assert_eq!(events[2]["delta"]["text"], "Hel");
        assert_eq!(events[5]["delta"]["stop_reason"], "end_turn");
    }

    #[test]
    fn a_tool_call_stream_frames_a_tool_use_block_and_maps_the_stop_reason() {
        let mut enc = StreamEncoder::new("m1", "qwen");
        let mut events: Vec<Value> = Vec::new();
        events.extend(enc.push(&chunk(
            json!({ "tool_calls": [{ "index": 0, "id": "t1", "type": "function", "function": { "name": "read", "arguments": "" } }] }),
            None,
        )));
        events.extend(enc.push(&chunk(
            json!({ "tool_calls": [{ "index": 0, "function": { "arguments": "{\"path\":" } }] }),
            None,
        )));
        events.extend(enc.push(&chunk(
            json!({ "tool_calls": [{ "index": 0, "function": { "arguments": "\"a\"}" } }] }),
            Some("tool_calls"),
        )));
        events.extend(enc.finish());
        let start = events
            .iter()
            .find(|e| e["type"] == "content_block_start")
            .unwrap();
        assert_eq!(start["content_block"]["type"], "tool_use");
        assert_eq!(start["content_block"]["name"], "read");
        let fragments: String = events
            .iter()
            .filter(|e| e["type"] == "content_block_delta")
            .map(|e| e["delta"]["partial_json"].as_str().unwrap_or(""))
            .collect();
        assert_eq!(fragments, "{\"path\":\"a\"}");
        let delta = events
            .iter()
            .find(|e| e["type"] == "message_delta")
            .unwrap();
        assert_eq!(delta["delta"]["stop_reason"], "tool_use");
    }

    #[test]
    fn a_non_stream_reply_assembles_one_message() {
        let chunks = vec![
            chunk(json!({ "content": "Hi " }), None),
            chunk(json!({ "content": "there" }), Some("stop")),
        ];
        let body = StreamEncoder::message_body("m1", "qwen", &chunks);
        assert_eq!(body["type"], "message");
        assert_eq!(body["content"][0]["type"], "text");
        assert_eq!(body["content"][0]["text"], "Hi there");
        assert_eq!(body["stop_reason"], "end_turn");
    }

    #[test]
    fn usage_is_carried_into_the_message_delta() {
        let mut enc = StreamEncoder::new("m1", "qwen");
        let _ = enc.push(&json!({
            "choices": [{ "index": 0, "delta": { "content": "x" }, "finish_reason": "stop" }],
            "usage": { "prompt_tokens": 12, "completion_tokens": 3 }
        }));
        let tail = enc.finish();
        let delta = tail.iter().find(|e| e["type"] == "message_delta").unwrap();
        assert_eq!(delta["usage"]["output_tokens"], 3);
    }

    #[test]
    fn the_sse_frame_has_an_event_line_and_a_data_line() {
        let frame = sse(&json!({ "type": "message_stop" }));
        assert!(frame.starts_with("event: message_stop\n"));
        assert!(frame.contains("\ndata: {"));
        assert!(frame.ends_with("\n\n"));
    }
}
