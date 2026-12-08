use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;

use super::html::{self, Event};
use super::text::{
    fancy, first_chars, hit, line_number, line_starts, plain, py_split, py_strip, read_text,
    split_lines, Fancy,
};
use super::Outcome;
use crate::tree::Tree;

const FILL_BUDGET: usize = 1;
const PAGE_ROOTS: [&str; 3] = ["site", "site/docs", "release-notes"];
const ILLUSTRATIONS: [&str; 2] = ["light", "dark"];
const STYLESHEET: &str = "site/whelk.css";
const TOKENS: &str = "design/tokens.json";
const GENERATED_PAGES: [(&str, &str); 2] = [
    ("site/protocol.html", "xtask build-docs-tech"),
    ("site/docs/search.html", "xtask build-docs-site"),
];
const BACKGROUND_PROPERTIES: [&str; 2] = ["background", "background-color"];
const INTERACTION_STATES: [&str; 5] = [
    ":hover",
    ":focus",
    ":focus-visible",
    ":focus-within",
    ":active",
];
const TOKEN_BLOCKS: [&str; 1] = [":root"];
const MONO_EXEMPT_TAGS: [&str; 6] = ["code", "pre", "kbd", "samp", "script", "style"];
const VOID_TAGS: [&str; 13] = [
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "source", "track",
    "wbr",
];
const CLOSES_P: [&str; 25] = [
    "address",
    "article",
    "aside",
    "blockquote",
    "div",
    "dl",
    "figure",
    "footer",
    "form",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "header",
    "hr",
    "main",
    "nav",
    "ol",
    "p",
    "pre",
    "section",
    "table",
    "ul",
];
const PROSE_WORDS: usize = 3;

