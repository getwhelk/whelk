use std::rc::Rc;

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use ed25519_dalek::Verifier;
use futures_executor::block_on;
use futures_util::future::join;
use serde_json::{json, Value};

use super::*;
use crate::checkout::{parse_order, Order, Term};
use crate::license::{import_root_key, pre_auth, HEADER};
use crate::{Config, ENV_NAMES, LICENSES_FOR_SALE};

const SERVER_GATE: &str = include_str!("../../../whelk-server/src/enterprise.rs");
const WRANGLER: &str = include_str!("../../wrangler.jsonc");

fn order(body: &str, config: &Config, fake: &Fake) -> Reply {
    fetch(
        Call {
            method: "POST",
            path: "/checkout",
            body,
            ..Call::default()
        },
        config,
        fake,
    )
}

fn form_fields(form: &str) -> Vec<(String, String)> {
    form.split('&')
        .map(|pair| pair.split_once('=').expect("a key and a value"))
        .map(|(key, value)| (decode(key), decode(value)))
        .collect()
}

fn decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == b'%' {
            let pair = std::str::from_utf8(&bytes[at + 1..at + 3]).expect("ascii");
            out.push(u8::from_str_radix(pair, 16).expect("hex"));
            at += 3;
        } else {
            out.push(bytes[at]);
            at += 1;
        }
    }
    String::from_utf8(out).expect("utf-8")
}

fn field<'a>(fields: &'a [(String, String)], name: &str) -> Option<&'a str> {
    fields
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.as_str())
}

fn only_call(fake: &Fake) -> StripeCall {
    let calls = fake.stripe_calls.borrow();
    assert_eq!(calls.len(), 1);
    calls[0].clone()
}

#[test]
fn the_session_request_carries_the_seat_quantity_the_price_and_the_success_url() {
    let fake = Fake::default();
    let reply = order("seats=7&term=month", &keys(), &fake);
    assert_eq!(reply.status, 303);
    assert_eq!(reply.header("location"), Some(CHECKOUT_URL));
    let call = only_call(&fake);
    assert_eq!(call.path, "/v1/checkout/sessions");
    assert_eq!(call.secret_key, STRIPE_KEY);
    let fields = form_fields(&call.form);
    assert_eq!(field(&fields, "mode"), Some("subscription"));
    assert_eq!(field(&fields, "line_items[0][price]"), Some(PRICE_MONTH));
    assert_eq!(field(&fields, "line_items[0][quantity]"), Some("7"));
    assert_eq!(
        field(&fields, "success_url"),
        Some("https://account.getwhelk.com/setup?session_id={CHECKOUT_SESSION_ID}")
    );
    assert_eq!(
        field(&fields, "cancel_url"),
        Some("https://account.getwhelk.com/")
    );
    assert_eq!(field(&fields, "custom_fields[0][key]"), Some("team"));
}

#[test]
fn a_staging_checkout_returns_to_the_staging_origin() {
    let fake = Fake::default();
    let staging = "https://account.staging.example";
    fetch(
        Call {
            method: "POST",
            origin: staging,
            path: "/checkout",
            body: "seats=2&term=month",
            ..Call::default()
        },
        &keys(),
        &fake,
    );
    let fields = form_fields(&only_call(&fake).form);
    assert_eq!(
        field(&fields, "success_url"),
        Some("https://account.staging.example/setup?session_id={CHECKOUT_SESSION_ID}")
    );
    assert_eq!(
        field(&fields, "cancel_url"),
        Some("https://account.staging.example/")
    );
}

#[test]
fn a_yearly_order_uses_the_yearly_price() {
    let fake = Fake::default();
    order("seats=1&term=year", &keys(), &fake);
    let fields = form_fields(&only_call(&fake).form);
    assert_eq!(field(&fields, "line_items[0][price]"), Some(PRICE_YEAR));
    assert_eq!(field(&fields, "line_items[0][quantity]"), Some("1"));
}

#[test]
fn the_seat_count_is_the_only_quantity_and_one_seat_is_enough() {
    assert_eq!(
        parse_order(b"seats=1&term=month"),
        Some(Order {
            seats: 1,
            term: Term::Month
        })
    );
    assert_eq!(
        parse_order(b"term=year&seats=250"),
        Some(Order {
            seats: 250,
            term: Term::Year
        })
    );
    for refused in [
        "",
        "seats=0&term=month",
        "seats=-1&term=month",
        "seats=1.5&term=month",
        "seats=abc&term=month",
        "seats=1000000&term=month",
        "seats=5",
        "term=month",
        "seats=5&term=week",
        "seats=5&term=trial",
    ] {
        assert_eq!(parse_order(refused.as_bytes()), None, "{refused}");
    }
}

