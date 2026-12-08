use whelk_core::event::{
    Channel, MessageDelta, MessageEnd, MessageId, MessageStart, Role, SessionEvent, StopReason,
};
use whelk_core::stream_decoder::ChatStreamDecoder;
pub use whelk_server_client::chat::{
    queued_sentence, reconnecting_sentence, send, TurnAnswer, Update,
};

#[derive(Debug)]
pub struct Problem(pub String);

impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<String> for Problem {
    fn from(sentence: String) -> Self {
        Self(sentence)
    }
}

pub struct Record {
    pub store: whelk_record::store::Store,
}

impl Record {
    pub fn open() -> Result<Self, Problem> {
        let path = whelk_record::record_path();
        if let Some(directory) = path.parent() {
            std::fs::create_dir_all(directory).map_err(|error| {
                Problem(format!(
                    "this device's record directory could not be made at {}: {error}",
                    directory.display()
                ))
            })?;
        }
        let key = whelk_record::key::database_key().map_err(|error| {
            Problem(format!(
                "the keyring did not answer, so this device's record cannot be opened. ({error})"
            ))
        })?;
        let mut store =
            whelk_record::store::Store::open(&path, &key).map_err(|error| match error {
                whelk_record::store::StoreError::KeyRejected => Problem(error.to_string()),
                other => Problem(format!("this device's record could not be opened: {other}")),
            })?;
        store.adopt_device_key(whelk_record::key::device_key_bytes().ok());
        let _ = whelk_record::key::forget_legacy_license();
        let _ = store.migrate_setting(
            crate::seat::LEGACY_ORG_LICENSE_KEY,
            crate::seat::ORG_LICENSE_KEY,
        );
        Ok(Self { store })
    }

    pub fn conversations(&self) -> Result<Vec<whelk_record::store::Conversation>, Problem> {
        self.store
            .conversations()
            .map_err(|error| Problem(format!("the chat list could not be read: {error}")))
    }

    pub fn chat_server(&self) -> Result<whelk_record::store::Server, Problem> {
        let servers = self
            .store
            .servers()
            .map_err(|error| Problem(format!("the roster could not be read: {error}")))?;
        let rows = servers
            .iter()
            .filter(|server| self.chat_credential_ok(server))
            .map(|server| whelk_core::RosterRow {
                id: server.id.clone(),
                kind: server.kind.clone(),
            })
            .collect();
        whelk_core::automatic_server(rows)
            .and_then(|id| servers.into_iter().find(|server| server.id == id))
            .ok_or_else(|| {
                Problem("no server on this device's roster. Press Ctrl+N to add one.".to_string())
            })
    }

    // Keep a chat server for selection only when this device can use it: an
    // on-device model, or a server that holds a credential (a stored key, or a
    // seat lease for a hub). A tokenless hub left by a failed seat pairing is
    // dropped, so it is never selected. A non-chat server passes through.
    fn chat_credential_ok(&self, server: &whelk_record::store::Server) -> bool {
        if !whelk_core::server_kind::is_chat_backend(&server.kind) {
            return true;
        }
        if server.kind == whelk_record::store::KIND_ON_DEVICE {
            return true;
        }
        if server.kind == whelk_record::store::KIND_WHELK_HUB {
            return server.has_api_key
                || crate::arm::seat_aware(&self.store, &server.id, None).is_some();
        }
        true
    }

    pub fn server(&self, id: &str) -> Option<whelk_record::store::Server> {
        self.store
            .servers()
            .ok()?
            .into_iter()
            .find(|server| server.id == id)
    }

    pub fn transcript(
        &self,
        conversation: &str,
    ) -> Result<whelk_core::projection::TranscriptState, Problem> {
        let events = self
            .store
            .events(conversation)
            .map_err(|error| Problem(format!("this chat could not be read: {error}")))?;
        fold(&events)
    }
}

pub fn fold(
    events: &[whelk_record::store::StoredEvent],
) -> Result<whelk_core::projection::TranscriptState, Problem> {
    let timed: Vec<whelk_core::projection::TimedEvent> = events
        .iter()
        .map(|row| whelk_core::projection::TimedEvent {
            timestamp_ms: Some(row.timestamp),
            event_json: row.payload.clone(),
        })
        .collect();
    whelk_core::projection::fold_state(timed).ok_or_else(unreadable_log)
}

