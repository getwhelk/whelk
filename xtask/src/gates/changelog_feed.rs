use std::sync::LazyLock;

use regex::Regex;
use serde_json::{json, Map, Value};

use super::args;
use super::html::unescape;
use super::pyformat::{html_escape, py_json, JsonStyle};
use super::text::{plain, py_repr, py_strip, read_text};
use super::train::Date;
use super::Outcome;
use crate::tree::Tree;

const GATE: &str = "build-changelog-feed";
pub const PAGE: &str = "release-notes/changelog.html";
const OUTPUTS: [(&str, bool); 4] = [
    ("release-notes/changelog.xml", true),
    ("release-notes/changelog.json", false),
    ("site/changelog.xml", true),
    ("site/changelog.json", false),
];
const SITE: &str = "https://getwhelk.com";
const DAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];
const MONTH_NAMES: [&str; 12] = [
    "january",
    "february",
    "march",
    "april",
    "may",
    "june",
    "july",
    "august",
    "september",
    "october",
    "november",
    "december",
];

pub static ENTRY: LazyLock<Regex> = LazyLock::new(|| {
    plain(
        r#"(?s)<!-- changelog:entry (?P<version>[^\s\x1c-\x1f]+) -->[\s\x1c-\x1f]*<section[^>]*\bid="(?P<anchor>[^"]+)"[^>]*>(?P<body>.*?)</section>"#,
    )
});
pub static DATE: LazyLock<Regex> = LazyLock::new(|| plain(r"<h2>([^<]+)</h2>"));
pub static TAG: LazyLock<Regex> = LazyLock::new(|| plain(r"<[^>]+>"));
pub static SPACE: LazyLock<Regex> = LazyLock::new(|| plain(r"[\s\x1c-\x1f]+"));
static FIRST_PARAGRAPH: LazyLock<Regex> = LazyLock::new(|| plain(r"(?s)<p>(.*?)</p>"));
static LONG_DATE: LazyLock<Regex> = LazyLock::new(|| {
    plain(r"(?i)^(3[01]|[12]\d|0[1-9]|[1-9]| [1-9])[\s\x1c-\x1f]+([a-z]+)[\s\x1c-\x1f]+(\d{4})$")
});

#[derive(Clone, Debug)]
pub struct Entry {
    pub version: String,
    pub anchor: String,
    pub date: String,
    pub published: String,
    pub summary: String,
    pub body: String,
    pub detail: String,
}

static DETAIL_LINE: LazyLock<fancy_regex::Regex> = LazyLock::new(|| {
    fancy_regex::Regex::new(r"(?s)<(h3|li)\b[^>]*>(.*?)</\1>").expect("a valid pattern")
});

pub fn lines_of(fragment: &str) -> String {
    let out: Vec<String> = DETAIL_LINE
        .captures_iter(fragment)
        .flatten()
        .filter_map(|caps| {
            let said = text_of(&caps[2]);
            match (said.is_empty(), &caps[1]) {
                (true, _) => None,
                (false, "h3") => Some(format!("**{said}**")),
                (false, _) => Some(format!("- {said}")),
            }
        })
        .collect();
    if out.is_empty() {
        text_of(fragment)
    } else {
        out.join("\n")
    }
}

pub fn text_of(fragment: &str) -> String {
    let unescaped = unescape(&TAG.replace_all(fragment, " "));
    py_strip(&SPACE.replace_all(&unescaped, " ")).to_string()
}

fn rfc822(date: Date) -> String {
    let (year, month, day) = date.ymd();
    format!(
        "{}, {day:02} {} {year} 00:00:00 +0000",
        DAYS[date.weekday()],
        MONTHS[(month - 1) as usize]
    )
}

fn long_date(text: &str) -> Result<Date, String> {
    let wrong = || {
        format!(
            "time data {} does not match format '%d %B %Y'. Write the <h2> date as 3 August 2026.",
            py_repr(text)
        )
    };
    let caps = LONG_DATE.captures(text).ok_or_else(wrong)?;
    let month = MONTH_NAMES
        .iter()
        .position(|name| caps[2].eq_ignore_ascii_case(name))
        .ok_or_else(wrong)?;
    let day: i64 = caps[1].trim().parse().map_err(|_| wrong())?;
    let year: i64 = caps[3].parse().map_err(|_| wrong())?;
    Date::new(year, month as i64 + 1, day).ok_or_else(|| {
        format!(
            "{} is not a real date. Fix the <h2> date in {PAGE}.",
            py_repr(text)
        )
    })
}

pub fn entries(page: &str) -> Result<Vec<Entry>, String> {
    let mut found = Vec::new();
    for caps in ENTRY.captures_iter(page) {
        let body = caps.name("body").map_or("", |m| m.as_str());
        let version = &caps["version"];
        let Some(shown) = DATE.captures(body) else {
            return Err(format!(
                "::error::changelog entry {version} has no <h2> date."
            ));
        };
        let stamp = long_date(py_strip(&shown[1]))?;
        let note = &body[shown.get(0).expect("a whole match").end()..];
        let summary = FIRST_PARAGRAPH
            .captures(note)
            .map_or(String::new(), |first| text_of(&first[1]));
        found.push(Entry {
            version: version.to_string(),
            anchor: caps["anchor"].to_string(),
            date: stamp.to_string(),
            published: rfc822(stamp),
            summary,
            body: text_of(note),
            detail: lines_of(note),
        });
    }
    Ok(found)
}

