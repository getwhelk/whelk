use serde_json::{json, Value};
use std::sync::Arc;
use whelk_core::access::*;
use whelk_core::*;

fn fixture() -> Value {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../WhelkKit/Tests/WhelkKitTests/Fixtures/wire/access-checks.json"
    );
    serde_json::from_str(&std::fs::read_to_string(path).expect("fixture")).expect("json")
}

fn label(value: &Value) -> Option<AccessLabel> {
    (!value.is_null()).then(|| serde_json::from_value(value.clone()).expect("label"))
}

fn label_json(label: &Option<AccessLabel>) -> Value {
    label
        .as_ref()
        .map_or(Value::Null, |l| json!({ "label": l.label, "rank": l.rank }))
}

fn view_json(view: AccessView) -> Value {
    match view {
        AccessView::Shown { text } => json!({ "shown": text }),
        AccessView::Redacted {
            reason,
            label: Some(label),
        } => json!({ "redacted": reason.wire(), "label": label }),
        AccessView::Redacted {
            reason,
            label: None,
        } => json!({ "redacted": reason.wire() }),
    }
}

fn l(name: &str, rank: u32) -> AccessLabel {
    AccessLabel {
        label: name.into(),
        rank,
    }
}

#[test]
fn the_view_check_matches_the_shared_fixture() {
    let cases = fixture()["view"].as_array().unwrap().clone();
    assert_eq!(cases.len(), 11, "fixture case count drifted");
    for case in cases {
        let output = DerivedOutput {
            text: case["output"]["text"].as_str().unwrap().to_string(),
            access: label(&case["output"]["access"]),
        };
        let viewer = serde_json::from_value(case["viewer"].clone()).unwrap();
        assert_eq!(
            view_json(access_view(output, viewer)),
            case["expect"],
            "{}",
            case["name"]
        );
    }
}

#[test]
fn the_combination_rule_matches_the_shared_fixture() {
    for case in fixture()["highest"].as_array().unwrap() {
        let labels = serde_json::from_value(case["labels"].clone()).unwrap();
        assert_eq!(
            label_json(&access_highest(labels)),
            case["expect"],
            "{}",
            case["name"]
        );
    }
}

#[test]
fn lenient_decode_matches_the_shared_fixture() {
    for case in fixture()["decode"].as_array().unwrap() {
        for event in [
            json!({"type":"message_start","message_id":"m","role":"assistant","access":case["access"]}),
            json!({"type":"tool_call_start","tool_call_id":"t","message_id":"m","name":"n","access":case["access"]}),
            json!({"type":"context_snapshot","message_id":"m","mention":"docs/","text":"","files":[],"access":case["access"]}),
        ] {
            let decoded: SessionEvent =
                serde_json::from_value(event.clone()).unwrap_or_else(|e| panic!("{event}: {e}"));
            assert!(
                !matches!(decoded, SessionEvent::Unrecognized(_)),
                "{}",
                case["name"]
            );
            assert_eq!(
                label_json(&access_of(&decoded).cloned()),
                case["expect"],
                "{} in {}",
                case["name"],
                decoded.type_tag()
            );
        }
    }
}

#[test]
fn a_label_survives_a_round_trip_and_an_absent_one_writes_no_key() {
    let labeled = json!({"type":"message_start","message_id":"m","role":"assistant","access":{"label":"team","rank":1}});
    let event: SessionEvent = serde_json::from_value(labeled.clone()).unwrap();
    assert_eq!(serde_json::to_value(&event).unwrap(), labeled);
    let bare = json!({"type":"message_start","message_id":"m","role":"assistant"});
    let event: SessionEvent = serde_json::from_value(bare.clone()).unwrap();
    assert_eq!(serde_json::to_value(&event).unwrap(), bare);
}

fn policy(labels: &str, sources: &str, seats: &str) -> AccessPolicy {
    let (policy, warnings) = AccessPolicy::parse(Some(labels), Some(sources), Some(seats));
    assert!(warnings.is_empty(), "{warnings:?}");
    policy
}

#[test]
fn with_no_labels_everything_is_open_to_everyone() {
    let (policy, warnings) = AccessPolicy::parse(None, None, None);
    assert!(warnings.is_empty());
    assert_eq!(policy, AccessPolicy::default());
    assert_eq!(policy.source_label("notion"), l("open", 0));
    assert_eq!(policy.source_label(WORKSPACE), l("open", 0));
    assert_eq!(policy.seat_access("anyone"), vec!["open"]);
    assert_eq!(policy.operator_access(), vec!["open"]);
    let (blank, _) = AccessPolicy::parse(Some(" , "), Some(""), Some(""));
    assert_eq!(blank, AccessPolicy::default());
}

#[test]
fn an_unlabeled_source_takes_the_highest_declared_label() {
    let policy = policy("open,team,finance", "github:team", "");
    assert_eq!(policy.source_label("github"), l("team", 1));
    assert_eq!(policy.source_label("notion"), l("finance", 2));
    assert_eq!(policy.source_label(WORKSPACE), l("finance", 2));
    assert_eq!(policy.source_label(""), l("finance", 2));
}

