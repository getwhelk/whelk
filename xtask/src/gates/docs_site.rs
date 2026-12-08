use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::LazyLock;

use regex::Regex;

use super::args;
use super::html::unescape;
use super::pyformat::{fill, html_escape};
use super::site_chrome;
use super::text::{files_under, plain, py_strip, read_text, relative};
use super::Outcome;
use crate::tree::Tree;

const GATE: &str = "build-docs-site";

#[derive(Clone, Copy)]
pub struct Page {
    pub path: &'static str,
    pub route: &'static str,
    pub title: &'static str,
    pub group: &'static str,
    pub owner: &'static str,
}

const GROUPS: [&str; 6] = [
    "Start",
    "Install and connect",
    "Use Whelk",
    "Run Whelk Server",
    "Build on Whelk",
    "Help",
];

const fn page(
    path: &'static str,
    route: &'static str,
    title: &'static str,
    group: &'static str,
) -> Page {
    Page {
        path,
        route,
        title,
        group,
        owner: "",
    }
}

pub const PAGES: [Page; 9] = [
    page("site/docs.html", "/docs", "Overview", "Start"),
    page(
        "site/docs/install.html",
        "/docs/install",
        "Install the app",
        "Install and connect",
    ),
    page(
        "site/docs/connect.html",
        "/docs/connect",
        "Connect a model server",
        "Install and connect",
    ),
    page(
        "site/docs/use.html",
        "/docs/use",
        "Chat, Work and connectors",
        "Use Whelk",
    ),
    page(
        "site/docs/network.html",
        "/docs/network",
        "Network and privacy",
        "Use Whelk",
    ),
    page(
        "site/docs/server.html",
        "/docs/server",
        "Run Whelk Server",
        "Run Whelk Server",
    ),
    page(
        "site/docs/enterprise.html",
        "/docs/enterprise",
        "Install Enterprise",
        "Run Whelk Server",
    ),
    Page {
        path: "site/protocol.html",
        route: "/protocol",
        title: "The protocol",
        group: "Build on Whelk",
        owner: "xtask build-docs-tech",
    },
    page(
        "site/docs/troubleshoot.html",
        "/docs/troubleshoot",
        "When something goes wrong",
        "Help",
    ),
];

const SEARCH: Page = Page {
    path: "site/docs/search.html",
    route: "/docs/search",
    title: "Search the documentation",
    group: "",
    owner: "xtask build-docs-site",
};

const LEGACY_IDS: &str = "
choose get-started finished install concepts three-ways prerequisites servers lm-studio-1234 ollama-11434
mlx-lm-8081 vllm-8000 unsloth-desktop llamacpp-8080 anything-else-any addressing adding configure chat work
setting-up-opencode setting-up-pi-over-ssh when-the-connection-drops which-one-to-use
what-approval-does-and-does-not-do connectors how-to-use-one what-is-available where-your-credentials-live
when-a-connector-breaks why-this-does-not-contradict-the-promise connecting-an-account
registering-an-app-with-a-provider what-a-connector-may-reach settings reference the-three-task-types
what-a-pinned-rule-resolves-to when-a-turn-moves-or-cannot-run trying-several-servers-in-order scaling server
installing-the-server starting-it one-address-for-everything keeping-it-running what-the-sandbox-needs
running-it-in-docker proxmox-and-hypervisors running-it-on-a-nas adding-it-to-the-app configuration
turning-capabilities-on the-mcp-gateway-and-connectors being-told-when-an-agent-has-a-question gotchas
what-the-transcript-is-made-of how-a-permission-works what-the-server-refuses-to-do loops-and-schedules
hardening-the-server-you-run perimeter setting-up-the-network tailscale-instead binding-safely
when-the-network-blips topologies how-much-memory team sharing-the-roster what-a-shared-row-says sharing-presets
what-a-team-can-ask-for seats-and-licenses open-source which-license-covers-what the-license-questions
community-and-enterprise contributing verifying the-signature-on-a-digest the-mac-disk-image
the-android-download what-cannot-be-checked-this-way custody nothing-leaves checks-you-can-do-today
what-an-armed-session-can-reach the-approval-each-action-needs where-the-record-lives
when-a-turn-goes-to-a-cloud-provider failures
";

