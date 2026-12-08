use serde_json::{json, Value};

pub const MODEL_ID: &str = "whelk/demo";

pub const CANNED_REPLY: &str = "This is the Whelk demo endpoint. It returns fixed text and runs no model, so this answer does not depend on what you asked.

Whelk normally talks to a server you run: Whelk Server, or a runtime such as LM Studio, Ollama, mlx-lm, vLLM or llama.cpp. You give it the address. The conversation stays on your device.

Markdown renders here exactly as it does against a real server:

```swift
struct Layer {
    let mineral: Mineral
    let laidDown: Date
}
```

1. The record is yours, and it stays on the device.
2. The endpoint is one you name. Whelk ships no address of its own.
3. This endpoint stores nothing, because there is nothing here to store.";

pub const TOKEN_DELAY_MS: u64 = 20;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Frame {
    Opening,
    Token(&'static str),
    Stop,
    Usage(usize),
    Done,
}

impl Frame {
    pub fn waits(&self) -> bool {
        matches!(self, Frame::Token(_))
    }

    pub fn render(&self, id: &str, created: u64) -> String {
        match self {
            Frame::Opening => sse(&chunk(
                id,
                created,
                json!({"role": "assistant", "content": ""}),
                Value::Null,
            )),
            Frame::Token(text) => sse(&chunk(id, created, json!({"content": text}), Value::Null)),
            Frame::Stop => sse(&chunk(id, created, json!({}), json!("stop"))),
            Frame::Usage(count) => sse(&json!({
                "id": id,
                "object": "chat.completion.chunk",
                "created": created,
                "model": MODEL_ID,
                "system_fingerprint": MODEL_ID,
                "choices": [],
                "usage": {
                    "prompt_tokens": 0,
                    "completion_tokens": count,
                    "total_tokens": count,
                },
            })),
            Frame::Done => "data: [DONE]\n\n".to_string(),
        }
    }
}

pub fn tokenize(text: &'static str) -> Vec<&'static str> {
    let mut tokens = Vec::new();
    let mut start = 0;
    let mut chars = text.char_indices().peekable();
    if chars.peek().is_some_and(|(_, c)| c.is_whitespace()) {
        while chars.next_if(|(_, c)| c.is_whitespace()).is_some() {}
        start = chars.peek().map_or(text.len(), |(at, _)| *at);
        tokens.push(&text[..start]);
    }
    while chars.peek().is_some() {
        while chars.next_if(|(_, c)| !c.is_whitespace()).is_some() {}
        while chars.next_if(|(_, c)| c.is_whitespace()).is_some() {}
        let end = chars.peek().map_or(text.len(), |(at, _)| *at);
        tokens.push(&text[start..end]);
        start = end;
    }
    tokens
}

pub fn stream_frames() -> Vec<Frame> {
    let tokens = tokenize(CANNED_REPLY);
    let count = tokens.len();
    let mut frames = vec![Frame::Opening];
    frames.extend(tokens.into_iter().map(Frame::Token));
    frames.extend([Frame::Stop, Frame::Usage(count), Frame::Done]);
    frames
}

pub fn stream_id(random_hex: &str) -> String {
    format!("chatcmpl-demo-{random_hex}")
}

pub fn non_stream_body(created: u64) -> String {
    json!({
        "id": "chatcmpl-demo-nonstream",
        "object": "chat.completion",
        "created": created,
        "model": MODEL_ID,
        "choices": [{
            "index": 0,
            "message": {"role": "assistant", "content": CANNED_REPLY},
            "finish_reason": "stop",
        }],
        "usage": {
            "prompt_tokens": 0,
            "completion_tokens": 0,
            "total_tokens": 0,
        },
    })
    .to_string()
}

pub fn truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Bool(flag)) => *flag,
        Some(Value::Number(number)) => number.as_f64().is_some_and(|n| n != 0.0 && !n.is_nan()),
        Some(Value::String(text)) => !text.is_empty(),
        Some(Value::Array(_)) | Some(Value::Object(_)) => true,
    }
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

pub fn uuid_prefix(bytes: &[u8; 6]) -> String {
    let hex = hex(bytes);
    format!("{}-{}", &hex[..8], &hex[8..12])
}

fn chunk(id: &str, created: u64, delta: Value, finish: Value) -> Value {
    json!({
        "id": id,
        "object": "chat.completion.chunk",
        "created": created,
        "model": MODEL_ID,
        "system_fingerprint": MODEL_ID,
        "choices": [{"index": 0, "delta": delta, "logprobs": null, "finish_reason": finish}],
    })
}

fn sse(chunk: &Value) -> String {
    format!("data: {chunk}\n\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_rejoin_to_the_reply_and_each_ends_where_the_next_word_starts() {
        let tokens = tokenize(CANNED_REPLY);
        assert_eq!(tokens.concat(), CANNED_REPLY);
        assert_eq!(tokens[0], "This ");
        assert!(tokens.iter().all(|token| !token.is_empty()));
        assert_eq!(tokenize("  a b"), vec!["  ", "a ", "b"]);
        assert_eq!(tokenize(""), Vec::<&str>::new());
    }

    #[test]
    fn a_chunk_keeps_the_field_order_of_the_wire() {
        let text = Frame::Token("hi ").render("chatcmpl-demo-x", 7);
        assert_eq!(
            text,
            "data: {\"id\":\"chatcmpl-demo-x\",\"object\":\"chat.completion.chunk\",\"created\":7,\"model\":\"whelk/demo\",\"system_fingerprint\":\"whelk/demo\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\"hi \"},\"logprobs\":null,\"finish_reason\":null}]}\n\n"
        );
    }

    #[test]
    fn truthiness_follows_javascript() {
        assert!(!truthy(None));
        assert!(!truthy(Some(&json!(null))));
        assert!(!truthy(Some(&json!(0))));
        assert!(!truthy(Some(&json!(""))));
        assert!(!truthy(Some(&json!(false))));
        assert!(truthy(Some(&json!(true))));
        assert!(truthy(Some(&json!(1))));
        assert!(truthy(Some(&json!("yes"))));
        assert!(truthy(Some(&json!([]))));
        assert!(truthy(Some(&json!({}))));
    }

    #[test]
    fn the_uuid_prefix_has_the_shape_of_the_first_thirteen_uuid_characters() {
        assert_eq!(
            uuid_prefix(&[0xab, 0xcd, 0xef, 0x01, 0x23, 0x45]),
            "abcdef01-2345"
        );
    }
}
