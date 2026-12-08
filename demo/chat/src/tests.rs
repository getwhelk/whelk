use std::cell::RefCell;

use futures_executor::block_on;
use serde_json::Value;

use super::*;

struct Fixed(bool, RefCell<Vec<String>>);

impl Limiter for Fixed {
    async fn allows(&self, key: &str) -> Result<bool, String> {
        self.1.borrow_mut().push(key.to_string());
        Ok(self.0)
    }
}

const NO_LIMITER: Option<&Fixed> = None;

fn call(method: &str, path: &str, body: &str, limiter: Option<&Fixed>) -> Reply {
    let request = Incoming {
        method,
        path,
        client_ip: Some("192.0.2.1"),
        body: body.as_bytes(),
    };
    block_on(serve(&request, limiter, 1_760_000_000)).expect("the route answers")
}

fn get(path: &str) -> Reply {
    call("GET", path, "", NO_LIMITER)
}

fn post(path: &str, body: &str) -> Reply {
    call("POST", path, body, NO_LIMITER)
}

fn header(reply: &Reply, name: &str) -> Option<&'static str> {
    reply
        .headers
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case(name))
        .map(|(_, value)| *value)
}

fn json(reply: &Reply) -> Value {
    match &reply.body {
        Body::Text(text) => serde_json::from_str(text).expect("the body is JSON"),
        Body::Stream(_) => panic!("expected a JSON body, got a stream"),
    }
}

fn raw(reply: &Reply) -> String {
    match &reply.body {
        Body::Stream(frames) => frames
            .iter()
            .map(|frame| frame.render("chatcmpl-demo-abcd1234", 1))
            .collect(),
        Body::Text(_) => panic!("expected a stream, got a JSON body"),
    }
}

fn streamed_text(reply: &Reply) -> String {
    let mut text = String::new();
    for line in raw(reply).lines() {
        let Some(payload) = line.strip_prefix("data: ") else {
            continue;
        };
        if payload == "[DONE]" {
            break;
        }
        let chunk: Value = serde_json::from_str(payload).expect("a chunk is JSON");
        text.push_str(
            chunk["choices"][0]["delta"]["content"]
                .as_str()
                .unwrap_or(""),
        );
    }
    text
}

const STREAM: &str = r#"{"stream":true,"messages":[{"role":"user","content":"hello"}]}"#;
const PLAIN: &str = r#"{"messages":[{"role":"user","content":"hello"}]}"#;

#[test]
fn the_model_list_lists_exactly_one_model() {
    let body = json(&get("/v1/models"));
    assert_eq!(body["object"], "list");
    assert_eq!(body["data"].as_array().map(Vec::len), Some(1));
}

#[test]
fn the_model_list_names_it_so_it_cannot_be_mistaken_for_inference() {
    assert_eq!(json(&get("/v1/models"))["data"][0]["id"], "whelk/demo");
}

#[test]
fn the_turn_streams_sse_when_asked_to_stream() {
    let reply = post("/v1/chat/completions", STREAM);
    assert_eq!(header(&reply, "content-type"), Some("text/event-stream"));
}

