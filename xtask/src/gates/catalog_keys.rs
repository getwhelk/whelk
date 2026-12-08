use std::collections::{BTreeSet, HashSet};
use std::sync::LazyLock;

use regex::Regex;
use serde_json::{json, Map, Value};

use super::apple_copy::{self, Localizing};
use super::text::{files_under, line_at, plain, read_text, relative};
use super::Outcome;
use crate::tree::Tree;

const APP: &str = "Whelk";
const WIDGETS: &str = "WhelkWidgets";

const PACKAGES: [(&str, &str, &str); 4] = [
    (APP, "Whelk", "Whelk/Resources/Localizable.xcstrings"),
    (
        "WhelkKit",
        "WhelkKit/Sources/WhelkKit",
        "WhelkKit/Sources/WhelkKit/Resources/Localizable.xcstrings",
    ),
    (
        "WhelkSSH",
        "WhelkSSH/Sources/WhelkSSH",
        "WhelkSSH/Sources/WhelkSSH/Resources/Localizable.xcstrings",
    ),
    (
        WIDGETS,
        "WhelkWidgets",
        "WhelkWidgets/Resources/Localizable.xcstrings",
    ),
];

const SPECIFIERS: [&str; 9] = ["%@", "%lld", "%llu", "%lf", "%ld", "%lu", "%u", "%d", "%f"];
const TEXT_TYPES: [&str; 2] = ["String", "Substring"];
const INTEGER_TYPES: [&str; 3] = ["Int", "Int64", "Int32"];

static CALL: LazyLock<Regex> = LazyLock::new(|| plain(r"String\(\s*localized:\s*"));
static IDENTIFIER: LazyLock<Regex> = LazyLock::new(|| plain(r"^[A-Za-z_][A-Za-z0-9_]*$"));

#[derive(Clone, Debug, PartialEq)]
enum Part {
    Text(String),
    Value(String),
}

fn escape(following: u8) -> Option<char> {
    match following {
        b'n' => Some('\n'),
        b't' => Some('\t'),
        b'r' => Some('\r'),
        b'0' => Some('\0'),
        b'"' => Some('"'),
        b'\'' => Some('\''),
        b'\\' => Some('\\'),
        _ => None,
    }
}

fn flush(parts: &mut Vec<Part>, buffer: &mut String) {
    if !buffer.is_empty() {
        parts.push(Part::Text(std::mem::take(buffer)));
    }
}

fn unicode_escape(text: &str, index: usize) -> Option<(char, usize)> {
    let close = index + text.get(index..)?.find('}')?;
    let code = u32::from_str_radix(text.get(index + 3..close)?, 16).ok()?;
    Some((char::from_u32(code)?, close + 1))
}

fn read_literal(text: &str, start: usize) -> Option<(Vec<Part>, usize)> {
    let bytes = text.as_bytes();
    if text.get(start..)?.starts_with("\"\"\"") || *bytes.get(start)? != b'"' {
        return None;
    }
    let mut parts = Vec::new();
    let mut buffer = String::new();
    let mut index = start + 1;
    while index < bytes.len() {
        let char = text[index..].chars().next()?;
        match char {
            '\n' => return None,
            '"' => {
                flush(&mut parts, &mut buffer);
                return Some((parts, index + 1));
            }
            '\\' => {}
            _ => {
                buffer.push(char);
                index += char.len_utf8();
                continue;
            }
        }
        let following = *bytes.get(index + 1)?;
        if following == b'(' {
            flush(&mut parts, &mut buffer);
            let (expression, next) = read_interpolation(text, index + 2)?;
            parts.push(Part::Value(expression));
            index = next;
        } else if following == b'u' {
            let (decoded, next) = unicode_escape(text, index)?;
            buffer.push(decoded);
            index = next;
        } else {
            buffer.push(escape(following)?);
            index += 2;
        }
    }
    None
}

