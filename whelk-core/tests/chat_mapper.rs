use whelk_core::*;

fn sse(data: &str) -> ServerSentEvent {
    ServerSentEvent {
        data: data.to_string(),
        ..Default::default()
    }
}

fn run(chunks: &[&str], outcome: Outcome) -> Vec<SessionEvent> {
    let mut mapper = ChatStreamMapper::new("asst-1".into(), "requested-model");
    let mut events = Vec::new();
    for c in chunks {
        events.extend(mapper.map(&sse(c)));
    }
    events.extend(mapper.finish(outcome));
    events
}

fn channels(events: &[SessionEvent]) -> Vec<(Channel, String)> {
    events
        .iter()
        .filter_map(|e| match e {
            SessionEvent::MessageDelta(d) => Some((d.channel, d.text.clone())),
            _ => None,
        })
        .collect()
}

fn start(model: &str) -> SessionEvent {
    SessionEvent::MessageStart(MessageStart {
        message_id: "asst-1".into(),
        role: Role::Assistant,
        model: Some(model.into()),
        server: None,
        supersedes: None,
        access: None,
    })
}

fn text(t: &str) -> SessionEvent {
    SessionEvent::MessageDelta(MessageDelta {
        message_id: "asst-1".into(),
        channel: Channel::Text,
        text: t.into(),
        output_tokens: None,
    })
}

const LMSTUDIO: &[&str] = &[
    r#"{"model":"qwen/qwen3-30b-a3b-2507","choices":[{"index":0,"delta":{"role":"assistant","content":"Sh"},"finish_reason":null}]}"#,
    r#"{"model":"qwen/qwen3-30b-a3b-2507","choices":[{"index":0,"delta":{"content":"ells"},"finish_reason":null}]}"#,
    r#"{"model":"qwen/qwen3-30b-a3b-2507","choices":[{"index":0,"delta":{"content":" are"},"finish_reason":null}]}"#,
    r#"{"model":"qwen/qwen3-30b-a3b-2507","choices":[{"index":0,"delta":{"content":" grown"},"finish_reason":null}]}"#,
    r#"{"model":"qwen/qwen3-30b-a3b-2507","choices":[{"index":0,"delta":{"content":","},"finish_reason":null}]}"#,
    r#"{"model":"qwen/qwen3-30b-a3b-2507","choices":[{"index":0,"delta":{"content":" not"},"finish_reason":null}]}"#,
    r#"{"model":"qwen/qwen3-30b-a3b-2507","choices":[{"index":0,"delta":{"content":" rented"},"finish_reason":null}]}"#,
    r#"{"model":"qwen/qwen3-30b-a3b-2507","choices":[{"index":0,"delta":{"content":"."},"finish_reason":null}]}"#,
    r#"{"model":"qwen/qwen3-30b-a3b-2507","choices":[{"index":0,"delta":{},"finish_reason":"stop"}]}"#,
    r#"{"model":"qwen/qwen3-30b-a3b-2507","choices":[],"usage":{"prompt_tokens":24,"completion_tokens":9,"total_tokens":33}}"#,
    "[DONE]",
];

#[test]
fn lm_studio_stream_maps_to_the_full_event_sequence() {
    let events = run(LMSTUDIO, Outcome::Completed);
    let expected = vec![
        start("qwen/qwen3-30b-a3b-2507"),
        text("Sh"),
        text("ells"),
        text(" are"),
        text(" grown"),
        text(","),
        text(" not"),
        text(" rented"),
        text("."),
        SessionEvent::MessageEnd(MessageEnd {
            message_id: "asst-1".into(),
            stop_reason: StopReason::Natural,
            usage: Some(TokenUsage {
                prompt_tokens: Some(24),
                completion_tokens: Some(9),
                total_tokens: Some(33),
            }),
        }),
        SessionEvent::Done,
    ];
    assert_eq!(events, expected);
}

