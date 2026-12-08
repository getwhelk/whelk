use whelk_core::event::Role;
use whelk_core::projection::TimedEvent;

use crate::store::{Store, StoreError};

pub const MAX_CONVERSATIONS: usize = whelk_core::search::MAX_CONVERSATIONS as usize;

pub use whelk_core::search::MIN_QUERY_CHARS;

pub struct Results {
    pub hits: Vec<Hit>,
    pub truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    pub conversation_id: String,
    pub conversation_title: String,
    pub when_ms: Option<i64>,
    pub role: Role,
    pub snippet: String,
}

pub fn search(store: &Store, query: &str) -> Result<Results, StoreError> {
    if !whelk_core::search::query_is_long_enough(query) {
        return Ok(Results {
            hits: Vec::new(),
            truncated: false,
        });
    }

    let all = store.conversations()?;
    let truncated = all.len() > MAX_CONVERSATIONS;
    let mut hits = Vec::new();
    for conversation in all.into_iter().take(MAX_CONVERSATIONS) {
        let events = store.events(&conversation.id)?;
        let timed: Vec<TimedEvent> = events
            .into_iter()
            .map(|event| TimedEvent {
                timestamp_ms: Some(event.timestamp),
                event_json: event.payload,
            })
            .collect();
        let Some(folded) = fold(timed) else {
            continue;
        };
        for hit in whelk_core::search::search_transcript(folded, query.to_string()) {
            let Some(role) = Role::from_wire(&hit.role) else {
                continue;
            };
            hits.push(Hit {
                conversation_id: conversation.id.clone(),
                conversation_title: conversation.title.clone(),
                when_ms: hit.when_ms,
                role,
                snippet: hit.snippet,
            });
        }
    }
    Ok(Results { hits, truncated })
}

fn fold(events: Vec<TimedEvent>) -> Option<String> {
    let had_events = !events.is_empty();
    let folded = whelk_core::projection::fold_event_log(events);
    if folded.is_empty() && had_events {
        return None;
    }
    Some(folded)
}

#[cfg(test)]
mod tests {
    use super::*;
    use whelk_core::event::{
        Channel, MessageDelta, MessageEnd, MessageId, MessageStart, SessionEvent, StopReason,
    };

    fn store(name: &str) -> crate::store::Store {
        use std::sync::atomic::{AtomicU32, Ordering};
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
        let directory = std::env::temp_dir().join(format!("whelk-search-{}", std::process::id()));
        std::fs::create_dir_all(&directory).expect("temp dir");
        let path = directory.join(format!("{name}-{unique}.sqlite"));
        let _ = std::fs::remove_file(&path);
        crate::store::Store::open(&path, "test-key").expect("opens")
    }

    fn conversation(id: &str, title: &str) -> crate::store::Conversation {
        crate::store::Conversation {
            id: id.to_string(),
            title: title.to_string(),
            created_at: 1,
            updated_at: 1,
            pinned: false,
            server_id: None,
            model_id: None,
            system_prompt: None,
            reasoning_effort: None,
            preset_connector_ids: Vec::new(),
        }
    }

    fn say(store: &mut crate::store::Store, conversation_id: &str, role: Role, text: &str) {
        say_in_chunks(store, conversation_id, role, &[text]);
    }

    fn say_in_chunks(
        store: &mut crate::store::Store,
        conversation_id: &str,
        role: Role,
        chunks: &[&str],
    ) {
        use std::sync::atomic::{AtomicU32, Ordering};
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let id = MessageId::from(format!("m{}", NEXT.fetch_add(1, Ordering::Relaxed)));
        let events = vec![SessionEvent::MessageStart(MessageStart {
            message_id: id.clone(),
            role,
            model: None,
            server: None,
            supersedes: None,
            access: None,
        })];
        let mut events = events;
        for chunk in chunks {
            events.push(SessionEvent::MessageDelta(MessageDelta {
                message_id: id.clone(),
                channel: Channel::Text,
                text: (*chunk).to_string(),
                output_tokens: None,
            }));
        }
        events.push(SessionEvent::MessageEnd(MessageEnd {
            message_id: id,
            stop_reason: StopReason::Natural,
            usage: None,
        }));
        append(store, conversation_id, &events);
    }

    fn append(store: &mut crate::store::Store, conversation_id: &str, events: &[SessionEvent]) {
        let batch: Vec<(String, String)> = events
            .iter()
            .map(|event| {
                let payload = serde_json::to_string(event).expect("encodes");
                let value: serde_json::Value = serde_json::from_str(&payload).expect("reparses");
                let tag = value
                    .get("type")
                    .and_then(serde_json::Value::as_str)
                    .expect("a type tag")
                    .to_string();
                (tag, payload)
            })
            .collect();
        store
            .append_batch(conversation_id, 1, &batch)
            .expect("appends");
    }

