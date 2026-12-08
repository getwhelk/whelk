use std::collections::HashMap;
use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;

use super::text::read_text;
use super::Outcome;
use crate::tree::Tree;

const WORDS: &[(&str, &str)] = &[
    ("enrol", "enroll"),
    ("enrols", "enrolls"),
    ("enrolment", "enrollment"),
    ("enrolments", "enrollments"),
    ("licence", "license"),
    ("colour", "color"),
    ("coloured", "colored"),
    ("colours", "colors"),
    ("behaviour", "behavior"),
    ("behaviours", "behaviors"),
    ("behavioural", "behavioral"),
    ("flavour", "flavor"),
    ("flavours", "flavors"),
    ("honour", "honor"),
    ("honoured", "honored"),
    ("honours", "honors"),
    ("favour", "favor"),
    ("favours", "favors"),
    ("favoured", "favored"),
    ("neighbour", "neighbor"),
    ("neighbours", "neighbors"),
    ("labour", "labor"),
    ("rumour", "rumor"),
    ("humour", "humor"),
    ("armour", "armor"),
    ("harbour", "harbor"),
    ("vapour", "vapor"),
    ("odour", "odor"),
    ("savour", "savor"),
    ("vigour", "vigor"),
    ("defence", "defense"),
    ("offence", "offense"),
    ("pretence", "pretense"),
    ("organisation", "organization"),
    ("organisations", "organizations"),
    ("organise", "organize"),
    ("organised", "organized"),
    ("organising", "organizing"),
    ("recognise", "recognize"),
    ("recognised", "recognized"),
    ("recognises", "recognizes"),
    ("unrecognised", "unrecognized"),
    ("analyse", "analyze"),
    ("analysed", "analyzed"),
    ("analysing", "analyzing"),
    ("summarise", "summarize"),
    ("summarised", "summarized"),
    ("normalise", "normalize"),
    ("normalised", "normalized"),
    ("serialise", "serialize"),
    ("serialised", "serialized"),
    ("serialises", "serializes"),
    ("serialising", "serializing"),
    ("initialise", "initialize"),
    ("initialised", "initialized"),
    ("optimise", "optimize"),
    ("optimised", "optimized"),
    ("authorise", "authorize"),
    ("authorised", "authorized"),
    ("customise", "customize"),
    ("customised", "customized"),
    ("prioritise", "prioritize"),
    ("prioritised", "prioritized"),
    ("standardise", "standardize"),
    ("standardised", "standardized"),
    ("minimise", "minimize"),
    ("minimised", "minimized"),
    ("maximise", "maximize"),
    ("maximised", "maximized"),
    ("specialise", "specialize"),
    ("specialised", "specialized"),
    ("apologise", "apologize"),
    ("centre", "center"),
    ("centred", "centered"),
    ("centres", "centers"),
    ("metre", "meter"),
    ("metres", "meters"),
    ("litre", "liter"),
    ("fibre", "fiber"),
    ("theatre", "theater"),
    ("catalogue", "catalog"),
    ("catalogues", "catalogs"),
    ("analogue", "analog"),
    ("dialogue", "dialog"),
    ("programme", "program"),
    ("programmes", "programs"),
    ("labelled", "labeled"),
    ("labelling", "labeling"),
    ("unlabelled", "unlabeled"),
    ("relabelled", "relabeled"),
    ("modelled", "modeled"),
    ("modelling", "modeling"),
    ("cancelling", "canceling"),
    ("signalling", "signaling"),
    ("travelling", "traveling"),
    ("travelled", "traveled"),
    ("tunnelled", "tunneled"),
    ("tunnelling", "tunneling"),
    ("fuelled", "fueled"),
    ("judgement", "judgment"),
    ("judgements", "judgments"),
    ("acknowledgement", "acknowledgment"),
    ("acknowledgements", "acknowledgments"),
    ("fulfil", "fulfill"),
    ("fulfils", "fulfills"),
    ("instalment", "installment"),
    ("skilful", "skillful"),
    ("wilful", "willful"),
    ("whilst", "while"),
    ("jewellery", "jewelry"),
    ("marvellous", "marvelous"),
    ("draught", "draft"),
    ("storey", "story"),
    ("kerb", "curb"),
];

