use std::collections::{BTreeSet, HashMap};
use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;

use super::apple_copy::{self, NOT_COPY_PRAGMA};
use super::text::{
    chars_after, fancy, files_under, first_chars, hit, joined_words, line_at, plain, read_text,
    relative, split_lines, Fancy,
};
use super::tracked_sources::tracked;
use super::Outcome;
use crate::tree::Tree;

const PROSE_MIN_WORDS: usize = 3;
const EM_DASH: char = '\u{2014}';
const APPLE_SWIFTUI: [&str; 2] = ["Whelk/", "WhelkWidgets/"];
const ANDROID_RESOURCES: [&str; 2] = ["android/app/src/main/res", "android/core/src/main/res"];
const PERSISTED_COPY_HOMES: [&str; 3] = ["WhelkKit/Sources/", "WhelkSSH/Sources/", "android/core/"];
const ENTERPRISE_SURFACES: [&str; 2] = ["site/enterprise.html", "site/government.html"];
const SITE_BASES: [&str; 2] = ["site", "release-notes"];
const DOCS_PAGES: [&str; 5] = [
    "site/docs.html",
    "site/docs/connect.html",
    "site/docs/use.html",
    "site/docs/server.html",
    "site/docs/network.html",
];

static SWIFT_INTERPOLATION: LazyLock<Regex> = LazyLock::new(|| plain(r"\\\([^)]*\)"));
static KOTLIN_INTERPOLATION: LazyLock<Regex> =
    LazyLock::new(|| plain(r"\$\{[^}]*\}|\$[A-Za-z_][A-Za-z0-9_]*"));
