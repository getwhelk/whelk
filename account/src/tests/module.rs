use serde_json::json;

use super::*;
use crate::license::{import_root_key, sign};
use crate::module::PLATFORMS;

const WRANGLER: &str = include_str!("../../wrangler.jsonc");

fn paid() -> (Fake, String) {
    let fake = Fake::default();
    deliver(&checkout(), &keys(), &fake);
    pay(&invoice(), &keys(), &fake);
    for platform in PLATFORMS {
        for key in [
            format!("enterprise/latest/{platform}"),
            format!("enterprise/latest/{platform}.sig"),
            format!("enterprise/1.2.0/{platform}"),
        ] {
            fake.modules.borrow_mut().push(key);
        }
    }
    let token = fake.record("sub_1")["pull_token"]
        .as_str()
        .unwrap()
        .to_string();
    (fake, token)
}

fn download(path: &str, token: Option<&str>, fake: &Fake) -> Reply {
    let authorization = token.map(|token| format!("Bearer {token}"));
    fetch(
        Call {
            path,
            authorization: authorization.as_deref(),
            ..Call::default()
        },
        &keys(),
        fake,
    )
}

fn sentence(reply: &Reply) -> String {
    reply.json()["error"].as_str().unwrap_or("").to_string()
}

#[test]
fn a_paid_subscription_gets_the_latest_module_for_each_platform() {
    let (fake, token) = paid();
    for platform in PLATFORMS {
        let reply = download(&format!("/module/{platform}"), Some(&token), &fake);
        assert_eq!(reply.status, 200, "{platform}");
        assert_eq!(
            reply.stream.as_deref(),
            Some(format!("enterprise/latest/{platform}").as_str())
        );
        assert_eq!(
            reply.header("content-type"),
            Some("application/octet-stream")
        );
        assert_eq!(
            reply.header("content-disposition"),
            Some(format!("attachment; filename=\"whelk-enterprise-{platform}\"").as_str())
        );
        assert_eq!(reply.header("cache-control"), Some("no-store"));
    }
}

#[test]
fn the_signature_is_served_beside_the_module() {
    let (fake, token) = paid();
    let reply = download("/module/linux-x86_64.sig", Some(&token), &fake);
    assert_eq!(reply.status, 200);
    assert_eq!(
        reply.stream.as_deref(),
        Some("enterprise/latest/linux-x86_64.sig")
    );
    assert_eq!(reply.header("content-type"), Some("application/json"));
}

#[test]
fn a_named_version_reads_that_version() {
    let (fake, token) = paid();
    let reply = download("/module/macos-aarch64?version=1.2.0", Some(&token), &fake);
    assert_eq!(
        reply.stream.as_deref(),
        Some("enterprise/1.2.0/macos-aarch64")
    );
}

#[test]
fn an_unknown_platform_is_a_404_that_names_the_platforms() {
    let (fake, token) = paid();
    for path in [
        "/module/windows-x86_64",
        "/module/macos-x86_64",
        "/module/",
        "/module/linux-x86_64/../x",
        "/module/.sig",
    ] {
        let reply = download(path, Some(&token), &fake);
        assert_eq!(reply.status, 404, "{path}");
        assert!(reply.stream.is_none());
        assert!(sentence(&reply).contains("linux-x86_64, linux-aarch64 or macos-aarch64"));
    }
}

#[test]
fn a_missing_or_unknown_token_is_a_401() {
    let (fake, _) = paid();
    for token in [None, Some("not-a-token"), Some(&*"a".repeat(64))] {
        let reply = download("/module/linux-x86_64", token, &fake);
        assert_eq!(reply.status, 401, "{token:?}");
        assert!(reply.stream.is_none());
        assert!(sentence(&reply).contains("pull token"));
    }
}

