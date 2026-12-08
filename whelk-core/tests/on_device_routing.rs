use serde_json::Value;
use whelk_core::routing::{
    place_preferred_turn, routing_refusal_key, Availability, Placement, RoutingCandidate,
};

const FIXTURE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../WhelkKit/Tests/WhelkKitTests/Fixtures/wire/on-device-routing.jsonl"
);

fn candidate(value: &Value) -> Option<RoutingCandidate> {
    value.as_object().map(|row| RoutingCandidate {
        server_id: row["server_id"].as_str().unwrap().to_string(),
        model: row["model"].as_str().unwrap().to_string(),
        on_device: row["on_device"].as_bool().unwrap(),
    })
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

#[test]
fn every_client_places_a_turn_the_same_way_for_each_preference() {
    let text = std::fs::read_to_string(FIXTURE).expect("the shared routing fixture is readable");
    let cases: Vec<Value> = text
        .lines()
        .filter(|line| !line.is_empty())
        .map(|line| serde_json::from_str(line).expect("each fixture line is JSON"))
        .collect();
    assert_eq!(
        cases.len(),
        10,
        "the shared routing fixture changed; update all three suites"
    );

    for case in &cases {
        let placement = place_preferred_turn(
            candidate(&case["selected"]),
            candidate(&case["on_device"]),
            availability(&case["availability"]),
            candidate(&case["fallback"]),
            case["stay_on_device"].as_bool().unwrap(),
        );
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
                    case["model"].as_str(),
                    "{case}"
                );
                assert_eq!(
                    moved_because.map(routing_refusal_key),
                    case["moved_because"].as_str().map(String::from),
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