#[test]
fn reasoning_content_streams_on_the_reasoning_channel_in_order() {
    let events = run(
        &[
            r#"{"model":"m","choices":[{"index":0,"delta":{"reasoning_content":"Okay, the user "},"finish_reason":null}]}"#,
            r#"{"model":"m","choices":[{"index":0,"delta":{"reasoning_content":"wants "},"finish_reason":null}]}"#,
            r#"{"model":"m","choices":[{"index":0,"delta":{"reasoning_content":"a greeting."},"finish_reason":null}]}"#,
            r#"{"model":"m","choices":[{"index":0,"delta":{"content":"Hi "},"finish_reason":null}]}"#,
            r#"{"model":"m","choices":[{"index":0,"delta":{"content":"there"},"finish_reason":null}]}"#,
            r#"{"model":"m","choices":[{"index":0,"delta":{"content":"!"},"finish_reason":"stop"}]}"#,
        ],
        Outcome::Completed,
    );
    let ch = channels(&events);
    assert_eq!(
        ch.iter().map(|(c, _)| *c).collect::<Vec<_>>(),
        vec![
            Channel::Reasoning,
            Channel::Reasoning,
            Channel::Reasoning,
            Channel::Text,
            Channel::Text,
            Channel::Text
        ]
    );
    let reasoning: String = ch
        .iter()
        .filter(|(c, _)| *c == Channel::Reasoning)
        .map(|(_, t)| t.as_str())
        .collect();
    let body: String = ch
        .iter()
        .filter(|(c, _)| *c == Channel::Text)
        .map(|(_, t)| t.as_str())
        .collect();
    assert_eq!(reasoning, "Okay, the user wants a greeting.");
    assert_eq!(body, "Hi there!");
}

#[test]
fn ollamas_reasoning_key_feeds_the_same_reasoning_channel() {
    let events = run(
        &[
            r#"{"model":"m","choices":[{"index":0,"delta":{"reasoning":"Thinking about tides."},"finish_reason":null}]}"#,
            r#"{"model":"m","choices":[{"index":0,"delta":{"content":"The sea is vast."},"finish_reason":"stop"}]}"#,
        ],
        Outcome::Completed,
    );
    let ch = channels(&events);
    assert_eq!(
        ch.iter().map(|(c, _)| *c).collect::<Vec<_>>(),
        vec![Channel::Reasoning, Channel::Text]
    );
    assert_eq!(ch[0].1, "Thinking about tides.");
    assert_eq!(ch[1].1, "The sea is vast.");
}

const TOOL_CALL: &[&str] = &[
    r#"{"model":"qwen/qwen3-30b-a3b-2507","choices":[{"index":0,"delta":{"role":"assistant","tool_calls":[{"index":0,"id":"call_8LkVrH2m","type":"function","function":{"name":"get_weather","arguments":"{\"city"}}]},"finish_reason":null}]}"#,
    r#"{"model":"qwen/qwen3-30b-a3b-2507","choices":[{"index":0,"delta":{"tool_calls":[{"index":0,"function":{"arguments":"\": \"Port"}}]},"finish_reason":null}]}"#,
    r#"{"model":"qwen/qwen3-30b-a3b-2507","choices":[{"index":0,"delta":{"tool_calls":[{"index":0,"function":{"arguments":"land\"}"}}]},"finish_reason":null}]}"#,
    r#"{"model":"qwen/qwen3-30b-a3b-2507","choices":[{"index":0,"delta":{},"finish_reason":"tool_calls"}]}"#,
    "[DONE]",
];

#[test]
fn tool_call_chunks_parse_into_start_update_end() {
    let events = run(TOOL_CALL, Outcome::Completed);
    let tool: ToolCallId = "call_8LkVrH2m".into();
    let expected = vec![
        start("qwen/qwen3-30b-a3b-2507"),
        SessionEvent::ToolCallStart(ToolCallStart {
            tool_call_id: tool.clone(),
            message_id: "asst-1".into(),
            name: "get_weather".into(),
            source: None,
            access: None,
        }),
        SessionEvent::ToolCallUpdate(ToolCallUpdate {
            tool_call_id: tool.clone(),
            arguments_fragment: "{\"city".into(),
        }),
        SessionEvent::ToolCallUpdate(ToolCallUpdate {
            tool_call_id: tool.clone(),
            arguments_fragment: "\": \"Port".into(),
        }),
        SessionEvent::ToolCallUpdate(ToolCallUpdate {
            tool_call_id: tool.clone(),
            arguments_fragment: "land\"}".into(),
        }),
        SessionEvent::ToolCallEnd(ToolCallEnd {
            tool_call_id: tool,
            status: ToolCallStatus::Completed,
            result: None,
            parts: None,
            model_view: None,
        }),
        SessionEvent::MessageEnd(MessageEnd {
            message_id: "asst-1".into(),
            stop_reason: StopReason::ToolUse,
            usage: None,
        }),
        SessionEvent::Done,
    ];
    assert_eq!(events, expected);
}

