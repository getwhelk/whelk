use std::sync::LazyLock;

use regex::Regex;
use serde_json::{Map, Value};

use super::args::{parse, self_test_moved};
use super::text::{plain, py_strip};
use super::Outcome;
use crate::tree::Tree;

const GATE: &str = "lint-signing-pins";
const PINS: &str = "scripts/signing-pins.json";
const FOSS: &str = "foss_signing_key_sha256";
const PLAY: &str = "play_app_signing_key_sha256";

const HOW_TO_FILL: &str = "
  Record the direct-download key:
      keytool -list -v -keystore \"$WHELK_KEYSTORE_PATH\" | grep 'SHA256:'

  Record the Play app signing key:
      Play Console, App integrity, App signing, the app signing key certificate.

  Put both in scripts/signing-pins.json. Either spelling works: the gate strips
  colons and case, because apksigner prints unseparated lowercase while keytool
  and Play Console print uppercase with colons. Paste whatever the tool gave
  you.";

static FINGERPRINT: LazyLock<Regex> = LazyLock::new(|| plain(r"^[0-9a-f]{64}$"));

pub fn run(tree: &Tree, args: &[String]) -> Outcome {
    let parsed = match parse(
        GATE,
        args,
        &["--fingerprint", "--play-fingerprint"],
        &["--self-test"],
    ) {
        Ok(parsed) => parsed,
        Err(problem) => return Outcome::usage(problem),
    };
    if parsed.flag("--self-test") {
        return Outcome::usage(self_test_moved(GATE));
    }
    check(
        tree,
        parsed.value("--fingerprint"),
        parsed.value("--play-fingerprint"),
    )
}

fn normalize(value: &str) -> String {
    py_strip(&value.replace([':', ' '], "")).to_lowercase()
}

fn pin(pins: &Map<String, Value>, key: &str) -> Option<String> {
    match pins.get(key)? {
        Value::Null | Value::Bool(false) => None,
        Value::String(text) if text.is_empty() => None,
        Value::String(text) => Some(text.clone()),
        Value::Number(number) if number.as_f64() == Some(0.0) => None,
        Value::Array(items) if items.is_empty() => None,
        Value::Object(fields) if fields.is_empty() => None,
        other => Some(other.to_string()),
    }
}

fn findings(
    pins: &Map<String, Value>,
    fingerprint: Option<&str>,
    play_fingerprint: Option<&str>,
) -> Vec<String> {
    let mut out = Vec::new();
    for key in [FOSS, PLAY] {
        match pin(pins, key) {
            None => out.push(format!(
                "{key} is not recorded, so this release would sign with a key nothing has vouched for."
            )),
            Some(value) if !FINGERPRINT.is_match(&normalize(&value)) => out.push(format!(
                "{key} is not 32 hex bytes, so it names no certificate. A SHA-256 fingerprint is \
                 64 hex characters, with or without colons."
            )),
            Some(_) => {}
        }
    }
    let foss = pin(pins, FOSS);
    let play = pin(pins, PLAY);
    if let (Some(foss), Some(play)) = (&foss, &play) {
        if normalize(foss) == normalize(play) {
            out.push(
                "the two recorded certificates are now the same. Check what actually changed before \
                 touching any copy: a Play key upgrade does NOT recover the position, because existing \
                 installs keep updating under the legacy key, and docs/release-artifacts.md says so. \
                 The warning is only false for devices installed after the change. If it does come \
                 out, it is in five places: channel_switch in android/app/src/main/res/values/strings.xml, \
                 docs/release-artifacts.md, site/privacy.html, site/docs.html and site/features.html."
                    .to_string(),
            );
        }
    }
    if let (Some(fingerprint), Some(foss)) = (fingerprint, &foss) {
        if normalize(fingerprint) != normalize(foss) {
            out.push(format!(
                "the built APK is signed with {}, and the pinned direct-download key is {}. \
                 Publishing this uninstalls every direct-download user and takes their record. \
                 Rotate the pin deliberately, or fix the keystore.",
                normalize(fingerprint),
                normalize(foss)
            ));
        }
    }
    if let (Some(reported), Some(play)) = (play_fingerprint, &play) {
        if normalize(reported) != normalize(play) {
            out.push(format!(
                "Play reports its app signing certificate as {}, and the pinned value is {}. \
                 Either the pin was mistyped, or Play has upgraded the app signing key. Those need \
                 opposite responses: correct the pin, or check whether the channel-switch warning \
                 on five surfaces is still true before touching it.",
                normalize(reported),
                normalize(play)
            ));
        }
    }
    out
}

