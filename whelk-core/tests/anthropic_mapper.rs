use whelk_core::*;

const ASSISTANT: &str = "asst-1";

fn sse(data: &str) -> ServerSentEvent {
    ServerSentEvent {
        data: data.to_string(),
        ..Default::default()
    }
}

fn run(events: &[&str], outcome: Outcome) -> Vec<SessionEvent> {
    let mut mapper = AnthropicStreamMapper::new(ASSISTANT.into(), "m");
    let mut out = Vec::new();
    for e in events {
        out.extend(mapper.map(&sse(e)));
    }
    out.extend(mapper.finish(outcome));
    out
}

fn deltas(events: &[SessionEvent], channel: Channel) -> String {
    events
        .iter()
        .filter_map(|e| match e {
            SessionEvent::MessageDelta(d) if d.channel == channel => Some(d.text.as_str()),
            _ => None,
        })
        .collect()
}

#[test]
fn text_turn_start_deltas_natural_end_with_usage() {
    let events = run(
        &[
            r#"{"type":"message_start","message":{"id":"msg_1","role":"assistant","model":"claude-opus-4-8","usage":{"input_tokens":12,"output_tokens":1}}}"#,
            r#"{"type":"content_block_start","index":0,"content_block":{"type":"text"}}"#,
            r#"{"type":"ping"}"#,
            r#"{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"Hello"}}"#,
            r#"{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":", world."}}"#,
            r#"{"type":"content_block_stop","index":0}"#,
            r#"{"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":{"output_tokens":8}}"#,
            r#"{"type":"message_stop"}"#,
        ],
        Outcome::Completed,
    );

    match events.first() {
        Some(SessionEvent::MessageStart(s)) => {
            assert_eq!(s.role, Role::Assistant);
            assert_eq!(s.model.as_deref(), Some("claude-opus-4-8"));
        }
        other => panic!("expected messageStart, got {other:?}"),
    }
    assert_eq!(deltas(&events, Channel::Text), "Hello, world.");
    assert!(!events
        .iter()
        .any(|e| matches!(e, SessionEvent::ToolCallStart(_))));

    match &events[events.len() - 2] {
        SessionEvent::MessageEnd(end) => {
            assert_eq!(end.stop_reason, StopReason::Natural);
            let usage = end.usage.as_ref().expect("usage");
            assert_eq!(usage.prompt_tokens, Some(12));
            assert_eq!(usage.completion_tokens, Some(8));
            assert_eq!(usage.total_tokens, Some(20));
        }
        other => panic!("expected messageEnd before done, got {other:?}"),
    }
    assert_eq!(events.last(), Some(&SessionEvent::Done));
}

#[test]
fn thinking_delta_streams_on_the_reasoning_channel() {
    let events = run(
        &[
            r#"{"type":"message_start","message":{"id":"m","role":"assistant","model":"m"}}"#,
            r#"{"type":"content_block_start","index":0,"content_block":{"type":"thinking"}}"#,
            r#"{"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"Let me think. "}}"#,
            r#"{"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"Done."}}"#,
            r#"{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"Answer."}}"#,
            r#"{"type":"message_delta","delta":{"stop_reason":"end_turn"}}"#,
            r#"{"type":"message_stop"}"#,
        ],
        Outcome::Completed,
    );
    assert_eq!(deltas(&events, Channel::Reasoning), "Let me think. Done.");
    assert_eq!(deltas(&events, Channel::Text), "Answer.");
}

