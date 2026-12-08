use crate::event::{
    ErrorCode, ErrorReason, MessageEnd, Role, SessionError, SessionEvent, StopReason,
};
use crate::projection::TranscriptState;

pub const RESTING_TAILS: [&str; 5] = [
    "done",
    "agent_boundary",
    "prompt_queued",
    "prompt_dequeued",
    "verdict",
];

#[uniffi::export]
pub fn resting_tail_types() -> Vec<String> {
    RESTING_TAILS.iter().map(|t| t.to_string()).collect()
}

pub fn needs_repair(last_event_type: Option<&str>) -> bool {
    match last_event_type {
        Some(tag) => !RESTING_TAILS.contains(&tag),
        None => false,
    }
}

pub fn terminal_events(
    state: &TranscriptState,
    cut_off_message: &str,
    no_reply_message: &str,
) -> Vec<SessionEvent> {
    let mut terminal = Vec::new();

    for message in &state.messages {
        if message.role == Role::Assistant && message.is_streaming() {
            terminal.push(SessionEvent::Error(SessionError {
                code: ErrorCode::Cancelled,
                message: cut_off_message.to_string(),
                underlying: Some("process died mid-turn; log repaired at launch".to_string()),
                message_id: Some(message.id.clone()),
                retry_after: None,
                message_key: Some(ErrorReason::TurnCutOff),
                message_args: None,
            }));
            terminal.push(SessionEvent::MessageEnd(MessageEnd {
                message_id: message.id.clone(),
                stop_reason: StopReason::Error,
                usage: None,
            }));
        }
    }

    if terminal.is_empty() && state.messages.last().map(|m| m.role) == Some(Role::User) {
        terminal.push(SessionEvent::Error(SessionError {
            code: ErrorCode::Cancelled,
            message: no_reply_message.to_string(),
            underlying: Some(
                "process died before the reply started; log repaired at launch".to_string(),
            ),
            message_id: None,
            retry_after: None,
            message_key: Some(ErrorReason::TurnNeverStarted),
            message_args: None,
        }));
    }

    terminal.push(SessionEvent::Done);
    terminal
}

