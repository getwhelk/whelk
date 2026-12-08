use std::path::PathBuf;

fn fixture_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../WhelkKit/Tests/WhelkKitTests/Fixtures/wire/samples.jsonl")
}

fn samples() -> Vec<String> {
    let raw = std::fs::read_to_string(fixture_path()).expect("the shared wire fixture");
    raw.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_string)
        .collect()
}

#[test]
fn every_shared_sample_folds() {
    let events: Vec<whelk_core::projection::TimedEvent> = samples()
        .into_iter()
        .enumerate()
        .map(|(index, event_json)| whelk_core::projection::TimedEvent {
            timestamp_ms: Some(1_700_000_000_000 + index as i64),
            event_json,
        })
        .collect();
    assert!(!events.is_empty(), "the fixture is empty");

    let folded = whelk_core::projection::fold_event_log(events);
    assert!(
        !folded.is_empty(),
        "the core refused the shared fixture, so this client would show an empty transcript for a log another client wrote"
    );
    let state: serde_json::Value = serde_json::from_str(&folded).expect("the fold is JSON");
    assert!(
        state.get("messages").and_then(|m| m.as_array()).is_some(),
        "a folded state carries messages"
    );
}

#[test]
fn the_fixture_has_the_expected_number_of_lines() {
    assert_eq!(
        samples().len(),
        51,
        "the shared wire fixture changed. Update every suite that pins this count, which is this one, the core's, Swift's and Kotlin's: they are the to-do list for a wire change."
    );
}

