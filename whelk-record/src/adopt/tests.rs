use std::path::{Path, PathBuf};

use super::{schema, Fault, FAULT, STAGES};
use crate::store::{
    key_connection, AdoptionRefusal, Origin, Store, StoreError, APPLICATION_ID, DATABASE_VERSION,
};

struct Fixture {
    name: &'static str,
    origin: Origin,
}

const APPLE_V21: Fixture = Fixture {
    name: "apple-grdb-v21.sqlite",
    origin: Origin::Apple,
};
const APPLE_V13: Fixture = Fixture {
    name: "apple-grdb-v13.sqlite",
    origin: Origin::Apple,
};
const ANDROID_V14: Fixture = Fixture {
    name: "android-sqlcipher-v14.sqlite",
    origin: Origin::Android,
};
const ANDROID_V1: Fixture = Fixture {
    name: "android-sqlcipher-v1.sqlite",
    origin: Origin::Android,
};
const ALL: [Fixture; 4] = [APPLE_V21, APPLE_V13, ANDROID_V14, ANDROID_V1];

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

fn manifest(fixture: &Fixture) -> serde_json::Value {
    let text = std::fs::read_to_string(fixtures().join(format!("{}.json", fixture.name)))
        .expect("the manifest is beside the fixture");
    serde_json::from_str(&text).expect("the manifest is JSON")
}

fn bytes(hex: &str) -> Vec<u8> {
    (0..hex.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&hex[at..at + 2], 16).expect("hex"))
        .collect()
}

fn key(fixture: &Fixture) -> Vec<u8> {
    bytes(manifest(fixture)["key_bytes_hex"].as_str().expect("a key"))
}