static TRANSLATOR_NOTE: LazyLock<Regex> = LazyLock::new(|| plain(r"\bcomment:\s*$"));
static UI_SLOT: LazyLock<Regex> = LazyLock::new(|| {
    plain(concat!(
        r"(?:\b(?:Text|Prose|LedgerLabel)\(|\b(?:text|label|title|detail|marker|placeholder|contentDescription|headline|message|supporting)\s*=)",
        r#"\s*"((?:[^"\\]|\\.)*)""#,
    ))
});
static UI_SLOT_OPENER: LazyLock<Regex> = LazyLock::new(|| {
    plain(concat!(
        r"(?:\b(?:Text|Prose|LedgerLabel)\(|\b(?:text|label|title|detail|marker|placeholder|contentDescription|headline|message|supporting)\s*=)",
        r"\s*$",
    ))
});
static UI_BARE_LITERAL: LazyLock<Regex> =
    LazyLock::new(|| plain(r#"^\s*"((?:[^"\\]|\\.)*)",?\s*\)?,?\s*$"#));
static UI_ANIMATION: LazyLock<Regex> = LazyLock::new(|| {
    plain(r"\b(?:rememberInfiniteTransition|animate[A-Za-z]*|updateTransition)\s*\(")
});
static DEBUG_LABEL: LazyLock<Regex> = LazyLock::new(|| plain(r"^[a-z][a-z0-9-]*$"));
static LETTER: LazyLock<Regex> = LazyLock::new(|| plain(r"[A-Za-z]"));
static ANDROID_STRING: LazyLock<Regex> =
    LazyLock::new(|| plain(r"(?s)<string\b[^>]*>(.*?)</string>"));
static ANDROID_NOISE: LazyLock<Regex> = LazyLock::new(|| plain(r"%\d+\$[sdf]|\\'"));
static SESSION_ERROR: LazyLock<Regex> = LazyLock::new(|| plain(r"SessionError\s*\("));
static MESSAGE_VALUE: LazyLock<Fancy> =
    LazyLock::new(|| fancy(r"(?s)message\s*[:=]\s*(.+?)(?=\n\s*\w+\s*[:=]|\n\s*\)|\n?\z)"));
static RESOURCE_NAME: LazyLock<Regex> = LazyLock::new(|| plain(r"R\.string\.([a-z0-9_]+)"));
static RESOURCE_DEFINITION: LazyLock<Regex> =
    LazyLock::new(|| plain(r#"<string name="([a-z0-9_]+)""#));
static CALL_NAME: LazyLock<Regex> = LazyLock::new(|| plain(r"^([A-Za-z_][A-Za-z0-9_]*)\s*\("));
static SINK_DEFINITION: LazyLock<Regex> = LazyLock::new(|| {
    plain(r"(?:fun|func)\s+(?:[A-Za-z0-9_.<>]+\.)?([A-Za-z_][A-Za-z0-9_]*)\s*\(([^)]*)\)")
});
static PARAMETER_NAME: LazyLock<Regex> = LazyLock::new(|| plain(r"([A-Za-z_][A-Za-z0-9_]*)\s*:"));
static SHELL: LazyLock<Regex> = LazyLock::new(|| plain(r"(?i)\bshells?\b"));
static COMPETITOR: LazyLock<Regex> = LazyLock::new(|| plain(r"\b(Claude|ChatGPT)\b"));
static SOVEREIGN: LazyLock<Regex> = LazyLock::new(|| plain(r"(?i)\bsovereign(ty)?\b"));
static BANG: LazyLock<Fancy> = LazyLock::new(|| fancy(r"(?<![!=<>])!(?![=~])"));
static AI_POWERED: LazyLock<Regex> =
    LazyLock::new(|| plain(r"(?i)\bAI[ -](powered|driven|enabled)\b|\bpowered by AI\b"));
static WE: LazyLock<Fancy> = LazyLock::new(|| {
    fancy(r"\b[Ww]e('(re|ve|ll|d))?\b|\b[Oo]ur(s|selves)?\b|\b[Uu]s\b(?! \bknow\b)")
});
static EMOJI: LazyLock<Regex> = LazyLock::new(|| {
    plain(r"[\x{1F300}-\x{1FAFF}\x{2700}-\x{27BF}\x{2600}-\x{26FF}\x{1F000}-\x{1F0FF}\x{FE0F}]")
});
static HTML_TAG: LazyLock<Regex> = LazyLock::new(|| plain(r"<[^>]+>"));
static HTML_ENTITY: LazyLock<Fancy> = LazyLock::new(|| fancy(r"&(?!mdash;)[a-z]+;|&#(?!8212)\d+;"));
static HTML_EM_DASH: LazyLock<Regex> = LazyLock::new(|| plain(r"&mdash;|&#8212;"));
static ATTRIBUTE_TEXT: LazyLock<Regex> =
    LazyLock::new(|| plain(r#"\b(?:content|title|alt|aria-label|placeholder)="([^"]*)""#));
static WHITESPACE: LazyLock<Regex> = LazyLock::new(|| plain(r"\s+"));

struct ClaimBan {
    page: &'static str,
    pattern: Regex,
    claim: &'static str,
}

static SITE_CLAIM_BANS: LazyLock<Vec<ClaimBan>> = LazyLock::new(site_claim_bans);

fn site_claim_bans() -> Vec<ClaimBan> {
    let chat = r"(?i)not a chat server";
    let picker = r"(?i)(will |does |do )?not appear in the (model )?picker";
    let ban = |page, pattern, claim| ClaimBan {
        page,
        pattern: plain(pattern),
        claim,
    };
    let mut bans: Vec<ClaimBan> = DOCS_PAGES
        .iter()
        .map(|page| ban(page, chat, "the server answers chat"))
        .collect();
    bans.extend(
        DOCS_PAGES
            .iter()
            .map(|page| ban(page, picker, "the server appears in the model picker")),
    );
    bans.push(ban(
        "site/index.html",
        r"(?i)working,? in minutes",
        "the team layer is in testing, not working in minutes",
    ));
    bans.push(ban("site/features.html", chat, "the server answers chat"));
    bans.push(ban(
        "site/features.html",
        picker,
        "the server appears in the model picker",
    ));
    bans
}

type Hit = (String, usize, String);

#[derive(Clone, Copy)]
enum Language {
    Swift,
    Kotlin,
}

impl Language {
    fn interpolation(self) -> &'static Regex {
        match self {
            Language::Swift => &SWIFT_INTERPOLATION,
            Language::Kotlin => &KOTLIN_INTERPOLATION,
        }
    }
}

fn comment_starts(bytes: &[u8], index: usize) -> bool {
    bytes[index] == b'/' && matches!(bytes.get(index + 1), Some(b'/') | Some(b'*'))
}

fn line_literals(line: &str, interpolation: &Regex) -> Vec<String> {
    let bytes = line.as_bytes();
    let mut found = Vec::new();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'"' {
            let preceding = &line[..index];
            index += 1;
            let start = index;
            while index < bytes.len() && bytes[index] != b'"' {
                index += if bytes[index] == b'\\' { 2 } else { 1 };
            }
            if index >= bytes.len() {
                return found;
            }
            let text = interpolation
                .replace_all(&line[start..index], " ")
                .trim()
                .to_string();
            if !text.is_empty() && !TRANSLATOR_NOTE.is_match(preceding) {
                found.push(text);
            }
            index += 1;
            continue;
        }
        if comment_starts(bytes, index) {
            return found;
        }
        index += 1;
    }
    found
}

fn shipped(line: &str) -> &str {
    let bytes = line.as_bytes();
    (0..bytes.len())
        .find(|index| comment_starts(bytes, *index))
        .map_or(line, |index| &line[..index])
}

fn block_text(body: &[&str], interpolation: &Regex) -> String {
    let joined: Vec<&str> = body
        .iter()
        .map(|line| line.trim())
        .map(|line| line.strip_suffix('\\').unwrap_or(line))
        .collect();
    interpolation
        .replace_all(&joined.join(" "), " ")
        .trim()
        .to_string()
}

fn scan(lines: &[&str], interpolation: &Regex) -> Vec<(usize, String)> {
    let mut found = Vec::new();
    let mut index = 0;
    while index < lines.len() {
        let number = index + 1;
        if shipped(lines[index]).trim_end().ends_with("\"\"\"") {
            let exempt = index > 0 && NOT_COPY_PRAGMA.is_match(lines[index - 1]);
            index += 1;
            let begin = index;
            while index < lines.len() && !shipped(lines[index]).trim().starts_with("\"\"\"") {
                index += 1;
            }
            let text = block_text(&lines[begin..index], interpolation);
            index += 1;
            if !exempt && !text.is_empty() {
                found.push((number, text));
            }
            continue;
        }
        found.extend(
            line_literals(lines[index], interpolation)
                .into_iter()
                .map(|text| (number, text)),
        );
        index += 1;
    }
    found
}

fn is_prose(text: &str) -> bool {
    text.split_whitespace().count() >= PROSE_MIN_WORDS
}

fn is_company_voice(text: &str) -> bool {
    is_prose(text) && hit(&WE, text)
}

fn ui_copy(literal: &str, slot: &str) -> Option<String> {
    let text = KOTLIN_INTERPOLATION
        .replace_all(literal, " ")
        .trim()
        .to_string();
    if !LETTER.is_match(&text) || (slot.starts_with("label") && DEBUG_LABEL.is_match(&text)) {
        return None;
    }
    Some(text)
}

fn last_word(text: &str) -> &str {
    text.split_whitespace().last().unwrap_or("")
}

fn ui_literal_hits(lines: &[&str]) -> Vec<(usize, String)> {
    let mut hits = Vec::new();
    let mut previous = String::new();
    for (index, raw) in lines.iter().enumerate() {
        let line = shipped(raw);
        let exempt = index > 0 && NOT_COPY_PRAGMA.is_match(lines[index - 1]);
        if !exempt && !UI_ANIMATION.is_match(line) {
            for found in UI_SLOT.captures_iter(line) {
                let slot = line[found.get(0).expect("a match").start()..].trim_start();
                hits.extend(ui_copy(&found[1], slot).map(|text| (index + 1, text)));
            }
            if UI_SLOT_OPENER.is_match(&previous) {
                if let Some(bare) = UI_BARE_LITERAL.captures(line) {
                    hits.extend(
                        ui_copy(&bare[1], last_word(&previous)).map(|text| (index + 1, text)),
                    );
                }
            }
        }
        previous = line.trim_end().to_string();
    }
    hits
}

fn apple_plain_copy(tree: &Tree) -> Result<Vec<Hit>, String> {
    let mut sources = Vec::new();
    for relative in tracked(tree, ".swift")? {
        if APPLE_SWIFTUI
            .iter()
            .any(|prefix| relative.starts_with(prefix))
        {
            let text = read_text(&tree.path(&relative))?;
            sources.push((relative, text));
        }
    }
    let names = apple_copy::localizing_names(
        &sources
            .iter()
            .map(|(_, text)| text.as_str())
            .collect::<Vec<_>>(),
    );
    Ok(sources
        .iter()
        .flat_map(|(relative, source)| {
            apple_copy::plain_copy(source, &names)
                .into_iter()
                .map(|(number, text)| (relative.clone(), number, text))
        })
        .collect())
}

fn is_android_ui(relative: &str) -> bool {
    relative.starts_with("android/") && relative.contains("/ui/") && relative.ends_with(".kt")
}

fn source_files(tree: &Tree) -> Result<Vec<(String, Language)>, String> {
    let mut files: Vec<(String, Language)> = tracked(tree, ".swift")?
        .into_iter()
        .map(|relative| (relative, Language::Swift))
        .collect();
    files.extend(
        tracked(tree, ".kt")?
            .into_iter()
            .map(|relative| (relative, Language::Kotlin)),
    );
    Ok(files)
}

fn android_strings(root: &Path) -> Result<Vec<Hit>, String> {
    let mut found = Vec::new();
    for directory in ANDROID_RESOURCES {
        for path in files_under(&root.join(directory), &|name| name == "strings.xml") {
            let body = read_text(&path)?;
            for string in ANDROID_STRING.captures_iter(&body) {
                let text = ANDROID_NOISE
                    .replace_all(&string[1], " ")
                    .trim()
                    .to_string();
                if !text.is_empty() {
                    found.push((
                        relative(root, &path),
                        line_at(&body, string.get(0).expect("a match").start()),
                        text,
                    ));
                }
            }
        }
    }
    Ok(found)
}

fn resource_modules(root: &Path) -> Result<HashMap<String, &'static str>, String> {
    let mut homes = HashMap::new();
    for module in ["app", "core"] {
        let catalog = root.join(format!("android/{module}/src/main/res/values/strings.xml"));
        if !catalog.is_file() {
            continue;
        }
        let text = read_text(&catalog)?;
        for found in RESOURCE_DEFINITION.captures_iter(&text) {
            homes.insert(found[1].to_string(), module);
        }
    }
    Ok(homes)
}

fn defines_copy(value: &str) -> bool {
    let value = value.trim();
    value.starts_with('"') || (value.starts_with("String(") && value.contains("localized:"))
}

fn window(body: &str, from: usize, count: usize) -> &str {
    &body[from..chars_after(body, from, count)]
}

fn message_value(text: &str) -> Option<String> {
    MESSAGE_VALUE
        .exact
        .captures(text)
        .ok()
        .flatten()
        .and_then(|found| found.get(1).map(|value| value.as_str().to_string()))
}

fn indirect_resource(body: &str, value: &str) -> Option<String> {
    let name = CALL_NAME.captures(value.trim())?[1].to_string();
    let definition = plain(&format!(r"(?:fun|func)\s+{}\b", regex::escape(&name))).find(body)?;
    let reach = &body[definition.start()..chars_after(body, definition.end(), 600)];
    RESOURCE_NAME
        .captures(reach)
        .map(|found| found[1].to_string())
}

fn persisted_copy_sinks(body: &str) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for definition in SINK_DEFINITION.captures_iter(body) {
        let parameters: Vec<&str> = PARAMETER_NAME
            .captures_iter(&definition[2])
            .map(|it| it.get(1).expect("a name").as_str())
            .collect();
        if parameters.is_empty() {
            continue;
        }
        let reach = window(body, definition.get(0).expect("a match").end(), 800);
        let builds_from_parameter = SESSION_ERROR.find_iter(reach).any(|call| {
            message_value(window(reach, call.end(), 400))
                .is_some_and(|value| parameters.contains(&value.trim().trim_end_matches(',')))
        });
        if builds_from_parameter {
            names.insert(definition[1].to_string());
        }
    }
    names
}

fn first_candidate(reach: &str) -> Option<String> {
    let arguments = reach.split(')').next().unwrap_or("");
    arguments
        .split(',')
        .find(|part| defines_copy(part) || RESOURCE_NAME.is_match(part))
        .map(str::to_string)
}

fn persisted_hit(body: &str, value: &str, homes: &HashMap<String, &str>) -> Option<String> {
    if defines_copy(value) {
        return Some(first_chars(&joined_words(value), 96).to_string());
    }
    let name = RESOURCE_NAME
        .captures(value)
        .map(|found| found[1].to_string())
        .or_else(|| indirect_resource(body, value))?;
    (homes.get(&name) == Some(&"app"))
        .then(|| format!("R.string.{name} is defined in :app, not :core"))
}

fn call_starts(body: &str) -> Vec<(usize, usize)> {
    let mut anchors: Vec<Regex> = vec![SESSION_ERROR.clone()];
    anchors.extend(
        persisted_copy_sinks(body)
            .iter()
            .map(|sink| plain(&format!(r"\b{}\s*\(", regex::escape(sink)))),
    );
    anchors
        .iter()
        .flat_map(|anchor| {
            anchor
                .find_iter(body)
                .map(|call| (call.start(), call.end()))
        })
        .collect()
}

fn persisted_copy_offenders(tree: &Tree) -> Result<Vec<Hit>, String> {
    let homes = resource_modules(&tree.root)?;
    let mut hits = Vec::new();
    for (relative, _) in source_files(tree)? {
        if PERSISTED_COPY_HOMES
            .iter()
            .any(|home| relative.starts_with(home))
        {
            continue;
        }
        let body = read_text(&tree.path(&relative))?;
        for (start, end) in call_starts(&body) {
            let reach = window(&body, end, 600);
            let Some(value) = message_value(reach).or_else(|| first_candidate(reach)) else {
                continue;
            };
            if let Some(text) = persisted_hit(&body, &value, &homes) {
                hits.push((relative.clone(), line_at(&body, start), text));
            }
        }
    }
    Ok(hits)
}

fn is_enterprise_surface(relative: &str) -> bool {
    ENTERPRISE_SURFACES.contains(&relative.replace('\\', "/").as_str())
}

fn html_files(root: &Path) -> Vec<std::path::PathBuf> {
    SITE_BASES
        .iter()
        .flat_map(|base| files_under(&root.join(base), &|name| name.ends_with(".html")))
        .collect()
}

fn visible_text(line: &str) -> String {
    let text = HTML_TAG.replace_all(line, " ");
    let text = HTML_EM_DASH.replace_all(&text, "\u{2014}");
    HTML_ENTITY.exact.replace_all(&text, " ").trim().to_string()
}

fn site_copy(root: &Path) -> Result<Vec<Hit>, String> {
    let mut found = Vec::new();
    for path in html_files(root) {
        let body = read_text(&path)?;
        for (index, line) in body.split('\n').enumerate() {
            let text = visible_text(line);
            if !text.is_empty() {
                found.push((relative(root, &path), index + 1, text));
            }
        }
    }
    Ok(found)
}

fn store_copy(root: &Path) -> Result<Vec<Hit>, String> {
    let mut found = Vec::new();
    for path in files_under(&root.join("store"), &|name| name.ends_with(".txt")) {
        let body = read_text(&path)?;
        for (index, line) in split_lines(&body).into_iter().enumerate() {
            if !line.trim().is_empty() {
                found.push((relative(root, &path), index + 1, line.to_string()));
            }
        }
    }
    Ok(found)
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum AttributeRule {
    Shell,
    EmDash,
}

fn site_attribute_hits(text: &str) -> Vec<(usize, AttributeRule, String)> {
    let mut hits = Vec::new();
    for (index, raw) in text.split('\n').enumerate() {
        for found in ATTRIBUTE_TEXT.captures_iter(raw) {
            let value = &found[1];
            if is_prose(value) && SHELL.is_match(value) {
                hits.push((index + 1, AttributeRule::Shell, value.to_string()));
            }
            if value.contains(EM_DASH) || HTML_EM_DASH.is_match(value) {
                hits.push((index + 1, AttributeRule::EmDash, value.to_string()));
            }
        }
    }
    hits
}

fn sovereign_hits_in(body: &str) -> Vec<(usize, String)> {
    body.split('\n')
        .enumerate()
        .filter(|(_, raw)| SOVEREIGN.is_match(raw))
        .map(|(index, raw)| (index + 1, raw.trim().to_string()))
        .collect()
}

fn site_claim_offenders(relative: &str, text: &str) -> Vec<(usize, &'static str)> {
    let normalized = WHITESPACE.replace_all(text, " ");
    SITE_CLAIM_BANS
        .iter()
        .filter(|ban| ban.page == relative && ban.pattern.is_match(&normalized))
        .map(|ban| (0, ban.claim))
        .collect()
}

fn site_claim_hits(root: &Path) -> Result<Vec<Hit>, String> {
    let mut pages: Vec<&str> = Vec::new();
    for ban in SITE_CLAIM_BANS.iter() {
        if !pages.contains(&ban.page) {
            pages.push(ban.page);
        }
    }
    let mut hits = Vec::new();
    for page in pages {
        let path = root.join(page);
        if !path.exists() {
            continue;
        }
        let text = read_text(&path)?;
        for (number, claim) in site_claim_offenders(page, &text) {
            hits.push((
                page.to_string(),
                number,
                format!("retired claim reasserted: {claim}"),
            ));
        }
    }
    Ok(hits)
}

#[derive(Default)]
struct Hits {
    em_dash: Vec<Hit>,
    shell: Vec<Hit>,
    bang: Vec<Hit>,
    ai_powered: Vec<Hit>,
    we: Vec<Hit>,
    emoji: Vec<Hit>,
    competitor: Vec<Hit>,
    sovereign: Vec<Hit>,
    ui_literal: Vec<Hit>,
}

impl Hits {
    fn check(&mut self, relative: &str, number: usize, text: &str) {
        let entry = || (relative.to_string(), number, text.to_string());
        if text.contains(EM_DASH) {
            self.em_dash.push(entry());
        }
        if is_prose(text) && SHELL.is_match(text) {
            self.shell.push(entry());
        }
        if !is_prose(text) {
            return;
        }
        if hit(&BANG, text) {
            self.bang.push(entry());
        }
        if AI_POWERED.is_match(text) {
            self.ai_powered.push(entry());
        }
        if is_company_voice(text) {
            self.we.push(entry());
        }
        if EMOJI.is_match(text) {
            self.emoji.push(entry());
        }
    }

    fn check_competitor(&mut self, relative: &str, number: usize, raw: &str) {
        if COMPETITOR.is_match(raw) {
            self.competitor
                .push((relative.to_string(), number, raw.trim().to_string()));
        }
    }

    fn check_sovereign(&mut self, relative: &str, number: usize, text: &str) {
        if SOVEREIGN.is_match(text) {
            self.sovereign
                .push((relative.to_string(), number, text.to_string()));
        }
    }

    fn read_sources(&mut self, tree: &Tree) -> Result<(), String> {
        for (relative, language) in source_files(tree)? {
            let body = read_text(&tree.path(&relative))?;
            let lines = split_lines(&body);
            for (number, text) in scan(&lines, language.interpolation()) {
                self.check(&relative, number, &text);
                self.check_sovereign(&relative, number, &text);
            }
            if is_android_ui(&relative) {
                self.ui_literal.extend(
                    ui_literal_hits(&lines)
                        .into_iter()
                        .map(|(number, text)| (relative.clone(), number, text)),
                );
            }
        }
        Ok(())
    }

    fn read_android_strings(&mut self, root: &Path) -> Result<(), String> {
        for (relative, number, text) in android_strings(root)? {
            self.check(&relative, number, &text);
            self.check_sovereign(&relative, number, &text);
        }
        Ok(())
    }

    fn read_site_markup(&mut self, root: &Path) -> Result<(), String> {
        for path in html_files(root) {
            let relative = relative(root, &path);
            let body = read_text(&path)?;
            for (index, raw) in body.split('\n').enumerate() {
                self.check_competitor(&relative, index + 1, raw);
            }
            if !is_enterprise_surface(&relative) {
                self.sovereign.extend(
                    sovereign_hits_in(&body)
                        .into_iter()
                        .map(|(number, value)| (relative.clone(), number, value)),
                );
            }
            for (number, rule, value) in site_attribute_hits(&body) {
                let target = match rule {
                    AttributeRule::Shell => &mut self.shell,
                    AttributeRule::EmDash => &mut self.em_dash,
                };
                target.push((relative.clone(), number, value));
            }
        }
        Ok(())
    }

    fn read_store(&mut self, root: &Path) -> Result<(), String> {
        for (relative, number, text) in store_copy(root)? {
            self.check(&relative, number, &text);
            self.check_competitor(&relative, number, &text);
            self.check_sovereign(&relative, number, &text);
        }
        Ok(())
    }
}

struct Section {
    title: &'static str,
    rule: &'static str,
    fix: &'static str,
}

const EM_DASH_SECTION: Section = Section {
    title: "em dashes in user-visible strings",
    rule: "Em dashes are not allowed in user-visible strings.",
    fix: "Replace each with a period, a colon or a comma.",
};
const SHELL_SECTION: Section = Section {
    title: "\"shell\" in shipped copy",
    rule: "The word \"shell\" appears nowhere in shipped copy.",
    fix: "Name the thing the user sees, not the mechanism.",
};
const PERSISTED_SECTION: Section = Section {
    title: "persisted error copy defined outside the wire module",
    rule: "SessionError.message is stored in the log and read by every client, so its copy belongs in WhelkKit or android/core.",
    fix: "Move the sentence into the wire module and call it from here, so one catalog holds it and a translator cannot fork the record.",
};
const BANG_SECTION: Section = Section {
    title: "exclamation marks in user-visible strings",
    rule: "No exclamation marks. The subject is the record, never excitement.",
    fix: "Use a period.",
};
const AI_POWERED_SECTION: Section = Section {
    title: "\"AI-powered\" and its relatives in user-visible strings",
    rule: "The copy does not say \"AI-powered\".",
    fix: "Say what the thing does.",
};
const WE_SECTION: Section = Section {
    title: "\"we\" in user-visible strings",
    rule: "The copy has no \"we\": there is no company voice in this app, only the record and the user.",
    fix: "Rewrite with the record or the user as the subject.",
};
const COMPETITOR_SECTION: Section = Section {
    title: "a competitor named in user-visible strings",
    rule: "The copy never names Claude or ChatGPT: say \"a cloud AI app\" instead, which is the form RD-465 established on 2026-08-02.",
    fix: "Describe the category, not the product. Naming a fact about where a prompt goes is different and belongs on the privacy page.",
};
const EMOJI_SECTION: Section = Section {
    title: "emoji in user-visible strings",
    rule: "No emoji anywhere a user reads.",
    fix: "Use a word, or an SF Symbol where an icon is wanted.",
};
const UI_LITERAL_SECTION: Section = Section {
    title: "hardcoded copy in an Android ui text slot",
    rule: "Every shipped language carries every string, so a literal handed to Text, text, label, title, placeholder or contentDescription under android ui is an English sentence in a translated build (RD-942).",
    fix: "Move it into strings.xml with its seven translations and call stringResource. A literal that is not copy, an example address or an environment variable name, takes `// lint-copy: not-user-facing` on the line above.",
};
const APPLE_PLAIN_SECTION: Section = Section {
    title: "plain String copy in the Apple app",
    rule: "Every shipped language carries every string, so a sentence that reaches the screen as a plain String is English in a translated build. Xcode extracts no catalog key for it (WHK-1412).",
    fix: "Write String(localized:comment:) at the literal, or type the property or parameter LocalizedStringKey. A literal that is not copy, a command, a prompt for a model or a product name, takes `// lint-copy: not-user-facing` on the line above.",
};
const SOVEREIGN_SECTION: Section = Section {
    title: "sovereign-AI framing on a consumer surface",
    rule: "The \"sovereign\" vocabulary is enterprise register, never consumer copy (Brand & Naming, RD-813), and any public use needs DG proof.",
    fix: "Say what the reader keeps: the record stays on the device, and Whelk runs no service. Reserve the sovereign framing for an enterprise surface once the Enterprise motion lands.",
};
const SITE_CLAIM_SECTION: Section = Section {
    title: "a site page reasserting a claim the site retired",
    rule: "index.html and docs.html hold one claim: a Whelk Server answers chat and appears in the model picker, and the team layer ships in testing (RD-910, RD-916).",
    fix: "Say the reconciled claim. The server answers chat and drives agents, and the team layer is in testing, not working in minutes.",
};

fn write_section(lines: &mut Vec<String>, section: &Section, hits: &[Hit]) {
    lines.push(format!("==> {}: {} found", section.title, hits.len()));
    if hits.is_empty() {
        return;
    }
    lines.extend(
        hits.iter()
            .map(|(path, number, text)| format!("  {path}:{number}: {text}")),
    );
    lines.push(String::new());
    lines.push(format!("  {} (AGENTS.md, Voice and copy)", section.rule));
    lines.push(format!("  {}", section.fix));
    lines.push(String::new());
}

fn report(tree: &Tree) -> Result<Outcome, String> {
    let root = tree.root.as_path();
    let apple_plain = apple_plain_copy(tree)?;
    let site_claims = site_claim_hits(root)?;
    let mut hits = Hits::default();
    hits.read_sources(tree)?;
    hits.read_android_strings(root)?;
    hits.read_site_markup(root)?;
    for (relative, number, text) in site_copy(root)? {
        hits.check(&relative, number, &text);
    }
    hits.read_store(root)?;
    let persisted = persisted_copy_offenders(tree)?;
    let sections: [(&Section, &[Hit]); 12] = [
        (&EM_DASH_SECTION, &hits.em_dash),
        (&SHELL_SECTION, &hits.shell),
        (&PERSISTED_SECTION, &persisted),
        (&BANG_SECTION, &hits.bang),
        (&AI_POWERED_SECTION, &hits.ai_powered),
        (&WE_SECTION, &hits.we),
        (&COMPETITOR_SECTION, &hits.competitor),
        (&EMOJI_SECTION, &hits.emoji),
        (&UI_LITERAL_SECTION, &hits.ui_literal),
        (&APPLE_PLAIN_SECTION, &apple_plain),
        (&SOVEREIGN_SECTION, &hits.sovereign),
        (&SITE_CLAIM_SECTION, &site_claims),
    ];
    let mut lines = Vec::new();
    for (section, found) in sections {
        write_section(&mut lines, section, found);
    }
    if sections.iter().any(|(_, found)| !found.is_empty()) {
        return Ok(Outcome::fail(lines));
    }
    lines.push("Copy lint clean.".to_string());
    Ok(Outcome::pass(lines))
}

pub fn voice_findings(text: &str) -> Vec<(usize, &'static str, String)> {
    let mut found = Vec::new();
    for (index, line) in text.lines().enumerate() {
        let number = index + 1;
        let stripped = line.trim().trim_start_matches(['#', '-', '*', ' ']).trim();
        if stripped.is_empty() {
            continue;
        }
        let mut note = |rule: &'static str| found.push((number, rule, line.to_string()));
        if line.contains(EM_DASH) {
            note("em dash");
        }
        if COMPETITOR.is_match(stripped) {
            note("a competitor named");
        }
        if SOVEREIGN.is_match(stripped) {
            note("the sovereign framing");
        }
        if !is_prose(stripped) {
            continue;
        }
        if SHELL.is_match(stripped) {
            note("the word shell");
        }
        if hit(&BANG, stripped) {
            note("exclamation mark");
        }
        if AI_POWERED.is_match(stripped) {
            note("AI-powered");
        }
        if hit(&WE, stripped) {
            note("we, our or us");
        }
        if EMOJI.is_match(stripped) {
            note("emoji");
        }
    }
    found
}

fn print_voice(path: &str) -> Outcome {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) => {
            return Outcome::refuse(vec![format!(
                "{path} cannot be read: {error}. Pass the draft file to xtask lint-copy --voice."
            )])
        }
    };
    let rows: Vec<serde_json::Value> = voice_findings(&text)
        .into_iter()
        .map(|(number, rule, line)| serde_json::json!([number, rule, line]))
        .collect();
    Outcome::pass(vec![serde_json::Value::Array(rows).to_string()])
}

pub fn run(tree: &Tree, args: &[String]) -> Outcome {
    if let Some(at) = args.iter().position(|arg| arg == "--voice") {
        return match args.get(at + 1) {
            Some(path) => print_voice(path),
            None => Outcome::usage(
                "xtask lint-copy --voice takes the path of a draft file.".to_string(),
            ),
        };
    }
    match report(tree) {
        Ok(outcome) => outcome,
        Err(problem) => Outcome::fail(vec![format!("::error::lint-copy: {problem}")]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn failures<T>(cases: &[T], wrong: impl Fn(&T) -> Option<String>) -> Vec<String> {
        cases.iter().filter_map(wrong).collect()
    }

    #[test]
    fn release_note_voice_cases() {
        let cases = [
            (
                "A clean note passes",
                "The record now keeps the end of a meeting.",
                0,
            ),
            (
                "An em dash is caught",
                "The record keeps it \u{2014} every time.",
                1,
            ),
            ("A we is caught", "We fixed the streaming path for you.", 1),
            ("An our is caught", "Our hub now retries a dropped turn.", 1),
            ("A bang is caught", "Streaming is faster now!", 1),
            (
                "AI-powered is caught",
                "An AI-powered summary of the meeting.",
                1,
            ),
            (
                "The word shell is caught",
                "The shell tool now asks before it runs.",
                1,
            ),
            (
                "An emoji is caught",
                "Meetings now record on Android \u{1F389}",
                1,
            ),
            (
                "A competitor is caught",
                "The record now beats ChatGPT on speed.",
                1,
            ),
            ("A competitor in a heading is caught too", "## Claude", 1),
            (
                "The sovereign framing is caught",
                "Whelk is now sovereign AI.",
                1,
            ),
            ("Sovereign in a heading is caught too", "## Sovereignty", 1),
            ("A heading is not prose", "## Android", 0),
            ("A short label is not prose", "- Hub", 0),
            (
                "A hyphen is not an em dash",
                "The re-arm is bounded now.",
                0,
            ),
            (
                "A version number survives",
                "Whelk Server 0.2.1 keeps a turn alive.",
                0,
            ),
            (
                "!= is an operator, not punctuation",
                "A count that != zero is shown.",
                0,
            ),
        ];
        for (name, text, expected) in cases {
            assert_eq!(voice_findings(text).len(), expected, "{name}: {text}");
        }
        let lines: Vec<usize> =
            voice_findings("## Apple\n\nThe record is kept.\nWe made it faster \u{2014} a lot.\n")
                .into_iter()
                .map(|(number, _, _)| number)
                .collect();
        assert_eq!(lines, [4, 4], "a multi-line draft names line 4 twice");
    }

    #[test]
    fn company_voice_cases() {
        let cases = [
            ("loud on we", "We built this thing.", true),
            ("loud on a contraction", "We're shipping it today.", true),
            ("loud on our", "This is our own record.", true),
            (
                "loud on ours",
                "Vendor the originals, and delete ours.",
                true,
            ),
            (
                "loud on ourselves",
                "We wrote it ourselves, from scratch.",
                true,
            ),
            ("loud on us", "Send the file to us.", true),
            ("quiet on hours", "The run takes three hours.", false),
            ("quiet on yours", "The record stays yours alone.", false),
            ("quiet on week", "The build runs every week.", false),
            ("quiet on web", "Point it at a web endpoint.", false),
            (
                "quiet on the record voice",
                "The log holds the answer.",
                false,
            ),
        ];
        let wrong = failures(&cases, |(name, line, fire)| {
            (is_company_voice(line) != *fire).then(|| name.to_string())
        });
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    #[test]
    fn store_listing_cases() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let listing = dir.path().join("store/app-store/en-US/description.txt");
        std::fs::create_dir_all(listing.parent().expect("a parent")).expect("the store directory");
        std::fs::write(
            &listing,
            "Fast \u{2014} and private.\n\nThe record stays yours.\n",
        )
        .expect("the listing");
        let read = store_copy(dir.path()).expect("the listing reads");
        let cases = [
            (
                "a nested store listing is read",
                read.iter()
                    .any(|(relative, _, _)| relative == "store/app-store/en-US/description.txt"),
            ),
            (
                "a store line keeps its line number",
                read.iter()
                    .any(|(_, number, text)| *number == 1 && text == "Fast \u{2014} and private."),
            ),
            (
                "a blank store line is skipped",
                read.iter().all(|(_, _, text)| !text.trim().is_empty()),
            ),
            (
                "an em dash in a store line reaches the rule",
                read.iter().any(|(_, _, text)| text.contains(EM_DASH)),
            ),
        ];
        let wrong = failures(&cases, |(name, ok)| (!ok).then(|| name.to_string()));
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    #[test]
    fn site_claim_cases() {
        let cases = [
            (
                "docs denying chat fires",
                "site/docs.html",
                "Whelk Server is a Work backend, not a chat server.",
                true,
            ),
            (
                "docs denying the picker fires",
                "site/docs.html",
                "It will not appear in the model picker.",
                true,
            ),
            (
                "docs denying the picker across a line break fires",
                "site/docs.html",
                "It will not\nappear in the model\npicker.",
                true,
            ),
            (
                "index over-promising minutes fires",
                "site/index.html",
                "one binary you install, and a team that is working in minutes.",
                true,
            ),
            (
                "the reconciled chat claim stays quiet",
                "site/docs.html",
                "Whelk Server can answer your chat turns as well as drive your agents.",
                false,
            ),
            (
                "the reconciled team claim stays quiet",
                "site/index.html",
                "on it the same day. The team layer is in testing.",
                false,
            ),
        ];
        let wrong = failures(&cases, |(name, relative, line, fire)| {
            (site_claim_offenders(relative, line).is_empty() == *fire).then(|| name.to_string())
        });
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    type AttributeCase = (&'static str, &'static str, Vec<(usize, AttributeRule)>);

    #[test]
    fn attribute_scan_cases() {
        use AttributeRule::{EmDash, Shell};
        let cases: [AttributeCase; 8] = [
            (
                "shell in a prose content attribute",
                "<meta name=\"description\" content=\"scriptable from the shell today\">",
                vec![(1, Shell)],
            ),
            (
                "one-word shell attribute stays quiet, the is_prose guard",
                "<meta name=\"description\" content=\"shell\">",
                vec![],
            ),
            (
                "shell only as a substring stays quiet, the word boundary",
                "<meta name=\"description\" content=\"open the nutshell overview\">",
                vec![],
            ),
            (
                "em dash entity in a content attribute",
                "<meta property=\"og:title\" content=\"one &mdash; two\">",
                vec![(1, EmDash)],
            ),
            (
                "literal em dash in a title attribute",
                "<a title=\"one \u{2014} two\">x</a>",
                vec![(1, EmDash)],
            ),
            (
                "clean attribute stays quiet",
                "<meta name=\"description\" content=\"scriptable from the command line\">",
                vec![],
            ),
            (
                "shell in an unscanned attribute stays quiet",
                "<a href=\"/shell-access\">read the shell guide</a>",
                vec![],
            ),
            (
                "shell in a language fence label stays quiet",
                "<code class=\"language-shell\">ls</code>",
                vec![],
            ),
        ];
        let wrong = failures(&cases, |(name, html, expected)| {
            let got: Vec<(usize, AttributeRule)> = site_attribute_hits(html)
                .into_iter()
                .map(|(number, rule, _)| (number, rule))
                .collect();
            (got != *expected).then(|| format!("{name}: got {got:?}"))
        });
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    #[test]
    fn sovereign_cases() {
        let cases: [(&str, &str, Vec<usize>); 6] = [
            (
                "loud on the framing in prose",
                "<p>Whelk is sovereign AI for the enterprise.</p>",
                vec![1],
            ),
            (
                "loud on the word in an og:title attribute",
                "<meta property=\"og:title\" content=\"Sovereign AI\">",
                vec![1],
            ),
            (
                "loud on a one-word header cell",
                "<th>Sovereignty</th>",
                vec![1],
            ),
            ("loud regardless of case", "<span>SOVEREIGN</span>", vec![1]),
            (
                "quiet on unrelated prose",
                "<p>Your record stays on the device.</p>",
                vec![],
            ),
            (
                "quiet on a substring, the word boundary",
                "<p>the sovereigns of old ruled here</p>",
                vec![],
            ),
        ];
        let wrong = failures(&cases, |(name, html, expected)| {
            let got: Vec<usize> = sovereign_hits_in(html)
                .into_iter()
                .map(|(number, _)| number)
                .collect();
            (got != *expected).then(|| format!("{name}: got {got:?}"))
        });
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    #[test]
    fn enterprise_exemption_cases() {
        let cases = [
            ("enterprise.html is exempt", "site/enterprise.html", true),
            ("government.html is exempt", "site/government.html", true),
            (
                "the consumer landing page is held",
                "site/index.html",
                false,
            ),
            (
                "an app string is held",
                "WhelkKit/Sources/WhelkKit/Foo.swift",
                false,
            ),
            (
                "a release note is held",
                "release-notes/changelog.html",
                false,
            ),
        ];
        let wrong = failures(&cases, |(name, path, exempt)| {
            (is_enterprise_surface(path) != *exempt).then(|| name.to_string())
        });
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    #[test]
    fn apple_plain_copy_cases() {
        let cases = [
            ("a Text literal is a catalog key", "Text(\"Open the log\")", 0),
            ("an assignment of a sentence fires", "notice = \"The log could not be read.\"", 1),
            (
                "String(localized:) is quiet",
                "notice = String(localized: \"The log could not be read.\", comment: \"c\")",
                0,
            ),
            ("a fallback after ?? fires", "Text(said ?? \"Is it still reachable?\")", 1),
            ("a ternary of two literals is quiet", "Text(on ? \"Turn it off\" : \"Turn it on\")", 0),
            ("a ternary with a String branch fires", "Text(name.isEmpty ? \"New Preset\" : name)", 1),
            ("a modifier ternary with a String branch fires", ".accessibilityLabel(on ? \"New chat\" : Self.label)", 1),
            (
                "a LocalizedStringKey property is quiet",
                "var title: LocalizedStringKey {\n  switch rung {\n  case .all: \"Every action\"\n  }\n}",
                0,
            ),
            ("a String property fires", "var title: String {\n  switch rung {\n  case .all: \"Every action\"\n  }\n}", 1),
            ("a helper that takes a key is quiet", "func info(_ title: LocalizedStringKey) {}\ninfo(\"No server yet\")", 0),
            ("a helper that takes a String fires", "func info(_ title: String) {}\ninfo(\"No server yet\")", 1),
            (
                "a memberwise key label is quiet",
                "struct Row {\n  let title: LocalizedStringKey\n}\nRow(title: \"Open the log\")",
                0,
            ),
            (
                "the same label on another type fires",
                "struct Row {\n  let title: LocalizedStringKey\n}\nRequest(title: \"Open the log\")",
                1,
            ),
            (
                "a literal joined into a sentence fires",
                "String(localized: \"Waiting for \\(model ?? \"the model\")\u{2026}\", comment: \"c\")",
                1,
            ),
            ("the pragma exempts the next line", "// lint-copy: not-user-facing\nlet command = \"exec pi --mode rpc\"", 0),
            ("DEBUG code is not shipped", "#if DEBUG\n  let title = \"Seeded work session\"\n#endif", 0),
            ("a diagnostic is not shown", "fatalError(\"the row could not be written\")", 0),
            ("verbatim is a written opt-out", "Text(verbatim: \"Private by Whelk\")", 0),
            ("a symbol name is not copy", "Image(systemName: \"square.and.pencil\")", 0),
            ("an interpolated identifier is not copy", ".accessibilityIdentifier(\"setup-hub-\\(choice)-choice\")", 0),
        ];
        let wrong = failures(&cases, |(name, swift, expected)| {
            let names = apple_copy::localizing_names(&[swift]);
            let got = apple_copy::plain_copy(swift, &names).len();
            (got != *expected).then(|| format!("{name}: expected {expected}, got {got}"))
        });
        assert!(wrong.is_empty(), "{wrong:#?}");
    }
}
