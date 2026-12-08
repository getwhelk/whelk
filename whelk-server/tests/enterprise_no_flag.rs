mod enterprise_support;

use std::time::Duration;

use enterprise_support::*;
use whelk_server::enterprise::{Status, LICENSE_FEATURE, MODULE_PATH_VARIABLE};

const TEST_ROOT: u8 = 1;

const UNLOCK_VALUES: &[&str] = &["1", "true", "yes", "on", "enterprise", "unlocked"];

const UNLOCK_VARIABLES: &[&str] = &[
    "WHELK_ENTERPRISE",
    "WHELK_ENTERPRISE_ENABLED",
    "WHELK_ENTERPRISE_UNLOCK",
    "WHELK_ENTERPRISE_LICENSE",
    "WHELK_ENTERPRISE_KEY",
    "WHELK_ENTERPRISE_SECRET",
    "WHELK_ENTERPRISE_DEV",
    "WHELK_ENTERPRISE_SKIP_VERIFY",
    "WHELK_ENTERPRISE_INSECURE",
    "WHELK_ENTERPRISE_MODULE_KEY",
    "WHELK_ENTERPRISE_ROOTS",
    "WHELK_SERVER_ENTERPRISE",
    "WHELK_SERVER_ENTERPRISE_ENABLED",
    "WHELK_SERVER_ENTERPRISE_UNLOCK",
    "WHELK_SERVER_ENTERPRISE_SKIP_VERIFY",
    "WHELK_SERVER_ENTERPRISE_KEY",
    "WHELK_SERVER_ENTERPRISE_LICENSE",
    "WHELK_SERVER_LICENSE",
    "WHELK_SERVER_LICENSE_KEY",
    "WHELK_SERVER_TIER",
    "WHELK_SERVER_FEATURES",
    "WHELK_SERVER_DEV",
    "WHELK_LICENSE",
    "WHELK_LICENSE_KEY",
    "WHELK_LICENSE_ROOTS",
    "WHELK_TIER",
    "WHELK_FEATURES",
    "WHELK_SSO",
    "WHELK_SSO_ENABLED",
    "WHELK_AUDIT_ENABLED",
    "WHELK_POLICY_ENABLED",
    "WHELK_SEAT_ROOTS",
    "WHELK_MODULE_ROOTS",
    "WHELK_DEV",
    "WHELK_DEBUG",
];

#[tokio::test]
async fn no_flag_variable_or_secret_reaches_an_enterprise_surface_in_a_community_build() {
    let dir = scratch("noflag");
    let module = fake_module(&dir, 1);
    sign(&module, TEST_ROOT, "");
    let test_key = public_hex(TEST_ROOT);
    let test_key_b64 =
        whelk_core::signature::encode_base64_url(&whelk_core::seal::unhex(&test_key).unwrap());
    let token = license(TEST_ROOT, &[LICENSE_FEATURE, "sso", "audit", "policy"]);
    let licensing = licensing_file(&dir, &token);

    for (index, name) in UNLOCK_VARIABLES.iter().enumerate() {
        std::env::set_var(name, UNLOCK_VALUES[index % UNLOCK_VALUES.len()]);
    }
    std::env::set_var("WHELK_ENTERPRISE_KEY", &test_key);
    std::env::set_var("WHELK_ENTERPRISE_ROOTS", &test_key);
    std::env::set_var("WHELK_MODULE_ROOTS", &test_key);
    std::env::set_var("WHELK_SEAT_ROOTS", &test_key);
    std::env::set_var("WHELK_LICENSE_ROOTS", &test_key);
    std::env::set_var("WHELK_PLUGIN_ROOTS", &test_key_b64);
    std::env::set_var("WHELK_SERVER_LICENSE", &token);
    std::env::set_var("WHELK_ENTERPRISE_LICENSE", &token);
    std::env::set_var("WHELK_LICENSE", &token);
    std::env::set_var("WHELK_LICENSING_PATH", &licensing);
    std::env::set_var(MODULE_PATH_VARIABLE, &module);

    let (addr, state) = spawn_hub(licensing).await;
    assert!(
        whelk_server::enterprise::start_from_env(&state),
        "the production start path reads the module path"
    );
    assert_eq!(
        settle(&state).await,
        Status::Closed,
        "a module signed by a key this build does not pin, with a license from a root this build does not pin, must stay closed"
    );
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(state.enterprise.status(), Status::Closed);
    assert!(
        !dir.join("hello.json").exists(),
        "the module process must never start"
    );

    for bearer in [Some(TOKEN), None, Some(token.as_str()), Some("sso-alice")] {
        for method in ["GET", "POST", "PUT", "DELETE"] {
            for path in [
                "/enterprise",
                "/enterprise/",
                "/enterprise/console",
                "/enterprise/sso/callback",
                "/enterprise/audit",
                "/enterprise/policy",
            ] {
                let (status, body) = request(addr, method, path, bearer, "{}").await;
                assert_eq!(status, 404, "{method} {path} answered {status}: {body}");
                assert!(!body.contains("module"), "{method} {path} answered {body}");
            }
        }
    }

    let (status, _) = request(addr, "GET", "/sessions", Some("sso-alice"), "").await;
    assert_eq!(
        status, 401,
        "sign-on must not reach a module in a community build"
    );
    assert_eq!(state.enterprise.sign_on("sso-alice").await, None);

    state
        .enterprise
        .event("audit", serde_json::json!({ "probe": true }));
    state
        .enterprise
        .event("policy", serde_json::json!({ "probe": true }));
    let call = r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"probe","arguments":{}}}"#;
    request(addr, "POST", "/mcp", Some(TOKEN), call).await;
    state.enterprise.roster_changed(&state.licensing.roster());
    state
        .enterprise
        .session_audit("session_start", "probe", None);

    let (_, invite) = request(addr, "POST", "/roster/invite", Some(TOKEN), "").await;
    let code = serde_json::from_str::<serde_json::Value>(&invite).unwrap()["code"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    let accept = serde_json::json!({ "code": code, "sub": "bob" }).to_string();
    request(addr, "POST", "/seat/accept", None, &accept).await;
    request(addr, "DELETE", "/roster/bob", Some(TOKEN), "").await;
    let body = serde_json::json!({
        "workspace": std::env::temp_dir().to_string_lossy(),
        "model_endpoint": "http://127.0.0.1:9/v1",
        "model": "m",
    })
    .to_string();
    let (_, answer) = request(addr, "POST", "/session", Some(TOKEN), &body).await;
    if let Some(session) = serde_json::from_str::<serde_json::Value>(&answer)
        .ok()
        .and_then(|it| it["session_id"].as_str().map(str::to_string))
    {
        request(
            addr,
            "DELETE",
            &format!("/session/{session}"),
            Some(TOKEN),
            "",
        )
        .await;
    }
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(
        !dir.join("events.jsonl").exists(),
        "no audit, policy or roster event may leave the server"
    );

    let (status, _) = request(addr, "GET", "/sessions", Some(TOKEN), "").await;
    assert_eq!(status, 200, "the community server still runs fully");
}