#[uniffi::export]
pub fn repair_terminal_events(
    event_json: Vec<String>,
    cut_off_message: String,
    no_reply_message: String,
) -> Vec<String> {
    let mut events: Vec<SessionEvent> = Vec::with_capacity(event_json.len());
    for line in &event_json {
        match serde_json::from_str(line) {
            Ok(event) => events.push(event),
            Err(_) => return Vec::new(),
        }
    }
    let state = crate::projection::reduce(&events);
    terminal_events(&state, &cut_off_message, &no_reply_message)
        .iter()
        .filter_map(|event| serde_json::to_string(event).ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::{MessageId, MessageStart};
    use crate::projection::reduce;

    fn state_from(events: Vec<SessionEvent>) -> TranscriptState {
        reduce(&events)
    }

    fn user(text: &str) -> Vec<SessionEvent> {
        vec![
            SessionEvent::MessageStart(MessageStart {
                message_id: MessageId("u1".into()),
                role: Role::User,
                model: None,
                server: None,
                supersedes: None,
                access: None,
            }),
            SessionEvent::MessageDelta(crate::event::MessageDelta {
                message_id: MessageId("u1".into()),
                text: text.to_string(),
                channel: crate::event::Channel::Text,
                output_tokens: None,
            }),
            SessionEvent::MessageEnd(MessageEnd {
                message_id: MessageId("u1".into()),
                stop_reason: StopReason::Natural,
                usage: None,
            }),
        ]
    }

    fn streaming_reply() -> Vec<SessionEvent> {
        vec![
            SessionEvent::MessageStart(MessageStart {
                message_id: MessageId("a1".into()),
                role: Role::Assistant,
                model: Some("m".into()),
                server: None,
                supersedes: None,
                access: None,
            }),
            SessionEvent::MessageDelta(crate::event::MessageDelta {
                message_id: MessageId("a1".into()),
                text: "partial".to_string(),
                channel: crate::event::Channel::Text,
                output_tokens: None,
            }),
        ]
    }

    #[test]
    fn a_reply_cut_off_mid_stream_gets_an_error_an_end_and_a_done() {
        let mut events = user("hi");
        events.extend(streaming_reply());
        let terminal = terminal_events(&state_from(events), "cut off", "no reply");

        assert_eq!(terminal.len(), 3);
        match &terminal[0] {
            SessionEvent::Error(error) => {
                assert_eq!(error.message, "cut off");
                assert_eq!(error.message_id, Some(MessageId("a1".into())));
                assert_eq!(error.code, ErrorCode::Cancelled);
            }
            other => panic!("expected an error, got {other:?}"),
        }
        match &terminal[1] {
            SessionEvent::MessageEnd(end) => {
                assert_eq!(end.message_id, MessageId("a1".into()));
                assert_eq!(end.stop_reason, StopReason::Error);
            }
            other => panic!("expected a message_end, got {other:?}"),
        }
        assert!(matches!(terminal[2], SessionEvent::Done));
    }

    #[test]
    fn a_prompt_with_no_reply_yet_gets_a_standalone_error() {
        let terminal = terminal_events(&state_from(user("hi")), "cut off", "no reply");
        assert_eq!(terminal.len(), 2);
        match &terminal[0] {
            SessionEvent::Error(error) => {
                assert_eq!(error.message, "no reply");
                assert_eq!(error.message_id, None);
            }
            other => panic!("expected an error, got {other:?}"),
        }
        assert!(matches!(terminal[1], SessionEvent::Done));
    }

    #[test]
    fn a_finished_turn_only_gets_the_done_it_is_missing() {
        let mut events = user("hi");
        events.extend(streaming_reply());
        events.push(SessionEvent::MessageEnd(MessageEnd {
            message_id: MessageId("a1".into()),
            stop_reason: StopReason::Natural,
            usage: None,
        }));
        let terminal = terminal_events(&state_from(events), "cut off", "no reply");
        assert_eq!(terminal.len(), 1);
        assert!(matches!(terminal[0], SessionEvent::Done));
    }

    #[test]
    fn the_resting_tails_are_the_only_types_that_need_no_repair() {
        for tag in RESTING_TAILS {
            assert!(!needs_repair(Some(tag)), "{tag} is a log at rest");
        }
        assert!(needs_repair(Some("message_delta")));
        assert!(needs_repair(Some("tool_call_start")));
        assert!(!needs_repair(None));
    }

    #[test]
    fn the_bridge_returns_appendable_json_lines() {
        let mut events = user("hi");
        events.extend(streaming_reply());
        let lines = repair_terminal_events(
            events
                .iter()
                .map(|e| serde_json::to_string(e).unwrap())
                .collect(),
            "cut off".into(),
            "no reply".into(),
        );

        assert_eq!(lines.len(), 3);
        for line in &lines {
            serde_json::from_str::<SessionEvent>(line).expect("a terminal line must round-trip");
        }
    }

    #[test]
    fn a_log_the_bridge_cannot_read_appends_nothing() {
        assert!(repair_terminal_events(vec!["not json".into()], "a".into(), "b".into()).is_empty());
    }

    #[test]
    fn an_end_with_a_stop_reason_from_a_newer_whelk_still_closes_the_message() {
        let mut lines: Vec<String> = user("hi")
            .iter()
            .map(|event| serde_json::to_string(event).unwrap())
            .collect();
        lines.push(r#"{"type":"message_start","message_id":"a1","role":"assistant"}"#.into());
        lines.push(
            r#"{"type":"message_end","message_id":"a1","stop_reason":"a_reason_from_next_year"}"#
                .into(),
        );
        let appended = repair_terminal_events(lines, "cut off".into(), "no reply".into());
        assert!(
            !appended.iter().any(|event| event.contains("cut off")),
            "a closed message is not cut off: {appended:?}"
        );
        assert_eq!(appended.len(), 1, "{appended:?}");
        assert!(appended[0].contains("\"done\""));
    }

    #[test]
    fn the_bridge_takes_the_log_the_fold_takes() {
        let mut events = user("hi");
        events.extend(streaming_reply());
        let lines: Vec<String> = events
            .iter()
            .map(|e| serde_json::to_string(e).unwrap())
            .collect();
        assert!(!crate::projection::fold_event_log(
            lines
                .iter()
                .map(|event_json| crate::projection::TimedEvent {
                    timestamp_ms: None,
                    event_json: event_json.clone(),
                })
                .collect()
        )
        .is_empty());
        assert!(!repair_terminal_events(lines, "a".into(), "b".into()).is_empty());
    }
}