static COMMENT: LazyLock<Regex> = LazyLock::new(|| plain(r"(?s)/\*.*?\*/"));
static AT_STATEMENT: LazyLock<Regex> = LazyLock::new(|| plain(r"@[a-zA-Z-]+[^{};]*;"));
static RULE: LazyLock<Regex> = LazyLock::new(|| plain(r"([^{}]+)\{([^{}]*)\}"));
static CLASS_ONLY: LazyLock<Regex> = LazyLock::new(|| plain(r"^(\.[A-Za-z0-9_-]+)+$"));
static CLASS_ATTRIBUTE: LazyLock<Regex> = LazyLock::new(|| plain(r#"class\s*=\s*"([^"]*)""#));
static STYLE_ATTRIBUTE: LazyLock<Regex> =
    LazyLock::new(|| plain(r#"style\s*=\s*(?:"([^"]*)"|'([^']*)')"#));
static TWO_PIXELS: LazyLock<Regex> = LazyLock::new(|| plain(r"(^|\s)2px(\s|$)"));
static LITERAL: LazyLock<Regex> =
    LazyLock::new(|| plain(r"#[0-9a-fA-F]{3,8}\b|\b(rgba?|hsla?)\s*\("));
static GRADIENT: LazyLock<Regex> =
    LazyLock::new(|| plain(r"\b(linear|radial|conic)-gradient\s*\("));
static SHADOW: LazyLock<Fancy> =
    LazyLock::new(|| fancy(r"\b((box|text)-shadow\s*:(?!\s*none\b)|drop-shadow\s*\()"));
static COMPOUND: LazyLock<Regex> = LazyLock::new(|| {
    plain(
        r"^(?:(?P<tag>\*|[a-z][a-z0-9]*)?(?P<rest>(?:\.[\w-]+|::?[\w-]+(?:\([^)]*\))?|\[[^\]]*\]|#[\w-]+)*))$",
    )
});
static CLASS_IN_COMPOUND: LazyLock<Regex> = LazyLock::new(|| plain(r"\.([\w-]+)"));
static PSEUDO_CLASS: LazyLock<Fancy> = LazyLock::new(|| fancy(r"(?<!:):(?!:)[\w-]+"));
static BEFORE_AFTER: LazyLock<Fancy> = LazyLock::new(|| fancy(r"(?<!:):(before|after)\b"));
static PSEUDO_ELEMENT: LazyLock<Regex> = LazyLock::new(|| plain(r"::|:(before|after)\b"));
static COMBINATOR: LazyLock<Regex> = LazyLock::new(|| plain(r"\s*(>|\+|~)\s*|\s+"));
static CONDITIONAL: LazyLock<Regex> =
    LazyLock::new(|| plain(r"@(media|supports|container)[^{]*\{"));
static SVG_COLOR: LazyLock<Regex> =
    LazyLock::new(|| plain(r#"(?:fill|stroke|stop-color)="([^"]+)""#));
static SVG_GRADIENT: LazyLock<Regex> = LazyLock::new(|| plain(r"<(?:linear|radial)Gradient"));

type Classes = BTreeSet<String>;

pub fn run(tree: &Tree, _: &[String]) -> Outcome {
    match report(tree) {
        Ok(outcome) => outcome,
        Err(problem) => Outcome::fail(vec![format!("::error::lint-site-ledger: {problem}")]),
    }
}

fn report(tree: &Tree) -> Result<Outcome, String> {
    let css = read_text(&tree.path(STYLESHEET))?;
    let mut findings = check(&css, &site_pages(tree)?)?;
    findings.extend(illustrations(tree)?);
    if findings.is_empty() {
        return Ok(Outcome::pass(vec![
            "Site Ledger lint clean (one fill per page, no gradients, no shadows, no tinted prose, no prose in mono)."
                .to_string(),
        ]));
    }
    let count = findings.len();
    let mut lines: Vec<String> = findings
        .into_iter()
        .map(|finding| format!("::error::{finding}"))
        .collect();
    lines.extend(
        [
            "",
            "  The Ledger identity applies to the site (AGENTS.md, Design identity).",
            "  The accent may fill exactly one control per page: the hero action.",
            "  `.action.outline` is the reprise and is not a fill. No gradients,",
            "  no shadows, and body text is never tinted. The Work accent is a 2px rule only.",
            "  Mono is for machine truth: no sentence of three or more words in it.",
        ]
        .map(str::to_string),
    );
    lines.push(format!("==> {count} finding(s)."));
    Ok(Outcome::fail(lines))
}

fn strip_comments(css: &str) -> String {
    COMMENT
        .replace_all(css, |found: &regex::Captures| {
            "\n".repeat(found[0].matches('\n').count())
        })
        .into_owned()
}

fn rules(css: &str) -> Vec<(String, String)> {
    let stripped = strip_comments(css);
    let flat = AT_STATEMENT.replace_all(&stripped, "");
    RULE.captures_iter(&flat)
        .filter_map(|found| {
            let selector = py_strip(&found[1]);
            if selector.is_empty() || selector.starts_with('@') {
                return None;
            }
            Some((selector.to_string(), found[2].to_string()))
        })
        .collect()
}

fn declarations(body: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for part in body.split(';') {
        let Some((name, value)) = part.split_once(':') else {
            continue;
        };
        let name = py_strip(name).to_lowercase();
        let value = py_strip(value).to_lowercase();
        match out.iter_mut().find(|(seen, _)| *seen == name) {
            Some(slot) => slot.1 = value,
            None => out.push((name, value)),
        }
    }
    out
}

fn declared<'a>(declarations: &'a [(String, String)], name: &str) -> Option<&'a str> {
    declarations
        .iter()
        .find(|(seen, _)| seen == name)
        .map(|(_, value)| value.as_str())
}

fn winning_background(declarations: &[(String, String)]) -> Option<String> {
    declarations
        .iter()
        .rev()
        .find(|(name, _)| BACKGROUND_PROPERTIES.contains(&name.as_str()))
        .map(|(_, value)| value.clone())
}

fn class_selector(selector: &str) -> Option<Classes> {
    let selector = py_strip(selector);
    if !CLASS_ONLY.is_match(selector) {
        return None;
    }
    Some(
        selector
            .trim_start_matches('.')
            .split('.')
            .map(str::to_string)
            .collect(),
    )
}

fn fills_accent(value: &str) -> bool {
    value.contains("--accent") && !value.contains("accent-text")
}

fn background_rules(css: &str) -> Vec<(Classes, bool)> {
    let mut out = Vec::new();
    for (selector, body) in rules(css) {
        for one in selector.split(',') {
            let Some(classes) = class_selector(one) else {
                continue;
            };
            let Some(value) = winning_background(&declarations(&body)) else {
                continue;
            };
            out.push((classes, fills_accent(&value)));
        }
    }
    out
}

fn is_filled(element: &Classes, rules: &[(Classes, bool)]) -> bool {
    let mut winner: Option<(usize, usize, bool)> = None;
    for (index, (classes, accent)) in rules.iter().enumerate() {
        if !classes.is_subset(element) {
            continue;
        }
        let rank = (classes.len(), index);
        if winner.is_none_or(|(length, order, _)| rank > (length, order)) {
            winner = Some((rank.0, rank.1, *accent));
        }
    }
    winner.is_some_and(|(_, _, accent)| accent)
}

fn filled_controls(html: &str, rules: &[(Classes, bool)]) -> Vec<(usize, String)> {
    let mut found = Vec::new();
    for (index, line) in split_lines(html).into_iter().enumerate() {
        for attribute in CLASS_ATTRIBUTE.captures_iter(line) {
            let classes: Classes = py_split(&attribute[1])
                .into_iter()
                .map(str::to_string)
                .collect();
            if !classes.is_empty() && is_filled(&classes, rules) {
                let names: Vec<&str> = classes.iter().map(String::as_str).collect();
                found.push((index + 1, names.join(" ")));
            }
        }
    }
    found
}

fn unresolved_fills(css: &str) -> Vec<String> {
    let mut out = Vec::new();
    for (selector, body) in rules(css) {
        let Some(value) = winning_background(&declarations(&body)) else {
            continue;
        };
        if !fills_accent(&value) {
            continue;
        }
        for one in selector.split(',') {
            let one = py_strip(one);
            if one.is_empty() || class_selector(one).is_some() {
                continue;
            }
            if INTERACTION_STATES.iter().any(|state| one.contains(state)) {
                continue;
            }
            out.push(one.to_string());
        }
    }
    out
}

fn subject(selector: &str) -> String {
    py_split(selector)
        .last()
        .map(|last| last.to_string())
        .unwrap_or_default()
}

fn tinted_prose(css: &str) -> Vec<String> {
    let mut out = Vec::new();
    for (selector, body) in rules(css) {
        if !fills_accent(declared(&declarations(&body), "color").unwrap_or_default()) {
            continue;
        }
        for one in selector.split(',') {
            let end = subject(one);
            if end.is_empty() {
                continue;
            }
            let mut chars = end.chars();
            if chars.next() == Some('a')
                && chars.next().is_none_or(|second| !second.is_alphanumeric())
            {
                continue;
            }
            if end.contains(".action") {
                continue;
            }
            out.push(py_strip(one).to_string());
        }
    }
    out
}

fn is_token_block(selector: &str) -> bool {
    selector
        .split(',')
        .any(|one| TOKEN_BLOCKS.contains(&py_strip(one)))
}

fn work_outside_rules(css: &str) -> Vec<String> {
    let mut out = Vec::new();
    for (selector, body) in rules(css) {
        let token_block = is_token_block(&selector);
        for (name, value) in declarations(&body) {
            if !value.contains("--work") {
                continue;
            }
            if token_block && name == "--work" {
                continue;
            }
            if !token_block && name == "border-left" && TWO_PIXELS.is_match(&value) {
                continue;
            }
            if name == "fill"
                && selector
                    .split(',')
                    .all(|one| py_strip(one).starts_with(".tuck "))
            {
                continue;
            }
            out.push(format!("{selector} {{ {name}: {value} }}"));
        }
    }
    out
}

fn style_values(html: &str) -> Result<Vec<(usize, String)>, String> {
    let mut found = Vec::new();
    for (index, line) in split_lines(html).into_iter().enumerate() {
        for attribute in STYLE_ATTRIBUTE.captures_iter(line) {
            let value = match (attribute.get(1), attribute.get(2)) {
                (Some(double), _) if !double.as_str().is_empty() => double.as_str(),
                (_, Some(single)) => single.as_str(),
                _ => {
                    return Err(format!(
                        "line {}: an empty style=\"\" attribute stops this gate. Remove the empty attribute, then run the gate again.",
                        index + 1
                    ))
                }
            };
            found.push((index + 1, value.to_string()));
        }
    }
    Ok(found)
}

fn inline_work(styles: &[(usize, String)]) -> Vec<usize> {
    styles
        .iter()
        .filter(|(_, value)| value.contains("--work"))
        .map(|(number, _)| *number)
        .collect()
}

fn inline_fills(styles: &[(usize, String)]) -> Vec<(usize, String)> {
    styles
        .iter()
        .filter(|(_, value)| {
            winning_background(&declarations(value))
                .is_some_and(|value| fills_accent(&value) || LITERAL.is_match(&value))
        })
        .map(|(number, _)| (*number, "inline style".to_string()))
        .collect()
}

fn color_literals(css: &str) -> Vec<(usize, String, String)> {
    let stripped = strip_comments(css);
    let starts = line_starts(&stripped);
    let mut out = Vec::new();
    for found in RULE.captures_iter(&stripped) {
        let selector = py_strip(&found[1]);
        if is_token_block(selector) {
            continue;
        }
        let body = found.get(2).expect("a rule body");
        for literal in LITERAL.find_iter(body.as_str()) {
            let position = body.start() + literal.start();
            out.push((
                line_number(&starts, position),
                selector.to_string(),
                literal.as_str().to_string(),
            ));
        }
    }
    out
}

fn forbidden_effects(css: &str) -> Vec<(&'static str, usize, String)> {
    let mut out = Vec::new();
    for (index, line) in split_lines(&strip_comments(css)).into_iter().enumerate() {
        if GRADIENT.is_match(line) {
            out.push(("gradient", index + 1, py_strip(line).to_string()));
        }
        if hit(&SHADOW, line) {
            out.push(("shadow", index + 1, py_strip(line).to_string()));
        }
    }
    out
}

struct Node {
    tag: String,
    classes: Classes,
    line: usize,
    parent: Option<usize>,
    parts: Vec<Part>,
}

enum Part {
    Text(String),
    Node(usize),
}

fn sibling_close(tag: &str) -> &'static [&'static str] {
    match tag {
        "li" => &["li"],
        "dt" | "dd" => &["dt", "dd"],
        "tr" => &["tr"],
        "td" | "th" => &["td", "th"],
        "option" => &["option"],
        _ => &[],
    }
}

fn build(html: &str) -> Vec<Node> {
    let mut nodes = vec![Node {
        tag: "#root".to_string(),
        classes: Classes::new(),
        line: 0,
        parent: None,
        parts: Vec::new(),
    }];
    let mut open = 0;
    for event in html::parse(html) {
        match event {
            Event::Start {
                tag,
                attributes,
                line,
            } => {
                if nodes[open].tag == "p" && CLOSES_P.contains(&tag.as_str()) {
                    open = nodes[open].parent.unwrap_or(open);
                }
                if sibling_close(&tag).contains(&nodes[open].tag.as_str()) {
                    open = nodes[open].parent.unwrap_or(open);
                }
                let class = attributes
                    .iter()
                    .rev()
                    .find(|(name, _)| name == "class")
                    .and_then(|(_, value)| value.clone())
                    .unwrap_or_default();
                let classes = py_split(&class).into_iter().map(str::to_string).collect();
                let index = nodes.len();
                let void = VOID_TAGS.contains(&tag.as_str());
                nodes.push(Node {
                    tag,
                    classes,
                    line,
                    parent: Some(open),
                    parts: Vec::new(),
                });
                nodes[open].parts.push(Part::Node(index));
                if !void {
                    open = index;
                }
            }
            Event::End { tag } => {
                let mut node = open;
                while nodes[node].parent.is_some() && nodes[node].tag != tag {
                    node = nodes[node].parent.expect("a parent");
                }
                if let Some(parent) = nodes[node].parent {
                    open = parent;
                }
            }
            Event::Data(text) => nodes[open].parts.push(Part::Text(text)),
        }
    }
    nodes
}

struct Compound {
    tag: String,
    classes: Classes,
    pseudo_classes: usize,
    element: bool,
    unmatchable: bool,
}

fn compound(text: &str) -> Option<Compound> {
    if text.is_empty() {
        return None;
    }
    let found = COMPOUND.captures(text)?;
    let tag = match found.name("tag").map(|tag| tag.as_str()) {
        None | Some("*") => String::new(),
        Some(tag) => tag.to_string(),
    };
    let rest = found.name("rest").map_or("", |rest| rest.as_str());
    let classes = CLASS_IN_COMPOUND
        .captures_iter(rest)
        .map(|class| class[1].to_string())
        .collect();
    let pseudo_classes = if PSEUDO_CLASS.may_match(rest) {
        PSEUDO_CLASS
            .exact
            .find_iter(rest)
            .filter(Result::is_ok)
            .count()
    } else {
        0
    };
    Some(Compound {
        tag,
        classes,
        pseudo_classes,
        element: rest.contains("::") || hit(&BEFORE_AFTER, rest),
        unmatchable: rest.contains('[') || rest.contains('#'),
    })
}

fn parse_selector(selector: &str) -> Option<Vec<(String, Compound)>> {
    let selector = py_strip(selector);
    let mut tokens = Vec::new();
    let mut last = 0;
    for found in COMBINATOR.captures_iter(selector) {
        let whole = found.get(0).expect("a match");
        tokens.push(&selector[last..whole.start()]);
        if let Some(combinator) = found.get(1) {
            tokens.push(combinator.as_str());
        }
        last = whole.end();
    }
    tokens.push(&selector[last..]);
    let mut steps = Vec::new();
    let mut combinator = " ".to_string();
    for token in tokens.into_iter().filter(|token| !token.is_empty()) {
        if matches!(token, ">" | "+" | "~") {
            combinator = token.to_string();
            continue;
        }
        let part = compound(token);
        let part = part.filter(|_| combinator != "+" && combinator != "~")?;
        steps.push((combinator, part));
        combinator = " ".to_string();
    }
    (!steps.is_empty()).then_some(steps)
}

fn fits(node: &Node, part: &Compound) -> bool {
    (part.tag.is_empty() || node.tag == part.tag) && part.classes.is_subset(&node.classes)
}

fn matches(nodes: &[Node], node: usize, steps: &[(String, Compound)]) -> bool {
    let (mut link, last) = match steps.last() {
        Some((link, last)) => (link.as_str(), last),
        None => return false,
    };
    if !fits(&nodes[node], last) {
        return false;
    }
    let mut ancestor = nodes[node].parent;
    for (combinator, part) in steps[..steps.len() - 1].iter().rev() {
        if link == ">" {
            match ancestor {
                Some(index) if fits(&nodes[index], part) => {}
                _ => return false,
            }
        } else {
            while let Some(index) = ancestor {
                if fits(&nodes[index], part) {
                    break;
                }
                ancestor = nodes[index].parent;
            }
            if ancestor.is_none() {
                return false;
            }
        }
        ancestor = ancestor.and_then(|index| nodes[index].parent);
        link = combinator;
    }
    true
}

fn conditional_spans(css: &str) -> Vec<(usize, usize)> {
    let bytes = css.as_bytes();
    CONDITIONAL
        .find_iter(css)
        .map(|found| {
            let mut depth = 1;
            let mut index = found.end();
            while depth > 0 && index < bytes.len() {
                match bytes[index] {
                    b'{' => depth += 1,
                    b'}' => depth -= 1,
                    _ => {}
                }
                index += 1;
            }
            (found.start(), index)
        })
        .collect()
}

fn last_value(body: &str, names: &[&str]) -> Option<String> {
    let mut value = None;
    for part in body.split(';') {
        if let Some((name, rest)) = part.split_once(':') {
            if names.contains(&py_strip(name).to_lowercase().as_str()) {
                value = Some(py_strip(rest).to_lowercase());
            }
        }
    }
    value
}

fn family_of(value: &str) -> Option<bool> {
    if value == "inherit" || value == "unset" {
        return None;
    }
    Some(value.contains("--mono") || value.contains("monospace"))
}

struct StyleRule {
    steps: Vec<(String, Compound)>,
    specificity: (usize, usize, usize),
    selector: String,
    mono: Option<bool>,
    upper: Option<bool>,
    guarded: bool,
}

fn style_rules(css: &str) -> (Vec<StyleRule>, Vec<String>) {
    let stripped = strip_comments(css);
    let spans = conditional_spans(&stripped);
    let mut out = Vec::new();
    let mut unmatched = Vec::new();
    for (order, found) in RULE.captures_iter(&stripped).enumerate() {
        let selector = py_strip(&found[1]);
        let body = &found[2];
        if selector.is_empty() || selector.starts_with('@') {
            continue;
        }
        let start = found.get(0).expect("a match").start();
        let conditional = spans.iter().any(|(a, b)| *a <= start && start < *b);
        let font = last_value(body, &["font-family", "font"]);
        let transform = last_value(body, &["text-transform"]);
        if font.is_none() && transform.is_none() {
            continue;
        }
        let mono = font.as_deref().and_then(family_of);
        let upper = match transform.as_deref() {
            None | Some("inherit") | Some("unset") => None,
            Some(transform) => Some(transform == "uppercase"),
        };
        for one in selector.split(',') {
            let one = py_strip(one);
            if PSEUDO_ELEMENT.is_match(one) {
                continue;
            }
            let steps = parse_selector(one);
            let Some(steps) = steps.filter(|steps| !steps.iter().any(|(_, part)| part.unmatchable))
            else {
                if mono == Some(true) {
                    unmatched.push(one.to_string());
                }
                continue;
            };
            if steps.iter().any(|(_, part)| part.element) {
                continue;
            }
            let guarded = conditional || steps.iter().any(|(_, part)| part.pseudo_classes > 0);
            let specificity = (
                steps
                    .iter()
                    .map(|(_, part)| part.classes.len() + part.pseudo_classes)
                    .sum(),
                steps
                    .iter()
                    .filter(|(_, part)| !part.tag.is_empty())
                    .count(),
                order,
            );
            out.push(StyleRule {
                steps,
                specificity,
                selector: one.to_string(),
                mono,
                upper,
                guarded,
            });
        }
    }
    (out, unmatched)
}

#[derive(Clone, Copy)]
enum Property {
    Font,
    Upper,
}

fn winner<'a>(
    nodes: &[Node],
    node: usize,
    rules: &'a [StyleRule],
    property: Property,
) -> Option<(bool, &'a str)> {
    let mut best: Option<((usize, usize, usize), bool, &str)> = None;
    for rule in rules {
        let value = match property {
            Property::Font => rule.mono,
            Property::Upper => rule.upper,
        };
        let Some(value) = value else {
            continue;
        };
        let counts = rule.mono == Some(true) && (matches!(property, Property::Font) || value);
        if rule.guarded && !counts {
            continue;
        }
        if matches(nodes, node, &rule.steps)
            && best.is_none_or(|(specificity, _, _)| rule.specificity >= specificity)
        {
            best = Some((rule.specificity, value, &rule.selector));
        }
    }
    best.map(|(_, value, selector)| (value, selector))
}

#[derive(Clone)]
struct State {
    mono: bool,
    upper: bool,
    source: String,
}

struct Mono<'a> {
    nodes: &'a [Node],
    rules: &'a [StyleRule],
    out: Vec<(usize, String, String)>,
}

impl Mono<'_> {
    fn state(&self, node: usize, inherited: &State) -> State {
        let font = winner(self.nodes, node, self.rules, Property::Font);
        let upper = winner(self.nodes, node, self.rules, Property::Upper);
        State {
            mono: font.map_or(inherited.mono, |(mono, _)| mono),
            upper: upper.map_or(inherited.upper, |(upper, _)| upper),
            source: font.map_or(inherited.source.clone(), |(_, selector)| {
                selector.to_string()
            }),
        }
    }

    fn text_in(&self, node: usize, inherited: &State) -> String {
        let mut pieces = String::new();
        for part in &self.nodes[node].parts {
            match part {
                Part::Text(text) => pieces.push_str(text),
                Part::Node(child) => {
                    if MONO_EXEMPT_TAGS.contains(&self.nodes[*child].tag.as_str()) {
                        continue;
                    }
                    let state = self.state(*child, inherited);
                    if state.mono && !state.upper {
                        let carried = State {
                            source: inherited.source.clone(),
                            ..state
                        };
                        pieces.push_str(&self.text_in(*child, &carried));
                    }
                }
            }
        }
        pieces
    }

    fn walk(&mut self, node: usize, inherited: &State, inside: bool) {
        let children: Vec<usize> = self.nodes[node]
            .parts
            .iter()
            .filter_map(|part| match part {
                Part::Node(child) => Some(*child),
                Part::Text(_) => None,
            })
            .collect();
        for child in children {
            if MONO_EXEMPT_TAGS.contains(&self.nodes[child].tag.as_str()) {
                continue;
            }
            let current = self.state(child, inherited);
            let prose = current.mono && !current.upper;
            if prose && !inside {
                let text = self.text_in(child, &current);
                let words = py_split(&text);
                if words.len() >= PROSE_WORDS {
                    let joined = words.join(" ");
                    self.out.push((
                        self.nodes[child].line,
                        current.source.clone(),
                        first_chars(&joined, 80).to_string(),
                    ));
                }
            }
            self.walk(child, &current, prose);
        }
    }
}

