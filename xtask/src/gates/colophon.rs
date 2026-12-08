use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;

use super::text::{fancy, plain, py_list_repr, py_split, py_strip, read_text, Fancy};
use super::Outcome;
use crate::tree::Tree;

const ROOTS: [&str; 3] = ["site", "site/docs", "release-notes"];
const FOOTER: [&str; 11] = [
    "/",
    "/features",
    "/pricing",
    "/industries",
    "/docs",
    "/protocol",
    "/support",
    "/enterprise",
    "/hardware",
    "/developers",
    "/privacy",
];
const NOT_SERVED: [&str; 0] = [];
const CONTACT: &str = "mailto:hello@getwhelk.com";
const COMMUNITY: &str = "https://discord.gg/kqPnzFhVf5";
const REPOSITORY: &str = "https://github.com/getwhelk/whelk";

static MASTHEAD: LazyLock<Regex> =
    LazyLock::new(|| plain(r#"(?s)<header[^>]*class="[^"]*masthead[^"]*"[^>]*>(.*?)</header>"#));
static BRAND: LazyLock<Regex> = LazyLock::new(|| plain(r#"(?s)<a class="brand" href="/">.*?</a>"#));
static NAV: LazyLock<Regex> =
    LazyLock::new(|| plain(r#"(?s)<nav[^>]*class="[^"]*nav[^"]*"[^>]*>(.*?)</nav>"#));
static NAV_LINK: LazyLock<Regex> =
    LazyLock::new(|| plain(r#"<a href="([^"]+)"([^>]*)>([^<]*)</a>"#));
static COMMUNITY_HREF: LazyLock<Regex> =
    LazyLock::new(|| plain(r#"href="(https://discord\.gg/[^"]*)""#));
static COMMUNITY_BARE: LazyLock<Fancy> =
    LazyLock::new(|| fancy(r#"<a\b(?=[^>]*href="https://discord\.gg/)(?![^>]*\brel=)[^>]*>"#));
static COLOPHON: LazyLock<Regex> =
    LazyLock::new(|| plain(r#"(?s)<footer[^>]*class="[^"]*colophon[^"]*"[^>]*>(.*?)</footer>"#));
static HREF: LazyLock<Regex> = LazyLock::new(|| plain(r#"href="([^"]+)""#));
static ENTITY: LazyLock<Regex> = LazyLock::new(|| plain(r"(?:&copy;|©)\s*\d{4}\s*([^<]+)"));
static ANCHOR: LazyLock<Regex> = LazyLock::new(|| plain(r"(?s)<a\b[^>]*>.*?</a>"));
static TAG: LazyLock<Regex> = LazyLock::new(|| plain(r"<[^>]+>"));

type Pages = BTreeMap<String, String>;
type Nav = Vec<(String, String)>;

pub fn run(tree: &Tree, _: &[String]) -> Outcome {
    let found = match pages(tree) {
        Ok(found) => found,
        Err(problem) => return Outcome::fail(vec![format!("::error::lint-colophon: {problem}")]),
    };
    let mut texts = Pages::new();
    for page in found.keys() {
        match read_text(&tree.path(page)) {
            Ok(text) => {
                texts.insert(page.clone(), text);
            }
            Err(problem) => {
                return Outcome::fail(vec![format!("::error::lint-colophon: {problem}")])
            }
        }
    }
    check(&found, &texts)
}

fn route_of(page: &str) -> String {
    let path = Path::new(page);
    let name = path.file_name().map(|name| name.to_string_lossy());
    let stem = path
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default();
    if name.as_deref() == Some("index.html") {
        return "/".to_string();
    }
    let parent = path
        .parent()
        .and_then(Path::file_name)
        .map(|name| name.to_string_lossy());
    if parent.as_deref() == Some("docs") {
        return format!("/docs/{stem}");
    }
    format!("/{stem}")
}

fn pages(tree: &Tree) -> Result<Pages, String> {
    let mut found = Pages::new();
    for root in ROOTS {
        let mut paths: Vec<std::path::PathBuf> = std::fs::read_dir(tree.path(root))
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| {
                path.extension()
                    .is_some_and(|extension| extension == "html")
            })
            .collect();
        paths.sort();
        for path in paths {
            let page = format!(
                "{root}/{}",
                path.file_name().expect("a name").to_string_lossy()
            );
            if colophon_of(&read_text(&path)?).is_some() {
                let route = route_of(&page);
                found.insert(page, route);
            }
        }
    }
    Ok(found)
}

fn required_routes(found: &Pages) -> BTreeSet<String> {
    found
        .values()
        .filter(|route| FOOTER.contains(&route.as_str()))
        .cloned()
        .collect()
}

fn orphan_findings(found: &Pages, texts: &Pages) -> Vec<String> {
    let inside: Vec<&str> = found
        .iter()
        .filter(|(_, route)| FOOTER.contains(&route.as_str()))
        .map(|(page, _)| texts[page].as_str())
        .collect();
    let text = inside.join("\n");
    found
        .iter()
        .filter(|(_, route)| {
            !FOOTER.contains(&route.as_str()) && !NOT_SERVED.contains(&route.as_str())
        })
        .filter(|(_, route)| !text.contains(&format!("href=\"{route}\"")))
        .map(|(page, route)| {
            format!(
                "{page}: not in the footer and nothing in the footer links to {route}, so a reader cannot reach it"
            )
        })
        .collect()
}

fn nav_agreement_findings(sets: &BTreeMap<String, Nav>) -> Vec<String> {
    let distinct: BTreeSet<&Nav> = sets.values().collect();
    if distinct.len() < 2 {
        return Vec::new();
    }
    let mut findings = vec!["the mastheads carry more than one navigation:".to_string()];
    for (page, nav) in sets {
        let routes: Vec<&str> = nav.iter().map(|(route, _)| route.as_str()).collect();
        findings.push(format!("    {}  ({page})", py_list_repr(&routes)));
    }
    findings
}

fn nav_route_findings(
    found: &Pages,
    sets: &BTreeMap<String, Nav>,
    not_served: &[&str],
) -> Vec<String> {
    let serves: BTreeSet<&str> = found
        .values()
        .map(String::as_str)
        .filter(|route| !not_served.contains(route))
        .collect();
    let named: BTreeSet<&str> = sets
        .values()
        .flatten()
        .map(|(route, _)| route.as_str())
        .collect();
    named
        .difference(&serves)
        .map(|route| {
            format!("the navigation names {route}, which no page in this repository serves")
        })
        .collect()
}

fn colophon_of(text: &str) -> Option<&str> {
    COLOPHON
        .captures(text)
        .map(|found| found.get(1).expect("a group").as_str())
}

fn findings_for(page: &str, route: &str, text: &str, required: &BTreeSet<String>) -> Vec<String> {
    let Some(inner) = colophon_of(text) else {
        return vec![format!(
            "{page}: no colophon, so nothing holds its footer to the others"
        )];
    };
    let hrefs: BTreeSet<&str> = HREF
        .captures_iter(inner)
        .map(|found| found.get(1).expect("a group").as_str())
        .collect();
    let addresses: BTreeSet<&str> = hrefs
        .iter()
        .map(|href| href.split('?').next().unwrap_or_default())
        .collect();
    let mut findings = Vec::new();
    for wanted in required.iter().filter(|wanted| *wanted != route) {
        if !hrefs.contains(wanted.as_str()) {
            findings.push(format!("{page}: does not link to {wanted}"));
        }
    }
    if hrefs.contains(route) {
        findings.push(format!("{page}: links to itself ({route})"));
    }
    if !addresses.contains(CONTACT) {
        findings.push(format!("{page}: does not offer {CONTACT}"));
    }
    if !addresses.contains(COMMUNITY) {
        findings.push(format!(
            "{page}: does not offer the community at {COMMUNITY}"
        ));
    }
    if !addresses.contains(REPOSITORY) {
        findings.push(format!("{page}: does not link the source at {REPOSITORY}"));
    }
    let invites: BTreeSet<&str> = COMMUNITY_HREF
        .captures_iter(text)
        .map(|found| found.get(1).expect("a group").as_str())
        .filter(|href| *href != COMMUNITY)
        .collect();
    for href in invites {
        findings.push(format!(
            "{page}: links to {href}, and the community is {COMMUNITY}"
        ));
    }
    let bare = if COMMUNITY_BARE.may_match(text) {
        COMMUNITY_BARE
            .exact
            .find_iter(text)
            .filter(Result::is_ok)
            .count()
    } else {
        0
    };
    for _ in 0..bare {
        findings.push(format!(
            "{page}: a community link is missing rel=\"noreferrer\", so following it would tell Discord which page the reader came from"
        ));
    }
    if !ENTITY.is_match(inner) {
        findings.push(format!(
            "{page}: names no entity, so nothing says who publishes it"
        ));
    }
    findings.extend(masthead_findings(page, route, text));
    findings
}

fn promise_of(inner: &str) -> String {
    let text = ANCHOR.replace_all(inner, "");
    let text = TAG.replace_all(&text, " ");
    py_split(&text.replace("&middot;", " ")).join(" ")
}

fn promise_findings(texts: &Pages) -> Vec<String> {
    let said: BTreeMap<&str, String> = texts
        .iter()
        .filter_map(|(page, text)| {
            colophon_of(text).map(|inner| (page.as_str(), promise_of(inner)))
        })
        .collect();
    let distinct: BTreeSet<&String> = said.values().collect();
    if distinct.len() < 2 {
        return Vec::new();
    }
    let mut variants: Vec<(&str, Vec<&str>)> = Vec::new();
    for (page, promise) in &said {
        match variants.iter_mut().find(|(seen, _)| *seen == promise) {
            Some((_, pages)) => pages.push(page),
            None => variants.push((promise, vec![page])),
        }
    }
    let wordings: Vec<Vec<char>> = variants
        .iter()
        .map(|(promise, _)| promise.chars().collect())
        .collect();
    let common = shared_prefix(&wordings);
    let mut findings = vec![format!(
        "the colophons do not say the same thing ({} wordings):",
        variants.len()
    )];
    variants.sort_by_key(|(_, pages)| std::cmp::Reverse(pages.len()));
    for (promise, pages) in variants {
        let tail: String = promise.chars().skip(common).take(100).collect();
        findings.push(format!("    x{}: ...{tail}", pages.len()));
        findings.push(format!("        {}", pages.join(", ")));
    }
    findings
}

fn shared_prefix(strings: &[Vec<char>]) -> usize {
    let shortest = strings.iter().map(Vec::len).min().unwrap_or(0);
    (0..shortest)
        .find(|index| {
            strings
                .iter()
                .map(|chars| chars[*index])
                .collect::<BTreeSet<char>>()
                .len()
                > 1
        })
        .unwrap_or(shortest)
}

fn masthead(text: &str) -> Option<&str> {
    MASTHEAD
        .captures(text)
        .map(|found| found.get(1).expect("a group").as_str())
}

fn brand_of(text: &str) -> Option<String> {
    let head = masthead(text)?;
    BRAND
        .find(head)
        .map(|brand| py_split(brand.as_str()).join(" "))
}

fn nav_of(text: &str) -> Option<Vec<(String, String, bool)>> {
    let head = masthead(text)?;
    let block = NAV.captures(head)?;
    Some(
        NAV_LINK
            .captures_iter(block.get(1).expect("a group").as_str())
            .map(|link| {
                (
                    link[1].to_string(),
                    py_strip(&link[3]).to_string(),
                    link[2].contains("aria-current=\"page\""),
                )
            })
            .collect(),
    )
}

fn navs(texts: &Pages) -> BTreeMap<String, Nav> {
    texts
        .iter()
        .filter_map(|(page, text)| {
            nav_of(text).map(|nav| {
                (
                    page.clone(),
                    nav.into_iter()
                        .map(|(route, label, _)| (route, label))
                        .collect(),
                )
            })
        })
        .collect()
}

fn masthead_findings(page: &str, route: &str, text: &str) -> Vec<String> {
    let Some(head) = masthead(text) else {
        return vec![format!("{page}: no masthead")];
    };
    if !BRAND.is_match(head) {
        return vec![format!(
            "{page}: the masthead does not open with the brand block the others do"
        )];
    }
    let nav = nav_of(text).unwrap_or_default();
    if nav.is_empty() {
        return vec![format!(
            "{page}: the masthead carries no navigation, so this page is a dead end"
        )];
    }
    let routes: Vec<&str> = nav.iter().map(|(route, _, _)| route.as_str()).collect();
    let marked: Vec<&str> = nav
        .iter()
        .filter(|(_, _, current)| *current)
        .map(|(route, _, _)| route.as_str())
        .collect();
    let mut findings = Vec::new();
    if routes.contains(&route) {
        if marked != [route] {
            let shown = if marked.is_empty() {
                "nothing".to_string()
            } else {
                py_list_repr(&marked)
            };
            findings.push(format!(
                "{page}: the navigation marks {shown} as the current page and this page is {route}"
            ));
        }
    } else if !marked.is_empty() {
        findings.push(format!(
            "{page}: the navigation marks {} as current, and this page is {route}, which it does not name",
            py_list_repr(&marked)
        ));
    }
    findings
}

fn entities(texts: &Pages) -> BTreeMap<String, String> {
    texts
        .iter()
        .filter_map(|(page, text)| {
            let named = ENTITY.captures(colophon_of(text)?)?;
            Some((page.clone(), py_strip(&named[1]).to_string()))
        })
        .collect()
}

fn cross_page_findings(found: &Pages, texts: &Pages) -> Vec<String> {
    let mut findings = orphan_findings(found, texts);
    let sets = navs(texts);
    findings.extend(nav_route_findings(found, &sets, &NOT_SERVED));
    findings.extend(nav_agreement_findings(&sets));
    findings.extend(promise_findings(texts));
    let marks: BTreeMap<String, String> = texts
        .iter()
        .filter_map(|(page, text)| {
            brand_of(text)
                .filter(|brand| !brand.is_empty())
                .map(|brand| (page.clone(), brand))
        })
        .collect();
    if marks.values().collect::<BTreeSet<_>>().len() > 1 {
        findings.push("the mastheads open with more than one brand block:".to_string());
        for (page, brand) in &marks {
            findings.push(format!("    {brand}  ({page})"));
        }
    }
    let named = entities(texts);
    if named.values().collect::<BTreeSet<_>>().len() > 1 {
        findings.push("the pages name more than one entity:".to_string());
        for (page, entity) in &named {
            findings.push(format!("    {entity}  ({page})"));
        }
    }
    findings
}

fn all_findings(found: &Pages, texts: &Pages, required: &BTreeSet<String>) -> Vec<String> {
    let mut findings = Vec::new();
    for (page, route) in found {
        findings.extend(findings_for(page, route, &texts[page], required));
    }
    findings.extend(cross_page_findings(found, texts));
    findings
}

const RULES: &str = "
Four rules, and the finding above says which one broke.

  links    every colophon offers the same set, minus its own page,
           plus the contact address and the community
  promise  the prose between those links is identical everywhere
  entity   one company name across every page
  nav      one masthead, marking the page you are on

The footer is where a legal obligation lives, so a reader on any
page must reach the privacy policy.

site/protocol.html is generated: fix build-docs-tech.py and commit
the regenerated page, or this passes on a stale file.";

fn check(found: &Pages, texts: &Pages) -> Outcome {
    let required = required_routes(found);
    if found.is_empty() {
        return Outcome::fail(vec![
            "::error::no page carries a colophon, so this gate checks nothing".to_string(),
        ]);
    }
    let findings = all_findings(found, texts, &required);
    if findings.is_empty() {
        return Outcome::pass(vec![format!(
            "==> {} colophons, same links, same promise and one entity ({} served routes)",
            found.len(),
            required.len()
        )]);
    }
    let mut lines = vec!["::error::the colophons disagree".to_string()];
    lines.extend(findings.iter().map(|finding| format!("  {finding}")));
    lines.extend(RULES.split('\n').map(str::to_string));
    Outcome::fail(lines)
}

#[cfg(test)]
mod tests {

    use super::*;

    const NAV_ROUTES: [&str; 6] = [
        "/features",
        "/pricing",
        "/industries",
        "/enterprise",
        "/docs",
        "/support",
    ];
    const ENTITY_TEXT: &str = "&copy; 2026 Grazier Ventures LLC";

    fn repo() -> Tree {
        Tree::at(crate::tree::repo_root())
    }

    fn nav_tuple(mast: &str) -> Nav {
        nav_of(mast)
            .unwrap_or_default()
            .into_iter()
            .map(|(route, label, _)| (route, label))
            .collect()
    }

    fn mast_for(route: &str, drop: Option<&str>) -> String {
        let links: String = NAV_ROUTES
            .iter()
            .filter(|r| Some(**r) != drop)
            .map(|r| {
                let current = if *r == route {
                    " aria-current=\"page\""
                } else {
                    ""
                };
                format!("<a href=\"{r}\"{current}>{r}</a>")
            })
            .collect();
        format!(
            "<header class=\"masthead\"><a class=\"brand\" href=\"/\"><span>Whelk: Private AI</span></a><nav class=\"nav\">{links}</nav></header>"
        )
    }

    fn page(links: &[&str], entity: &str, mast: &str) -> String {
        let body: Vec<String> = links
            .iter()
            .map(|h| {
                let rel = if *h == COMMUNITY || *h == REPOSITORY {
                    " rel=\"noreferrer\""
                } else {
                    ""
                };
                format!("<a href=\"{h}\"{rel}>x</a>")
            })
            .collect();
        format!(
            "{mast}<footer class=\"colophon\">{} {entity}</footer>",
            body.join(" ")
        )
    }

    fn served() -> BTreeSet<String> {
        ["/", "/docs", "/protocol", "/privacy", "/terms"]
            .map(str::to_string)
            .into()
    }

    fn full() -> Vec<&'static str> {
        let mut routes = vec!["/", "/docs", "/privacy", "/protocol", "/terms"];
        routes.extend([CONTACT, COMMUNITY, REPOSITORY]);
        routes
    }

    fn without(exclude: &[&str]) -> Vec<&'static str> {
        full()
            .into_iter()
            .filter(|x| !exclude.contains(x))
            .collect()
    }

    fn check_one(route: &str, links: &[&str], entity: &str, mast: Option<&str>) -> Vec<String> {
        let mast = mast.map_or_else(|| mast_for(route, None), str::to_string);
        findings_for("p.html", route, &page(links, entity, &mast), &served())
    }

    fn any(findings: &[String], needle: &str) -> bool {
        findings.iter().any(|finding| finding.contains(needle))
    }

    fn colophon_for(route: &str, entity: &str, drop: Option<&str>, promise: &str) -> String {
        let links: String = NAV_ROUTES
            .iter()
            .filter(|r| **r != route && Some(**r) != drop)
            .map(|r| format!("<a href=\"{r}\">{r}</a>"))
            .collect();
        let contact = format!(
            "<a href=\"mailto:hello@getwhelk.com\">hello@getwhelk.com</a><a href=\"{COMMUNITY}\" rel=\"noreferrer\">Community</a><a href=\"{REPOSITORY}\" rel=\"noreferrer\">GitHub</a>"
        );
        format!(
            "<footer class=\"colophon\">{promise}{links}{contact}<p>&copy; 2026 {entity}</p></footer>"
        )
    }

    const PROMISE: &str = "The record stays on your hardware.";
    const ENTITY_NAME: &str = "Grazier Ventures LLC";

    fn clean_colophon(route: &str) -> String {
        colophon_for(route, ENTITY_NAME, None, PROMISE)
    }

    fn small_site(extra: &[(&str, &str)]) -> (Pages, Pages) {
        let mut found: Pages = NAV_ROUTES
            .iter()
            .enumerate()
            .map(|(i, route)| (format!("p{i}.html"), route.to_string()))
            .collect();
        for (page, route) in extra {
            found.insert(page.to_string(), route.to_string());
        }
        let texts = found
            .iter()
            .map(|(page, route)| {
                (
                    page.clone(),
                    format!("{}{}", mast_for(route, None), clean_colophon(route)),
                )
            })
            .collect();
        (found, texts)
    }

    fn one_fault_site(target_mast: &str, target_colophon: Option<&str>) -> Vec<String> {
        let (found, mut texts) = small_site(&[]);
        let last = NAV_ROUTES[NAV_ROUTES.len() - 1];
        let colophon = target_colophon.map_or_else(|| clean_colophon(last), str::to_string);
        texts.insert(
            format!("p{}.html", NAV_ROUTES.len() - 1),
            format!("{target_mast}{colophon}"),
        );
        cross_page_findings(&found, &texts)
    }

    #[test]
    fn each_per_page_case() {
        assert!(check_one("/docs", &without(&["/docs"]), ENTITY_TEXT, None).is_empty());
        assert!(check_one("/", &without(&["/"]), ENTITY_TEXT, None).is_empty());
        assert!(any(
            &check_one("/docs", &without(&["/docs", "/privacy"]), ENTITY_TEXT, None),
            "/privacy"
        ));
        assert!(any(
            &check_one("/docs", &full(), ENTITY_TEXT, None),
            "links to itself"
        ));
        assert!(any(
            &check_one("/docs", &without(&["/docs", CONTACT]), ENTITY_TEXT, None),
            CONTACT
        ));
        assert!(any(
            &check_one("/docs", &without(&["/docs", COMMUNITY]), ENTITY_TEXT, None),
            "community"
        ));
        assert!(any(
            &check_one("/docs", &without(&["/docs", REPOSITORY]), ENTITY_TEXT, None),
            "does not link the source"
        ));
        assert!(check_one("/docs", &without(&["/docs"]), ENTITY_TEXT, None).is_empty());
        let other_invite = format!(
            "{}<a href=\"https://discord.gg/somewhere-else\" rel=\"noreferrer\">Join</a>",
            page(&without(&["/docs"]), ENTITY_TEXT, &mast_for("/docs", None))
        );
        assert!(any(
            &findings_for("p.html", "/docs", &other_invite, &served()),
            "and the community is"
        ));
        let bare = format!(
            "{}<a href=\"{COMMUNITY}\">Community</a>",
            page(
                &without(&["/docs", COMMUNITY]),
                ENTITY_TEXT,
                &mast_for("/docs", None)
            )
        );
        assert!(any(
            &findings_for("p.html", "/docs", &bare, &served()),
            "noreferrer"
        ));
        assert!(any(
            &check_one("/docs", &without(&["/docs"]), "", None),
            "names no entity"
        ));
        assert!(!findings_for("p.html", "/docs", "<footer>nothing</footer>", &served()).is_empty());
        let mut subject = without(&["/docs", CONTACT]);
        let with_subject = format!("{CONTACT}?subject=Hi");
        subject.push(&with_subject);
        assert!(check_one("/docs", &subject, ENTITY_TEXT, None).is_empty());
        let mut extra = without(&["/docs"]);
        extra.push("/changelog.xml");
        assert!(check_one("/docs", &extra, ENTITY_TEXT, None).is_empty());
    }

    #[test]
    fn each_masthead_case() {
        let minus_docs = without(&["/docs"]);
        assert!(any(
            &check_one(
                "/docs",
                &minus_docs,
                ENTITY_TEXT,
                Some("<header class=\"masthead\">x</header>")
            ),
            "brand block"
        ));
        assert!(any(
            &check_one(
                "/docs",
                &minus_docs,
                ENTITY_TEXT,
                Some("<header class=\"masthead\"><a class=\"brand\" href=\"/\">x</a></header>")
            ),
            "carries no navigation"
        ));
        assert!(any(
            &check_one(
                "/docs",
                &minus_docs,
                ENTITY_TEXT,
                Some(&mast_for("/pricing", None))
            ),
            "current page and this page is"
        ));
        assert!(any(
            &check_one(
                "/docs",
                &minus_docs,
                ENTITY_TEXT,
                Some(&mast_for("/nowhere", None))
            ),
            "marks nothing"
        ));
        assert!(any(
            &check_one(
                "/finance",
                &without(&["/finance"]),
                ENTITY_TEXT,
                Some(&mast_for("/docs", None))
            ),
            "which it does not name"
        ));
        assert!(check_one(
            "/finance",
            &without(&["/finance"]),
            ENTITY_TEXT,
            Some(&mast_for("/nowhere", None))
        )
        .is_empty());
        let disclosure = "<header class=\"masthead\"><a class=\"brand\" href=\"/\"><span>Whelk: Private AI</span></a><nav class=\"nav\"><a href=\"/features\">Features</a><details class=\"nav-group\"><summary>Industries</summary><div class=\"nav-menu\"><a href=\"/industries\">All industries</a><a href=\"/finance\" aria-current=\"page\">Finance</a></div></details></nav></header>";
        let nav = nav_of(disclosure).unwrap_or_default();
        let routes: Vec<&str> = nav.iter().map(|(r, _, _)| r.as_str()).collect();
        assert_eq!(routes, ["/features", "/industries", "/finance"]);
        let marked: Vec<&str> = nav
            .iter()
            .filter(|(_, _, current)| *current)
            .map(|(r, _, _)| r.as_str())
            .collect();
        assert_eq!(marked, ["/finance"]);
        assert!(!check_one("/docs", &minus_docs, ENTITY_TEXT, Some("")).is_empty());
        let empty_nav = "<header class=\"masthead\"><a class=\"brand\" href=\"/\"><span>Whelk: Private AI</span></a><nav class=\"nav\"></nav></header>";
        assert!(any(
            &check_one("/docs", &minus_docs, ENTITY_TEXT, Some(empty_nav)),
            "carries no navigation"
        ));
    }

    #[test]
    fn each_route_case() {
        assert_eq!(route_of("site/index.html"), "/");
        assert_eq!(route_of("site/terms.html"), "/terms");
        assert_eq!(route_of("release-notes/changelog.html"), "/changelog");
    }

    #[test]
    fn each_real_tree_case() {
        let tree = repo();
        let found = pages(&tree).expect("the pages read");
        assert!(found.contains_key("site/index.html") && found.contains_key("site/privacy.html"));
        assert!(found.contains_key("release-notes/changelog.html"));
        assert!(found.contains_key("site/changelog.html"));
        let required = required_routes(&found);
        assert!(!required.contains("/changelog") && required.contains("/privacy"));
        let mut more = found.clone();
        more.insert("site/pricing.html".to_string(), "/pricing".to_string());
        assert_eq!(required_routes(&more), required);
        assert!(required.contains("/support"));
        let real: Pages = found
            .keys()
            .map(|page| {
                (
                    page.clone(),
                    read_text(&tree.path(page)).expect("the page reads"),
                )
            })
            .collect();
        assert!(orphan_findings(&found, &real).is_empty());
        assert!(found.contains_key("site/legal.html") && !required.contains("/legal"));
        let mut lost = found.clone();
        lost.insert("site/nowhere.html".to_string(), "/nowhere".to_string());
        assert!(!orphan_findings(&lost, &real).is_empty());
        assert!(orphan_findings(&found, &real)
            .iter()
            .all(|f| !f.contains("changelog")));
        assert_eq!(navs(&real).values().collect::<BTreeSet<_>>().len(), 1);
        let brands: BTreeSet<String> = real.values().filter_map(|text| brand_of(text)).collect();
        assert_eq!(brands.len(), 1);
        assert_eq!(entities(&real).values().collect::<BTreeSet<_>>().len(), 1);
        assert!(check(&found, &real).ok, "quiet on the committed pages");
    }

    #[test]
    fn each_navigation_case() {
        let two = BTreeMap::from([
            ("a.html".to_string(), nav_tuple(&mast_for("/docs", None))),
            (
                "b.html".to_string(),
                nav_tuple(&mast_for("/docs", Some("/pricing"))),
            ),
        ]);
        assert!(!nav_agreement_findings(&two).is_empty());
        let same = BTreeMap::from([
            ("a.html".to_string(), nav_tuple(&mast_for("/docs", None))),
            ("b.html".to_string(), nav_tuple(&mast_for("/pricing", None))),
        ]);
        assert!(nav_agreement_findings(&same).is_empty());
        let nav = |routes: &[(&str, &str)]| -> Nav {
            routes
                .iter()
                .map(|(r, l)| (r.to_string(), l.to_string()))
                .collect()
        };
        let one: Pages = BTreeMap::from([("a.html".to_string(), "/docs".to_string())]);
        let gone = BTreeMap::from([(
            "a.html".to_string(),
            nav(&[("/docs", "Docs"), ("/gone", "Gone")]),
        )]);
        assert!(!nav_route_findings(&one, &gone, &NOT_SERVED).is_empty());
        let both: Pages = BTreeMap::from([
            ("a.html".to_string(), "/docs".to_string()),
            ("b.html".to_string(), "/pricing".to_string()),
        ]);
        let served = BTreeMap::from([(
            "a.html".to_string(),
            nav(&[("/docs", "Docs"), ("/pricing", "Pricing")]),
        )]);
        assert!(nav_route_findings(&both, &served, &NOT_SERVED).is_empty());
        let roadmap: Pages = BTreeMap::from([
            ("a.html".to_string(), "/docs".to_string()),
            (
                "release-notes/roadmap.html".to_string(),
                "/roadmap".to_string(),
            ),
        ]);
        let names = BTreeMap::from([(
            "a.html".to_string(),
            nav(&[("/docs", "Docs"), ("/roadmap", "Roadmap")]),
        )]);
        assert!(!nav_route_findings(&roadmap, &names, &["/roadmap"]).is_empty());
    }

    #[test]
    fn each_brand_case() {
        assert_eq!(
            brand_of("<header class=\"masthead\"><a class=\"brand\" href=\"/\">\n  <span>W</span>\n</a></header>"),
            brand_of("<header class=\"masthead\"><a class=\"brand\" href=\"/\"> <span>W</span> </a></header>")
        );
        assert_ne!(
            brand_of("<header class=\"masthead\"><a class=\"brand\" href=\"/\"><span>Whelk</span></a></header>"),
            brand_of("<header class=\"masthead\"><a class=\"brand\" href=\"/\"><span>Whelk: Private AI</span></a></header>")
        );
    }

    #[test]
    fn each_cross_page_case() {
        let last = NAV_ROUTES[NAV_ROUTES.len() - 1];
        assert!(one_fault_site(&mast_for(last, None), None).is_empty());
        assert!(any(
            &one_fault_site(&mast_for(last, Some("/pricing")), None),
            "more than one navigation"
        ));
        assert!(any(
            &one_fault_site(
                &mast_for(last, None),
                Some(&colophon_for(last, "Whelk Ltd.", None, PROMISE))
            ),
            "more than one entity"
        ));
        assert!(any(
            &one_fault_site(
                &mast_for(last, None),
                Some(&colophon_for(last, ENTITY_NAME, None, "None of it leaves."))
            ),
            "do not say the same thing"
        ));
        let agreeing: Pages = NAV_ROUTES
            .iter()
            .enumerate()
            .map(|(i, r)| {
                (
                    format!("p{i}.html"),
                    format!("{}{}", mast_for(r, None), clean_colophon(r)),
                )
            })
            .collect();
        assert!(promise_findings(&agreeing).is_empty());
        assert!(any(
            &one_fault_site(
                &mast_for(last, None)
                    .replace("<span>Whelk: Private AI</span>", "<span>Whelk</span>"),
                None
            ),
            "more than one brand block"
        ));
        let first = NAV_ROUTES[0];
        let lone_found = BTreeMap::from([("p0.html".to_string(), first.to_string())]);
        let lone_text = BTreeMap::from([(
            "p0.html".to_string(),
            format!("{}{}", mast_for(first, None), clean_colophon(first)),
        )]);
        assert!(any(
            &cross_page_findings(&lone_found, &lone_text),
            "which no page in this repository serves"
        ));
        let (found, texts) = small_site(&[("lost.html", "/lost")]);
        assert!(any(&cross_page_findings(&found, &texts), "cannot reach it"));
    }

    #[test]
    fn each_whole_gate_case() {
        let (site, clean) = small_site(&[]);
        let required = required_routes(&site);
        let first = NAV_ROUTES[0];
        let with = |text: String| {
            let mut texts = clean.clone();
            texts.insert("p0.html".to_string(), text);
            texts
        };
        let entity = with(format!(
            "{}{}",
            mast_for(first, None),
            colophon_for(first, "Whelk Ltd.", None, PROMISE)
        ));
        assert!(any(
            &all_findings(&site, &entity, &required),
            "more than one entity"
        ));
        let bare = with(mast_for(first, None));
        assert!(any(&all_findings(&site, &bare, &required), "p0.html"));
        let dropped = with(format!(
            "{}{}",
            mast_for(first, None),
            colophon_for(first, ENTITY_NAME, Some(NAV_ROUTES[1]), PROMISE)
        ));
        assert!(any(
            &all_findings(&site, &dropped, &required),
            &format!("does not link to {}", NAV_ROUTES[1])
        ));
        assert!(!check(&site, &entity).ok);
        assert!(!check(&site, &dropped).ok);
        assert!(check(&site, &clean).ok);
        assert!(!check(&Pages::new(), &Pages::new()).ok);
    }

    #[test]
    fn a_disagreement_lists_each_wording_with_its_pages() {
        let last = NAV_ROUTES[NAV_ROUTES.len() - 1];
        let found = one_fault_site(
            &mast_for(last, None),
            Some(&colophon_for(last, ENTITY_NAME, None, "None of it leaves.")),
        );
        assert_eq!(
            found,
            vec![
                "the colophons do not say the same thing (2 wordings):",
                "    x5: ...The record stays on your hardware. &copy; 2026 Grazier Ventures LLC",
                "        p0.html, p1.html, p2.html, p3.html, p4.html",
                "    x1: ...None of it leaves. &copy; 2026 Grazier Ventures LLC",
                "        p5.html",
            ]
        );
    }
}
