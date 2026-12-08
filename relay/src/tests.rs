use std::cell::RefCell;

use futures_executor::block_on;
use p256::ecdsa::signature::Verifier;
use p256::ecdsa::{Signature, VerifyingKey};
use p256::pkcs8::DecodePrivateKey;
use serde_json::{json, Value};

use super::*;

const TOKEN: &str = "test-relay-token";
const TEST_ONLY_APNS_KEY: &str = "-----BEGIN PRIVATE KEY-----
MIGHAgEAMBMGByqGSM49AgEGCCqGSM49AwEHBG0wawIBAQQgHEhdNPzhv/yKcQuN
xV5oNUA7tnF/DG9yifQicHa9Ew2hRANCAAQYysxWmo2nLyiRLEupItxfh2UfO2kX
vKHAcExxPDnnAmGjGVWl3zVjitPlPt8K7ZB5AEBK43rQpbaBZgEpOaCg
-----END PRIVATE KEY-----";
const NOW: u64 = 1_760_000_000_000;

fn device() -> String {
    "a".repeat(64)
}

#[derive(Default)]
struct Recorder {
    sent: RefCell<Vec<Push>>,
    statuses: RefCell<Vec<(u16, Option<Value>)>>,
}

impl Apns for Recorder {
    async fn send(&self, push: Push) -> Result<Delivery, String> {
        self.sent.borrow_mut().push(push);
        let mut statuses = self.statuses.borrow_mut();
        let (status, reason) = if statuses.is_empty() {
            (200, None)
        } else {
            statuses.remove(0)
        };
        Ok(Delivery { status, reason })
    }
}

fn env() -> Config {
    Config {
        relay_token: Some(TOKEN.into()),
        apns_key_id: Some("KEYID12345".into()),
        apns_team_id: Some("TEAMID1234".into()),
        apns_topic: Some("app.whelk.Whelk".into()),
        apns_private_key: Some(TEST_ONLY_APNS_KEY.into()),
        apns_environment: Some("sandbox".into()),
    }
}

struct Harness {
    relay: RefCell<Relay>,
    apns: Recorder,
}

impl Harness {
    fn new() -> Self {
        Self {
            relay: RefCell::default(),
            apns: Recorder::default(),
        }
    }

    fn call(
        &self,
        method: &str,
        path: &str,
        authorization: Option<&str>,
        body: &str,
        config: &Config,
        now: u64,
    ) -> Reply {
        let request = Incoming {
            method,
            path,
            authorization,
            body: body.as_bytes(),
        };
        block_on(handle(&self.relay, &request, config, &self.apns, now)).expect("the relay answers")
    }

    fn wake(&self, body: Value, config: &Config) -> Reply {
        self.call(
            "POST",
            "/wake",
            Some(&format!("Bearer {TOKEN}")),
            &body.to_string(),
            config,
            NOW,
        )
    }

    fn sent(&self) -> usize {
        self.apns.sent.borrow().len()
    }
}

fn json_of(reply: &Reply) -> Value {
    serde_json::from_str(&reply.body).expect("the body is JSON")
}

#[test]
fn two_wakes_share_one_provider_token_and_a_stale_one_is_minted_again() {
    let harness = Harness::new();
    harness.wake(json!({"tokens": [device()]}), &env());
    harness.wake(json!({"tokens": [device()]}), &env());
    assert_eq!(harness.relay.borrow().apns.mints, 1);
    {
        let sent = harness.apns.sent.borrow();
        assert_eq!(sent[0].headers[0], sent[1].headers[0]);
    }
    harness.relay.borrow_mut().apns.minted_at = NOW - 51 * 60 * 1000;
    harness.wake(json!({"tokens": [device()]}), &env());
    assert_eq!(harness.relay.borrow().apns.mints, 2);
    let other = Config {
        apns_key_id: Some("OTHERKEY01".into()),
        ..env()
    };
    harness.wake(json!({"tokens": [device()]}), &other);
    assert_eq!(harness.relay.borrow().apns.mints, 3);
}

