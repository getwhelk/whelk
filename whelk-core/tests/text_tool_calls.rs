use serde_json::{json, Value};
use std::path::PathBuf;
use whelk_core::stream_decoder::ChatStreamDecoder;
use whelk_core::text_tool_calls::{TextPiece, TextToolCallScanner};

fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../WhelkKit/Tests/WhelkKitTests/Fixtures/wire/text-tool-calls")
}

fn summarize(bytes: &[u8], step: usize) -> Value {
    let decoder = ChatStreamDecoder::new("asst".into(), "qwen3.8-27b-mlx".into());
    let mut lines = Vec::new();
    for chunk in bytes.chunks(step) {
        lines.extend(decoder.push(chunk.to_vec()));
    }
    lines.extend(decoder.finish_input());
    lines.extend(decoder.finish("completed".into()));
    let mut text = String::new();
    let mut calls: Vec<(String, String, String)> = Vec::new();
    let mut stop = Value::Null;
    for line in lines {
        let event: Value = serde_json::from_str(&line).unwrap();
        match event["type"].as_str().unwrap_or_default() {
            "message_delta" if event["channel"] == "text" => {
                text.push_str(event["text"].as_str().unwrap())
            }
            "tool_call_start" => calls.push((
                event["tool_call_id"].as_str().unwrap().into(),
                event["name"].as_str().unwrap().into(),
                String::new(),
            )),
            "tool_call_update" => {
                let call = calls
                    .iter_mut()
                    .find(|c| c.0 == event["tool_call_id"].as_str().unwrap())
                    .unwrap();
                call.2
                    .push_str(event["arguments_fragment"].as_str().unwrap());
            }
            "message_end" => stop = event["stop_reason"].clone(),
            _ => {}
        }
    }
    let tool_calls: Vec<Value> = calls
        .into_iter()
        .map(|(_, name, arguments)| {
            json!({"name": name, "arguments": serde_json::from_str::<Value>(&arguments).unwrap()})
        })
        .collect();
    json!({"text": text, "tool_calls": tool_calls, "stop_reason": stop})
}

#[test]
fn every_fixture_folds_to_its_golden_answer_at_any_chunk_size() {
    let expected: Value =
        serde_json::from_str(&std::fs::read_to_string(fixtures().join("expected.json")).unwrap())
            .unwrap();
    let cases = expected.as_object().unwrap();
    assert_eq!(cases.len(), 4);
    for (name, want) in cases {
        let bytes = std::fs::read(fixtures().join(name)).unwrap();
        for step in [bytes.len(), 1, 7, 64] {
            assert_eq!(&summarize(&bytes, step), want, "{name} at {step} bytes");
        }
    }
}

fn scan(chunks: &[&str]) -> Vec<TextPiece> {
    let mut scanner = TextToolCallScanner::new();
    let mut pieces: Vec<TextPiece> = Vec::new();
    let fed = chunks
        .iter()
        .flat_map(|chunk| scanner.push(chunk))
        .collect::<Vec<_>>();
    for piece in fed.into_iter().chain(scanner.finish(true)) {
        match (pieces.last_mut(), piece) {
            (Some(TextPiece::Text(last)), TextPiece::Text(more)) => last.push_str(&more),
            (_, piece) => pieces.push(piece),
        }
    }
    pieces
}

fn call(name: &str, arguments: &str) -> TextPiece {
    TextPiece::Call {
        name: name.into(),
        arguments: arguments.into(),
    }
}

#[test]
fn a_call_with_no_closing_tag_at_the_end_of_the_stream_still_runs() {
    let pieces = scan(&["<tool_call>\n<function=ls>\n</function>\n"]);
    assert_eq!(pieces, vec![call("ls", "{}")]);
}

#[test]
fn a_call_left_open_by_a_cancel_stays_text() {
    let mut scanner = TextToolCallScanner::new();
    assert!(scanner
        .push("<tool_call>\n<function=ls>\n</function>")
        .is_empty());
    assert_eq!(
        scanner.finish(false),
        vec![TextPiece::Text(
            "<tool_call>\n<function=ls>\n</function>".into()
        )]
    );
}

#[test]
fn a_tag_inside_a_sentence_is_prose() {
    let pieces = scan(&["say <tool_call>{\"name\":\"ls\"}</tool_call> here"]);
    assert_eq!(
        pieces,
        vec![TextPiece::Text(
            "say <tool_call>{\"name\":\"ls\"}</tool_call> here".into()
        )]
    );
}

#[test]
fn an_indented_call_on_its_own_line_runs() {
    let pieces = scan(&["ok\n  <tool_call>{\"name\":\"ls\",\"arguments\":null}</tool_call>"]);
    assert_eq!(
        pieces,
        vec![TextPiece::Text("ok\n  ".into()), call("ls", "{}")]
    );
}

#[test]
fn a_parameter_that_is_not_json_stays_a_string() {
    let pieces = scan(&[
        "<tool_call><function=f><parameter=a>007</parameter><parameter=b>null</parameter><parameter=c>[1]</parameter></function></tool_call>",
    ]);
    assert_eq!(pieces, vec![call("f", r#"{"a":"007","b":"null","c":[1]}"#)]);
}

#[test]
fn text_after_the_function_inside_the_call_makes_it_prose() {
    let body = "<tool_call><function=f></function>and more</tool_call>";
    assert_eq!(scan(&[body]), vec![TextPiece::Text(body.into())]);
}

#[test]
fn a_held_partial_tag_that_turns_out_to_be_prose_is_not_lost() {
    assert_eq!(
        scan(&["<to", "ast>"]),
        vec![TextPiece::Text("<toast>".into())]
    );
}

#[test]
fn a_call_inside_a_code_fence_is_an_example_and_stays_text() {
    let example =
        "Qwen writes:\n```xml\n<tool_call>\n<function=ls>\n</function>\n</tool_call>\n```\n";
    assert_eq!(
        scan(&[&example[..20], &example[20..]]),
        vec![TextPiece::Text(example.into())]
    );
    let after = scan(&[example, "<tool_call>{\"name\":\"ls\"}</tool_call>"]);
    assert_eq!(after.last(), Some(&call("ls", "{}")));
}