    #[test]
    fn a_reply_is_found_by_what_it_says() {
        let mut store = store("finds");
        store
            .create_conversation(&conversation("c1", "Tides"))
            .expect("row");
        say(&mut store, "c1", Role::User, "when is high water");
        say_in_chunks(
            &mut store,
            "c1",
            Role::Assistant,
            &["The spr", "ing tid", "e arrives on Thursday."],
        );

        let found = search(&store, "spring tide").expect("searched");
        assert_eq!(found.hits.len(), 1, "{:?}", found.hits);
        assert_eq!(found.hits[0].conversation_id, "c1");
        assert_eq!(found.hits[0].conversation_title, "Tides");
        assert_eq!(found.hits[0].role, Role::Assistant);
        assert!(
            found.hits[0].snippet.contains("spring tide"),
            "{:?}",
            found.hits[0].snippet
        );
        assert!(!found.truncated);
    }

    #[test]
    fn a_phrase_split_across_deltas_is_still_found() {
        let mut store = store("chunks");
        store
            .create_conversation(&conversation("c1", "Tides"))
            .expect("row");
        say_in_chunks(
            &mut store,
            "c1",
            Role::Assistant,
            &["bar", "nacle cl", "uster"],
        );

        assert_eq!(search(&store, "barnacle").expect("searched").hits.len(), 1);
        assert_eq!(
            search(&store, "barnacle cluster")
                .expect("searched")
                .hits
                .len(),
            1
        );
        let events = store.events("c1").expect("events");
        assert!(
            !events.iter().any(|row| row.payload.contains("barnacle")),
            "no single payload may contain the word, or this case proves nothing"
        );
    }

    #[test]
    fn a_query_matches_whatever_case_it_was_typed_in() {
        let mut store = store("case");
        store
            .create_conversation(&conversation("c1", "Tides"))
            .expect("row");
        say(
            &mut store,
            "c1",
            Role::Assistant,
            "The Spring Tide arrives.",
        );
        assert_eq!(search(&store, "SPRING").expect("searched").hits.len(), 1);
        assert_eq!(search(&store, "spring").expect("searched").hits.len(), 1);
    }

    #[test]
    fn a_query_under_the_floor_searches_nothing() {
        let mut store = store("floor");
        store
            .create_conversation(&conversation("c1", "Tides"))
            .expect("row");
        say(&mut store, "c1", Role::Assistant, "aaaa");
        assert!(search(&store, "aa").expect("searched").hits.is_empty());
        assert!(!search(&store, "aaa").expect("searched").hits.is_empty());
    }

    #[test]
    fn an_empty_query_finds_nothing() {
        let mut store = store("empty");
        store
            .create_conversation(&conversation("c1", "Tides"))
            .expect("row");
        say(&mut store, "c1", Role::Assistant, "anything at all");
        assert!(search(&store, "").expect("searched").hits.is_empty());
        assert!(search(&store, "   ").expect("searched").hits.is_empty());
    }

    #[test]
    fn a_reasoning_channel_is_not_searched() {
        let mut store = store("reasoning");
        store
            .create_conversation(&conversation("c1", "Tides"))
            .expect("row");
        let id = MessageId::from("r1".to_string());
        append(
            &mut store,
            "c1",
            &[
                SessionEvent::MessageStart(MessageStart {
                    message_id: id.clone(),
                    role: Role::Assistant,
                    model: None,
                    server: None,
                    supersedes: None,
                    access: None,
                }),
                SessionEvent::MessageDelta(MessageDelta {
                    message_id: id.clone(),
                    channel: Channel::Reasoning,
                    text: "thinking about barnacles".to_string(),
                    output_tokens: None,
                }),
                SessionEvent::MessageEnd(MessageEnd {
                    message_id: id.clone(),
                    stop_reason: StopReason::Natural,
                    usage: None,
                }),
            ],
        );
        assert!(
            search(&store, "barnacles")
                .expect("searched")
                .hits
                .is_empty(),
            "reasoning is a separate channel and is not rendered as prose"
        );
    }

    #[test]
    fn a_log_the_fold_refuses_is_skipped_rather_than_guessed_at() {
        let mut store = store("refused");
        store
            .create_conversation(&conversation("c1", "Broken"))
            .expect("row");
        store
            .create_conversation(&conversation("c2", "Fine"))
            .expect("row");
        store
            .append_batch(
                "c1",
                1,
                &[(
                    "message_start".to_string(),
                    r#"{"type":"message_start"}"#.to_string(),
                )],
            )
            .expect("appends");
        say(&mut store, "c2", Role::Assistant, "the spring tide arrives");

        let found = search(&store, "spring tide").expect("searched");
        assert_eq!(found.hits.len(), 1, "{:?}", found.hits);
        assert_eq!(found.hits[0].conversation_id, "c2");
    }
}
