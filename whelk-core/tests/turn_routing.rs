use serde_json::Value;
use whelk_core::routing::{
    decode_routing_rules, route_turn, router_task_key, routing_preference_from_stored,
    routing_refusal_key, Availability, Placement, RosterServer, TurnRouting,
};
use whelk_core::task_heuristic::{classify_task, task_confidence_key};

const ROUTING: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../WhelkKit/Tests/WhelkKitTests/Fixtures/wire/turn-routing.jsonl"
);

const CLASSIFICATION: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../WhelkKit/Tests/WhelkKitTests/Fixtures/wire/task-classification.jsonl"
);

fn cases(path: &str) -> Vec<Value> {
    std::fs::read_to_string(path)
        .expect("the shared fixture is readable")
        .lines()
        .filter(|line| !line.is_empty())
        .map(|line| serde_json::from_str(line).expect("each fixture line is JSON"))
        .collect()
}

fn text(value: &Value) -> Option<String> {
    value.as_str().map(String::from)
}

fn availability(value: &Value) -> Availability {
    match value.as_str().unwrap() {
        "available" => Availability::Available,
        "not_downloaded" => Availability::NotDownloaded,
        "too_long" => Availability::TooLongForThisTurn,
        "unsupported" => Availability::Unsupported,
        other => panic!("the fixture names an availability no client knows: {other}"),
    }
}

fn roster(value: &Value) -> Vec<RosterServer> {
    value
        .as_array()
        .unwrap()
        .iter()
        .map(|row| RosterServer {
            id: row["id"].as_str().unwrap().to_string(),
            kind: row["kind"].as_str().unwrap().to_string(),
            model_ids: row["models"]
                .as_array()
                .unwrap()
                .iter()
                .map(|model| model.as_str().unwrap().to_string())
                .collect(),
            default_model: text(&row["default"]),
        })
        .collect()
}

#[test]
fn every_client_routes_a_turn_the_same_way() {
    let cases = cases(ROUTING);
    assert_eq!(
        cases.len(),
        32,
        "the shared turn routing fixture changed; update all three suites"
    );

    for case in &cases {
        let task = classify_task(case["text"].as_str().unwrap().to_string()).task;
        assert_eq!(
            Some(router_task_key(task).as_str()),
            case["task"].as_str(),
            "{case}"
        );
        let rules = decode_routing_rules(case["rules_json"].as_str().unwrap().to_string());
        assert_eq!(
            rules.len() as u64,
            case["rule_count"].as_u64().unwrap(),
            "{case}"
        );

        let placement = route_turn(TurnRouting {
            preference: routing_preference_from_stored(text(&case["preference"])),
            automatic: case["automatic"].as_bool().unwrap(),
            task,
            rules,
            roster: roster(&case["roster"]),
            server_id: text(&case["server_id"]),
            model: text(&case["model"]),
            last_used_model: text(&case["last_used_model"]),
            on_device_model: text(&case["on_device_model"]),
            on_device_availability: availability(&case["availability"]),
        });
        match placement {
            Placement::Run {
                candidate,
                moved_because,
            } => {
                assert_eq!(
                    Some(candidate.server_id.as_str()),
                    case["run"].as_str(),
                    "{case}"
                );
                assert_eq!(
                    Some(candidate.model.as_str()),
                    case["run_model"].as_str(),
                    "{case}"
                );
                assert_eq!(
                    moved_because.map(routing_refusal_key),
                    text(&case["moved_because"]),
                    "{case}"
                );
            }
            Placement::Refuse { reason } => {
                assert_eq!(
                    Some(routing_refusal_key(reason).as_str()),
                    case["refuse"].as_str(),
                    "{case}"
                );
            }
        }
    }
}

#[test]
fn every_client_classifies_a_draft_the_same_way() {
    let cases = cases(CLASSIFICATION);
    assert_eq!(
        cases.len(),
        16,
        "the shared task classification fixture changed; update all three suites"
    );

    for case in &cases {
        let classification = classify_task(case["text"].as_str().unwrap().to_string());
        assert_eq!(
            Some(router_task_key(classification.task).as_str()),
            case["task"].as_str(),
            "{case}"
        );
        assert_eq!(
            Some(task_confidence_key(classification.confidence).as_str()),
            case["confidence"].as_str(),
            "{case}"
        );
    }
}