#[test]
fn the_provider_token_is_an_es256_jwt_that_the_key_verifies() {
    let harness = Harness::new();
    harness.wake(json!({"tokens": [device()]}), &env());
    let sent = harness.apns.sent.borrow();
    let bearer = sent[0].headers[0]
        .1
        .strip_prefix("bearer ")
        .expect("a bearer");
    let mut parts = bearer.split('.');
    let (header, claims, signature) = (
        parts.next().unwrap(),
        parts.next().unwrap(),
        parts.next().unwrap(),
    );
    let decode = |part: &str| URL_SAFE_NO_PAD.decode(part).expect("base64url");
    let header_json: Value = serde_json::from_slice(&decode(header)).expect("JSON");
    let claims_json: Value = serde_json::from_slice(&decode(claims)).expect("JSON");
    assert_eq!(header_json, json!({"alg": "ES256", "kid": "KEYID12345"}));
    assert_eq!(claims_json, json!({"iss": "TEAMID1234", "iat": NOW / 1000}));
    let key = SigningKey::from_pkcs8_der(&pem_to_bytes(TEST_ONLY_APNS_KEY).expect("PEM"))
        .expect("the test key");
    let signature = Signature::from_slice(&decode(signature)).expect("a raw r||s signature");
    VerifyingKey::from(&key)
        .verify(format!("{header}.{claims}").as_bytes(), &signature)
        .expect("the signature verifies");
}

#[test]
fn a_request_with_no_token_is_refused() {
    let harness = Harness::new();
    let reply = harness.call(
        "POST",
        "/wake",
        None,
        &json!({"tokens": [device()]}).to_string(),
        &env(),
        NOW,
    );
    assert_eq!(reply.status, 401);
    assert_eq!(harness.sent(), 0);
}

#[test]
fn a_token_that_is_a_prefix_of_the_real_one_or_longer_than_it_is_refused() {
    let harness = Harness::new();
    for offered in [
        format!("Bearer {}", &TOKEN[..TOKEN.len() - 1]),
        format!("Bearer {TOKEN}x"),
    ] {
        let reply = harness.call(
            "POST",
            "/wake",
            Some(&offered),
            &json!({"tokens": [device()]}).to_string(),
            &env(),
            NOW,
        );
        assert_eq!(reply.status, 401);
    }
    assert_eq!(harness.sent(), 0);
}

#[test]
fn a_request_with_the_wrong_token_is_refused() {
    let harness = Harness::new();
    let reply = harness.call(
        "POST",
        "/wake",
        Some("Bearer nope"),
        &json!({"tokens": [device()]}).to_string(),
        &env(),
        NOW,
    );
    assert_eq!(reply.status, 401);
    assert_eq!(harness.sent(), 0);
}

#[test]
fn any_request_is_refused_when_the_relay_itself_has_no_token_configured() {
    let harness = Harness::new();
    for token in [None, Some(String::new())] {
        let config = Config {
            relay_token: token,
            ..env()
        };
        assert_eq!(
            harness.wake(json!({"tokens": [device()]}), &config).status,
            401
        );
    }
    assert_eq!(harness.sent(), 0);
}

#[test]
fn a_method_other_than_post_and_a_path_other_than_wake_are_refused() {
    let harness = Harness::new();
    let auth = format!("Bearer {TOKEN}");
    assert_eq!(
        harness
            .call("GET", "/wake", Some(&auth), "", &env(), NOW)
            .status,
        405
    );
    assert_eq!(
        harness
            .call("POST", "/", Some(&auth), "", &env(), NOW)
            .status,
        404
    );
}

#[test]
fn a_body_that_is_not_json_and_one_with_no_usable_tokens_are_refused() {
    let harness = Harness::new();
    let auth = format!("Bearer {TOKEN}");
    assert_eq!(
        harness
            .call("POST", "/wake", Some(&auth), "{", &env(), NOW)
            .status,
        400
    );
    assert_eq!(harness.wake(json!({"tokens": []}), &env()).status, 400);
    assert_eq!(
        harness
            .wake(json!({"tokens": ["not-a-token"]}), &env())
            .status,
        400
    );
    assert_eq!(harness.wake(json!({"tokens": "aaaa"}), &env()).status, 400);
}

#[test]
fn a_wake_asking_for_more_devices_than_the_cap_is_refused_not_truncated() {
    let harness = Harness::new();
    let many: Vec<String> = (0..33).map(|i| format!("{i:b>64}")).collect();
    let reply = harness.wake(json!({"tokens": many}), &env());
    assert_eq!(reply.status, 400);
    assert!(json_of(&reply)["error"]
        .as_str()
        .expect("an error")
        .contains("32"));
    assert_eq!(harness.sent(), 0);
}

#[test]
fn a_wake_within_the_cap_reaches_every_device_it_names() {
    let harness = Harness::new();
    let tokens: Vec<String> = (0..3).map(|i| format!("{i:c>64}")).collect();
    let reply = harness.wake(json!({"tokens": tokens}), &env());
    assert_eq!(reply.status, 200);
    assert_eq!(harness.sent(), 3);
}