fn mono_prose(html: &str, rules: &[StyleRule]) -> Vec<(usize, String, String)> {
    let nodes = build(html);
    let mut mono = Mono {
        nodes: &nodes,
        rules,
        out: Vec::new(),
    };
    let start = State {
        mono: false,
        upper: false,
        source: String::new(),
    };
    mono.walk(0, &start, false);
    mono.out
}

fn generated_note(name: &str) -> String {
    GENERATED_PAGES
        .iter()
        .find(|(page, _)| *page == name)
        .map(|(_, owner)| format!(" ({name} is generated: fix {owner} and commit)"))
        .unwrap_or_default()
}

fn check(css: &str, pages: &BTreeMap<String, String>) -> Result<Vec<String>, String> {
    let mut findings = Vec::new();
    let rules = background_rules(css);
    for selector in unresolved_fills(css) {
        findings.push(format!(
            "site/whelk.css: `{selector}` fills with the accent and is not a class selector, so no page can be checked against it"
        ));
    }
    for (name, number, line) in forbidden_effects(css) {
        findings.push(format!(
            "site/whelk.css:{number}: {name} is forbidden by the identity: {line}"
        ));
    }
    for (number, selector, value) in color_literals(css) {
        findings.push(format!(
            "site/whelk.css:{number}: `{selector}` names the color {value} rather than a token"
        ));
    }
    for selector in tinted_prose(css) {
        findings.push(format!(
            "site/whelk.css: `{selector}` paints text with the accent, and its subject is not a link or an `.action`"
        ));
    }
    for rule in work_outside_rules(css) {
        findings.push(format!(
            "site/whelk.css: `{rule}` uses the Work accent as something other than a 2px leading rule. It marks the Work state with `border-left: 2px`, and fills only an illustration's subject"
        ));
    }
    let (style, unmatched) = style_rules(css);
    for selector in unmatched {
        findings.push(format!(
            "site/whelk.css: `{selector}` sets mono with a selector this gate cannot match to a page. Write it with tags, classes, pseudo-classes and the descendant or child combinator"
        ));
    }
    for (name, page) in pages {
        let note = generated_note(name);
        for (number, selector, text) in mono_prose(page, &style) {
            findings.push(format!(
                "{name}:{number}: `{selector}` sets a sentence in mono: \"{text}\". Mono is for machine truth only; set prose in `--ui`{note}"
            ));
        }
        let styles = style_values(page).map_err(|problem| format!("{name}: {problem}"))?;
        for number in inline_work(&styles) {
            findings.push(format!(
                "{name}:{number}: an inline style uses the Work accent. Use the `.work` class{note}"
            ));
        }
        if page.to_lowercase().contains("<style") {
            findings.push(format!(
                "{name}: carries a page-local `<style>` block, which the site does not use and this gate cannot resolve{note}"
            ));
        }
        let mut filled = filled_controls(page, &rules);
        filled.extend(inline_fills(&styles));
        filled.sort();
        if filled.len() <= FILL_BUDGET {
            continue;
        }
        let place: Vec<String> = filled
            .iter()
            .map(|(number, classes)| format!("line {number} ({classes})"))
            .collect();
        findings.push(format!(
            "{name}: {} accent-filled controls, budget is {FILL_BUDGET}: {}{note}",
            filled.len(),
            place.join(", ")
        ));
    }
    Ok(findings)
}