fn feed(items: &[Entry]) -> String {
    let newest = items.first().map_or_else(
        || rfc822(Date::new(2026, 7, 27).expect("a real date")),
        |item| item.published.clone(),
    );
    let mut parts = vec![
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>".to_string(),
        "<!-- Generated by xtask build-changelog-feed from".to_string(),
        "     release-notes/changelog.html. Do not edit it: the CI gate".to_string(),
        "     compares this file against a fresh render. -->".to_string(),
        "<rss version=\"2.0\" xmlns:atom=\"http://www.w3.org/2005/Atom\">".to_string(),
        "  <channel>".to_string(),
        "    <title>Whelk: Private AI Platform. Changelog</title>".to_string(),
        format!("    <link>{SITE}/changelog</link>"),
        "    <description>What changed in each Whelk build, and when.</description>".to_string(),
        "    <language>en</language>".to_string(),
        format!("    <lastBuildDate>{newest}</lastBuildDate>"),
        format!("    <atom:link href=\"{SITE}/changelog.xml\" rel=\"self\" type=\"application/rss+xml\"/>"),
    ];
    for item in items {
        parts.extend([
            "    <item>".to_string(),
            format!("      <title>{}</title>", html_escape(&item.version, true)),
            format!("      <link>{SITE}/changelog#{}</link>", item.anchor),
            format!(
                "      <guid isPermaLink=\"false\">{}</guid>",
                html_escape(&item.version, true)
            ),
            format!("      <pubDate>{}</pubDate>", item.published),
            format!(
                "      <description>{}</description>",
                html_escape(&item.body, true)
            ),
            "    </item>".to_string(),
        ]);
    }
    parts.extend([
        "  </channel>".to_string(),
        "</rss>".to_string(),
        String::new(),
    ]);
    parts.join("\n")
}

fn data(items: &[Entry]) -> String {
    let releases: Vec<Value> = items
        .iter()
        .map(|item| {
            json!({
                "version": item.version,
                "date": item.date,
                "url": format!("{SITE}/changelog#{}", item.anchor),
                "summary": item.summary,
            })
        })
        .collect();
    let mut payload = Map::new();
    payload.insert(
        "_generated".to_string(),
        Value::String("xtask build-changelog-feed from release-notes/changelog.html. Do not edit: this file is gated by --check.".to_string()),
    );
    payload.insert(
        "source".to_string(),
        Value::String(format!("{SITE}/changelog")),
    );
    payload.insert("releases".to_string(), Value::Array(releases));
    let style = JsonStyle {
        ensure_ascii: false,
        sort_keys: false,
    };
    py_json(&Value::Object(payload), &style) + "\n"
}

fn print_entries(path: &str) -> Outcome {
    match read_text(std::path::Path::new(path)).and_then(|page| entries(&page)) {
        Ok(items) => Outcome::pass(vec![entries_json(&items)]),
        Err(problem) => Outcome::refuse(vec![problem]),
    }
}

pub fn entries_json(items: &[Entry]) -> String {
    let rows: Vec<Value> = items
        .iter()
        .map(|entry| {
            json!({
                "version": entry.version,
                "anchor": entry.anchor,
                "date": entry.date,
                "published": entry.published,
                "summary": entry.summary,
                "body": entry.body,
                "detail": entry.detail,
            })
        })
        .collect();
    Value::Array(rows).to_string()
}