#[test]
fn the_push_carries_content_available_only_and_nothing_about_the_session() {
    let harness = Harness::new();
    harness.wake(json!({"tokens": [device()], "expires_in": 120}), &env());
    let sent = harness.apns.sent.borrow();
    assert_eq!(sent.len(), 1);
    let body: Value = serde_json::from_str(&sent[0].body).expect("JSON");
    assert_eq!(body["aps"]["content-available"], 1);
    assert!(body["aps"].get("alert").is_none());
    for leak in ["session", "workspace", "conversation", "host", "title"] {
        assert!(!sent[0].body.contains(leak));
    }
    let header = |name: &str| {
        sent[0]
            .headers
            .iter()
            .find(|(key, _)| *key == name)
            .map(|(_, v)| v.clone())
    };
    assert_eq!(
        header("apns-expiration"),
        Some(format!("{}", NOW / 1000 + 120))
    );
    assert_eq!(header("apns-push-type").as_deref(), Some("background"));
    assert_eq!(header("apns-priority").as_deref(), Some("5"));
    assert_eq!(header("apns-topic").as_deref(), Some("app.whelk.Whelk"));
}

#[test]
fn the_sandbox_host_is_used_when_the_environment_says_sandbox() {
    let harness = Harness::new();
    harness.wake(json!({"tokens": [device()]}), &env());
    assert!(harness.apns.sent.borrow()[0]
        .url
        .contains("api.sandbox.push.apple.com"));
}

#[test]
fn production_is_the_host_otherwise() {
    let harness = Harness::new();
    let config = Config {
        apns_environment: Some("production".into()),
        ..env()
    };
    harness.wake(json!({"tokens": [device()]}), &config);
    let url = harness.apns.sent.borrow()[0].url.clone();
    assert!(url.contains("api.push.apple.com"));
    assert!(!url.contains("sandbox"));
}

#[test]
fn a_caller_past_the_window_limit_is_refused() {
    let harness = Harness::new();
    let config = Config {
        relay_token: Some("noisy-token".into()),
        ..env()
    };
    let refused = (0..200)
        .filter(|_| {
            harness
                .call(
                    "POST",
                    "/wake",
                    Some("Bearer noisy-token"),
                    &json!({"tokens": [device()]}).to_string(),
                    &config,
                    NOW,
                )
                .status
                == 429
        })
        .count();
    assert!(refused > 0);
}

#[test]
fn an_ordinary_hub_is_never_refused() {
    let harness = Harness::new();
    let config = Config {
        relay_token: Some("quiet-token".into()),
        ..env()
    };
    for _ in 0..20 {
        let reply = harness.call(
            "POST",
            "/wake",
            Some("Bearer quiet-token"),
            &json!({"tokens": [device()]}).to_string(),
            &config,
            NOW,
        );
        assert_eq!(reply.status, 200);
    }
}

#[test]
fn the_summary_names_unregistered_devices_and_each_distinct_failure() {
    let harness = Harness::new();
    *harness.apns.statuses.borrow_mut() = vec![
        (200, None),
        (410, Some(json!("Unregistered"))),
        (400, Some(json!("BadDeviceToken"))),
        (400, Some(json!("BadDeviceToken"))),
        (500, None),
    ];
    let tokens: Vec<String> = (0..5).map(|i| format!("{i:d>64}")).collect();
    let reply = harness.wake(json!({"tokens": tokens}), &env());
    assert_eq!(
        reply.body,
        json!({"sent": 1, "unregistered": [tokens[1]], "failures": ["BadDeviceToken", "500"]})
            .to_string()
    );
}

#[test]
fn a_relay_with_no_apns_key_says_what_is_missing() {
    let harness = Harness::new();
    let config = Config {
        apns_private_key: None,
        ..env()
    };
    let reply = harness.wake(json!({"tokens": [device()]}), &config);
    assert_eq!(reply.status, 500);
    assert_eq!(
        json_of(&reply)["error"],
        "relay is not configured for APNs: APNS_KEY_ID, APNS_TEAM_ID, APNS_PRIVATE_KEY and APNS_TOPIC are required"
    );
}

#[test]
fn a_device_token_is_four_to_two_hundred_hex_digits() {
    assert!(is_device_token("abcd"));
    assert!(is_device_token(&"F".repeat(200)));
    assert!(!is_device_token("abc"));
    assert!(!is_device_token(&"a".repeat(201)));
    assert!(!is_device_token("zzzz"));
}

#[test]
fn a_secret_compares_whole_and_never_by_prefix() {
    assert!(same_secret("Bearer a", "Bearer a"));
    assert!(!same_secret("Bearer ", "Bearer a"));
    assert!(!same_secret("Bearer ab", "Bearer a"));
}