#[test]
fn tool_turn_streams_json_args_and_closes_completed() {
    let events = run(
        &[
            r#"{"type":"message_start","message":{"id":"m","role":"assistant","model":"m"}}"#,
            r#"{"type":"content_block_start","index":0,"content_block":{"type":"tool_use","id":"toolu_1","name":"get_weather"}}"#,
            r#"{"type":"content_block_delta","index":0,"delta":{"type":"input_json_delta","partial_json":"{\"location\":"}}"#,
            r#"{"type":"content_block_delta","index":0,"delta":{"type":"input_json_delta","partial_json":"\"Paris\"}"}}"#,
            r#"{"type":"content_block_stop","index":0}"#,
            r#"{"type":"message_delta","delta":{"stop_reason":"tool_use"}}"#,
            r#"{"type":"message_stop"}"#,
        ],
        Outcome::Completed,
    );

    let tool: ToolCallId = "toolu_1".into();
    let start = events.iter().find_map(|e| match e {
        SessionEvent::ToolCallStart(s) => Some(s),
        _ => None,
    });
    let start = start.expect("toolCallStart");
    assert_eq!(start.name, "get_weather");
    assert_eq!(start.tool_call_id, tool);

    let args: String = events
        .iter()
        .filter_map(|e| match e {
            SessionEvent::ToolCallUpdate(u) if u.tool_call_id == tool => {
                Some(u.arguments_fragment.as_str())
            }
            _ => None,
        })
        .collect();
    assert_eq!(args, r#"{"location":"Paris"}"#);

    let ends: Vec<&ToolCallEnd> = events
        .iter()
        .filter_map(|e| match e {
            SessionEvent::ToolCallEnd(end) if end.tool_call_id == tool => Some(end),
            _ => None,
        })
        .collect();
    assert_eq!(ends.len(), 1);
    assert_eq!(ends[0].status, ToolCallStatus::Completed);

    match &events[events.len() - 2] {
        SessionEvent::MessageEnd(end) => assert_eq!(end.stop_reason, StopReason::ToolUse),
        other => panic!("expected messageEnd, got {other:?}"),
    }

    let state = reduce(&events);
    assert!(state.messages.iter().all(|m| !m.is_streaming()));
    assert_eq!(events.last(), Some(&SessionEvent::Done));
}

#[test]
fn error_event_ends_the_turn_with_an_actionable_attributed_error() {
    let events = run(
        &[
            r#"{"type":"message_start","message":{"id":"msg_3","role":"assistant","model":"claude-opus-4-8","usage":{"input_tokens":9}}}"#,
            r#"{"type":"error","error":{"type":"overloaded_error","message":"Overloaded, please retry."}}"#,
        ],
        Outcome::Failed,
    );

    let error = events.iter().find_map(|e| match e {
        SessionEvent::Error(err) => Some(err),
        _ => None,
    });
    let error = error.expect("error event");
    assert_eq!(error.code, ErrorCode::Server);
    assert!(error.message.contains("Overloaded"));
    assert_eq!(error.message_key, Some(ErrorReason::ServerSaid));
    assert_eq!(
        error
            .message_args
            .as_ref()
            .and_then(|args| args.get("said")),
        Some(&error.message)
    );
    assert!(error
        .underlying
        .as_deref()
        .unwrap()
        .contains("overloaded_error"));
    assert_eq!(error.message_id, Some(ASSISTANT.into()));

    match &events[events.len() - 2] {
        SessionEvent::MessageEnd(end) => assert_eq!(end.stop_reason, StopReason::Error),
        other => panic!("expected messageEnd, got {other:?}"),
    }
    assert_eq!(events.last(), Some(&SessionEvent::Done));
}

#[test]
fn authentication_error_maps_to_the_auth_code() {
    let events = run(
        &[
            r#"{"type":"message_start","message":{"id":"m","role":"assistant","model":"m"}}"#,
            r#"{"type":"error","error":{"type":"authentication_error","message":"invalid x-api-key"}}"#,
        ],
        Outcome::Failed,
    );
    let error = events.iter().find_map(|e| match e {
        SessionEvent::Error(err) => Some(err),
        _ => None,
    });
    assert_eq!(error.map(|e| e.code), Some(ErrorCode::Auth));
}

#[test]
fn a_turn_cut_off_mid_stream_synthesizes_cancelled_terminals() {
    let mut mapper = AnthropicStreamMapper::new(ASSISTANT.into(), "m");
    let _ = mapper.map(&sse(
        r#"{"type":"message_start","message":{"id":"msg_x","role":"assistant","model":"m"}}"#,
    ));
    let _ = mapper.map(&sse(
        r#"{"type":"content_block_start","index":0,"content_block":{"type":"text"}}"#,
    ));
    let terminal = mapper.finish(Outcome::Cancelled);

    let end = terminal.iter().find_map(|e| match e {
        SessionEvent::MessageEnd(end) => Some(end),
        _ => None,
    });
    assert_eq!(end.map(|e| e.stop_reason), Some(StopReason::Cancelled));
    assert_eq!(terminal.last(), Some(&SessionEvent::Done));
}

#[test]
fn message_stop_marks_done_and_ignores_trailing_frames() {
    let mut mapper = AnthropicStreamMapper::new(ASSISTANT.into(), "m");
    let _ = mapper.map(&sse(
        r#"{"type":"message_start","message":{"id":"m","role":"assistant","model":"m"}}"#,
    ));
    let _ = mapper.map(&sse(r#"{"type":"message_stop"}"#));
    assert!(mapper.saw_done());
    let stray = mapper.map(&sse(
        r#"{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"late"}}"#,
    ));
    assert!(stray.is_empty());
}

#[test]
fn silent_stream_has_no_decoded_chunks_and_no_message_end() {
    let mut mapper = AnthropicStreamMapper::new(ASSISTANT.into(), "m");
    let _ = mapper.map(&sse("<html>502</html>"));
    assert_eq!(mapper.decoded_chunks(), 0);
    assert!(!mapper.saw_done());
    assert_eq!(mapper.finish(Outcome::Failed), vec![SessionEvent::Done]);
}

#[test]
fn absurd_token_counts_do_not_panic_or_wrap() {
    let huge = i64::MAX;
    let events = run(
        &[
            &format!(
                r#"{{"type":"message_start","message":{{"id":"msg_x","role":"assistant","model":"m","usage":{{"input_tokens":{huge}}}}}}}"#
            ),
            r#"{"type":"content_block_start","index":0,"content_block":{"type":"text"}}"#,
            r#"{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"hi"}}"#,
            r#"{"type":"content_block_stop","index":0}"#,
            &format!(
                r#"{{"type":"message_delta","delta":{{"stop_reason":"end_turn"}},"usage":{{"output_tokens":{huge}}}}}"#
            ),
            r#"{"type":"message_stop"}"#,
        ],
        Outcome::Completed,
    );

    match &events[events.len() - 2] {
        SessionEvent::MessageEnd(end) => {
            let usage = end.usage.as_ref().expect("usage");
            assert_eq!(usage.total_tokens, Some(i64::MAX));
            assert!(usage.total_tokens.unwrap() > 0);
        }
        other => panic!("expected messageEnd before done, got {other:?}"),
    }
}

#[test]
fn negative_token_counts_are_clamped_rather_than_subtracted() {
    let events = run(
        &[
            r#"{"type":"message_start","message":{"id":"msg_y","role":"assistant","model":"m","usage":{"input_tokens":-9000}}}"#,
            r#"{"type":"content_block_start","index":0,"content_block":{"type":"text"}}"#,
            r#"{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"hi"}}"#,
            r#"{"type":"content_block_stop","index":0}"#,
            r#"{"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":{"output_tokens":5}}"#,
            r#"{"type":"message_stop"}"#,
        ],
        Outcome::Completed,
    );

    match &events[events.len() - 2] {
        SessionEvent::MessageEnd(end) => {
            let usage = end.usage.as_ref().expect("usage");
            assert_eq!(usage.prompt_tokens, Some(0));
            assert_eq!(usage.completion_tokens, Some(5));
            assert_eq!(usage.total_tokens, Some(5));
        }
        other => panic!("expected messageEnd before done, got {other:?}"),
    }
}
