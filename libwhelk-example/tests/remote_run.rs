use serde_json::json;
use whelk_server_client::fake::{Answer, FakeHub};

fn fake_server() -> FakeHub {
    FakeHub::start(|seen| match (seen.method.as_str(), seen.route()) {
        ("GET", "/app") => Answer::ok(json!({ "protocol": whelk_server_client::PROTOCOL })),
        ("GET", "/v1/models") => Answer::ok(json!({
            "data": [ { "id": "whelk/qwen3-coder", "object": "model" } ],
        })),
        ("POST", "/session") => Answer::ok(json!({ "session_id": "ses_1" })),
        ("POST", "/session/ses_1/loop") => Answer::ok(json!({})),
        ("GET", "/session/ses_1/loop") => Answer::ok(json!({
            "active": false,
            "last_exit": "done",
            "prompt_tokens": 10,
            "completion_tokens": 20,
            "iterations": 3,
        })),
        ("GET", "/session/ses_1/diff") => Answer::ok(json!({
            "diff": "--- a/x\n+++ b/x\n",
            "reason": serde_json::Value::Null,
        })),
        ("DELETE", "/session/ses_1") => Answer::ok(json!({ "torn_down": true })),
        _ => Answer::Json(
            404,
            json!({ "error": format!("no fake route {}", seen.route()) }),
        ),
    })
}

#[test]
fn a_rust_consumer_discovers_models() {
    let hub = fake_server();
    let models = libwhelk_example::discover_models(hub.base_url(), None).expect("models");
    assert_eq!(models.len(), 1, "the one served route is a model");
    assert!(
        models[0].id.contains("qwen3-coder"),
        "the model keeps its id"
    );
    assert!(!models[0].cloud, "a local route is not a cloud route");
}

#[test]
fn a_rust_consumer_runs_a_remote_run_to_its_result() {
    let hub = fake_server();
    let config = json!({
        "git": { "remote": "https://example.test/repo.git", "base": "main", "branch": "feature/x" },
        "task": "Make the change.",
        "budget": { "max_iterations": 20 },
    });
    let result = libwhelk_example::run_to_result(hub.base_url(), None, &config).expect("result");
    assert_eq!(result.stop_reason, "done");
    assert_eq!(result.diff, "--- a/x\n+++ b/x\n");
    assert_eq!(result.prompt_tokens, 10);
    assert_eq!(result.completion_tokens, 20);
    assert_eq!(result.iterations, 3);
}
