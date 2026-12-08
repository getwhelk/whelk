mod chat_wire;

use chat_wire::{assert_failure, ending, request_json, text, transport_kind};
use serde_json::{json, Value};
use whelk_core::openai_chat::{
    chat_failure_error_json, openai_chat_request, openai_models_from_body, openai_models_request,
    openai_resume_request, retry_after_seconds, transport_failure_is_transient, ChatWireMessage,
    ChatWireTurn,
};
use whelk_core::stream_decoder::ChatStreamDecoder;

fn fixture() -> Value {
    chat_wire::fixture("openai-chat.json")
}

fn turn(value: &Value) -> ChatWireTurn {
    let messages = value["messages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|message| ChatWireMessage {
            role: text(&message["role"]).unwrap(),
            content: text(&message["content"]).unwrap(),
            image_urls: message["attachments"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|it| it["kind"] == "image")
                .map(|it| {
                    format!(
                        "data:{};base64,{}",
                        text(&it["mime_type"]).unwrap(),
                        text(&it["base64"]).unwrap()
                    )
                })
                .collect(),
        })
        .collect();
    ChatWireTurn {
        base_url: text(&value["base_url"]).unwrap(),
        api_key: text(&value["api_key"]),
        dialect: text(&value["dialect"]).unwrap(),
        conversation_id: text(&value["conversation_id"]),
        assistant_message_id: text(&value["assistant_message_id"]).unwrap(),
        model: text(&value["model"]).unwrap(),
        system_prompt: text(&value["system_prompt"]),
        messages,
        temperature: value["temperature"].as_f64(),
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
        let built = request_json(openai_chat_request(turn(&case["turn"])));
        assert_eq!(built, case["expected"], "{}", case["name"]);
    }
    for case in fixture["models_requests"].as_array().unwrap() {
        let built = openai_models_request(
            text(&case["base_url"]).unwrap(),
            text(&case["api_key"]),
            text(&case["dialect"]).unwrap(),
        );
        assert_eq!(request_json(built), case["expected"]);
    }
    let resume = &fixture["resume_request"];
    let built = openai_resume_request(
        text(&resume["base_url"]).unwrap(),
        text(&resume["api_key"]),
        text(&resume["dialect"]).unwrap(),
        text(&resume["path"]).unwrap(),
    );
    assert_eq!(request_json(built), resume["expected"]);
}

#[test]
fn every_model_list_reads_as_the_fixture_says() {
    for case in fixture()["model_lists"].as_array().unwrap() {
        let listed = openai_models_from_body(case["body"].as_str().unwrap().as_bytes().to_vec())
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
    assert_eq!(cases.len(), 16);
    for case in cases {
        assert_failure(case, chat_failure_error_json);
    }
    for (kind, transient) in fixture["transient"].as_object().unwrap() {
        assert_eq!(
            transport_failure_is_transient(transport_kind(kind)),
            transient.as_bool().unwrap(),
            "{kind}"
        );
    }
}

#[test]
fn every_turn_ends_as_the_fixture_says() {
    for case in fixture()["endings"].as_array().unwrap() {
        let decoder = ChatStreamDecoder::new("a-1".into(), "m".into());
        let mut lines = decoder.push(case["stream"].as_str().unwrap().as_bytes().to_vec());
        lines.extend(if case["gone"].as_bool().unwrap() {
            decoder.answer_gone()
        } else {
            decoder.end_of_stream()
        });
        let (error, stop, last) = ending(&lines);
        assert_eq!(error, case["expected_error"], "{}", case["name"]);
        assert_eq!(stop, case["expected_stop"], "{}", case["name"]);
        assert_eq!(last, "done", "{}", case["name"]);
    }
}

#[test]
fn a_retry_after_in_the_past_or_unreadable_is_now_or_nothing() {
    assert_eq!(
        retry_after_seconds(Some("-5"), 1_785_000_000),
        Some(1_785_000_000)
    );
    assert_eq!(retry_after_seconds(Some("   "), 0), None);
    assert_eq!(retry_after_seconds(Some("soon"), 0), None);
    assert_eq!(retry_after_seconds(None, 0), None);
}
