use whelk_core::archive::*;

fn event(at: i64, json: &str) -> ArchivedEvent {
    ArchivedEvent {
        timestamp_ms: at,
        event_json: json.to_string(),
    }
}

fn sample() -> RecordArchive {
    RecordArchive {
        version: ARCHIVE_VERSION,
        written_at_ms: 1_700_000_000_000,
        projects: vec![ArchivedProject {
            name: "Tide tables".into(),
            system_prompt: Some("Be terse.".into()),
            created_at_ms: 1_600_000_000_000,
        }],
        servers: vec![ArchivedServer {
            name: "Studio".into(),
            base_url: "http://192.168.1.10:1234".into(),
            kind: "openai_compat".into(),
            dialect: "generic".into(),
            default_model: Some("qwen3-30b".into()),
            needs_key: true,
        }],
        conversations: vec![ArchivedConversation {
            title: "Whelks".into(),
            created_at_ms: 1_650_000_000_000,
            updated_at_ms: 1_660_000_000_000,
            pinned: true,
            model_id: Some("qwen3-30b".into()),
            system_prompt: None,
            project: Some(0),
            events: vec![
                event(
                    1_650_000_000_000,
                    r#"{"type":"message_start","message_id":"m1","role":"user"}"#,
                ),
                event(
                    1_650_000_001_000,
                    r#"{"type":"message_end","message_id":"m1","stop_reason":"natural"}"#,
                ),
            ],
        }],
    }
}

#[test]
fn an_archive_round_trips() {
    let decoded = decode_archive(encode_archive(sample()))
        .archive
        .expect("an archive this build wrote must read back");
    assert_eq!(decoded, sample());
}

#[test]
fn the_log_survives_verbatim() {
    let decoded = decode_archive(encode_archive(sample())).archive.unwrap();
    let events = &decoded.conversations[0].events;
    assert_eq!(events.len(), 2);
    assert_eq!(events[0].timestamp_ms, 1_650_000_000_000);
    assert!(events[0].event_json.contains(r#""message_id":"m1""#));
}

#[test]
fn an_event_from_a_later_build_is_carried_untouched() {
    let exotic = r#"{"type":"telepathy","message_id":"m9","confidence":0.9}"#;
    let mut archive = sample();
    archive.conversations[0].events = vec![event(1, exotic)];

    let decoded = decode_archive(encode_archive(archive)).archive.unwrap();
    assert_eq!(decoded.conversations[0].events[0].event_json, exotic);
}

#[test]
fn no_local_identifier_reaches_the_file() {
    let text = encode_archive(sample());
    for key in [
        "\"id\"",
        "server_id",
        "serverId",
        "project_id",
        "conversation_id",
    ] {
        assert!(
            !text.contains(key),
            "{key} reached the archive; an id names a row on the device that wrote it"
        );
    }
}

#[test]
fn no_secret_reaches_the_file() {
    let text = encode_archive(sample());
    for key in ["api_key", "apiKey", "bearer", "token", "secret"] {
        assert!(!text.contains(key), "{key} reached the archive");
    }
    assert!(text.contains("needs_key"));
}

#[test]
fn a_project_is_referenced_by_position() {
    let decoded = decode_archive(encode_archive(sample())).archive.unwrap();
    assert_eq!(decoded.conversations[0].project, Some(0));
    assert_eq!(decoded.projects[0].name, "Tide tables");
}

#[test]
fn a_newer_archive_asks_for_an_update_even_when_unparseable() {
    let future = r#"{"version":99,"renamed_everything":true}"#;
    assert_eq!(
        decode_archive(future.into()).problem,
        Some(ArchiveProblem::UnsupportedVersion { version: 99 })
    );
}

#[test]
fn junk_is_malformed_rather_than_a_panic() {
    for text in ["", "{", "[]", "null", r#"{"version":1}"#] {
        let read = decode_archive(text.into());
        assert!(read.archive.is_none(), "{text:?} decoded as an archive");
        assert_eq!(read.problem, Some(ArchiveProblem::Malformed));
    }
}

#[test]
fn an_empty_record_is_still_an_archive() {
    let empty = RecordArchive {
        version: ARCHIVE_VERSION,
        written_at_ms: 0,
        projects: Vec::new(),
        servers: Vec::new(),
        conversations: Vec::new(),
    };
    let decoded = decode_archive(encode_archive(empty.clone()))
        .archive
        .unwrap();
    assert_eq!(decoded, empty);
}

#[test]
fn the_magic_is_fixed_and_versioned() {
    assert_eq!(archive_magic(), b"WHELKARC\x01".to_vec());
    assert_eq!(archive_magic().len(), 9);
}
