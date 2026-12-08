use std::rc::Rc;

use futures_executor::block_on;
use futures_util::future::join;
use serde_json::{json, Value};

use super::*;
use crate::license::SIGNER_GRACE_DAYS;
use crate::Config;

const GRACE: i64 = SIGNER_GRACE_DAYS * 24 * 60 * 60;

fn base() -> Config {
    Config {
        for_sale: true,
        stripe_webhook_secret: Some(SECRET.into()),
        postal_address: Some(SENDABLE_ADDRESS.into()),
        ..Config::default()
    }
}

fn post(path: &str, body: &str, signature: Option<&str>, config: &Config, fake: &Fake) -> Reply {
    fetch(
        Call {
            method: "POST",
            path,
            body,
            signature,
            ..Call::default()
        },
        config,
        fake,
    )
}

fn sent_team(email: &crate::email::Email) -> String {
    email
        .subject
        .strip_prefix("Your Whelk Server Enterprise license for ")
        .unwrap_or("")
        .to_string()
}

fn cancel() -> String {
    json!({"id": "evt_cancel", "type": "customer.subscription.deleted", "data": {"object": {"id": "sub_1"}}}).to_string()
}

fn has_key(value: &Value, key: &str) -> bool {
    value.get(key).is_some()
}

#[test]
fn the_webhook_refuses_an_unsigned_request() {
    assert_eq!(
        post("/stripe/webhook", "{}", None, &base(), &Fake::default()).status,
        400
    );
}

#[test]
fn the_webhook_refuses_everything_when_the_secret_is_not_bound() {
    let body = r#"{"type":"invoice.paid"}"#;
    let signature = signed(body, SECRET, NOW);
    let reply = post(
        "/stripe/webhook",
        body,
        Some(&signature),
        &Config::default(),
        &Fake::default(),
    );
    assert_eq!(reply.status, 400);
}

#[test]
fn a_forgery_gets_400_rather_than_5xx_so_stripe_does_not_retry_it() {
    let reply = post(
        "/stripe/webhook",
        "{}",
        Some("t=1,v1=00"),
        &base(),
        &Fake::default(),
    );
    assert_eq!(reply.status, 400);
    assert_eq!(reply.json(), json!({"error": "signature"}));
}

#[test]
fn it_acknowledges_an_event_it_does_not_handle_rather_than_refusing_it() {
    let reply = deliver(
        r#"{"type":"customer.updated","data":{"object":{}}}"#,
        &base(),
        &Fake::default(),
    );
    assert_eq!(reply.status, 200);
    assert_eq!(
        reply.json(),
        json!({"ok": true, "ignored": "customer.updated"})
    );
}

#[test]
fn a_signed_body_that_is_not_json_is_refused() {
    let reply = deliver("{", &base(), &Fake::default());
    assert_eq!(
        (reply.status, reply.json()),
        (400, json!({"error": "not json"}))
    );
}

#[test]
fn checkout_records_the_team_name_and_issues_nothing_yet() {
    let fake = Fake::default();
    let reply = deliver(&checkout(), &keys(), &fake);
    assert_eq!(reply.status, 200);
    assert!(!has_key(&reply.json(), "seats"));
    assert_eq!(fake.record("sub_1")["team"], "Acme");
    assert!(fake.sent.borrow().is_empty());
}

#[test]
fn checkout_generates_and_stores_the_sub_key_public_wrapped_and_sealed() {
    let fake = Fake::default();
    deliver(&checkout(), &keys(), &fake);
    let record = fake.record("sub_1");
    let public = record["sub_key_public"].as_str().expect("a public half");
    assert!(public.len() == 64 && public.bytes().all(|b| b.is_ascii_hexdigit()));
    assert!(!record["sub_key_wrapped"]
        .as_str()
        .expect("wrapped")
        .is_empty());
    assert!(!record["sub_key_envelope"]
        .as_str()
        .expect("sealed")
        .is_empty());
    assert!(!record.to_string().contains("v4.public"));
}

#[test]
fn the_wrapped_and_sealed_copies_open_to_the_seed_of_the_public_half() {
    let fake = Fake::default();
    deliver(&checkout(), &keys(), &fake);
    let record = fake.record("sub_1");
    let seed =
        crate::envelope::open_at_rest(record["sub_key_wrapped"].as_str().unwrap(), SUBKEY_WRAP)
            .expect("it opens");
    let code = fake.get("pass:cs_1").expect("a setup code");
    let sealed =
        crate::envelope::open_with_passphrase(record["sub_key_envelope"].as_str().unwrap(), &code)
            .expect("it opens");
    assert_eq!(seed, sealed);
    let key = crate::license::import_seed(&seed).expect("a seed");
    assert_eq!(
        crate::text::hex(key.verifying_key().as_bytes()),
        record["sub_key_public"].as_str().unwrap()
    );
}

