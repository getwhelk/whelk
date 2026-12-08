mod chat_wire;

use chat_wire::{assert_failure, ending, request_json, text};
use serde_json::{json, Value};
use whelk_core::anthropic_chat::{
    anthropic_chat_request, anthropic_failure_error_json, anthropic_models_from_body,
    anthropic_models_request, AnthropicImage, AnthropicWireMessage, AnthropicWireTurn,
};
use whelk_core::stream_decoder::AnthropicStreamDecoder;

fn fixture() -> Value {
    chat_wire::fixture("anthropic-chat.json")
}

fn message(value: &Value) -> AnthropicWireMessage {
    AnthropicWireMessage {
        role: text(&value["role"]).unwrap(),
        content: text(&value["content"]).unwrap(),
        images: value["images"]
            .as_array()
            .unwrap()
            .iter()
            .map(|image| AnthropicImage {
                media_type: text(&image["media_type"]).unwrap(),
                base64: text(&image["base64"]).unwrap(),
            })
            .collect(),
    }
}

fn turn(value: &Value) -> AnthropicWireTurn {
    AnthropicWireTurn {
        base_url: text(&value["base_url"]).unwrap(),
        api_key: text(&value["api_key"]),
        prompt_caching: value["prompt_caching"].as_bool().unwrap(),
        model: text(&value["model"]).unwrap(),
        system_prompt: text(&value["system_prompt"]),
        messages: value["messages"]
            .as_array()
            .unwrap()
            .iter()
            .map(message)
            .collect(),
        max_tokens: value["max_tokens"].as_i64(),
        reasoning_effort: whelk_core::reasoning::reasoning_effort_from_str(
            value["reasoning_effort"].as_str().unwrap_or_default(),
        ),
    }
}

#[test]
fn every_request_builds_as_the_fixture_says() {
    let fixture = fixture();
    let cases = fixture["chat_requests"].as_array().unwrap();
    assert_eq!(cases.len(), 6);
    for case in cases {
        let built = request_json(anthropic_chat_request(turn(&case["turn"])));
        assert_eq!(built, case["expected"], "{}", case["name"]);
    }
    for case in fixture["models_requests"].as_array().unwrap() {
        let built =
            anthropic_models_request(text(&case["base_url"]).unwrap(), text(&case["api_key"]));
        assert_eq!(request_json(built), case["expected"]);
    }
}

#[test]
fn every_model_list_reads_as_the_fixture_says() {
    for case in fixture()["model_lists"].as_array().unwrap() {
        let listed = anthropic_models_from_body(case["body"].as_str().unwrap().as_bytes().to_vec())
            .map(|models| {
                models
                    .into_iter()
                    .map(|it| json!({ "id": it.id, "owned_by": it.owned_by, "exposure": it.exposure }))
                    .collect::<Vec<_>>()
            });
        assert_eq!(json!(listed), case["expected"], "{}", case["body"]);
    }
}

#[test]
fn every_failure_keeps_the_reason_the_fixture_names() {
    let fixture = fixture();
    let cases = fixture["failures"].as_array().unwrap();
    assert_eq!(cases.len(), 9);
    for case in cases {
        assert_failure(case, anthropic_failure_error_json);
    }
}

#[test]
fn every_turn_ends_as_the_fixture_says() {
    let fixture = fixture();
    let cases = fixture["endings"].as_array().unwrap();
    assert_eq!(cases.len(), 5);
    for case in cases {
        let decoder = AnthropicStreamDecoder::new("a-1".into(), "m".into());
        let mut lines = decoder.push(case["stream"].as_str().unwrap().as_bytes().to_vec());
        lines.extend(decoder.end_of_stream());
        let (error, stop, last) = ending(&lines);
        assert_eq!(error, case["expected_error"], "{}", case["name"]);
        assert_eq!(stop, case["expected_stop"], "{}", case["name"]);
        assert_eq!(last, "done", "{}", case["name"]);
    }
}

#[test]
fn a_failed_turn_keeps_the_cloud_reason_and_closes_the_message() {
    let decoder = AnthropicStreamDecoder::new("a-1".into(), "m".into());
    let mut lines = decoder.push(
        b"data: {\"type\":\"message_start\",\"message\":{\"id\":\"x\",\"model\":\"m\"}}\n\n"
            .to_vec(),
    );
    lines.extend(decoder.fail(
        whelk_core::openai_chat::ChatFailure::Unclassified {
            detail: "boom".into(),
        },
        2,
    ));
    let (error, stop, last) = ending(&lines);
    assert_eq!(error, "cloud_failed_unclassified");
    assert_eq!(stop, "error");
    assert_eq!(last, "done");
}

#[test]
fn every_documented_stream_folds_to_its_answer() {
    let cases = [
        (
            "anthropic_text_turn",
            "Hello, world.",
            "",
            Value::Null,
            "natural",
        ),
        (
            "anthropic_tool_turn",
            "Let me check the weather.",
            "{\"location\":\"Paris\"}",
            Value::Null,
            "tool_use",
        ),
        ("anthropic_error", "", "", json!("server_said"), "error"),
    ];
    for (name, text, arguments, error, stop) in cases {
        let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../WhelkKit/Tests/WhelkKitTests/Fixtures/Anthropic")
            .join(format!("{name}.sse"));
        let decoder = AnthropicStreamDecoder::new("a-1".into(), "m".into());
        let mut lines = decoder.push(std::fs::read(path).unwrap());
        lines.extend(decoder.end_of_stream());
        let events: Vec<Value> = lines
            .iter()
            .map(|it| serde_json::from_str(it).unwrap())
            .collect();
        let joined = |kind: &str, key: &str| -> String {
            events
                .iter()
                .filter(|it| it["type"] == kind)
                .filter_map(|it| it[key].as_str())
                .collect()
        };
        assert_eq!(joined("message_delta", "text"), text, "{name}");
        assert_eq!(
            joined("tool_call_update", "arguments_fragment"),
            arguments,
            "{name}"
        );
        assert_eq!(
            ending(&lines),
            (error, json!(stop), json!("done")),
            "{name}"
        );
    }
}
