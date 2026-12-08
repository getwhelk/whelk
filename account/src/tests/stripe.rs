use super::signed;
use crate::stripe::verify_webhook;

const SECRET: &str = "whsec_test_secret";
const BODY: &str = r#"{"type":"checkout.session.completed","id":"evt_1"}"#;
const NOW: i64 = 1_700_000_000;

fn hex_of(header: &str) -> String {
    header.split("v1=").nth(1).expect("a signature").to_string()
}

#[test]
fn a_genuine_webhook_is_accepted() {
    let header = signed(BODY, SECRET, NOW);
    assert!(verify_webhook(BODY, Some(&header), Some(SECRET), NOW));
}

#[test]
fn it_is_accepted_when_one_of_several_signatures_matches_as_during_a_rotation() {
    let hex = hex_of(&signed(BODY, SECRET, NOW));
    let header = format!("t={NOW},v1={},v1={hex}", "0".repeat(64));
    assert!(verify_webhook(BODY, Some(&header), Some(SECRET), NOW));
}

#[test]
fn a_body_edited_after_signing_is_refused() {
    let header = signed(BODY, SECRET, NOW);
    let edited = BODY.replace("evt_1", "evt_2");
    assert!(!verify_webhook(&edited, Some(&header), Some(SECRET), NOW));
}

#[test]
fn a_signature_from_a_different_secret_is_refused() {
    let header = signed(BODY, "whsec_someone_elses", NOW);
    assert!(!verify_webhook(BODY, Some(&header), Some(SECRET), NOW));
}

#[test]
fn a_replay_from_outside_the_tolerance_is_refused() {
    let header = signed(BODY, SECRET, NOW - 3600);
    assert!(!verify_webhook(BODY, Some(&header), Some(SECRET), NOW));
}

#[test]
fn a_timestamp_from_the_future_by_more_than_the_tolerance_is_refused() {
    let header = signed(BODY, SECRET, NOW + 3600);
    assert!(!verify_webhook(BODY, Some(&header), Some(SECRET), NOW));
}

#[test]
fn a_header_with_no_signature_in_it_at_all_is_refused() {
    for header in [
        format!("t={NOW}"),
        format!("t={NOW},v0=abc"),
        String::new(),
        "garbage".into(),
    ] {
        assert!(!verify_webhook(BODY, Some(&header), Some(SECRET), NOW));
    }
}

#[test]
fn a_missing_header_or_a_missing_secret_is_refused() {
    let header = signed(BODY, SECRET, NOW);
    assert!(!verify_webhook(BODY, None, Some(SECRET), NOW));
    assert!(!verify_webhook(BODY, Some(&header), None, NOW));
    assert!(!verify_webhook(BODY, Some(&header), Some(""), NOW));
}

#[test]
fn a_signature_of_the_right_shape_but_wrong_content_is_refused() {
    let header = format!("t={NOW},v1={}", "a".repeat(64));
    assert!(!verify_webhook(BODY, Some(&header), Some(SECRET), NOW));
}

#[test]
fn a_timestamp_that_is_not_a_number_is_refused() {
    let hex = hex_of(&signed(BODY, SECRET, NOW));
    for t in ["", "abc", "NaN", "Infinity"] {
        let header = format!("t={t},v1={hex}");
        assert!(!verify_webhook(BODY, Some(&header), Some(SECRET), NOW));
    }
}

#[test]
fn the_timestamp_is_signed_as_a_number_reads_so_a_padded_one_still_verifies() {
    let hex = hex_of(&signed(BODY, SECRET, NOW));
    let header = format!(" t = 0{NOW} , v1={hex}");
    assert!(verify_webhook(BODY, Some(&header), Some(SECRET), NOW));
}