fn check(tree: &Tree, fingerprint: Option<&str>, play_fingerprint: Option<&str>) -> Outcome {
    let path = tree.path(PINS);
    if !path.exists() {
        return Outcome::fail(vec![format!(
            "::error::{} is missing, so nothing pins the signing keys",
            path.display()
        )]);
    }
    let pins: Map<String, Value> = match std::fs::read_to_string(&path)
        .map_err(|error| error.to_string())
        .and_then(|text| serde_json::from_str(&text).map_err(|error| error.to_string()))
    {
        Ok(pins) => pins,
        Err(error) => {
            return Outcome::fail(vec![format!(
                "{PINS} is not a readable JSON object: {error}. Restore it from git, then run the gate again."
            )])
        }
    };
    let found = findings(&pins, fingerprint, play_fingerprint);
    if !found.is_empty() {
        let mut lines = vec!["::error::the Android signing pins do not hold".to_string()];
        lines.extend(found.iter().map(|line| format!("  {line}")));
        lines.extend(HOW_TO_FILL.split('\n').map(str::to_string));
        return Outcome::fail(lines);
    }
    let mut compared = Vec::new();
    if fingerprint.is_some() {
        compared.push("the built key matches the foss pin");
    }
    if play_fingerprint.is_some() {
        compared.push("Play agrees with the play pin");
    }
    let mut checked = "both are recorded, and the two channels differ".to_string();
    if !compared.is_empty() {
        checked.push_str(", ");
        checked.push_str(&compared.join(", and "));
    }
    Outcome::pass(vec![format!("==> signing pins hold: {checked}")])
}

#[cfg(test)]
mod tests {

    use super::*;

    fn pins(foss: Option<&str>, play: Option<&str>) -> Map<String, Value> {
        let mut map = Map::new();
        let value = |pin: Option<&str>| pin.map_or(Value::Null, |pin| Value::String(pin.into()));
        map.insert(FOSS.into(), value(foss));
        map.insert(PLAY.into(), value(play));
        map
    }

    #[test]
    fn each_self_test_case() {
        let a = format!("{}AA", "AA:".repeat(31));
        let b = format!("{}BB", "BB:".repeat(31));
        let a_flat = "aa".repeat(32);
        let ff = "ff".repeat(32);
        let good = pins(Some(&a), Some(&b));
        let one_short = format!("{}A", "AA:".repeat(31));
        let non_hex = format!("ZZ:{}AA", "AA:".repeat(30));
        let bb_flat = "bb".repeat(32);
        let cc_flat = "cc".repeat(32);
        let cases: Vec<(&str, bool, bool)> = vec![
            (
                "quiet when the pins differ and the build matches",
                findings(&good, Some(&a_flat), None).is_empty(),
                true,
            ),
            (
                "quiet on a differently formatted fingerprint",
                findings(&good, Some(&a), None).is_empty(),
                true,
            ),
            (
                "loud on an unrecorded foss pin",
                findings(&pins(None, Some(&b)), Some(&a_flat), None).is_empty(),
                false,
            ),
            (
                "loud on an unrecorded play pin",
                findings(&pins(Some(&a), None), Some(&a_flat), None).is_empty(),
                false,
            ),
            (
                "loud when the two certificates are equal",
                findings(&pins(Some(&a), Some(&a_flat)), Some(&a_flat), None).is_empty(),
                false,
            ),
            (
                "loud when the build does not match the pin",
                findings(&good, Some(&ff), None).is_empty(),
                false,
            ),
            (
                "loud on a pin that is one byte short",
                findings(&pins(Some(&one_short), Some(&b)), None, None).is_empty(),
                false,
            ),
            (
                "loud on a pin carrying a non-hex character",
                findings(&pins(Some(&non_hex), Some(&b)), None, None).is_empty(),
                false,
            ),
            (
                "quiet on a correctly shaped pin in either spelling",
                findings(&pins(Some(&a), Some(&bb_flat)), None, None).is_empty(),
                true,
            ),
            (
                "quiet in the pre-build mode, with pins recorded and no fingerprint",
                findings(&good, None, None).is_empty(),
                true,
            ),
            (
                "the same certificate in two spellings is one certificate",
                normalize("AA:BB:CC") == normalize("aabbcc"),
                true,
            ),
            (
                "still loud on a bad pin with no fingerprint given",
                findings(&pins(Some("AA"), Some("aa")), None, None).is_empty(),
                false,
            ),
            (
                "loud when Play reports a different app signing certificate",
                findings(&good, None, Some(&cc_flat)).is_empty(),
                false,
            ),
            (
                "quiet when Play agrees with the play pin",
                findings(&good, None, Some(&b)).is_empty(),
                true,
            ),
            (
                "quiet when Play agrees in the other spelling",
                findings(&good, None, Some(&bb_flat)).is_empty(),
                true,
            ),
            (
                "no Play answer is not a Play match",
                findings(&good, None, None).is_empty(),
                true,
            ),
            (
                "a correct Play answer does not excuse a wrong built key",
                findings(&good, Some(&ff), Some(&b)).is_empty(),
                false,
            ),
        ];
        assert_eq!(cases.len(), 17);
        let wrong: Vec<&str> = cases
            .iter()
            .filter(|(_, got, want)| got != want)
            .map(|(name, _, _)| *name)
            .collect();
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    #[test]
    fn the_real_pins_hold_and_name_each_comparison() {
        let tree = Tree::at(crate::tree::repo_root());
        let outcome = run(&tree, &[]);
        assert!(outcome.ok, "{:#?}", outcome.lines);
        assert_eq!(
            outcome.lines,
            vec!["==> signing pins hold: both are recorded, and the two channels differ"]
        );
        let wrong = run(&tree, &["--fingerprint".to_string(), "ff".repeat(32)]);
        assert_eq!(wrong.status, 1);
        assert_eq!(
            wrong.lines[0],
            "::error::the Android signing pins do not hold"
        );
    }
}
