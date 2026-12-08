use serde_json::{json, Value};
use whelk_core::*;

fn fixture() -> Value {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../WhelkKit/Tests/WhelkKitTests/Fixtures/wire/waiting-for-you.json"
    );
    serde_json::from_str(&std::fs::read_to_string(path).expect("fixture")).expect("json")
}

fn event_json(value: &Value) -> String {
    value
        .as_str()
        .map_or_else(|| value.to_string(), str::to_string)
}

fn sessions(case: &Value) -> Vec<WaitingSession> {
    case["sessions"]
        .as_array()
        .expect("sessions")
        .iter()
        .map(|session| WaitingSession {
            conversation_id: session["conversation_id"].as_str().unwrap().into(),
            title: session["title"].as_str().unwrap().into(),
            events: session["events"]
                .as_array()
                .unwrap()
                .iter()
                .map(|row| TimedEvent {
                    timestamp_ms: row["timestamp_ms"].as_i64(),
                    event_json: event_json(&row["event"]),
                })
                .collect(),
        })
        .collect()
}

fn label_key(label: WaitLabel) -> &'static str {
    match label {
        WaitLabel::Send => "send",
        WaitLabel::Post => "post",
        WaitLabel::Push => "push",
        WaitLabel::OpenPr => "open_pr",
        WaitLabel::Merge => "merge",
        WaitLabel::Fetch => "fetch",
        WaitLabel::Answer => "answer",
        WaitLabel::Approve => "approve",
    }
}

fn list_json(list: &WaitingList) -> Value {
    json!({
        "items": list.items.iter().map(|item| json!({
            "conversation_id": item.conversation_id,
            "session_title": item.session_title,
            "request_id": item.request_id,
            "label": label_key(item.label),
            "waits_on": item.waits_on,
            "asked_at_ms": item.asked_at_ms,
        })).collect::<Vec<_>>(),
        "unreadable": list.unreadable,
    })
}

#[test]
fn the_waiting_list_gives_the_shared_answer_for_every_case() {
    let fixture = fixture();
    let cases = fixture["cases"].as_array().expect("cases");
    assert_eq!(
        cases.len(),
        17,
        "the shared waiting fixture changed; update all three suites"
    );
    for case in cases {
        let list = waiting_for_you(sessions(case));
        assert_eq!(list_json(&list), case["expect"], "{}", case["name"]);
    }
}

#[test]
fn each_item_carries_the_request_that_the_card_answers() {
    let fixture = fixture();
    let list = waiting_for_you(sessions(&fixture["cases"][0]));
    let request: PermissionRequest =
        serde_json::from_str(&list.items[0].request_json).expect("request");
    assert_eq!(request.request_id.0, "p1");
    assert_eq!(request.options.len(), 2);
}