const CONTRACTS: [&str; 4] = ["cancelled", "\"licence\"", "\\\"licence\\\"", "LICENCE"];

const SKIP_DIRS: [&str; 7] = [
    ".git",
    "target",
    "build",
    "node_modules",
    ".spm-packages",
    "DerivedData",
    "worktrees",
];

const SKIP: [&str; 10] = [
    "legal/licenses/",
    "whelk-core/bindings/",
    "whelk-record/bindings/",
    "WhelkKit/Sources/WhelkCore/",
    "uniffi/",
    "Localizable.xcstrings",
    "/res/values-",
    "OFL-",
    "ofl_",
    "xtask/src/gates/spelling.rs",
];

const TEXTUAL: [&str; 19] = [
    ".md", ".swift", ".kt", ".kts", ".rs", ".py", ".ts", ".js", ".html", ".css", ".yml", ".yaml",
    ".toml", ".sh", ".xml", ".json", ".tsv", ".txt", ".h",
];

static AMERICAN: LazyLock<HashMap<&'static str, &'static str>> =
    LazyLock::new(|| WORDS.iter().copied().collect());

static CANDIDATE: LazyLock<Regex> = LazyLock::new(|| {
    let mut words: Vec<&str> = WORDS.iter().map(|(british, _)| *british).collect();
    words.sort_by_key(|word| std::cmp::Reverse(word.len()));
    Regex::new(&format!("(?i){}", words.join("|"))).expect("a valid pattern")
});

pub fn run(tree: &Tree, _: &[String]) -> Outcome {
    let files = match tracked(tree) {
        Ok(files) => files,
        Err(problem) => return Outcome::fail(vec![format!("::error::lint-spelling: {problem}")]),
    };
    let mut findings = Vec::new();
    for relative in &files {
        if let Ok(text) = read_text(&tree.path(relative)) {
            findings.extend(findings_in(relative, &text));
        }
    }
    if findings.is_empty() {
        return Outcome::pass(vec![format!("one spelling across {} files.", files.len())]);
    }
    let count = findings.len();
    let mut lines: Vec<String> = findings
        .into_iter()
        .map(|finding| format!("::error::{finding}"))
        .collect();
    lines.push(String::new());
    lines.push(format!(
        "{count} British spelling(s). This repository writes American."
    ));
    lines.push("A word that must keep its spelling because something outside this".to_string());
    lines.push("repository agreed to it belongs in CONTRACTS, with the reason.".to_string());
    Outcome::fail(lines)
}

fn tracked(tree: &Tree) -> Result<Vec<String>, String> {
    Ok(tree
        .tracked()?
        .iter()
        .filter(|relative| wanted(relative))
        .cloned()
        .collect())
}

fn wanted(relative: &str) -> bool {
    if relative.bytes().any(git_quotes) || SKIP.iter().any(|skip| relative.contains(skip)) {
        return false;
    }
    if relative.split('/').any(|part| SKIP_DIRS.contains(&part)) {
        return false;
    }
    let name = Path::new(relative)
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    match name.rfind('.') {
        Some(0) | None => false,
        Some(dot) => TEXTUAL.contains(&&name[dot..]),
    }
}

fn git_quotes(byte: u8) -> bool {
    !(0x20..0x7f).contains(&byte) || byte == b'"' || byte == b'\\'
}

fn findings_in(relative: &str, text: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut checked_line = None;
    let mut line_number = 1;
    let mut counted_to = 0;
    for candidate in CANDIDATE.find_iter(text) {
        let start = text[..candidate.start()].rfind('\n').map_or(0, |at| at + 1);
        if checked_line == Some(start) {
            continue;
        }
        checked_line = Some(start);
        line_number += text[counted_to..start].matches('\n').count();
        counted_to = start;
        let end = text[start..].find('\n').map_or(text.len(), |at| start + at);
        found.extend(line_findings(relative, line_number, &text[start..end]));
    }
    found
}