#[test]
fn a_second_checkout_event_does_not_rotate_the_sub_key() {
    let fake = Fake::default();
    deliver(&checkout(), &keys(), &fake);
    let first = fake.record("sub_1");
    deliver(&checkout(), &keys(), &fake);
    let again = fake.record("sub_1");
    for field in ["sub_key_public", "sub_key_wrapped", "sub_key_envelope"] {
        assert_eq!(again[field], first[field]);
    }
}

#[test]
fn checkout_refuses_without_the_wrap_secret_rather_than_storing_a_bare_key() {
    let fake = Fake::default();
    let config = Config {
        subkey_wrap: None,
        ..keys()
    };
    assert_eq!(deliver(&checkout(), &config, &fake).status, 503);
    assert!(!fake.has("sub_1"));
}

#[test]
fn two_deliveries_of_one_paid_invoice_at_once_mint_one_license() {
    let fake = Fake {
        counters: Some(Rc::default()),
        ..Fake::default()
    };
    deliver(&checkout(), &keys(), &fake);
    let config = keys();
    let body = invoice();
    let (a, b) = block_on(join(
        pay_async(&body, &config, &fake),
        pay_async(&body, &config, &fake),
    ));
    let duplicates = [a.json(), b.json()]
        .iter()
        .filter(|body| body["duplicate"] == true)
        .count();
    assert_eq!(duplicates, 1);
    assert_eq!(fake.sent.borrow().len(), 1);
}

#[test]
fn without_the_seat_counter_the_kv_mark_still_refuses_a_later_duplicate() {
    let fake = Fake::default();
    deliver(&checkout(), &keys(), &fake);
    pay(&invoice(), &keys(), &fake);
    assert_eq!(
        pay(&invoice(), &keys(), &fake).json(),
        json!({"ok": true, "duplicate": true})
    );
}

#[test]
fn a_delivery_whose_issue_failed_does_not_block_the_retry() {
    let fake = Fake {
        counters: Some(Rc::default()),
        ..Fake::default()
    };
    deliver(&checkout(), &keys(), &fake);
    let failed = pay(
        &invoice(),
        &Config {
            root_key: None,
            ..keys()
        },
        &fake,
    );
    assert_eq!(failed.status, 503);
    let retried = pay(&invoice(), &keys(), &fake);
    assert_eq!(retried.status, 200);
    assert!(!has_key(&retried.json(), "duplicate"));
}

fn bought_and_paid() -> (Fake, Reply) {
    let fake = Fake::default();
    deliver(&checkout(), &keys(), &fake);
    let reply = pay(&invoice(), &keys(), &fake);
    (fake, reply)
}

#[test]
fn one_license_is_issued_and_delivered_and_it_names_5_seats() {
    let (fake, reply) = bought_and_paid();
    assert_eq!(reply.status, 200);
    assert_eq!(reply.json(), json!({"ok": true, "issued": 1, "seats": 5}));
    let sent = fake.last_sent().expect("a message");
    assert_eq!(sent_seats(&sent), 5);
    assert_eq!(sent.to, "ada@example.com");
    assert_eq!(sent_team(&sent), "Acme");
}

#[test]
fn the_delivery_carries_the_org_license_and_the_sealed_team_key() {
    let (fake, _) = bought_and_paid();
    let sent = fake.last_sent().expect("a message");
    assert!(sent_license(&sent).starts_with("v4.public."));
    assert_eq!(
        sent_envelope(&sent),
        fake.record("sub_1")["sub_key_envelope"].as_str().unwrap()
    );
}

#[test]
fn the_org_license_decodes_to_the_team_id_the_seats_and_the_sub_key() {
    let (fake, _) = bought_and_paid();
    let record = fake.record("sub_1");
    let claims = org_claims(&sent_license(&fake.last_sent().unwrap()));
    assert_eq!(claims["org"], record["team_id"]);
    assert_eq!(claims["seats"], 5);
    assert_eq!(claims["sub_key"], record["sub_key_public"]);
    assert_eq!(claims["tier"], "enterprise");
    assert_eq!(claims["features"], json!(["enterprise"]));
}

#[test]
fn the_expiry_is_the_paid_period_plus_the_signer_grace() {
    let (fake, _) = bought_and_paid();
    let claims = org_claims(&sent_license(&fake.last_sent().unwrap()));
    assert_eq!(claims["exp"], 2_000_000_000 + GRACE);
    assert_eq!(claims["iat"], NOW);
}

#[test]
fn the_root_kid_is_stamped_into_the_license_when_it_is_set() {
    let fake = Fake::default();
    deliver(&checkout(), &keys(), &fake);
    let config = Config {
        root_kid: Some("2026-09".into()),
        ..keys()
    };
    pay(&invoice(), &config, &fake);
    assert_eq!(
        org_claims(&sent_license(&fake.last_sent().unwrap()))["kid"],
        "2026-09"
    );
}