static NAV: LazyLock<Regex> = LazyLock::new(|| plain(r#"(?s)<nav class="docs-nav".*?</nav>"#));
static TOC: LazyLock<Regex> = LazyLock::new(|| plain(r#"(?s)<nav class="docs-toc".*?</nav>"#));
static PAGER: LazyLock<Regex> = LazyLock::new(|| plain(r#"(?s)<nav class="docs-pager".*?</nav>"#));
static MOVED: LazyLock<Regex> =
    LazyLock::new(|| plain(r#"(?s)<section class="docs-moved".*?</section>"#));
static SECTION: LazyLock<Regex> =
    LazyLock::new(|| plain(r#"(?s)<section id="([\w-]+)"[^>]*>(.*?)</section>"#));
static H2: LazyLock<Regex> = LazyLock::new(|| plain(r"(?s)<h2[^>]*>(.*?)</h2>"));
static H3: LazyLock<Regex> = LazyLock::new(|| plain(r"(?s)<h3([^>]*)>(.*?)</h3>"));
static PARAGRAPH: LazyLock<fancy_regex::Regex> = LazyLock::new(|| {
    fancy_regex::Regex::new(
        r#"(?s)<(p|dd|li)\b(?![^>]*class="(?:plate-no|label)")[^>]*>(.*?)</\1>"#,
    )
    .expect("a valid pattern")
});
static ID: LazyLock<Regex> = LazyLock::new(|| plain(r#"\bid="([^"]+)""#));
static HREF: LazyLock<Regex> = LazyLock::new(|| plain(r#"href="([^"]*)""#));
static SOON: LazyLock<Regex> = LazyLock::new(|| plain(r#"(?s)<span class="soon">.*?</span>"#));
static TAG: LazyLock<Regex> = LazyLock::new(|| plain(r"<[^>]+>"));
static SPACES: LazyLock<Regex> = LazyLock::new(|| plain(r"[\s\x1c-\x1f]+"));
static FIRST_SENTENCE: LazyLock<Regex> = LazyLock::new(|| plain(r"^(.+?\.)(?:[\s\x1c-\x1f]|$)"));
static THEME: LazyLock<Regex> = LazyLock::new(|| plain(r#"<meta name="theme-color"[^>]*>"#));
static NOT_SLUG: LazyLock<Regex> = LazyLock::new(|| plain(r"[^a-z0-9]+"));
static ROUTE_LINK: LazyLock<Regex> = LazyLock::new(|| plain(r"^(/[\w/-]*)#([\w-]+)$"));

#[derive(Clone, Debug, PartialEq)]
pub struct Heading {
    pub ident: String,
    pub title: String,
    pub summary: String,
    pub subs: Vec<Heading>,
}

type Texts = BTreeMap<String, String>;

pub fn plain_text(fragment: &str) -> String {
    let without = TAG
        .replace_all(&SOON.replace_all(fragment, ""), "")
        .into_owned();
    py_strip(&SPACES.replace_all(&without, " ")).to_string()
}

fn sentence(fragment: &str, limit: usize) -> String {
    let text = plain_text(fragment);
    let first = FIRST_SENTENCE
        .captures(&text)
        .map_or(text.clone(), |caps| caps[1].to_string());
    if first.chars().count() <= limit {
        return first;
    }
    let head: String = first.chars().take(limit).collect();
    let cut = head
        .rsplit_once(' ')
        .map_or(head.as_str(), |(before, _)| before);
    format!("{}...", cut.trim_end_matches([',', ';', ':']))
}

fn summary_of(fragment: &str) -> String {
    match PARAGRAPH.captures(fragment) {
        Ok(Some(caps)) => sentence(caps.get(2).map_or("", |m| m.as_str()), 180),
        _ => String::new(),
    }
}

pub fn headings(text: &str, place: &str) -> Result<Vec<Heading>, String> {
    let mut found = Vec::new();
    for section in SECTION.captures_iter(text) {
        let ident = &section[1];
        let body = section.get(2).map_or("", |m| m.as_str());
        let Some(h2) = H2.captures(body) else {
            continue;
        };
        let whole = h2.get(0).expect("a whole match");
        let rest = &body[whole.end()..];
        let marks: Vec<regex::Captures> = H3.captures_iter(rest).collect();
        let lead = marks
            .first()
            .map_or(rest, |mark| &rest[..mark.get(0).expect("whole").start()]);
        let mut subs = Vec::new();
        for (index, mark) in marks.iter().enumerate() {
            let Some(sub_id) = ID.captures(&mark[1]) else {
                return Err(format!(
                    "{place}: the heading \"{}\" has no id. Give it a stable id.",
                    plain_text(&mark[2])
                ));
            };
            let end = marks
                .get(index + 1)
                .map_or(rest.len(), |next| next.get(0).expect("whole").start());
            let after = mark.get(0).expect("whole").end();
            subs.push(Heading {
                ident: sub_id[1].to_string(),
                title: plain_text(&mark[2]),
                summary: summary_of(&rest[after..end]),
                subs: Vec::new(),
            });
        }
        found.push(Heading {
            ident: ident.to_string(),
            title: plain_text(&h2[1]),
            summary: summary_of(&format!("{}{lead}", &body[..whole.start()])),
            subs,
        });
    }
    Ok(found)
}

fn page_ids(text: &str) -> BTreeSet<String> {
    ID.captures_iter(text)
        .map(|caps| caps[1].to_string())
        .collect()
}

fn nav_pages() -> Vec<Page> {
    let mut pages = PAGES.to_vec();
    pages.sort_by_key(|page| GROUPS.iter().position(|group| *group == page.group));
    pages
}

pub fn esc(text: &str) -> String {
    html_escape(&unescape(text), false)
}

fn current(yes: bool) -> &'static str {
    if yes {
        " aria-current=\"page\""
    } else {
        ""
    }
}

pub fn rail(route: &str) -> String {
    let mut out = vec![
        "<nav class=\"docs-nav\" aria-label=\"Documentation\">".to_string(),
        "        <details class=\"docs-fold\">".to_string(),
        "        <summary>All pages</summary>".to_string(),
    ];
    out.push(format!(
        "        <a class=\"docs-search\" href=\"{}\"{}>Search the documentation</a>",
        SEARCH.route,
        current(route == SEARCH.route)
    ));
    for group in GROUPS {
        let members: Vec<Page> = nav_pages()
            .into_iter()
            .filter(|page| page.group == group)
            .collect();
        if members.is_empty() {
            continue;
        }
        out.push(format!("        <p class=\"docs-group\">{group}</p>"));
        out.push("        <ol>".to_string());
        for page in members {
            out.push(format!(
                "          <li><a href=\"{}\"{}>{}</a></li>",
                page.route,
                current(page.route == route),
                esc(page.title)
            ));
        }
        out.push("        </ol>".to_string());
    }
    out.push("        </details>".to_string());
    out.push("      </nav>".to_string());
    out.join("\n")
}

pub fn toc(entries: &[Heading]) -> String {
    let mut out = vec![
        "<nav class=\"docs-toc\" aria-label=\"On this page\">".to_string(),
        "        <details class=\"docs-fold\">".to_string(),
        "        <summary>On this page</summary>".to_string(),
        "        <ol>".to_string(),
    ];
    for entry in entries {
        if entry.subs.is_empty() {
            out.push(format!(
                "          <li><a href=\"#{}\">{}</a></li>",
                entry.ident,
                esc(&entry.title)
            ));
            continue;
        }
        out.push(format!(
            "          <li><a href=\"#{}\">{}</a>",
            entry.ident,
            esc(&entry.title)
        ));
        out.push("            <ol>".to_string());
        for sub in &entry.subs {
            out.push(format!(
                "              <li><a href=\"#{}\">{}</a></li>",
                sub.ident,
                esc(&sub.title)
            ));
        }
        out.push("            </ol>".to_string());
        out.push("          </li>".to_string());
    }
    out.push("        </ol>".to_string());
    out.push("        </details>".to_string());
    out.push("      </nav>".to_string());
    out.join("\n")
}

pub fn pager(route: &str) -> Result<String, String> {
    let order = nav_pages();
    let index = order
        .iter()
        .position(|page| page.route == route)
        .ok_or_else(|| {
            format!(
                "{route} is not in the docs table. Add it to PAGES, then run the generator again."
            )
        })?;
    let mut out = vec!["<nav class=\"docs-pager\" aria-label=\"Previous and next\">".to_string()];
    if index > 0 {
        let before = order[index - 1];
        out.push(format!(
            "        <a class=\"docs-prev\" href=\"{}\" rel=\"prev\"><span class=\"docs-step\">Previous</span>{}</a>",
            before.route,
            esc(before.title)
        ));
    }
    if let Some(after) = order.get(index + 1) {
        out.push(format!(
            "        <a class=\"docs-next\" href=\"{}\" rel=\"next\"><span class=\"docs-step\">Next</span>{}</a>",
            after.route,
            esc(after.title)
        ));
    }
    out.push("      </nav>".to_string());
    Ok(out.join("\n"))
}

fn moved(entries: &[(String, String, String)]) -> String {
    if entries.is_empty() {
        return "<section class=\"docs-moved\" hidden></section>".to_string();
    }
    let mut out = vec![
        "<section class=\"docs-moved\" aria-labelledby=\"moved\">".to_string(),
        "      <h2 id=\"moved\">Sections that moved</h2>".to_string(),
        "      <p>These sections are now on their own pages.</p>".to_string(),
        "      <ul>".to_string(),
    ];
    for (ident, href, title) in entries {
        out.push(format!(
            "        <li id=\"{ident}\"><a href=\"{href}\">{}</a></li>",
            esc(title)
        ));
    }
    out.push("      </ul>".to_string());
    out.push("    </section>".to_string());
    out.join("\n")
}

fn replace_one(
    pattern: &Regex,
    text: &str,
    replacement: &str,
    place: &str,
    name: &str,
) -> Result<String, String> {
    if !pattern.is_match(text) {
        return Err(format!(
            "{place} has no {name}. Copy the docs layout from site/docs.html."
        ));
    }
    Ok(pattern
        .replace(text, regex::NoExpand(replacement))
        .into_owned())
}

fn text_of<'a>(texts: &'a Texts, path: &str) -> Result<&'a str, String> {
    texts.get(path).map(String::as_str).ok_or_else(|| {
        format!("{path} is in the docs table and was not read. Restore it, then run the generator again.")
    })
}

fn legacy_map(texts: &Texts, legacy: &[&str]) -> Result<Vec<(String, String, String)>, String> {
    let overview = MOVED
        .replace_all(text_of(texts, "site/docs.html")?, "")
        .into_owned();
    let stay = page_ids(&overview);
    let mut titles: HashMap<String, String> = HashMap::new();
    let mut homes: HashMap<String, &str> = HashMap::new();
    for page in PAGES.iter().filter(|page| page.route != "/docs") {
        let text = text_of(texts, page.path)?;
        for entry in headings(text, page.path)? {
            titles.insert(entry.ident.clone(), entry.title.clone());
            for sub in entry.subs {
                titles.insert(sub.ident, sub.title);
            }
        }
        for ident in page_ids(text) {
            homes.entry(ident).or_insert(page.route);
        }
    }
    let mut entries = Vec::new();
    for ident in legacy {
        if stay.contains(*ident) {
            continue;
        }
        let Some(home) = homes.get(*ident) else {
            return Err(format!("/docs#{ident} was a public link and no docs page has that id now. Keep the id on the page that holds the section."));
        };
        entries.push((
            ident.to_string(),
            format!("{home}#{ident}"),
            titles
                .get(*ident)
                .cloned()
                .unwrap_or_else(|| ident.to_string()),
        ));
    }
    Ok(entries)
}

fn legacy_ids() -> Vec<&'static str> {
    LEGACY_IDS.split_whitespace().collect()
}

fn render_page(page: &Page, text: &str, texts: &Texts) -> Result<String, String> {
    let entries = headings(text, page.path)?;
    let text = replace_one(&NAV, text, &rail(page.route), page.path, "docs-nav")?;
    let text = replace_one(&TOC, &text, &toc(&entries), page.path, "docs-toc")?;
    let mut text = replace_one(&PAGER, &text, &pager(page.route)?, page.path, "docs-pager")?;
    if page.route == "/docs" {
        let map = moved(&legacy_map(texts, &legacy_ids())?);
        text = replace_one(&MOVED, &text, &map, page.path, "docs-moved section")?;
    }
    Ok(text)
}

fn theme_lines(overview: &str) -> Result<String, String> {
    let lines: Vec<&str> = THEME.find_iter(overview).map(|m| m.as_str()).collect();
    if lines.len() != 2 {
        return Err(
            "site/docs.html must carry two theme-color lines, one for each appearance.".to_string(),
        );
    }
    Ok(lines.join("\n"))
}

const SEARCH_HEAD: &str = r##"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Whelk: Private AI &amp; Agents. Search the documentation</title>
<meta name="description" content="Every section of the Whelk documentation on one page, with a one-line summary and a link to each.">
<meta property="og:title" content="Whelk: Private AI &amp; Agents. Search the documentation">
<meta property="og:description" content="Every section of the Whelk documentation on one page, with a one-line summary and a link to each.">
<meta property="og:url" content="https://getwhelk.com/docs/search">
<meta property="og:image" content="https://getwhelk.com/og.png">
<meta property="og:image:width" content="1200">
<meta property="og:image:height" content="630">
<link rel="canonical" href="https://getwhelk.com/docs/search">
<meta name="twitter:card" content="summary">
{theme}
<link rel="icon" href="/favicon-64.png" sizes="64x64" type="image/png">
<link rel="apple-touch-icon" href="/apple-touch-icon.png">
<link rel="stylesheet" href="/whelk.css">
</head>
<body>
<a class="skip" href="#main">Skip to content</a>
<div class="sheet">

  {masthead}

  <main id="main">
    <div class="docs-layout">
      {rail}
      <header class="docs-head">
        <p class="plate-no">Documentation</p>
        <h1>Search the documentation</h1>
        <p class="lede">
          Use the find command of your browser on this page: <kbd>Command-F</kbd>
          on a Mac, <kbd>Control-F</kbd> on other computers. Every section of
          the documentation is here, with its first sentence and a link.
        </p>
      </header>
      {toc}
      <article class="docs-body">
{groups}
      </article>
    </div>
  </main>

  {colophon}

</div>
</body>
</html>
"##;

fn slug(text: &str) -> String {
    NOT_SLUG
        .replace_all(&text.to_lowercase(), "-")
        .trim_matches('-')
        .to_string()
}

fn index_entry(href: &str, entry: &Heading, place: &str, sub: bool) -> Vec<String> {
    let kind = if sub {
        "docs-entry docs-sub"
    } else {
        "docs-entry"
    };
    let mut out = vec![
        format!("          <div class=\"{kind}\">"),
        format!(
            "            <dt><a href=\"{href}\">{}</a> <span class=\"docs-where\">{}</span></dt>",
            esc(&entry.title),
            esc(place)
        ),
    ];
    if !entry.summary.is_empty() {
        out.push(format!("            <dd>{}</dd>", esc(&entry.summary)));
    }
    out.push("          </div>".to_string());
    out
}

fn search_page(texts: &Texts) -> Result<String, String> {
    let mut sections = Vec::new();
    let mut groups = Vec::new();
    for group in GROUPS {
        let members: Vec<Page> = nav_pages()
            .into_iter()
            .filter(|page| page.group == group)
            .collect();
        if members.is_empty() {
            continue;
        }
        let ident = slug(group);
        groups.push(Heading {
            ident: ident.clone(),
            title: group.to_string(),
            summary: String::new(),
            subs: Vec::new(),
        });
        let mut out = vec![
            format!("        <section id=\"{ident}\">"),
            format!("          <h2>{}</h2>", esc(group)),
            "          <dl class=\"docs-index\">".to_string(),
        ];
        for page in members {
            for entry in headings(text_of(texts, page.path)?, page.path)? {
                out.extend(index_entry(
                    &format!("{}#{}", page.route, entry.ident),
                    &entry,
                    page.title,
                    false,
                ));
                for sub in &entry.subs {
                    out.extend(index_entry(
                        &format!("{}#{}", page.route, sub.ident),
                        sub,
                        page.title,
                        true,
                    ));
                }
            }
        }
        out.push("          </dl>".to_string());
        out.push("        </section>".to_string());
        sections.push(out.join("\n"));
    }
    Ok(fill(
        SEARCH_HEAD,
        &[
            ("theme", &theme_lines(text_of(texts, "site/docs.html")?)?),
            ("masthead", &site_chrome::masthead(SEARCH.route)),
            ("colophon", &site_chrome::colophon(SEARCH.route)),
            ("rail", &rail(SEARCH.route)),
            ("toc", &toc(&groups)),
            ("groups", &sections.join("\n")),
        ],
    ))
}

fn target_ids(texts: &Texts) -> HashMap<&'static str, BTreeSet<String>> {
    let mut routes: HashMap<&'static str, BTreeSet<String>> = PAGES
        .iter()
        .map(|page| {
            (
                page.route,
                texts
                    .get(page.path)
                    .map(|text| page_ids(text))
                    .unwrap_or_default(),
            )
        })
        .collect();
    routes.insert(
        SEARCH.route,
        texts
            .get(SEARCH.path)
            .map(|text| page_ids(text))
            .unwrap_or_default(),
    );
    routes
}

fn broken_links(
    name: &str,
    text: &str,
    routes: &HashMap<&'static str, BTreeSet<String>>,
    own: &BTreeSet<String>,
) -> Vec<String> {
    let mut found = Vec::new();
    for caps in HREF.captures_iter(text) {
        let href = &caps[1];
        if href.starts_with('#') && href.chars().count() > 1 {
            if !own.contains(&href[1..]) {
                found.push(format!("{name}: {href} names no id on this page"));
            }
            continue;
        }
        if let Some(link) = ROUTE_LINK.captures(href) {
            if let Some(ids) = routes.get(&link[1]) {
                if !ids.contains(&link[2]) {
                    found.push(format!("{name}: {href} names no id on {}", &link[1]));
                }
            }
        }
    }
    found
}

fn read_all(tree: &Tree) -> Result<Texts, String> {
    let mut texts = Texts::new();
    for page in PAGES {
        if !tree.exists(page.path) {
            return Err(format!(
                "{} is in the docs table and does not exist.",
                page.path
            ));
        }
        texts.insert(page.path.to_string(), read_text(&tree.path(page.path))?);
    }
    if tree.exists(SEARCH.path) {
        texts.insert(SEARCH.path.to_string(), read_text(&tree.path(SEARCH.path))?);
    }
    Ok(texts)
}

fn build(texts: &Texts) -> Result<Texts, String> {
    let mut out = texts.clone();
    for page in PAGES.iter().filter(|page| page.owner.is_empty()) {
        let rendered = render_page(page, text_of(texts, page.path)?, &out)?;
        out.insert(page.path.to_string(), rendered);
    }
    let search = search_page(&out)?;
    out.insert(SEARCH.path.to_string(), search);
    Ok(out)
}

fn link_findings(tree: &Tree, out: &Texts) -> Result<Vec<String>, String> {
    let routes = target_ids(out);
    let mut findings = Vec::new();
    for path in files_under(&tree.path("site"), &|name| name.ends_with(".html")) {
        let name = relative(&tree.root, &path);
        let text = match out.get(&name) {
            Some(text) => text.clone(),
            None => read_text(&path)?,
        };
        findings.extend(broken_links(&name, &text, &routes, &page_ids(&text)));
    }
    Ok(findings)
}

pub fn run(tree: &Tree, raw: &[String]) -> Outcome {
    if let Err(problem) = args::plain_run(GATE, raw) {
        return Outcome::usage(problem);
    }
    let parsed = match args::parse(GATE, raw, &[], &["--check"]) {
        Ok(parsed) => parsed,
        Err(problem) => return Outcome::usage(problem),
    };
    let built = read_all(tree).and_then(|texts| build(&texts).map(|out| (texts, out)));
    let (texts, out) = match built {
        Ok(pair) => pair,
        Err(why) => return Outcome::fail(vec![format!("::error::{why}")]),
    };
    let findings = match link_findings(tree, &out) {
        Ok(findings) => findings,
        Err(problem) => return Outcome::refuse(vec![problem]),
    };
    let mut lines: Vec<String> = findings
        .iter()
        .map(|finding| format!("::error::{finding}. Fix the link, or keep the id it names."))
        .collect();
    let stale: Vec<&String> = out
        .iter()
        .filter(|(path, text)| texts.get(*path) != Some(*text))
        .map(|(path, _)| path)
        .collect();
    if parsed.flag("--check") {
        if !stale.is_empty() {
            lines.push(format!(
                "::error::the docs navigation, contents or search page is out of date in {}. Run: xtask {GATE}",
                stale.iter().map(|path| path.as_str()).collect::<Vec<_>>().join(", ")
            ));
            return Outcome::fail(lines);
        }
        if !findings.is_empty() {
            return Outcome::fail(lines);
        }
        lines.push(format!(
            "the docs navigation and the search page are current ({} pages)",
            PAGES.len()
        ));
        return Outcome::pass(lines);
    }
    for path in &stale {
        let target = tree.path(path);
        let written = target
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(&target, &out[*path]));
        if let Err(error) = written {
            return Outcome::refuse(vec![format!(
                "{path} cannot be written: {error}. Check its permissions, then run it again."
            )]);
        }
    }
    lines.push(if stale.is_empty() {
        "the docs were current".to_string()
    } else {
        format!("wrote {} page(s)", stale.len())
    });
    if findings.is_empty() {
        Outcome::pass(lines)
    } else {
        Outcome::fail(lines)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"<main><div class="docs-layout">
<nav class="docs-nav">old</nav>
<header class="docs-head"><h1>T</h1></header>
<nav class="docs-toc">old</nav>
<article class="docs-body">
<section id="alpha"><p class="plate-no">A</p><h2>Alpha <span class="soon">in beta</span></h2>
<p>Run <code>whelk</code> first. Then read more.</p>
<h3 id="alpha-one">One</h3><pre>x</pre><dl><dd>The first entry. Here.</dd></dl>
</section>
<section id="beta"><h2>Beta</h2><p class="lede">Lede text.</p><p>Body.</p></section>
<nav class="docs-pager">old</nav>
<section class="docs-moved" hidden></section>
</article></div></main>"#;

    fn empty_texts() -> Texts {
        PAGES
            .iter()
            .map(|page| (page.path.to_string(), String::new()))
            .collect()
    }

    #[test]
    fn headings_and_summaries_are_read() {
        let found = headings(SAMPLE, "sample").expect("reads");
        assert_eq!(
            found.iter().map(|h| h.ident.as_str()).collect::<Vec<_>>(),
            vec!["alpha", "beta"],
            "every section with a heading is read, in order"
        );
        assert_eq!(
            found[0].title, "Alpha",
            "a status badge is not part of a heading's title"
        );
        assert_eq!(
            found[0].summary, "Run whelk first.",
            "the summary is the first sentence, with no markup"
        );
        assert_eq!(
            found[0].subs[0].summary, "The first entry.",
            "a subsection summary reads a list entry when it has no paragraph, and never a code block"
        );
        assert_eq!(
            found[1].summary, "Lede text.",
            "a lede is the summary of its section"
        );
        let why = headings(
            "<section id=\"x\"><h2>X</h2><h3>No id</h3></section>",
            "sample",
        )
        .expect_err("a subsection with no id is refused");
        assert!(
            why.contains("has no id"),
            "a subsection with no id is refused, by name"
        );
        assert!(
            sentence(&"word ".repeat(60), 180).ends_with("..."),
            "a long first sentence is cut at a word"
        );
    }

    #[test]
    fn the_rail_and_the_pager_follow_the_table() {
        let nav = rail("/docs/install");
        assert!(
            nav.contains("<a href=\"/docs/install\" aria-current=\"page\">"),
            "the rail marks the current page"
        );
        assert_eq!(
            nav.matches("aria-current").count(),
            1,
            "and marks no other page"
        );
        assert!(
            nav.find(">Overview<") < nav.find(">Install the app<"),
            "the rail follows the group order"
        );
        let order = nav_pages();
        let (first, last) = (order[0], order[order.len() - 1]);
        assert!(
            !pager(first.route).unwrap().contains("rel=\"prev\""),
            "the first page has no previous link"
        );
        assert!(
            !pager(last.route).unwrap().contains("rel=\"next\""),
            "the last page has no next link"
        );
        assert!(
            pager(first.route)
                .unwrap()
                .contains(&format!("href=\"{}\" rel=\"next\"", order[1].route)),
            "next is the following page in the rail"
        );
        let found = headings(SAMPLE, "sample").expect("reads");
        assert!(
            toc(&found).contains("<a href=\"#alpha-one\">One</a>"),
            "on this page lists the subsections"
        );
    }

    #[test]
    fn moved_sections_keep_their_old_ids() {
        assert_eq!(
            moved(&[]),
            "<section class=\"docs-moved\" hidden></section>",
            "with nothing moved, the map is empty and hidden"
        );
        assert!(
            moved(&[("server".into(), "/docs/server#server".into(), "Run".into())])
                .contains("<li id=\"server\"><a href=\"/docs/server#server\">"),
            "a moved section keeps its old id on /docs"
        );
        let mut texts = empty_texts();
        texts.insert("site/docs.html".into(), "<p id=\"alpha\"></p>".into());
        texts.insert("site/docs/install.html".into(), SAMPLE.into());
        assert!(
            legacy_map(&texts, &["alpha"]).unwrap().is_empty(),
            "a legacy id still on /docs needs no map entry"
        );
        assert_eq!(
            legacy_map(&texts, &["beta"]).unwrap(),
            vec![(
                "beta".to_string(),
                "/docs/install#beta".to_string(),
                "Beta".to_string()
            )],
            "a moved id maps to its new page, with its heading"
        );
        let why =
            legacy_map(&texts, &["gone"]).expect_err("a legacy id that no page holds is refused");
        assert!(
            why.contains("/docs#gone"),
            "a legacy id that no page holds is refused, by name"
        );
    }

    #[test]
    fn a_render_replaces_every_region_once() {
        let sample = Page {
            path: "site/x.html",
            route: "/docs/install",
            title: "Install the app",
            group: "Install and connect",
            owner: "",
        };
        let rendered = render_page(&sample, SAMPLE, &Texts::new()).expect("renders");
        assert!(
            !rendered.contains(">old<"),
            "every generated region is replaced"
        );
        assert_eq!(
            render_page(&sample, &rendered, &Texts::new()).unwrap(),
            rendered,
            "a second render changes nothing"
        );
        let bare = Page {
            path: "site/x.html",
            route: "/docs/install",
            title: "I",
            group: "Start",
            owner: "",
        };
        let why = render_page(&bare, "<main></main>", &Texts::new())
            .expect_err("a page with no layout is refused");
        assert!(
            why.contains("docs-nav"),
            "a page with no layout is refused, and the region is named"
        );
    }

    #[test]
    fn the_search_page_links_every_section() {
        let mut texts = empty_texts();
        texts.insert(
            "site/docs.html".into(),
            format!("<meta name=\"theme-color\" content=\"a\"><meta name=\"theme-color\" content=\"b\">{SAMPLE}"),
        );
        let index = search_page(&texts).expect("renders");
        assert!(
            index.contains("<a href=\"/docs#alpha\">Alpha</a>")
                && index.contains("<dd>Run whelk first.</dd>"),
            "the search page links each section with its first sentence"
        );
        assert!(
            index.contains("<div class=\"docs-entry docs-sub\">")
                && index.contains("href=\"/docs#alpha-one\""),
            "and each subsection, marked as one"
        );
        assert!(
            index.contains("href=\"/docs/search\" aria-current=\"page\""),
            "and its own rail marks the search link"
        );
    }

    #[test]
    fn broken_links_are_findings() {
        let routes: HashMap<&'static str, BTreeSet<String>> = HashMap::from([
            ("/docs", BTreeSet::from(["alpha".to_string()])),
            ("/docs/install", BTreeSet::from(["x".to_string()])),
        ]);
        assert!(
            broken_links(
                "p",
                "<a href=\"/docs#alpha\"></a><a href=\"#here\"></a>",
                &routes,
                &BTreeSet::from(["here".to_string()])
            )
            .is_empty(),
            "a link to an id that exists is quiet"
        );
        assert_eq!(
            broken_links(
                "p",
                "<a href=\"/docs#gone\"></a><a href=\"#nope\"></a>",
                &routes,
                &BTreeSet::new()
            )
            .len(),
            2,
            "a link to a missing id is a finding, on this page and on another"
        );
        assert!(
            broken_links(
                "p",
                "<a href=\"/features#stack\"></a>",
                &routes,
                &BTreeSet::new()
            )
            .is_empty(),
            "a page outside the docs is not read"
        );
    }
}