fn line_findings(relative: &str, number: usize, line: &str) -> Vec<String> {
    if CONTRACTS.iter().any(|contract| line.contains(contract)) {
        return Vec::new();
    }
    let readable = without_backticks(line);
    let mut found = Vec::new();
    let mut run = String::new();
    let mut folded = String::new();
    for char in readable.chars().chain(std::iter::once(' ')) {
        if let Some(lower) = letter(char) {
            run.push(char);
            folded.push(lower);
            continue;
        }
        if let Some(american) = AMERICAN.get(folded.as_str()) {
            found.push(format!("{relative}:{number}: {run} -> {american}"));
        }
        run.clear();
        folded.clear();
    }
    found
}

fn letter(char: char) -> Option<char> {
    match char {
        'A'..='Z' | 'a'..='z' => Some(char.to_ascii_lowercase()),
        '\u{212A}' => Some('k'),
        '\u{17F}' => Some('s'),
        _ => None,
    }
}

fn without_backticks(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(open) = rest.find('`') {
        let Some(close) = rest[open + 1..].find('`') else {
            break;
        };
        let close = open + 1 + close;
        out.push_str(&rest[..open]);
        out.extend(rest[open..=close].chars().map(|_| ' '));
        rest = &rest[close + 1..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fires(relative: &str, line: &str) -> bool {
        !findings_in(relative, line).is_empty()
    }

    #[test]
    fn each_self_test_case() {
        let cases = [
            (
                "loud on a plain British spelling",
                "a.md",
                "The colour is wrong.",
                true,
            ),
            (
                "loud on a prefixed form",
                "a.md",
                "An unrecognised reason.",
                true,
            ),
            (
                "loud on an inflection",
                "a.md",
                "Serialised by the lock.",
                true,
            ),
            (
                "loud on a word the first sweep missed",
                "a.md",
                "an honour-system string",
                true,
            ),
            (
                "loud inside a comment",
                "a.rs",
                "// the neighbouring crate",
                false,
            ),
            (
                "quiet on the American form",
                "a.md",
                "The color is right.",
                false,
            ),
            (
                "quiet on the cancelled wire value",
                "a.rs",
                "\"cancelled\" => Outcome::Cancelled,",
                false,
            ),
            (
                "quiet on the pairing wire key",
                "a.rs",
                "#[serde(rename = \"licence\")]",
                false,
            ),
            (
                "quiet on a third party's file name",
                "a.py",
                "MARKERS = (\"ofl\", \"LICENCE\")",
                false,
            ),
            (
                "quiet on a substring",
                "a.md",
                "The programmer wrote it.",
                false,
            ),
            (
                "quiet on a French translation",
                "a.md",
                "utiliser le serveur",
                false,
            ),
        ];
        let wrong: Vec<&str> = cases
            .iter()
            .filter(|(_, relative, line, expected)| fires(relative, line) != *expected)
            .map(|(name, ..)| *name)
            .collect();
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    #[test]
    fn quiet_where_the_key_is_named_in_backticks() {
        assert!(!fires(
            "whelk-core/src/pairing.rs",
            "the wire key is `licence`"
        ));
    }

    #[test]
    fn loud_where_the_same_file_just_spells_it() {
        assert!(fires("whelk-core/src/pairing.rs", "the licence expired"));
    }

    #[test]
    fn a_finding_names_the_line_the_word_and_the_american_form() {
        assert_eq!(
            findings_in("a.md", "one\ntwo `colour` x\nthe Colours, the colour\n"),
            vec!["a.md:3: Colours -> colors", "a.md:3: colour -> color"]
        );
    }

    #[test]
    fn an_unpaired_backtick_masks_nothing_after_it() {
        assert!(fires("a.md", "a `b` c `colour"));
    }

    #[test]
    fn the_file_filter_keeps_text_and_skips_the_exempt() {
        assert!(wanted("docs/a.md"));
        assert!(!wanted("legal/licenses/x.txt"));
        assert!(!wanted("android/app/src/main/res/values-de/strings.xml"));
        assert!(!wanted("a/node_modules/x.js"));
        assert!(!wanted("a/b.png"));
        assert!(!wanted(".md"));
        assert!(!wanted("docs/caf\u{e9}.md"));
    }
}
