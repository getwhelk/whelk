use std::collections::BTreeSet;
use std::sync::LazyLock;

use fancy_regex::Regex as FancyRegex;
use regex::Regex;

use super::args;
use super::changelog_feed::{DATE, ENTRY, PAGE as SOURCE, SPACE, TAG};
use super::pyformat::html_escape;
use super::text::{plain, py_strip, read_text};
use super::Outcome;
use crate::tree::Tree;

const GATE: &str = "build-changelog-page";
const PAGE: &str = "site/changelog.html";
const SHELL_SPLIT: &str = "<!-- changelog:insert -->";

const PLATFORMS: [(&str, &str, &str); 6] = [
    ("apple", "Apple", "iPhone, iPad and Mac"),
    ("android", "Android", "Phones and tablets"),
    ("hub", "Whelk Server", "The machine you run it on"),
    ("linux", "Linux", "The desktop client"),
    ("tui", "Terminal", "The terminal client"),
    (
        "everything",
        "Everything else",
        "Buying, the website and the shared core",
    ),
];

const EMPTY: [(&str, &str); 6] = [
    ("apple", "No entry has been written up for the Apple clients yet."),
    ("android", "No entry has been written up for Android yet."),
    ("hub", "No entry has been written up for Whelk Server yet. It ships as a signed, notarized binary; see the documentation for how to install it."),
    ("linux", "No entry has been written up for the Linux client yet. It publishes a signed build; see the documentation for how to install it."),
    ("tui", "No entry has been written up for the terminal client yet. It publishes a signed build; see the documentation for how to install it."),
    ("everything", "Nothing here yet."),
];

const HEADING_PLATFORM: [(&str, &[&str]); 21] = [
    ("apple: iphone, ipad and mac", &["apple"]),
    ("apple", &["apple"]),
    ("macos", &["apple"]),
    ("ios", &["apple"]),
    ("android", &["android"]),
    ("whelk server", &["hub"]),
    ("whelk hub", &["hub"]),
    ("server", &["hub"]),
    ("hub", &["hub"]),
    ("linux", &["linux"]),
    ("the terminal client", &["tui"]),
    ("terminal", &["tui"]),
    ("buying and licenses", &["everything"]),
    ("the website", &["everything"]),
    ("the shared core", &["everything"]),
    ("the wake relay", &["everything"]),
    ("the whelk command", &["everything"]),
    ("connectors", &["everything"]),
    ("agents", &["everything"]),
    ("everything else", &["everything"]),
    ("chat and work", &["apple", "android", "linux", "tui"]),
];

const FIRST_ANDROID: &str = "20260803";
const FIRST_HUB: &str = "20260814";
const FIRST_LINUX: &str = "20260813";
const FIRST_TUI: &str = "20260818";

static GROUP: LazyLock<FancyRegex> = LazyLock::new(|| {
    FancyRegex::new(r"(?s)<h3>(?P<heading>[^<]*)</h3>[\s\x1c-\x1f]*(?P<items>.*?)(?=<h3>|\n?\z)")
        .expect("a valid pattern")
});
static ITEM: LazyLock<Regex> = LazyLock::new(|| {
    plain(r"(?s)<li>[\s\x1c-\x1f]*(?:<span>)?(?P<text>.*?)(?:</span>)?[\s\x1c-\x1f]*</li>")
});

fn tidy(fragment: &str) -> String {
    py_strip(&SPACE.replace_all(&TAG.replace_all(fragment, ""), " ")).to_string()
}

fn shipped_to(version: &str) -> Vec<&'static str> {
    let digits: String = version.chars().filter(char::is_ascii_digit).collect();
    let stamp = (0..digits.len().saturating_sub(7))
        .find(|at| &digits[*at..*at + 4] == "2026")
        .map(|at| &digits[at..at + 8]);
    let Some(stamp) = stamp else {
        return PLATFORMS
            .iter()
            .map(|(key, _, _)| *key)
            .filter(|key| *key != "everything")
            .collect();
    };
    let mut reached = vec!["apple"];
    for (first, key) in [
        (FIRST_ANDROID, "android"),
        (FIRST_HUB, "hub"),
        (FIRST_LINUX, "linux"),
        (FIRST_TUI, "tui"),
    ] {
        if stamp >= first {
            reached.push(key);
        }
    }
    reached
}

