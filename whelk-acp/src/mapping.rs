use agent_client_protocol::schema::v1 as acp;
use serde_json::Value;
use whelk_core::event::{
    Channel, MessageDelta, MessageId, PermissionOption, PermissionOptionId, PermissionOptionKind,
    PermissionRequest, PermissionRequestId, SessionEvent, ToolCallEnd, ToolCallId, ToolCallStart,
    ToolCallStatus, UnrecognizedEvent,
};

pub type MappedEvent = Vec<SessionEvent>;

pub fn map_update(update: &acp::SessionUpdate, turn_message: &MessageId) -> MappedEvent {
    match update {
        acp::SessionUpdate::AgentMessageChunk(chunk) => delta(chunk, turn_message, Channel::Text),

        acp::SessionUpdate::AgentThoughtChunk(chunk) => {
            delta(chunk, turn_message, Channel::Reasoning)
        }

        acp::SessionUpdate::UserMessageChunk(_) => Vec::new(),

        acp::SessionUpdate::ToolCall(call) => {
            let mut events = vec![SessionEvent::ToolCallStart(ToolCallStart {
                tool_call_id: ToolCallId(call.tool_call_id.0.to_string()),
                message_id: turn_message.clone(),
                name: call.title.clone(),
                source: None,
                access: None,
            })];
            events.extend(terminal_status(call.status, &call.tool_call_id));
            events
        }

        acp::SessionUpdate::ToolCallUpdate(update) => update
            .fields
            .status
            .and_then(|status| terminal_status(status, &update.tool_call_id))
            .into_iter()
            .collect(),

        _ => carry_unknown(update),
    }
}

fn carry_unknown(update: &acp::SessionUpdate) -> MappedEvent {
    let mut raw =
        serde_json::to_value(update).unwrap_or_else(|_| Value::Object(Default::default()));
    let tag = raw
        .get("sessionUpdate")
        .and_then(Value::as_str)
        .map(|name| format!("acp_{name}"))
        .unwrap_or_else(|| "acp_session_update".to_string());
    if let Value::Object(map) = &mut raw {
        map.insert("type".to_string(), Value::String(tag.clone()));
    }
    vec![SessionEvent::Unrecognized(UnrecognizedEvent {
        type_tag: tag,
        raw,
    })]
}

fn delta(chunk: &acp::ContentChunk, fallback: &MessageId, channel: Channel) -> MappedEvent {
    text_of(&chunk.content)
        .map(|text| {
            vec![SessionEvent::MessageDelta(MessageDelta {
                message_id: chunk_message_id(chunk, fallback),
                channel,
                text,
                output_tokens: None,
            })]
        })
        .unwrap_or_default()
}

pub fn map_permission(
    request: &acp::RequestPermissionRequest,
    working_directory: Option<String>,
) -> SessionEvent {
    let tool = &request.tool_call;
    SessionEvent::PermissionRequest(PermissionRequest {
        request_id: PermissionRequestId(tool.tool_call_id.0.to_string()),
        tool_call_id: Some(ToolCallId(tool.tool_call_id.0.to_string())),
        title: tool
            .fields
            .title
            .clone()
            .unwrap_or_else(|| "Allow this action?".to_string()),
        detail: tool.fields.raw_input.as_ref().map(|v| v.to_string()),
        options: request.options.iter().map(map_option).collect(),
        kind: tool.fields.kind.map(|k| format!("{k:?}").to_lowercase()),
        patterns: None,
        always_scope: None,
        working_directory,
        agent: None,
        reversibility: None,
        anchor: None,
    })
}

fn map_option(option: &acp::PermissionOption) -> PermissionOption {
    PermissionOption {
        id: PermissionOptionId(option.option_id.0.to_string()),
        label: option.name.clone(),
        kind: map_kind(option.kind),
    }
}

/// The wire has three kinds: allow once, allow always, deny. ACP's
/// RejectAlways collapses to a one-time deny on purpose: a standing refusal
/// is a rule, and rules are the operator's (`WHELK_RULES_PATH`), not a
/// card's answer; the agent still hears the refusal each time it asks.
pub fn map_kind(kind: acp::PermissionOptionKind) -> PermissionOptionKind {
    match kind {
        acp::PermissionOptionKind::AllowAlways => PermissionOptionKind::AllowAlways,
        acp::PermissionOptionKind::AllowOnce => PermissionOptionKind::Allow,
        _ => PermissionOptionKind::Deny,
    }
}

fn terminal_status(status: acp::ToolCallStatus, id: &acp::ToolCallId) -> Option<SessionEvent> {
    let status = match status {
        acp::ToolCallStatus::Completed => ToolCallStatus::Completed,
        acp::ToolCallStatus::Failed => ToolCallStatus::Failed,
        _ => return None,
    };
    Some(SessionEvent::ToolCallEnd(ToolCallEnd {
        tool_call_id: ToolCallId(id.0.to_string()),
        status,
        result: None,
        parts: None,
        model_view: None,
    }))
}