#[test]
fn the_license_carries_the_team_name_not_the_name_on_the_card() {
    let fake = Fake::default();
    deliver(&checkout(), &keys(), &fake);
    pay(
        &paid_invoice(Invoice {
            customer_name: "Ada Lovelace",
            ..Invoice::default()
        }),
        &keys(),
        &fake,
    );
    assert_eq!(sent_team(&fake.last_sent().unwrap()), "Acme");
}

#[test]
fn it_reads_the_subscription_from_the_pre_basil_field_too() {
    let fake = Fake::default();
    deliver(
        &completed_checkout("sub_old", "Acme", "cs_old"),
        &keys(),
        &fake,
    );
    let reply = pay(
        &paid_invoice(Invoice {
            subscription: "sub_old",
            legacy_subscription_field: true,
            ..Invoice::default()
        }),
        &keys(),
        &fake,
    );
    assert_eq!(reply.status, 200);
    assert_eq!(fake.record("sub_old")["seats"], 5);
}

#[test]
fn it_asks_to_be_retried_when_the_signing_key_is_missing() {
    let body = json!({"type": "invoice.paid", "data": {"object": {"subscription": "sub_2", "quantity": 5}}}).to_string();
    assert_eq!(pay(&body, &base(), &Fake::default()).status, 503);
}

#[test]
fn an_event_with_no_seat_count_is_refused() {
    let fake = Fake::default();
    deliver(&checkout(), &keys(), &fake);
    let body = paid_invoice(Invoice {
        seats: 0,
        ..Invoice::default()
    });
    assert_eq!(
        pay(&body, &keys(), &fake).json(),
        json!({"error": "no seat count in the event"})
    );
}

#[test]
fn the_duplicate_is_acknowledged_not_re_issued() {
    let fake = Fake::default();
    deliver(&checkout(), &keys(), &fake);
    let first = pay(&invoice(), &keys(), &fake);
    assert_eq!(first.json()["seats"], 5);
    let again = pay(&invoice(), &keys(), &fake);
    assert_eq!(again.status, 200);
    assert_eq!(again.json(), json!({"ok": true, "duplicate": true}));
}

#[test]
fn a_different_invoice_on_the_same_subscription_re_issues() {
    let fake = Fake::default();
    deliver(&checkout(), &keys(), &fake);
    pay(
        &paid_invoice(Invoice {
            id: "evt_first",
            ..Invoice::default()
        }),
        &keys(),
        &fake,
    );
    let renewal = pay(
        &paid_invoice(Invoice {
            id: "evt_renewal",
            ..Invoice::default()
        }),
        &keys(),
        &fake,
    );
    assert_eq!(renewal.json()["seats"], 5);
}

#[test]
fn a_renewal_for_more_seats_mints_a_license_for_that_many() {
    let fake = Fake::default();
    deliver(&checkout(), &keys(), &fake);
    pay(
        &paid_invoice(Invoice {
            id: "evt_first",
            seats: 5,
            ..Invoice::default()
        }),
        &keys(),
        &fake,
    );
    let reply = pay(
        &paid_invoice(Invoice {
            id: "evt_grown",
            seats: 10,
            ..Invoice::default()
        }),
        &keys(),
        &fake,
    );
    assert_eq!(reply.json()["seats"], 10);
    let sent = fake.last_sent().unwrap();
    assert_eq!(sent_seats(&sent), 10);
    assert_eq!(org_claims(&sent_license(&sent))["seats"], 10);
    assert_eq!(fake.record("sub_1")["seats"], 10);
}

#[test]
fn the_invoice_arriving_first_defers_instead_of_guessing() {
    let fake = Fake::default();
    let early = pay(
        &paid_invoice(Invoice {
            billing_reason: "subscription_create",
            ..Invoice::default()
        }),
        &keys(),
        &fake,
    );
    assert_eq!(early.status, 200);
    let body = early.json();
    assert!(!has_key(&body, "seats"));
    assert!(crate::text::truthy(body.get("deferred")));
    assert!(fake.sent.borrow().is_empty(), "deferring must not send");
    assert!(fake.has("pending:sub_1"));

    let late = deliver(&checkout(), &keys(), &fake);
    assert_eq!(late.json(), json!({"ok": true, "issued": 1, "seats": 5}));
    let sent = fake
        .last_sent()
        .expect("the deferred issue dropped its token");
    assert!(sent_license(&sent).starts_with("v4.public."));
    assert_eq!(sent_seats(&sent), 5);
    assert_eq!(sent_team(&sent), "Acme");
    assert!(!fake.has("pending:sub_1"));
}

#[test]
fn a_redelivered_invoice_after_the_checkout_does_not_issue_again() {
    let fake = Fake::default();
    let invoice = paid_invoice(Invoice {
        billing_reason: "subscription_create",
        ..Invoice::default()
    });
    pay(&invoice, &keys(), &fake);
    assert_eq!(deliver(&checkout(), &keys(), &fake).json()["seats"], 5);
    assert_eq!(pay(&invoice, &keys(), &fake).json()["duplicate"], true);
}

