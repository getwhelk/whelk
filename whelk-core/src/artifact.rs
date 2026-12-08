use crate::event::{Channel, MessageId, Role, SessionEvent};
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, uniffi::Record)]
pub struct LoggedEvent {
    pub conversation_id: String,
    pub timestamp_ms: i64,
    pub event_json: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ArtifactEntry {
    pub conversation_id: String,
    pub message_id: String,
    pub index: u32,
    pub title: String,
    pub html: String,
    pub created_at_ms: i64,
}

pub fn is_artifact_language(language: Option<&str>) -> bool {
    matches!(language, Some(l) if l.trim().to_lowercase() == "html")
}

#[uniffi::export]
pub fn artifact_language(language: Option<String>) -> bool {
    is_artifact_language(language.as_deref())
}

#[uniffi::export]
pub fn fold_artifacts(events: Vec<LoggedEvent>, untitled: String) -> Vec<ArtifactEntry> {
    struct Turn {
        conversation_id: String,
        created_at_ms: i64,
        text: String,
        ended: bool,
    }

    let mut turns: Vec<(MessageId, Turn)> = Vec::new();
    let mut index: HashMap<MessageId, usize> = HashMap::new();
    let mut superseded: HashSet<MessageId> = HashSet::new();

    for row in &events {
        let Ok(event) = serde_json::from_str::<SessionEvent>(&row.event_json) else {
            continue;
        };
        match event {
            SessionEvent::MessageStart(start) => {
                if let Some(old) = start.supersedes {
                    superseded.insert(old);
                }
                if start.role != Role::Assistant {
                    continue;
                }
                if !index.contains_key(&start.message_id) {
                    index.insert(start.message_id.clone(), turns.len());
                    turns.push((
                        start.message_id,
                        Turn {
                            conversation_id: row.conversation_id.clone(),
                            created_at_ms: row.timestamp_ms,
                            text: String::new(),
                            ended: false,
                        },
                    ));
                }
            }
            SessionEvent::MessageDelta(delta) => {
                if delta.channel != Channel::Text {
                    continue;
                }
                if let Some(&i) = index.get(&delta.message_id) {
                    turns[i].1.text.push_str(&delta.text);
                }
            }
            SessionEvent::MessageEnd(end) => {
                if let Some(&i) = index.get(&end.message_id) {
                    turns[i].1.created_at_ms = row.timestamp_ms;
                    turns[i].1.ended = true;
                }
            }
            _ => {}
        }
    }

    let mut artifacts: Vec<ArtifactEntry> = Vec::new();
    for (message_id, turn) in &turns {
        if superseded.contains(message_id) {
            continue;
        }
        if !turn.ended {
            continue;
        }
        for (index, html) in html_blocks(&turn.text).into_iter().enumerate() {
            artifacts.push(ArtifactEntry {
                conversation_id: turn.conversation_id.clone(),
                message_id: message_id.0.clone(),
                index: index as u32,
                title: title_of(&html, &untitled),
                html,
                created_at_ms: turn.created_at_ms,
            });
        }
    }
    artifacts.sort_by_key(|a| std::cmp::Reverse(a.created_at_ms));
    artifacts
}

pub fn html_blocks(text: &str) -> Vec<String> {
    let mut blocks = Vec::new();
    let mut body: Vec<&str> = Vec::new();
    let mut open: Option<(usize, bool)> = None;

    for line in text.split('\n') {
        let trimmed = line.trim();
        if let Some((ticks, is_artifact)) = open {
            if !trimmed.is_empty() && trimmed.len() >= ticks && trimmed.chars().all(|c| c == '`') {
                if is_artifact {
                    blocks.push(body.join("\n"));
                }
                body.clear();
                open = None;
            } else if is_artifact {
                body.push(line);
            }
            continue;
        }
        if !trimmed.starts_with("```") {
            continue;
        }
        let ticks = trimmed.chars().take_while(|c| *c == '`').count();
        open = Some((ticks, is_artifact_language(Some(&trimmed[ticks..]))));
    }
    blocks
}

#[uniffi::export]
pub fn artifact_block_rules() -> String {
    r#"[{"trigger":{"url-filter":".*"},"action":{"type":"block"}}]"#.to_string()
}

pub fn title_of(html: &str, untitled: &str) -> String {
    for (open, close) in [("<title", "</title>"), ("<h1", "</h1>")] {
        if let Some(found) = first_match(html, open, close) {
            if !found.is_empty() {
                return found;
            }
        }
    }
    untitled.to_string()
}

fn first_match(html: &str, open: &str, close: &str) -> Option<String> {
    let lower = html.to_ascii_lowercase();
    let open_at = lower.find(open)?;
    let tag_end = html[open_at..].find('>')? + open_at;
    let after = tag_end + 1;
    let close_at = lower[after..].find(close)? + after;

    let mut stripped = String::new();
    let mut in_tag = false;
    for c in html[after..close_at].chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => stripped.push(c),
            _ => {}
        }
    }
    Some(stripped.trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::{MessageDelta, MessageEnd, MessageStart, StopReason};

    const UNTITLED: &str = "Untitled artifact";

    fn row(conversation: &str, at: i64, event: SessionEvent) -> LoggedEvent {
        LoggedEvent {
            conversation_id: conversation.into(),
            timestamp_ms: at,
            event_json: serde_json::to_string(&event).unwrap(),
        }
    }

    fn turn(conversation: &str, id: &str, at: i64, text: &str) -> Vec<LoggedEvent> {
        vec![
            row(
                conversation,
                at,
                SessionEvent::MessageStart(MessageStart {
                    message_id: MessageId(id.into()),
                    role: Role::Assistant,
                    model: None,
                    server: None,
                    supersedes: None,
                    access: None,
                }),
            ),
            row(
                conversation,
                at,
                SessionEvent::MessageDelta(MessageDelta {
                    message_id: MessageId(id.into()),
                    channel: Channel::Text,
                    text: text.into(),
                    output_tokens: None,
                }),
            ),
            row(
                conversation,
                at,
                SessionEvent::MessageEnd(MessageEnd {
                    message_id: MessageId(id.into()),
                    stop_reason: StopReason::Natural,
                    usage: None,
                }),
            ),
        ]
    }

    fn fenced(html: &str) -> String {
        format!("Here you go.\n\n```html\n{html}\n```\n")
    }

    #[test]
    fn a_finished_turn_with_an_html_fence_yields_an_artifact() {
        let events = turn(
            "c1",
            "a1",
            100,
            &fenced("<title>Tide Table</title><h1>Tides</h1>"),
        );
        let artifacts = fold_artifacts(events, UNTITLED.into());

        assert_eq!(artifacts.len(), 1);
        assert_eq!(artifacts[0].conversation_id, "c1");
        assert_eq!(artifacts[0].message_id, "a1");
        assert_eq!(artifacts[0].index, 0);
        assert_eq!(artifacts[0].title, "Tide Table");
        assert_eq!(artifacts[0].created_at_ms, 100);
        assert!(artifacts[0].html.contains("<h1>Tides</h1>"));
    }

    #[test]
    fn a_turn_that_has_not_ended_yields_nothing() {
        let events = vec![
            row(
                "c1",
                100,
                SessionEvent::MessageStart(MessageStart {
                    message_id: MessageId("a1".into()),
                    role: Role::Assistant,
                    model: None,
                    server: None,
                    supersedes: None,
                    access: None,
                }),
            ),
            row(
                "c1",
                100,
                SessionEvent::MessageDelta(MessageDelta {
                    message_id: MessageId("a1".into()),
                    channel: Channel::Text,
                    text: fenced("<h1>Half</h1>"),
                    output_tokens: None,
                }),
            ),
        ];
        assert!(fold_artifacts(events, UNTITLED.into()).is_empty());
    }

    #[test]
    fn a_fence_in_reasoning_is_not_an_artifact() {
        let mut events = turn("c1", "a1", 100, "no fence in the answer");
        events.insert(
            2,
            row(
                "c1",
                100,
                SessionEvent::MessageDelta(MessageDelta {
                    message_id: MessageId("a1".into()),
                    channel: Channel::Reasoning,
                    text: fenced("<h1>A draft</h1>"),
                    output_tokens: None,
                }),
            ),
        );
        assert!(fold_artifacts(events, UNTITLED.into()).is_empty());
    }

    #[test]
    fn a_superseded_turn_leaves_the_gallery() {
        let mut events = turn("c1", "a1", 100, &fenced("<h1>Old</h1>"));
        events.extend(turn("c1", "a2", 200, &fenced("<h1>New</h1>")));
        events[3] = row(
            "c1",
            200,
            SessionEvent::MessageStart(MessageStart {
                message_id: MessageId("a2".into()),
                role: Role::Assistant,
                model: None,
                server: None,
                supersedes: Some(MessageId("a1".into())),
                access: None,
            }),
        );

        let artifacts = fold_artifacts(events, UNTITLED.into());
        assert_eq!(artifacts.len(), 1);
        assert_eq!(artifacts[0].title, "New");
    }

    #[test]
    fn two_fences_in_one_turn_are_two_artifacts_with_distinct_indexes() {
        let text = format!("{}{}", fenced("<h1>First</h1>"), fenced("<h1>Second</h1>"));
        let artifacts = fold_artifacts(turn("c1", "a1", 100, &text), UNTITLED.into());

        assert_eq!(artifacts.len(), 2);
        assert_eq!(artifacts[0].index, 0);
        assert_eq!(artifacts[1].index, 1);
        assert_eq!(artifacts[0].title, "First");
        assert_eq!(artifacts[1].title, "Second");
    }

    #[test]
    fn artifacts_are_newest_first_across_conversations() {
        let mut events = turn("c1", "a1", 100, &fenced("<h1>Older</h1>"));
        events.extend(turn("c2", "a2", 200, &fenced("<h1>Newer</h1>")));

        let titles: Vec<String> = fold_artifacts(events, UNTITLED.into())
            .into_iter()
            .map(|a| a.title)
            .collect();
        assert_eq!(titles, ["Newer", "Older"]);
    }

    #[test]
    fn an_unclosed_fence_is_not_an_artifact() {
        let events = turn("c1", "a1", 100, "```html\n<h1>No end</h1>\n");
        assert!(fold_artifacts(events, UNTITLED.into()).is_empty());
    }

    #[test]
    fn a_fence_nested_in_a_wider_fence_is_left_in_its_context() {
        let text = "````markdown\n```html\n<h1>Quoted</h1>\n```\n````\n";
        assert!(fold_artifacts(turn("c1", "a1", 100, text), UNTITLED.into()).is_empty());
    }

    #[test]
    fn a_non_html_fence_is_not_an_artifact() {
        let events = turn("c1", "a1", 100, "```swift\nlet x = 1\n```\n");
        assert!(fold_artifacts(events, UNTITLED.into()).is_empty());
    }

    #[test]
    fn the_documents_own_title_wins_over_its_heading() {
        assert_eq!(title_of("<title>A</title><h1>B</h1>", UNTITLED), "A");
    }

    #[test]
    fn a_heading_names_a_document_with_no_title() {
        assert_eq!(
            title_of("<h1>Only a heading</h1>", UNTITLED),
            "Only a heading"
        );
    }

    #[test]
    fn markup_inside_a_heading_is_stripped() {
        assert_eq!(title_of("<h1><span>Report</span></h1>", UNTITLED), "Report");
    }

    #[test]
    fn a_document_with_neither_takes_the_caller_s_fallback() {
        assert_eq!(title_of("<p>nothing</p>", UNTITLED), UNTITLED);
    }

    #[test]
    fn an_empty_title_falls_through_to_the_heading() {
        assert_eq!(title_of("<title></title><h1>Real</h1>", UNTITLED), "Real");
    }

    #[test]
    fn tags_are_matched_case_insensitively_and_with_attributes() {
        assert_eq!(
            title_of("<H1 class=\"x\">Shouted</H1>", UNTITLED),
            "Shouted"
        );
    }

    #[test]
    fn a_heading_whose_case_folds_to_a_different_length_does_not_panic() {
        for heading in ["\u{1E9E}", "\u{212A}", "\u{212B}", "\u{0130}"] {
            let html = format!("<h1>{heading}</h1>");
            assert_eq!(
                title_of(&html, UNTITLED),
                heading,
                "wrong title for {heading:?}"
            );
        }
        assert_eq!(
            title_of("<p>\u{1E9E}</p><h1>Report</h1>", UNTITLED),
            "Report"
        );
    }

    #[test]
    fn a_document_with_non_ascii_before_the_tag_still_names_itself() {
        assert_eq!(
            title_of("<p>İstanbul</p><h1>Report</h1>", UNTITLED),
            "Report"
        );
        assert_eq!(title_of("<title>Café</title>", UNTITLED), "Café");
    }

    #[test]
    fn only_html_marks_an_artifact() {
        assert!(is_artifact_language(Some("html")));
        assert!(is_artifact_language(Some("  HTML  ")));
        assert!(!is_artifact_language(Some("swift")));
        assert!(!is_artifact_language(Some("")));
        assert!(!is_artifact_language(None));
    }

    #[test]
    fn one_unreadable_row_does_not_empty_the_gallery() {
        let mut events = turn("c1", "a1", 100, &fenced("<h1>Kept</h1>"));
        events.insert(
            1,
            LoggedEvent {
                conversation_id: "c1".into(),
                timestamp_ms: 100,
                event_json: "{not json".into(),
            },
        );

        let artifacts = fold_artifacts(events, UNTITLED.into());
        assert_eq!(artifacts.len(), 1);
        assert_eq!(artifacts[0].title, "Kept");
    }

    #[test]
    fn the_block_rule_closes_every_url() {
        let rules = artifact_block_rules();
        let parsed: serde_json::Value = serde_json::from_str(&rules).expect("valid JSON");

        let entries = parsed.as_array().expect("a rule list");
        assert_eq!(entries.len(), 1, "one rule, and it is the blocking one");
        assert_eq!(entries[0]["trigger"]["url-filter"], ".*");
        assert_eq!(entries[0]["action"]["type"], "block");
    }
}
