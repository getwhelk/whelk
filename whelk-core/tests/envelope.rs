use serde_json::Value;
use whelk_core::envelope::{open_sealed_sub_key, EnvelopeProblem};
use whelk_core::seat::public_key_hex_for_seed;

const FIXTURE: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../account/envelope.fixture.json"
));

fn fixture() -> (String, String, String) {
    let fixture: Value = serde_json::from_str(FIXTURE).expect("the fixture is JSON");
    let field = |name: &str| fixture[name].as_str().expect(name).to_string();
    (field("envelope"), field("passphrase"), field("seed_hex"))
}

#[test]
fn the_account_fixture_opens_to_its_seed_with_its_setup_code() {
    let (envelope, code, seed) = fixture();
    let opened = open_sealed_sub_key(&envelope, &code).expect("the fixture opens");
    assert_eq!(opened, seed);
    assert!(public_key_hex_for_seed(&opened).is_some());
}

#[test]
fn another_setup_code_does_not_open_the_fixture() {
    let (envelope, _, _) = fixture();
    assert_eq!(
        open_sealed_sub_key(&envelope, "SETUP-CODE-0000"),
        Err(EnvelopeProblem::WrongCode)
    );
}

#[test]
fn text_that_is_not_a_sealed_envelope_is_refused_as_such() {
    let (envelope, code, _) = fixture();
    for text in ["", "not base64 at all!", "AAAA", &envelope[..40]] {
        assert_eq!(
            open_sealed_sub_key(text, &code),
            Err(EnvelopeProblem::NotAnEnvelope),
            "{text}"
        );
    }
}