#[test]
fn checkout_first_still_issues_once_not_twice() {
    let fake = Fake::default();
    let first = deliver(&checkout(), &keys(), &fake);
    assert!(!has_key(&first.json(), "seats"));
    let second = pay(
        &paid_invoice(Invoice {
            billing_reason: "subscription_create",
            ..Invoice::default()
        }),
        &keys(),
        &fake,
    );
    assert_eq!(second.json()["seats"], 5);
    assert_eq!(fake.sent.borrow().len(), 1);
}

#[test]
fn a_failed_deferred_send_keeps_pending_so_the_retry_still_works() {
    let fake = Fake::default();
    fake.email_fails.set(true);
    pay(
        &paid_invoice(Invoice {
            billing_reason: "subscription_create",
            ..Invoice::default()
        }),
        &keys(),
        &fake,
    );
    let failed = deliver(&checkout(), &keys(), &fake);
    assert_eq!(failed.status, 503);
    assert_eq!(
        failed.json(),
        json!({"error": "could not send the license"})
    );
    assert!(fake.has("pending:sub_1"));
    fake.email_fails.set(false);
    let retry = deliver(&checkout(), &keys(), &fake);
    assert_eq!(retry.json()["seats"], 5);
    assert!(!fake.has("pending:sub_1"));
}

#[test]
fn the_deferred_issue_refuses_when_nothing_can_deliver() {
    let fake = Fake::default();
    pay(
        &paid_invoice(Invoice {
            billing_reason: "subscription_create",
            ..Invoice::default()
        }),
        &keys(),
        &fake,
    );
    let unbound = Fake {
        kv: fake.kv,
        email: false,
        ..Fake::default()
    };
    let reply = deliver(&checkout(), &keys(), &unbound);
    assert_eq!(reply.status, 503);
    assert!(unbound.has("pending:sub_1"));
}

#[test]
fn a_paid_invoice_is_retried_rather_than_issued_into_nowhere() {
    let fake = Fake::default();
    deliver(&checkout(), &keys(), &fake);
    let unbound = Fake {
        kv: fake.kv,
        email: false,
        ..Fake::default()
    };
    assert_eq!(pay(&invoice(), &keys(), &unbound).status, 503);
}