fn html_files(dir: &Path) -> Vec<std::path::PathBuf> {
    let mut found: Vec<std::path::PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "html")
        })
        .collect();
    found.sort();
    found
}

fn site_pages(tree: &Tree) -> Result<BTreeMap<String, String>, String> {
    let mut pages = BTreeMap::new();
    for root in PAGE_ROOTS {
        let dir = tree.path(root);
        if !dir.is_dir() {
            continue;
        }
        for path in html_files(&dir) {
            let name = format!(
                "{root}/{}",
                path.file_name().expect("a name").to_string_lossy()
            );
            pages.insert(name, read_text(&path)?);
        }
    }
    Ok(pages)
}

fn illustration_findings(name: &str, svg: &str, allowed: &BTreeSet<String>) -> Vec<String> {
    let mut findings: Vec<String> = SVG_GRADIENT
        .find_iter(svg)
        .map(|_| format!("{name}: a gradient is forbidden by the identity"))
        .collect();
    let colors: BTreeSet<&str> = SVG_COLOR
        .captures_iter(svg)
        .map(|found| found.get(1).expect("a color").as_str())
        .filter(|color| color.to_lowercase() != "none")
        .collect();
    for color in colors {
        if !allowed.contains(&color.to_uppercase()) {
            findings.push(format!(
                "{name}: {color} is not a token value for this appearance. An illustration takes only design/tokens.json colors (AGENTS.md, Illustration)."
            ));
        }
    }
    findings
}

