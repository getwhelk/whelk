use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

use super::args::{parse, self_test_moved};
use super::text::{plain, py_split, read_text};
use super::Outcome;
use crate::tree::Tree;

const GATE: &str = "lint-migrations";
const RECORD: &str = "whelk-record/src/store.rs";
const PINS: &str = "scripts/migration-pins.json";

static RECORD_STEP: LazyLock<Regex> = LazyLock::new(|| plain(r"if version < (\d+) \{"));

pub fn run(tree: &Tree, args: &[String]) -> Outcome {
    let parsed = match parse(GATE, args, &[], &["--update", "--self-test"]) {
        Ok(parsed) => parsed,
        Err(problem) => return Outcome::usage(problem),
    };
    if parsed.flag("--self-test") {
        return Outcome::usage(self_test_moved(GATE));
    }
    let now = match current(&tree.root) {
        Ok(now) => now,
        Err(problem) => return Outcome::refuse(vec![problem]),
    };
    if parsed.flag("--update") {
        return update(&tree.root, &now);
    }
    let pins = tree.path(PINS);
    if !pins.is_file() {
        return Outcome::fail(vec!["no pins yet; run with --update".to_string()]);
    }
    match read_pins(&pins) {
        Ok(pinned) => compare(&pinned, &now),
        Err(problem) => Outcome::refuse(vec![problem]),
    }
}

struct Steps(Vec<(String, String)>);

impl Steps {
    fn insert(&mut self, name: String, body: String) {
        match self.0.iter_mut().find(|(have, _)| *have == name) {
            Some(slot) => slot.1 = body,
            None => self.0.push((name, body)),
        }
    }

    fn iter(&self) -> impl Iterator<Item = &(String, String)> {
        self.0.iter()
    }

    fn get(&self, name: &str) -> Option<&str> {
        self.0
            .iter()
            .find(|(have, _)| have == name)
            .map(|(_, value)| value.as_str())
    }
}

fn masked(text: &str) -> Vec<u8> {
    let bytes = text.as_bytes();
    let mut out = bytes.to_vec();
    let size = bytes.len();
    let find = |needle: &[u8], from: usize| -> Option<usize> {
        bytes
            .get(from..)
            .and_then(|rest| rest.windows(needle.len()).position(|it| it == needle))
            .map(|at| at + from)
    };
    let mut i = 0;
    while i < size {
        let end = if bytes[i..].starts_with(b"\"\"\"") {
            find(b"\"\"\"", i + 3).map_or(size, |at| at + 3)
        } else if bytes[i..].starts_with(b"//") {
            find(b"\n", i).unwrap_or(size)
        } else if bytes[i..].starts_with(b"/*") {
            find(b"*/", i + 2).map_or(size, |at| at + 2)
        } else if bytes[i] == b'"' {
            let mut end = i + 1;
            while end < size && bytes[end] != b'"' {
                end += if bytes[end] == b'\\' { 2 } else { 1 };
            }
            (end + 1).min(size)
        } else {
            i += 1;
            continue;
        };
        for slot in &mut out[i..end] {
            if *slot != b'\n' {
                *slot = b' ';
            }
        }
        i = end;
    }
    out
}

fn body_after(text: &str, mask: &[u8], start: usize) -> String {
    let mut depth = 1;
    let mut i = start;
    while depth > 0 && i < mask.len() {
        match mask[i] {
            b'{' => depth += 1,
            b'}' => depth -= 1,
            _ => {}
        }
        i += 1;
    }
    let end = if depth == 0 {
        i - 1
    } else {
        text.get(start..)
            .and_then(|rest| rest.char_indices().last())
            .map_or(start, |(at, _)| start + at)
    };
    text.get(start..end).unwrap_or_default().to_string()
}

fn is_code(text: &str, mask: &[u8], position: usize) -> bool {
    mask[position] == text.as_bytes()[position]
}

fn record_steps(text: &str) -> Steps {
    let mut steps = Steps(Vec::new());
    let mask = masked(text);
    for hit in RECORD_STEP.captures_iter(text) {
        let whole = hit.get(0).expect("the whole match");
        if !is_code(text, &mask, whole.start()) {
            continue;
        }
        steps.insert(
            format!("record.v{}", &hit[1]),
            body_after(text, &mask, whole.end()),
        );
    }
    steps
}

fn digest(body: &str) -> String {
    let joined = py_split(body).join(" ");
    let hash = Sha256::digest(joined.as_bytes());
    hash.iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>()[..16]
        .to_string()
}

fn current(root: &Path) -> Result<Steps, String> {
    let steps = record_steps(&read_text(&root.join(RECORD))?);
    Ok(Steps(
        steps
            .0
            .into_iter()
            .map(|(name, body)| {
                let hash = digest(&body);
                (name, hash)
            })
            .collect(),
    ))
}

fn update(root: &Path, now: &Steps) -> Outcome {
    let mut sorted: Vec<&(String, String)> = now.iter().collect();
    sorted.sort_by(|left, right| left.0.cmp(&right.0));
    let map: Map<String, Value> = sorted
        .into_iter()
        .map(|(name, hash)| (name.clone(), Value::String(hash.clone())))
        .collect();
    let text = format!(
        "{}\n",
        serde_json::to_string_pretty(&Value::Object(map)).expect("a map serializes")
    );
    match std::fs::write(root.join(PINS), text) {
        Ok(()) => Outcome::pass(vec![format!("pinned {} migration steps", now.0.len())]),
        Err(error) => Outcome::refuse(vec![format!(
            "{PINS} cannot be written: {error}. Check the file permissions, then run the gate again."
        )]),
    }
}