#[test]
fn a_user_turn_this_client_writes_folds() {
    let events = whelk_linux::window::user_turn("m-1-u", "hello");
    assert_eq!(events.len(), 3, "a turn is start, delta and end");

    let timed: Vec<whelk_core::projection::TimedEvent> = events
        .iter()
        .enumerate()
        .map(|(index, event)| whelk_core::projection::TimedEvent {
            timestamp_ms: Some(1_700_000_000_000 + index as i64),
            event_json: serde_json::to_string(event).expect("an event encodes"),
        })
        .collect();

    let folded = whelk_core::projection::fold_event_log(timed);
    assert!(
        !folded.is_empty(),
        "the core refused this client's own turn, so the transcript would read as unreadable and the next request would carry no history"
    );
    let state: serde_json::Value = serde_json::from_str(&folded).expect("the fold is JSON");
    let messages = state["messages"].as_array().expect("messages");
    assert_eq!(messages.len(), 1, "one turn is one message");
    assert_eq!(messages[0]["role"], "user");
    let typed: whelk_core::projection::TranscriptState =
        serde_json::from_str(&folded).expect("the fold decodes into the core's own type");
    let text: String = typed.messages[0]
        .segments
        .iter()
        .filter_map(|segment| match segment {
            whelk_core::projection::Segment::Text(text) => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(text, "hello", "the text survives the round trip");
}

#[test]
fn an_address_is_checked_for_what_the_transport_needs() {
    use whelk_linux::window::usable_address;

    assert_eq!(
        usable_address("http://workstation:1234/v1"),
        Some("http://workstation:1234/v1".to_string())
    );
    assert_eq!(
        usable_address("https://example.com/v1"),
        Some("https://example.com/v1".to_string())
    );
    assert_eq!(
        usable_address("http://mac-studio.local:1234/v1/"),
        Some("http://mac-studio.local:1234/v1".to_string())
    );
    assert_eq!(
        usable_address("  http://box:8080  "),
        Some("http://box:8080".to_string())
    );

    assert_eq!(
        usable_address("workstation:1234"),
        Some("http://workstation:1234".to_string()),
        "a missing scheme is added, not refused"
    );

    assert_eq!(usable_address("ftp://box:1234"), None);
    assert_eq!(usable_address("ws://hub.local:41235"), None);
    assert_eq!(usable_address("http://"), None, "no host");
    assert_eq!(usable_address("my hub"), None, "a space is not a host");
    assert_eq!(usable_address(""), None);
    assert_eq!(usable_address("   "), None);
}

#[test]
fn search_matches_what_the_transcript_shows() {
    use whelk_linux::store::{Conversation, Store};

    let directory = std::env::temp_dir().join(format!("whelk-search-{}", std::process::id()));
    std::fs::create_dir_all(&directory).expect("temp dir");
    let path = directory.join("search.sqlite");
    let _ = std::fs::remove_file(&path);
    let mut store = Store::open(&path, "test-key").expect("opens");

    let conversation = Conversation {
        id: "c1".to_string(),
        title: "A conversation".to_string(),
        created_at: 1,
        updated_at: 1,
        pinned: false,
        server_id: None,
        model_id: None,
        system_prompt: None,
        reasoning_effort: None,
        preset_connector_ids: Vec::new(),
    };
    store.create_conversation(&conversation).expect("row");

    for event in whelk_linux::window::user_turn("m1", "where did the kestrel go") {
        let payload = serde_json::to_string(&event).expect("encodes");
        store
            .append("c1", event.type_tag(), 10, &payload)
            .expect("append");
    }

    let hits = whelk_linux::search::search(&store, "kestrel")
        .expect("search")
        .hits;
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert!(hits[0].snippet.contains("kestrel"), "{:?}", hits[0]);
    assert_eq!(hits[0].conversation_id, "c1");
    assert_eq!(hits[0].conversation_title, "A conversation");

    assert!(whelk_linux::search::search(&store, "heron")
        .expect("search")
        .hits
        .is_empty());

    for query in ["   ", "ke"] {
        assert!(
            whelk_linux::search::search(&store, query)
                .expect("search")
                .hits
                .is_empty(),
            "{query:?}"
        );
    }

    let split =
        whelk_linux::window::assistant_turn_for_test("m2", &["the kes", "trel went ", "north"]);
    for event in split {
        let payload = serde_json::to_string(&event).expect("encodes");
        store
            .append("c1", event.type_tag(), 20, &payload)
            .expect("append");
    }
    let across = whelk_linux::search::search(&store, "kestrel went")
        .expect("search")
        .hits;
    assert!(
        across
            .iter()
            .any(|hit| hit.snippet.contains("kestrel went")),
        "a phrase spanning deltas was not found: {across:?}"
    );

    let _ = std::fs::remove_file(&path);
}

#[test]
fn the_team_policy_key_is_spelled_one_way_on_every_client() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..");
    let expected = whelk_record::store::TEAM_POLICY_KEY;

    for (path, marker) in [
        (
            "WhelkKit/Sources/WhelkKit/Storage/TeamPolicyStore.swift",
            "private let key = ",
        ),
        (
            "android/app/src/main/kotlin/app/whelk/settings/WhelkSettings.kt",
            "const val TEAM_POLICY = ",
        ),
    ] {
        let source = std::fs::read_to_string(root.join(path))
            .unwrap_or_else(|_| panic!("{path} is readable"));
        let line = source
            .lines()
            .find(|line| line.contains(marker))
            .unwrap_or_else(|| panic!("{path} no longer declares the key with {marker:?}"));
        let literal = line
            .split('"')
            .nth(1)
            .unwrap_or_else(|| panic!("{path}: no quoted value on {line:?}"));
        assert_eq!(
            literal, expected,
            "{path} spells the team-policy key {literal:?} and this record spells it {expected:?}"
        );
    }
}

#[test]
fn the_managed_policy_key_is_spelled_one_way_on_every_client() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..");
    let expected = whelk_record::store::MANAGED_POLICY_KEY;

    for (path, marker) in [
        (
            "WhelkKit/Sources/WhelkKit/Storage/TeamPolicyStore.swift",
            "private let managedKey = ",
        ),
        (
            "android/app/src/main/kotlin/app/whelk/settings/WhelkSettings.kt",
            "const val MANAGED_POLICY = ",
        ),
    ] {
        let source = std::fs::read_to_string(root.join(path))
            .unwrap_or_else(|_| panic!("{path} is readable"));
        let line = source
            .lines()
            .find(|line| line.contains(marker))
            .unwrap_or_else(|| panic!("{path} no longer declares the key with {marker:?}"));
        let literal = line
            .split('"')
            .nth(1)
            .unwrap_or_else(|| panic!("{path}: no quoted value on {line:?}"));
        assert_eq!(
            literal, expected,
            "{path} spells the managed-policy key {literal:?} and this record spells it {expected:?}"
        );
    }
}
