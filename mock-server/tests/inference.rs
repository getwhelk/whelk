mod support;

use std::io::Read;

use serde_json::{json, Value};
use support::Mock;

fn inference() -> Mock {
    Mock::start("inference", &["--delay", "1", "--resume-delay", "0"])
}

fn chat(content: &str, stream: bool) -> Value {
    json!({ "model": "whelk/mock-7b", "stream": stream, "messages": [{ "role": "user", "content": content }] })
}

fn frames(body: &str) -> Vec<Value> {
    body.lines()
        .filter_map(|line| line.strip_prefix("data: "))
        .filter(|data| *data != "[DONE]")
        .map(|data| serde_json::from_str(data).expect("each frame is JSON"))
        .collect()
}

fn read_all(response: ureq::http::Response<ureq::Body>) -> (u16, String) {
    let status = response.status().as_u16();
    let mut text = String::new();
    let _ = response.into_body().into_reader().read_to_string(&mut text);
    (status, text)
}

#[test]
fn the_model_list_puts_the_plain_model_first() {
    let mock = inference();
    let models = mock.request("GET", "/v1/models", None, None).body;
    let ids: Vec<&str> = models["data"]
        .as_array()
        .expect("a list")
        .iter()
        .filter_map(|it| it["id"].as_str())
        .collect();
    assert_eq!(
        ids,
        [
            "whelk/mock-7b",
            "whelk/mock-reasoning-8b",
            "whelk/mock-slow-70b"
        ]
    );
}

#[test]
fn the_fingerprint_is_the_hash_of_the_running_binary() {
    let mock = inference();
    let answer = mock.request("GET", "/__fingerprint", None, None).body;
    let sha = answer["sha256"].as_str().expect("a hash");
    assert_eq!(sha.len(), 64);
    assert_eq!(answer["delayMs"], 1);
    assert!(answer["pid"].as_u64().is_some());
}

#[test]
fn a_streamed_reply_ends_with_a_stop_the_usage_and_done() {
    let mock = inference();
    let (status, body) = read_all(mock.raw("/v1/chat/completions", &[], chat("hello", true)));
    assert_eq!(status, 200);
    assert!(body.trim_end().ends_with("data: [DONE]"));
    let frames = frames(&body);
    let text: String = frames
        .iter()
        .filter_map(|it| it["choices"][0]["delta"]["content"].as_str())
        .collect();
    assert!(text.starts_with("Your model runs on hardware you own"));
    let stop = frames
        .iter()
        .find(|it| it["choices"][0]["finish_reason"] == "stop");
    assert!(stop.is_some());
    let usage = &frames.last().expect("frames")["usage"];
    assert_eq!(usage["prompt_tokens"], 32);
    assert!(usage["completion_tokens"].as_u64().expect("a count") > 10);
}

#[test]
fn a_tool_trigger_streams_one_call_in_fragments() {
    let mock = inference();
    let (_, body) = read_all(mock.raw("/v1/chat/completions", &[], chat("!tool", true)));
    let frames = frames(&body);
    let arguments: String = frames
        .iter()
        .filter_map(|it| {
            it["choices"][0]["delta"]["tool_calls"][0]["function"]["arguments"].as_str()
        })
        .collect();
    assert_eq!(arguments, "{\"harbor\": \"Astoria\"}");
    assert!(frames
        .iter()
        .any(|it| it["choices"][0]["finish_reason"] == "tool_calls"));
}

#[test]
fn the_reasoning_model_thinks_before_it_answers() {
    let mock = inference();
    let mut ask = chat("hello", true);
    ask["model"] = json!("whelk/mock-reasoning-8b");
    let (_, body) = read_all(mock.raw("/v1/chat/completions", &[], ask));
    let frames = frames(&body);
    let first_reasoning = frames
        .iter()
        .position(|it| it["choices"][0]["delta"]["reasoning_content"].is_string());
    let first_content = frames.iter().position(|it| {
        it["choices"][0]["delta"]["content"]
            .as_str()
            .is_some_and(|text| !text.is_empty())
    });
    assert!(first_reasoning.expect("reasoning") < first_content.expect("content"));
}

#[test]
fn a_scripted_error_answers_with_its_status() {
    let mock = inference();
    let (status, body) = read_all(mock.raw("/v1/chat/completions", &[], chat("!error500", true)));
    assert_eq!(status, 500);
    assert!(body.contains("mock internal server error"));
    let (status, _) = read_all(mock.raw("/v1/chat/completions", &[], chat("!error401", true)));
    assert_eq!(status, 401);
}

#[test]
fn a_dropped_stream_never_sends_done() {
    let mock = inference();
    let (_, body) = read_all(mock.raw("/v1/chat/completions", &[], chat("!drop", true)));
    assert!(!body.contains("[DONE]"));
    assert!(!frames(&body).is_empty());
}

#[test]
fn a_resumable_turn_drops_halfway_and_the_rest_resumes_from_the_cut() {
    let mock = inference();
    let (_, first) = read_all(mock.raw(
        "/v1/chat/completions",
        &[("X-Whelk-Turn", "turn-1")],
        chat("!resume", true),
    ));
    assert!(!first.contains("[DONE]"));
    let (status, rest) =
        read_all(mock.get_raw(&format!("/v1/chat/turns/turn-1?since={}", first.len())));
    assert_eq!(status, 200);
    let whole = format!("{first}{rest}");
    assert!(whole.trim_end().ends_with("data: [DONE]"));
    let text: String = frames(&whole)
        .iter()
        .filter_map(|it| it["choices"][0]["delta"]["content"].as_str())
        .collect();
    assert!(text.ends_with("> The harness is the durable asset."));
    let (gone, _) = read_all(mock.get_raw("/v1/chat/turns/unknown"));
    assert_eq!(gone, 410);
}

#[test]
fn a_plain_request_gets_the_whole_reply_at_once() {
    let mock = inference();
    let answer = mock.request(
        "POST",
        "/v1/chat/completions",
        None,
        Some(chat("hello", false)),
    );
    assert_eq!(answer.body["object"], "chat.completion");
    assert_eq!(answer.body["choices"][0]["finish_reason"], "stop");
}

#[test]
fn staging_a_change_moves_it_between_the_two_lists() {
    let mock = inference();
    let listed = |mock: &Mock| {
        mock.request("GET", "/session/s1/changes", None, None).body["files"][0].clone()
    };
    assert_eq!(listed(&mock)["staged"], false);
    mock.request("POST", "/session/s1/changes/stage", None, Some(json!({})));
    assert_eq!(listed(&mock)["staged"], true);
    assert_eq!(listed(&mock)["unstaged"], false);
    mock.request("POST", "/session/s1/changes/unstage", None, Some(json!({})));
    assert_eq!(listed(&mock)["staged"], false);
}

#[test]
fn an_unknown_route_names_itself() {
    let mock = inference();
    let answer = mock.request("GET", "/nowhere", None, None);
    assert_eq!(answer.status, 404);
    assert_eq!(
        answer.body["error"]["message"],
        "no mock route for GET /nowhere"
    );
}
