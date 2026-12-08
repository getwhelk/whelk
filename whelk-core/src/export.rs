use crate::event::{Role, SessionEvent};
use crate::projection::{Segment, ToolCallView, TranscriptState};

#[derive(Debug, Clone, uniffi::Record)]
pub struct SpeakerLabels {
    pub user: String,
    pub assistant: String,
    pub system: String,
    pub tool_result: String,
}

pub fn markdown(state: &TranscriptState, title: &str, labels: &SpeakerLabels) -> String {
    let mut output = format!("# {title}\n");
    for message in &state.messages {
        let speaker = match message.role {
            Role::User => labels.user.as_str(),
            Role::Assistant => message.model.as_deref().unwrap_or(&labels.assistant),
            Role::System => labels.system.as_str(),
            Role::Tool | Role::Unknown => continue,
        };
        let body = render_segments(&message.segments, &labels.tool_result);
        if body.is_empty() {
            continue;
        }
        output.push_str(&format!("\n**{speaker}:**\n\n{body}\n"));
    }
    output
}

fn render_segments(segments: &[Segment], tool_result: &str) -> String {
    let mut parts: Vec<String> = Vec::new();
    let mut text = String::new();
    for segment in segments {
        match segment {
            Segment::Text(chunk) => text.push_str(chunk),
            Segment::Reasoning(_) => {}
            Segment::ToolCall(view) => {
                flush_text(&mut parts, &mut text);
                parts.push(render_tool_call(view, tool_result));
            }
        }
    }
    flush_text(&mut parts, &mut text);
    parts.join("\n\n")
}

fn flush_text(parts: &mut Vec<String>, text: &mut String) {
    let trimmed = text.trim();
    if !trimmed.is_empty() {
        parts.push(trimmed.to_string());
    }
    text.clear();
}

fn render_tool_call(view: &ToolCallView, tool_result: &str) -> String {
    let mut out = format!("**{}**", view.name);
    let arguments = view.arguments.trim();
    if !arguments.is_empty() {
        out.push_str(&format!("\n\n{}", fenced_block(arguments)));
    }
    if let Some(result) = view.result.as_deref().map(str::trim) {
        if !result.is_empty() {
            out.push_str(&format!(
                "\n\n**{tool_result}**\n\n{}",
                fenced_block(result)
            ));
        }
    }
    out
}

fn fenced_block(content: &str) -> String {
    let fence = "`".repeat(longest_backtick_run(content).max(2) + 1);
    format!("{fence}\n{content}\n{fence}")
}

fn longest_backtick_run(content: &str) -> usize {
    let mut longest = 0;
    let mut current = 0;
    for character in content.chars() {
        if character == '`' {
            current += 1;
            longest = longest.max(current);
        } else {
            current = 0;
        }
    }
    longest
}

