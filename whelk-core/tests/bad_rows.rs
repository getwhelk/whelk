use whelk_core::event::{Channel, ErrorCode, Role, StopReason, ToolCallStatus};
use whelk_core::log_repair::repair_terminal_events;
use whelk_core::projection::{fold_event_log, fold_state, TimedEvent};

fn row(json: &str) -> TimedEvent {
    TimedEvent {
        timestamp_ms: Some(1),
        event_json: json.to_string(),
    }
}

const START: &str =
    r#"{"type":"message_start","message_id":"m1","role":"assistant","model":"qwen3"}"#;
const DELTA: &str =
    r#"{"type":"message_delta","message_id":"m1","channel":"text","text":"still here"}"#;
const FUTURE_END: &str =
    r#"{"type":"message_end","message_id":"m1","stop_reason":"a_reason_from_next_year"}"#;
const GARBAGE: &str = "{not json";

#[test]
fn a_value_this_build_has_no_name_for_reads_as_unknown_and_the_log_folds() {
    let state = fold_state(vec![
        row(START),
        row(DELTA),
        row(FUTURE_END),
        row(r#"{"type":"done"}"#),
    ])
    .expect("a newer stop reason is a value, not a refusal");
    assert_eq!(state.messages.len(), 1);
    assert_eq!(state.messages[0].stop_reason, Some(StopReason::Unknown));
    assert!(
        !state.is_streaming(),
        "the message ended, whatever the reason was"
    );
    assert!(
        format!("{:?}", state.messages[0].segments).contains("still here"),
        "{:?}",
        state.messages[0].segments
    );
}

#[test]
fn an_error_with_no_code_reads_as_unknown_and_the_log_folds() {
    let state = fold_state(vec![
        row(r#"{"type":"message_start","message_id":"u1","role":"user"}"#),
        row(r#"{"type":"message_delta","message_id":"u1","channel":"text","text":"hello"}"#),
        row(r#"{"type":"message_end","message_id":"u1","stop_reason":"natural"}"#),
        row(
            r#"{"type":"error","message":"Add a server to send a message.","underlying":"router: no_server"}"#,
        ),
        row(r#"{"type":"done"}"#),
    ])
    .expect("an error with no code is a missing value, not a refusal");
    assert_eq!(state.messages.len(), 1);
    let error = state.turn_error.expect("the error still lands");
    assert_eq!(error.code, ErrorCode::Unknown);
    assert_eq!(error.message, "Add a server to send a message.");
}

#[test]
fn every_closed_wire_value_takes_a_newer_name() {
    assert_eq!(
        serde_json::from_str::<Role>("\"moderator\"").unwrap(),
        Role::Unknown
    );
    assert_eq!(
        serde_json::from_str::<Channel>("\"audio\"").unwrap(),
        Channel::Unknown
    );
    assert_eq!(
        serde_json::from_str::<ToolCallStatus>("\"paused\"").unwrap(),
        ToolCallStatus::Unknown
    );
    assert_eq!(
        serde_json::to_string(&Role::Unknown).unwrap(),
        "\"unknown\""
    );
}

#[test]
fn a_row_that_is_not_json_is_still_a_refusal_not_a_blank() {
    assert!(
        fold_state(vec![row(START), row(GARBAGE), row(DELTA)]).is_none(),
        "a corrupt row has no value to keep, and a partial fold would read as whole"
    );
    assert_eq!(fold_event_log(vec![row(START), row(GARBAGE)]), "");
    assert!(repair_terminal_events(
        vec![START.to_string(), GARBAGE.to_string()],
        "cut off".to_string(),
        "no reply".to_string()
    )
    .is_empty());
}

#[test]
fn repair_does_not_call_a_closed_message_cut_off() {
    let repaired = repair_terminal_events(
        vec![START.to_string(), DELTA.to_string(), FUTURE_END.to_string()],
        "cut off".to_string(),
        "no reply".to_string(),
    );
    assert!(
        !repaired.iter().any(|event| event.contains("cut off")),
        "{repaired:?}"
    );
    assert!(repaired
        .last()
        .is_some_and(|last| last.contains("\"done\"")));
}