fn read_interpolation(text: &str, mut index: usize) -> Option<(String, usize)> {
    let bytes = text.as_bytes();
    let begin = index;
    let mut depth = 1;
    while index < bytes.len() {
        match bytes[index] {
            b'"' => {
                index = read_literal(text, index)?.1;
                continue;
            }
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    return Some((text[begin..index].trim().to_string(), index + 1));
                }
            }
            _ => {}
        }
        index += 1;
    }
    None
}

fn declared_type(source: &str, name: &str) -> Option<String> {
    let word = regex::escape(name);
    let mut kinds: HashSet<String> = HashSet::new();
    let typed = plain(&format!(r"\b{word}\s*:\s*([A-Za-z0-9_]+)\s*[,)=\n{{]"));
    kinds.extend(
        typed
            .captures_iter(source)
            .map(|found| found[1].to_string()),
    );
    let cast = plain(&format!(
        r"\blet\s+{word}\s*=[^\n]*\bas\?\s*([A-Za-z0-9_]+)\s*\?\?"
    ));
    kinds.extend(cast.captures_iter(source).map(|found| found[1].to_string()));
    if plain(&format!(r"\blet\s+{word}\s*=\s*arguments\[")).is_match(source) {
        kinds.insert("String".to_string());
    }
    if kinds.len() == 1 {
        kinds.into_iter().next()
    } else {
        None
    }
}

fn specifier_for(expression: &str, source: &str) -> Option<&'static str> {
    if !IDENTIFIER.is_match(expression) {
        return None;
    }
    let kind = declared_type(source, expression)?;
    if TEXT_TYPES.contains(&kind.as_str()) {
        return Some("%@");
    }
    if INTEGER_TYPES.contains(&kind.as_str()) {
        return Some("%lld");
    }
    None
}

fn any_specifier() -> String {
    let alternatives: Vec<String> = SPECIFIERS
        .iter()
        .map(|specifier| regex::escape(specifier))
        .collect();
    format!("(?:{})", alternatives.join("|"))
}

fn key_pattern(parts: &[Part], source: &str) -> Regex {
    let mut pattern = String::new();
    for part in parts {
        match part {
            Part::Text(value) => pattern.push_str(&regex::escape(value).replace('%', "%%?")),
            Part::Value(value) => match specifier_for(value, source) {
                Some(exact) => pattern.push_str(&regex::escape(exact)),
                None => pattern.push_str(&any_specifier()),
            },
        }
    }
    plain(&format!(r"\A(?:{pattern})\z"))
}

fn describe(parts: &[Part], source: &str) -> String {
    parts
        .iter()
        .map(|part| match part {
            Part::Text(value) => value.clone(),
            Part::Value(value) => specifier_for(value, source).unwrap_or("%@").to_string(),
        })
        .collect()
}

type Found = (usize, Vec<Part>);

fn calls(source: &str) -> Vec<Found> {
    let mut found = Vec::new();
    for call in CALL.find_iter(source) {
        let Some((parts, end)) = read_literal(source, call.end()) else {
            continue;
        };
        let tail = source[end..].trim_start();
        if tail.starts_with(',') || tail.starts_with(')') {
            found.push((line_at(source, call.start()), parts));
        }
    }
    found
}

fn swiftui_keys(source: &str, names: &Localizing) -> Vec<Found> {
    let debug = apple_copy::debug_lines(source);
    apple_copy::catalog_keys(source, names)
        .iter()
        .filter_map(|literal| {
            let line = apple_copy::line_of(source, literal);
            if debug.contains(&line) {
                return None;
            }
            read_literal(source, literal.start).map(|(parts, _)| (line, parts))
        })
        .collect()
}

fn localizations(entry: &Value) -> Vec<&String> {
    entry
        .get("localizations")
        .and_then(Value::as_object)
        .map(|it| it.keys().collect())
        .unwrap_or_default()
}