#[test]
fn the_turn_ends_with_a_stop_a_usage_chunk_and_done() {
    let raw = raw(&post("/v1/chat/completions", STREAM));
    assert!(raw.contains(r#""finish_reason":"stop""#));
    assert!(raw.contains(r#""usage""#));
    assert!(raw.trim_end().ends_with("data: [DONE]"));
}

#[test]
fn the_turn_counts_no_prompt_tokens_because_nothing_read_the_prompt() {
    let raw = raw(&post(
        "/v1/chat/completions",
        r#"{"stream":true,"messages":[{"role":"user","content":"a much longer prompt than usual"}]}"#,
    ));
    let usage = raw
        .lines()
        .filter(|line| line.starts_with("data: ") && line.contains(r#""usage""#))
        .map(|line| serde_json::from_str::<Value>(&line[6..]).expect("JSON")["usage"].clone())
        .next()
        .expect("a usage chunk");
    assert_eq!(usage["prompt_tokens"], 0);
}

#[test]
fn the_turn_answers_without_streaming_when_not_asked_to_stream() {
    let body = json(&post("/v1/chat/completions", PLAIN));
    assert_eq!(body["choices"][0]["message"]["role"], "assistant");
    assert_eq!(body["choices"][0]["finish_reason"], "stop");
}

#[test]
fn the_turn_refuses_a_body_that_is_not_json() {
    assert_eq!(post("/v1/chat/completions", "not json at all").status, 400);
}

#[test]
fn the_streaming_id_carries_the_prefix_the_deploy_lane_looks_for() {
    let raw = raw(&post("/v1/chat/completions", STREAM));
    let first = raw
        .lines()
        .find(|line| line.starts_with("data: "))
        .expect("a frame");
    let chunk: Value = serde_json::from_str(&first[6..]).expect("JSON");
    assert!(chunk["id"]
        .as_str()
        .expect("an id")
        .starts_with("chatcmpl-demo"));
}

#[test]
fn the_non_streaming_id_carries_it_too_which_is_the_one_it_probes() {
    let body = json(&post("/v1/chat/completions", PLAIN));
    assert!(body["id"]
        .as_str()
        .expect("an id")
        .starts_with("chatcmpl-demo"));
}

#[test]
fn it_answers_the_same_text_whatever_it_is_asked() {
    let first = streamed_text(&post(
        "/v1/chat/completions",
        r#"{"stream":true,"messages":[{"role":"user","content":"what is the tide today"}]}"#,
    ));
    let second = streamed_text(&post(
        "/v1/chat/completions",
        r#"{"stream":true,"messages":[{"role":"user","content":"write me a poem about rope"}]}"#,
    ));
    assert_eq!(first, second);
    assert!(!first.is_empty());
}

#[test]
fn it_says_in_its_own_first_sentence_that_it_runs_no_model() {
    assert!(streamed_text(&post("/v1/chat/completions", STREAM)).contains("runs no model"));
}

#[test]
fn it_has_no_session_route_so_a_conversation_cannot_arm_against_it() {
    assert_eq!(post("/session", "{}").status, 404);
}

#[test]
fn it_refuses_every_route_it_does_not_serve() {
    assert_eq!(get("/").status, 404);
    assert_eq!(get("/v1/embeddings").status, 404);
    assert_eq!(post("/v1/models", "{}").status, 404);
    assert_eq!(
        json(&get("/v1/embeddings"))["error"]["message"],
        "no demo route for GET /v1/embeddings"
    );
}

#[test]
fn it_needs_no_env_no_binding_and_no_secret() {
    assert_eq!(get("/v1/models").status, 200);
}

#[test]
fn the_stream_comes_from_fixed_frames_and_serve_holds_no_network_handle() {
    let reply = post("/v1/chat/completions", STREAM);
    let Body::Stream(frames) = &reply.body else {
        panic!("expected a stream");
    };
    assert!(matches!(frames.first(), Some(Frame::Opening)));
    assert!(matches!(frames.last(), Some(Frame::Done)));
}

#[test]
fn a_client_over_the_limit_gets_429_with_a_retry_after() {
    let limiter = Fixed(false, RefCell::default());
    let reply = call("GET", "/v1/models", "", Some(&limiter));
    assert_eq!(reply.status, 429);
    assert_eq!(header(&reply, "retry-after"), Some("10"));
    assert_eq!(
        json(&reply)["error"]["message"],
        "Too many requests from this address. Wait 10 seconds and try again."
    );
    assert_eq!(limiter.1.borrow().as_slice(), ["192.0.2.1"]);
}

#[test]
fn a_client_under_the_limit_is_served() {
    let limiter = Fixed(true, RefCell::default());
    assert_eq!(call("GET", "/v1/models", "", Some(&limiter)).status, 200);
}

#[test]
fn with_no_limiter_binding_the_endpoint_still_answers() {
    assert_eq!(call("GET", "/v1/models", "", NO_LIMITER).status, 200);
}

#[test]
fn a_caller_with_no_address_is_counted_as_unknown() {
    let limiter = Fixed(true, RefCell::default());
    let request = Incoming {
        method: "GET",
        path: "/v1/models",
        client_ip: None,
        body: b"",
    };
    block_on(serve(&request, Some(&limiter), 0)).expect("the route answers");
    assert_eq!(limiter.1.borrow().as_slice(), ["unknown"]);
}
