use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;

use super::args;
use super::text::{plain, read_text, relative};
use super::Outcome;
use crate::tree::Tree;

const GATE: &str = "build-site-chrome";

static MASTHEAD: LazyLock<Regex> =
    LazyLock::new(|| plain(r#"(?s)<header[^>]*class="[^"]*masthead[^"]*".*?</header>"#));
static COLOPHON: LazyLock<Regex> =
    LazyLock::new(|| plain(r#"(?s)<footer[^>]*class="[^"]*colophon[^"]*".*?</footer>"#));

const NAV: [(&str, &str); 3] = [
    ("/features", "Platform"),
    ("/pricing", "Pricing"),
    ("/docs", "Documentation"),
];

const COLOPHON_GROUPS: [&[(&str, &str)]; 2] = [
    &[
        ("/", "Home"),
        ("/features", "Platform"),
        ("/docs", "Documentation"),
        ("/support", "Support"),
        ("/protocol", "Protocol"),
    ],
    &[
        ("/pricing", "Pricing"),
        ("/industries", "Industries"),
        ("/enterprise", "Enterprise"),
        ("/hardware", "Hardware"),
        ("/developers", "Developers"),
        ("/sandbox", "Sandbox"),
        ("/privacy", "Privacy"),
        ("/changelog", "Changelog"),
    ],
];

const CONTACT: &str = "    <a href=\"mailto:hello@getwhelk.com\">hello@getwhelk.com</a>
    &middot; <a href=\"https://discord.gg/kqPnzFhVf5\" rel=\"noreferrer\">Community</a>
    &middot; <a href=\"https://github.com/getwhelk/whelk\" rel=\"noreferrer\">GitHub</a>
";

const BRAND: &str = "    <a class=\"brand\" href=\"/\">
      <img src=\"/apple-touch-icon.png\" alt=\"\" width=\"30\" height=\"30\" draggable=\"false\">
      <span>Whelk</span>
    </a>
";

const PROSE_TOP: &str = "    <span class=\"badge\"><img src=\"/favicon-64.png\" alt=\"\" width=\"16\" height=\"16\" draggable=\"false\">Private by Whelk</span>
    <br><br>
    Whelk is a platform, not a cloud. Your models run on hardware you
    own. Your models. Your agents. Your network.
    <br>
    The record stays on your hardware. Nothing is sent to Whelk.
    <br><br>
";

const PROSE_BOTTOM: &str = "    <br><br>
    This site is static HTML and one stylesheet. No JavaScript, no cookies, no
    analytics, and no requests to anyone else's servers. The site keeps the
    promises Whelk makes. &copy; 2026 Grazier Ventures LLC. Founded by
    <a href=\"https://itsmeduncan.com/about-duncan-grazier/\">Duncan Grazier</a>.
";

fn stem(page: &Path) -> String {
    page.file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default()
}

pub fn route_of(page: &Path) -> String {
    if page.file_name().is_some_and(|name| name == "index.html") {
        return "/".to_string();
    }
    if page
        .parent()
        .and_then(Path::file_name)
        .is_some_and(|name| name == "docs")
    {
        return format!("/docs/{}", stem(page));
    }
    format!("/{}", stem(page))
}

fn link(href: &str, label: &str, route: &str, indent: &str) -> String {
    let current = if href == route {
        " aria-current=\"page\""
    } else {
        ""
    };
    format!("{indent}<a href=\"{href}\"{current}>{label}</a>\n")
}

pub fn masthead(route: &str) -> String {
    let mut out = String::from("<header class=\"masthead\">\n");
    out.push_str(BRAND);
    out.push_str("    <nav class=\"nav\" aria-label=\"Sections\">\n");
    for (href, label) in NAV {
        out.push_str(&link(href, label, route, "      "));
    }
    out.push_str("    </nav>\n  </header>");
    out
}

pub fn colophon(route: &str) -> String {
    let mut out = String::from("<footer class=\"colophon\">\n");
    out.push_str(PROSE_TOP);
    for group in COLOPHON_GROUPS {
        let shown: Vec<&(&str, &str)> = group.iter().filter(|(href, _)| *href != route).collect();
        if shown.is_empty() {
            continue;
        }
        out.push_str("    <span class=\"links\">\n");
        for (index, (href, label)) in shown.into_iter().enumerate() {
            let lead = if index == 0 { "    " } else { "    &middot; " };
            out.push_str(&format!("{lead}<a href=\"{href}\">{label}</a>\n"));
        }
        out.push_str("    </span>\n");
    }
    out.push_str("    <span class=\"links\">\n");
    out.push_str(CONTACT);
    out.push_str("    </span>\n");
    out.push_str(PROSE_BOTTOM);
    out.push_str("  </footer>");
    out
}

fn rendered(page: &Path, text: &str) -> Result<String, String> {
    let route = route_of(page);
    let missing: Vec<&str> = [("masthead", &*MASTHEAD), ("colophon", &*COLOPHON)]
        .into_iter()
        .filter(|(_, pattern)| !pattern.is_match(text))
        .map(|(name, _)| name)
        .collect();
    if !missing.is_empty() {
        let name = page
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        return Err(format!("{name} carries no {}", missing.join(" and no ")));
    }
    let text = MASTHEAD.replace(text, regex::NoExpand(&masthead(&route)));
    Ok(COLOPHON
        .replace(&text, regex::NoExpand(&colophon(&route)))
        .into_owned())
}

fn html_in(dir: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|entries| {
            entries
                .flatten()
                .map(|entry| entry.path())
                .filter(|path| path.extension().is_some_and(|ext| ext == "html"))
                .collect()
        })
        .unwrap_or_default();
    found.sort();
    found
}

fn pages(tree: &Tree) -> Vec<PathBuf> {
    let mut all = html_in(&tree.path("site"));
    all.extend(html_in(&tree.path("site/docs")));
    all.extend(html_in(&tree.path("release-notes")));
    all
}

pub fn run(tree: &Tree, raw: &[String]) -> Outcome {
    if let Err(problem) = args::plain_run(GATE, raw) {
        return Outcome::usage(problem);
    }
    let parsed = match args::parse(GATE, raw, &[], &["--check"]) {
        Ok(parsed) => parsed,
        Err(problem) => return Outcome::usage(problem),
    };
    let check = parsed.flag("--check");
    let all = pages(tree);
    let mut changed = Vec::new();
    for page in &all {
        let text = match read_text(page) {
            Ok(text) => text,
            Err(problem) => return Outcome::refuse(vec![problem]),
        };
        let out = match rendered(page, &text) {
            Ok(out) => out,
            Err(why) => {
                return Outcome::fail(vec![format!(
                    "::error::{why}, so this script cannot give it one and nothing else checks it. `xtask lint-colophon` keeps only pages that already have a colophon, so a page with none is invisible to both."
                )])
            }
        };
        if out == text {
            continue;
        }
        changed.push(
            page.file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default(),
        );
        if !check {
            if let Err(error) = std::fs::write(page, &out) {
                return Outcome::refuse(vec![format!(
                    "{} cannot be written: {error}. Check its permissions, then run it again.",
                    relative(&tree.root, page)
                )]);
            }
        }
    }
    if check {
        if !changed.is_empty() {
            return Outcome::fail(vec![format!(
                "::error::the chrome on {} is not what one source renders. Run: xtask {GATE}",
                changed.join(", ")
            )]);
        }
        return Outcome::pass(vec![format!(
            "the masthead and the colophon on {} pages come from one source",
            all.len()
        )]);
    }
    Outcome::pass(vec![if changed.is_empty() {
        "the chrome was current".to_string()
    } else {
        format!("wrote the chrome on {} page(s)", changed.len())
    }])
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "<html><body>\n  <header class=\"masthead\">old</header>\n  <p>body</p>\n  <footer class=\"colophon\">old</footer>\n</body></html>";

    #[test]
    fn the_masthead_marks_only_the_current_page() {
        let home = masthead("/");
        let pricing = masthead("/pricing");
        assert!(
            !home.contains("aria-current"),
            "the home page marks no nav item, because none is home"
        );
        assert!(
            pricing.contains("<a href=\"/pricing\" aria-current=\"page\">Pricing</a>"),
            "a page in the nav is marked as the current one"
        );
        assert_eq!(
            pricing.replace(" aria-current=\"page\"", ""),
            home,
            "and marking is the only difference between two mastheads"
        );
        assert!(
            !home.contains("nav-group")
                && !home.contains("/enterprise")
                && !home.contains("/industries"),
            "the nav sells nothing: no industry group and no enterprise link (WHK-1252)"
        );
        assert!(
            colophon("/").contains("<a href=\"/industries\">Industries</a>")
                && colophon("/").contains("<a href=\"/enterprise\">Enterprise</a>"),
            "and the colophon still reaches the industries and enterprise pages"
        );
        assert!(
            !masthead("/privacy").contains("aria-current"),
            "a page not in the nav marks nothing"
        );
        assert_eq!(
            route_of(Path::new("site/docs/install.html")),
            "/docs/install",
            "a page under site/docs/ is served under /docs/"
        );
    }

    #[test]
    fn the_colophon_never_links_the_page_you_are_on() {
        let home_footer = colophon("/");
        assert!(
            !home_footer.contains("<a href=\"/\">Home</a>"),
            "the colophon never links the page you are on"
        );
        assert_eq!(
            home_footer.matches("<span class=\"links\">").count(),
            3,
            "and the three groups survive dropping one link"
        );
        assert!(
            home_footer.contains("    <a href=\"/features\">Platform</a>\n"),
            "the first link of a group carries no separator"
        );
        assert!(
            home_footer.contains("    &middot; <a href=\"/docs\">Documentation</a>\n"),
            "and every later one does"
        );
        let pricing_footer = colophon("/pricing");
        assert!(
            !pricing_footer.contains("<a href=\"/pricing\">Pricing</a>")
                && pricing_footer.contains("    <a href=\"/industries\">Industries</a>\n"),
            "dropping a link promotes the next one to first"
        );
    }

    #[test]
    fn a_hand_edit_is_put_back() {
        let page = Path::new("site/pricing.html");
        let canonical = rendered(page, SAMPLE).expect("the sample has chrome");
        let relabeled = canonical.replacen(
            "<a href=\"/support\">Support</a>",
            "<a href=\"/support\">Help</a>",
            1,
        );
        assert_ne!(relabeled, canonical, "the fixture actually plants a fault");
        assert_eq!(
            rendered(page, &relabeled).expect("chrome"),
            canonical,
            "a footer link relabeled by hand is put back"
        );
        let renamed = canonical.replacen(
            "<a href=\"/docs\">Documentation</a>\n    </nav>",
            "<a href=\"/docs\">Docs</a>\n    </nav>",
            1,
        );
        assert_ne!(renamed, canonical, "the nav fixture plants one too");
        assert_eq!(
            rendered(page, &renamed).expect("chrome"),
            canonical,
            "and so is a nav label, so neither substitution can be deleted quietly"
        );
    }

    #[test]
    fn a_page_without_chrome_is_a_finding() {
        let page = Path::new("site/pricing.html");
        let why = rendered(page, "<html><body>no chrome here</body></html>")
            .expect_err("a page carrying no chrome is a finding");
        assert!(
            why.contains("no masthead and no colophon"),
            "and it names both halves rather than only the first"
        );
        let why = rendered(
            page,
            &SAMPLE.replacen("<footer class=\"colophon\">", "<footer>", 1),
        )
        .expect_err("a page whose colophon lost its class is a finding");
        assert!(
            why.contains("no colophon"),
            "and it names which half is missing"
        );
        assert!(
            MASTHEAD.is_match("<header class=\"masthead sticky\">x</header>"),
            "a class list is read the way lint-colophon.py reads it, not more strictly"
        );
    }

    #[test]
    fn the_site_still_has_its_pages() {
        let tree = Tree::at(crate::tree::repo_root());
        let all = pages(&tree);
        assert!(
            all.len() >= 20,
            "the site still has its pages ({})",
            all.len()
        );
        assert!(
            all.iter().any(|page| page
                .parent()
                .and_then(Path::file_name)
                .is_some_and(|name| name == "release-notes")),
            "and the changelog source is rendered too, because the public page's chrome is copied from it"
        );
    }
}
