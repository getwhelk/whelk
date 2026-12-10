use std::collections::HashSet;
use std::sync::LazyLock;

use regex::Regex;

use super::text::{fancy, first_chars, joined_words, plain, read_text_lossy, Fancy};
use super::tracked_sources::excluded;
use super::Outcome;
use crate::tree::Tree;

const GAP: &str = r"[\s\\]+";

struct Rule {
    id: &'static str,
    pattern: &'static str,
    ignore_case: bool,
    fact: &'static str,
    fix: &'static str,
    unless: Option<&'static str>,
}

struct CompiledRule {
    rule: &'static Rule,
    pattern: Fancy,
    unless: Option<Regex>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
struct Allow {
    path: &'static str,
    rule: &'static str,
    needle: &'static str,
    #[cfg_attr(not(test), allow(dead_code))]
    reason: &'static str,
}

const RULES: [Rule; 17] = [
    Rule {
        id: "source-not-public",
        pattern: concat!(
            r"\bopens? at launch\b|\bsource (?:code )?(?:opens|will open|will be public)\b",
            r"|\b(?:source|repository) (?:is|stays|remains) (?:still )?(?:private|not (?:yet )?public)\b",
            r"|\bsource is not public\b|\bnot public yet\b|\bopen-core release\b",
            r"|\bprivate until (?:launch|the flip|the public flip|WHK-1200)\b",
        ),
        ignore_case: true,
        fact: "F2: the source is public at https://github.com/getwhelk/whelk (ADR-0193).",
        fix: "Say that the source is public, and link https://github.com/getwhelk/whelk.",
        unless: None,
    },
    Rule {
        id: "other-getwhelk-repository",
        pattern: r"github\.com/getwhelk/(?!whelk(?:\.git)?(?![\w.-]))[\w.-]+",
        ignore_case: true,
        fact: "F2: https://github.com/getwhelk/whelk is the one repository that copy links (ADR-0193).",
        fix: "Link https://github.com/getwhelk/whelk, or the path under it that holds the code.",
        unless: None,
    },
    Rule {
        id: "other-repository-host",
        pattern: concat!(
            r"\b(?:gitlab\.com|bitbucket\.org|codeberg\.org|git\.sr\.ht|sr\.ht|gitea\.com)/",
            r"|\bwhelk-forge\b|ssh://[\w.@-]*scriptorium",
        ),
        ignore_case: true,
        fact: "F2: the source is published only at https://github.com/getwhelk/whelk (ADR-0193). The forge is private.",
        fix: "Link https://github.com/getwhelk/whelk. Name no other repository host and no private forge address.",
        unless: None,
    },
    Rule {
        id: "github-packages-install",
        pattern: r"npm\.pkg\.github\.com",
        ignore_case: false,
        fact: "F2: the npm packages moved off GitHub Packages to the download registry at downloads.getwhelk.com (WHK-1685).",
        fix: "Name the download registry `https://downloads.getwhelk.com`, which installs with no token.",
        unless: None,
    },
    Rule {
        id: "pypi-install",
        pattern: r"pip install libwhelk\b",
        ignore_case: false,
        fact: "F2: the libwhelk Python wheel ships on downloads.getwhelk.com, not on PyPI.",
        fix: "Give the wheel URL: `pip install https://downloads.getwhelk.com/libwhelk/live/<version>/libwhelk-<version>-py3-none-<platform>.whl`.",
        unless: None,
    },
    Rule {
        id: "never-runs-models",
        pattern: r"\bnever runs? your models?\b",
        ignore_case: true,
        fact: "F3: Whelk Server downloads and verifies a model, then serves it with the llama-server it carries or an engine the operator installed.",
        fix: "Say what runs the model: Whelk Server, a runtime the operator runs, or the on-device model the OS supplies.",
        unless: None,
    },
    Rule {
        id: "runs-no-model",
        pattern: r"\b(?:Whelk Server|Whelk|the server) runs no models?\b",
        ignore_case: true,
        fact: "F3: Whelk Server downloads and verifies a model, then serves it with the llama-server it carries or an engine the operator installed.",
        fix: "Say what runs the model. libwhelk and the demo endpoint run no model, so name them as the subject.",
        unless: None,
    },
    Rule {
        id: "teams",
        pattern: r"\bTeams tier\b|\bWhelk Teams\b|\bTeams admin\b|\bteam licen[cs]es?\b|\bteam seats?\b",
        ignore_case: true,
        fact: "F4: there is no Teams tier (ADR-0139). Enterprise is the only paid offer.",
        fix: "Say seat, Enterprise license, or the operator. A wire value such as the \"teams\" tier is not copy.",
        unless: None,
    },
    Rule {
        id: "whelk-server-name",
        pattern: r"\bWhelk Hub\b",
        ignore_case: false,
        fact: "F4: the one server product is Whelk Server. Whelk Hub is a retired name.",
        fix: "Write Whelk Server. The CLI command `whelk server` and the crate `whelk-server` keep their lower-case names.",
        unless: None,
    },
    Rule {
        id: "server-command",
        pattern: r"\bwhelk hub\b|\bWHELK_HUB_",
        ignore_case: false,
        fact: "F4: the command is `whelk server` and every setting is WHELK_SERVER_* (WHK-1423). `whelk hub` and WHELK_HUB_ are retired.",
        fix: "Write `whelk server` and the WHELK_SERVER_ name. Only text about moving an old install names the old ones.",
        unless: None,
    },
    Rule {
        id: "android-on-google-play",
        pattern: r"\bAndroid is on Google Play\b",
        ignore_case: true,
        fact: "F6: the Play build is on a closed or internal track for invited testers only (WHK-1366).",
        fix: "Say the Play build is a closed test for invited testers, or point to the direct APK.",
        unless: None,
    },
    Rule {
        id: "play-listing-link",
        pattern: r"play\.google\.com/store/apps/details\?id=app\.whelk\.Whelk",
        ignore_case: false,
        fact: "F6: the public Play listing for app.whelk.Whelk does not exist (WHK-1366).",
        fix: "Remove the link. Name Google Play as text, and say how an invited tester gets access.",
        unless: None,
    },
    Rule {
        id: "admin-server-name",
        pattern: r"\bAdmin Server\b",
        ignore_case: true,
        fact: "F4: the one server product is Whelk Server. Admin Server is a retired name.",
        fix: "Write Whelk Server.",
        unless: None,
    },
    Rule {
        id: "closed-source",
        pattern: r"\bclosed(?:-|\s+)source\b",
        ignore_case: true,
        fact: "F2: the core is Apache-2.0, the apps are BSL 1.1, and only the Enterprise module is closed (ADR-0145).",
        fix: "Name the license of the part: Apache-2.0, BSL 1.1, or the closed commercial Enterprise module.",
        unless: None,
    },
    Rule {
        id: "nothing-for-sale",
        pattern: concat!(
            r"\bnothing is (?:for|on) sale\b|\bnot (?:yet )?on sale\b",
            r"|\bno (?:paid tier|paid seat|seat|commercial license|subscription) is on sale\b",
            r"|\btakes no payment\b|\bnothing to buy\b|\bEnterprise is in testing\b",
        ),
        ignore_case: true,
        fact: "F4: Enterprise seats are on sale at account.getwhelk.com, $25 for each seat each month or $250 for each seat each year (ADR-0189).",
        fix: "Say that Enterprise seats are on sale at account.getwhelk.com, and that seats are the only item that costs money.",
        unless: None,
    },
    Rule {
        id: "no-bundled-engine",
        pattern: concat!(
            r"\bbundles no engine\b|\bno engine is bundled\b|\bno engine ships with\b",
            r"|\bdoes not (?:bundle|include) an (?:inference )?engine\b",
            r"|\bwill bundle (?:an engine|llama\.cpp|`?llama-server`?)\b",
            r"|\bbundles no engine of its own\b",
        ),
        ignore_case: true,
        fact: "F3: Whelk Server carries llama.cpp's llama-server and serves a GGUF model with it (ADR-0144, WHK-1396).",
        fix: "Say that Whelk Server serves a GGUF model with the llama-server it carries, and that an engine the operator installed wins when it is set.",
        unless: None,
    },
    Rule {
        id: "personal-session-always-on-disk",
        pattern: concat!(
            r"\b(?:the server|Whelk Server) (?:also )?keeps (?:a|each|every|its copy of a) personal session on (?:its own )?disk\b",
            r"|\bpersonal sessions? (?:that runs? through the server )?(?:keeps?|writes?) (?:its|their) (?:log|transcript) (?:on|to) disk\b",
        ),
        ignore_case: true,
        fact: "F12: by default Whelk Server writes nothing of a personal session to disk. Only WHELK_SERVER_PERSIST_PERSONAL_SESSIONS=true keeps it on disk until the session ends (dg, 2026-10-09).",
        fix: "Say the default first: the server writes nothing of a personal session to disk. Name WHELK_SERVER_PERSIST_PERSONAL_SESSIONS in the same sentence when you describe the copy on disk.",
        unless: Some(r"PERSIST_PERSONAL_SESSIONS"),
    },
];

const ALLOW: [Allow; 17] = [
    Allow {
        path: "docs/facts.md",
        rule: "github-packages-install",
        needle: "them from `npm.pkg.github.com`.",
        reason: "The fact list names the registry so that a reader knows which install line to remove.",
    },
    Allow {
        path: "docs/facts.md",
        rule: "server-command",
        needle: "Retired: `whelk hub`",
        reason: "The fact list names the retired names so a reader can retire them.",
    },
    Allow {
        path: "docs/repo-layout.md",
        rule: "server-command",
        needle: "an older `whelk hub update`",
        reason: "The release-lane note names the old command the migration still answers.",
    },
    Allow {
        path: "whelk-cli/src/migrate.rs",
        rule: "server-command",
        needle: "OLD_PREFIX: &str = \"WHELK_HUB_\"",
        reason: "The migration names the old names it moves an install from.",
    },
    Allow {
        path: "whelk-server/src/config.rs",
        rule: "server-command",
        needle: "OLD_PREFIX: &str = \"WHELK_HUB_\"",
        reason: "The start-time refusal names the old prefix it refuses.",
    },
    Allow {
        path: "ARCHITECTURE.md",
        rule: "teams",
        needle: "a later decision removed the Teams tier",
        reason: "Decision 46 records that the tier was removed.",
    },
    Allow {
        path: "docs/facts.md",
        rule: "teams",
        needle: "There is no Teams tier",
        reason: "The fact list states that the tier does not exist.",
    },
    Allow {
        path: "docs/legal-fact-check.md",
        rule: "admin-server-name",
        needle: "### 10. \"Admin Server\" is not the name",
        reason: "The fact check corrects the retired name in an old draft.",
    },
    Allow {
        path: "docs/legal-fact-check.md",
        rule: "admin-server-name",
        needle: "Documents used \"Admin Server\" and",
        reason: "The fact check corrects the retired name in an old draft.",
    },
    Allow {
        path: "docs/facts.md",
        rule: "whelk-server-name",
        needle: "Retired names",
        reason: "The fact list names the retired names so a reader can retire them.",
    },
    Allow {
        path: "docs/facts.md",
        rule: "admin-server-name",
        needle: "Retired names",
        reason: "The fact list names the retired names so a reader can retire them.",
    },
    Allow {
        path: "docs/facts.md",
        rule: "source-not-public",
        needle: "copy must not say that the source opens at launch",
        reason: "The fact list names the retired claim so that a reader can retire it.",
    },
    Allow {
        path: "docs/facts.md",
        rule: "source-not-public",
        needle: "source or the repository is not public yet.",
        reason: "The fact list names the retired claim so that a reader can retire it.",
    },
    Allow {
        path: "AGENTS.md",
        rule: "source-not-public",
        needle: "Copy must not say that the source opens at launch.",
        reason: "Tenet 8 names the retired claim so that an agent does not write it.",
    },
    Allow {
        path: "docs/agent-rules/tenets.md",
        rule: "source-not-public",
        needle: "Copy must not say that the source opens at launch",
        reason: "Tenet 8 names the retired claim so that an agent does not write it.",
    },
    Allow {
        path: "release-notes/changelog.html",
        rule: "source-not-public",
        needle: "the source opens at",
        reason: "A changelog entry is a dated record and is never edited. It was true when the release shipped.",
    },
    Allow {
        path: "site/changelog.html",
        rule: "source-not-public",
        needle: "the source opens at launch",
        reason: "The page is made from release-notes/changelog.html. A dated entry is never edited.",
    },
];

const SURFACE_DIRS: [(&str, &[&str]); 12] = [
    ("site/", &[".html"]),
    ("release-notes/", &[".html"]),
    ("store/", &[".txt"]),
    ("docs/", &[".md"]),
    ("Whelk/", &[".swift"]),
    ("WhelkKit/", &[".swift"]),
    ("WhelkSSH/", &[".swift"]),
    ("android/", &[".kt"]),
    ("linux/src/", &[".rs"]),
    ("whelk-tui/src/", &[".rs"]),
    ("whelk-cli/src/", &[".rs"]),
    ("whelk-server/src/", &[".rs", ".html", ".js"]),
];
const SURFACE_FILES: [&str; 9] = [
    "README.md",
    "ARCHITECTURE.md",
    "AGENTS.md",
    "NOTICES.md",
    "LICENSING.md",
    "TRADEMARK.md",
    "CONTRIBUTING.md",
    "SECURITY.md",
    "whelk-core/src/licensing.rs",
];
const SKIPPED_DIRS: [&str; 2] = ["docs/superpowers/", "docs/decisions/"];

static COMPILED: LazyLock<Vec<CompiledRule>> =
    LazyLock::new(|| RULES.iter().map(compile).collect());
static ANDROID_STRINGS: LazyLock<Regex> =
    LazyLock::new(|| plain(r"^android/.+/res/values[^/]*/strings\.xml$"));
static ACCOUNT_SOURCE: LazyLock<Regex> = LazyLock::new(|| plain(r"^account/src/[^/]+\.rs$"));
static METAINFO: LazyLock<Regex> =
    LazyLock::new(|| plain(r"^linux/packaging/[^/]+\.metainfo\.xml$"));
static MARKUP_COMMENT: LazyLock<Regex> = LazyLock::new(|| plain(r"(?s)<!--.*?-->"));
static CFG_TEST: LazyLock<Regex> = LazyLock::new(|| plain(r"^#\[cfg\(test\)\]\s*$"));

fn compile(rule: &'static Rule) -> CompiledRule {
    let flags = if rule.ignore_case { "(?i)" } else { "" };
    CompiledRule {
        rule,
        pattern: fancy(&format!("{flags}{}", rule.pattern.replace(' ', GAP))),
        unless: rule.unless.map(plain),
    }
}

pub fn run(tree: &Tree, _: &[String]) -> Outcome {
    match report(tree) {
        Ok(outcome) => outcome,
        Err(problem) => Outcome::fail(vec![format!("::error::lint-facts: {problem}")]),
    }
}

fn in_scope(relative: &str) -> bool {
    if SKIPPED_DIRS.iter().any(|dir| relative.starts_with(dir)) || excluded(relative) {
        return false;
    }
    if SURFACE_FILES.contains(&relative)
        || ANDROID_STRINGS.is_match(relative)
        || METAINFO.is_match(relative)
    {
        return true;
    }
    if ACCOUNT_SOURCE.is_match(relative) {
        return true;
    }
    SURFACE_DIRS.iter().any(|(top, suffixes)| {
        relative.starts_with(top) && suffixes.iter().any(|suffix| relative.ends_with(suffix))
    })
}

fn blank(text: &str) -> String {
    text.chars()
        .map(|char| if char == '\n' { '\n' } else { ' ' })
        .collect()
}

fn without_rust_tests(text: &str) -> String {
    let lines: Vec<&str> = text.split('\n').collect();
    let mut out: Vec<&str> = Vec::new();
    let mut index = 0;
    while index < lines.len() {
        if !CFG_TEST.is_match(lines[index]) {
            out.push(lines[index]);
            index += 1;
            continue;
        }
        let mut end = index + 1;
        if end < lines.len() && lines[end].trim_end().ends_with('{') {
            while end < lines.len() && lines[end] != "}" {
                end += 1;
            }
        }
        let last = end.min(lines.len() - 1);
        out.extend(std::iter::repeat_n("", last + 1 - index));
        index = end + 1;
    }
    out.join("\n")
}

fn readable(relative: &str, text: &str) -> String {
    if relative.ends_with(".html") || relative.ends_with(".xml") {
        return MARKUP_COMMENT
            .replace_all(text, |found: &regex::Captures| blank(&found[0]))
            .into_owned();
    }
    if relative.ends_with(".rs") {
        return without_rust_tests(text);
    }
    text.to_string()
}

type Hit = (usize, &'static str, String);

fn line_index(starts: &[usize], position: usize) -> usize {
    starts.partition_point(|start| *start <= position) - 1
}

fn hits_in(relative: &str, text: &str, allow: &[Allow], used: &mut HashSet<Allow>) -> Vec<Hit> {
    let body = readable(relative, text);
    let starts: Vec<usize> = std::iter::once(0)
        .chain(body.match_indices('\n').map(|(at, _)| at + 1))
        .collect();
    let mut found = Vec::new();
    for compiled in COMPILED
        .iter()
        .filter(|compiled| compiled.pattern.may_match(&body))
    {
        for matched in compiled.pattern.exact.find_iter(&body).flatten() {
            let first = line_index(&starts, matched.start());
            let last = line_index(&starts, matched.end());
            let stop = starts.get(last + 1).map_or(body.len(), |next| next - 1);
            let context = &body[starts[first]..stop];
            if compiled
                .unless
                .as_ref()
                .is_some_and(|unless| unless.is_match(context))
            {
                continue;
            }
            let granted: Vec<Allow> = allow
                .iter()
                .filter(|entry| {
                    entry.path == relative
                        && entry.rule == compiled.rule.id
                        && context.contains(entry.needle)
                })
                .copied()
                .collect();
            if !granted.is_empty() {
                used.extend(granted);
                continue;
            }
            found.push((
                first + 1,
                compiled.rule.id,
                first_chars(&joined_words(context), 160).to_string(),
            ));
        }
    }
    found.sort();
    found
}

fn surfaces(tree: &Tree) -> Result<Vec<String>, String> {
    Ok(tree
        .tracked()?
        .iter()
        .filter(|relative| in_scope(relative) && tree.path(relative).is_file())
        .cloned()
        .collect())
}

fn stale_allows(used: &HashSet<Allow>) -> Vec<Allow> {
    ALLOW
        .iter()
        .filter(|entry| !used.contains(entry))
        .copied()
        .collect()
}

fn report(tree: &Tree) -> Result<Outcome, String> {
    let files = surfaces(tree)?;
    if files.is_empty() {
        return Ok(Outcome::fail(vec![
            "::error::lint-facts: no surface file was found, so nothing was checked. Run it inside the repository."
                .to_string(),
        ]));
    }
    let mut used = HashSet::new();
    let mut findings = Vec::new();
    for relative in &files {
        let text = read_text_lossy(&tree.path(relative))?;
        for (number, rule_id, excerpt) in hits_in(relative, &text, &ALLOW, &mut used) {
            findings.push((relative.clone(), number, rule_id, excerpt));
        }
    }
    let stale = stale_allows(&used);
    if findings.is_empty() && stale.is_empty() {
        return Ok(Outcome::pass(vec![format!(
            "fact gate: clean ({} files, {} rules)",
            files.len(),
            RULES.len()
        )]));
    }
    Ok(Outcome::fail(failure_lines(&findings, &stale)))
}

fn failure_lines(findings: &[(String, usize, &str, String)], stale: &[Allow]) -> Vec<String> {
    let mut lines: Vec<String> = findings
        .iter()
        .map(|(relative, number, rule_id, excerpt)| {
            format!("{relative}:{number}: [{rule_id}] {excerpt}")
        })
        .collect();
    for rule in &RULES {
        if findings
            .iter()
            .any(|(_, _, rule_id, _)| *rule_id == rule.id)
        {
            lines.extend([
                String::new(),
                format!("[{}] {}", rule.id, rule.fact),
                format!("  Fix: {}", rule.fix),
            ]);
        }
    }
    lines.extend(stale.iter().map(|entry| {
        format!(
            "stale allow: {} [{}] matches no line. Remove it from ALLOW in xtask/src/gates/facts.rs.",
            entry.path, entry.rule
        )
    }));
    lines.push(String::new());
    lines.push(format!(
        "fact gate: FAILED ({} false phrases, {} stale allows). docs/facts.md holds the facts. \
         Correct the sentence, or add a reasoned ALLOW entry when the line is true.",
        findings.len(),
        stale.len()
    ));
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule_ids(relative: &str, text: &str, allow: &[Allow]) -> Vec<&'static str> {
        hits_in(relative, text, allow, &mut HashSet::new())
            .into_iter()
            .map(|(_, id, _)| id)
            .collect()
    }

    #[test]
    fn phrase_cases() {
        let cases: Vec<(&str, &str, &str, Vec<&str>)> = vec![
            ("a public repository passes", "docs/x.md", "The code is in a public repository.", vec![]),
            (
                "the whelk repository link passes",
                "site/x.html",
                "<a href=\"https://github.com/getwhelk/whelk\">source</a>",
                vec![],
            ),
            (
                "a path under the whelk repository passes",
                "README.md",
                "File it at github.com/getwhelk/whelk/issues.",
                vec![],
            ),
            (
                "the clone address passes",
                "README.md",
                "git clone https://github.com/getwhelk/whelk.git",
                vec![],
            ),
            (
                "the libwhelk repository link fires",
                "site/x.html",
                "<a href=\"https://github.com/getwhelk/libwhelk\">bindings</a>",
                vec!["other-getwhelk-repository"],
            ),
            (
                "the archive repository fires",
                "docs/x.md",
                "Read github.com/getwhelk/whelk-archive for the old history.",
                vec!["other-getwhelk-repository"],
            ),
            (
                "the tap repository fires",
                "README.md",
                "See https://github.com/getwhelk/homebrew-whelk.",
                vec!["other-getwhelk-repository"],
            ),
            (
                "a third-party dependency link passes",
                "README.md",
                "[xcodegen](https://github.com/yonaskolb/XcodeGen)",
                vec![],
            ),
            ("a GitLab link fires", "site/x.html", "<a href=\"https://gitlab.com/getwhelk/whelk\">mirror</a>", vec!["other-repository-host"]),
            ("a Codeberg link fires", "docs/x.md", "Mirror: codeberg.org/whelk/whelk", vec!["other-repository-host"]),
            ("the private forge fires", "README.md", "git clone ssh://whelk-forge/whelk", vec!["other-repository-host"]),
            ("a forge ssh remote fires", "docs/x.md", "Push to ssh://git@scriptorium.example/whelk.git.", vec!["other-repository-host"]),
            ("the word GitLab alone passes", "site/x.html", "A GitLab connector is planned.", vec![]),
            ("opens at launch fires", "site/x.html", "The source opens at launch.", vec!["source-not-public"]),
            (
                "opens at launch fires across a line break",
                "site/x.html",
                "and the source opens at\n        launch.",
                vec!["source-not-public"],
            ),
            ("not public yet fires", "docs/x.md", "Their source is not public yet.", vec!["source-not-public"]),
            ("the private repository fires", "site/docs/x.html", "because the repository is private today.", vec!["source-not-public"]),
            ("when the source opens fires", "site/x.html", "When the source opens, you can read it.", vec!["source-not-public"]),
            ("private until the flip fires", "AGENTS.md", "Until then, `getwhelk/whelk` stays private until the flip.", vec!["source-not-public"]),
            ("the open-core release fires", "site/x.html", "The source becomes a check at the open-core release.", vec!["source-not-public"]),
            (
                "the in-app license text fires",
                "whelk-core/src/licensing.rs",
                "\"Whelk is open core, and the source opens at launch.\"",
                vec!["source-not-public"],
            ),
            ("the CLI help fires", "whelk-cli/src/main.rs", "\"The source will open later.\"", vec!["source-not-public"]),
            ("a finance secret passes", "site/finance.html", "a prompt that carries something not yet public", vec![]),
            ("the public source passes", "site/x.html", "The source is public on GitHub.", vec![]),
            ("never runs your models fires", "site/x.html", "Whelk never runs your models.", vec!["never-runs-models"]),
            ("Android is on Google Play fires", "README.md", "Android is on Google Play.", vec!["android-on-google-play"]),
            ("a closed Play test passes", "README.md", "Android is on a closed Google Play test.", vec![]),
            (
                "the Play listing link fires",
                "site/docs/x.html",
                "<a href=\"https://play.google.com/store/apps/details?id=app.whelk.Whelk\">Play</a>",
                vec!["play-listing-link"],
            ),
            ("Whelk Server runs no model fires", "docs/x.md", "Whelk Server runs no model.", vec!["runs-no-model"]),
            ("Whelk runs no model fires", "site/x.html", "Whelk runs no models at all.", vec!["runs-no-model"]),
            ("the library runs no model passes", "docs/x.md", "The library runs no model.", vec![]),
            ("the demo endpoint runs no model passes", "site/x.html", "The demo endpoint runs no model.", vec![]),
            ("Teams tier fires", "site/x.html", "Buy the Teams tier.", vec!["teams"]),
            ("Whelk Teams fires", "docs/x.md", "Whelk Teams adds a roster.", vec!["teams"]),
            ("Teams admin fires", "AGENTS.md", "even the operator, a Teams admin included", vec!["teams"]),
            ("team license fires", "whelk-cli/src/main.rs", "\"The team license this server holds.\"", vec!["teams"]),
            ("team seat fires", "Whelk/Views/Seat.swift", "Text(\"Team seat\")", vec!["teams"]),
            (
                "team seats fire across a Rust line break",
                "whelk-tui/src/ui.rs",
                "\"Ask for two team \\\n     seats now.\"",
                vec!["teams"],
            ),
            ("Whelk Hub fires", "docs/x.md", "Install Whelk Hub first.", vec!["whelk-server-name"]),
            (
                "the GitHub Packages registry fires",
                "site/developers.html",
                "Add <code>@getwhelk:registry=https://npm.pkg.github.com</code> to your <code>.npmrc</code>.",
                vec!["github-packages-install"],
            ),
            ("the PyPI install fires", "site/developers.html", "<code>pip install libwhelk</code>", vec!["pypi-install"]),
            ("the release wheel install passes", "site/developers.html", "<code>pip install ./libwhelk-2113.0.0-py3-none-any.whl</code>", vec![]),
            ("the old command fires", "docs/x.md", "Run `whelk hub update`.", vec!["server-command"]),
            ("an old setting fires", "site/x.html", "<p>Set WHELK_HUB_TOKEN.</p>", vec!["server-command"]),
            (
                "the new command and setting pass",
                "docs/x.md",
                "Run `whelk server update`. Set WHELK_SERVER_TOKEN.",
                vec![],
            ),
            ("Whelk Hub fires across a line break", "docs/x.md", "Install Whelk\nHub first.", vec!["whelk-server-name"]),
            ("Admin Server fires", "site/x.html", "The Enterprise Admin Server holds it.", vec!["admin-server-name"]),
            ("closed source fires", "site/x.html", "Whelk is closed source.", vec!["closed-source"]),
            ("closed-source fires", "docs/x.md", "A closed-source app.", vec!["closed-source"]),
            ("nothing for sale fires", "site/x.html", "Nothing is for sale today.", vec!["nothing-for-sale"]),
            ("not on sale yet fires", "docs/x.md", "Enterprise is not on sale yet.", vec!["nothing-for-sale"]),
            ("in testing fires", "whelk-server/src/x.rs", "\"Enterprise is in testing.\"", vec!["nothing-for-sale"]),
            ("takes no payment fires", "AGENTS.md", "The account takes no payment.", vec!["nothing-for-sale"]),
            (
                "the seat price passes",
                "site/x.html",
                "Enterprise seats are on sale: $25 per seat per month.",
                vec![],
            ),
            ("bundles no engine fires", "docs/x.md", "Whelk Server bundles no engine.", vec!["no-bundled-engine"]),
            ("no engine is bundled fires", "AGENTS.md", "No engine is bundled today.", vec!["no-bundled-engine"]),
            ("no engine ships fires", "docs/x.md", "No engine ships with the server.", vec!["no-bundled-engine"]),
            ("does not include an engine fires", "site/x.html", "It does not include an engine.", vec!["no-bundled-engine"]),
            (
                "does not bundle an inference engine fires",
                "docs/x.md",
                "It does not bundle an inference engine.",
                vec!["no-bundled-engine"],
            ),
            (
                "will bundle llama-server fires",
                "docs/x.md",
                "Whelk Server will bundle `llama-server`.",
                vec!["no-bundled-engine"],
            ),
            (
                "the carried engine passes",
                "docs/x.md",
                "Whelk Server serves a GGUF model with the llama-server it carries.",
                vec![],
            ),
            (
                "an engine the operator installed passes",
                "docs/x.md",
                "An engine that the operator installed wins when it is set.",
                vec![],
            ),
            (
                "the whelk server command passes",
                "docs/x.md",
                "Run `whelk server install`, then `whelk server status`.",
                vec![],
            ),
            (
                "the whelk-server crate passes",
                "README.md",
                "whelk-server/ is the crate, and WHELK_SERVER_PORT sets the port.",
                vec![],
            ),
            ("the teams wire value passes", "whelk-server/src/license.rs", "match tier { \"teams\" => 1, _ => 0 }", vec![]),
            ("TeamPolicy passes", "Whelk/Views/Policy.swift", "let policy: TeamPolicy = .default", vec![]),
            ("PresetOrigin.TEAM passes", "android/app/src/main/kotlin/P.kt", "val origin = PresetOrigin.TEAM", vec![]),
            ("a team roster passes", "docs/x.md", "A roster is shared device to device by the team.", vec![]),
            (
                "an HTML comment passes",
                "site/x.html",
                "<!-- an old draft said Whelk Hub -->\n<p>Whelk Server</p>",
                vec![],
            ),
            ("an XML comment passes", "linux/packaging/app.metainfo.xml", "<!-- Whelk Hub draft -->", vec![]),
            (
                "a Rust test module passes",
                "linux/src/x.rs",
                "fn a() {}\n#[cfg(test)]\nmod tests {\n    const X: &str = \"a team seat\";\n}\n",
                vec![],
            ),
            (
                "code after a Rust test module fires",
                "linux/src/x.rs",
                "#[cfg(test)]\nmod tests {\n}\nconst Y: &str = \"a team seat\";\n",
                vec!["teams"],
            ),
            (
                "a test-only Rust item passes",
                "linux/src/x.rs",
                "#[cfg(test)]\nconst X: &str = \"a team seat\";\nconst Y: &str = \"ok\";\n",
                vec![],
            ),
        ];
        let wrong: Vec<String> = cases
            .iter()
            .filter_map(|(name, relative, text, expected)| {
                let got = rule_ids(relative, text, &[]);
                (got != *expected).then(|| format!("{name}: got {got:?}"))
            })
            .collect();
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    #[test]
    fn line_cases() {
        let cases = [
            (
                "the hit names its line",
                "docs/x.md",
                "one\ntwo\nWhelk Hub three\n",
                3,
            ),
            (
                "a split hit names its first line",
                "docs/x.md",
                "one\nWhelk\nHub\n",
                2,
            ),
            (
                "a hit after a Rust test module keeps its line",
                "linux/src/x.rs",
                "#[cfg(test)]\nmod tests {\n}\n\"a team seat\"\n",
                4,
            ),
        ];
        let wrong: Vec<String> = cases
            .iter()
            .filter_map(|(name, relative, text, expected)| {
                let got: Vec<usize> = hits_in(relative, text, &[], &mut HashSet::new())
                    .into_iter()
                    .map(|(line, _, _)| line)
                    .collect();
                (got != vec![*expected]).then(|| format!("{name}: got {got:?}"))
            })
            .collect();
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    #[test]
    fn allow_cases() {
        let sample = Allow {
            path: "docs/x.md",
            rule: "whelk-server-name",
            needle: "The old name",
            reason: "a quoted draft",
        };
        let cases: [(&str, &str, &str, Vec<&str>); 4] = [
            (
                "an allow entry clears its line",
                "docs/x.md",
                "The old name was Whelk Hub.",
                vec![],
            ),
            (
                "an allow entry is scoped to its file",
                "docs/y.md",
                "The old name was Whelk Hub.",
                vec!["whelk-server-name"],
            ),
            (
                "an allow entry is scoped to its rule",
                "docs/x.md",
                "The old name was Admin Server.",
                vec!["admin-server-name"],
            ),
            (
                "an allow entry is scoped to its line",
                "docs/x.md",
                "The old name.\nWhelk Hub.",
                vec!["whelk-server-name"],
            ),
        ];
        let wrong: Vec<String> = cases
            .iter()
            .filter_map(|(name, relative, text, expected)| {
                let got = rule_ids(relative, text, &[sample]);
                (got != *expected).then(|| format!("{name}: got {got:?}"))
            })
            .collect();
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    #[test]
    fn scope_cases() {
        let cases = [
            ("a site page is held", "site/index.html", true),
            ("a nested site page is held", "site/docs/x.html", true),
            (
                "a release note is held",
                "release-notes/changelog.html",
                true,
            ),
            (
                "a store listing is held",
                "store/app-store/en-US/description.txt",
                true,
            ),
            ("a doc is held", "docs/server-api.md", true),
            ("a public doc is held", "docs/public/record.md", true),
            (
                "a dated plan is a record",
                "docs/superpowers/plans/2026-08-01-x.md",
                false,
            ),
            ("an account source is held", "account/src/page.rs", true),
            (
                "an account test is skipped",
                "account/src/tests/email.rs",
                false,
            ),
            (
                "an account build output is skipped",
                "account/target/debug/build/x/out/y.rs",
                false,
            ),
            ("an app view is held", "Whelk/Views/SeatSection.swift", true),
            (
                "a WhelkKit source is held",
                "WhelkKit/Sources/WhelkKit/Events/SessionErrorCopy.swift",
                true,
            ),
            (
                "a WhelkKit test is skipped",
                "WhelkKit/Tests/WhelkKitTests/X.swift",
                false,
            ),
            (
                "a string catalog is skipped",
                "Whelk/Resources/Localizable.xcstrings",
                false,
            ),
            (
                "an Android source is held",
                "android/app/src/main/kotlin/app/whelk/X.kt",
                true,
            ),
            (
                "an Android play source is held",
                "android/app/src/play/kotlin/app/whelk/X.kt",
                true,
            ),
            (
                "an Android test is skipped",
                "android/core/src/test/kotlin/app/whelk/X.kt",
                false,
            ),
            (
                "the Kotlin bindings are skipped",
                "android/core/src/main/kotlin/uniffi/whelk_core/whelk_core.kt",
                false,
            ),
            (
                "Android strings are held",
                "android/app/src/main/res/values/strings.xml",
                true,
            ),
            (
                "translated Android strings are held",
                "android/core/src/main/res/values-de/strings.xml",
                true,
            ),
            ("a Linux view is held", "linux/src/seat_view.rs", true),
            ("the CLI help is held", "whelk-cli/src/main.rs", true),
            ("a server source is held", "whelk-server/src/admin.rs", true),
            (
                "a server test file is skipped",
                "whelk-server/tests/admin.rs",
                false,
            ),
            (
                "the AppStream listing is held",
                "linux/packaging/app.whelk.Whelk.metainfo.xml",
                true,
            ),
            ("the README is held", "README.md", true),
            ("NOTICES is held", "NOTICES.md", true),
            ("a gate script is skipped", "scripts/lint-facts.py", false),
            (
                "a reviewer prompt is skipped",
                "ci/reviewers/facts.md",
                false,
            ),
            (
                "the in-app license text is held",
                "whelk-core/src/licensing.rs",
                true,
            ),
            ("LICENSING is held", "LICENSING.md", true),
            ("CONTRIBUTING is held", "CONTRIBUTING.md", true),
            (
                "the rest of the core is skipped",
                "whelk-core/src/fold.rs",
                false,
            ),
        ];
        let wrong: Vec<&str> = cases
            .iter()
            .filter(|(_, relative, held)| in_scope(relative) != *held)
            .map(|(name, _, _)| *name)
            .collect();
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    #[test]
    fn table_cases() {
        let ids: Vec<&str> = RULES.iter().map(|rule| rule.id).collect();
        assert!(
            ALLOW.iter().all(|entry| ids.contains(&entry.rule)),
            "every allow entry names a rule"
        );
        assert!(
            ALLOW.iter().all(|entry| !entry.reason.trim().is_empty()),
            "every allow entry gives a reason"
        );
        assert_eq!(
            stale_allows(&HashSet::new()),
            ALLOW.to_vec(),
            "an unused allow entry is stale"
        );
    }
}