pub fn unreadable_log() -> Problem {
    Problem(
        "this chat could not be read. It may have been written by a newer version \
         of Whelk."
            .to_string(),
    )
}

pub fn parse_rows(
    rows: &[whelk_record::store::StoredEvent],
) -> Option<Vec<(i64, whelk_core::event::SessionEvent)>> {
    rows.iter()
        .map(|row| {
            serde_json::from_str(&row.payload)
                .ok()
                .map(|event| (row.timestamp, event))
        })
        .collect()
}

pub fn cancelled_tail(arrived: &[whelk_record::store::StoredEvent]) -> Vec<String> {
    let started = arrived.iter().find_map(|row| {
        let value: serde_json::Value = serde_json::from_str(&row.payload).ok()?;
        if value.get("type")?.as_str()? != "message_start" {
            return None;
        }
        value.get("message_id")?.as_str().map(str::to_string)
    });
    let Some(message_id) = started else {
        return Vec::new();
    };
    let decoder = ChatStreamDecoder::new(message_id, String::new());
    decoder.finish("cancelled".to_string())
}

pub fn user_turn_with_mentions(
    text: &str,
    mut snapshots: Vec<whelk_core::event::ContextSnapshot>,
) -> Vec<SessionEvent> {
    let id = MessageId::from(format!("u{}", short_id()));
    for snapshot in &mut snapshots {
        snapshot.message_id = id.clone();
    }
    vec![
        SessionEvent::MessageStart(MessageStart {
            message_id: id.clone(),
            role: Role::User,
            model: None,
            server: None,
            supersedes: None,
            access: None,
        }),
        SessionEvent::MessageDelta(MessageDelta {
            message_id: id.clone(),
            channel: Channel::Text,
            text: text.to_string(),
            output_tokens: None,
        }),
        SessionEvent::MessageEnd(MessageEnd {
            message_id: id,
            stop_reason: StopReason::Natural,
            usage: None,
        }),
    ]
    .into_iter()
    .chain(snapshots.into_iter().map(SessionEvent::ContextSnapshot))
    .collect()
}

pub fn no_model_known_turn(
    text: &str,
    snapshots: Vec<whelk_core::event::ContextSnapshot>,
    server_name: &str,
) -> Vec<SessionEvent> {
    let mut events = user_turn_with_mentions(text, snapshots);
    let mut args = std::collections::BTreeMap::new();
    args.insert("server".to_string(), server_name.to_string());
    let message =
        whelk_core::event::sentence_with_args(whelk_core::event::ErrorReason::NoModelKnown, &args)
            .unwrap_or_default();
    events.push(SessionEvent::Error(whelk_core::event::SessionError {
        code: whelk_core::event::ErrorCode::Unknown,
        message,
        underlying: None,
        message_id: None,
        retry_after: None,
        message_key: Some(whelk_core::event::ErrorReason::NoModelKnown),
        message_args: Some(args),
    }));
    events.push(SessionEvent::Done);
    events
}