fn copy(fixture: &Fixture, case: &str) -> PathBuf {
    use std::sync::atomic::{AtomicU32, Ordering};
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let directory = std::env::temp_dir().join(format!(
        "whelk-adopt-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&directory).expect("temp dir");
    let path = directory.join(format!("{case}-{}", fixture.name));
    std::fs::copy(fixtures().join(fixture.name), &path).expect("copied");
    path
}

fn raw(path: &Path, key: &[u8]) -> rusqlite::Connection {
    // A raw record key may be raw-keyed after a migration (WHK-1584), or still a
    // passphrase key, so try the raw key first. Any other key is only ever a
    // passphrase.
    if crate::store::is_raw_key(key) {
        let connection = rusqlite::Connection::open(path).expect("opens");
        crate::store::set_raw_key(&connection, "key", key).expect("raw key");
        if crate::store::key_opens(&connection).expect("probe") {
            return connection;
        }
    }
    let connection = rusqlite::Connection::open(path).expect("opens");
    key_connection(&connection, key).expect("keys");
    connection
}

fn seal_words(report: &whelk_core::seal::SealReport) -> (String, String) {
    use whelk_core::seal::{SealState, SignatureState};
    let state = match report.state {
        SealState::Intact => "intact",
        SealState::Unsealed => "unsealed",
        SealState::Broken { .. } => "broken",
    };
    let signature = match report.signature {
        SignatureState::Signed => "signed",
        SignatureState::Unsigned => "unsigned",
        SignatureState::Forged => "forged",
    };
    (state.to_string(), signature.to_string())
}

fn assert_matches_manifest(store: &Store, fixture: &Fixture) {
    let manifest = manifest(fixture);
    for (table, count) in manifest["tables"].as_object().expect("tables") {
        let held: i64 = store
            .connection
            .query_row(&format!("SELECT count(*) FROM \"{table}\""), [], |row| {
                row.get(0)
            })
            .expect("counts");
        let expected = count.as_i64().expect("a count") + i64::from(table == "grdb_migrations");
        assert_eq!(held, expected, "{} {table}", fixture.name);
    }
    for conversation in manifest["conversations"].as_array().expect("conversations") {
        let id = conversation["id"].as_str().expect("id");
        let row = store
            .conversation_row(id)
            .expect("reads")
            .unwrap_or_else(|| panic!("{} lost {id}", fixture.name));
        assert_eq!(
            Some(row.created_at),
            conversation["created_at_ms"].as_i64(),
            "{id}"
        );
        assert_eq!(
            Some(row.updated_at),
            conversation["updated_at_ms"].as_i64(),
            "{id}"
        );
        let rows = store.stored_rows(id, None).expect("rows");
        let expected = conversation["events"].as_array().expect("events");
        assert_eq!(rows.len(), expected.len(), "{id}");
        for (row, event) in rows.iter().zip(expected) {
            assert_eq!(Some(row.seq), event["seq"].as_i64(), "{id}");
            assert_eq!(Some(row.timestamp), event["timestamp_ms"].as_i64(), "{id}");
            assert_eq!(Some(row.type_tag.as_str()), event["type"].as_str(), "{id}");
            assert_eq!(Some(row.device.as_str()), event["device"].as_str(), "{id}");
        }
        let (state, signature) = seal_words(&store.seal_report(id).expect("report"));
        assert_eq!(
            Some(state.as_str()),
            conversation["seal"]["state"].as_str(),
            "{id}"
        );
        assert_eq!(
            Some(signature.as_str()),
            conversation["seal"]["signature"].as_str(),
            "{id}"
        );
    }
    assert_eq!(
        schema::shape(&store.connection).expect("shape"),
        schema::fresh_shape().expect("fresh"),
        "{}",
        fixture.name
    );
    let stamp: (i64, i64) = store
        .connection
        .query_row(
            "SELECT (SELECT application_id FROM pragma_application_id), (SELECT user_version FROM pragma_user_version)",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("stamp");
    assert_eq!(stamp, (APPLICATION_ID, DATABASE_VERSION));
}

#[test]
fn every_fixture_adopts_with_its_rows_times_and_seals_intact() {
    for fixture in ALL {
        let path = copy(&fixture, "adopt");
        let store = Store::open_keyed(&path, &key(&fixture), fixture.origin)
            .unwrap_or_else(|error| panic!("{} did not adopt: {error:?}", fixture.name));
        assert_matches_manifest(&store, &fixture);
    }
}

#[test]
fn a_second_open_converts_nothing() {
    for fixture in ALL {
        let path = copy(&fixture, "twice");
        drop(Store::open_keyed(&path, &key(&fixture), fixture.origin).expect("adopts"));
        let adopted = std::fs::read(&path).expect("reads");
        let store = Store::open_keyed(&path, &key(&fixture), fixture.origin).expect("reopens");
        assert_matches_manifest(&store, &fixture);
        drop(store);
        assert_eq!(
            std::fs::read(&path).expect("reads"),
            adopted,
            "{} changed on the second open",
            fixture.name
        );
    }
}

#[test]
fn the_apple_record_keeps_every_column_and_the_canonical_units() {
    let path = copy(&APPLE_V21, "columns");
    let store = Store::open_keyed(&path, &key(&APPLE_V21), Origin::Apple).expect("adopts");
    let grant = &store.mention_grants().expect("grants")[0];
    assert_eq!(grant.granted_at, 1_760_000_100, "seconds is the one unit");
    let server = &store.servers().expect("servers")[0];
    assert_eq!(server.shared_from.as_deref(), Some("Team roster"));
    assert_eq!(server.cached_models(), vec!["qwen3", "llama"]);
    assert!(server
        .cached_models_json
        .as_deref()
        .is_some_and(|json| json.contains("lmstudio")));
    assert_eq!(server.created_at, 1_760_000_002_123);
    let project = &store.projects().expect("projects")[0];
    assert_eq!(project.workspace.as_deref(), Some("/src/whelk"));
    let preset = &store.presets().expect("presets")[0];
    assert_eq!(preset.exported_at, Some(1_704_067_200));
    assert_eq!(preset.created_at, 1_760_000_003_123);
    let armed = store
        .conversation_rows()
        .expect("rows")
        .into_iter()
        .find(|row| row.title == "Armed")
        .expect("armed");
    assert_eq!(armed.pi_cursor.as_deref(), Some("pi-cursor-7"));
    assert_eq!(armed.agent_cursor, Some(9));
    assert_eq!(armed.agent_harness.as_deref(), Some("opencode"));
    let files = store
        .conversation_rows()
        .expect("rows")
        .into_iter()
        .find(|row| row.title == "With files")
        .expect("files");
    let attachments = store.attachments_in(&files.id).expect("attachments");
    assert_eq!(attachments.len(), 2);
    assert!(attachments
        .iter()
        .any(|it| it.data == vec![0x89, 0x50, 0x4e, 0x47, 0x00, 0x01]));
    let marked: i64 = store
        .connection
        .query_row(
            "SELECT count(*) FROM grdb_migrations WHERE identifier = ?1",
            [super::apple::MARKER],
            |row| row.get(0),
        )
        .expect("marker");
    assert_eq!(marked, 1);
}

#[test]
fn the_version_13_apple_record_turns_text_dates_into_milliseconds() {
    let path = copy(&APPLE_V13, "dates");
    let store = Store::open_keyed(&path, &key(&APPLE_V13), Origin::Apple).expect("adopts");
    assert_eq!(
        store.projects().expect("projects")[0].created_at,
        1_704_164_645_678
    );
    assert_eq!(
        store.servers().expect("servers")[0].created_at,
        1_704_164_647_250
    );
    let preset = &store.presets().expect("presets")[0];
    assert_eq!(preset.created_at, 1_704_164_648_000);
    assert_eq!(preset.exported_at, Some(1_704_067_200));
    assert_eq!(
        store.project_files("prj-old").expect("files")[0].created_at,
        1_704_164_646_000
    );
    let attachment = &store.attachments_in("conv-old").expect("attachments")[0];
    assert_eq!(attachment.created_at, 1_704_164_651_000);
    let row = store
        .conversation_row("conv-old")
        .expect("reads")
        .expect("row");
    assert_eq!(row.pi_cursor.as_deref(), Some("pi-cursor-1"));
    assert_eq!(row.project_id.as_deref(), Some("prj-old"));
    assert!(row.pinned);
}

#[test]
fn an_apple_record_from_before_the_agent_cursor_drops_its_daemon_sessions() {
    let path = copy(&APPLE_V13, "daemon");
    {
        let connection = raw(&path, &key(&APPLE_V13));
        connection
            .execute_batch(
                "DELETE FROM grdb_migrations WHERE identifier >= 'v10' AND identifier != 'v1';
                 UPDATE conversation SET agentHarness = 'whelk_daemon';",
            )
            .expect("an older record");
    }
    let store = Store::open_keyed(&path, &key(&APPLE_V13), Origin::Apple).expect("adopts");
    let row = store
        .conversation_row("conv-old")
        .expect("reads")
        .expect("row");
    assert_eq!(row.agent_session_id, None);
    assert_eq!(row.agent_harness, None);
}

#[test]
fn the_version_1_android_record_gets_the_old_harness_fixes() {
    let path = copy(&ANDROID_V1, "harness");
    let store = Store::open_keyed(&path, &key(&ANDROID_V1), Origin::Android).expect("adopts");
    let row = |id: &str| store.conversation_row(id).expect("reads").expect("row");
    for cleared in ["old-daemon", "old-opencode", "new-daemon"] {
        assert_eq!(row(cleared).agent_session_id, None, "{cleared}");
        assert_eq!(row(cleared).agent_harness, None, "{cleared}");
    }
    assert_eq!(row("old-pi").agent_harness.as_deref(), Some("pi"));
    assert_eq!(row("old-pi").agent_session_id.as_deref(), Some("ses_d"));
    assert_eq!(row("old-1").preset_connector_ids, "[]");
}

#[test]
fn the_android_record_keeps_its_draft_cursor_and_grant() {
    let path = copy(&ANDROID_V14, "columns");
    let store = Store::open_keyed(&path, &key(&ANDROID_V14), Origin::Android).expect("adopts");
    let armed = store
        .conversation_row("conv-armed")
        .expect("reads")
        .expect("row");
    assert_eq!(armed.draft.as_deref(), Some("an unsent line"));
    assert_eq!(armed.agent_cursor, Some(9));
    assert_eq!(
        store.mention_grants().expect("grants")[0].granted_at,
        1_760_000_100
    );
    let server = &store.servers().expect("servers")[0];
    assert_eq!(server.cached_models(), vec!["qwen3", "llama"]);
    assert_eq!(server.shared_from.as_deref(), Some("Team roster"));
}

#[test]
fn a_wrong_key_is_refused_and_the_file_is_untouched() {
    for fixture in ALL {
        let path = copy(&fixture, "wrong-key");
        let before = std::fs::read(&path).expect("reads");
        let mut wrong = key(&fixture);
        wrong[1] ^= 0x01;
        assert!(matches!(
            Store::open_keyed(&path, &wrong, fixture.origin),
            Err(StoreError::KeyRejected)
        ));
        assert_eq!(
            std::fs::read(&path).expect("reads"),
            before,
            "{}",
            fixture.name
        );
    }
}

#[test]
fn an_apple_record_with_a_migration_this_build_does_not_know_is_refused() {
    let path = copy(&APPLE_V21, "newer");
    raw(&path, &key(&APPLE_V21))
        .execute_batch("INSERT INTO grdb_migrations (identifier) VALUES ('v22-from-the-future')")
        .expect("a newer record");
    let before = std::fs::read(&path).expect("reads");
    assert!(matches!(
        Store::open_keyed(&path, &key(&APPLE_V21), Origin::Apple),
        Err(StoreError::NewerThanThisBuild {
            record: 22,
            build: 21
        })
    ));
    assert_eq!(std::fs::read(&path).expect("reads"), before);
}

#[test]
fn an_android_record_from_a_newer_build_is_refused() {
    let path = copy(&ANDROID_V14, "newer");
    raw(&path, &key(&ANDROID_V14))
        .pragma_update(None, "user_version", 15)
        .expect("a newer record");
    let before = std::fs::read(&path).expect("reads");
    assert!(matches!(
        Store::open_keyed(&path, &key(&ANDROID_V14), Origin::Android),
        Err(StoreError::NewerThanThisBuild { record: 15, .. })
    ));
    assert_eq!(std::fs::read(&path).expect("reads"), before);
}

#[test]
fn an_adopted_record_stamped_by_a_newer_build_is_refused_by_every_origin() {
    for (fixture, origin) in [
        (APPLE_V21, Origin::Apple),
        (ANDROID_V14, Origin::Android),
        (ANDROID_V14, Origin::Rust),
    ] {
        let path = copy(&fixture, "stamped");
        drop(Store::open_keyed(&path, &key(&fixture), fixture.origin).expect("adopts"));
        raw(&path, &key(&fixture))
            .pragma_update(None, "user_version", DATABASE_VERSION + 1)
            .expect("a newer stamp");
        assert!(matches!(
            Store::open_keyed(&path, &key(&fixture), origin),
            Err(StoreError::NewerThanThisBuild { record, build })
                if record == DATABASE_VERSION + 1 && build == DATABASE_VERSION
        ));
    }
}

fn refused_untouched(fixture: &Fixture, fault: Fault) {
    let path = copy(fixture, "fault");
    let before = std::fs::read(&path).expect("reads");
    FAULT.with(|it| it.set(Some(fault)));
    let outcome = Store::open_keyed(&path, &key(fixture), fixture.origin);
    FAULT.with(|it| it.set(None));
    let error = outcome
        .err()
        .unwrap_or_else(|| panic!("{fault:?} adopted anyway"));
    if fault == Fault::NoRoom {
        assert!(matches!(error, StoreError::NoSpace), "{error:?}");
    }
    assert_eq!(
        std::fs::read(&path).expect("reads"),
        before,
        "{} changed after {fault:?}",
        fixture.name
    );
    let store = Store::open_keyed(&path, &key(fixture), fixture.origin).expect("adopts after");
    assert_matches_manifest(&store, fixture);
}

#[test]
fn a_failure_at_any_stage_leaves_the_file_as_it_was() {
    for fixture in [APPLE_V21, ANDROID_V14, ANDROID_V1, APPLE_V13] {
        for stage in STAGES {
            refused_untouched(&fixture, Fault::At(stage));
        }
    }
}

#[test]
fn a_full_disk_refuses_with_no_space_and_leaves_the_file_as_it_was() {
    for fixture in ALL {
        refused_untouched(&fixture, Fault::NoRoom);
    }
}

#[test]
fn a_count_that_does_not_survive_is_refused_by_table() {
    let path = copy(&APPLE_V21, "orphan");
    raw(&path, &key(&APPLE_V21))
        .execute_batch(
            "PRAGMA foreign_keys = OFF;
             INSERT INTO attachment (id, conversationId, messageId, kind, mimeType, data, createdAt)
             VALUES ('stray', 'gone', 'm', 'text', 'text/plain', X'00', 0);",
        )
        .expect("an orphan row");
    let before = std::fs::read(&path).expect("reads");
    assert!(matches!(
        Store::open_keyed(&path, &key(&APPLE_V21), Origin::Apple),
        Err(StoreError::AdoptionRefused(AdoptionRefusal::CountMismatch { table })) if table == "attachment"
    ));
    assert_eq!(std::fs::read(&path).expect("reads"), before);
}

#[test]
fn a_linux_record_at_version_10_moves_to_15() {
    let directory = std::env::temp_dir().join(format!("whelk-linux-v10-{}", std::process::id()));
    std::fs::create_dir_all(&directory).expect("temp dir");
    let path = directory.join("record.sqlite");
    let _ = std::fs::remove_file(&path);
    let key = "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff";
    {
        let connection = raw(&path, key.as_bytes());
        Store::rust_steps(&connection).expect("the version 10 steps");
        connection
            .execute_batch(
                "PRAGMA user_version = 10;
                 INSERT INTO conversation (id, title, createdAt, updatedAt, pinned, projectId, draft)
                 VALUES ('c1', 'Linux', 1700000000000, 1700000000500, 1, 'p1', 'half a line');
                 INSERT INTO event (conversationId, seq, timestamp, schemaVersion, type, payload, chain, device)
                 VALUES ('c1', 0, 1700000000100, 1, 'done', '{\"type\":\"done\"}', '', '');
                 INSERT INTO project (id, name, systemPrompt, createdAt) VALUES ('p1', 'P', '', 5);
                 INSERT INTO setting (key, value) VALUES ('appearance', 'dark');
                 INSERT INTO server (id, name, baseUrl, dialect, cachedModels, createdAt)
                 VALUES ('s1', 'Box', 'http://box', 'generic', '[\"qwen3\"]', 7);",
            )
            .expect("a version 10 record");
    }
    let store = Store::open(&path, key).expect("moves to 15");
    let row = store.conversation_row("c1").expect("reads").expect("row");
    assert_eq!(row.draft.as_deref(), Some("half a line"));
    assert_eq!(row.project_id.as_deref(), Some("p1"));
    assert_eq!(row.pi_cursor, None);
    assert_eq!(store.stored_rows("c1", None).expect("rows").len(), 1);
    assert_eq!(
        store.setting("appearance").expect("reads").as_deref(),
        Some("dark")
    );
    assert_eq!(
        store.servers().expect("servers")[0].cached_models(),
        vec!["qwen3"]
    );
    assert_eq!(
        schema::shape(&store.connection).expect("shape"),
        schema::fresh_shape().expect("fresh")
    );
    let unstamped = directory.join("newer.sqlite");
    let _ = std::fs::remove_file(&unstamped);
    {
        let connection = raw(&unstamped, key.as_bytes());
        connection
            .execute_batch("CREATE TABLE conversation (id TEXT); PRAGMA user_version = 11;")
            .expect("a record from a newer build");
    }
    assert!(matches!(
        Store::open(&unstamped, key),
        Err(StoreError::NewerThanThisBuild { record: 11, .. })
    ));
}
