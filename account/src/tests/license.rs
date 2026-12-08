use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use ed25519_dalek::pkcs8::EncodePrivateKey;
use rusty_paseto::core::{Key, Paseto, PasetoAsymmetricPublicKey, Public, V4};
use serde_json::{json, Value};

use crate::license::*;
use crate::text::unhex;

const FIXTURE_TOKEN: &str = "v4.public.eyJvcmciOiJhY21lIiwidGllciI6InRlYW1zIiwic2VhdHMiOjUsImZlYXR1cmVzIjpbInRlYW1zIl0sInN1Yl9rZXkiOiJhYmFiYWJhYmFiYWJhYmFiYWJhYmFiYWJhYmFiYWJhYmFiYWJhYmFiYWJhYmFiYWJhYmFiYWJhYmFiYWJhYmFiIiwiaWF0IjoxMDAsIm5iZiI6MCwiZXhwIjoyMDAwMDAwMDAwLCJraWQiOiIifa3CSAyGL4E3zdZ5vZiTQ2JgemK3_disfebADw6mQZDPP_jJung1Jroyz1jifHW7IkrfiAWuCMb5gv-lde8xOQk";

fn random(buffer: &mut [u8]) {
    getrandom::getrandom(buffer).expect("the host supplies randomness");
}

fn verify_like_whelk_core(token: &str, public_hex: &str) -> Option<Value> {
    let bytes = unhex(public_hex)?;
    let key = Key::<32>::try_from(bytes.as_slice()).ok()?;
    let public = PasetoAsymmetricPublicKey::<V4, Public>::from(&key);
    let payload = Paseto::<V4, Public>::try_verify(token, &public, None, None).ok()?;
    serde_json::from_str(&payload).ok()
}

struct Fresh {
    key: ed25519_dalek::SigningKey,
    sub_public: String,
}

fn fresh() -> Fresh {
    let (seed, sub_public) = new_sub_key(&random);
    Fresh {
        key: import_root_key(&seed).expect("a seed imports"),
        sub_public,
    }
}

fn claims<'a>(sub_public: &'a str) -> Claims<'a> {
    Claims {
        org: "t_org",
        seats: 5.0,
        features: vec![],
        sub_key_public_hex: sub_public,
        issued_at: 1_700_000_000.0,
        not_before: 0.0,
        expires_at: 1_800_000_000.0,
        kid: "",
    }
}

#[test]
fn it_signs_the_shared_fixture_exactly_so_whelk_core_still_verifies_it() {
    let sub_key = "ab".repeat(32);
    let token = sign(
        &import_seed(&"01".repeat(32)).expect("a seed"),
        &json!({
            "org": "acme",
            "tier": "teams",
            "seats": 5,
            "features": ["teams"],
            "sub_key": sub_key,
            "iat": 100,
            "nbf": 0,
            "exp": 2_000_000_000,
            "kid": "",
        }),
    );
    assert_eq!(token, FIXTURE_TOKEN);
}

#[test]
fn rusty_paseto_verifies_a_license_minted_here() {
    let root = "01".repeat(32);
    let key = import_seed(&root).expect("a seed");
    let public = hex_public(&key);
    let fresh_sub = fresh();
    let token = mint_org_license(&key, &claims(&fresh_sub.sub_public)).expect("minted");
    let verified =
        verify_like_whelk_core(&token, &public).expect("whelk-core's verifier accepts it");
    assert_eq!(verified["org"], "t_org");
    assert_eq!(verified["sub_key"], fresh_sub.sub_public.as_str());
    assert!(verify_like_whelk_core(FIXTURE_TOKEN, &public).is_some());
    assert!(verify_like_whelk_core(&token, &fresh_sub.sub_public).is_none());
}

fn hex_public(key: &ed25519_dalek::SigningKey) -> String {
    crate::text::hex(key.verifying_key().as_bytes())
}

#[test]
fn a_generated_sub_key_is_a_32_byte_ed25519_pair_that_can_sign() {
    let (seed, public) = new_sub_key(&random);
    assert_eq!(seed.len(), 64);
    assert_eq!(public.len(), 64);
    assert!(seed
        .bytes()
        .chain(public.bytes())
        .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()));
    let key = import_seed(&seed).expect("a seed");
    assert_eq!(hex_public(&key), public);
    let token = sign(&key, &json!({"seat_id": "seat-1"}));
    assert!(token.starts_with("v4.public."));
    assert!(verify_like_whelk_core(&token, &public).is_some());
}

#[test]
fn pre_auth_encoding_length_prefixes_the_piece_count_and_each_piece() {
    assert_eq!(pre_auth(&[]), vec![0; 8]);
    let mut one = vec![1, 0, 0, 0, 0, 0, 0, 0];
    one.extend([0; 8]);
    assert_eq!(pre_auth(&[b""]), one);
    assert_eq!(
        le64(u64::MAX),
        [0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x7f]
    );
}

#[test]
fn the_org_license_carries_every_claim_a_whelk_server_reads() {
    let fresh = fresh();
    let token = mint_org_license(
        &fresh.key,
        &Claims {
            seats: 12.0,
            features: vec![ENTERPRISE_FEATURE],
            not_before: 1_700_000_000.0,
            kid: "k1",
            ..claims(&fresh.sub_public)
        },
    )
    .expect("minted");
    assert_eq!(
        claims_of(&token),
        Some(json!({
            "org": "t_org",
            "tier": "enterprise",
            "seats": 12,
            "features": ["enterprise"],
            "sub_key": fresh.sub_public,
            "iat": 1_700_000_000,
            "nbf": 1_700_000_000,
            "exp": 1_800_000_000,
            "kid": "k1",
        }))
    );
}