fn read_pins(path: &Path) -> Result<Vec<(String, Value)>, String> {
    let text = read_text(path)?;
    let value: Value = serde_json::from_str(&text).map_err(|error| {
        format!(
            "{PINS} is not valid JSON: {error}. Restore it from git, or run `xtask {GATE} --update`."
        )
    })?;
    match value {
        Value::Object(map) => Ok(map.into_iter().collect()),
        _ => Err(format!(
            "{PINS} is not a JSON object. Restore it from git, or run `xtask {GATE} --update`."
        )),
    }
}

fn compare(pinned: &[(String, Value)], now: &Steps) -> Outcome {
    let changed: Vec<&str> = pinned
        .iter()
        .filter(|(name, hash)| {
            now.get(name)
                .is_some_and(|have| hash.as_str() != Some(have))
        })
        .map(|(name, _)| name.as_str())
        .collect();
    let removed: Vec<&str> = pinned
        .iter()
        .filter(|(name, _)| now.get(name).is_none())
        .map(|(name, _)| name.as_str())
        .collect();
    if !changed.is_empty() || !removed.is_empty() {
        let mut lines = vec!["==> shipped migrations were edited in place".to_string()];
        lines.extend(changed.iter().map(|name| format!("  {name}: changed")));
        lines.extend(removed.iter().map(|name| format!("  {name}: removed")));
        lines.extend(
            [
                "",
                "  A migration that has reached a device cannot be edited. A record",
                "  already at that version never runs that step again, so the change",
                "  reaches none of the installs it was written for. Android's v3 step",
                "  was edited this way and silently did nothing on every device.",
                "",
                "  Add a new step instead, and bump DATABASE_VERSION.",
                "  If a step genuinely never shipped, re-pin: xtask lint-migrations --update",
            ]
            .map(str::to_string),
        );
        return Outcome::fail(lines);
    }
    let added: Vec<String> = now
        .iter()
        .filter(|(name, _)| !pinned.iter().any(|(have, _)| have == name))
        .map(|(name, _)| format!("  new migration: {name}"))
        .collect();
    if !added.is_empty() {
        let mut lines = added;
        lines.push("  Re-pin with: xtask lint-migrations --update".to_string());
        return Outcome::fail(lines);
    }
    Outcome::pass(vec![format!(
        "Migration lint clean ({} steps pinned).",
        now.0.len()
    )])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_brace_in_a_string_or_comment_does_not_close_a_step() {
        let text = "if version < 3 {\n    connection.execute_batch(\"UPDATE t SET x = '}'\")?; // a } note\n    /* } */\n    done();\n}\nafter();\n";
        let steps = record_steps(text);
        let body = steps.get("record.v3").expect("the step");
        assert!(body.contains("done();"), "{body}");
        assert!(!body.contains("after();"), "{body}");
    }

    #[test]
    fn a_step_inside_a_comment_is_not_a_step() {
        let text = "// if version < 9 { x }\nif version < 2 { y }\n";
        let steps = record_steps(text);
        let names: Vec<&str> = steps.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names, vec!["record.v2"]);
    }

    #[test]
    fn masking_keeps_every_offset_and_every_newline() {
        let text = "a \"é}\" // ü\nb";
        let mask = masked(text);
        assert_eq!(mask.len(), text.len());
        assert_eq!(mask.iter().filter(|byte| **byte == b'\n').count(), 1);
        assert!(!mask.contains(&b'}'));
    }

    #[test]
    fn the_digest_ignores_whitespace() {
        assert_eq!(digest("a  b\n\tc"), digest(" a b c "));
        assert_eq!(digest("").len(), 16);
        assert_eq!(digest(""), "e3b0c44298fc1c14");
    }

    #[test]
    fn an_edit_a_removal_and_an_addition_are_each_refused() {
        let now = Steps(vec![
            ("record.v2".to_string(), "aaaa".to_string()),
            ("record.v3".to_string(), "bbbb".to_string()),
        ]);
        let pinned = |pairs: &[(&str, &str)]| -> Vec<(String, Value)> {
            pairs
                .iter()
                .map(|(name, hash)| (name.to_string(), Value::String(hash.to_string())))
                .collect()
        };
        let clean = compare(
            &pinned(&[("record.v2", "aaaa"), ("record.v3", "bbbb")]),
            &now,
        );
        assert!(clean.ok);
        let edited = compare(
            &pinned(&[("record.v2", "zzzz"), ("record.v3", "bbbb")]),
            &now,
        );
        assert!(!edited.ok);
        assert_eq!(edited.lines[1], "  record.v2: changed");
        let removed = compare(
            &pinned(&[
                ("record.v2", "aaaa"),
                ("record.v3", "bbbb"),
                ("record.v1", "cccc"),
            ]),
            &now,
        );
        assert_eq!(removed.lines[1], "  record.v1: removed");
        let added = compare(&pinned(&[("record.v2", "aaaa")]), &now);
        assert_eq!(added.lines[0], "  new migration: record.v3");
    }
}
