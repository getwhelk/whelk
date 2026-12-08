mod enterprise_support;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use enterprise_support::*;
use whelk_core::approvals::ApprovalRung;
use whelk_core::managed_policy::{encode_signed_policy, mint_managed_policy, ManagedPolicyClaims};
use whelk_core::policy::TeamPolicy;
use whelk_server::enterprise::{Source, Status, Trust, LICENSE_FEATURE};
use whelk_server::managed_policy;

const ROOT: u8 = 1;
const MODULE_KEY: u8 = 3;
const SUB_KEY: u8 = 9;
const STRANGER: u8 = 7;

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

fn strict(allowlist: &[&str]) -> TeamPolicy {
    TeamPolicy {
        set_by: None,
        lock_servers: true,
        allow_cloud: false,
        connector_allowlist: Some(allowlist.iter().map(|it| it.to_string()).collect()),
        autonomy_ceiling: Some(ApprovalRung::Writes),
        retention_days: Some(30),
    }
}

fn signed(license_token: &str, signer: u8, iat: i64, policy: TeamPolicy) -> String {
    let claims = ManagedPolicyClaims {
        typ: whelk_core::managed_policy::MANAGED_POLICY_TYP.into(),
        org: "acme".into(),
        policy,
        iat,
        nbf: 0,
        exp: now() + 3_600,
    };
    encode_signed_policy(
        license_token,
        &mint_managed_policy(&seed_hex(signer), &claims).unwrap(),
    )
}

fn source(dir: &Path, module: PathBuf, license: String) -> Source {
    Source {
        module,
        installed: dir.join("installed-module"),
        trust: Trust::with_keys(test_roots(ROOT), test_roots(MODULE_KEY)),
        license: Arc::new(move || Some(license.clone())),
        roster: Arc::new(Vec::new),
        recheck: Duration::from_secs(600),
        policy_interval: Duration::from_millis(50),
        lapse_interval: Duration::from_secs(600),
    }
}