fn illustrations(tree: &Tree) -> Result<Vec<String>, String> {
    let tokens: Value = serde_json::from_str(&read_text(&tree.path(TOKENS))?).map_err(|why| {
        format!("{TOKENS} is not valid JSON: {why}. Fix it, then run the gate again.")
    })?;
    let colors = tokens
        .get("colors")
        .and_then(Value::as_object)
        .ok_or_else(|| format!("{TOKENS} has no colors object. Restore it from git."))?;
    let mut findings = Vec::new();
    for appearance in ILLUSTRATIONS {
        let mut allowed = BTreeSet::new();
        for (name, pair) in colors {
            let value = pair.get(appearance).and_then(Value::as_str).ok_or_else(|| {
                format!("{TOKENS}: the color {name} has no {appearance} value. Add it, then run the gate again.")
            })?;
            allowed.insert(value.to_uppercase());
        }
        let suffix = format!("-{appearance}.svg");
        let mut svgs: Vec<std::path::PathBuf> = std::fs::read_dir(tree.path("brand"))
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| {
                path.file_name()
                    .is_some_and(|name| name.to_string_lossy().ends_with(&suffix))
            })
            .collect();
        svgs.sort();
        for path in svgs {
            let name = format!(
                "brand/{}",
                path.file_name().expect("a name").to_string_lossy()
            );
            findings.extend(illustration_findings(&name, &read_text(&path)?, &allowed));
        }
    }
    Ok(findings)
}

