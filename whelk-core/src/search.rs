pub const MIN_QUERY_CHARS: usize = 3;

pub const SNIPPET_CHARS: usize = 160;

pub fn find_ignoring_case(text: &str, needle: &str) -> Option<(usize, usize)> {
    if needle.is_empty() {
        return None;
    }
    let wanted: Vec<char> = needle.chars().flat_map(char::to_lowercase).collect();
    let wanted_len = wanted.len();
    for (at, _) in text.char_indices() {
        let mut lowered = text[at..].chars().flat_map(char::to_lowercase);
        let mut wanted = wanted.iter().copied();
        let ok = loop {
            match wanted.next() {
                None => break true,
                Some(want) => {
                    if lowered.next() != Some(want) {
                        break false;
                    }
                }
            }
        };
        if ok {
            let mut consumed = 0usize;
            let mut produced = 0usize;
            for character in text[at..].chars() {
                if produced >= wanted_len {
                    break;
                }
                produced += character.to_lowercase().count();
                consumed += 1;
            }
            return Some((at, consumed));
        }
    }
    None
}

pub fn snippet(text: &str, byte_at: usize, matched_chars: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    let match_char = text[..byte_at].chars().count();
    let context = SNIPPET_CHARS.saturating_sub(matched_chars) / 2;
    let start = match_char.saturating_sub(context);
    let end = (match_char + matched_chars + context).min(chars.len());
    let mut out = String::new();
    if start > 0 {
        out.push('…');
    }
    out.extend(&chars[start..end]);
    if end < chars.len() {
        out.push('…');
    }
    out.replace('\n', " ").trim().to_string()
}

pub fn matching_snippet(text: &str, query: &str) -> Option<String> {
    if !query_is_long_enough(query) {
        return None;
    }
    let (at, matched) = find_ignoring_case(text, query.trim())?;
    Some(snippet(text, at, matched))
}

#[uniffi::export]
pub fn title_matches(title: String, query: String) -> bool {
    let needle = query.trim();
    if needle.is_empty() {
        return true;
    }
    find_ignoring_case(&title, &needle.to_lowercase()).is_some()
}

pub fn query_is_long_enough(query: &str) -> bool {
    query.trim().chars().count() >= MIN_QUERY_CHARS
}

pub const MAX_HITS_PER_CONVERSATION: u32 = 20;

pub const MAX_CONVERSATIONS: u32 = 200;

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TranscriptHit {
    pub role: String,
    pub when_ms: Option<i64>,
    pub snippet: String,
}

#[uniffi::export]
pub fn search_transcript(folded_json: String, query: String) -> Vec<TranscriptHit> {
    if !query_is_long_enough(&query) {
        return Vec::new();
    }
    let Ok(state) = serde_json::from_str::<crate::projection::TranscriptState>(&folded_json) else {
        return Vec::new();
    };
    let mut hits = Vec::new();
    for message in state.messages {
        if hits.len() as u32 == MAX_HITS_PER_CONVERSATION {
            break;
        }
        let Some(snippet) = matching_snippet(&prose(&message), &query) else {
            continue;
        };
        hits.push(TranscriptHit {
            role: message.role.wire().to_string(),
            when_ms: message.started_at_ms,
            snippet,
        });
    }
    hits
}

#[uniffi::export]
pub fn search_min_query_chars() -> u32 {
    MIN_QUERY_CHARS as u32
}

#[uniffi::export]
pub fn search_max_conversations() -> u32 {
    MAX_CONVERSATIONS
}