fn text_of(content: &acp::ContentBlock) -> Option<String> {
    match content {
        acp::ContentBlock::Text(text) => Some(text.text.clone()),
        _ => None,
    }
}

fn chunk_message_id(chunk: &acp::ContentChunk, fallback: &MessageId) -> MessageId {
    chunk
        .message_id
        .as_ref()
        .map(|id| MessageId(id.0.to_string()))
        .unwrap_or_else(|| fallback.clone())
}

pub fn map_stop_reason(reason: acp::StopReason) -> whelk_core::event::StopReason {
    use whelk_core::event::StopReason as Whelk;
    match reason {
        acp::StopReason::EndTurn => Whelk::Natural,
        acp::StopReason::MaxTokens => Whelk::Length,
        acp::StopReason::Cancelled => Whelk::Cancelled,
        acp::StopReason::Refusal | acp::StopReason::MaxTurnRequests => Whelk::Error,
        _ => Whelk::Error,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn update(json: serde_json::Value) -> acp::SessionUpdate {
        serde_json::from_value(json).expect("valid ACP session update")
    }

    fn turn() -> MessageId {
        MessageId("turn-1".to_string())
    }

    #[test]
    fn an_answer_chunk_becomes_a_text_delta() {
        let events = map_update(
            &update(serde_json::json!({
                "sessionUpdate": "agent_message_chunk",
                "content": { "type": "text", "text": "hello" }
            })),
            &turn(),
        );
        assert_eq!(events.len(), 1);
        match &events[0] {
            SessionEvent::MessageDelta(d) => {
                assert_eq!(d.channel, Channel::Text);
                assert_eq!(d.text, "hello");
                assert_eq!(d.message_id, turn());
            }
            other => panic!("expected a delta, got {other:?}"),
        }
    }

    #[test]
    fn a_thought_chunk_goes_to_the_reasoning_channel() {
        let events = map_update(
            &update(serde_json::json!({
                "sessionUpdate": "agent_thought_chunk",
                "content": { "type": "text", "text": "thinking" }
            })),
            &turn(),
        );
        match &events[0] {
            SessionEvent::MessageDelta(d) => assert_eq!(d.channel, Channel::Reasoning),
            other => panic!("expected a delta, got {other:?}"),
        }
    }

    #[test]
    fn a_chunk_with_its_own_id_keeps_it() {
        let events = map_update(
            &update(serde_json::json!({
                "sessionUpdate": "agent_message_chunk",
                "content": { "type": "text", "text": "hi" },
                "messageId": "msg-9"
            })),
            &turn(),
        );
        match &events[0] {
            SessionEvent::MessageDelta(d) => assert_eq!(d.message_id.0, "msg-9"),
            other => panic!("expected a delta, got {other:?}"),
        }
    }

    #[test]
    fn the_users_own_message_is_not_replayed() {
        let events = map_update(
            &update(serde_json::json!({
                "sessionUpdate": "user_message_chunk",
                "content": { "type": "text", "text": "my prompt" }
            })),
            &turn(),
        );
        assert!(
            events.is_empty(),
            "the user's own prompt is dropped on purpose: the client already holds it, so \
             replaying it from the tail would double it in the record"
        );
    }

    #[test]
    fn a_non_text_block_yields_nothing_rather_than_a_placeholder() {
        let events = map_update(
            &update(serde_json::json!({
                "sessionUpdate": "agent_message_chunk",
                "content": { "type": "image", "data": "AAAA", "mimeType": "image/png" }
            })),
            &turn(),
        );
        assert!(events.is_empty());
    }

    #[test]
    fn a_tool_call_starts_and_only_ends_when_it_is_terminal() {
        let running = map_update(
            &update(serde_json::json!({
                "sessionUpdate": "tool_call",
                "toolCallId": "tc-1",
                "title": "Read src/main.rs",
                "status": "in_progress"
            })),
            &turn(),
        );
        assert_eq!(running.len(), 1);
        assert!(matches!(running[0], SessionEvent::ToolCallStart(_)));

        let finished = map_update(
            &update(serde_json::json!({
                "sessionUpdate": "tool_call",
                "toolCallId": "tc-2",
                "title": "Write file",
                "status": "completed"
            })),
            &turn(),
        );
        assert_eq!(finished.len(), 2);
        match &finished[1] {
            SessionEvent::ToolCallEnd(end) => {
                assert_eq!(end.status, ToolCallStatus::Completed);
                assert_eq!(end.tool_call_id.0, "tc-2");
            }
            other => panic!("expected an end, got {other:?}"),
        }
    }

    #[test]
    fn an_update_with_no_native_event_is_carried_not_dropped() {
        let events = map_update(
            &update(serde_json::json!({
                "sessionUpdate": "current_mode_update",
                "currentModeId": "plan"
            })),
            &turn(),
        );
        match events.as_slice() {
            [SessionEvent::Unrecognized(carrier)] => {
                assert_eq!(
                    carrier.type_tag, "acp_current_mode_update",
                    "a mode change the wire has no native event for is carried under its own \
                     tag, so the record is never silently empty"
                );
                assert_eq!(
                    carrier.raw.get("currentModeId").and_then(Value::as_str),
                    Some("plan"),
                    "the carrier keeps the original ACP payload"
                );
            }
            other => panic!("expected one unknown-event carrier, got {other:?}"),
        }
    }

    #[test]
    fn stop_reasons_do_not_call_a_refusal_an_answer() {
        use whelk_core::event::StopReason as Whelk;
        assert_eq!(map_stop_reason(acp::StopReason::EndTurn), Whelk::Natural);
        assert_eq!(map_stop_reason(acp::StopReason::MaxTokens), Whelk::Length);
        assert_eq!(
            map_stop_reason(acp::StopReason::Cancelled),
            Whelk::Cancelled
        );
        assert_eq!(map_stop_reason(acp::StopReason::Refusal), Whelk::Error);
        assert_eq!(
            map_stop_reason(acp::StopReason::MaxTurnRequests),
            Whelk::Error
        );
    }

    fn kinds(events: &[SessionEvent]) -> Vec<String> {
        events
            .iter()
            .map(|event| event.type_tag().to_string())
            .collect()
    }

    #[test]
    fn every_current_session_update_lands_somewhere() {
        let turn = turn();
        let cases: &[(serde_json::Value, &[&str])] = &[
            (
                serde_json::json!({
                    "sessionUpdate": "agent_message_chunk",
                    "content": { "type": "text", "text": "hi" }
                }),
                &["message_delta"],
            ),
            (
                serde_json::json!({
                    "sessionUpdate": "agent_thought_chunk",
                    "content": { "type": "text", "text": "hmm" }
                }),
                &["message_delta"],
            ),
            (
                serde_json::json!({
                    "sessionUpdate": "user_message_chunk",
                    "content": { "type": "text", "text": "prompt" }
                }),
                &[],
            ),
            (
                serde_json::json!({
                    "sessionUpdate": "tool_call",
                    "toolCallId": "tc-1",
                    "title": "Read file",
                    "status": "completed"
                }),
                &["tool_call_start", "tool_call_end"],
            ),
            (
                serde_json::json!({
                    "sessionUpdate": "tool_call_update",
                    "toolCallId": "tc-1",
                    "status": "failed"
                }),
                &["tool_call_end"],
            ),
            (
                serde_json::json!({ "sessionUpdate": "plan", "entries": [] }),
                &["acp_plan"],
            ),
            (
                serde_json::json!({
                    "sessionUpdate": "available_commands_update",
                    "availableCommands": []
                }),
                &["acp_available_commands_update"],
            ),
            (
                serde_json::json!({
                    "sessionUpdate": "current_mode_update",
                    "currentModeId": "plan"
                }),
                &["acp_current_mode_update"],
            ),
            (
                serde_json::json!({
                    "sessionUpdate": "config_option_update",
                    "configOptions": []
                }),
                &["acp_config_option_update"],
            ),
            (
                serde_json::json!({ "sessionUpdate": "session_info_update" }),
                &["acp_session_info_update"],
            ),
            (
                serde_json::json!({
                    "sessionUpdate": "usage_update",
                    "used": 10,
                    "size": 100
                }),
                &["acp_usage_update"],
            ),
        ];

        for (json, expected) in cases {
            let events = map_update(&update(json.clone()), &turn);
            assert_eq!(
                kinds(&events),
                *expected,
                "the only deliberately empty mapping is the user's own message chunk; every \
                 other ACP SessionUpdate must map to a native event or an unknown carrier, never \
                 a silent drop: {json}"
            );
        }
    }
}

#[cfg(test)]
mod kind_tests {
    use super::*;

    #[test]
    fn every_acp_kind_lands_on_one_of_the_wire_three() {
        assert_eq!(
            map_kind(acp::PermissionOptionKind::AllowAlways),
            PermissionOptionKind::AllowAlways
        );
        assert_eq!(
            map_kind(acp::PermissionOptionKind::AllowOnce),
            PermissionOptionKind::Allow
        );
        assert_eq!(
            map_kind(acp::PermissionOptionKind::RejectOnce),
            PermissionOptionKind::Deny
        );
        // The collapse the doc comment names: no deny-always on the wire.
        assert_eq!(
            map_kind(acp::PermissionOptionKind::RejectAlways),
            PermissionOptionKind::Deny
        );
    }
}