#[cfg(test)]
mod tests {
    use super::*;

    const CLEAN_CSS: &str = "\n.action { background: var(--accent); color: var(--accent-text); }\n.action.outline { background: transparent; color: var(--accent); }\na { color: var(--accent); }\n.plate { background: var(--surface); }\n";
    const CLEAN_PAGE: &str = "\n<a class=\"action\" href=\"/buy\">Buy</a>\n<a class=\"action outline\" href=\"/docs\">Read the docs</a>\n<a class=\"plate\" href=\"/x\">A card</a>\n";

    fn on(css: &str, pages: &[(&str, &str)]) -> Vec<String> {
        let pages = pages
            .iter()
            .map(|(name, page)| (name.to_string(), page.to_string()))
            .collect();
        check(css, &pages).expect("the page reads")
    }

    fn verdict(name: &str, css: &str, page: &str, expect: Option<&str>) -> Option<String> {
        let findings = on(css, &[("page.html", page)]);
        let ok = match expect {
            None => findings.is_empty(),
            Some(expect) => findings.iter().any(|finding| finding.contains(expect)),
        };
        (!ok).then(|| format!("{name}: expected {expect:?}, got {findings:#?}"))
    }

    fn plus(base: &str, extra: &str) -> String {
        format!("{base}{extra}")
    }