#[test]
fn every_minted_license_states_the_enterprise_tier() {
    let fresh = fresh();
    let token = mint_org_license(&fresh.key, &claims(&fresh.sub_public)).expect("minted");
    assert_eq!(claims_of(&token).expect("claims")["tier"], ENTERPRISE_TIER);
    assert_eq!(ENTERPRISE_TIER, "enterprise");
}

#[test]
fn kid_defaults_to_an_empty_string_when_it_is_not_given() {
    let fresh = fresh();
    let token = mint_org_license(&fresh.key, &claims(&fresh.sub_public)).expect("minted");
    assert_eq!(claims_of(&token).expect("claims")["kid"], "");
}

#[test]
fn a_seat_count_that_is_not_a_whole_number_is_refused() {
    let fresh = fresh();
    for seats in [0.0, -1.0, 1.5, f64::NAN] {
        let refused = mint_org_license(
            &fresh.key,
            &Claims {
                seats,
                ..claims(&fresh.sub_public)
            },
        );
        assert!(refused.expect_err("refused").contains("whole number"));
    }
}

#[test]
fn a_sub_key_that_is_not_32_bytes_of_hex_is_refused() {
    let fresh = fresh();
    let short = fresh.sub_public[..62].to_string();
    let upper = fresh.sub_public.to_uppercase();
    for hex in ["", "abc", &"z".repeat(64), &short, &upper] {
        let refused = mint_org_license(&fresh.key, &claims(hex));
        assert!(refused.expect_err("refused").contains("32 bytes of hex"));
    }
}

#[test]
fn a_license_that_expires_before_it_was_issued_is_refused() {
    let fresh = fresh();
    for expires_at in [1_800_000_000.0, 1_700_000_000.0] {
        let refused = mint_org_license(
            &fresh.key,
            &Claims {
                issued_at: 1_800_000_000.0,
                expires_at,
                ..claims(&fresh.sub_public)
            },
        );
        assert!(refused.expect_err("refused").contains("expire after"));
    }
}

#[test]
fn an_empty_org_id_is_refused() {
    let fresh = fresh();
    let refused = mint_org_license(
        &fresh.key,
        &Claims {
            org: "",
            ..claims(&fresh.sub_public)
        },
    );
    assert!(refused.expect_err("refused").contains("org id"));
}

#[test]
fn the_grace_is_17_days() {
    assert_eq!(SIGNER_GRACE_DAYS, 17);
}

#[test]
fn a_period_end_in_the_future_gets_the_grace_added() {
    let grace = (SIGNER_GRACE_DAYS * 86_400) as f64;
    assert_eq!(
        expiry_for(1_800_000_000.0, 1_700_000_000),
        1_800_000_000.0 + grace
    );
}

#[test]
fn no_period_end_falls_back_to_a_month_plus_the_grace() {
    let now = 1_700_000_000;
    let grace = (SIGNER_GRACE_DAYS * 86_400) as f64;
    assert_eq!(expiry_for(0.0, now), (now + 31 * 86_400) as f64 + grace);
    assert_eq!(
        expiry_for(f64::NAN, now),
        (now + 31 * 86_400) as f64 + grace
    );
}

#[test]
fn a_period_end_already_past_does_not_shorten_the_term_to_nothing() {
    let now = 1_700_000_000;
    let past = expiry_for((now - 1) as f64, now);
    assert_eq!(
        past,
        (now + 31 * 86_400 + SIGNER_GRACE_DAYS * 86_400) as f64
    );
    assert!(past > now as f64);
}

#[test]
fn a_32_byte_seed_in_hex_signs_a_license_in_either_case() {
    let fresh = fresh();
    for root in [
        "0a".repeat(32),
        "0A".repeat(32),
        format!("  {}\n", "0a".repeat(32)),
    ] {
        let key = import_root_key(&root).expect("a seed imports");
        let token = mint_org_license(&key, &claims(&fresh.sub_public)).expect("minted");
        assert!(token.starts_with("v4.public."));
    }
}

#[test]
fn a_pkcs8_pem_signs_a_license_too() {
    let fresh = fresh();
    let seed = [7u8; 32];
    let der = ed25519_dalek::SigningKey::from_bytes(&seed)
        .to_pkcs8_der()
        .expect("PKCS#8");
    let body = STANDARD.encode(der.as_bytes());
    let pem = format!("-----BEGIN PRIVATE KEY-----\n{body}\n-----END PRIVATE KEY-----");
    let key = import_root_key(&pem).expect("a PEM imports");
    assert_eq!(key.to_bytes(), seed);
    let token = mint_org_license(&key, &claims(&fresh.sub_public)).expect("minted");
    assert!(token.starts_with("v4.public."));
}

#[test]
fn neither_a_pem_nor_a_seed_hex_is_refused_with_an_actionable_error() {
    let refused = import_root_key("not a key").expect_err("refused");
    assert!(refused.contains("Ed25519 PKCS#8 PEM or a 32 byte seed"));
}

#[test]
fn two_org_ids_are_never_the_same_and_each_is_prefixed_hex() {
    let ids: std::collections::HashSet<String> = (0..200).map(|_| new_org_id(&random)).collect();
    assert_eq!(ids.len(), 200);
    assert!(ids.iter().all(|id| id.len() == 34
        && id.starts_with("t_")
        && id[2..]
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())));
}