#[test]
fn a_bad_order_is_refused_with_a_page_and_never_reaches_stripe() {
    let fake = Fake::default();
    let reply = order("seats=0&term=month", &keys(), &fake);
    assert_eq!(reply.status, 400);
    assert!(reply.text().contains("Check the order"));
    assert!(fake.stripe_calls.borrow().is_empty());
}

#[test]
fn a_missing_price_or_key_refuses_before_any_call() {
    for config in [
        Config {
            stripe_secret_key: None,
            ..keys()
        },
        Config {
            stripe_price_month: Some(String::new()),
            ..keys()
        },
    ] {
        let fake = Fake::default();
        let reply = order("seats=3&term=month", &config, &fake);
        assert_eq!(reply.status, 503);
        assert!(reply.text().contains("nothing was charged"));
        assert!(fake.stripe_calls.borrow().is_empty());
    }
}

#[test]
fn a_stripe_failure_shows_a_page_that_says_nothing_was_charged() {
    for answer in [
        Ok((402, json!({"error": {"message": "x"}}).to_string())),
        Ok((
            200,
            json!({"url": "https://elsewhere.example/pay"}).to_string(),
        )),
        Err("network".to_string()),
    ] {
        let fake = Fake::default();
        *fake.stripe_answer.borrow_mut() = answer;
        let reply = order("seats=3&term=month", &keys(), &fake);
        assert_eq!(reply.status, 502);
        assert!(reply.header("location").is_none());
        let text = reply.text();
        assert!(text.contains("Payment did not start"));
        assert!(text.contains("nothing was charged"));
        assert!(!text.contains(STRIPE_KEY));
        assert!(fake
            .logs
            .borrow()
            .iter()
            .all(|line| !line.contains(STRIPE_KEY)));
    }
}

#[test]
fn with_the_switch_off_there_is_no_checkout_and_no_form() {
    let fake = Fake::default();
    assert_eq!(order("seats=3&term=month", &closed(), &fake).status, 404);
    assert!(fake.stripe_calls.borrow().is_empty());
    let page = fetch(Call::default(), &closed(), &fake).text();
    assert!(!page.contains("<form"));
}