#[test]
fn an_uncleared_seat_holds_only_the_lowest_label() {
    let policy = policy("open,team,finance", "", "alice@x:finance,bob:team");
    assert_eq!(
        policy.seat_access("alice@x"),
        vec!["open", "team", "finance"]
    );
    assert_eq!(policy.seat_access("bob"), vec!["open", "team"]);
    assert_eq!(policy.seat_access("carol"), vec!["open"]);
    assert_eq!(policy.seat_access("Bob"), vec!["open"]);
    assert_eq!(policy.operator_access(), vec!["open", "team", "finance"]);
}

#[test]
fn an_uncleared_seat_cannot_view_an_unlabeled_source() {
    let policy = policy("open,team,finance", "github:team", "bob:team");
    let output = DerivedOutput {
        text: "from notion".into(),
        access: Some(policy.source_label("notion")),
    };
    assert_eq!(
        access_view(output.clone(), policy.seat_access("bob")),
        AccessView::Redacted {
            reason: RedactionReason::NotCleared,
            label: Some("finance".into()),
        }
    );
    assert_eq!(
        access_view(output.clone(), policy.seat_access("carol")),
        AccessView::Redacted {
            reason: RedactionReason::NotCleared,
            label: Some("finance".into()),
        }
    );
    assert_eq!(
        access_view(output, policy.operator_access()),
        AccessView::Shown {
            text: "from notion".into()
        }
    );
}

#[test]
fn a_mistake_in_the_settings_falls_to_the_strict_default_and_says_so() {
    let (policy, warnings) = AccessPolicy::parse(
        Some("open,team,open,finance"),
        Some("github:tem,notion,drive:team,drive:open"),
        Some("bob:secret,:team,carol:"),
    );
    assert_eq!(policy.labels(), ["open", "team", "finance"]);
    assert_eq!(policy.source_label("github"), l("finance", 2));
    assert_eq!(policy.source_label("notion"), l("finance", 2));
    assert_eq!(policy.source_label("drive"), l("open", 0));
    assert_eq!(policy.seat_access("bob"), vec!["open"]);
    assert_eq!(policy.seat_access("carol"), vec!["open"]);
    assert_eq!(warnings.len(), 7, "{warnings:#?}");
    assert!(warnings.iter().any(|w| w.contains("\"open\" twice")));
    assert!(warnings.iter().any(|w| w.contains("\"tem\"")));
    assert!(warnings
        .iter()
        .any(|w| w.contains("\"notion\" is not name:label")));
    assert!(warnings.iter().any(|w| w.contains("\"drive\" twice")));
    assert!(warnings.iter().any(|w| w.contains("\"secret\"")));
}

#[test]
fn a_subject_with_a_colon_keeps_it() {
    let policy = policy("open,team", "", "seat:dg:team");
    assert_eq!(policy.seat_access("seat:dg"), vec!["open", "team"]);
}

fn start(id: &str, role: Role) -> SessionEvent {
    SessionEvent::MessageStart(MessageStart {
        message_id: id.into(),
        role,
        model: None,
        server: None,
        supersedes: None,
        access: None,
    })
}

fn tool(id: &str, connector: Option<&str>) -> SessionEvent {
    SessionEvent::ToolCallStart(ToolCallStart {
        tool_call_id: id.into(),
        message_id: "a1".into(),
        name: "read".into(),
        source: connector.map(|c| ToolSource {
            connector_id: c.into(),
            badged: true,
            tier: None,
        }),
        access: None,
    })
}

fn snapshot() -> SessionEvent {
    SessionEvent::ContextSnapshot(ContextSnapshot {
        message_id: "u1".into(),
        mention: "docs/".into(),
        root: None,
        text: "notes".into(),
        files: vec![],
        limit: SnapshotLimit::None,
        access: None,
    })
}

fn tracker() -> AccessTracker {
    AccessTracker::new(Arc::new(policy(
        "open,team,finance",
        "github:team,notion:finance,workspace:open,web_fetch:open",
        "",
    )))
}

#[test]
fn the_mark_rises_with_each_observation_and_never_falls() {
    let mut tracker = tracker();
    let stamped: Vec<_> = [
        start("u1", Role::User),
        start("a1", Role::Assistant),
        tool("t1", Some("github")),
        start("a2", Role::Assistant),
        tool("t2", Some("web_fetch")),
        tool("t3", Some("notion")),
        tool("t4", None),
        start("a3", Role::Assistant),
    ]
    .into_iter()
    .map(|event| tracker.stamp(event))
    .collect();
    let labels: Vec<_> = stamped.iter().map(|e| access_of(e).cloned()).collect();
    assert_eq!(
        labels,
        vec![
            None,
            Some(l("open", 0)),
            Some(l("team", 1)),
            Some(l("team", 1)),
            Some(l("team", 1)),
            Some(l("finance", 2)),
            Some(l("finance", 2)),
            Some(l("finance", 2)),
        ]
    );
}