fn languages(catalog: &Value, strings: &Map<String, Value>) -> BTreeSet<String> {
    let source_language = catalog
        .get("sourceLanguage")
        .and_then(Value::as_str)
        .unwrap_or("en");
    strings
        .values()
        .flat_map(localizations)
        .filter(|language| language.as_str() != source_language)
        .cloned()
        .collect()
}

fn untranslated(entry: &Value, wanted: &BTreeSet<String>) -> Vec<String> {
    if entry.get("shouldTranslate") == Some(&Value::Bool(false)) {
        return Vec::new();
    }
    let present = localizations(entry);
    wanted
        .iter()
        .filter(|language| !present.contains(language))
        .cloned()
        .collect()
}

struct Catalog<'a> {
    path: &'a str,
    strings: &'a Map<String, Value>,
    wanted: BTreeSet<String>,
}

fn plain_key(parts: &[Part]) -> Option<String> {
    parts
        .iter()
        .map(|part| match part {
            Part::Text(value) if !value.contains('%') => Some(value.as_str()),
            _ => None,
        })
        .collect()
}

fn matching_entries<'a>(parts: &[Part], source: &str, catalog: &Catalog<'a>) -> Vec<&'a Value> {
    if let Some(key) = plain_key(parts) {
        return catalog.strings.get(&key).into_iter().collect();
    }
    let pattern = key_pattern(parts, source);
    catalog
        .strings
        .iter()
        .filter(|(key, _)| pattern.is_match(key))
        .map(|(_, entry)| entry)
        .collect()
}

fn check_key(
    relative: &str,
    line: usize,
    parts: &[Part],
    source: &str,
    catalog: &Catalog,
) -> Option<String> {
    let matches = matching_entries(parts, source, catalog);
    let shown = serde_json::to_string(&describe(parts, source)).expect("a string serializes");
    let path = catalog.path;
    if matches.is_empty() {
        return Some(format!(
            "{relative}:{line}: no entry in {path} for {shown}. Add the key, with a comment and every language, to that catalog."
        ));
    }
    let missing = matches
        .iter()
        .map(|entry| untranslated(entry, &catalog.wanted))
        .reduce(|best, next| if next.len() < best.len() { next } else { best })
        .unwrap_or_default();
    if missing.is_empty() {
        return None;
    }
    Some(format!(
        "{relative}:{line}: the entry in {path} for {shown} has no {}. A build in that language shows the English text. \
         Add each translation, or set shouldTranslate to false for a literal value.",
        missing.join(", ")
    ))
}

fn load_catalog(tree: &Tree, catalog_path: &str) -> Result<Value, String> {
    let Some(text) = tree.read(catalog_path) else {
        if tree.exists(catalog_path) {
            return Err(format!(
                "{catalog_path} cannot be read as UTF-8 text. Restore it from git."
            ));
        }
        return Ok(json!({"sourceLanguage": "en", "strings": {}}));
    };
    serde_json::from_str(&text).map_err(|error| {
        format!("{catalog_path} is not valid JSON: {error}. Restore it from git or fix the syntax.")
    })
}

fn package_findings(
    tree: &Tree,
    package: &str,
    sources: &str,
    catalog_path: &str,
) -> Result<Vec<String>, String> {
    let root = tree.root.as_path();
    let document = load_catalog(tree, catalog_path)?;
    let strings = document.get("strings").and_then(Value::as_object).ok_or_else(|| {
        format!("{catalog_path} has no \"strings\" object. Restore it from git, or build the app once in Xcode.")
    })?;
    let catalog = Catalog {
        path: catalog_path,
        strings,
        wanted: languages(&document, strings),
    };
    let mut texts = Vec::new();
    for path in files_under(&root.join(sources), &|name| name.ends_with(".swift")) {
        texts.push((relative(root, &path), read_text(&path)?));
    }
    let names = [APP, WIDGETS].contains(&package).then(|| {
        apple_copy::localizing_names(
            &texts
                .iter()
                .map(|(_, text)| text.as_str())
                .collect::<Vec<_>>(),
        )
    });
    let mut problems = Vec::new();
    for (relative, source) in &texts {
        let mut found = calls(source);
        if let Some(names) = &names {
            found.extend(swiftui_keys(source, names));
        }
        problems.extend(
            found
                .iter()
                .filter_map(|(line, parts)| check_key(relative, *line, parts, source, &catalog)),
        );
    }
    Ok(problems)
}