#[test]
fn with_the_switch_on_the_root_page_offers_the_form_and_states_the_price() {
    let reply = fetch(Call::default(), &keys(), &Fake::default());
    assert_eq!(reply.status, 200);
    let text = reply.text();
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(flat.contains(r#"<form method="post" action="/checkout">"#));
    assert!(flat.contains("$25 per seat per month"));
    assert!(flat.contains("$250 per seat per year"));
    assert!(flat.contains("Grazier Ventures LLC"));
    assert!(flat.contains("issues and renews licenses"));
    assert!(flat.contains("holds no conversation and no part of your record"));
    assert!(!flat.contains('\u{2014}'));
    assert!(!flat.contains("<script"));
    assert!(!flat.to_lowercase().contains("teams"));
    let csp = reply.header("content-security-policy").unwrap();
    assert!(csp.contains("form-action 'self' https://checkout.stripe.com"));
    assert!(csp.contains("default-src 'none'"));
    assert!(csp.contains("frame-ancestors 'none'"));
    assert!(!csp.contains("script-src"));
}

#[test]
fn the_one_switch_is_licenses_for_sale() {
    assert_eq!(Config::from_env(|_| None).for_sale, LICENSES_FOR_SALE);
}

#[test]
fn every_env_name_the_worker_reads_is_named_in_the_wrangler_config() {
    let config = Config::from_env(|name| Some(format!("value of {name}")));
    assert_eq!(
        config.stripe_secret_key.as_deref(),
        Some("value of STRIPE_SECRET_KEY")
    );
    assert_eq!(
        config.stripe_price_month.as_deref(),
        Some("value of STRIPE_PRICE_MONTH")
    );
    assert_eq!(
        config.stripe_price_year.as_deref(),
        Some("value of STRIPE_PRICE_YEAR")
    );
    for name in ENV_NAMES {
        assert!(WRANGLER.contains(name), "{name} is not in wrangler.jsonc");
    }
}

fn server_gate_feature() -> String {
    let line = SERVER_GATE
        .lines()
        .find(|line| line.starts_with("pub const LICENSE_FEATURE: &str = "))
        .expect("whelk-server names the feature its load gate requires");
    line.split('"')
        .nth(1)
        .expect("a quoted feature")
        .to_string()
}

fn admitted_like_the_server_gate(token: &str) -> Result<Value, String> {
    let root = import_root_key(ROOT_KEY).map_err(|e| e.to_string())?;
    let body = token.strip_prefix(HEADER).ok_or("not a v4.public token")?;
    let bytes = URL_SAFE_NO_PAD.decode(body).map_err(|e| e.to_string())?;
    let (message, signature) = bytes.split_at(bytes.len() - 64);
    let signature = ed25519_dalek::Signature::from_slice(signature).map_err(|e| e.to_string())?;
    root.verifying_key()
        .verify(
            &pre_auth(&[HEADER.as_bytes(), message, b"", b""]),
            &signature,
        )
        .map_err(|_| "the signature does not verify against the root key")?;
    let claims: Value = serde_json::from_slice(message).map_err(|e| e.to_string())?;
    let nbf = claims["nbf"].as_i64().ok_or("no nbf")?;
    let exp = claims["exp"].as_i64().ok_or("no exp")?;
    if nbf != 0 && NOW < nbf {
        return Err("not yet valid".into());
    }
    if NOW > exp {
        return Err("expired".into());
    }
    let feature = server_gate_feature();
    let features = claims["features"].as_array().ok_or("no features")?;
    if !features.iter().any(|it| it == feature.as_str()) {
        return Err(format!("the license does not name the {feature} feature"));
    }
    Ok(claims)
}

#[test]
fn a_paid_checkout_issues_a_license_the_server_load_gate_admits() {
    let fake = Fake::default();
    deliver(&checkout(), &keys(), &fake);
    let reply = deliver(&invoice(), &keys(), &fake);
    assert_eq!(reply.json(), json!({"ok": true, "issued": 1, "seats": 5}));
    let token = sent_license(&fake.last_sent().expect("a license email"));
    let claims = admitted_like_the_server_gate(&token).expect("the load gate admits it");
    assert_eq!(server_gate_feature(), "enterprise");
    assert_eq!(claims["tier"], "enterprise");
    assert_eq!(claims["features"], json!(["enterprise"]));
    assert_eq!(claims["seats"], 5);
}

#[test]
fn a_license_without_the_enterprise_feature_is_refused_by_the_same_check() {
    let root = import_root_key(ROOT_KEY).unwrap();
    let token = crate::license::sign(
        &root,
        &json!({"org": "t_1", "tier": "teams", "seats": 5, "features": ["teams"],
                "sub_key": "ab".repeat(32), "iat": NOW, "nbf": 0, "exp": NOW + 100, "kid": ""}),
    );
    assert!(admitted_like_the_server_gate(&token)
        .expect_err("refused")
        .contains("enterprise"));
}

const SESSION: &str = "cs_test_a1B2c3D4e5F6g7H8i9J0";

#[test]
fn two_setup_loads_at_the_same_moment_show_the_code_once() {
    let fake = Fake {
        counters: Some(Rc::default()),
        ..Fake::default()
    };
    deliver(
        &completed_checkout("sub_1", "Acme", SESSION),
        &keys(),
        &fake,
    );
    let code = fake.get(&format!("pass:{SESSION}")).expect("a setup code");
    let path = format!("/setup?session_id={SESSION}");
    let config = keys();
    let load = || {
        fetch_async(
            Call {
                path: &path,
                ..Call::default()
            },
            &config,
            &fake,
        )
    };
    let (a, b) = block_on(join(load(), load()));
    let shown = [a.text(), b.text()]
        .iter()
        .filter(|page| page.contains(&code))
        .count();
    assert_eq!(shown, 1);
    assert!([a.text(), b.text()]
        .iter()
        .any(|page| page.contains("This setup code is gone")));
    assert!(!fake.has(&format!("pass:{SESSION}")));
}

#[test]
fn a_setup_load_before_the_code_exists_does_not_use_up_the_one_showing() {
    let fake = Fake {
        counters: Some(Rc::default()),
        ..Fake::default()
    };
    let path = format!("/setup?session_id={SESSION}");
    let early = get(&path, &fake).text();
    assert!(early.contains("This setup code is gone"));
    deliver(
        &completed_checkout("sub_1", "Acme", SESSION),
        &keys(),
        &fake,
    );
    let code = fake.get(&format!("pass:{SESSION}")).unwrap();
    assert!(get(&path, &fake).text().contains(&code));
}

fn first_invoice() -> String {
    paid_invoice(Invoice {
        billing_reason: "subscription_create",
        ..Invoice::default()
    })
}

#[test]
fn the_deferred_issue_obeys_the_switch_like_the_main_path() {
    let fake = Fake::default();
    pay(&first_invoice(), &keys(), &fake);
    assert!(fake.has("pending:sub_1"));
    let reply = deliver(&checkout(), &closed(), &fake);
    assert_eq!(
        reply.json(),
        json!({"ok": true, "issued": 0, "ignored": "license issue is off"})
    );
    assert!(fake.sent.borrow().is_empty());
    assert!(!fake.has("license:sub_1"));
    assert!(fake.has("pending:sub_1"));
    let line: Value = serde_json::from_str(&fake.logs.borrow()[0]).unwrap();
    assert_eq!(line["type"], "checkout.session.completed");
    assert_eq!(line["issued"], false);
}

#[test]
fn the_deferred_issue_refuses_without_a_signing_key_like_the_main_path() {
    let fake = Fake::default();
    pay(&first_invoice(), &keys(), &fake);
    let reply = deliver(
        &checkout(),
        &Config {
            root_key: None,
            ..keys()
        },
        &fake,
    );
    assert_eq!(
        (reply.status, reply.json()),
        (503, json!({"error": "no signing key"}))
    );
    assert!(fake.has("pending:sub_1"));
}

fn deliver_twice_at_once(body: &str, fake: &Fake) -> (Reply, Reply) {
    let config = keys();
    let signature = signed(body, SECRET, NOW);
    let one = || {
        fetch_async(
            Call {
                method: "POST",
                path: "/stripe/webhook",
                signature: Some(&signature),
                body,
                ..Call::default()
            },
            &config,
            fake,
        )
    };
    block_on(join(one(), one()))
}

fn racing_fake() -> Fake {
    Fake {
        counters: Some(Rc::default()),
        ..Fake::default()
    }
}

#[test]
fn two_checkout_deliveries_at_once_issue_the_deferred_license_once() {
    let fake = racing_fake();
    pay(&first_invoice(), &keys(), &fake);
    let (a, b) = deliver_twice_at_once(&checkout(), &fake);
    let issued = [a.json(), b.json()]
        .iter()
        .filter(|body| body["issued"] == 1)
        .count();
    assert_eq!(issued, 1);
    assert_eq!(fake.sent.borrow().len(), 1);
}

#[test]
fn two_checkout_deliveries_at_once_make_one_sub_key_that_the_setup_code_opens() {
    let fake = racing_fake();
    pay(&first_invoice(), &keys(), &fake);
    let (a, b) = deliver_twice_at_once(&checkout(), &fake);
    let statuses = [a.status, b.status];
    assert!(
        statuses.contains(&200) && statuses.contains(&503),
        "{statuses:?}"
    );

    let record = fake.record("sub_1");
    let code = fake.get("pass:cs_1").expect("one setup code");
    let sent = fake.last_sent().expect("the license email");
    let mailed = sent_envelope(&sent);
    assert_eq!(mailed, record["sub_key_envelope"].as_str().unwrap());
    let seed = crate::envelope::open_with_passphrase(&mailed, &code)
        .expect("the setup code opens the mailed envelope");
    let at_rest =
        crate::envelope::open_at_rest(record["sub_key_wrapped"].as_str().unwrap(), SUBKEY_WRAP)
            .expect("the wrapped copy opens");
    assert_eq!(seed, at_rest);
    let license = org_claims(&sent_license(&sent));
    assert_eq!(license["sub_key"], record["sub_key_public"]);
    assert_eq!(license["org"], record["team_id"]);
    assert_eq!(
        fake.get(&format!("pull:{}", record["pull_token"].as_str().unwrap()))
            .as_deref(),
        Some("sub_1")
    );
    let pulls = fake
        .store()
        .keys()
        .filter(|key| key.starts_with("pull:"))
        .count();
    assert_eq!(pulls, 1);
}

#[test]
fn the_retry_after_a_lost_race_keeps_the_one_sub_key() {
    let fake = racing_fake();
    deliver_twice_at_once(&checkout(), &fake);
    let first = fake.record("sub_1");
    let retry = deliver(&checkout(), &keys(), &fake);
    assert_eq!(retry.status, 200);
    let again = fake.record("sub_1");
    for field in [
        "sub_key_public",
        "sub_key_envelope",
        "team_id",
        "pull_token",
    ] {
        assert_eq!(again[field], first[field]);
    }
}
