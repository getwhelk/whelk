use serde_json::Value;
use whelk_core::outbox::*;
use whelk_core::projection::reduce;

const FIXTURE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../WhelkKit/Tests/WhelkKitTests/Fixtures/wire/outbox.json"
);

fn cases(key: &str) -> Vec<Value> {
    let text = std::fs::read_to_string(FIXTURE).expect("the shared outbox fixture is readable");
    let fixture: Value = serde_json::from_str(&text).expect("the outbox fixture is JSON");
    fixture[key].as_array().expect("a list of cases").clone()
}

fn state(value: &Value) -> OutboxState {
    serde_json::from_value(value.clone()).expect("a known outbox state")
}

fn lines(events: &Value) -> Vec<String> {
    events
        .as_array()
        .unwrap()
        .iter()
        .map(Value::to_string)
        .collect()
}

#[test]
fn the_shared_rule_matches_the_fixture_on_every_case() {
    let counts: Vec<usize> = ["routes", "next", "folds", "deliveries"]
        .iter()
        .map(|key| cases(key).len())
        .collect();
    assert_eq!(
        counts,
        [4, 5, 1, 4],
        "the shared outbox fixture changed; update all three suites"
    );

    for case in cases("routes") {
        let flag = |key: &str| case[key].as_bool().unwrap();
        let route = follow_up_route(
            flag("turn_running"),
            flag("follow_ups_waiting"),
            flag("steers"),
        );
        assert_eq!(format!("{route:?}").to_lowercase(), case["route"], "{case}");
    }

    for case in cases("next") {
        let entries = case["entries"]
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| OutboxEntry {
                id: entry["id"].as_str().unwrap().to_string(),
                follow_up: entry["follow_up"].as_bool().unwrap(),
                state: state(&entry["state"]),
            })
            .collect();
        let flag = |key: &str| case[key].as_bool().unwrap();
        let next = next_follow_up(entries, flag("armed"), flag("turn_idle"), flag("sending"));
        assert_eq!(next.as_deref(), case["next"].as_str(), "{case}");
    }

    for case in cases("folds") {
        let events: Vec<_> = case["log"]
            .as_array()
            .unwrap()
            .iter()
            .map(|event| serde_json::from_value(event.clone()).expect("a known event"))
            .collect();
        let folded: Vec<(String, OutboxState)> = reduce(&events)
            .queued_prompts
            .into_iter()
            .map(|prompt| (prompt.id.0, prompt.state))
            .collect();
        let expected: Vec<(String, OutboxState)> = case["queued"]
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| {
                (
                    entry["id"].as_str().unwrap().to_string(),
                    state(&entry["state"]),
                )
            })
            .collect();
        assert_eq!(
            folded, expected,
            "a failed or held follow-up stays in place"
        );
    }

    for case in cases("deliveries") {
        let appended: Vec<Value> =
            deliver_follow_ups(lines(&case["recorded"]), lines(&case["incoming"]))
                .iter()
                .map(|line| serde_json::from_str(line).expect("each appended line is JSON"))
                .collect();
        assert_eq!(
            Value::Array(appended),
            case["appended"],
            "the user turn lands once"
        );
    }
}