fn prose(message: &crate::projection::TranscriptMessage) -> String {
    message
        .segments
        .iter()
        .filter_map(|segment| match segment {
            crate::projection::Segment::Text(text) => Some(text.as_str()),
            crate::projection::Segment::Reasoning(_) | crate::projection::Segment::ToolCall(_) => {
                None
            }
        })
        .collect::<Vec<_>>()
        .join("")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_offset_from_folding_never_leaves_the_original() {
        for text in ["Kilo日needle here", "İstanbul needle", "needle İ K 日"] {
            let found = matching_snippet(text, "needle");
            assert!(found.is_some(), "{text}");
            assert!(found.unwrap().contains("needle"), "{text}");
        }
    }

    #[test]
    fn the_query_and_the_text_are_both_folded() {
        assert!(matching_snippet("A Whelk Is A Sea Snail", "whelk").is_some());
        assert!(matching_snippet("a whelk is a sea snail", "WHELK").is_some());
        assert!(matching_snippet("a whelk is a sea snail", "WhElK").is_some());
    }

    #[test]
    fn a_short_query_matches_nothing_and_says_so() {
        assert!(!query_is_long_enough("ab"));
        assert!(!query_is_long_enough("  a  "));
        assert!(query_is_long_enough("abc"));
        assert_eq!(matching_snippet("abcdef", "ab"), None);
    }

    #[test]
    fn the_snippet_is_centered_on_what_matched() {
        let text = format!("{}needle{}", "x".repeat(400), "y".repeat(400));
        let found = matching_snippet(&text, "needle").expect("a hit");
        assert!(found.contains("needle"), "{found}");
        assert!(found.starts_with('…') && found.ends_with('…'), "{found}");
        assert!(found.chars().count() < 200, "{}", found.chars().count());
    }

    #[test]
    fn a_case_folding_that_changes_length_does_not_panic() {
        let text = "\u{212A}\u{65E5}needle";
        let (at, matched) = find_ignoring_case(text, "needle").expect("found");
        assert_eq!(&text[at..], "needle");
        assert_eq!(matched, 6);
        assert!(snippet(text, at, matched).contains("needle"));

        let longer = "\u{130}xneedle";
        let (at, _) = find_ignoring_case(longer, "needle").expect("found");
        assert_eq!(&longer[at..], "needle");
    }

    #[test]
    fn a_match_ignores_case() {
        assert!(find_ignoring_case("The Kestrel", "kestrel").is_some());
        assert!(find_ignoring_case("the kestrel", "KESTREL").is_some());
        assert!(find_ignoring_case("the heron", "kestrel").is_none());
        assert!(find_ignoring_case("anything", "").is_none());
    }

    #[test]
    fn a_snippet_is_cut_around_the_match() {
        let text = format!("{}needle{}", "a".repeat(400), "b".repeat(400));
        let at = text.find("needle").unwrap();
        let cut = snippet(&text, at, 6);
        assert!(cut.contains("needle"), "{cut}");
        assert!(cut.starts_with('…') && cut.ends_with('…'), "{cut}");
        assert!(cut.chars().count() <= SNIPPET_CHARS + 2, "{}", cut.len());
    }

    #[test]
    fn the_snippet_window_is_the_size_the_linux_client_shipped() {
        assert_eq!(SNIPPET_CHARS, 160);
        let text = format!("{}needle{}", "a".repeat(400), "b".repeat(400));
        let at = text.find("needle").unwrap();
        assert_eq!(snippet(&text, at, 6).chars().count(), 162);
    }

    #[test]
    fn a_query_that_grows_when_folded_is_still_too_short() {
        let query = "\u{130}\u{130}";
        assert_eq!(query.chars().count(), 2);
        assert_eq!(query.to_lowercase().chars().count(), 4);
        assert!(!query_is_long_enough(query));
        assert_eq!(matching_snippet("a \u{130}\u{130} b", query), None);
    }

    #[test]
    fn a_short_message_is_not_elided() {
        let cut = snippet("the needle is here", 4, 6);
        assert_eq!(cut, "the needle is here");
    }

    #[test]
    fn a_multi_byte_message_is_cut_by_characters() {
        let text = "café ☕ needle 日本語のテキスト";
        let at = text.find("needle").unwrap();
        let cut = snippet(text, at, 6);
        assert!(cut.contains("needle"), "{cut}");
        assert!(cut.contains('☕'), "{cut}");
    }

    #[test]
    fn a_snippet_is_one_line() {
        let cut = snippet("first\nneedle\nthird", 6, 6);
        assert!(!cut.contains('\n'), "{cut}");
        assert!(cut.contains("needle"), "{cut}");
    }

    #[test]
    fn a_title_matches_on_any_query_length() {
        assert!(title_matches("A whelk".to_string(), "w".to_string()));
        assert!(title_matches("A whelk".to_string(), "WH".to_string()));
        assert!(!title_matches("A whelk".to_string(), "z".to_string()));
    }

    #[test]
    fn an_empty_query_matches_every_title() {
        assert!(title_matches("anything".to_string(), String::new()));
        assert!(title_matches("anything".to_string(), "   ".to_string()));
    }

    #[test]
    fn a_title_folds_case_the_one_way() {
        assert!(title_matches(
            "Kelvin \u{212A}".to_string(),
            "k".to_string()
        ));
        assert!(title_matches(
            "Ångström notes".to_string(),
            "ångström".to_string()
        ));
        assert!(title_matches(
            "ångström notes".to_string(),
            "ÅNGSTRÖM".to_string()
        ));
        assert!(!title_matches(
            "İstanbul".to_string(),
            "istanbul".to_string()
        ));
        assert!(title_matches(
            "İstanbul".to_string(),
            "İSTANBUL".to_string()
        ));
    }

    #[test]
    fn a_word_that_is_not_there_is_not_found() {
        assert_eq!(matching_snippet("a whelk is a sea snail", "octopus"), None);
    }
}

