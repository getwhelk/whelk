use std::collections::BTreeSet;
use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;

use super::args::plain_run;
use super::text::{plain, py_repr, read_text};
use super::Outcome;
use crate::tree::Tree;

const PIN: &str = "scripts/manifest-signing-key.json";
const PAGE: &str = "site/docs/install.html";
const OPERATE: &str = "whelk-cli/src/operate.rs";

static EMBEDDED_KEY: LazyLock<Regex> =
    LazyLock::new(|| plain(r#"RELEASE_SIGNING_KEY:\s*&str\s*=\s*"([^"]*)""#));
static KEY_SHAPE: LazyLock<Regex> =
    LazyLock::new(|| plain(r"^RW[A-Za-z0-9+/]{52}[A-Za-z0-9+/=]{2}$"));
static BASE64_TEXT: LazyLock<Regex> = LazyLock::new(|| plain(r"^[A-Za-z0-9+/]*={0,2}$"));
static KEY_RUN: LazyLock<Regex> = LazyLock::new(|| plain(r"[A-Za-z0-9+/=]+"));

pub fn run(tree: &Tree, args: &[String]) -> Outcome {
    if let Err(problem) = plain_run("lint-manifest-key", args) {
        return Outcome::usage(problem);
    }
    let root = &tree.root;
    if !root.join(PIN).exists() {
        return Outcome::fail(vec![format!(
            "{PIN} is missing, so nothing pins the signing key."
        )]);
    }
    match inputs(root) {
        Ok((pinned, key_id, page, operate)) => {
            let findings = check(&pinned, &page, &key_id, &operate);
            let mut lines: Vec<String> = findings.iter().map(|line| format!("  {line}")).collect();
            if findings.is_empty() {
                lines.push(format!(
                    "==> one signing key, pinned and published: {pinned}"
                ));
                Outcome::pass(lines)
            } else {
                lines.push(format!(
                    "==> the signing key disagrees with itself: {} found",
                    findings.len()
                ));
                Outcome::fail(lines)
            }
        }
        Err(problem) => Outcome::fail(vec![problem]),
    }
}

fn inputs(root: &Path) -> Result<(String, String, String, String), String> {
    let text = read_text(&root.join(PIN))?;
    let data: serde_json::Value = serde_json::from_str(&text).map_err(|error| {
        format!("{PIN} is not valid JSON: {error}. Restore it from git, then run the gate again.")
    })?;
    let pinned = data
        .get("public_key")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| {
            format!("{PIN} has no public_key string. Put the minisign public key there.")
        })?
        .to_string();
    let key_id = data
        .get("key_id")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("")
        .to_string();
    let page = read_text(&root.join(PAGE))?;
    let operate_path = root.join(OPERATE);
    let operate = if operate_path.exists() {
        read_text(&operate_path)?
    } else {
        String::new()
    };
    Ok((pinned, key_id, page, operate))
}

fn base64_decode(text: &str) -> Option<Vec<u8>> {
    if !BASE64_TEXT.is_match(text) {
        return None;
    }
    let data = text.trim_end_matches('=');
    let padding = text.len() - data.len();
    let wanted = match data.len() % 4 {
        0 => 0,
        2 => 2,
        3 => 1,
        _ => return None,
    };
    if padding != wanted {
        return None;
    }
    let value = |byte: u8| -> u32 {
        match byte {
            b'A'..=b'Z' => u32::from(byte - b'A'),
            b'a'..=b'z' => u32::from(byte - b'a') + 26,
            b'0'..=b'9' => u32::from(byte - b'0') + 52,
            b'+' => 62,
            _ => 63,
        }
    };
    let mut out = Vec::new();
    for chunk in data.as_bytes().chunks(4) {
        let mut bits = 0u32;
        for (index, byte) in chunk.iter().enumerate() {
            bits |= value(*byte) << (18 - 6 * index);
        }
        let bytes = [(bits >> 16) as u8, (bits >> 8) as u8, bits as u8];
        out.extend_from_slice(&bytes[..chunk.len() - 1]);
    }
    Some(out)
}

fn py_bytes_repr(bytes: &[u8]) -> String {
    let quote = if bytes.contains(&b'\'') && !bytes.contains(&b'"') {
        '"'
    } else {
        '\''
    };
    let mut out = format!("b{quote}");
    for byte in bytes {
        match byte {
            b'\\' => out.push_str("\\\\"),
            b'\t' => out.push_str("\\t"),
            b'\n' => out.push_str("\\n"),
            b'\r' => out.push_str("\\r"),
            _ if char::from(*byte) == quote => {
                out.push('\\');
                out.push(quote);
            }
            0x20..=0x7e => out.push(char::from(*byte)),
            _ => out.push_str(&format!("\\x{byte:02x}")),
        }
    }
    out.push(quote);
    out
}

fn key_findings(raw: &str) -> Vec<String> {
    if !KEY_SHAPE.is_match(raw) {
        return vec![format!(
            "{} is not the shape of a minisign public key. It must be 56 base64 characters beginning `RW`.",
            py_repr(raw)
        )];
    }
    let Some(decoded) = base64_decode(raw) else {
        return vec![format!(
            "{} is not valid base64, so minisign cannot read it.",
            py_repr(raw)
        )];
    };
    if decoded.len() != 42 {
        return vec![format!(
            "the key decodes to {} bytes, and a minisign public key is 42: `Ed`, an eight-byte key id, \
             and a 32-byte Ed25519 key.",
            decoded.len()
        )];
    }
    if &decoded[..2] != b"Ed" {
        return vec![format!(
            "the key names algorithm {}, and a minisign public key names `Ed`. A signature may carry \
             `ED` instead, which is the prehashed form and is what minisign writes by default, but \
             the key file never does.",
            py_bytes_repr(&decoded[..2])
        )];
    }
    Vec::new()
}

fn key_id_findings(pinned: &str, declared: &str) -> Vec<String> {
    let Some(decoded) = base64_decode(pinned) else {
        return Vec::new();
    };
    if decoded.len() != 42 {
        return Vec::new();
    }
    let shown: String = decoded[2..10]
        .iter()
        .rev()
        .map(|byte| format!("{byte:02X}"))
        .collect();
    if declared.to_uppercase() != shown {
        return vec![format!(
            "key_id is {}, and the id inside public_key is {shown}. That is the order minisign prints, \
             so the file and the tool must agree or nobody can tell which is wrong.",
            py_repr(declared)
        )];
    }
    Vec::new()
}

fn keys_in_text(text: &str) -> BTreeSet<&str> {
    KEY_RUN
        .find_iter(text)
        .map(|found| found.as_str())
        .filter(|run| KEY_SHAPE.is_match(run))
        .collect()
}

fn agreement_findings(pinned: &str, page_text: &str) -> Vec<String> {
    let on_page = keys_in_text(page_text);
    if on_page.is_empty() {
        return vec![format!(
            "{PAGE} shows no minisign public key, so a reader has no way to check a signature the \
             release lane publishes."
        )];
    }
    let wrong: Vec<&str> = on_page
        .iter()
        .copied()
        .filter(|key| *key != pinned)
        .collect();
    if !on_page.contains(pinned) {
        return vec![format!(
            "{PAGE} does not show the pinned key. It signs with {pinned}, and the page offers {}. \
             A reader following the page would reject a signature that is genuine.",
            wrong.join(", ")
        )];
    }
    if !wrong.is_empty() {
        return vec![format!(
            "{PAGE} shows the pinned key and also {}. One key signs every release, so a second key \
             on the page is either stale or an impersonation.",
            wrong.join(", ")
        )];
    }
    Vec::new()
}

fn embedded_findings(pinned: &str, operate_text: &str) -> Vec<String> {
    let found: BTreeSet<&str> = EMBEDDED_KEY
        .captures_iter(operate_text)
        .map(|found| found.get(1).map_or("", |group| group.as_str()))
        .collect();
    if found.is_empty() {
        return vec![format!(
            "{OPERATE} names no RELEASE_SIGNING_KEY, so the operator client verifies a hub download \
             against a key this gate cannot see."
        )];
    }
    let wrong: Vec<&str> = found.into_iter().filter(|key| *key != pinned).collect();
    if wrong.is_empty() {
        return Vec::new();
    }
    vec![format!(
        "{OPERATE} embeds {}, not the pinned {pinned}. A rotation that misses this file strands it: \
         every operator's `whelk server update` then refuses every genuine release, and the failure \
         lands on their machine rather than in CI.",
        wrong.join(", ")
    )]
}

fn check(pinned: &str, page_text: &str, key_id: &str, operate_text: &str) -> Vec<String> {
    let mut findings = key_findings(pinned);
    findings.extend(key_id_findings(pinned, key_id));
    findings.extend(agreement_findings(pinned, page_text));
    findings.extend(embedded_findings(pinned, operate_text));
    findings
}

#[cfg(test)]
mod tests {

    use super::*;

    const REAL: &str = "RWQof2d6E1vZlPwcvChl4E4FDMiPP8Y35oFnpKxk8r9wOrVUFwfYmi9k";
    const REAL_KEY_ID: &str = "94D95B137A677F28";
    const OTHER: &str = "RWTd9nQ0PsPl5xFvxvLmvV7C4bhVBHfvCPGvvvvvvvvvvvvvvvvvvvvv";

    fn embedded(key: &str) -> String {
        format!("const RELEASE_SIGNING_KEY: &str = \"{key}\";")
    }

    #[test]
    fn each_self_test_case_in_both_directions() {
        let good_page = format!("<pre>{REAL}</pre>");
        let not_base64 = format!("RW{}", "!".repeat(54));
        let cases: Vec<(&str, &str, String, String, bool)> = vec![
            (
                "a page carrying the pinned key",
                REAL,
                good_page.clone(),
                embedded(REAL),
                true,
            ),
            (
                "a longer base64 run does not yield its first 56 characters",
                REAL,
                format!("<pre>{REAL}</pre><p>{REAL}AAAAAAAA</p>"),
                embedded(REAL),
                true,
            ),
            (
                "the same key twice on one page",
                REAL,
                format!("<pre>{REAL}</pre><code>{REAL}</code>"),
                embedded(REAL),
                true,
            ),
            (
                "a page with no key at all",
                REAL,
                "<p>download it</p>".to_string(),
                embedded(REAL),
                false,
            ),
            (
                "a page showing a different key",
                REAL,
                format!("<pre>{OTHER}</pre>"),
                embedded(REAL),
                false,
            ),
            (
                "a page showing the pinned key and a second one",
                REAL,
                format!("<pre>{REAL}</pre><pre>{OTHER}</pre>"),
                embedded(REAL),
                false,
            ),
            (
                "a pin that is not base64",
                &not_base64,
                good_page.clone(),
                embedded(REAL),
                false,
            ),
            (
                "a pin of the wrong length",
                "RWQof2d6E1vZlPw",
                good_page.clone(),
                embedded(REAL),
                false,
            ),
            (
                "the operator client embeds the pinned key",
                REAL,
                good_page.clone(),
                embedded(REAL),
                true,
            ),
            (
                "the operator client embeds a different key",
                REAL,
                good_page.clone(),
                embedded(OTHER),
                false,
            ),
            (
                "the operator client embeds no key at all",
                REAL,
                good_page.clone(),
                "let x = 1;".to_string(),
                false,
            ),
        ];
        assert_eq!(cases.len(), 11);
        let wrong: Vec<String> = cases
            .iter()
            .filter_map(|(name, pinned, page, operate, want_clean)| {
                let key_id = if *pinned == REAL { REAL_KEY_ID } else { "" };
                let findings = check(pinned, page, key_id, operate);
                (findings.is_empty() != *want_clean).then(|| format!("{name}: {findings:?}"))
            })
            .collect();
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    #[test]
    fn base64_follows_python_validation() {
        assert_eq!(base64_decode("AAAA"), Some(vec![0, 0, 0]));
        assert_eq!(base64_decode("AAA="), Some(vec![0, 0]));
        assert_eq!(base64_decode("AA=="), Some(vec![0]));
        assert_eq!(base64_decode("TWE="), Some(b"Ma".to_vec()));
        for bad in ["AAAA=", "AAA", "AA=", "A", "A==", "AAA==", "A!AA"] {
            assert_eq!(base64_decode(bad), None, "{bad}");
        }
        assert_eq!(py_bytes_repr(b"ED"), "b'ED'");
        assert_eq!(py_bytes_repr(&[0xff, b'\'']), "b\"\\xff'\"");
    }

    #[test]
    fn a_wrong_algorithm_and_a_wrong_key_id_are_named() {
        let mut key = base64_decode(REAL).expect("the real key decodes");
        key[1] = b'f';
        let alphabet = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut encoded = String::new();
        for chunk in key.chunks(3) {
            let bits =
                (u32::from(chunk[0]) << 16) | (u32::from(chunk[1]) << 8) | u32::from(chunk[2]);
            for shift in [18, 12, 6, 0] {
                encoded.push(char::from(alphabet[((bits >> shift) & 63) as usize]));
            }
        }
        let findings = key_findings(&encoded);
        assert_eq!(findings.len(), 1);
        assert!(
            findings[0].starts_with("the key names algorithm b'Ef',"),
            "{findings:?}"
        );
        assert_eq!(
            key_id_findings(REAL, "94d95b137a677f28"),
            Vec::<String>::new()
        );
        assert_eq!(key_id_findings(REAL, "28").len(), 1);
    }

    #[test]
    fn the_real_tree_holds_one_key() {
        let tree = Tree::at(crate::tree::repo_root());
        let outcome = run(&tree, &[]);
        assert!(outcome.ok, "{:#?}", outcome.lines);
    }
}
