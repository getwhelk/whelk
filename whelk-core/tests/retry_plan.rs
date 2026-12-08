use serde_json::Value;
use whelk_core::retry_plan;

const FIXTURE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../WhelkKit/Tests/WhelkKitTests/Fixtures/wire/retry-plans.jsonl"
);

#[test]
fn every_shared_retry_plan_ends_the_request_on_a_user_turn() {
    let text = std::fs::read_to_string(FIXTURE).expect("the shared retry-plan fixture is readable");
    let cases: Vec<Value> = text
        .lines()
        .filter(|line| !line.is_empty())
        .map(|line| serde_json::from_str(line).expect("each fixture line is JSON"))
        .collect();
    assert_eq!(
        cases.len(),
        5,
        "the shared retry-plan fixture changed; update all three suites"
    );

    for case in &cases {
        let roles: Vec<String> = case["roles"]
            .as_array()
            .unwrap()
            .iter()
            .map(|role| role.as_str().unwrap().to_string())
            .collect();
        let plan = retry_plan(roles.clone());
        assert_eq!(
            plan.as_ref().map(|plan| plan.keep as u64),
            case["keep"].as_u64(),
            "{case}"
        );
        assert_eq!(
            plan.as_ref()
                .and_then(|plan| plan.supersedes.map(u64::from)),
            case["supersedes"].as_u64(),
            "{case}"
        );
        if let Some(plan) = plan {
            assert_eq!(roles[plan.keep as usize - 1], "user", "{case}");
        }
    }
}