#[test]
fn cancel_mid_stream_ends_with_cancelled_stop_reason() {
    let events = run(&LMSTUDIO[..2], Outcome::Cancelled);
    let expected = vec![
        start("qwen/qwen3-30b-a3b-2507"),
        text("Sh"),
        text("ells"),
        SessionEvent::MessageEnd(MessageEnd {
            message_id: "asst-1".into(),
            stop_reason: StopReason::Cancelled,
            usage: None,
        }),
        SessionEvent::Done,
    ];
    assert_eq!(events, expected);
}

#[test]
fn cancel_mid_tool_call_closes_the_tool_call_as_cancelled_before_message_end() {
    let events = run(&TOOL_CALL[..3], Outcome::Cancelled);
    let tail = &events[events.len() - 3..];
    assert_eq!(
        tail,
        &[
            SessionEvent::ToolCallEnd(ToolCallEnd {
                tool_call_id: "call_8LkVrH2m".into(),
                status: ToolCallStatus::Cancelled,
                result: None,
                parts: None,
                model_view: None,
            }),
            SessionEvent::MessageEnd(MessageEnd {
                message_id: "asst-1".into(),
                stop_reason: StopReason::Cancelled,
                usage: None,
            }),
            SessionEvent::Done,
        ]
    );
}

#[test]
fn undecodable_chunks_are_skipped_stream_continues() {
    let mut mapper = ChatStreamMapper::new("m".into(), "m1");
    assert!(mapper.map(&sse("{definitely not json")).is_empty());
    let events = mapper.map(&sse(
        r#"{"model":"m1","choices":[{"index":0,"delta":{"content":"ok"},"finish_reason":null}]}"#,
    ));
    assert_eq!(events.len(), 2);
    assert_eq!(mapper.decoded_chunks(), 1);
}

#[test]
fn a_stream_with_zero_decodable_chunks_is_detectable() {
    let mut mapper = ChatStreamMapper::new("m".into(), "m1");
    let _ = mapper.map(&sse("<html>404</html>"));
    assert_eq!(mapper.decoded_chunks(), 0);
    assert!(!mapper.saw_done());
    let terminal = mapper.finish(Outcome::Failed);
    assert_eq!(terminal, vec![SessionEvent::Done]);
}

#[test]
fn an_error_frame_ends_the_turn_once_as_an_error() {
    let mut mapper = ChatStreamMapper::new("m".into(), "m1");
    let _ = mapper.map(&sse(
        r#"{"model":"m1","choices":[{"index":0,"delta":{"content":"Hel"},"finish_reason":null}]}"#,
    ));
    let ended = mapper.map(&sse(
        r#"{"error":{"message":"context length exceeded","type":"server_error"}}"#,
    ));
    let error = ended
        .iter()
        .find_map(|event| match event {
            SessionEvent::Error(error) => Some(error),
            _ => None,
        })
        .expect("the provider's refusal is said");
    assert_eq!(error.message, "context length exceeded");
    assert_eq!(error.code, ErrorCode::Server);
    assert_eq!(
        error.message_id,
        Some("m".into()),
        "it lands on the open message"
    );
    assert_eq!(
        ended
            .iter()
            .filter(|event| matches!(event, SessionEvent::MessageEnd(_)))
            .count(),
        1,
        "the turn ends once, as an error"
    );
    assert!(matches!(
        ended
            .iter()
            .find(|e| matches!(e, SessionEvent::MessageEnd(_))),
        Some(SessionEvent::MessageEnd(MessageEnd {
            stop_reason: StopReason::Error,
            ..
        }))
    ));
    assert!(ended
        .iter()
        .any(|event| matches!(event, SessionEvent::Done)));
    assert!(mapper.saw_done(), "nothing after the refusal is read");

    let stray = mapper.map(&sse(
        r#"{"model":"m1","choices":[{"index":0,"delta":{"content":"lo"},"finish_reason":null}]}"#,
    ));
    assert!(stray.is_empty());
    assert!(
        mapper.finish(Outcome::Completed).is_empty(),
        "the adapter's own finish at end of stream adds nothing: the turn ended once"
    );
}

