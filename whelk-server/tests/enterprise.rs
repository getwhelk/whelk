mod enterprise_support;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use enterprise_support::*;
use whelk_server::enterprise::{
    absolute_install_path, admit_license, lapsed, roster_source, signature_path, verify_module,
    Lease, Refusal, Source, Status, Trust, LICENSE_FEATURE,
};
use whelk_server::lock::LockRecover;

const ROOT: u8 = 1;
const MODULE_KEY: u8 = 3;
const STRANGER: u8 = 7;

fn trust() -> Trust {
    Trust::with_keys(test_roots(ROOT), test_roots(MODULE_KEY))
}

fn source(dir: &std::path::Path, module: PathBuf, license: String) -> Source {
    Source {
        module,
        installed: dir.join("installed-module"),
        trust: trust(),
        license: Arc::new(move || Some(license.clone())),
        roster: Arc::new(Vec::new),
        recheck: Duration::from_secs(600),
        policy_interval: Duration::from_secs(600),
        lapse_interval: Duration::from_secs(600),
    }
}

async fn started(
    name: &str,
    version: u64,
    signer: u8,
    features: &[&str],
) -> (
    std::net::SocketAddr,
    Arc<whelk_server::http::AppState>,
    PathBuf,
) {
    let dir = scratch(name);
    let token = license(ROOT, features);
    let module = fake_module(&dir, version);
    sign(&module, signer, "");
    let (addr, state) = spawn_hub_trusting(licensing_file(&dir, &token), test_roots(ROOT)).await;
    state.enterprise.start(source(&dir, module, token));
    (addr, state, dir)
}