#[uniffi::export]
pub fn export_markdown(event_json: Vec<String>, title: String, labels: SpeakerLabels) -> String {
    let mut events: Vec<SessionEvent> = Vec::with_capacity(event_json.len());
    for line in &event_json {
        match serde_json::from_str(line) {
            Ok(event) => events.push(event),
            Err(_) => return String::new(),
        }
    }
    markdown(&crate::projection::reduce(&events), &title, &labels)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::{Channel, MessageDelta, MessageEnd, MessageId, MessageStart, StopReason};

    fn labels() -> SpeakerLabels {
        SpeakerLabels {
            user: "You".into(),
            assistant: "Assistant".into(),
            system: "System".into(),
            tool_result: "Result".into(),
        }
    }

    fn message(id: &str, role: Role, model: Option<&str>, text: &str) -> Vec<SessionEvent> {
        vec![
            SessionEvent::MessageStart(MessageStart {
                message_id: MessageId(id.into()),
                role,
                model: model.map(str::to_string),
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

    fn export(events: Vec<SessionEvent>, title: &str) -> String {
        let json: Vec<String> = events
            .iter()
            .map(|e| serde_json::to_string(e).unwrap())
            .collect();
        export_markdown(json, title.into(), labels())
    }

    #[test]
    fn a_turn_exports_with_its_speakers() {
        let mut events = message("u1", Role::User, None, "hello");
        events.extend(message(
            "a1",
            Role::Assistant,
            Some("qwen3-30b"),
            "hi there",
        ));

        assert_eq!(
            export(events, "A chat"),
            "# A chat\n\n**You:**\n\nhello\n\n**qwen3-30b:**\n\nhi there\n"
        );
    }

    #[test]
    fn an_assistant_without_a_model_falls_back_to_the_label() {
        let events = message("a1", Role::Assistant, None, "hi");
        assert!(export(events, "T").contains("**Assistant:**"));
    }

    #[test]
    fn reasoning_is_not_exported() {
        let mut events = message("a1", Role::Assistant, Some("m"), "the answer");
        events.insert(
            1,
            SessionEvent::MessageDelta(MessageDelta {
                message_id: MessageId("a1".into()),
                channel: Channel::Reasoning,
                text: "let me think about this privately".into(),
                output_tokens: None,
            }),
        );
        let out = export(events, "T");
        assert!(out.contains("the answer"));
        assert!(
            !out.contains("privately"),
            "reasoning leaked into the export"
        );
    }

    #[test]
    fn a_tool_message_is_skipped_entirely() {
        let mut events = message("u1", Role::User, None, "run it");
        events.extend(message("t1", Role::Tool, None, "exit 0"));
        let out = export(events, "T");
        assert!(!out.contains("exit 0"));
        assert_eq!(out.matches("**").count(), 2, "one speaker block only");
    }

    #[test]
    fn a_tool_call_exports_its_name_arguments_and_result() {
        use crate::event::{
            ToolCallEnd, ToolCallId, ToolCallStart, ToolCallStatus, ToolCallUpdate,
        };
        let events = vec![
            SessionEvent::MessageStart(MessageStart {
                message_id: MessageId("a1".into()),
                role: Role::Assistant,
                model: Some("m".into()),
                server: None,
                supersedes: None,
                access: None,
            }),
            SessionEvent::ToolCallStart(ToolCallStart {
                tool_call_id: ToolCallId("c1".into()),
                message_id: MessageId("a1".into()),
                name: "bash".into(),
                source: None,
                access: None,
            }),
            SessionEvent::ToolCallUpdate(ToolCallUpdate {
                tool_call_id: ToolCallId("c1".into()),
                arguments_fragment: "{\"command\":\"ls\"}".into(),
            }),
            SessionEvent::ToolCallEnd(ToolCallEnd {
                tool_call_id: ToolCallId("c1".into()),
                status: ToolCallStatus::Completed,
                result: Some("file.txt".into()),
                parts: None,
                model_view: None,
            }),
            SessionEvent::MessageEnd(MessageEnd {
                message_id: MessageId("a1".into()),
                stop_reason: StopReason::Natural,
                usage: None,
            }),
        ];
        let out = export(events, "T");
        assert!(out.contains("bash"), "the tool name is exported: {out}");
        assert!(
            out.contains("{\"command\":\"ls\"}"),
            "the arguments are exported: {out}"
        );
        assert!(out.contains("file.txt"), "the result is exported: {out}");
    }

    fn assistant_with_deltas(id: &str, deltas: &[(Channel, &str)]) -> Vec<SessionEvent> {
        let mut events = vec![SessionEvent::MessageStart(MessageStart {
            message_id: MessageId(id.into()),
            role: Role::Assistant,
            model: Some("m".into()),
            server: None,
            supersedes: None,
            access: None,
        })];
        for (channel, text) in deltas {
            events.push(SessionEvent::MessageDelta(MessageDelta {
                message_id: MessageId(id.into()),
                channel: *channel,
                text: (*text).into(),
                output_tokens: None,
            }));
        }
        events.push(SessionEvent::MessageEnd(MessageEnd {
            message_id: MessageId(id.into()),
            stop_reason: StopReason::Natural,
            usage: None,
        }));
        events
    }

    #[test]
    fn reasoning_between_two_text_runs_does_not_split_the_sentence() {
        let events = assistant_with_deltas(
            "a1",
            &[
                (Channel::Text, "The whelk is a sea snail "),
                (Channel::Reasoning, "name the species"),
                (Channel::Text, "that grows its shell."),
            ],
        );
        let out = export(events, "T");
        assert!(
            out.contains("The whelk is a sea snail that grows its shell."),
            "the join space is kept and the runs stay one paragraph: {out}"
        );
        assert!(!out.contains("name the species"), "reasoning leaked: {out}");
    }

    #[test]
    fn a_fence_in_a_tool_result_does_not_break_the_document() {
        use crate::event::{ToolCallEnd, ToolCallId, ToolCallStart, ToolCallStatus};
        let mut events = assistant_with_deltas("a1", &[]);
        events.insert(
            1,
            SessionEvent::ToolCallStart(ToolCallStart {
                tool_call_id: ToolCallId("c1".into()),
                message_id: MessageId("a1".into()),
                name: "read".into(),
                source: None,
                access: None,
            }),
        );
        events.insert(
            2,
            SessionEvent::ToolCallEnd(ToolCallEnd {
                tool_call_id: ToolCallId("c1".into()),
                status: ToolCallStatus::Completed,
                result: Some("# Title\n\n```rust\nfn main() {}\n```\n".into()),
                parts: None,
                model_view: None,
            }),
        );
        events.push(SessionEvent::MessageStart(MessageStart {
            message_id: MessageId("a2".into()),
            role: Role::Assistant,
            model: Some("m".into()),
            server: None,
            supersedes: None,
            access: None,
        }));
        events.push(SessionEvent::MessageDelta(MessageDelta {
            message_id: MessageId("a2".into()),
            channel: Channel::Text,
            text: "done".into(),
            output_tokens: None,
        }));
        events.push(SessionEvent::MessageEnd(MessageEnd {
            message_id: MessageId("a2".into()),
            stop_reason: StopReason::Natural,
            usage: None,
        }));

        let out = export(events, "T");
        assert!(
            out.contains("````\n# Title"),
            "the block opens with a fence longer than the content's own: {out}"
        );
        assert!(
            out.contains("fn main() {}"),
            "the inner fence is preserved as text: {out}"
        );
        assert!(
            out.contains("\n**m:**\n\ndone\n"),
            "the following speaker block is not swallowed by the fence: {out}"
        );
    }

    #[test]
    fn the_tool_result_label_comes_from_the_client() {
        use crate::event::{ToolCallEnd, ToolCallId, ToolCallStart, ToolCallStatus};
        let mut events = assistant_with_deltas("a1", &[]);
        events.insert(
            1,
            SessionEvent::ToolCallStart(ToolCallStart {
                tool_call_id: ToolCallId("c1".into()),
                message_id: MessageId("a1".into()),
                name: "bash".into(),
                source: None,
                access: None,
            }),
        );
        events.insert(
            2,
            SessionEvent::ToolCallEnd(ToolCallEnd {
                tool_call_id: ToolCallId("c1".into()),
                status: ToolCallStatus::Completed,
                result: Some("ok".into()),
                parts: None,
                model_view: None,
            }),
        );
        let json: Vec<String> = events
            .iter()
            .map(|e| serde_json::to_string(e).unwrap())
            .collect();
        let french = SpeakerLabels {
            user: "Vous".into(),
            assistant: "Assistant".into(),
            system: "Système".into(),
            tool_result: "Résultat".into(),
        };
        let out = export_markdown(json, "T".into(), french);
        assert!(
            out.contains("**Résultat**"),
            "the core holds no copy: {out}"
        );
        assert!(
            !out.contains("Result"),
            "the English word is gone from the core: {out}"
        );
    }

    #[test]
    fn an_unreadable_log_exports_nothing() {
        assert_eq!(
            export_markdown(vec!["{not json".into()], "T".into(), labels()),
            ""
        );
    }

    #[test]
    fn an_empty_log_still_has_its_title() {
        assert_eq!(
            export_markdown(vec![], "Untitled".into(), labels()),
            "# Untitled\n"
        );
    }
}

#[uniffi::export]
pub fn safe_file_name(title: String) -> String {
    let cleaned: String = title
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == ' ' || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    let trimmed = cleaned.trim().trim_matches('-').trim();
    if trimmed.is_empty() {
        return "conversation".to_string();
    }
    let mut capped = trimmed.to_string();
    if capped.len() > MAX_FILE_NAME_BYTES {
        let mut cut = MAX_FILE_NAME_BYTES;
        while cut > 0 && !capped.is_char_boundary(cut) {
            cut -= 1;
        }
        capped.truncate(cut);
    }
    let capped = capped.trim().trim_matches('-').trim().to_string();
    if capped.is_empty() {
        "conversation".to_string()
    } else {
        capped
    }
}

pub const MAX_FILE_NAME_BYTES: usize = 64;

#[cfg(test)]
mod file_name_tests {
    use super::safe_file_name;

    #[test]
    fn a_separator_never_reaches_the_file_system() {
        assert_eq!(safe_file_name("docs/plan".into()), "docs-plan");
        assert_eq!(safe_file_name("a\\b".into()), "a-b");
    }

    #[test]
    fn a_leading_dot_does_not_hide_the_file() {
        assert!(!safe_file_name(".secret".into()).starts_with('.'));
        assert_eq!(safe_file_name(".secret".into()), "secret");
    }

    #[test]
    fn a_title_with_nothing_usable_still_has_a_name() {
        assert_eq!(safe_file_name("///".into()), "conversation");
        assert_eq!(safe_file_name("   ".into()), "conversation");
        assert_eq!(safe_file_name(String::new()), "conversation");
    }

    #[test]
    fn a_long_title_is_cut_and_still_ends_on_a_whole_character() {
        let long = "a".repeat(200);
        assert_eq!(safe_file_name(long).len(), 64);

        let japanese = "会話".repeat(100);
        let cut = safe_file_name(japanese);
        assert_eq!(cut.len(), 63, "{cut}");
        assert_eq!(cut.chars().count(), 21);
        assert!(cut.chars().all(|c| c == '会' || c == '話'), "{cut}");
    }

    #[test]
    fn a_cut_does_not_leave_a_trailing_separator() {
        let title = format!("{}-tail", "b".repeat(63));
        let name = safe_file_name(title);
        assert!(!name.ends_with('-'), "{name}");
    }

    #[test]
    fn an_ordinary_title_is_still_readable() {
        assert_eq!(
            safe_file_name("Release notes - August".into()),
            "Release notes - August"
        );
        assert_eq!(safe_file_name("whelk_core".into()), "whelk_core");
    }
}