#[test]
fn an_unlabeled_connector_raises_the_mark_to_the_top() {
    let mut tracker = tracker();
    tracker.stamp(tool("t1", Some("brought_mcp")));
    assert_eq!(
        access_of(&tracker.stamp(start("a1", Role::Assistant))).cloned(),
        Some(l("finance", 2))
    );
}

#[test]
fn a_snapshot_carries_the_workspace_label_and_raises_the_mark() {
    let mut tracker = AccessTracker::new(Arc::new(policy("open,team", "workspace:team", "")));
    let stamped = tracker.stamp(snapshot());
    assert_eq!(access_of(&stamped).cloned(), Some(l("team", 1)));
    assert_eq!(
        access_of(&tracker.stamp(start("a1", Role::Assistant))).cloned(),
        Some(l("team", 1))
    );
}

#[test]
fn the_server_overwrites_a_label_it_did_not_assign() {
    let mut tracker = tracker();
    let SessionEvent::MessageStart(mut forged) = start("a1", Role::Assistant) else {
        unreachable!()
    };
    forged.access = Some(l("open", 0));
    tracker.stamp(tool("t1", Some("notion")));
    let stamped = tracker.stamp(SessionEvent::MessageStart(forged));
    assert_eq!(access_of(&stamped).cloned(), Some(l("finance", 2)));
}

#[test]
fn a_resumed_session_continues_from_its_logged_mark() {
    let mut first = tracker();
    let log: Vec<_> = [tool("t1", Some("github")), start("a1", Role::Assistant)]
        .into_iter()
        .map(|e| first.stamp(e))
        .collect();
    let mut resumed = tracker();
    resumed.resume(&log);
    assert_eq!(resumed.mark(), l("team", 1));
    assert_eq!(access_high_water(&log), Some(l("team", 1)));
    assert_eq!(access_high_water(&[] as &[SessionEvent]), None);
}

#[test]
fn a_shared_output_from_several_events_takes_their_highest_label() {
    let mut tracker = tracker();
    let log: Vec<_> = [
        start("a1", Role::Assistant),
        tool("t1", Some("github")),
        start("a2", Role::Assistant),
    ]
    .into_iter()
    .map(|e| tracker.stamp(e))
    .collect();
    let output = DerivedOutput {
        text: "summary".into(),
        access: access_high_water(&log),
    };
    assert_eq!(
        access_view(output, vec!["open".into()]),
        AccessView::Redacted {
            reason: RedactionReason::NotCleared,
            label: Some("team".into()),
        }
    );
}

#[test]
fn a_seat_clearance_is_its_highest_label_and_the_operator_holds_the_top() {
    let (policy, _) = AccessPolicy::parse(
        Some("open,team,finance"),
        None,
        Some("alice:team,bob:finance"),
    );
    assert_eq!(policy.clearance(Some("alice")).label, "team");
    assert_eq!(policy.clearance(Some("stranger")).label, "open");
    assert_eq!(policy.clearance(None).label, "finance");
    assert_eq!(policy.access_for(Some("alice")), vec!["open", "team"]);
}

#[test]
fn a_bound_source_stamps_its_bound_label_instead_of_the_source_label() {
    let (policy, _) = AccessPolicy::parse(Some("open,team,finance"), None, None);
    let policy = Arc::new(policy);
    let mut tracker = AccessTracker::new(Arc::clone(&policy));
    tracker.bind_source(brain::SOURCE, policy.label("team").unwrap());
    let start = SessionEvent::ToolCallStart(ToolCallStart {
        tool_call_id: "t1".to_string().into(),
        message_id: "m1".to_string().into(),
        name: brain::RECALL.into(),
        source: Some(ToolSource {
            connector_id: brain::SOURCE.into(),
            badged: false,
            tier: None,
        }),
        access: None,
    });
    let SessionEvent::ToolCallStart(stamped) = tracker.stamp(start) else {
        panic!("a tool call start");
    };
    assert_eq!(stamped.access.unwrap().label, "team");
    assert_eq!(tracker.mark().label, "team");
}

#[test]
fn a_brain_write_reveals_nothing_so_it_does_not_raise_the_mark() {
    let (policy, _) = AccessPolicy::parse(Some("open,team,finance"), None, None);
    let policy = Arc::new(policy);
    let mut tracker = AccessTracker::new(Arc::clone(&policy));
    tracker.bind_source(brain::SOURCE, policy.label("finance").unwrap());
    let start = SessionEvent::ToolCallStart(ToolCallStart {
        tool_call_id: "t1".to_string().into(),
        message_id: "m1".to_string().into(),
        name: brain::REMEMBER.into(),
        source: Some(ToolSource {
            connector_id: brain::SOURCE.into(),
            badged: false,
            tier: None,
        }),
        access: None,
    });
    let SessionEvent::ToolCallStart(stamped) = tracker.stamp(start) else {
        panic!("a tool call start");
    };
    assert_eq!(stamped.access.unwrap().label, "open");
    assert_eq!(tracker.mark().label, "open");
}