#[tokio::test]
async fn a_licensed_and_signed_module_loads_and_serves_every_surface() {
    let (addr, state, dir) = started("loads", 1, MODULE_KEY, &[LICENSE_FEATURE]).await;
    assert_eq!(settle(&state).await, Status::Running);

    let hello: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("hello.json")).unwrap()).unwrap();
    assert_eq!(hello["versions"], serde_json::json!([1]));
    assert_eq!(hello["license"]["org"], "acme");

    let (status, body) = request(addr, "GET", "/enterprise/console", Some(TOKEN), "").await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body, r#"{"from":"module"}"#);

    let (status, _) = request(addr, "GET", "/sessions", Some("sso-alice"), "").await;
    assert_eq!(
        status, 200,
        "a subject the module signs on, on the roster, is a seat"
    );
    let (status, _) = request(addr, "GET", "/sessions", Some("sso-carol"), "").await;
    assert_eq!(status, 401, "a subject with no seat is refused");
    let (status, _) = request(addr, "GET", "/sessions", Some("sso-bob"), "").await;
    assert_eq!(
        status, 401,
        "a credential the module does not sign on is refused"
    );

    let call = r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"no_such_tool","arguments":{}}}"#;
    request(addr, "POST", "/mcp", Some(TOKEN), call).await;
    state
        .enterprise
        .event("policy", serde_json::json!({ "decision": "reject" }));
    let mut events = String::new();
    for _ in 0..100 {
        events = std::fs::read_to_string(dir.join("events.jsonl")).unwrap_or_default();
        if events.lines().count() >= 2 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert!(events.contains(r#""kind":"audit""#), "{events}");
    assert!(events.contains(r#""tool":"no_such_tool""#), "{events}");
    assert!(events.contains(r#""kind":"policy""#), "{events}");
}

#[tokio::test]
async fn a_module_signed_by_another_key_is_refused() {
    let (addr, state, _) = started("badsig", 1, STRANGER, &[LICENSE_FEATURE]).await;
    assert_eq!(settle(&state).await, Status::Closed);
    let (status, _) = request(addr, "GET", "/enterprise/console", Some(TOKEN), "").await;
    assert_eq!(status, 404);
}

#[test]
fn a_module_changed_after_signing_or_unsigned_is_refused() {
    let dir = scratch("tampered");
    let module = fake_module(&dir, 1);
    sign(&module, MODULE_KEY, "");
    let trust = trust();
    let signature =
        std::fs::read_to_string(whelk_server::enterprise::signature_path(&module)).unwrap();
    let bytes = std::fs::read(&module).unwrap();
    assert_eq!(
        verify_module(&bytes, Some(&signature), &module, &trust),
        Ok(())
    );
    let mut tampered = bytes.clone();
    tampered.push(b'\n');
    assert!(matches!(
        verify_module(&tampered, Some(&signature), &module, &trust),
        Err(Refusal::SignatureRejected { .. })
    ));
    assert!(matches!(
        verify_module(&bytes, None, &module, &trust),
        Err(Refusal::Unsigned { .. })
    ));
    assert!(matches!(
        verify_module(
            &bytes,
            Some(&signature),
            &module,
            &Trust::with_keys(vec![], vec![])
        ),
        Err(Refusal::NoModuleKeyInBuild)
    ));
}

#[test]
fn a_module_that_xtask_module_sign_signed_passes_the_load_gate() {
    let fixture = PathBuf::from(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/module-signing/module.bin"
    ));
    let bytes = std::fs::read(&fixture).expect("the fixture module reads");
    let signature =
        std::fs::read_to_string(signature_path(&fixture)).expect("the fixture signature reads");
    let keyed = |kid: &str| {
        Trust::with_keys(
            test_roots(ROOT),
            vec![(kid.to_string(), public_hex(MODULE_KEY))],
        )
    };
    assert_eq!(
        verify_module(
            &bytes,
            Some(&signature),
            &fixture,
            &keyed("test-module-key")
        ),
        Ok(())
    );
    assert!(matches!(
        verify_module(&bytes, Some(&signature), &fixture, &keyed("another-key")),
        Err(Refusal::UnknownModuleKey { .. })
    ));
    assert_eq!(
        verify_module(&bytes, Some(&signature), &fixture, &Trust::pinned()),
        Err(Refusal::UnknownModuleKey {
            kid: "test-module-key".to_string()
        })
    );
}

#[tokio::test]
async fn a_license_without_the_feature_is_refused() {
    let (addr, state, _) = started("nofeature", 1, MODULE_KEY, &["teams"]).await;
    assert_eq!(settle(&state).await, Status::Closed);
    let (status, _) = request(addr, "GET", "/enterprise/console", Some(TOKEN), "").await;
    assert_eq!(status, 404);

    let trust = trust();
    assert!(matches!(
        admit_license(Some(&license(ROOT, &["teams"])), &trust, 1_000),
        Err(Refusal::FeatureNotLicensed { .. })
    ));
    assert!(matches!(
        admit_license(Some(&license(STRANGER, &[LICENSE_FEATURE])), &trust, 1_000),
        Err(Refusal::License(_))
    ));
    assert_eq!(admit_license(None, &trust, 1_000), Err(Refusal::NoLicense));
}

#[tokio::test]
async fn a_module_that_speaks_another_version_is_refused() {
    let (addr, state, dir) = started("version", 2, MODULE_KEY, &[LICENSE_FEATURE]).await;
    assert_eq!(settle(&state).await, Status::Closed);
    assert!(dir.join("hello.json").exists(), "the handshake ran");
    let (status, _) = request(addr, "GET", "/enterprise/console", Some(TOKEN), "").await;
    assert_eq!(status, 404);
}

#[tokio::test]
async fn a_module_that_dies_answers_503_and_is_restarted() {
    let (addr, state, _) = started("death", 1, MODULE_KEY, &[LICENSE_FEATURE]).await;
    assert_eq!(settle(&state).await, Status::Running);

    let (status, body) = request(addr, "GET", "/enterprise/die", Some(TOKEN), "").await;
    assert_eq!(status, 503, "{body}");
    assert!(wait_for(&state, Status::Down).await, "the death is noticed");
    let (status, body) = request(addr, "GET", "/enterprise/console", Some(TOKEN), "").await;
    assert_eq!(status, 503);
    assert!(body.contains("restarts it"), "{body}");

    assert!(
        wait_for(&state, Status::Running).await,
        "the module is restarted"
    );
    let (status, _) = request(addr, "GET", "/enterprise/console", Some(TOKEN), "").await;
    assert_eq!(status, 200);
}

#[test]
fn the_pinned_module_key_table_is_separate_from_the_license_root() {
    let roots = whelk_core::seat::root_public_keys();
    let modules = whelk_core::seat::module_public_keys();
    assert!(modules
        .iter()
        .all(|(_, key)| roots.iter().all(|(_, root)| root != key)));
    let dir = scratch("pinned");
    let module = fake_module(&dir, 1);
    sign(&module, ROOT, "");
    let signature = std::fs::read_to_string(signature_path(&module)).unwrap();
    let bytes = std::fs::read(&module).unwrap();
    assert!(
        matches!(
            verify_module(&bytes, Some(&signature), &module, &Trust::pinned()),
            Err(Refusal::SignatureRejected { .. })
        ),
        "the production build rejects a module that a test key signed"
    );
    assert!(matches!(
        verify_module(&bytes, Some(&signature), &module, &trust()),
        Err(Refusal::SignatureRejected { .. })
    ));
}

#[tokio::test]
async fn the_open_server_trusts_the_module_for_seat_liveness() {
    let (addr, state, _) = started("lease", 1, MODULE_KEY, &[LICENSE_FEATURE]).await;
    assert_eq!(settle(&state).await, Status::Running);
    let (status, _) = request(addr, "GET", "/sessions", Some("sso-alice"), "").await;
    assert_eq!(
        status, 200,
        "a subject the module signs on holds a seat and reaches its sessions"
    );
    let (status, _) = request(addr, "GET", "/sessions", Some("sso-dave"), "").await;
    assert_eq!(
        status, 401,
        "the module owns the roster, so a subject it refuses holds no seat, and the open server adds no seat check of its own"
    );
}

#[tokio::test]
async fn the_gate_is_checked_again_while_the_module_runs() {
    let dir = scratch("recheck");
    let token = license(ROOT, &[LICENSE_FEATURE]);
    let module = fake_module(&dir, 1);
    sign(&module, MODULE_KEY, "");
    let (addr, state) = spawn_hub_trusting(licensing_file(&dir, &token), test_roots(ROOT)).await;
    let current = Arc::new(std::sync::Mutex::new(token.clone()));
    let reader = current.clone();
    state.enterprise.start(Source {
        license: Arc::new(move || Some(reader.lock_recover().clone())),
        recheck: Duration::from_millis(100),
        ..source(&dir, module, token)
    });
    assert_eq!(settle(&state).await, Status::Running);
    *current.lock_recover() = license(ROOT, &["teams"]);
    assert!(
        wait_for(&state, Status::Closed).await,
        "a lost feature stops the module"
    );
    let (status, _) = request(addr, "GET", "/enterprise/console", Some(TOKEN), "").await;
    assert_eq!(status, 404);
}

#[tokio::test]
async fn sign_on_has_its_own_short_timeout() {
    let (addr, state, _) = started("slow", 1, MODULE_KEY, &[LICENSE_FEATURE]).await;
    assert_eq!(settle(&state).await, Status::Running);
    let asked = std::time::Instant::now();
    let (status, _) = request(addr, "GET", "/sessions", Some("sso-slow"), "").await;
    assert_eq!(status, 401);
    assert!(
        asked.elapsed() < Duration::from_secs(8),
        "{:?}",
        asked.elapsed()
    );
}

#[tokio::test]
async fn a_partner_grant_never_reaches_the_module() {
    let (addr, state, dir) = started("partner", 1, MODULE_KEY, &[LICENSE_FEATURE]).await;
    assert_eq!(settle(&state).await, Status::Running);
    let grant = state
        .licensing
        .mint_partner_grant(
            "acme-app",
            vec![],
            0,
            3_600,
            false,
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_secs() as i64,
        )
        .expect("a self-run server mints a device grant")
        .grant;
    request(addr, "GET", "/v1/models", Some(&grant), "").await;
    request(addr, "GET", "/sessions", Some("sso-bob"), "").await;
    let signons = dir.join("signons.jsonl");
    let mut asked = String::new();
    for _ in 0..500 {
        asked = std::fs::read_to_string(&signons).unwrap_or_default();
        if asked.contains("sso-bob") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(asked.contains("sso-bob"), "{asked}");
    assert!(!asked.contains(&grant), "{asked}");
}

#[test]
fn the_installed_copy_runs_from_an_absolute_path() {
    let path = absolute_install_path(std::path::Path::new("enterprise-module.verified")).unwrap();
    assert!(path.is_absolute());
}

#[tokio::test]
async fn events_to_a_module_that_does_not_read_are_bounded_and_dropped() {
    let dir = scratch("deaf");
    let token = license(ROOT, &[LICENSE_FEATURE]);
    let module = deaf_module(&dir);
    sign(&module, MODULE_KEY, "");
    let (_, state) = spawn_hub_trusting(licensing_file(&dir, &token), test_roots(ROOT)).await;
    state.enterprise.start(source(&dir, module, token));
    assert_eq!(settle(&state).await, Status::Running);
    let padding = "x".repeat(4096);
    for index in 0..2_000 {
        state.enterprise.event(
            "audit",
            serde_json::json!({ "index": index, "padding": padding }),
        );
        tokio::task::yield_now().await;
    }
    assert!(state.enterprise.dropped_events() > 0);
}

#[test]
fn no_shipped_build_can_inject_trust_roots() {
    let manifest = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml"))
        .expect("the manifest reads");
    let (before, dev) = manifest
        .split_once("[dev-dependencies]")
        .expect("the manifest names its dev-dependencies");
    let enabling: Vec<&str> = before
        .lines()
        .filter(|line| line.contains("test-roots") && !line.starts_with("test-roots = []"))
        .collect();
    assert!(
        enabling.is_empty(),
        "only the tests may enable test-roots: {enabling:?}"
    );
    assert!(!before.lines().any(|line| line.starts_with("default")));
    assert!(dev.contains(r#"features = ["test-roots"]"#));
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

fn roster_events(events: &str) -> Vec<serde_json::Value> {
    events
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .filter(|event| event["kind"] == "roster")
        .map(|event| event["event"]["roster"].clone())
        .collect()
}

async fn started_with_roster(
    name: &str,
    roster: serde_json::Value,
    lapse_interval: Duration,
) -> (
    std::net::SocketAddr,
    Arc<whelk_server::http::AppState>,
    PathBuf,
    String,
) {
    let dir = scratch(name);
    let token = license(ROOT, &[LICENSE_FEATURE]);
    let module = fake_module(&dir, 1);
    sign(&module, MODULE_KEY, "");
    let licensing = licensing_file_with_roster(&dir, &token, roster);
    let (addr, state) = spawn_hub_trusting(licensing, test_roots(ROOT)).await;
    state.enterprise.start(Source {
        roster: roster_source(&state),
        lapse_interval,
        ..source(&dir, module, token.clone())
    });
    (addr, state, dir, token)
}

#[tokio::test]
async fn the_hello_carries_the_license_token_and_the_seat_leases() {
    let lease_exp = now() + 3_600;
    let roster = serde_json::json!([
        { "seat_id": "s1", "sub": "alice", "added_at": 1, "lease_exp": lease_exp }
    ]);
    let (_, state, dir, token) =
        started_with_roster("hello-roster", roster, Duration::from_secs(600)).await;
    assert_eq!(settle(&state).await, Status::Running);
    let hello: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("hello.json")).unwrap()).unwrap();
    assert_eq!(hello["license_token"], token);
    assert_eq!(
        hello["roster"],
        serde_json::json!([{ "subject": "alice", "lease_exp": lease_exp }])
    );
    assert_eq!(hello["versions"], serde_json::json!([1]));
}

#[tokio::test]
async fn a_grant_a_renewal_and_a_revocation_each_send_the_roster() {
    let (addr, state, dir, _) = started_with_roster(
        "roster-events",
        serde_json::json!([]),
        Duration::from_secs(600),
    )
    .await;
    assert_eq!(settle(&state).await, Status::Running);

    let (status, invite) = request(addr, "POST", "/roster/invite", Some(TOKEN), "").await;
    assert_eq!(status, 200, "{invite}");
    let code = serde_json::from_str::<serde_json::Value>(&invite).unwrap()["code"]
        .as_str()
        .unwrap()
        .to_string();
    let accept = serde_json::json!({ "code": code, "sub": "bob" }).to_string();
    let (status, accepted) = request(addr, "POST", "/seat/accept", None, &accept).await;
    assert_eq!(status, 200, "{accepted}");
    let lease = serde_json::from_str::<serde_json::Value>(&accepted).unwrap()["lease"]
        .as_str()
        .unwrap()
        .to_string();
    let events = events_until(&dir, |events| !roster_events(events).is_empty()).await;
    let granted = roster_events(&events);
    assert_eq!(granted.len(), 1, "{events}");
    assert_eq!(granted[0][0]["subject"], "bob");
    let first_exp = granted[0][0]["lease_exp"].as_i64().unwrap();
    assert!(first_exp > now());

    let (status, renewed) = request(addr, "POST", "/seat/renew", Some(&lease), "").await;
    assert_eq!(status, 200, "{renewed}");
    let events = events_until(&dir, |events| roster_events(events).len() >= 2).await;
    let after_renewal = roster_events(&events);
    assert_eq!(after_renewal.len(), 2, "{events}");
    assert!(after_renewal[1][0]["lease_exp"].as_i64().unwrap() >= first_exp);

    let (status, removed) = request(addr, "DELETE", "/roster/bob", Some(TOKEN), "").await;
    assert_eq!(status, 200, "{removed}");
    let events = events_until(&dir, |events| roster_events(events).len() >= 3).await;
    let after_revocation = roster_events(&events);
    assert_eq!(after_revocation.len(), 3, "{events}");
    assert_eq!(after_revocation[2], serde_json::json!([]));
}

#[tokio::test]
async fn a_lease_that_lapses_sends_the_roster() {
    let lease_exp = now() - whelk_core::seat::LEASE_GRACE_SECONDS + 1;
    let roster = serde_json::json!([
        { "seat_id": "s1", "sub": "carol", "added_at": 1, "lease_exp": lease_exp }
    ]);
    let (_, state, dir, _) = started_with_roster("lapse", roster, Duration::from_millis(100)).await;
    assert_eq!(settle(&state).await, Status::Running);
    let events = events_until(&dir, |events| !roster_events(events).is_empty()).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    let events = std::fs::read_to_string(dir.join("events.jsonl")).unwrap_or(events);
    let sent = roster_events(&events);
    assert_eq!(sent.len(), 1, "one lapse sends one roster event: {events}");
    assert_eq!(sent[0][0]["subject"], "carol");
    assert_eq!(sent[0][0]["lease_exp"], lease_exp);
}

#[test]
fn a_lease_lapses_one_second_past_its_grace_edge() {
    let edge = 1_000 + whelk_core::seat::LEASE_GRACE_SECONDS;
    let roster = vec![
        Lease {
            subject: "alice".into(),
            lease_exp: 1_000,
        },
        Lease {
            subject: "legacy".into(),
            lease_exp: 0,
        },
    ];
    assert!(lapsed(&roster, edge).is_empty());
    assert_eq!(
        lapsed(&roster, edge + 1).into_iter().collect::<Vec<_>>(),
        vec!["alice".to_string()]
    );
}

#[tokio::test]
async fn a_work_session_start_and_end_send_an_audit_event() {
    let (addr, state, dir) = started("session-audit", 1, MODULE_KEY, &[LICENSE_FEATURE]).await;
    assert_eq!(settle(&state).await, Status::Running);
    let body = serde_json::json!({
        "workspace": std::env::temp_dir().to_string_lossy(),
        "model_endpoint": "http://127.0.0.1:9/v1",
        "model": "m",
    })
    .to_string();
    let (status, answer) = request(addr, "POST", "/session", Some(TOKEN), &body).await;
    assert_eq!(status, 200, "{answer}");
    let session = serde_json::from_str::<serde_json::Value>(&answer).unwrap()["session_id"]
        .as_str()
        .unwrap()
        .to_string();
    let (status, _) = request(
        addr,
        "DELETE",
        &format!("/session/{session}"),
        Some(TOKEN),
        "",
    )
    .await;
    assert_eq!(status, 200);
    let events = events_until(&dir, |events| events.contains("session_end")).await;
    let audits: Vec<serde_json::Value> = events
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .filter(|event| event["kind"] == "audit")
        .map(|event| event["event"].clone())
        .collect();
    assert_eq!(
        audits,
        vec![
            serde_json::json!({ "action": "session_start", "session": session, "caller": "operator" }),
            serde_json::json!({ "action": "session_end", "session": session, "caller": "operator" }),
        ],
        "{events}"
    );
}
