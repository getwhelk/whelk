use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use serde_json::Value;
use whelk_core::envelope as core_envelope;

use crate::envelope::*;

const FIXTURE: &str = include_str!("../../envelope.fixture.json");

fn random(buffer: &mut [u8]) {
    getrandom::getrandom(buffer).expect("the host supplies randomness");
}

fn fixture() -> (String, String, String) {
    let fixture: Value = serde_json::from_str(FIXTURE).expect("the fixture is JSON");
    let field = |name: &str| fixture[name].as_str().expect("a string").to_string();
    (field("envelope"), field("passphrase"), field("seed_hex"))
}

#[test]
fn a_sealed_sub_key_opens_with_the_right_passphrase() {
    let seed = "ab".repeat(32);
    let sealed = seal_with_passphrase(&seed, "SETUP-CODE-HERE", &random).expect("sealed");
    assert_eq!(
        open_with_passphrase(&sealed, "SETUP-CODE-HERE").as_deref(),
        Ok(seed.as_str())
    );
}

#[test]
fn the_wrong_passphrase_does_not_open_it() {
    let sealed = seal_with_passphrase("secret", "right", &random).expect("sealed");
    assert!(open_with_passphrase(&sealed, "wrong").is_err());
}

#[test]
fn the_envelope_carries_the_salt_and_iv_it_was_sealed_with() {
    let sealed = seal_with_passphrase("x", "code", &random).expect("sealed");
    let bytes = STANDARD.decode(sealed).expect("base64");
    assert!(bytes.len() > SALT_LEN + IV_LEN);
    assert_eq!(bytes.len(), SALT_LEN + IV_LEN + 1 + 16);
}

#[test]
fn the_committed_fixture_opens_here_to_the_seed_the_hub_reads() {
    let (envelope, passphrase, seed) = fixture();
    assert_eq!(open_with_passphrase(&envelope, &passphrase), Ok(seed));
    assert!(open_with_passphrase(&envelope, "SETUP-CODE-0000").is_err());
}

#[test]
fn this_sealer_writes_the_fixture_byte_for_byte_from_its_salt_and_iv() {
    let (envelope, passphrase, seed) = fixture();
    let bytes = STANDARD.decode(&envelope).expect("base64");
    let salt: [u8; SALT_LEN] = bytes[..SALT_LEN].try_into().expect("a salt");
    let iv: [u8; IV_LEN] = bytes[SALT_LEN..SALT_LEN + IV_LEN]
        .try_into()
        .expect("an iv");
    assert_eq!(
        seal_with_passphrase_using(&seed, &passphrase, &salt, &iv),
        Ok(envelope),
        "the Rust account must seal the same bytes the JavaScript account sealed, which whelk-core opens (RD-866)"
    );
}

#[test]
fn the_seal_here_and_the_opener_in_whelk_core_use_one_format() {
    assert_eq!(PBKDF2_ITERATIONS, core_envelope::PBKDF2_ITERATIONS);
    assert_eq!(SALT_LEN, core_envelope::SALT_LEN);
    assert_eq!(IV_LEN, core_envelope::IV_LEN);
}

#[test]
fn an_envelope_sealed_here_opens_with_the_whelk_core_opener() {
    let seed = "0303030303030303030303030303030303030303030303030303030303030303";
    let sealed = seal_with_passphrase(seed, "ABCDE-FGHJK-MNPQR", &random).expect("sealed");
    assert_eq!(
        core_envelope::open_sealed_sub_key(&sealed, "ABCDE-FGHJK-MNPQR").as_deref(),
        Ok(seed)
    );
    assert_eq!(
        core_envelope::open_sealed_sub_key(&sealed, "ABCDE-FGHJK-MNPQS"),
        Err(core_envelope::EnvelopeProblem::WrongCode)
    );
    let (envelope, passphrase, fixture_seed) = fixture();
    assert_eq!(
        core_envelope::open_sealed_sub_key(&envelope, &passphrase),
        Ok(fixture_seed)
    );
}

#[test]
fn a_wrapped_value_opens_with_the_same_secret() {
    let secret = "00112233445566778899aabbccddeeff".repeat(2);
    let sealed = seal_at_rest("sub-key-seed", &secret, &random).expect("sealed");
    assert_eq!(
        open_at_rest(&sealed, &secret).as_deref(),
        Ok("sub-key-seed")
    );
}

#[test]
fn another_secret_cannot_open_it() {
    let sealed = seal_at_rest("sub-key-seed", &"11".repeat(32), &random).expect("sealed");
    assert!(open_at_rest(&sealed, &"22".repeat(32)).is_err());
}

#[test]
fn a_wrapping_secret_that_is_not_32_bytes_of_hex_is_refused() {
    assert!(seal_at_rest("x", "abcd", &random).is_err());
    assert!(seal_at_rest("x", &"zz".repeat(32), &random).is_err());
}

#[test]
fn the_one_time_passphrase_reads_as_grouped_crockford_base32() {
    let code = new_passphrase(&random);
    let groups: Vec<&str> = code.split('-').collect();
    assert_eq!(groups.len(), 3);
    for group in groups {
        assert_eq!(group.len(), 5);
        assert!(group
            .bytes()
            .all(|b| b"0123456789ABCDEFGHJKMNPQRSTVWXYZ".contains(&b)));
    }
}

#[test]
fn the_one_time_passphrase_is_different_every_time() {
    assert_ne!(new_passphrase(&random), new_passphrase(&random));
}