#[test]
fn cancellation_forgets_the_record_its_team_id_pull_token_license_and_pending_row() {
    let fake = Fake::with(&[
        (
            "sub_1",
            &json!({"team": "Acme", "team_id": "t_abc", "seats": 5, "pull_token": "pt_1"})
                .to_string(),
        ),
        ("team:t_abc", "sub_1"),
        ("pull:pt_1", "sub_1"),
        ("license:sub_1", "signed.license.token"),
        ("pending:sub_1", r#"{"to":"a@b.c"}"#),
    ]);
    assert_eq!(
        deliver(&cancel(), &base(), &fake).json(),
        json!({"ok": true})
    );
    for gone in [
        "sub_1",
        "team:t_abc",
        "pull:pt_1",
        "license:sub_1",
        "pending:sub_1",
    ] {
        assert!(!fake.has(gone), "{gone} survived");
    }
    assert_eq!(fake.get("deleted:sub_1"), Some(NOW.to_string()));
}

#[test]
fn a_late_checkout_cannot_resurrect_a_cancelled_subscription() {
    let fake = Fake::default();
    deliver(&cancel(), &keys(), &fake);
    let reply = deliver(&checkout(), &keys(), &fake);
    assert_eq!(reply.json()["ignored"], "subscription cancelled");
    assert!(!fake.has("sub_1"));
    assert!(!fake.has("pending:sub_1"));
}

#[test]
fn a_late_paid_invoice_cannot_re_arm_a_cancelled_subscription() {
    let fake = Fake::default();
    deliver(&cancel(), &keys(), &fake);
    let reply = pay(&invoice(), &keys(), &fake);
    assert_eq!(reply.json()["ignored"], "subscription cancelled");
    assert!(!fake.has("pending:sub_1"));
    assert!(!fake.has("license:sub_1"));
}

#[test]
fn a_late_payment_failed_after_cancellation_warns_nobody() {
    let fake = Fake::default();
    deliver(&cancel(), &keys(), &fake);
    let body = json!({
        "id": "evt_failed",
        "type": "invoice.payment_failed",
        "data": {"object": {
            "object": "invoice",
            "parent": {"subscription_details": {"subscription": "sub_1"}},
            "customer_name": "Ada Lovelace",
            "customer_email": "ada@example.com",
            "next_payment_attempt": 1_950_000_000,
            "lines": {"data": [{"period": {"start": 1_900_000_000}}]},
        }},
    });
    let reply = deliver(&body.to_string(), &keys(), &fake);
    assert_eq!(
        reply.json(),
        json!({"ok": true, "ignored": "subscription cancelled"})
    );
    assert!(fake.sent.borrow().is_empty());
}

#[test]
fn post_invite_is_not_found() {
    let reply = post(
        "/invite",
        r#"{"license":"x","email":"a@b.c"}"#,
        None,
        &keys(),
        &Fake::default(),
    );
    assert_eq!(reply.status, 404);
}

#[test]
fn get_invite_is_not_found() {
    assert_eq!(get("/invite", &Fake::default()).status, 404);
}

#[test]
fn health_says_nothing_about_which_secrets_are_bound() {
    let reply = fetch(
        Call {
            path: "/health",
            ..Call::default()
        },
        &keys(),
        &Fake::default(),
    );
    assert_eq!(reply.status, 200);
    for leak in ["STRIPE", "WHELK_ROOT", "whsec", "sk_"] {
        assert!(!reply.text().contains(leak));
    }
}

#[test]
fn health_answers_any_method() {
    let reply = post("/health", "", None, &Config::default(), &Fake::default());
    assert_eq!((reply.status, reply.json()), (200, json!({"ok": true})));
}

#[test]
fn nothing_else_is_served() {
    for path in [
        "/admin",
        "/seats",
        "/buy",
        "/checkout",
        "/done",
        "/../etc/passwd",
    ] {
        let reply = get(path, &Fake::default());
        assert_eq!(reply.status, 404);
        assert_eq!(reply.json(), json!({"error": "not found"}));
    }
}

#[test]
fn responses_are_not_cacheable() {
    let reply = get("/health", &Fake::default());
    assert_eq!(reply.header("cache-control"), Some("no-store"));
    assert_eq!(reply.header("x-content-type-options"), Some("nosniff"));
    assert_eq!(reply.header("referrer-policy"), Some("no-referrer"));
}

#[test]
fn the_account_page_is_the_only_page_this_origin_serves() {
    let reply = get("/", &Fake::default());
    assert_eq!(reply.status, 200);
    assert!(reply.header("content-type").unwrap().contains("text/html"));
    for path in ["/health", "/nope"] {
        assert!(get(path, &Fake::default())
            .header("content-type")
            .unwrap()
            .contains("application/json"));
    }
}

#[test]
fn with_nothing_for_sale_a_post_to_checkout_is_not_found() {
    assert_eq!(
        post(
            "/checkout",
            "seats=5&term=month",
            None,
            &closed(),
            &Fake::default()
        )
        .status,
        404
    );
}

#[test]
fn the_account_page_quotes_the_seat_price_and_no_other() {
    let body = get("/", &Fake::default()).text();
    let text = body.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(text.contains("$25 per seat per month, or $250 per seat per year"));
    assert!(text.contains("No seat minimum, no volume tiers, no trial"));
    assert!(text.contains("free for personal use"));
    let prices: Vec<&str> = body
        .split('$')
        .skip(1)
        .map(|rest| {
            rest.split(|c: char| !c.is_ascii_digit())
                .next()
                .unwrap_or("")
        })
        .filter(|digits| !digits.is_empty())
        .collect();
    assert_eq!(prices, ["25", "250"]);
    assert!(!body.contains("<script"));
}

#[test]
fn the_account_page_says_what_the_account_is_for_and_what_it_is_not_for() {
    let body = get("/", &Fake::default()).text();
    let text = body.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(text.contains("sells seats, and it issues and renews licenses"));
    assert!(text.contains("holds no conversation and no part of your record"));
}

#[test]
fn the_account_page_runs_no_script_and_cannot_be_framed() {
    let reply = get("/", &Fake::default());
    assert_eq!(reply.header("cache-control"), Some("no-store"));
    let csp = reply.header("content-security-policy").unwrap();
    assert!(csp.contains("frame-ancestors 'none'"));
    assert!(csp.contains("default-src 'none'"));
    assert!(!csp.contains("script-src"));
    assert!(!csp.contains("connect-src"));
}

fn no_we(body: &str) -> bool {
    !body
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric() && c != '_')
        .any(|word| word == "we")
}

#[test]
fn the_account_page_copy_keeps_the_voice() {
    let body = get("/", &Fake::default()).text();
    assert!(!body.contains('\u{2014}'));
    assert!(no_we(&body));
}

fn failed_invoice(email: bool) -> String {
    let mut object = json!({
        "object": "invoice",
        "id": "in_2",
        "customer_name": "Ada Lovelace",
        "next_payment_attempt": 1_800_000_000,
        "parent": {"subscription_details": {"subscription": "sub_1"}},
        "lines": {"data": [{"quantity": 5, "period": {"start": 1, "end": 1_900_000_000}}]},
    });
    if email {
        object["customer_email"] = json!("ada@example.com");
    }
    json!({"id": "evt_failed", "type": "invoice.payment_failed", "data": {"object": object}})
        .to_string()
}