fn notes_by_platform(entry_body: &str, version: &str) -> Vec<(&'static str, Vec<String>)> {
    let mut found: Vec<(&'static str, Vec<String>)> = PLATFORMS
        .iter()
        .map(|(key, _, _)| (*key, Vec::new()))
        .collect();
    for group in GROUP.captures_iter(entry_body).flatten() {
        let heading = tidy(group.name("heading").map_or("", |m| m.as_str())).to_lowercase();
        let items: Vec<String> = ITEM
            .captures_iter(group.name("items").map_or("", |m| m.as_str()))
            .map(|item| tidy(&item["text"]))
            .filter(|item| !item.is_empty())
            .collect();
        if items.is_empty() {
            continue;
        }
        let named = HEADING_PLATFORM
            .iter()
            .find(|(name, _)| *name == heading)
            .map(|(_, keys)| *keys);
        let targets: Vec<&str> = match named {
            Some(keys) if keys.len() > 1 => {
                let reached: BTreeSet<&str> = shipped_to(version).into_iter().collect();
                keys.iter()
                    .copied()
                    .filter(|key| reached.contains(key))
                    .collect()
            }
            Some(keys) => keys.to_vec(),
            None => shipped_to(version),
        };
        for target in targets {
            if let Some((_, notes)) = found.iter_mut().find(|(key, _)| *key == target) {
                notes.extend(items.iter().cloned());
            }
        }
    }
    found
}

fn notes_for(entry_body: &str, version: &str, key: &str) -> Vec<String> {
    notes_by_platform(entry_body, version)
        .into_iter()
        .find(|(name, _)| *name == key)
        .map(|(_, notes)| notes)
        .unwrap_or_default()
}

struct Release {
    version: String,
    anchor: String,
    date_shown: String,
    raw: String,
}

// A release whose notes are the same under every client it reached. Such a
// release is shown once under "All clients", not repeated per client. The
// "everything" section (buying, the website, the shared core) is not a client,
// so it is left out of this test and still renders on its own.
fn cross_client_notes(entry: &Release) -> Option<Vec<String>> {
    let reached: Vec<Vec<String>> = notes_by_platform(&entry.raw, &entry.version)
        .into_iter()
        .filter(|(key, _)| *key != "everything")
        .map(|(_, notes)| notes)
        .filter(|notes| !notes.is_empty())
        .collect();
    match reached.split_first() {
        Some((first, rest)) if !rest.is_empty() && rest.iter().all(|notes| notes == first) => {
            Some(first.clone())
        }
        _ => None,
    }
}

fn plate_row(
    section: &str,
    entry: &Release,
    items: &[String],
    seen: &mut BTreeSet<String>,
) -> String {
    let bare = if seen.insert(entry.anchor.clone()) {
        format!("<span id=\"{}\"></span>", entry.anchor)
    } else {
        String::new()
    };
    format!(
        "      <section class=\"plate-section\" id=\"{section}-{}\">{bare}\n        <p class=\"plate-no\">{}</p>\n        <h3>{}</h3>\n        <ol class=\"steps\">\n{}\n        </ol>\n      </section>",
        entry.anchor,
        html_escape(&entry.version, true),
        html_escape(&entry.date_shown, true),
        items
            .iter()
            .map(|item| format!("          <li><span>{}</span></li>", html_escape(item, true)))
            .collect::<Vec<_>>()
            .join("\n")
    )
}

fn section_block(id: &str, label: &str, blurb: &str, rows: Vec<String>, empty: &str) -> String {
    format!(
        "    <section id=\"{id}\">\n      <p class=\"label\">{}</p>\n      <h2>{}</h2>\n{}\n    </section>",
        html_escape(label, true),
        html_escape(blurb, true),
        if rows.is_empty() {
            format!("      <p class=\"note\">{empty}</p>")
        } else {
            rows.join("\n")
        }
    )
}

fn render(entries: &[Release]) -> String {
    let mut out = Vec::new();
    let mut seen: BTreeSet<String> = BTreeSet::new();

    let all_rows: Vec<String> = entries
        .iter()
        .filter_map(|entry| {
            cross_client_notes(entry).map(|notes| plate_row("all", entry, &notes, &mut seen))
        })
        .collect();
    if !all_rows.is_empty() {
        out.push(section_block(
            "all",
            "All clients",
            "Every client, the same change",
            all_rows,
            "",
        ));
    }

    for (key, name, blurb) in PLATFORMS {
        let rows: Vec<String> = entries
            .iter()
            .filter(|entry| key == "everything" || cross_client_notes(entry).is_none())
            .filter_map(|entry| {
                let items = notes_for(&entry.raw, &entry.version, key);
                (!items.is_empty()).then(|| plate_row(key, entry, &items, &mut seen))
            })
            .collect();
        let empty = EMPTY
            .iter()
            .find(|(name, _)| *name == key)
            .map_or("No entries yet.", |(_, text)| *text);
        out.push(section_block(key, name, blurb, rows, empty));
    }
    out.join("\n")
}

fn build(page: &str) -> Result<String, String> {
    if !page.contains(SHELL_SPLIT) {
        return Err(format!("::error::changelog.html has no {SHELL_SPLIT} marker, so the shell cannot be separated from the entries."));
    }
    let head = page.split(SHELL_SPLIT).next().unwrap_or_default();
    let tail = &page[page.rfind("</main>").ok_or_else(|| {
        format!("{SOURCE} has no </main>, so the page has no tail to keep. Restore it from git.")
    })?..];
    let mut entries = Vec::new();
    for caps in ENTRY.captures_iter(page) {
        let raw = caps.name("body").map_or("", |m| m.as_str());
        let Some(shown) = DATE.captures(raw) else {
            return Err(format!(
                "::error::changelog entry {} has no <h2> date.",
                &caps["version"]
            ));
        };
        entries.push(Release {
            version: caps["version"].to_string(),
            anchor: caps["anchor"].to_string(),
            date_shown: py_strip(&shown[1]).to_string(),
            raw: raw.to_string(),
        });
    }
    let mut targets: Vec<(&str, &str)> = Vec::new();
    if entries
        .iter()
        .any(|entry| cross_client_notes(entry).is_some())
    {
        targets.push(("all", "All clients"));
    }
    for (key, name, _) in PLATFORMS {
        targets.push((key, name));
    }
    let last = targets.len().saturating_sub(1);
    let jump: Vec<String> = targets
        .iter()
        .enumerate()
        .map(|(index, (key, name))| {
            let end = if index < last { "," } else { "." };
            format!("      <a href=\"#{key}\">{name}</a>{end}")
        })
        .collect();
    let lede = format!(
        "    <p class=\"lede\">\n      Each release is entered here with the date it shipped and what\n      changed in it, under the platform it reached.\n      Entries are kept, never edited away, so the history of the app reads\n      the same way its conversations do.\n    </p>\n    <p>\n      Follow it as a <a href=\"/changelog.xml\">feed</a>. No account, and\n      nothing that reports you read it.\n    </p>\n\n    <p class=\"note\">\n      Jump to a platform:\n{}\n    </p>\n",
        jump.join("\n")
    );
    let body = render(&entries);
    let generated = "<!--\n  Generated by xtask build-changelog-page from\n  release-notes/changelog.html. Do not edit: the gate refuses a page\n  that is not what the source produces.\n-->\n";
    let lede_at = head.rfind("<p class=\"lede\">").ok_or_else(|| {
        format!(
            "{SOURCE} has no <p class=\"lede\"> before {SHELL_SPLIT}. Restore the shell from git."
        )
    })?;
    let shell = head[..lede_at].trim_end_matches(['\n', ' ']);
    Ok(format!("{generated}{shell}\n{lede}\n{body}\n{tail}"))
}

pub fn run(tree: &Tree, raw: &[String]) -> Outcome {
    if let Err(problem) = args::plain_run(GATE, raw) {
        return Outcome::usage(problem);
    }
    let parsed = match args::parse(GATE, raw, &[], &["--check"]) {
        Ok(parsed) => parsed,
        Err(problem) => return Outcome::usage(problem),
    };
    let sections = match read_text(&tree.path(SOURCE)).and_then(|page| build(&page)) {
        Ok(sections) => sections,
        Err(problem) => return Outcome::refuse(vec![problem]),
    };
    if parsed.flag("--check") {
        if !tree.exists(PAGE) {
            return Outcome::fail(vec![format!(
                "::error::{PAGE} does not exist. Run: xtask {GATE}"
            )]);
        }
        if read_text(&tree.path(PAGE)).ok().as_ref() != Some(&sections) {
            return Outcome::fail(vec![format!(
                "::error::{PAGE} is out of date. Run: xtask {GATE}"
            )]);
        }
        return Outcome::pass(vec![
            "the changelog page matches release-notes/changelog.html".to_string(),
        ]);
    }
    if let Err(error) = std::fs::write(tree.path(PAGE), &sections) {
        return Outcome::refuse(vec![format!(
            "{PAGE} cannot be written: {error}. Check its permissions, then run it again."
        )]);
    }
    Outcome::pass(vec![format!("wrote {PAGE} from {SOURCE}")])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn notes(body: &str, version: &str) -> std::collections::HashMap<&'static str, Vec<String>> {
        notes_by_platform(body, version).into_iter().collect()
    }

    fn release_line_titles() -> Vec<String> {
        let root = crate::tree::repo_root();
        let source = read_text(&root.join("scripts/release-lines.py")).expect("release-lines.py");
        let block = source.split_once("TITLES = {").expect("a TITLES table").1;
        let block = block.split_once('}').expect("a closed table").0;
        plain(r#""[^"]+":\s*"([^"]+)""#)
            .captures_iter(block)
            .map(|caps| caps[1].to_string())
            .collect()
    }

    #[test]
    fn every_product_line_has_a_platform() {
        let titles = release_line_titles();
        assert!(!titles.is_empty());
        for title in titles {
            assert!(
                HEADING_PLATFORM
                    .iter()
                    .any(|(name, _)| *name == title.to_lowercase()),
                "every product line release-lines.py assigns has a platform here: {title}"
            );
        }
    }

    #[test]
    fn a_named_heading_keeps_its_note_and_a_topic_is_shared() {
        let body = "<h3>Android</h3><ol class='steps'><li><span>An Android thing.</span></li></ol><h3>Custody</h3><ol class='steps'><li><span>A shared thing.</span></li></ol>";
        let found = notes(body, "v1.0.0-beta.20260810");
        assert_eq!(
            found["android"],
            vec!["An Android thing.", "A shared thing."],
            "a heading that names a platform keeps its note, and a topic is shared"
        );
        assert_eq!(
            found["apple"],
            vec!["A shared thing."],
            "a topic heading reaches every platform the release shipped to"
        );
        assert!(
            !found["apple"].contains(&"An Android thing.".to_string()),
            "a note headed Android does not appear under Apple"
        );
        assert!(
            found["linux"].is_empty() && found["tui"].is_empty(),
            "a release that predates a client puts nothing under it"
        );
    }

    #[test]
    fn the_date_decides_which_clients_a_topic_reaches() {
        let launch = notes(
            "<h3>Custody</h3><ol class='steps'><li><span>A shared thing.</span></li></ol>",
            "v1.0.0-stable.20260814",
        );
        assert_eq!(
            launch["linux"],
            vec!["A shared thing."],
            "the Linux client shipped on 2026-08-13, so the 1.0 release reaches it"
        );
        assert!(
            launch["tui"].is_empty(),
            "and the terminal client did not, so the same release reaches neither"
        );
        let older = notes(
            "<h3>Custody</h3><ol class='steps'><li><span>Early.</span></li></ol>",
            "v0.2.0-beta.20260727",
        );
        assert!(
            older["apple"] == vec!["Early."] && older["android"].is_empty(),
            "the first release reaches only the client that existed"
        );
        let shared = notes(
            "<h3>Buying and licenses</h3><ol class='steps'><li><span>A price.</span></li></ol>",
            "v1.0.0-beta.20260810",
        );
        assert!(
            shared["everything"] == vec!["A price."] && shared["apple"].is_empty(),
            "a note that is not about a client goes to Everything else, not to every client"
        );
    }

    #[test]
    fn a_zero_padded_dotted_date_label_resolves_its_platforms() {
        let body = "<h3>Custody</h3><ol class='steps'><li><span>A shared thing.</span></li></ol>";
        let recent = notes(body, "v2026.11.06");
        for key in ["apple", "android", "hub", "linux", "tui"] {
            assert_eq!(
                recent[key],
                vec!["A shared thing."],
                "a zero-padded date label reaches every client that had shipped by then: {key}"
            );
        }
        let early = notes(body, "v2026.01.02");
        assert!(
            early["apple"] == vec!["A shared thing."] && early["android"].is_empty(),
            "a zero-padded early date reaches only the client that existed, so the draft label must zero-pad to eight digits"
        );
    }

    #[test]
    fn a_label_with_no_date_reaches_every_client() {
        let body = "<h3>Custody</h3><ol class='steps'><li><span>A shared thing.</span></li></ol>";
        let dateless = notes(body, "v2324.0.0");
        for key in ["apple", "android", "hub", "linux", "tui"] {
            assert_eq!(
                dateless[key],
                vec!["A shared thing."],
                "a build-number label with no date falls back to every client, which is why the draft label must carry a date: {key}"
            );
        }
    }

    #[test]
    fn a_heading_naming_a_set_of_clients_reaches_each_one() {
        let body =
            "<h3>Chat and Work</h3><ol class='steps'><li><span>A composer thing.</span></li></ol>";
        let clients = notes(body, "v2026.9.0-stable.20260901");
        for key in ["apple", "android", "linux", "tui"] {
            assert_eq!(
                clients[key],
                vec!["A composer thing."],
                "a heading naming a set of clients reaches every one of them"
            );
        }
        assert!(
            clients["hub"].is_empty() && clients["everything"].is_empty(),
            "and it never tells an operator the server has a composer"
        );
        let early = notes(body, "v1.0.0-beta.20260810");
        assert!(
            early["linux"].is_empty() && early["tui"].is_empty(),
            "and a client the release predates is dropped from that set"
        );
        assert_eq!(
            early["apple"],
            vec!["A composer thing."],
            "while the clients that existed still get it"
        );
    }

    #[test]
    fn a_heading_with_no_items_adds_no_row() {
        let empty = notes("<h3>Changed</h3><ol class='steps'></ol>", "v1.0.0");
        assert!(
            empty.values().all(Vec::is_empty),
            "a heading with no items adds no empty row"
        );
    }
}