fn findings(tree: &Tree) -> Result<Vec<String>, String> {
    let mut problems = Vec::new();
    for (package, sources, catalog_path) in PACKAGES {
        if tree.path(sources).is_dir() {
            problems.extend(package_findings(tree, package, sources, catalog_path)?);
        }
    }
    Ok(problems)
}

pub fn run(tree: &Tree, _: &[String]) -> Outcome {
    match findings(tree) {
        Ok(problems) if problems.is_empty() => Outcome::pass(vec![
            "lint-catalog-keys: every catalog key in Whelk, WhelkWidgets, WhelkKit and WhelkSSH has an entry in every language."
                .to_string(),
        ]),
        Ok(problems) => {
            let count = problems.len();
            let mut lines = problems;
            lines.push(format!("lint-catalog-keys: {count} key(s) with no entry or a missing language."));
            Outcome::fail(lines)
        }
        Err(problem) => Outcome::fail(vec![problem]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn translated(languages: &[&str]) -> Value {
        let localizations: Map<String, Value> = languages
            .iter()
            .map(|language| {
                (
                    language.to_string(),
                    json!({"stringUnit": {"state": "translated", "value": "x"}}),
                )
            })
            .collect();
        json!({ "localizations": localizations })
    }

    fn count(package: &str, swift: &str, strings: Value) -> usize {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let root = dir.path();
        let (_, sources, catalog) = PACKAGES
            .iter()
            .find(|(name, _, _)| *name == package)
            .expect("a package");
        std::fs::create_dir_all(root.join(sources)).expect("the sources");
        std::fs::write(root.join(sources).join("Case.swift"), swift).expect("the source");
        std::fs::create_dir_all(root.join(catalog).parent().expect("a parent"))
            .expect("the catalog directory");
        let document = json!({"sourceLanguage": "en", "strings": strings, "version": "1.0"});
        std::fs::write(root.join(catalog), document.to_string()).expect("the catalog");
        findings(&Tree::at(root.to_path_buf()))
            .expect("the fixture reads")
            .len()
    }

    fn keys(names: &[&str]) -> Value {
        Value::Object(
            names
                .iter()
                .map(|name| (name.to_string(), json!({})))
                .collect(),
        )
    }

    fn call(key: &str) -> String {
        format!("String(\n  localized:\n    \"{key}\",\n  bundle: .module,\n  comment: \"c\")\n")
    }

    #[test]
    fn wire_module_cases() {
        let cases: Vec<(&str, String, Vec<&str>, usize)> = vec![
            ("plain key present", call("Hello."), vec!["Hello."], 0),
            ("plain key missing", call("Hello."), vec!["Goodbye."], 1),
            (
                "string argument",
                format!(
                    "let status = arguments[\"status\"]\n{}",
                    call("HTTP \\(status).")
                ),
                vec!["HTTP %@."],
                0,
            ),
            (
                "string argument against an integer key",
                format!(
                    "let status = arguments[\"status\"]\n{}",
                    call("HTTP \\(status).")
                ),
                vec!["HTTP %lld."],
                1,
            ),
            (
                "integer parameter",
                format!("func f(count: Int) {{}}\n{}", call("\\(count) files")),
                vec!["%lld files"],
                0,
            ),
            (
                "integer parameter against a string key",
                format!("func f(count: Int) {{}}\n{}", call("\\(count) files")),
                vec!["%@ files"],
                1,
            ),
            (
                "cast with a default",
                format!(
                    "let port = body[\"port\"] as? String ?? \"\"\n{}",
                    call("\\(port) open")
                ),
                vec!["%lld open"],
                1,
            ),
            (
                "two declarations disagree",
                format!(
                    "func f(n: Int) {{}}\nlet n = arguments[\"n\"]\n{}",
                    call("\\(n) open")
                ),
                vec!["%lld open"],
                0,
            ),
            (
                "unknown type takes any specifier",
                call("\\(thing.name) left"),
                vec!["%@ left"],
                0,
            ),
            (
                "unknown type still needs the key",
                call("\\(thing.name) left"),
                vec!["%@ right"],
                1,
            ),
            (
                "escaped quote",
                call("Say \\\"hi\\\"."),
                vec!["Say \"hi\"."],
                0,
            ),
            (
                "nested literal in an interpolation",
                call("A \\(x ?? \"b\") c"),
                vec!["A %@ c"],
                0,
            ),
            (
                "concatenation is skipped",
                "String(localized: \"a\" + b, bundle: .module, comment: \"c\")\n".to_string(),
                vec![],
                0,
            ),
            (
                "a variable key is skipped",
                "String(localized: key, bundle: .module, comment: \"c\")\n".to_string(),
                vec![],
                0,
            ),
        ];
        let wrong: Vec<String> = cases
            .iter()
            .filter_map(|(name, swift, names, expected)| {
                let got = count("WhelkKit", swift, keys(names));
                (got != *expected)
                    .then(|| format!("{name}: expected {expected} finding(s), got {got}"))
            })
            .collect();
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    fn app_cases() -> Vec<(&'static str, &'static str, Value, usize)> {
        let both = translated(&["de", "fr"]);
        vec![
            ("a Text key present in every language", "Text(\"Open the log\")\n", json!({"Open the log": both}), 0),
            ("a Text key missing", "Text(\"Open the log\")\n", json!({"Other": both}), 1),
            (
                "a Text key without one language",
                "Text(\"Open the log\")\n",
                json!({"Open the log": translated(&["de"]), "Other": both}),
                1,
            ),
            (
                "the source language is not required",
                "Text(\"Open the log\")\n",
                json!({"Open the log": both, "Other": translated(&["en", "de", "fr"])}),
                0,
            ),
            (
                "a literal value needs no translation",
                "Text(\"8080 / 8081\")\n",
                json!({"8080 / 8081": {"shouldTranslate": false}, "Other": both}),
                0,
            ),
            (
                "both literals of a ternary are keys",
                "Text(on ? \"Turn it off\" : \"Turn it on\")\n",
                json!({"Turn it off": both}),
                1,
            ),
            ("an integer interpolation", "Text(\"\\(count) turns\")\n", json!({"%lld turns": both}), 0),
            ("a plain String argument is not a key", "Text(name ?? \"No model\")\n", json!({"Other": both}), 0),
            (
                "a label typed LocalizedStringKey is a key",
                "struct Row: View {\n  let title: LocalizedStringKey\n}\nRow(title: \"Open the log\")\n",
                json!({"Other": both}),
                1,
            ),
            (
                "a String(localized:) key needs every language",
                "String(localized: \"Open the log\", comment: \"c\")\n",
                json!({"Open the log": translated(&["de"]), "Other": both}),
                1,
            ),
            (
                "a DEBUG-only Text is not checked",
                "#if DEBUG\n  Text(\"Seed the log\")\n#endif\n",
                json!({"Other": both}),
                0,
            ),
        ]
    }

    fn wrong_app_cases(package: &str) -> Vec<String> {
        app_cases()
            .into_iter()
            .filter_map(|(name, swift, strings, expected)| {
                let got = count(package, swift, strings);
                (got != expected).then(|| {
                    format!("{package}, {name}: expected {expected} finding(s), got {got}")
                })
            })
            .collect()
    }

    #[test]
    fn app_cases_in_the_app() {
        let wrong = wrong_app_cases(APP);
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    #[test]
    fn app_cases_in_the_widgets() {
        let wrong = wrong_app_cases(WIDGETS);
        assert!(wrong.is_empty(), "{wrong:#?}");
    }
}
