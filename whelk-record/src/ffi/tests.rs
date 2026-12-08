use std::sync::{Arc, Mutex};

use super::*;

#[derive(Default)]
struct Counter {
    changes: Mutex<Vec<RecordChange>>,
}

impl RecordObserver for Counter {
    fn changed(&self, change: RecordChange) {
        self.changes.lock().expect("lock").push(change);
    }
}

impl Counter {
    fn count(&self) -> usize {
        self.changes.lock().expect("lock").len()
    }
}

fn event(json: &str) -> NewEvent {
    let value: serde_json::Value = serde_json::from_str(json).expect("json");
    NewEvent {
        type_tag: value["type"].as_str().expect("type").to_string(),
        payload: json.to_string(),
    }
}

fn turn(user: &str, assistant: &str) -> Vec<NewEvent> {
    vec![
        event(&format!(
            r#"{{"type":"message_start","message_id":"{user}","role":"user"}}"#
        )),
        event(&format!(
            r#"{{"type":"message_delta","message_id":"{user}","channel":"text","text":"hi"}}"#
        )),
        event(&format!(
            r#"{{"type":"message_end","message_id":"{user}","stop_reason":"natural"}}"#
        )),
        event(&format!(
            r#"{{"type":"message_start","message_id":"{assistant}","role":"assistant"}}"#
        )),
        event(&format!(
            r#"{{"type":"message_delta","message_id":"{assistant}","channel":"text","text":"hello"}}"#
        )),
        event(&format!(
            r#"{{"type":"message_end","message_id":"{assistant}","stop_reason":"natural"}}"#
        )),
        event(r#"{"type":"done"}"#),
    ]
}

fn conversation(id: &str) -> ConversationRow {
    ConversationRow {
        id: id.to_string(),
        title: "A conversation".to_string(),
        created_at: 1,
        updated_at: 1,
        pinned: false,
        server_id: None,
        model_id: None,
        system_prompt: None,
        project_id: None,
        agent_session_id: None,
        agent_harness: None,
        agent_host: None,
        agent_workspace: None,
        agent_cursor: None,
        draft: None,
        reasoning_effort: None,
        preset_connector_ids: "[]".to_string(),
        pi_cursor: None,
    }
}

fn temp(name: &str) -> String {
    let directory = std::env::temp_dir().join(format!("whelk-ffi-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).expect("temp dir");
    directory.join("whelk.sqlite").to_string_lossy().to_string()
}

#[test]
fn each_mutating_export_emits_exactly_one_change() {
    let record = Record::in_memory(Some(vec![7; 32])).expect("opens");
    let counter = Arc::new(Counter::default());
    record.set_observer(Some(counter.clone()));
    let seen = std::cell::Cell::new(0);
    let once = |name: &str, counter: &Counter| {
        seen.set(seen.get() + 1);
        assert_eq!(
            counter.count(),
            seen.get(),
            "{name} did not emit exactly one change"
        );
    };

    record
        .create_conversation(conversation("c1"))
        .expect("creates");
    once("create_conversation", &counter);
    record
        .append("c1".into(), turn("u1", "a1"))
        .expect("appends");
    once("append", &counter);
    record
        .append_from_agent("c1".into(), vec![event(r#"{"type":"done"}"#)], Some(4))
        .expect("appends");
    once("append_from_agent", &counter);
    record
        .import_events(
            "c1".into(),
            vec![TimedNewEvent {
                timestamp: 5,
                type_tag: "done".into(),
                payload: r#"{"type":"done"}"#.into(),
            }],
        )
        .expect("imports");
    once("import_events", &counter);
    record
        .append_updating(
            "c1".into(),
            vec![event(
                r#"{"type":"agent_boundary","armed":false,"seeded_from_transcript":false}"#,
            )],
            ConversationUpdate {
                binding: Some(AgentBinding::default()),
                pi_cursor: None,
            },
        )
        .expect("binds");
    once("append_updating", &counter);
    let mut row = record
        .conversation("c1".into())
        .expect("reads")
        .expect("row");
    row.title = "Renamed".into();
    record.update_conversation(row.clone()).expect("updates");
    once("update_conversation", &counter);
    record
        .update_conversation_settings(row)
        .expect("updates the settings");
    once("update_conversation_settings", &counter);
    record.set_pinned("c1".into(), true).expect("pins");
    once("set_pinned", &counter);
    record
        .set_title("c1".into(), "Again".into())
        .expect("titles");
    once("set_title", &counter);
    record
        .set_model_id("c1".into(), Some("qwen3".into()))
        .expect("model");
    once("set_model_id", &counter);
    record
        .save_project(ProjectRow {
            id: "p1".into(),
            name: "P".into(),
            system_prompt: String::new(),
            created_at: 1,
            workspace: Some("/src".into()),
        })
        .expect("project");
    once("save_project", &counter);
    record
        .link_to_project("c1".into(), Some("p1".into()))
        .expect("links");
    once("link_to_project", &counter);
    record
        .save_draft("c1".into(), Some("half".into()))
        .expect("draft");
    once("save_draft", &counter);
    record.clear_agent_cursor("c1".into()).expect("cursor");
    once("clear_agent_cursor", &counter);
    record
        .add_project_file(ProjectFileRow {
            id: "f1".into(),
            project_id: "p1".into(),
            filename: "A.md".into(),
            content: "a".into(),
            created_at: 1,
        })
        .expect("file");
    once("add_project_file", &counter);
    record.remove_project_file("f1".into()).expect("file");
    once("remove_project_file", &counter);
    let forked = record
        .fork_conversation("c1".into(), "a1".into(), None)
        .expect("forks");
    assert!(forked.conversation.is_some(), "{forked:?}");
    once("fork_conversation", &counter);
    record.start_sealed_copy("c1".into(), None).expect("copies");
    once("start_sealed_copy", &counter);
    record
        .apply_remote_events(vec![RemoteEventRow {
            conversation_id: "c2".into(),
            device: "other".into(),
            seq: 0,
            timestamp: 9,
            event_type: "done".into(),
            payload: r#"{"type":"done"}"#.into(),
            chain: String::new(),
        }])
        .expect("applies");
    once("apply_remote_events", &counter);
    record
        .append(
            "c2".into(),
            vec![event(
                r#"{"type":"message_start","message_id":"x","role":"assistant"}"#,
            )],
        )
        .expect("appends");
    once("append", &counter);
    let unrepaired = record
        .repair_interrupted("cut".into(), "none".into(), None)
        .expect("repairs");
    assert!(unrepaired.is_empty());
    once("repair_interrupted", &counter);
    let seal = record
        .seal_conversation("c1".into(), vec![7; 32])
        .expect("seals")
        .expect("a seal");
    once("seal_conversation", &counter);
    record.put_seal("c1".into(), seal).expect("puts");
    once("put_seal", &counter);
    let attachment = AttachmentRow {
        id: "att".into(),
        conversation_id: "c1".into(),
        message_id: "u1".into(),
        kind: "text".into(),
        mime_type: "text/plain".into(),
        filename: None,
        data: b"x".to_vec(),
        created_at: 1,
    };
    record
        .add_attachments(vec![attachment.clone()])
        .expect("adds");
    once("add_attachments", &counter);
    record
        .replace_attachments("c1".into(), "u1".into(), vec![attachment])
        .expect("replaces");
    once("replace_attachments", &counter);
    record
        .delete_attachments("c1".into(), "u1".into())
        .expect("deletes");
    once("delete_attachments", &counter);
    record
        .save_server(ServerRow {
            id: "s1".into(),
            name: "Box".into(),
            base_url: "http://box".into(),
            kind: "openai_compat".into(),
            dialect: "generic".into(),
            default_model: None,
            has_api_key: false,
            workspace: None,
            cached_models_json: Some(r#"[{"id":"qwen3","owned_by":"me"}]"#.into()),
            created_at: 1,
            shared_from: Some("Roster".into()),
        })
        .expect("server");
    once("save_server", &counter);
    record.delete_server("s1".into()).expect("server");
    once("delete_server", &counter);
    let preset = PresetRow {
        id: "pr".into(),
        name: "Reviewer".into(),
        system_prompt: "Be exact.".into(),
        server_id: None,
        model_id: None,
        connector_ids: vec![],
        author: None,
        created_at: 1,
        origin: None,
        fingerprint: None,
        signed_by: None,
        signature: None,
        exported_at: None,
    };
    record.save_preset(preset).expect("preset");
    once("save_preset", &counter);
    record
        .record_preset_stamp(
            "pr".into(),
            whelk_core::preset::SharedPreset {
                version: 1,
                name: "Reviewer".into(),
                system_prompt: "Be exact.".into(),
                model_id: None,
                connector_ids: vec![],
                author: None,
                exported_at: 1_704_067_200,
                origin: Some("hand_made".into()),
                fingerprint: Some("fp".into()),
                signed_by: None,
                signature: None,
            },
        )
        .expect("stamp");
    once("record_preset_stamp", &counter);
    record.delete_preset("pr".into()).expect("preset");
    once("delete_preset", &counter);
    record
        .add_mention_grant(MentionGrantRow {
            id: "g".into(),
            name: "src".into(),
            token: "/src".into(),
            granted_at: 1_760_000_000,
        })
        .expect("grant");
    once("add_mention_grant", &counter);
    record.remove_mention_grant("g".into()).expect("grant");
    once("remove_mention_grant", &counter);
    let sealed = record
        .export_archive("correct horse".into())
        .expect("exports");
    assert_eq!(counter.count(), seen.get(), "an export is a read");
    record
        .import_archive(sealed, "correct horse".into(), "cut".into(), "none".into())
        .expect("imports");
    once("import_archive", &counter);
    record.delete_project("p1".into()).expect("project");
    once("delete_project", &counter);
    record.delete_conversation("c1".into()).expect("deletes");
    once("delete_conversation", &counter);

    assert!(record.create_conversation(conversation("c2")).is_err());
    assert_eq!(counter.count(), seen.get(), "a rollback emits nothing");
}

#[test]
fn a_change_names_what_it_touched() {
    let record = Record::in_memory(None).expect("opens");
    let counter = Arc::new(Counter::default());
    record.set_observer(Some(counter.clone()));
    record
        .create_conversation(conversation("c1"))
        .expect("creates");
    record
        .append(
            "c1".into(),
            vec![event(
                r#"{"type":"message_delta","message_id":"m","channel":"text","text":"x"}"#,
            )],
        )
        .expect("appends");
    let changes = counter.changes.lock().expect("lock").clone();
    assert!(changes[0].list_touched);
    assert_eq!(changes[1].conversation_ids, vec!["c1".to_string()]);
    assert!(
        !changes[1].list_touched,
        "a streamed delta must not reload the conversation list"
    );
}

#[test]
fn a_read_proceeds_while_a_write_is_open() {
    let path = temp("read-during-write");
    let record =
        Record::open(path, vec![0, 1, 2, 0, 4], RecordOrigin::Android, None).expect("opens");
    record
        .create_conversation(conversation("c1"))
        .expect("creates");
    let (started, wait) = std::sync::mpsc::channel();
    let (release, released) = std::sync::mpsc::channel::<()>();
    let writer = {
        let record = record.clone();
        std::thread::spawn(move || {
            record
                .write(|store| {
                    store.rename_conversation("c1", "held")?;
                    started.send(()).expect("signals");
                    released.recv().expect("released");
                    Ok(((), RecordChange::of(&["conversation"])))
                })
                .map_err(|error: RecordError| error)
        })
    };
    wait.recv().expect("the write is open");
    let titles: Vec<String> = record
        .conversations()
        .expect("a reader is not blocked by the writer")
        .into_iter()
        .map(|row| row.title)
        .collect();
    assert_eq!(titles, vec!["A conversation".to_string()]);
    release.send(()).expect("releases");
    writer.join().expect("joins").expect("writes");
    assert_eq!(record.conversations().expect("reads")[0].title, "held");
}

#[test]
fn the_fixtures_open_through_the_ffi() {
    let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    for (name, origin, key) in [
        (
            "apple-grdb-v21.sqlite",
            RecordOrigin::Apple,
            b"3c1f0e9a7b5d42c68e0f1a2b3c4d5e6f708192a3b4c5d6e7f8091a2b3c4d5e6f7".to_vec(),
        ),
        (
            "android-sqlcipher-v14.sqlite",
            RecordOrigin::Android,
            (0..32u8)
                .map(|index| match index {
                    0 | 7 | 31 => 0,
                    _ => (u32::from(index) * 37 + 11) as u8,
                })
                .collect(),
        ),
    ] {
        let path = temp(name);
        std::fs::copy(fixtures.join(name), &path).expect("copies");
        let record = Record::open(path, key, origin, Some(vec![7; 32])).expect("adopts");
        let conversations = record.conversations().expect("reads");
        assert_eq!(conversations.len(), 3, "{name}");
        for conversation in &conversations {
            let report = record.seal_report(conversation.id.clone()).expect("report");
            assert_eq!(report.state, whelk_core::seal::SealState::Intact, "{name}");
        }
        let sealed = conversations
            .iter()
            .find(|row| row.title == "Sealed")
            .expect("sealed");
        let before = record.events(sealed.id.clone(), None).expect("rows");
        record
            .append(sealed.id.clone(), turn("u9", "a9"))
            .expect("appends after adoption");
        let after = record.events(sealed.id.clone(), None).expect("rows");
        assert_eq!(after.len(), before.len() + 7);
        assert_eq!(
            after[before.len()].seq,
            before.last().expect("a row").seq + 1,
            "the stored seqs continue"
        );
        assert_eq!(
            record.seal_report(sealed.id.clone()).expect("report").state,
            whelk_core::seal::SealState::Intact,
            "{name} keeps its chain across the adoption"
        );
    }
}

#[test]
fn the_mobile_record_keeps_no_second_field_ledger() {
    let record = Record::in_memory(Some(vec![7; 32])).expect("opens");
    record
        .save_preset(PresetRow {
            id: "pr".into(),
            name: "Reviewer".into(),
            system_prompt: String::new(),
            server_id: None,
            model_id: None,
            connector_ids: vec![],
            author: None,
            created_at: 1,
            origin: None,
            fingerprint: None,
            signed_by: None,
            signature: None,
            exported_at: None,
        })
        .expect("saves");
    let ledger = record
        .read(|store| store.setting(crate::store::SYNC_FIELDS_KEY))
        .expect("reads");
    assert_eq!(ledger, None);
}

#[test]
fn launch_repair_closes_a_cut_off_turn_and_names_an_unreadable_log() {
    let record = Record::in_memory(None).expect("opens");
    record
        .create_conversation(conversation("cut"))
        .expect("creates");
    record
        .append(
            "cut".into(),
            vec![
                event(r#"{"type":"message_start","message_id":"a","role":"assistant"}"#),
                event(r#"{"type":"message_delta","message_id":"a","channel":"text","text":"par"}"#),
            ],
        )
        .expect("appends");
    record
        .create_conversation(conversation("broken"))
        .expect("creates");
    record
        .append(
            "broken".into(),
            vec![NewEvent {
                type_tag: "message_start".into(),
                payload: "not json".into(),
            }],
        )
        .expect("appends");
    record
        .create_conversation(conversation("daemon"))
        .expect("creates");
    let mut daemon = record
        .conversation("daemon".into())
        .expect("reads")
        .expect("row");
    daemon.agent_harness = Some("whelk_daemon".into());
    daemon.agent_session_id = Some("ses".into());
    record.update_conversation(daemon).expect("arms");
    record
        .append(
            "daemon".into(),
            vec![event(
                r#"{"type":"message_start","message_id":"d","role":"assistant"}"#,
            )],
        )
        .expect("appends");

    let unrepaired = record
        .repair_interrupted("cut off".into(), "no reply".into(), None)
        .expect("repairs");
    assert_eq!(unrepaired, vec!["broken".to_string()]);
    let types: Vec<String> = record
        .events("cut".into(), None)
        .expect("rows")
        .into_iter()
        .map(|row| row.type_tag)
        .collect();
    assert_eq!(
        types,
        vec![
            "message_start",
            "message_delta",
            "error",
            "message_end",
            "done"
        ]
    );
    assert_eq!(record.event_count("daemon".into()).expect("count"), 1);
    assert!(record
        .repair_interrupted("cut off".into(), "no reply".into(), Some(Vec::new()))
        .expect("repairs")
        .is_empty());
}

#[test]
fn a_log_that_ends_on_a_verdict_gains_no_event_at_launch() {
    let record = Record::in_memory(None).expect("opens");
    record
        .create_conversation(conversation("v"))
        .expect("creates");
    record
        .append(
            "v".into(),
            vec![
                event(r#"{"type":"message_start","message_id":"m","role":"assistant"}"#),
                event(r#"{"type":"message_end","message_id":"m"}"#),
                event(r#"{"type":"verdict","message_id":"m","verdict":"accept"}"#),
            ],
        )
        .expect("appends");
    let before = record.event_count("v".into()).expect("count");
    let unrepaired = record
        .repair_interrupted("cut off".into(), "no reply".into(), None)
        .expect("repairs");
    assert!(
        !unrepaired.contains(&"v".to_string()),
        "a verdict-ending log is readable, not unrepaired"
    );
    assert_eq!(
        record.event_count("v".into()).expect("count"),
        before,
        "a verdict is a resting tail (RESTING_TAILS), so launch repair adds no done"
    );
    let types: Vec<String> = record
        .events("v".into(), None)
        .expect("rows")
        .into_iter()
        .map(|row| row.type_tag)
        .collect();
    assert_eq!(types, vec!["message_start", "message_end", "verdict"]);
}

#[test]
fn a_wrong_key_through_the_ffi_is_a_reason() {
    let path = temp("wrong");
    drop(
        Record::open(path.clone(), b"right".to_vec(), RecordOrigin::Apple, None).expect("creates"),
    );
    assert!(matches!(
        Record::open(path, b"wrong".to_vec(), RecordOrigin::Apple, None),
        Err(RecordError::KeyRejected)
    ));
}

#[test]
fn an_update_lands_with_its_events_in_one_write() {
    let record = Record::in_memory(Some(vec![7; 32])).expect("opens");
    record
        .create_conversation(conversation("c1"))
        .expect("creates");
    record
        .append_from_agent("c1".into(), vec![event(r#"{"type":"done"}"#)], Some(9))
        .expect("appends");
    let rows = record
        .append_updating(
            "c1".into(),
            vec![event(
                r#"{"type":"agent_boundary","armed":true,"harness":"whelk_daemon","seeded_from_transcript":false}"#,
            )],
            ConversationUpdate {
                binding: Some(AgentBinding {
                    session_id: Some("s1".into()),
                    harness: Some("whelk_daemon".into()),
                    host: Some("http://hub".into()),
                    workspace: Some(" ".into()),
                }),
                pi_cursor: None,
            },
        )
        .expect("binds");
    assert_eq!(rows.len(), 1);
    let bound = record
        .conversation("c1".into())
        .expect("reads")
        .expect("row");
    assert_eq!(bound.agent_session_id.as_deref(), Some("s1"));
    assert_eq!(bound.agent_harness.as_deref(), Some("whelk_daemon"));
    assert_eq!(bound.agent_host.as_deref(), Some("http://hub"));
    assert_eq!(bound.agent_workspace, None);
    assert_eq!(bound.agent_cursor, None);

    record
        .append_updating(
            "c1".into(),
            vec![event(
                r#"{"type":"agent_boundary","armed":false,"seeded_from_transcript":false}"#,
            )],
            ConversationUpdate {
                binding: Some(AgentBinding::default()),
                pi_cursor: Some("leaf-2".into()),
            },
        )
        .expect("unbinds");
    let unbound = record
        .conversation("c1".into())
        .expect("reads")
        .expect("row");
    assert_eq!(unbound.agent_session_id, None);
    assert_eq!(unbound.agent_harness, None);
    assert_eq!(unbound.pi_cursor.as_deref(), Some("leaf-2"));
    assert_eq!(record.event_count("c1".into()).expect("counts"), 3);

    record
        .append_updating("c1".into(), Vec::new(), ConversationUpdate::default())
        .expect("keeps");
    let kept = record
        .conversation("c1".into())
        .expect("reads")
        .expect("row");
    assert_eq!(kept, unbound);
}

#[test]
fn a_settings_update_keeps_the_cursor_the_draft_and_the_project() {
    let record = Record::in_memory(None).expect("opens");
    record
        .create_conversation(ConversationRow {
            project_id: Some("p1".into()),
            agent_cursor: Some(42),
            draft: Some("half-written".into()),
            reasoning_effort: None,
            preset_connector_ids: r#"["github"]"#.into(),
            pi_cursor: Some("leaf-1".into()),
            ..conversation("c1")
        })
        .expect("creates");
    let changed = record
        .update_conversation_settings(ConversationRow {
            title: "Renamed".into(),
            updated_at: 9,
            model_id: Some("qwen3".into()),
            created_at: 5,
            ..conversation("c1")
        })
        .expect("updates");
    assert!(changed);
    let row = record
        .conversation("c1".into())
        .expect("reads")
        .expect("row");
    assert_eq!(row.title, "Renamed");
    assert_eq!(row.updated_at, 9);
    assert_eq!(row.model_id.as_deref(), Some("qwen3"));
    assert_eq!(row.created_at, 1);
    assert_eq!(row.project_id.as_deref(), Some("p1"));
    assert_eq!(row.agent_cursor, Some(42));
    assert_eq!(row.draft.as_deref(), Some("half-written"));
    assert_eq!(row.preset_connector_ids, r#"["github"]"#);
    assert_eq!(row.pi_cursor.as_deref(), Some("leaf-1"));
    assert!(!record
        .update_conversation_settings(conversation("missing"))
        .expect("answers"));
}

#[test]
fn attachments_of_one_write_keep_the_order_they_were_given() {
    let record = Record::in_memory(None).expect("opens");
    record
        .create_conversation(conversation("c1"))
        .expect("creates");
    let attachment = |id: &str| AttachmentRow {
        id: id.to_string(),
        conversation_id: "c1".into(),
        message_id: "m1".into(),
        kind: "image".into(),
        mime_type: "image/png".into(),
        filename: None,
        data: vec![1],
        created_at: 5,
    };
    record
        .add_attachments(vec![attachment("c"), attachment("a"), attachment("b")])
        .expect("adds");
    let ids = |rows: Vec<AttachmentRow>| rows.into_iter().map(|row| row.id).collect::<Vec<_>>();
    assert_eq!(
        ids(record.attachments_in("c1".into(), false).expect("reads")),
        ["c", "a", "b"]
    );
    assert_eq!(
        ids(record
            .attachments_for_message(None, "m1".into())
            .expect("reads")),
        ["c", "a", "b"]
    );
}