#[cfg(test)]
mod transcript_search_tests {
    use super::*;
    use crate::event::{
        Channel, MessageDelta, MessageEnd, MessageId, MessageStart, Role, SessionEvent, StopReason,
    };
    use crate::projection::{fold_event_log, TimedEvent};

    fn folded(turns: &[(Role, &str)]) -> String {
        let mut events = Vec::new();
        for (index, (role, text)) in turns.iter().enumerate() {
            let id = MessageId(format!("m{index}"));
            events.push(SessionEvent::MessageStart(MessageStart {
                message_id: id.clone(),
                role: *role,
                model: None,
                server: None,
                supersedes: None,
                access: None,
            }));
            events.push(SessionEvent::MessageDelta(MessageDelta {
                message_id: id.clone(),
                channel: Channel::Text,
                text: text.to_string(),
                output_tokens: None,
            }));
            events.push(SessionEvent::MessageEnd(MessageEnd {
                message_id: id,
                stop_reason: StopReason::Natural,
                usage: None,
            }));
        }
        fold_event_log(
            events
                .into_iter()
                .enumerate()
                .map(|(index, event)| TimedEvent {
                    timestamp_ms: Some(1_700_000_000_000 + index as i64),
                    event_json: serde_json::to_string(&event).expect("an event encodes"),
                })
                .collect(),
        )
    }

    #[test]
    fn a_message_the_query_is_in_comes_back_with_its_role_and_a_snippet() {
        let hits = search_transcript(
            folded(&[(Role::Assistant, "the whelk is a sea snail")]),
            "snail".to_string(),
        );
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].role, "assistant");
        assert!(hits[0].snippet.contains("snail"));
        assert!(hits[0].when_ms.is_some());
    }

    #[test]
    fn what_the_person_typed_is_searched_as_well_as_what_the_model_said() {
        let transcript = folded(&[
            (Role::User, "where does a whelk live"),
            (Role::Assistant, "a whelk lives on the sea floor"),
        ]);
        let hits = search_transcript(transcript, "whelk".to_string());
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].role, "user");
        assert_eq!(hits[1].role, "assistant");
    }

    #[test]
    fn case_folds_the_one_way_rather_than_the_platforms_way() {
        assert!(
            search_transcript(folded(&[(Role::User, "İstanbul")]), "istanbul".to_string())
                .is_empty()
        );
        assert_eq!(
            search_transcript(folded(&[(Role::User, "ISTANBUL")]), "istanbul".to_string()).len(),
            1
        );
    }

    #[test]
    fn a_query_under_the_floor_matches_nothing_even_when_it_is_there() {
        assert!(
            search_transcript(folded(&[(Role::User, "in the sea")]), "in".to_string()).is_empty()
        );
    }

    #[test]
    fn a_transcript_that_cannot_be_read_answers_with_nothing() {
        assert!(search_transcript("{not json".to_string(), "whelk".to_string()).is_empty());
    }

    #[test]
    fn one_conversation_cannot_contribute_more_than_the_cap() {
        let turns: Vec<(Role, &str)> = (0..MAX_HITS_PER_CONVERSATION + 5)
            .map(|_| (Role::User, "whelk"))
            .collect();
        assert_eq!(
            search_transcript(folded(&turns), "whelk".to_string()).len() as u32,
            MAX_HITS_PER_CONVERSATION
        );
    }

    #[test]
    fn the_exported_floor_is_the_one_the_matcher_enforces() {
        assert_eq!(search_min_query_chars() as usize, MIN_QUERY_CHARS);
        assert_eq!(search_max_conversations(), MAX_CONVERSATIONS);
    }
}
