use std::collections::HashMap;
use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;

use super::text::{files_under, line_at, plain, read_text};

pub type ProseHit = (String, usize, String);

const PROSE_MIN_WORDS: usize = 3;
const SENTENCE_END: [char; 3] = ['.', '?', '!'];
const ELLIPSIS: [&str; 2] = ["...", "\u{2026}"];
const ANDROID_RESOURCES: [&str; 2] = ["android/app/src/main/res", "android/core/src/main/res"];

static SWIFT_INTERPOLATION: LazyLock<Regex> = LazyLock::new(|| plain(r"\\\([^)]*\)"));
static KOTLIN_INTERPOLATION: LazyLock<Regex> =
    LazyLock::new(|| plain(r"\$\{[^}]*\}|\$[A-Za-z_][A-Za-z0-9_]*"));
static SWIFT_TEXT: LazyLock<Regex> =
    LazyLock::new(|| plain(r#"\bText\(\s*(?:verbatim:\s*)?"((?:[^"\\]|\\.)*)""#));
static SWIFT_TINT: LazyLock<Regex> = LazyLock::new(|| {
    plain(
        r"foregroundStyle\(\s*WhelkColor\.secondary\s*\)|foregroundColor\(\s*WhelkColor\.secondary\s*\)|\.ledgerData\(",
    )
});
static SWIFT_MODIFIER: LazyLock<Regex> = LazyLock::new(|| plain(r"^\s*\."));
static KOTLIN_TEXT: LazyLock<Regex> = LazyLock::new(|| plain(r"\bText\s*\("));
static KOTLIN_TINT: LazyLock<Regex> =
    LazyLock::new(|| plain(r"color\s*=\s*WhelkTheme\.colors\.secondary\b"));
static KOTLIN_RESOURCE: LazyLock<Regex> =
    LazyLock::new(|| plain(r"\bstringResource\(\s*(?:[\w.]*\.)?R\.string\.([a-z0-9_]+)"));
static KOTLIN_LITERAL: LazyLock<Regex> =
    LazyLock::new(|| plain(r#"text\s*=\s*"((?:[^"\\]|\\.)*)""#));
static ANDROID_STRING: LazyLock<Regex> =
    LazyLock::new(|| plain(r#"(?s)<string\s+name="([a-z0-9_]+)"[^>]*>(.*?)</string>"#));
static ANDROID_NOISE: LazyLock<Regex> =
    LazyLock::new(|| plain(r#"<[^>]+>|%\d+\$[sd]|%[sd]|\\'|\\n|\\""#));

pub fn is_prose(text: &str) -> bool {
    let text = text.trim();
    if text.is_empty() || ELLIPSIS.iter().any(|ellipsis| text.ends_with(ellipsis)) {
        return false;
    }
    text.ends_with(SENTENCE_END) && text.split_whitespace().count() >= PROSE_MIN_WORDS
}

fn modifier_chain<'s>(rest: &'s str, following: &[&'s str]) -> String {
    let mut chain = vec![rest];
    chain.extend(
        following
            .iter()
            .take_while(|line| SWIFT_MODIFIER.is_match(line)),
    );
    chain.join("\n")
}

pub fn swift_findings(relative: &str, text: &str) -> Vec<ProseHit> {
    let lines: Vec<&str> = text.split('\n').collect();
    let mut hits = Vec::new();
    for (index, line) in lines.iter().enumerate() {
        if line.trim_start().starts_with("//") {
            continue;
        }
        for found in SWIFT_TEXT.captures_iter(line) {
            let content = SWIFT_INTERPOLATION.replace_all(&found[1], " ");
            if !is_prose(&content) {
                continue;
            }
            let rest = &line[found.get(0).expect("a match").end()..];
            if SWIFT_TINT.is_match(&modifier_chain(rest, &lines[index + 1..])) {
                hits.push((relative.to_string(), index + 1, content.trim().to_string()));
            }
        }
    }
    hits
}

pub fn android_catalog(root: &Path) -> Result<HashMap<String, String>, String> {
    let mut catalog = HashMap::new();
    for directory in ANDROID_RESOURCES {
        for path in files_under(&root.join(directory), &|name| name == "strings.xml") {
            let body = read_text(&path)?;
            for found in ANDROID_STRING.captures_iter(&body) {
                catalog.insert(
                    found[1].to_string(),
                    ANDROID_NOISE.replace_all(&found[2], " ").trim().to_string(),
                );
            }
        }
    }
    Ok(catalog)
}

fn call_body(text: &str, open_paren: usize) -> &str {
    let bytes = text.as_bytes();
    let mut depth = 0i32;
    let mut index = open_paren;
    let mut in_string = false;
    while index < bytes.len() {
        let byte = bytes[index];
        if in_string {
            if byte == b'\\' {
                index += 2;
                continue;
            }
            if byte == b'"' {
                in_string = false;
            }
        } else if byte == b'"' {
            in_string = true;
        } else if byte == b'(' {
            depth += 1;
        } else if byte == b')' {
            depth -= 1;
            if depth == 0 {
                return &text[open_paren + 1..index];
            }
        }
        index += 1;
    }
    ""
}

fn candidates(body: &str, catalog: &HashMap<String, String>) -> Vec<String> {
    let mut found: Vec<String> = KOTLIN_LITERAL
        .captures(body)
        .map(|it| it[1].to_string())
        .into_iter()
        .collect();
    found.extend(
        KOTLIN_RESOURCE
            .captures_iter(body)
            .filter_map(|it| catalog.get(&it[1]).cloned()),
    );
    found
}

pub fn kotlin_findings(
    relative: &str,
    text: &str,
    catalog: &HashMap<String, String>,
) -> Vec<ProseHit> {
    let mut hits = Vec::new();
    for found in KOTLIN_TEXT.find_iter(text) {
        let body = call_body(text, found.end() - 1);
        if !KOTLIN_TINT.is_match(body) {
            continue;
        }
        let line = line_at(text, found.start());
        let sentence = candidates(body, catalog)
            .iter()
            .map(|candidate| {
                KOTLIN_INTERPOLATION
                    .replace_all(candidate, " ")
                    .into_owned()
            })
            .find(|content| is_prose(content));
        if let Some(content) = sentence {
            hits.push((relative.to_string(), line, content.trim().to_string()));
        }
    }
    hits
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn swift_cases_fire_only_on_tinted_prose() {
        let cases = [
            (
                "a tinted sentence",
                "Text(\"This preview cannot reach the network.\")\n    .foregroundStyle(WhelkColor.secondary)",
                true,
            ),
            (
                "a tinted sentence, modifier on the same line",
                "Text(\"Update Whelk to add these.\").foregroundStyle(WhelkColor.secondary)",
                true,
            ),
            (
                "a tinted sentence wearing ledgerData, which sets secondary itself",
                "Text(\"Starting a new record deletes every conversation.\").ledgerData()",
                true,
            ),
            (
                "a sentence with a value in it",
                "Text(\"Whelk could not reach \\(host) in time.\")\n    .foregroundStyle(WhelkColor.secondary)",
                true,
            ),
            (
                "the same sentence in foreground",
                "Text(\"This preview cannot reach the network.\")\n    .foregroundStyle(WhelkColor.foreground)",
                false,
            ),
            ("a tinted label", "Text(\"On your machine\")\n    .foregroundStyle(WhelkColor.secondary)", false),
            (
                "a tinted label of four words",
                "Text(\"Select a tool call\")\n    .foregroundStyle(WhelkColor.secondary)",
                false,
            ),
            (
                "a tinted model identifier",
                "Text(\"qwen2.5-coder-32b-instruct\")\n    .foregroundStyle(WhelkColor.secondary)",
                false,
            ),
            (
                "a tinted host and port",
                "Text(\"mac-studio.local:1234\")\n    .foregroundStyle(WhelkColor.secondary)",
                false,
            ),
            (
                "a tinted progress label",
                "Text(\"Searching\u{2026}\")\n    .foregroundStyle(WhelkColor.secondary)",
                false,
            ),
            (
                "a tinted field label ending in a colon",
                "Text(\"Connectors allowed:\")\n    .foregroundStyle(WhelkColor.secondary)",
                false,
            ),
            (
                "a sentence in a comment",
                "// Text(\"This is prose.\").foregroundStyle(WhelkColor.secondary)",
                false,
            ),
            (
                "a sentence whose element ends before the tint",
                "Text(\"This preview cannot reach the network.\")\nButton(\"Retry\") {}\n    .foregroundStyle(WhelkColor.secondary)",
                false,
            ),
        ];
        let wrong: Vec<String> = cases
            .iter()
            .filter(|(_, source, fire)| {
                swift_findings("Whelk/Views/Anything.swift", source).is_empty() == *fire
            })
            .map(|(label, _, fire)| format!("swift, {label}: expected fire={fire}"))
            .collect();
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    type KotlinCase = (
        &'static str,
        &'static str,
        &'static [(&'static str, &'static str)],
        bool,
    );

    #[test]
    fn kotlin_cases_fire_only_on_tinted_prose() {
        let cases: [KotlinCase; 8] = [
            (
                "a tinted sentence from a resource",
                "Text(\n            text = stringResource(R.string.artifact_isolated),\n            color = WhelkTheme.colors.secondary,\n        )",
                &[("artifact_isolated", "This preview cannot reach the network.")],
                true,
            ),
            (
                "a tinted sentence written at the site",
                "Text(\n            text = \"This preview cannot reach the network.\",\n            color = WhelkTheme.colors.secondary,\n        )",
                &[],
                true,
            ),
            (
                "a sentence whose resource carries a value",
                "Text(\n            text = stringResource(R.string.search_none, query),\n            color = WhelkTheme.colors.secondary,\n        )",
                &[("search_none", "No conversation matches %1$s.")],
                true,
            ),
            (
                "the same sentence in foreground",
                "Text(\n            text = stringResource(R.string.artifact_isolated),\n            color = WhelkTheme.colors.foreground,\n        )",
                &[("artifact_isolated", "This preview cannot reach the network.")],
                false,
            ),
            (
                "a tinted label",
                "Text(\n            text = stringResource(R.string.on_your_machine),\n            color = WhelkTheme.colors.secondary,\n        )",
                &[("on_your_machine", "On your machine")],
                false,
            ),
            (
                "a tinted path, which is machine truth",
                "Text(\n            text = failure.path,\n            color = WhelkTheme.colors.secondary,\n        )",
                &[],
                false,
            ),
            (
                "a resource this build cannot resolve",
                "Text(\n            text = stringResource(R.string.somewhere_else),\n            color = WhelkTheme.colors.secondary,\n        )",
                &[],
                false,
            ),
            (
                "a sentence holding a closing parenthesis",
                "Text(\n            text = stringResource(R.string.note),\n            color = WhelkTheme.colors.secondary,\n        )",
                &[("note", "The hub answered (eventually) with nothing.")],
                true,
            ),
        ];
        let path = "android/app/src/main/kotlin/app/whelk/ui/Anything.kt";
        let wrong: Vec<String> = cases
            .iter()
            .filter(|(_, source, entries, fire)| {
                let catalog = entries
                    .iter()
                    .map(|(name, text)| (name.to_string(), text.to_string()))
                    .collect();
                kotlin_findings(path, source, &catalog).is_empty() == *fire
            })
            .map(|(label, _, _, fire)| format!("kotlin, {label}: expected fire={fire}"))
            .collect();
        assert!(wrong.is_empty(), "{wrong:#?}");
    }
}