    #[test]
    fn each_mono_case() {
        let cases: Vec<(&str, String, String, Option<&str>)> = vec![
            ("a filled hero beside an outline reprise is fine", CLEAN_CSS.into(), CLEAN_PAGE.into(), None),
            (
                "the old trust line is a sentence in mono",
                plus(CLEAN_CSS, ".trust { font-family: var(--mono); font-size: 0.78rem; letter-spacing: 0.08em; }"),
                plus(CLEAN_PAGE, "<p class=\"trust\">Your hardware. Nothing leaves.</p>"),
                Some("`.trust` sets a sentence in mono"),
            ),
            (
                "a descendant rule sets a caption in mono",
                plus(CLEAN_CSS, ".shot figcaption { font-family: var(--mono); }"),
                plus(CLEAN_PAGE, "<figure class=\"shot\"><figcaption>Armed, on a local agent</figcaption></figure>"),
                Some("`.shot figcaption` sets a sentence in mono"),
            ),
            (
                "an uppercase label in mono is fine",
                plus(CLEAN_CSS, ".label { font-family: var(--mono); text-transform: uppercase; }"),
                plus(CLEAN_PAGE, "<p class=\"label\">One scan to join</p>"),
                None,
            ),
            (
                "a code span inside prose is fine",
                plus(CLEAN_CSS, "code { font-family: var(--mono); }"),
                plus(CLEAN_PAGE, "<p>Run <code>whelk server install --channel live now</code> once.</p>"),
                None,
            ),
            (
                "a more specific rule that returns to the UI face is fine",
                plus(CLEAN_CSS, ".trust { font-family: var(--mono); }\n.hero .trust { font-family: var(--ui); }"),
                plus(CLEAN_PAGE, "<div class=\"hero\"><p class=\"trust\">Your hardware. Nothing leaves.</p></div>"),
                None,
            ),
        ];
        let table: [(&str, &str, &str, Option<&str>); 16] = [
            ("a child combinator", ".x > p { font-family: var(--mono); }", "<div class=\"x\"><p>One two three four</p></div>", Some("sets a sentence in mono")),
            ("a pseudo-class", ".a:first-child { font-family: var(--mono); }", "<p class=\"a\">One two three four</p>", Some("sets a sentence in mono")),
            ("an attribute selector is reported", "p[class] { font-family: var(--mono); }", "<p class=\"a\">One two three four</p>", Some("a selector this gate cannot match")),
            ("a sibling combinator is reported", ".a + p { font-family: var(--mono); }", "<p class=\"a\">x</p><p>One two three four</p>", Some("a selector this gate cannot match")),
            ("a literal monospace family", ".a { font-family: ui-monospace, monospace; }", "<p class=\"a\">One two three four</p>", Some("sets a sentence in mono")),
            ("inherit keeps the parent's mono", ".w { font-family: var(--mono); }\n.a { font-family: inherit; }", "<div class=\"w\"><p class=\"a\">One two three four</p></div>", Some("sets a sentence in mono")),
            ("a media override does not clear mono", ".a { font-family: var(--mono); }\n@media (max-width: 1px) { .a { font-family: var(--ui); } }", "<p class=\"a\">One two three four</p>", Some("sets a sentence in mono")),
            ("a later rule that drops uppercase", ".a { font-family: var(--mono); text-transform: uppercase; }\np.a { text-transform: none; }", "<p class=\"a\">One two three four</p>", Some("sets a sentence in mono")),
            ("lowercase prose inside an uppercase label", ".l { font-family: var(--mono); text-transform: uppercase; }\n.z { text-transform: none; }", "<div class=\"l\">Tag <p class=\"z\">One two three four</p></div>", Some("sets a sentence in mono")),
            ("an unstyled child counts toward the words", ".trust { font-family: var(--mono); }", "<p class=\"trust\">Your <a href=\"/x\">hardware</a> now</p>", Some("sets a sentence in mono")),
            ("an unclosed paragraph ends at the next one", ".a { font-family: var(--mono); }", "<p class=\"a\">Tag<p>One two three four</p>", None),
            ("the last font declaration wins", ".a { font-family: var(--mono); font: 1rem var(--ui); }", "<p class=\"a\">One two three four</p>", None),
            ("a pseudo-element sets no page text", ".a::before { font-family: var(--mono); }", "<p class=\"a\">One two three four</p>", None),
            ("a port in mono is fine", ".port { font-family: var(--mono); }", "<td class=\"port\">:11434</td>", None),
            ("The Work accent in a single-quoted inline style", "", "\n<p style='color: var(--work)'>x</p>", Some("an inline style uses the Work accent")),
            ("The Work accent in an inline style", "", "\n<p style=\"border-left: 2px solid var(--work)\">x</p>", Some("an inline style uses the Work accent")),
        ];
        let mut all = cases;
        all.extend(table.iter().map(|(name, css, page, expect)| {
            (*name, plus(CLEAN_CSS, css), plus(CLEAN_PAGE, page), *expect)
        }));
        let wrong: Vec<String> = all
            .iter()
            .filter_map(|(name, css, page, expect)| verdict(name, css, page, *expect))
            .collect();
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    #[test]
    fn each_stylesheet_case() {
        let extra: [(&str, &str, Option<&str>); 22] = [
            (
                "The Work accent as a 2px leading rule is fine",
                "\n.work { border-left: 2px solid var(--work); }",
                None,
            ),
            (
                "The Work accent as a fill",
                "\n.work { background: var(--work); }",
                Some("uses the Work accent as something other than a 2px"),
            ),
            (
                "The Work accent as a text color",
                "\n.work { color: var(--work); }",
                Some("uses the Work accent as something other than a 2px"),
            ),
            (
                "The Work accent as a wide border",
                "\n.work { border-left: 8px solid var(--work); }",
                Some("uses the Work accent as something other than a 2px"),
            ),
            (
                "The Work accent as a frame",
                "\n.work { border: 2px solid var(--work); }",
                Some("uses the Work accent as something other than a 2px"),
            ),
            (
                "The Work accent as an outline",
                "\n.work { outline: 2px solid var(--work); }",
                Some("uses the Work accent as something other than a 2px"),
            ),
            (
                "The Work accent aliased in the token block",
                "\n:root { --mark: var(--work); }\n.work { color: var(--mark); }",
                Some("uses the Work accent as something other than a 2px"),
            ),
            (
                "the Work accent fills Tuck's crab",
                "\n.tuck .crab { fill: var(--work); }",
                None,
            ),
            (
                "the Work accent fills a control",
                "\n.action svg { fill: var(--work); }",
                Some("uses the Work accent as something other than a 2px"),
            ),
            (
                "a gradient anywhere",
                "\n.hero { background: linear-gradient(var(--accent), transparent); }",
                Some("gradient is forbidden"),
            ),
            (
                "a shadow anywhere",
                "\n.card { box-shadow: 0 2px 6px black; }",
                Some("shadow is forbidden"),
            ),
            (
                "turning a shadow off is not a shadow",
                "\n.card { box-shadow: none; }",
                None,
            ),
            (
                "prose painted with the accent",
                "\n.lede { color: var(--accent); }",
                Some("paints text with the accent"),
            ),
            (
                "a link and an outline button may take the accent",
                "\n.entry a { color: var(--accent); }",
                None,
            ),
            (
                "a fill inside a media query counts",
                "\n@media (max-width: 700px) { .plate { background: var(--accent); } }",
                Some("2 accent-filled controls"),
            ),
            (
                "a fill on a structural pseudo-class is reported",
                "\n.plate:nth-child(2) { background: var(--accent); }",
                Some("is not a class selector"),
            ),
            (
                "a fill under the pointer is not a second control",
                "\n.action:hover { background: var(--accent); }",
                None,
            ),
            (
                "the ink on the accent is not tinted prose",
                "\n.pill { background: var(--accent-text); color: var(--accent-text); }",
                None,
            ),
            (
                "a hex outside a token block",
                "\n.plate { background: #b9924f; }",
                Some("names the color #b9924f"),
            ),
            (
                "a literal under a token block is still a literal",
                "\n:root .plate { background: #b9924f; }",
                Some("names the color #b9924f"),
            ),
            (
                "an rgb function outside a token block",
                "\n.plate { background: rgba(185, 146, 79, 1); }",
                Some("names the color rgba"),
            ),
            (
                "a drop-shadow is a shadow",
                "\n.wire { filter: drop-shadow(0 2px 4px black); }",
                Some("shadow is forbidden"),
            ),
        ];
        let mut wrong: Vec<String> = extra
            .iter()
            .filter_map(|(name, css, expect)| {
                verdict(name, &plus(CLEAN_CSS, css), CLEAN_PAGE, *expect)
            })
            .collect();
        let leading: [(&str, &str, Option<&str>); 3] = [
            (
                "the words in a comment are not a rule",
                "/* No gradients and no shadows anywhere: box-shadow is banned. */\n",
                None,
            ),
            (
                "the palette may name its own colors",
                ":root { --accent: #7a5c26; --bg: #f2efe6; }\n",
                None,
            ),
            (
                "the dark half of the palette may name its own colors",
                "@media (prefers-color-scheme: dark) { :root { --accent: #b9924f; } }\n",
                None,
            ),
        ];
        wrong.extend(leading.iter().filter_map(|(name, css, expect)| {
            verdict(name, &plus(css, CLEAN_CSS), CLEAN_PAGE, *expect)
        }));
        let background: [(&str, &str, Option<&str>); 2] = [
            (
                "background-color after background is what applies",
                "\n.plate { background: none; background-color: var(--accent); }",
                Some("2 accent-filled controls"),
            ),
            (
                "background after background-color is what applies",
                "\n.plate { background-color: var(--accent); background: none; }",
                None,
            ),
        ];
        wrong.extend(background.iter().filter_map(|(name, css, expect)| {
            verdict(name, &plus(CLEAN_CSS, css), CLEAN_PAGE, *expect)
        }));
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    #[test]
    fn each_page_case() {
        let two = "<a class=\"action\" href=\"/a\">A</a>\n<a class=\"action\" href=\"/b\">B</a>";
        let cases: Vec<(&str, String, String, Option<&str>)> = vec![
            ("two filled controls on one page", CLEAN_CSS.into(), two.into(), Some("2 accent-filled controls")),
            (
                "the more specific rule wins whatever the order",
                ".action.outline { background: transparent; }\n.action { background: var(--accent); }".into(),
                "<a class=\"action\" href=\"/a\">A</a>\n<a class=\"action outline\" href=\"/b\">B</a>".into(),
                None,
            ),
            (
                "a fill on a tag selector is reported rather than skipped",
                "button { background: var(--accent); }".into(),
                "<button>Buy</button>".into(),
                Some("is not a class selector"),
            ),
            (
                "an inline style attribute is a fill",
                CLEAN_CSS.into(),
                CLEAN_PAGE.replace(
                    "<a class=\"action outline\" href=\"/docs\">",
                    "<a class=\"action outline\" style=\"background: var(--accent);\" href=\"/docs\">",
                ),
                Some("inline style"),
            ),
            (
                "an inline style that is not a fill is quiet",
                CLEAN_CSS.into(),
                CLEAN_PAGE.replace(
                    "<a class=\"plate\" href=\"/x\">",
                    "<a class=\"plate\" style=\"background: var(--surface);\" href=\"/x\">",
                ),
                None,
            ),
            (
                "a page-local style block",
                CLEAN_CSS.into(),
                plus(CLEAN_PAGE, "\n<style>.plate { background: var(--accent); }</style>"),
                Some("page-local"),
            ),
        ];
        let wrong: Vec<String> = cases
            .iter()
            .filter_map(|(name, css, page, expect)| verdict(name, css, page, *expect))
            .collect();
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    #[test]
    fn a_finding_on_a_generated_page_names_its_generator() {
        let two = "<a class=\"action\" href=\"/a\">A</a>\n<a class=\"action\" href=\"/b\">B</a>";
        let findings = on(CLEAN_CSS, &[("site/protocol.html", two)]);
        assert!(
            findings.iter().any(|f| f.contains("xtask build-docs-tech")),
            "{findings:#?}"
        );
    }

    #[test]
    fn a_hand_written_page_is_not_called_generated() {
        let two = "<a class=\"action\" href=\"/a\">A</a>\n<a class=\"action\" href=\"/b\">B</a>";
        let findings = on(CLEAN_CSS, &[("site/index.html", two)]);
        assert!(
            !findings.iter().any(|f| f.contains("is generated")),
            "{findings:#?}"
        );
    }

    #[test]
    fn each_illustration_case() {
        let allowed: BTreeSet<String> = ["#1A1B1E", "#FBF7F0"].map(str::to_string).into();
        let cases = [
            (
                "an on-palette illustration is quiet",
                "<path fill=\"#1A1B1E\"/><path fill=\"#FBF7F0\"/>",
                None,
            ),
            (
                "an off-palette fill",
                "<path fill=\"#e7be7f\"/>",
                Some("#e7be7f is not a token value"),
            ),
            (
                "a gradient in an illustration",
                "<linearGradient id=\"g\"/><path fill=\"url(#g)\"/>",
                Some("gradient is forbidden"),
            ),
        ];
        let wrong: Vec<&str> = cases
            .iter()
            .filter(|(_, svg, expect)| {
                let got = illustration_findings("brand/x-light.svg", svg, &allowed);
                match expect {
                    None => !got.is_empty(),
                    Some(expect) => !got.iter().any(|f| f.contains(expect)),
                }
            })
            .map(|(name, ..)| *name)
            .collect();
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    #[test]
    fn a_finding_after_a_multi_line_comment_names_its_real_line() {
        let css = "/* one\n   two\n   three */\n.card { box-shadow: 0 2px 6px black; }";
        let findings = on(css, &[("page.html", CLEAN_PAGE)]);
        assert!(
            findings.iter().any(|f| f.contains("whelk.css:4:")),
            "{findings:#?}"
        );
    }

    #[test]
    fn an_empty_double_quoted_style_stops_the_gate() {
        let pages = BTreeMap::from([("page.html".to_string(), "<p style=\"\">x</p>".to_string())]);
        assert!(check(CLEAN_CSS, &pages).is_err());
    }
}