#[test]
fn a_frame_with_no_choices_and_no_error_is_not_a_refusal() {
    let mut mapper = ChatStreamMapper::new("m".into(), "m1");
    let usage_only = mapper.map(&sse(
        r#"{"model":"m1","usage":{"prompt_tokens":3,"completion_tokens":1,"total_tokens":4}}"#,
    ));
    assert!(
        !usage_only
            .iter()
            .any(|event| matches!(event, SessionEvent::Error(_))),
        "a usage frame ends nothing"
    );
    assert!(!mapper.saw_done());
}

#[test]
fn events_after_done_are_ignored() {
    let mut mapper = ChatStreamMapper::new("m".into(), "m1");
    let _ = mapper.map(&sse(
        r#"{"model":"m1","choices":[{"index":0,"delta":{"content":"hi"},"finish_reason":"stop"}]}"#,
    ));
    let _ = mapper.map(&sse("[DONE]"));
    let stray = mapper.map(&sse(r#"{"model":"m1","choices":[{"index":0,"delta":{"content":"stray"},"finish_reason":null}]}"#));
    assert!(stray.is_empty());
    assert!(mapper.saw_done());
}

#[test]
fn truncation_detection() {
    let mut complete = ChatStreamMapper::new("m".into(), "m1");
    let _ = complete.map(&sse(
        r#"{"model":"m1","choices":[{"index":0,"delta":{"content":"hi"},"finish_reason":"stop"}]}"#,
    ));
    let _ = complete.map(&sse("[DONE]"));
    assert!(complete.saw_done() && complete.saw_finish_reason());

    let mut no_sentinel = ChatStreamMapper::new("m".into(), "m1");
    let _ = no_sentinel.map(&sse(
        r#"{"model":"m1","choices":[{"index":0,"delta":{"content":"hi"},"finish_reason":"stop"}]}"#,
    ));
    assert!(!no_sentinel.saw_done() && no_sentinel.saw_finish_reason());

    let mut truncated = ChatStreamMapper::new("m".into(), "m1");
    let _ = truncated.map(&sse(
        r#"{"model":"m1","choices":[{"index":0,"delta":{"content":"par"},"finish_reason":null}]}"#,
    ));
    assert!(
        !truncated.saw_done() && !truncated.saw_finish_reason() && truncated.decoded_chunks() > 0
    );
    let terminal = truncated.finish(Outcome::Failed);
    assert_eq!(
        terminal,
        vec![
            SessionEvent::MessageEnd(MessageEnd {
                message_id: "m".into(),
                stop_reason: StopReason::Error,
                usage: None,
            }),
            SessionEvent::Done,
        ]
    );
}

#[test]
fn missing_tool_call_id_falls_back_to_a_deterministic_synthetic_id() {
    let mut mapper = ChatStreamMapper::new("m7".into(), "m1");
    let events = mapper.map(&sse(
        r#"{"model":"m1","choices":[{"index":0,"delta":{"tool_calls":[{"index":0,"function":{"name":"f","arguments":"{}"}}]},"finish_reason":null}]}"#,
    ));
    let start = events.iter().find_map(|e| match e {
        SessionEvent::ToolCallStart(s) => Some(s),
        _ => None,
    });
    assert_eq!(
        start.map(|s| s.tool_call_id.clone()),
        Some("m7-tool-0".into())
    );
}

#[test]
fn full_read_path_composes_parser_mapper_and_projection() {
    let mut parser = SseParser::new();
    let mut mapper = ChatStreamMapper::new("asst-1".into(), "requested-model");
    let mut events = Vec::new();
    for chunk in LMSTUDIO {
        let framed = format!("data: {chunk}\n\n");
        for ev in parser.feed(framed.as_bytes()) {
            events.extend(mapper.map(&ev));
        }
    }
    for ev in parser.finish() {
        events.extend(mapper.map(&ev));
    }
    events.extend(mapper.finish(Outcome::Completed));

    let state = reduce(&events);
    assert_eq!(state.messages.len(), 1);
    assert_eq!(state.messages[0].text(), "Shells are grown, not rented.");
    assert_eq!(state.messages[0].stop_reason, Some(StopReason::Natural));
    assert!(!state.is_streaming());
    assert_eq!(state.total_usage().total_tokens, Some(33));
}