pub fn run(tree: &Tree, raw: &[String]) -> Outcome {
    if let Err(problem) = args::plain_run(GATE, raw) {
        return Outcome::usage(problem);
    }
    let parsed = match args::parse(GATE, raw, &["--entries"], &["--check"]) {
        Ok(parsed) => parsed,
        Err(problem) => return Outcome::usage(problem),
    };
    if let Some(path) = parsed.value("--entries") {
        return print_entries(path);
    }
    let items = match read_text(&tree.path(PAGE)).and_then(|page| entries(&page)) {
        Ok(items) => items,
        Err(problem) => return Outcome::refuse(vec![problem]),
    };
    let (xml, payload) = (feed(&items), data(&items));
    if parsed.flag("--check") {
        for (relative, is_feed) in OUTPUTS {
            let wanted = if is_feed { &xml } else { &payload };
            if !tree.path(relative).is_file() {
                return Outcome::fail(vec![format!("::error::{relative} has not been generated.")]);
            }
            if read_text(&tree.path(relative)).ok().as_ref() != Some(wanted) {
                return Outcome::fail(vec![
                    format!("::error::{relative} is out of date with the changelog."),
                    String::new(),
                    "  An entry was added or edited and the feed was not rebuilt, so".to_string(),
                    "  a reader would be told something the page no longer says.".to_string(),
                    format!("  Run: xtask {GATE}"),
                ]);
            }
        }
        return Outcome::pass(vec![format!(
            "changelog feed and data are current ({} release(s)).",
            items.len()
        )]);
    }
    for (relative, is_feed) in OUTPUTS {
        let body = if is_feed { &xml } else { &payload };
        if let Err(error) = std::fs::write(tree.path(relative), body) {
            return Outcome::refuse(vec![format!(
                "{relative} cannot be written: {error}. Check its permissions, then run it again."
            )]);
        }
    }
    Outcome::pass(vec![format!(
        "wrote changelog.xml and changelog.json from {} release(s), under release-notes/ and under site/ where they are served",
        items.len()
    )])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_detail_keeps_headings_and_items_on_their_own_lines() {
        let fragment = "<h3>Apple</h3><ul><li>The record is <b>kept</b>.</li><li></li><li>A second item.</li></ul>";
        assert_eq!(
            lines_of(fragment),
            "**Apple**\n- The record is kept .\n- A second item."
        );
        assert_eq!(lines_of("<p>Only a paragraph.</p>"), "Only a paragraph.");
    }
    use crate::gates::xml;

    const FIXTURE: &str = r#"
<!-- changelog:entry v0.3.0-beta.20260803 -->
<section id="v0-3-0-beta-20260803">
  <p class="plate-no">v0.3.0-beta.20260803</p>
  <h2>3 August 2026</h2>
  <p>A summary with an &amp; in it.</p>
  <h3>Chat</h3>
  <ol class="steps"><li><span>Something changed.</span></li></ol>
</section>

<!-- changelog:entry v0.2.0-beta.20260727 -->
<section id="v0-2-0-beta-20260727">
  <p class="plate-no">v0.2.0-beta.20260727</p>
  <h2>27 July 2026</h2>
  <p>The first one.</p>
</section>
"#;

    #[test]
    fn the_reader_reads_each_entry() {
        let items = entries(FIXTURE).expect("reads");
        assert_eq!(items.len(), 2, "both entries are read");
        assert_eq!(
            items[0].version, "v0.3.0-beta.20260803",
            "newest first, as the page orders them"
        );
        assert_eq!(
            items[0].date, "2026-08-03",
            "the date is read from the heading"
        );
        assert!(
            items[0].published.starts_with("Mon, 03 Aug 2026"),
            "RFC 822, in English"
        );
        assert_eq!(
            items[0].summary, "A summary with an & in it.",
            "the summary is text, not markup"
        );
        assert!(
            items[0].body.contains("Something changed."),
            "the body carries the detail"
        );
    }

    #[test]
    fn the_feed_is_well_formed() {
        let items = entries(FIXTURE).expect("reads");
        let out = feed(&items);
        assert!(
            out.contains("<?xml version=\"1.0\""),
            "the feed declares itself"
        );
        assert!(xml::parse(&out).is_ok(), "the feed parses as XML");
        let marker = out
            .split_once("<!--")
            .unwrap()
            .1
            .split_once("-->")
            .unwrap()
            .0;
        assert!(
            !marker.contains("--"),
            "no double hyphen inside the marker comment: {marker:?}"
        );
        assert_eq!(out.matches("<item>").count(), 2, "one item per release");
        assert!(
            out.contains("<guid isPermaLink=\"false\">v0.3.0-beta.20260803</guid>"),
            "the guid is the version"
        );
        assert!(
            out.contains("&amp;") && !out.contains("an & in"),
            "the ampersand is escaped, so the feed parses"
        );
        assert_eq!(
            out.matches("<channel>").count(),
            out.matches("</channel>").count(),
            "the channel closes"
        );
    }

    #[test]
    fn the_json_links_each_release() {
        let items = entries(FIXTURE).expect("reads");
        let payload: Value = serde_json::from_str(&data(&items)).expect("json");
        let releases = payload["releases"].as_array().expect("releases");
        assert_eq!(releases.len(), 2, "the JSON carries both");
        assert!(
            releases[0]["url"]
                .as_str()
                .unwrap()
                .ends_with("#v0-3-0-beta-20260803"),
            "each links to its anchor"
        );
    }

    #[test]
    fn an_entry_with_no_date_is_refused() {
        assert!(entries(
            "<!-- changelog:entry v9 -->\n<section id=\"v9\"><p>no date</p></section>"
        )
        .is_err());
    }

    #[test]
    fn the_shipped_page_still_parses() {
        let root = crate::tree::repo_root();
        let page = read_text(&root.join(PAGE)).expect("the page");
        assert!(
            !entries(&page).expect("parses").is_empty(),
            "the shipped page still parses"
        );
    }

    #[test]
    fn dates_read_the_way_strptime_reads_them() {
        assert_eq!(
            long_date("3 August 2026").unwrap().to_string(),
            "2026-08-03"
        );
        assert_eq!(
            long_date("03 august  2026").unwrap().to_string(),
            "2026-08-03"
        );
        assert!(long_date("3 Aug 2026").is_err());
        assert!(long_date("31 June 2026").is_err());
        assert_eq!(
            rfc822(Date::new(2026, 7, 27).unwrap()),
            "Mon, 27 Jul 2026 00:00:00 +0000"
        );
    }
}