async fn until(check: impl Fn() -> bool) -> bool {
    for _ in 0..200 {
        if check() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    false
}

async fn settle_on(expected: Option<Vec<String>>) {
    for _ in 0..8 {
        tokio::time::sleep(Duration::from_millis(60)).await;
        assert_eq!(
            managed_policy::in_force().and_then(|it| it.connector_allowlist),
            expected
        );
    }
}

async fn post_session(addr: std::net::SocketAddr, endpoint: &str, policy: &str) -> String {
    let body = serde_json::json!({
        "workspace": std::env::temp_dir().to_string_lossy(),
        "model_endpoint": endpoint,
        "model": "m",
        "policy": policy,
    })
    .to_string();
    let (status, answer) = request(addr, "POST", "/session", Some(TOKEN), &body).await;
    assert_eq!(status, 200, "{answer}");
    let value: serde_json::Value = serde_json::from_str(&answer).unwrap();
    value["session_id"].as_str().unwrap().to_string()
}

#[tokio::test]
async fn a_signed_policy_from_the_module_is_enforced_by_the_server() {
    let dir = scratch("policy");
    let token = license(ROOT, &[LICENSE_FEATURE]);
    let module = fake_module(&dir, 1);
    sign(&module, MODULE_KEY, "");
    let (addr, state) = spawn_hub_trusting(licensing_file(&dir, &token), test_roots(ROOT)).await;

    state.enterprise.start(source(&dir, module, token.clone()));
    assert_eq!(settle(&state).await, Status::Running);
    settle_on(None).await;
    assert_eq!(
        managed_policy::in_force(),
        None,
        "a module that answers 404 sets no policy"
    );

    let first = now();
    serve_policy(&dir, &signed(&token, SUB_KEY, first, strict(&["github"])));
    assert!(
        until(|| managed_policy::in_force().is_some()).await,
        "the server fetches and adopts the signed policy"
    );
    let (status, body) = request(addr, "GET", "/enterprise/policy", Some(TOKEN), "").await;
    assert_eq!(status, 200);
    assert!(body.contains("\"license\""), "{body}");

    let (status, body) = request(
        addr,
        "POST",
        "/mcp",
        Some(TOKEN),
        r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"notion.search","arguments":{}}}"#,
    )
    .await;
    assert_eq!(status, 200);
    assert!(
        body.contains("does not allow the `notion` connector"),
        "the gateway refuses a connector outside the allowlist: {body}"
    );
    assert!(managed_policy::allows_connector("github"));
    assert!(!managed_policy::allows_connector("notion"));

    let capped = post_session(addr, "http://127.0.0.1:1/v1", "network_only").await;
    let session = state.sessions.get(&capped).unwrap();
    assert_eq!(session.policy(), ApprovalRung::NetworkOnly);
    assert_eq!(
        session.gated_policy(),
        ApprovalRung::Writes,
        "the gate reads the rung capped at the ceiling"
    );
    let strict_session = post_session(addr, "http://127.0.0.1:1/v1", "every_action").await;
    assert_eq!(
        state.sessions.get(&strict_session).unwrap().gated_policy(),
        ApprovalRung::EveryAction
    );

    let cloud = post_session(addr, "https://api.openai.com/v1", "writes").await;
    let (status, _) = request(
        addr,
        "POST",
        &format!("/session/{cloud}/message"),
        Some(TOKEN),
        r#"{"text":"hello"}"#,
    )
    .await;
    assert_eq!(status, 200);
    let cloud_session = state.sessions.get(&cloud).unwrap();
    assert!(
        until(|| said(&cloud_session).contains("turned off cloud models")).await,
        "a turn to a cloud endpoint is refused before it leaves the server: {}",
        said(&cloud_session)
    );
    assert_eq!(
        managed_policy::refuses_endpoint("http://127.0.0.1:1234/v1"),
        None,
        "a local endpoint still runs"
    );

    let logs = dir.join("sessions");
    std::fs::create_dir_all(&logs).unwrap();
    let store = whelk_server::session::SessionStore::new()
        .with_log_dir(whelk_server::session_log::SessionLogDir::at(&logs));
    let day = 86_400_000i64;
    let now_ms = now() * 1_000;
    for (id, at) in [("ses_old", now_ms - 31 * day), ("ses_new", now_ms - day)] {
        write_hosted(&logs, id, at);
    }
    let cutoff =
        whelk_core::policy::policy_retention_cutoff_ms(managed_policy::in_force().unwrap(), now_ms)
            .unwrap();
    assert_eq!(store.prune_past_window(cutoff), vec!["ses_old".to_string()]);
    assert!(logs.join("ses_new.meta.json").exists());
    assert!(!logs.join("ses_old.meta.json").exists());

    let mut token_chars: Vec<char> = signed(&token, SUB_KEY, first + 10, strict(&[]))
        .chars()
        .collect();
    let middle = token_chars.len() * 3 / 4;
    token_chars[middle] = if token_chars[middle] == 'A' { 'B' } else { 'A' };
    serve_policy(&dir, &token_chars.into_iter().collect::<String>());
    settle_on(Some(vec!["github".into()])).await;

    serve_policy(&dir, &signed(&token, STRANGER, first + 10, strict(&[])));
    settle_on(Some(vec!["github".into()])).await;

    serve_policy(&dir, &signed(&token, SUB_KEY, first - 10, strict(&[])));
    settle_on(Some(vec!["github".into()])).await;

    serve_policy(
        &dir,
        &signed(&token, SUB_KEY, first + 10, strict(&["slack"])),
    );
    assert!(
        until(
            || managed_policy::in_force().and_then(|it| it.connector_allowlist)
                == Some(vec!["slack".into()])
        )
        .await,
        "a newer signed policy replaces the held one"
    );
}

fn said(session: &whelk_server::session::Session) -> String {
    let events: Vec<_> = session
        .log_snapshot()
        .into_iter()
        .map(|logged| logged.event)
        .collect();
    serde_json::to_string(&events).unwrap()
}

fn write_hosted(logs: &Path, id: &str, at: i64) {
    let record = whelk_server::session_log::HostedRecord {
        id: id.into(),
        created_by: None,
        parent_id: None,
        child_tools: None,
        child_connectors: None,
        workspace: "/w".into(),
        model_endpoint: "http://x/v1".into(),
        proxied: false,
        model: "m".into(),
        system_prompt: None,
        policy: "writes".into(),
        created_at_ms: at,
        hosted_at_ms: at,
        acked_seq: -1,
        schedule: None,
        personal: false,
        agent: None,
        harness: None,
        share: None,
    };
    whelk_server::session_log::SessionLogDir::at(logs)
        .write_record(&record)
        .unwrap();
}