#[test]
fn a_subscription_with_no_license_yet_is_a_402() {
    let fake = Fake::default();
    deliver(&checkout(), &keys(), &fake);
    let token = fake.record("sub_1")["pull_token"]
        .as_str()
        .unwrap()
        .to_string();
    let reply = download("/module/linux-x86_64", Some(&token), &fake);
    assert_eq!(reply.status, 402);
    assert!(sentence(&reply).contains("not paid and current"));
}

#[test]
fn a_lapsed_license_is_a_402() {
    let (fake, token) = paid();
    let lapsed = sign(
        &import_root_key(ROOT_KEY).unwrap(),
        &json!({"org": "t_1", "tier": "enterprise", "seats": 5, "features": ["enterprise"],
                "sub_key": "ab".repeat(32), "iat": NOW - 100, "nbf": 0, "exp": NOW - 1, "kid": ""}),
    );
    fake.put("license:sub_1", &lapsed);
    let reply = download("/module/linux-x86_64", Some(&token), &fake);
    assert_eq!(reply.status, 402);
    assert!(reply.stream.is_none());
}

#[test]
fn a_cancelled_subscription_is_a_402() {
    let (fake, token) = paid();
    fake.put("deleted:sub_1", &NOW.to_string());
    assert_eq!(
        download("/module/linux-x86_64", Some(&token), &fake).status,
        402
    );
}

#[test]
fn a_bad_version_is_refused_before_the_bucket_is_read() {
    let (fake, token) = paid();
    for version in ["../latest", "latest", "", "1.2.0/x", &"9".repeat(40)] {
        let path = format!("/module/linux-x86_64?version={version}");
        let reply = download(&path, Some(&token), &fake);
        assert_eq!(reply.status, 400, "{version}");
        assert!(sentence(&reply).contains("leave it out"));
    }
}

#[test]
fn a_version_that_is_not_published_is_a_404() {
    let (fake, token) = paid();
    let reply = download("/module/linux-x86_64?version=9.9.9", Some(&token), &fake);
    assert_eq!(reply.status, 404);
    assert!(sentence(&reply).contains("Leave out the version"));
}

#[test]
fn each_refusal_is_one_sentence_and_no_line_holds_the_token() {
    let (fake, token) = paid();
    let lapsed = Fake::default();
    deliver(&checkout(), &keys(), &lapsed);
    let lapsed_token = lapsed.record("sub_1")["pull_token"]
        .as_str()
        .unwrap()
        .to_string();
    let refusals = [
        download("/module/windows", Some(&token), &fake),
        download("/module/linux-x86_64", None, &fake),
        download("/module/linux-x86_64?version=latest", Some(&token), &fake),
        download("/module/linux-x86_64?version=9.9.9", Some(&token), &fake),
        download("/module/linux-x86_64", Some(&lapsed_token), &lapsed),
    ];
    let statuses: Vec<u16> = refusals.iter().map(|reply| reply.status).collect();
    assert_eq!(statuses, [404, 401, 400, 404, 402]);
    for reply in &refusals {
        let text = sentence(reply);
        assert!(text.ends_with('.'), "{text}");
        assert_eq!(text.matches(". ").count(), 0, "{text}");
        assert!(!reply.text().contains(&token));
    }
    download("/module/linux-x86_64", Some(&token), &fake);
    assert!(fake.logs.borrow().iter().all(|line| !line.contains(&token)));
}

#[test]
fn only_get_serves_a_module() {
    let (fake, token) = paid();
    let authorization = format!("Bearer {token}");
    let reply = fetch(
        Call {
            method: "POST",
            path: "/module/linux-x86_64",
            authorization: Some(&authorization),
            ..Call::default()
        },
        &keys(),
        &fake,
    );
    assert_eq!(reply.status, 404);
    assert!(reply.stream.is_none());
}

#[test]
fn the_wrangler_config_binds_the_modules_bucket() {
    assert!(WRANGLER.contains(r#""binding": "MODULES""#));
    assert!(WRANGLER.contains(r#""bucket_name": "whelk-enterprise-modules""#));
    assert!(WRANGLER.contains(r#""bucket_name": "whelk-enterprise-modules-staging""#));
}