#[test]
fn a_failed_payment_emails_the_payer_and_says_so() {
    let fake = Fake::with(&[("sub_1", r#"{"team":"Acme","seats":5}"#)]);
    let reply = deliver(&failed_invoice(true), &base(), &fake);
    assert_eq!(reply.json(), json!({"ok": true, "warned": true}));
    let sent = fake.last_sent().unwrap();
    assert_eq!(sent.to, "ada@example.com");
    assert!(sent.subject.contains("Acme"));
}

#[test]
fn a_failed_payment_with_no_team_on_record_names_the_customer() {
    let fake = Fake::default();
    deliver(&failed_invoice(true), &base(), &fake);
    assert!(fake.last_sent().unwrap().subject.contains("Ada Lovelace"));
}

#[test]
fn a_provider_failure_on_a_warning_is_acknowledged_not_retried() {
    let fake = Fake::default();
    fake.email_fails.set(true);
    let reply = deliver(&failed_invoice(true), &base(), &fake);
    assert_eq!(reply.status, 200);
    assert_eq!(reply.json(), json!({"ok": true, "warned": false}));
}

#[test]
fn an_invoice_with_no_address_is_ignored_rather_than_failed() {
    let reply = deliver(&failed_invoice(false), &base(), &Fake::default());
    assert_eq!(
        reply.json(),
        json!({"ok": true, "ignored": "no address on the invoice"})
    );
}

const PAID_END: i64 = 1_800_000_000;
const UNPAID_END: i64 = 1_802_592_000;

fn renewal_failure(billing_reason: &str) -> String {
    json!({
        "id": "evt_failed_renewal",
        "type": "invoice.payment_failed",
        "data": {"object": {
            "object": "invoice",
            "billing_reason": billing_reason,
            "customer_email": "ada@example.com",
            "next_payment_attempt": 1_800_100_000,
            "parent": {"subscription_details": {"subscription": "sub_1"}},
            "lines": {"data": [{"quantity": 5, "period": {"start": PAID_END, "end": UNPAID_END}}]},
        }},
    })
    .to_string()
}

fn day(seconds: i64) -> String {
    crate::text::iso_day(seconds as f64).expect("in range")
}

#[test]
fn dunning_quotes_the_paid_periods_end_plus_the_grace() {
    let fake = Fake::with(&[("sub_1", r#"{"team":"Acme","seats":5}"#)]);
    deliver(&renewal_failure("subscription_cycle"), &base(), &fake);
    assert!(fake
        .last_sent()
        .unwrap()
        .text
        .contains(&day(PAID_END + GRACE)));
}

#[test]
fn dunning_never_quotes_the_unpaid_periods_end() {
    let fake = Fake::with(&[("sub_1", r#"{"team":"Acme","seats":5}"#)]);
    deliver(&renewal_failure("subscription_cycle"), &base(), &fake);
    assert!(!fake.last_sent().unwrap().text.contains(&day(UNPAID_END)));
}

#[test]
fn a_first_invoice_claims_no_end_date_because_none_was_issued() {
    let fake = Fake::default();
    deliver(&renewal_failure("subscription_create"), &base(), &fake);
    let text = fake.last_sent().unwrap().text;
    assert!(text.contains("until its term ends"));
    assert!(!text.contains(&day(PAID_END + GRACE)));
}

fn license_request(token: Option<&str>, fake: &Fake) -> Reply {
    let authorization = token.map(|token| format!("Bearer {token}"));
    fetch(
        Call {
            path: "/license",
            authorization: authorization.as_deref(),
            ..Call::default()
        },
        &Config::default(),
        fake,
    )
}

#[test]
fn checkout_stores_a_pull_token_that_maps_back_to_the_subscription() {
    let fake = Fake::default();
    deliver(&checkout(), &keys(), &fake);
    let token = fake.record("sub_1")["pull_token"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(token.len() == 64 && token.bytes().all(|b| b.is_ascii_hexdigit()));
    assert_eq!(fake.get(&format!("pull:{token}")).as_deref(), Some("sub_1"));
}

#[test]
fn a_second_checkout_event_keeps_the_same_pull_token() {
    let fake = Fake::default();
    deliver(&checkout(), &keys(), &fake);
    let first = fake.record("sub_1")["pull_token"].clone();
    deliver(&checkout(), &keys(), &fake);
    assert_eq!(fake.record("sub_1")["pull_token"], first);
}

#[test]
fn a_paid_invoice_stores_the_current_license_for_the_subscription() {
    let (fake, _) = bought_and_paid();
    assert!(fake.get("license:sub_1").unwrap().starts_with("v4.public."));
}

#[test]
fn the_license_email_carries_the_pull_token() {
    let (fake, _) = bought_and_paid();
    let token = sent_pull_token(&fake.last_sent().unwrap());
    assert_eq!(token, fake.record("sub_1")["pull_token"].as_str().unwrap());
    assert_eq!(token.len(), 64);
}

#[test]
fn the_right_bearer_token_returns_the_stored_license_and_its_facts() {
    let (fake, _) = bought_and_paid();
    let record = fake.record("sub_1");
    let reply = license_request(record["pull_token"].as_str(), &fake);
    assert_eq!(reply.status, 200);
    let body = reply.json();
    assert_eq!(body["license"], fake.get("license:sub_1").unwrap().as_str());
    assert_eq!(body["subscription"], "sub_1");
    assert_eq!(body["org"], record["team_id"]);
    assert_eq!(body["seats"], 5);
    assert_eq!(body["exp"], 2_000_000_000 + GRACE);
    let keys: Vec<&String> = body.as_object().unwrap().keys().collect();
    assert_eq!(keys, ["license", "subscription", "org", "seats", "exp"]);
}

#[test]
fn the_bearer_token_reads_in_either_case_and_with_any_space() {
    let (fake, _) = bought_and_paid();
    let token = fake.record("sub_1")["pull_token"]
        .as_str()
        .unwrap()
        .to_uppercase();
    let header = format!("  bearer \t{token} ");
    let reply = fetch(
        Call {
            path: "/license",
            authorization: Some(&header),
            ..Call::default()
        },
        &Config::default(),
        &fake,
    );
    assert_eq!(reply.status, 200);
}

#[test]
fn a_missing_or_malformed_bearer_token_is_a_401() {
    let fake = Fake::default();
    assert_eq!(license_request(None, &fake).status, 401);
    assert_eq!(license_request(Some("not-a-token"), &fake).status, 401);
    let glued = format!("Bearer{}", "a".repeat(64));
    let reply = fetch(
        Call {
            path: "/license",
            authorization: Some(&glued),
            ..Call::default()
        },
        &Config::default(),
        &fake,
    );
    assert_eq!(reply.status, 401);
}

#[test]
fn an_unknown_token_is_a_404() {
    let reply = license_request(Some(&"a".repeat(64)), &Fake::default());
    assert_eq!(
        (reply.status, reply.json()),
        (404, json!({"error": "unknown pull token"}))
    );
}

#[test]
fn a_known_token_with_no_license_yet_is_a_404() {
    let fake = Fake::default();
    deliver(&checkout(), &keys(), &fake);
    assert!(!fake.has("license:sub_1"));
    let reply = license_request(fake.record("sub_1")["pull_token"].as_str(), &fake);
    assert_eq!(
        (reply.status, reply.json()),
        (404, json!({"error": "no license issued yet"}))
    );
}

#[test]
fn a_valid_invoice_paid_is_acknowledged_and_issues_stores_and_sends_nothing() {
    let fake = Fake {
        counters: Some(Rc::default()),
        ..Fake::default()
    };
    deliver(&checkout(), &keys(), &fake);
    let before = fake.store();
    let sent_before = fake.sent.borrow().len();
    let reply = deliver(&invoice(), &closed(), &fake);
    assert_eq!(reply.status, 200);
    assert_eq!(
        reply.json(),
        json!({"ok": true, "issued": 0, "ignored": "license issue is off"})
    );
    assert_eq!(fake.sent.borrow().len(), sent_before);
    assert_eq!(fake.store(), before);
    assert!(!fake.has("license:sub_1"));
    assert!(!fake.has("pending:sub_1"));
    assert!(!fake.has("event:evt_invoice"));
    assert!(!has_key(&fake.record("sub_1"), "seats"));
    let logs = fake.logs.borrow();
    assert_eq!(logs.len(), 1);
    let line: Value = serde_json::from_str(&logs[0]).unwrap();
    assert_eq!(line["type"], "invoice.paid");
    assert_eq!(line["issued"], false);
    assert_eq!(line["stripe_event"], "evt_invoice");
    assert!(line["reason"]
        .as_str()
        .unwrap()
        .contains("License issue is off"));
}

#[test]
fn a_first_invoice_before_checkout_stores_no_pending_row_either() {
    let fake = Fake::default();
    let reply = deliver(
        &paid_invoice(Invoice {
            billing_reason: "subscription_create",
            ..Invoice::default()
        }),
        &closed(),
        &fake,
    );
    assert_eq!(reply.status, 200);
    assert!(fake.store().is_empty());
}

#[test]
fn the_signature_is_still_verified_first() {
    let reply = post(
        "/stripe/webhook",
        &invoice(),
        Some("t=1,v1=00"),
        &keys(),
        &Fake::default(),
    );
    assert_eq!(reply.status, 400);
}

const SESSION: &str = "cs_test_a1B2c3D4e5F6g7H8i9J0";

fn setup_request(session: Option<&str>, fake: &Fake) -> Reply {
    let path = match session {
        Some(session) => format!("/setup?session_id={session}"),
        None => "/setup".to_string(),
    };
    get(&path, fake)
}

fn checked_out() -> Fake {
    let fake = Fake::default();
    deliver(
        &completed_checkout("sub_1", "Acme", SESSION),
        &keys(),
        &fake,
    );
    fake
}

#[test]
fn the_checkout_stores_the_code_for_one_session_under_pass_session() {
    let fake = checked_out();
    let code = fake.get(&format!("pass:{SESSION}")).unwrap();
    let groups: Vec<&str> = code.split('-').collect();
    assert!(
        groups.len() == 3
            && groups.iter().all(|g| g.len() == 5
                && g.bytes()
                    .all(|b| b.is_ascii_digit() || b.is_ascii_uppercase()))
    );
}

#[test]
fn the_code_is_shown_once_then_the_gone_page() {
    let fake = checked_out();
    let code = fake.get(&format!("pass:{SESSION}")).unwrap();
    let first = setup_request(Some(SESSION), &fake);
    assert_eq!(first.status, 200);
    assert!(first.header("content-type").unwrap().contains("text/html"));
    let shown = first.text();
    assert!(shown.contains(&code));
    assert!(shown.contains("shown once"));
    assert!(shown.contains("license email"));
    assert!(!fake.has(&format!("pass:{SESSION}")));

    let second = setup_request(Some(SESSION), &fake);
    assert_eq!(second.status, 200);
    let gone = second.text();
    assert!(!gone.contains(&code));
    assert!(gone.contains("This setup code is gone"));
    assert!(gone.contains("mailto:support@getwhelk.com"));
}

#[test]
fn markup_in_a_stored_code_is_shown_as_text_never_run() {
    let fake = checked_out();
    fake.put(
        &format!("pass:{SESSION}"),
        r#"<script>alert("x")</script>&"#,
    );
    let shown = setup_request(Some(SESSION), &fake).text();
    assert!(!shown.contains("<script>"));
    assert!(shown.contains("&lt;script&gt;"));
    assert!(shown.contains("&amp;"));
    assert!(shown.contains("&quot;x&quot;"));
}

#[test]
fn an_unknown_or_expired_session_gets_the_gone_page() {
    let reply = setup_request(Some(SESSION), &Fake::default());
    assert_eq!(reply.status, 200);
    assert!(reply.text().contains("This setup code is gone"));
}

#[test]
fn a_live_session_id_is_accepted_too() {
    assert_eq!(
        setup_request(Some("cs_live_a1B2c3D4e5F6g7H8i9J0"), &Fake::default()).status,
        200
    );
}

#[test]
fn anything_that_is_not_a_checkout_session_id_is_not_found() {
    let fake = Fake::with(&[("pass:x", "AAAAA-BBBBB-CCCCC")]);
    let long = format!("cs_test_{}", "a".repeat(256));
    let decoded_slash = "cs_test_abc/..".to_string();
    let decoded_space = "cs_test_abc def".to_string();
    for session in [
        None,
        Some(""),
        Some("x"),
        Some("cs_1"),
        Some("cs_prod_abc"),
        Some("pi_test_abc"),
        Some("cs_test_"),
        Some(decoded_slash.as_str()),
        Some(decoded_space.as_str()),
        Some("cs_test_abc-def"),
        Some(long.as_str()),
    ] {
        assert_eq!(setup_request(session, &fake).status, 404, "{session:?}");
    }
    assert!(fake.has("pass:x"));
}

#[test]
fn the_setup_page_is_never_cached_and_runs_no_script() {
    let fake = checked_out();
    for _ in 0..2 {
        let reply = setup_request(Some(SESSION), &fake);
        assert_eq!(reply.header("cache-control"), Some("no-store"));
        assert_eq!(reply.header("referrer-policy"), Some("no-referrer"));
        let csp = reply.header("content-security-policy").unwrap();
        assert!(csp.contains("default-src 'none'"));
        assert!(csp.contains("frame-ancestors 'none'"));
        assert!(!csp.contains("script-src"));
        let body = reply.text();
        assert!(!body.contains("<script"));
        assert!(!body.contains("<form"));
    }
}

#[test]
fn the_code_never_appears_in_a_log_line() {
    let fake = checked_out();
    let code = fake.get(&format!("pass:{SESSION}")).unwrap();
    setup_request(Some(SESSION), &fake);
    setup_request(Some(SESSION), &fake);
    deliver(&invoice(), &keys(), &fake);
    assert!(!code.is_empty());
    assert!(fake.logs.borrow().iter().all(|line| !line.contains(&code)));
}

#[test]
fn the_setup_copy_keeps_the_voice() {
    let fake = checked_out();
    for _ in 0..2 {
        let body = setup_request(Some(SESSION), &fake).text();
        assert!(!body.contains('\u{2014}'));
        assert!(no_we(&body));
        assert!(!body.to_lowercase().contains("shell"));
    }
}
