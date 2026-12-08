use crate::event::{MessageId, SessionEvent};
use crate::log_repair::RESTING_TAILS;

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum ForkRefusal {
    UnreadableLog,
    TurnUnfinished,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct ForkPrefix {
    pub events: Vec<String>,
    pub refusal: Option<ForkRefusal>,
}

pub fn prefix(events: &[SessionEvent], after_message: &MessageId) -> Option<Vec<SessionEvent>> {
    let cut = events.iter().position(|event| match event {
        SessionEvent::MessageEnd(payload) => &payload.message_id == after_message,
        _ => false,
    })?;

    let mut prefix: Vec<SessionEvent> = events[..=cut].to_vec();
    debug_assert!(
        !RESTING_TAILS.contains(&"message_end"),
        "message_end became a resting tail; the fork terminator now needs a guard",
    );
    prefix.push(SessionEvent::Done);
    Some(prefix)
}

#[uniffi::export]
pub fn fork_prefix_events(event_json: Vec<String>, after_message_id: String) -> ForkPrefix {
    let mut events: Vec<SessionEvent> = Vec::with_capacity(event_json.len());
    for line in &event_json {
        match serde_json::from_str(line) {
            Ok(event) => events.push(event),
            Err(_) => {
                return ForkPrefix {
                    events: Vec::new(),
                    refusal: Some(ForkRefusal::UnreadableLog),
                }
            }
        }
    }

    match prefix(&events, &MessageId(after_message_id)) {
        Some(prefix) => {
            let mut lines = Vec::with_capacity(prefix.len());
            for event in &prefix {
                match serde_json::to_string(event) {
                    Ok(line) => lines.push(line),
                    Err(_) => {
                        return ForkPrefix {
                            events: Vec::new(),
                            refusal: Some(ForkRefusal::UnreadableLog),
                        }
                    }
                }
            }
            ForkPrefix {
                events: lines,
                refusal: None,
            }
        }
        None => ForkPrefix {
            events: Vec::new(),
            refusal: Some(ForkRefusal::TurnUnfinished),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::{
        AgentBoundary, Channel, MessageDelta, MessageEnd, MessageStart, Role, StopReason,
        ToolCallEnd, ToolCallId, ToolCallStart, ToolCallStatus,
    };

    fn message(id: &str, role: Role, text: &str) -> Vec<SessionEvent> {
        vec![
            SessionEvent::MessageStart(MessageStart {
                message_id: MessageId(id.into()),
                role,
                model: None,
                server: None,
                supersedes: None,
                access: None,
            }),
            SessionEvent::MessageDelta(MessageDelta {
                message_id: MessageId(id.into()),
                channel: Channel::Text,
                text: text.into(),
                output_tokens: None,
            }),
            SessionEvent::MessageEnd(MessageEnd {
                message_id: MessageId(id.into()),
                stop_reason: StopReason::Natural,
                usage: None,
            }),
        ]
    }

    fn two_turns() -> Vec<SessionEvent> {
        let mut events = message("u1", Role::User, "first question");
        events.extend(message("a1", Role::Assistant, "first answer"));
        events.push(SessionEvent::Done);
        events.extend(message("u2", Role::User, "second question"));
        events.extend(message("a2", Role::Assistant, "second answer"));
        events.push(SessionEvent::Done);
        events
    }

    fn tags(events: &[SessionEvent]) -> Vec<&str> {
        events.iter().map(|e| e.type_tag()).collect()
    }

    #[test]
    fn the_fork_ends_at_the_chosen_turn_and_drops_what_followed() {
        let prefix = prefix(&two_turns(), &MessageId("a1".into())).expect("a1 has a message_end");

        assert_eq!(
            tags(&prefix),
            [
                "message_start",
                "message_delta",
                "message_end",
                "message_start",
                "message_delta",
                "message_end",
                "done",
            ]
        );
        let text: String = prefix
            .iter()
            .filter_map(|event| match event {
                SessionEvent::MessageDelta(delta) => Some(delta.text.clone()),
                _ => None,
            })
            .collect();
        assert!(text.contains("first answer"));
        assert!(!text.contains("second"));
    }

    #[test]
    fn a_fork_is_terminated_so_it_is_a_log_at_rest() {
        let prefix = prefix(&two_turns(), &MessageId("a1".into())).unwrap();
        assert_eq!(prefix.last().map(|e| e.type_tag()), Some("done"));
    }

    #[test]
    fn the_fork_carries_exactly_one_closing_done() {
        let mut events = message("u1", Role::User, "hi");
        events.push(SessionEvent::AgentBoundary(AgentBoundary {
            armed: true,
            harness: Some("whelk_daemon".into()),
            host: None,
            workspace: None,
            session_id: None,
            seeded_from_transcript: false,
        }));
        events.extend(message("a1", Role::Assistant, "hello"));
        events.push(SessionEvent::Done);

        let prefix = prefix(&events, &MessageId("u1".into())).unwrap();
        assert_eq!(tags(&prefix).iter().filter(|t| **t == "done").count(), 1);
        assert_eq!(prefix.last().map(|e| e.type_tag()), Some("done"));
        assert!(!tags(&prefix).contains(&"agent_boundary"));
    }

    #[test]
    fn tool_calls_inside_the_chosen_turn_come_with_it() {
        let mut events = message("u1", Role::User, "run it");
        events.push(SessionEvent::MessageStart(MessageStart {
            message_id: MessageId("a1".into()),
            role: Role::Assistant,
            model: None,
            server: None,
            supersedes: None,
            access: None,
        }));
        events.push(SessionEvent::ToolCallStart(ToolCallStart {
            tool_call_id: ToolCallId("c1".into()),
            message_id: MessageId("a1".into()),
            name: "bash".into(),
            source: None,
            access: None,
        }));
        events.push(SessionEvent::ToolCallEnd(ToolCallEnd {
            tool_call_id: ToolCallId("c1".into()),
            status: ToolCallStatus::Completed,
            result: Some("exit 0".into()),
            parts: None,
            model_view: None,
        }));
        events.push(SessionEvent::MessageEnd(MessageEnd {
            message_id: MessageId("a1".into()),
            stop_reason: StopReason::Natural,
            usage: None,
        }));
        events.push(SessionEvent::Done);

        let prefix = prefix(&events, &MessageId("a1".into())).unwrap();
        assert!(tags(&prefix).contains(&"tool_call_start"));
        assert!(tags(&prefix).contains(&"tool_call_end"));
    }

    #[test]
    fn a_turn_with_no_end_cannot_be_forked() {
        let mut events = message("u1", Role::User, "hi");
        events.push(SessionEvent::MessageStart(MessageStart {
            message_id: MessageId("a1".into()),
            role: Role::Assistant,
            model: None,
            server: None,
            supersedes: None,
            access: None,
        }));
        assert!(prefix(&events, &MessageId("a1".into())).is_none());
    }

    #[test]
    fn a_message_that_is_not_in_the_log_cannot_be_forked() {
        assert!(prefix(&two_turns(), &MessageId("nope".into())).is_none());
    }

    fn lines(events: &[SessionEvent]) -> Vec<String> {
        events
            .iter()
            .map(|e| serde_json::to_string(e).unwrap())
            .collect()
    }

    #[test]
    fn the_bridge_returns_the_prefix_as_json_lines() {
        let result = fork_prefix_events(lines(&two_turns()), "a1".into());
        assert_eq!(result.refusal, None);
        assert_eq!(result.events.len(), 7);
        assert!(result.events.last().unwrap().contains("\"done\""));
    }

    #[test]
    fn an_unfinished_turn_and_an_unreadable_log_are_different_refusals() {
        let streaming = fork_prefix_events(lines(&message("u1", Role::User, "hi")), "a1".into());
        assert_eq!(streaming.refusal, Some(ForkRefusal::TurnUnfinished));
        assert!(streaming.events.is_empty());

        let broken = fork_prefix_events(vec!["{not json".into()], "a1".into());
        assert_eq!(broken.refusal, Some(ForkRefusal::UnreadableLog));
        assert!(broken.events.is_empty());
    }

    #[test]
    fn one_unreadable_entry_refuses_the_whole_fork() {
        let mut json = lines(&two_turns());
        json.insert(2, "{not json".into());
        let result = fork_prefix_events(json, "a1".into());
        assert_eq!(result.refusal, Some(ForkRefusal::UnreadableLog));
        assert!(result.events.is_empty());
    }

    #[test]
    fn an_unknown_event_inside_the_turn_survives_the_fork() {
        let mut json = lines(&message("u1", Role::User, "hi"));
        json.insert(1, r#"{"type":"from_a_newer_build","keep":"this"}"#.into());
        let result = fork_prefix_events(json, "u1".into());

        assert_eq!(result.refusal, None);
        assert!(
            result
                .events
                .iter()
                .any(|line| line.contains("\"keep\":\"this\"")),
            "an unknown event lost its fields: {:?}",
            result.events
        );
    }
}