/// them across devices, so a nanosecond clock is enough and adds no dependency.
pub fn short_id() -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|it| it.as_nanos())
        .unwrap_or(0);
    format!("{now:x}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_no_model_turn_keeps_the_message_and_records_the_reason() {
        let events = no_model_known_turn("where do i start?", Vec::new(), "mac-studio");
        let user_text = events.iter().find_map(|event| match event {
            SessionEvent::MessageDelta(delta) => Some(delta.text.clone()),
            _ => None,
        });
        assert_eq!(
            user_text.as_deref(),
            Some("where do i start?"),
            "the user message stays on the record"
        );
        let error = events.iter().find_map(|event| match event {
            SessionEvent::Error(error) => Some(error),
            _ => None,
        });
        let error = error.expect("a no-model turn records an error");
        assert_eq!(
            error.message_key,
            Some(whelk_core::event::ErrorReason::NoModelKnown)
        );
        assert_eq!(
            error
                .message_args
                .as_ref()
                .and_then(|args| args.get("server")),
            Some(&"mac-studio".to_string())
        );
        assert!(
            error.message.contains("mac-studio"),
            "the fallback sentence names the server: {}",
            error.message
        );
        assert!(
            matches!(events.last(), Some(SessionEvent::Done)),
            "the turn rests on done so the fold accepts it"
        );
    }

    #[test]
    fn a_finished_turn_rests_on_a_tail_the_fold_accepts() {
        let decoder = ChatStreamDecoder::new("a1".to_string(), "m".to_string());
        let tail = decoder.finish("completed".to_string());
        assert!(!tail.is_empty(), "finish wrote nothing");
        let kinds: Vec<String> = tail
            .iter()
            .filter_map(|json| {
                let value: serde_json::Value = serde_json::from_str(json).ok()?;
                value.get("type")?.as_str().map(str::to_string)
            })
            .collect();
        assert!(kinds.contains(&"done".to_string()), "{kinds:?}");
        assert!(
            whelk_core::log_repair::resting_tail_types()
                .iter()
                .any(|accepted| accepted == kinds.last().expect("a tail")),
            "the turn rests on {:?}, which the fold does not accept",
            kinds.last()
        );
    }

    #[test]
    fn abandoning_a_started_turn_closes_it() {
        let started = vec![whelk_record::store::StoredEvent {
            seq: 0,
            timestamp: 1,
            payload: serde_json::json!({
                "type": "message_start",
                "message_id": "a1",
                "role": "assistant",
            })
            .to_string(),
        }];
        let tail = cancelled_tail(&started);
        assert!(!tail.is_empty(), "a started turn was left open");
        let last: serde_json::Value =
            serde_json::from_str(tail.last().expect("a tail")).expect("json");
        assert_eq!(last["type"], "done");
    }

    #[test]
    fn abandoning_before_the_answer_started_writes_nothing() {
        assert!(cancelled_tail(&[]).is_empty());
        let only_user = vec![whelk_record::store::StoredEvent {
            seq: 0,
            timestamp: 1,
            payload: serde_json::json!({
                "type": "message_end",
                "message_id": "u1",
                "stop_reason": "natural",
            })
            .to_string(),
        }];
        assert!(cancelled_tail(&only_user).is_empty());
    }

    #[test]
    fn a_user_turn_folds() {
        let folded = fold(&stored(user_turn_with_mentions("hello", Vec::new())))
            .expect("the fold accepts it");
        assert_eq!(folded.messages.len(), 1, "{folded:?}");
        assert_eq!(folded.messages[0].role, Role::User);
    }

    fn stored(events: Vec<SessionEvent>) -> Vec<whelk_record::store::StoredEvent> {
        events
            .iter()
            .enumerate()
            .map(|(index, event)| whelk_record::store::StoredEvent {
                seq: index as i64,
                timestamp: 1_700_000_000_000 + index as i64,
                payload: serde_json::to_string(event).expect("encodes"),
            })
            .collect()
    }

    #[test]
    fn an_empty_log_and_an_unreadable_one_are_different_answers() {
        assert!(fold(&[]).expect("empty is fine").messages.is_empty());

        let nonsense = vec![whelk_record::store::StoredEvent {
            seq: 0,
            timestamp: 1,
            payload: "{not json at all".to_string(),
        }];
        let problem = fold(&nonsense).expect_err("refused");
        assert!(problem.to_string().contains("newer"), "{problem}");
    }

    #[test]
    fn the_typed_text_survives_the_round_trip() {
        let folded = fold(&stored(user_turn_with_mentions(
            "a whelk is a sea snail",
            Vec::new(),
        )))
        .expect("folds");
        let rendered = format!("{:?}", folded.messages[0]);
        assert!(rendered.contains("a whelk is a sea snail"), "{rendered}");
    }

    #[test]
    fn the_three_events_are_one_message() {
        let events = user_turn_with_mentions("hello", Vec::new());
        let ids: Vec<MessageId> = events
            .iter()
            .map(|event| match event {
                SessionEvent::MessageStart(it) => it.message_id.clone(),
                SessionEvent::MessageDelta(it) => it.message_id.clone(),
                SessionEvent::MessageEnd(it) => it.message_id.clone(),
                other => panic!("unexpected {other:?}"),
            })
            .collect();
        assert_eq!(ids[0], ids[1]);
        assert_eq!(ids[1], ids[2]);
    }

    #[test]
    fn two_turns_are_two_messages() {
        let mut events = user_turn_with_mentions("first", Vec::new());
        // A nanosecond clock, so two turns in one test still differ.
        std::thread::sleep(std::time::Duration::from_millis(2));
        events.extend(user_turn_with_mentions("second", Vec::new()));
        let folded = fold(&stored(events)).expect("folds");
        assert_eq!(folded.messages.len(), 2, "{folded:?}");
    }

    #[test]
    fn a_whelk_server_resolves_as_the_chat_backend() {
        let directory =
            std::env::temp_dir().join(format!("whelk-chat-test-{}", std::process::id()));
        std::fs::create_dir_all(&directory).expect("temp dir");
        let path = directory.join("chat-hub.sqlite");
        let _ = std::fs::remove_file(&path);
        let store = whelk_record::store::Store::open(&path, "test-key").expect("opens");
        store
            .upsert_server(&whelk_record::store::Server {
                id: "s1".to_string(),
                name: "my hub".to_string(),
                base_url: "http://127.0.0.1:8443".to_string(),
                kind: whelk_record::store::KIND_WHELK_HUB.to_string(),
                dialect: "generic".to_string(),
                default_model: Some("llama".to_string()),
                has_api_key: true,
                workspace: None,
                cached_models_json: whelk_record::store::models_json(&["llama"]),
                shared_from: None,
                created_at: 0,
            })
            .expect("writes the hub row");
        let resolved = Record { store }
            .chat_server()
            .expect("first run against a Whelk Server can chat, not just an openai_compat row");
        assert_eq!(resolved.kind, whelk_record::store::KIND_WHELK_HUB);
    }

    fn roster_store(name: &str) -> whelk_record::store::Store {
        let directory =
            std::env::temp_dir().join(format!("whelk-chat-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&directory).expect("temp dir");
        let path = directory.join(format!("chat-{name}.sqlite"));
        let _ = std::fs::remove_file(&path);
        whelk_record::store::Store::open(&path, "test-key").expect("opens")
    }

    fn roster_row(id: &str, kind: &str, created: i64) -> whelk_record::store::Server {
        whelk_record::store::Server {
            id: id.to_string(),
            name: id.to_string(),
            base_url: format!("http://127.0.0.1/{id}"),
            kind: kind.to_string(),
            dialect: "generic".to_string(),
            default_model: Some("m".to_string()),
            has_api_key: false,
            workspace: None,
            cached_models_json: whelk_record::store::models_json(&["m"]),
            shared_from: None,
            created_at: created,
        }
    }

    #[test]
    fn a_whelk_server_added_last_still_wins_over_an_older_runtime() {
        let store = roster_store("hub-last");
        store
            .upsert_server(&roster_row(
                "lm",
                whelk_record::store::KIND_OPENAI_COMPAT,
                1000,
            ))
            .unwrap();
        let mut hub = roster_row("hub", whelk_record::store::KIND_WHELK_HUB, 2000);
        hub.has_api_key = true;
        store.upsert_server(&hub).unwrap();
        let resolved = Record { store }.chat_server().expect("resolves");
        assert_eq!(resolved.id, "hub");
    }

    #[test]
    fn an_operator_runtime_wins_over_an_older_cloud_row() {
        let store = roster_store("cloud-first");
        store
            .upsert_server(&roster_row(
                "cloud",
                whelk_record::store::KIND_ANTHROPIC,
                1000,
            ))
            .unwrap();
        store
            .upsert_server(&roster_row(
                "lm",
                whelk_record::store::KIND_OPENAI_COMPAT,
                2000,
            ))
            .unwrap();
        let resolved = Record { store }.chat_server().expect("resolves");
        assert_eq!(resolved.id, "lm", "cloud is opt-in and last");
    }

    #[test]
    fn rows_in_one_tier_keep_roster_order() {
        let store = roster_store("same-tier");
        store
            .upsert_server(&roster_row(
                "new",
                whelk_record::store::KIND_OPENAI_COMPAT,
                2000,
            ))
            .unwrap();
        store
            .upsert_server(&roster_row(
                "old",
                whelk_record::store::KIND_OPENAI_COMPAT,
                1000,
            ))
            .unwrap();
        let resolved = Record { store }.chat_server().expect("resolves");
        assert_eq!(resolved.id, "old");
    }

    #[test]
    fn a_roster_with_no_chat_backend_has_no_chat_server() {
        let store = roster_store("no-chat");
        store
            .upsert_server(&roster_row("pi", whelk_record::store::KIND_PI, 1000))
            .unwrap();
        assert!(Record { store }.chat_server().is_err());
    }
}
