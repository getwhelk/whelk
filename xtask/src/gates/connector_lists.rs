use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use regex::Regex;

use super::text::{plain, read_text};
use super::Outcome;
use crate::tree::Tree;

const SOURCE: &str = "whelk-server/src/connectors.rs";
const SOURCE_NAME: &str = "connectors.rs";
const PAGES: [&str; 2] = ["site/docs/use.html", "site/docs/server.html"];

const NUMBERS: [(&str, usize); 24] = [
    ("one", 1),
    ("two", 2),
    ("three", 3),
    ("four", 4),
    ("five", 5),
    ("six", 6),
    ("seven", 7),
    ("eight", 8),
    ("nine", 9),
    ("ten", 10),
    ("eleven", 11),
    ("twelve", 12),
    ("thirteen", 13),
    ("fourteen", 14),
    ("fifteen", 15),
    ("sixteen", 16),
    ("seventeen", 17),
    ("eighteen", 18),
    ("nineteen", 19),
    ("twenty", 20),
    ("twenty-one", 21),
    ("twenty-two", 22),
    ("twenty-three", 23),
    ("twenty-four", 24),
];

static ENTRY: LazyLock<Regex> = LazyLock::new(|| {
    plain(
        r#"(?s)CatalogEntry\s*\{[^}]*?id:\s*"(?P<id>[a-z0-9_]+)"[^}]*?badged:\s*(?P<badged>true|false)"#,
    )
});
static LITERAL: LazyLock<Regex> = LazyLock::new(|| plain(r"CatalogEntry\s*\{"));
static CATALOG_FN: LazyLock<Regex> = LazyLock::new(|| plain(r"(?s)pub fn catalog\(\).*?\n\}"));
static COUNT: LazyLock<Regex> = LazyLock::new(|| {
    plain(r#"(?s)<h3 id="what-is-available">.*?</h3>\s*<p>\s*(?P<word>[A-Z][a-z]+(?:-[a-z]+)?)\b"#)
});
static BADGED_LIST: LazyLock<Regex> = LazyLock::new(|| {
    plain(r"(?s)<dt>Badged, because they reach outside</dt>\s*<dd>(?P<body>.*?)</dd>")
});
static UNBADGED_LIST: LazyLock<Regex> =
    LazyLock::new(|| plain(r"(?s)<dt>Unbadged, because they do not</dt>\s*<dd>(?P<body>.*?)</dd>"));
static GATEWAY_LIST: LazyLock<Regex> = LazyLock::new(|| {
    plain(r"(?s)<dt><code>WHELK_GATEWAY_CONNECTORS</code></dt>\s*<dd>(?P<body>.*?)</dd>")
});
static CODE: LazyLock<Regex> = LazyLock::new(|| plain(r"<code>([a-z0-9_]+)</code>"));

pub fn run(tree: &Tree, _: &[String]) -> Outcome {
    match report(tree) {
        Ok(outcome) => outcome,
        Err(problem) => Outcome::fail(vec![problem]),
    }
}

fn report(tree: &Tree) -> Result<Outcome, String> {
    let source = read_text(&tree.path(SOURCE))?;
    let pages = page_text(tree)?;
    let problems = findings(&source, &pages)?;
    if problems.is_empty() {
        return Ok(Outcome::pass(vec![format!(
            "the docs site names the {} connectors Whelk Server ships.",
            catalog(&source)?.len()
        )]));
    }
    Ok(Outcome::fail(
        problems
            .into_iter()
            .map(|problem| format!("::error::{problem}"))
            .collect(),
    ))
}

fn page_text(tree: &Tree) -> Result<String, String> {
    let texts: Result<Vec<String>, String> = PAGES
        .iter()
        .map(|page| read_text(&tree.path(page)))
        .collect();
    Ok(texts?.join("\n"))
}

fn catalog(source: &str) -> Result<BTreeMap<String, bool>, String> {
    let Some(body) = CATALOG_FN.find(source) else {
        return Err(format!(
            "::error::{SOURCE_NAME} has no `pub fn catalog()`. This gate reads the list out of it; \
             if it moved, point the gate at the new home rather than deleting the check."
        ));
    };
    let body = body.as_str();
    let literals = LITERAL.find_iter(body).count();
    let found: BTreeMap<String, bool> = ENTRY
        .captures_iter(body)
        .map(|entry| (entry["id"].to_string(), &entry["badged"] == "true"))
        .collect();
    if found.is_empty() {
        return Err(format!(
            "::error::{SOURCE_NAME}'s catalog() names no connector, which means this gate's parse \
             no longer matches the source it reads."
        ));
    }
    if found.len() != literals {
        return Err(format!(
            "::error::{SOURCE_NAME}'s catalog() has {literals} CatalogEntry literals and this gate read {}. \
             The parse no longer matches the source it reads, so fix this gate rather than the page. \
             A nested brace inside an entry, a field order this pattern does not expect, or two entries \
             with one id all land here.",
            found.len()
        ));
    }
    Ok(found)
}

fn named(page_text: &str, pattern: &Regex, label: &str) -> Result<Vec<String>, String> {
    let Some(found) = pattern.captures(page_text) else {
        return Err(format!(
            "::error::the docs pages have no {label}. This gate holds it to whelk-server's catalog(); \
             if the section moved, point the gate at it."
        ));
    };
    Ok(CODE
        .captures_iter(&found["body"])
        .map(|code| code[1].to_string())
        .collect())
}

fn findings(source: &str, page_text: &str) -> Result<Vec<String>, String> {
    let ships = catalog(source)?;
    let mut out = Vec::new();
    match COUNT.captures(page_text) {
        None => {
            out.push("docs/use.html: the \"What is available\" count could not be read".to_string())
        }
        Some(count) => {
            let word = &count["word"];
            let lower = word.to_lowercase();
            match NUMBERS.iter().find(|(name, _)| *name == lower) {
                None => out.push(format!(
                    "docs/use.html says \"{word}\" connectors, which this gate cannot read as a number. \
                     Spell it as a word this gate knows, or teach it the word."
                )),
                Some((_, stated)) if *stated != ships.len() => out.push(format!(
                    "docs/use.html says \"{word}\" connectors and catalog() has {}.",
                    ships.len()
                )),
                Some(_) => {}
            }
        }
    }
    let badged = named(page_text, &BADGED_LIST, "badged connector list")?;
    let unbadged = named(page_text, &UNBADGED_LIST, "unbadged connector list")?;
    let gateway = named(page_text, &GATEWAY_LIST, "WHELK_GATEWAY_CONNECTORS list")?;
    let shipped: BTreeSet<&str> = ships.keys().map(String::as_str).collect();
    let both: Vec<String> = badged.iter().chain(&unbadged).cloned().collect();
    for (label, listed) in [
        ("the badged and unbadged lists", &both),
        ("WHELK_GATEWAY_CONNECTORS", &gateway),
    ] {
        let listed: BTreeSet<&str> = listed.iter().map(String::as_str).collect();
        for extra in listed.difference(&shipped) {
            out.push(format!(
                "docs/use.html names {extra} in {label} and catalog() does not ship it, \
                 so a reader cannot enable what the page offers."
            ));
        }
        for missing in shipped.difference(&listed) {
            out.push(format!(
                "catalog() ships {missing} and {label} does not name it, \
                 so a connector ships that nobody reading the page knows about."
            ));
        }
    }
    let badged: BTreeSet<&str> = badged.iter().map(String::as_str).collect();
    for connector in badged.intersection(&shipped) {
        if !ships[*connector] {
            out.push(format!(
                "docs/use.html lists {connector} as badged and catalog() has it unbadged, \
                 so the page describes a call leaving the network that does not."
            ));
        }
    }
    let unbadged: BTreeSet<&str> = unbadged.iter().map(String::as_str).collect();
    for connector in unbadged.intersection(&shipped) {
        if ships[*connector] {
            out.push(format!(
                "docs/use.html lists {connector} as unbadged and catalog() has it badged, \
                 so the page says a call stays on your network when it leaves it."
            ));
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {

    use super::*;

    const SAMPLE_SOURCE: &str = r#"
pub fn catalog() -> &'static [CatalogEntry] {
    &[
        CatalogEntry { id: "local_files", display_name: "Files", badged: false },
        CatalogEntry { id: "web_search", display_name: "Search", badged: true },
        CatalogEntry { id: "places", display_name: "Places", badged: true },
    ]
}
"#;

    fn codes(ids: &[&str]) -> String {
        ids.iter()
            .map(|id| format!("<code>{id}</code>"))
            .collect::<Vec<_>>()
            .join(", ")
    }

    fn sample_page(count: &str, badged: &[&str], unbadged: &[&str], gateway: &[&str]) -> String {
        format!(
            "<h3 id=\"what-is-available\">What is available</h3>\n<p>\n  {count}, and the\n  distinction that matters.\n</p>\n\
             <dt>Badged, because they reach outside</dt>\n<dd>{}.</dd>\n\
             <dt>Unbadged, because they do not</dt>\n<dd>{}.</dd>\n\
             <dt><code>WHELK_GATEWAY_CONNECTORS</code></dt>\n<dd>The catalog is {}.</dd>\n",
            codes(badged),
            codes(unbadged),
            codes(gateway)
        )
    }

    fn found(page: &str) -> Vec<String> {
        findings(SAMPLE_SOURCE, page).expect("the sample parses")
    }

    #[test]
    fn quiet_when_all_three_lists_agree() {
        let page = sample_page(
            "Three",
            &["web_search", "places"],
            &["local_files"],
            &["web_search", "places", "local_files"],
        );
        assert!(found(&page).is_empty());
    }

    #[test]
    fn the_count_that_shipped_and_the_missing_connector_are_findings() {
        let page = sample_page(
            "Two",
            &["web_search"],
            &["local_files"],
            &["web_search", "local_files"],
        );
        let found = found(&page);
        assert!(found
            .iter()
            .any(|f| f.contains("says \"Two\" connectors and catalog() has 3")));
        assert_eq!(found.iter().filter(|f| f.contains("places")).count(), 2);
    }

    #[test]
    fn an_id_the_catalog_does_not_ship_is_a_finding() {
        let page = sample_page(
            "Three",
            &["web_search", "places"],
            &["local_files"],
            &["web_search", "places", "local_files", "telepathy"],
        );
        assert!(found(&page)
            .iter()
            .any(|f| f.contains("names telepathy") && f.contains("cannot enable")));
    }

    #[test]
    fn an_unbadged_connector_listed_as_badged_is_a_finding() {
        let page = sample_page(
            "Three",
            &["web_search", "places", "local_files"],
            &[],
            &["web_search", "places", "local_files"],
        );
        assert!(found(&page)
            .iter()
            .any(|f| f.contains("local_files as badged")));
    }

    #[test]
    fn a_badged_connector_listed_as_unbadged_says_which_way() {
        let page = sample_page(
            "Three",
            &["web_search"],
            &["local_files", "places"],
            &["web_search", "places", "local_files"],
        );
        assert!(found(&page)
            .iter()
            .any(|f| f.contains("places as unbadged") && f.contains("leaves it")));
    }

    #[test]
    fn an_entry_with_a_nested_brace_accuses_this_gate() {
        let nested = SAMPLE_SOURCE.replace(
            "CatalogEntry { id: \"places\", display_name: \"Places\", badged: true }",
            "CatalogEntry { id: \"places\", egress: Some(Host { name: \"x\" }), badged: true }",
        );
        let why = catalog(&nested).expect_err("a nested brace is refused");
        assert!(why.contains("fix this gate rather than the page"));
    }

    #[test]
    fn two_entries_with_one_id_are_counted_rather_than_collapsed() {
        let duplicated = SAMPLE_SOURCE.replace(
            "CatalogEntry { id: \"places\", display_name: \"Places\", badged: true },",
            "CatalogEntry { id: \"places\", display_name: \"Places\", badged: true },\n        CatalogEntry { id: \"places\", display_name: \"Places\", badged: false },",
        );
        let why = catalog(&duplicated).expect_err("a duplicate id is refused");
        assert!(why.contains("4 CatalogEntry") && why.contains("read 3"));
    }

    #[test]
    fn the_committed_page_agrees_with_the_committed_catalog() {
        let tree = Tree::at(crate::tree::repo_root());
        let source = read_text(&tree.path(SOURCE)).expect("the source reads");
        let pages = page_text(&tree).expect("the pages read");
        assert_eq!(findings(&source, &pages), Ok(Vec::new()));
    }
}
