use std::collections::HashSet;
use std::sync::LazyLock;

use regex::Regex;

use super::text::{chars_before, fancy, hit, plain, Fancy};

pub const LOCALIZED_TYPES: [&str; 3] = ["LocalizedStringKey", "LocalizedStringResource", "Text"];

const LOCALIZING_CALLS: [&str; 36] = [
    "Text",
    "Label",
    "Button",
    "Toggle",
    "Section",
    "Picker",
    "TextField",
    "SecureField",
    "Link",
    "Menu",
    "LabeledContent",
    "GroupBox",
    "DisclosureGroup",
    "ContentUnavailableView",
    "ProgressView",
    "Stepper",
    "NavigationLink",
    "ShareLink",
    "Slider",
    "DatePicker",
    "CommandMenu",
    "Window",
    "WindowGroup",
    "MenuBarExtra",
    "LocalizedStringKey",
    "LocalizedStringResource",
    "navigationTitle",
    "help",
    "accessibilityLabel",
    "accessibilityHint",
    "accessibilityValue",
    "alert",
    "confirmationDialog",
    "badge",
    "searchable",
    "prompt",
];

const DIAGNOSTIC_CALLS: [&str; 8] = [
    "fatalError",
    "assertionFailure",
    "preconditionFailure",
    "precondition",
    "assert",
    "print",
    "debugPrint",
    "NSLog",
];

const DIAGNOSTIC_ARGUMENTS: [(&str, &str); 1] = [("LogDecodeError", "detail")];
const CATALOG_LABELS: [&str; 2] = ["localized", "comment"];
const SWIFTUI_LABELS: [(&str, &str); 2] = [("searchable", "prompt"), ("AppShortcut", "shortTitle")];
// A call whose labeled argument is an array of localized strings. An App
// Intents AppShortcut localizes each spoken phrase through the AppShortcuts
// table, so a phrase literal is copy, not a plain String (WHK-1887).
const LOCALIZED_ARRAY_LABELS: [(&str, &str); 1] = [("AppShortcut", "phrases")];
const OPT_OUT_LABELS: [&str; 2] = ["verbatim", "underlying"];
const CONTINUATION: [&str; 10] = ["=", "?", ":", "??", "(", ",", "return", "&&", "||", "+"];
const CONTINUED_HEAD: [&str; 6] = ["?", ":", ".", "+", "&&", "||"];

pub static NOT_COPY_PRAGMA: LazyLock<Regex> =
    LazyLock::new(|| plain(r"//\s*lint-copy:\s*not-user-facing\b"));
static INTERPOLATION: LazyLock<Regex> = LazyLock::new(|| plain(r"\\\((?:[^()]|\([^()]*\))*\)"));
static LETTER: LazyLock<Regex> = LazyLock::new(|| plain(r"[A-Za-z]"));
static LABEL: LazyLock<Fancy> = LazyLock::new(|| fancy(r"^\s*([A-Za-z_][A-Za-z0-9_]*)\s*:(?!:)"));
static CALLEE: LazyLock<Regex> =
    LazyLock::new(|| plain(r"([A-Za-z_][A-Za-z0-9_]*)\s*(?:<[^<>()]*>)?\s*$"));
static CONTROL_FLOW: LazyLock<Regex> = LazyLock::new(|| {
    plain(
        r"^(?:\}\s*)?(?:if|else|guard|switch|for|while|repeat|do|catch|case|default)\b|\belse\s*$|\bin\s*$",
    )
});
static DECLARATION: LazyLock<Regex> =
    LazyLock::new(|| plain(r"\b(?:func|var|let|init|subscript)\b"));
static RETURN_TYPE: LazyLock<Regex> =
    LazyLock::new(|| plain(r"->\s*(?:some\s+)?([A-Za-z_][A-Za-z0-9_.]*)"));
static PROPERTY_TYPE: LazyLock<Regex> = LazyLock::new(|| {
    plain(r"\b(?:var|let)\s+[A-Za-z_][A-Za-z0-9_]*\s*:\s*([A-Za-z_][A-Za-z0-9_.]*)")
});
static TYPED_BINDING: LazyLock<Regex> =
    LazyLock::new(|| plain(r":\s*(?:LocalizedStringKey|LocalizedStringResource|Text)\??\s*="));
static TRAILING_COMMENT: LazyLock<Regex> = LazyLock::new(|| plain(r"//.*$"));
static BARE_ASSIGNMENT: LazyLock<Fancy> = LazyLock::new(|| fancy(r"(?<![=!<>])=(?!=)"));
static OPEN_TERNARY: LazyLock<Regex> = LazyLock::new(|| plain(r"\?\s*$"));
static ELSE_LITERAL: LazyLock<Regex> = LazyLock::new(|| plain(r#"^\s*:\s*""#));
static OPEN_ELSE: LazyLock<Regex> = LazyLock::new(|| plain(r":\s*$"));
static LITERAL_THEN: LazyLock<Regex> = LazyLock::new(|| plain(r#"\?\s*"(?:[^"\\]|\\.)*"\s*:\s*$"#));
static UNLABELED: LazyLock<Regex> = LazyLock::new(|| {
    plain(
        r"\b(?:func\s+(\w+)|init)\s*\(\s*_\s+\w+\s*:\s*(?:LocalizedStringKey|LocalizedStringResource)\b",
    )
});
static FUNCTION: LazyLock<Regex> = LazyLock::new(|| plain(r"\bfunc\s+(\w+)\s*\(([^)]*)\)"));
static OWNER: LazyLock<Regex> = LazyLock::new(|| plain(r"\b(?:struct|class|enum)\s+(\w+)"));
static MEMBER: LazyLock<Regex> = LazyLock::new(|| {
    plain(
        r"\b(?:let|var)\s+(\w+)\s*:\s*(?:LocalizedStringKey|LocalizedStringResource)\b|\binit\s*\(([^)]*)\)",
    )
});
static PARAMETER: LazyLock<Regex> = LazyLock::new(|| {
    plain(r"(?:^|,)\s*(\w+)(?:\s+\w+)?\s*:\s*(?:LocalizedStringKey|LocalizedStringResource)\b")
});

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Paren,
    Bracket,
    Brace,
    Interpolation,
}

#[derive(Clone)]
pub struct Frame {
    kind: Kind,
    pos: usize,
    comma: Option<usize>,
}

impl Frame {
    fn new(kind: Kind, pos: usize) -> Frame {
        Frame {
            kind,
            pos,
            comma: None,
        }
    }

    fn argument_start(&self) -> usize {
        self.comma.unwrap_or(self.pos).max(self.pos) + 1
    }
}

pub struct Literal {
    pub start: usize,
    pub end: usize,
    pub raw: String,
    frames: Vec<Frame>,
}

impl Literal {
    pub fn text(&self) -> String {
        INTERPOLATION.replace_all(&self.raw, " ").trim().to_string()
    }
}

struct Scanner<'a> {
    source: &'a str,
    stack: Vec<Frame>,
    found: Vec<Literal>,
}

impl<'a> Scanner<'a> {
    fn at(&self, index: usize, prefix: &str) -> bool {
        self.source
            .as_bytes()
            .get(index..)
            .is_some_and(|rest| rest.starts_with(prefix.as_bytes()))
    }

    fn find(&self, from: usize, needle: &str) -> Option<usize> {
        let bytes = self.source.as_bytes().get(from..)?;
        bytes
            .windows(needle.len())
            .position(|window| window == needle.as_bytes())
            .map(|at| from + at)
    }

    fn record(&mut self, start: usize, end: usize, raw: &str, frames: Vec<Frame>) {
        self.found.push(Literal {
            start,
            end,
            raw: raw.to_string(),
            frames,
        });
    }

    fn read_literal(&mut self, index: usize) -> usize {
        let source = self.source;
        if self.at(index, "\"\"\"") {
            let close = self.find(index + 3, "\"\"\"").unwrap_or(source.len());
            let frames = self.stack.clone();
            self.record(index, close + 3, &source[index + 3..close], frames);
            return close + 3;
        }
        let start = index;
        let frames = self.stack.clone();
        let bytes = source.as_bytes();
        let mut index = index + 1;
        while index < bytes.len() {
            match bytes[index] {
                b'\n' => return index,
                b'"' => {
                    self.record(start, index + 1, &source[start + 1..index], frames);
                    return index + 1;
                }
                b'\\' if self.at(index, "\\(") => {
                    self.stack.push(Frame::new(Kind::Interpolation, index + 1));
                    index = self.read_code(index + 2, true);
                }
                b'\\' => index += 2,
                _ => index += 1,
            }
        }
        index
    }

    fn read_code(&mut self, mut index: usize, inside_interpolation: bool) -> usize {
        let bytes = self.source.as_bytes();
        let end = bytes.len();
        while index < end {
            if self.at(index, "//") {
                index = self.find(index, "\n").unwrap_or(end);
                continue;
            }
            if self.at(index, "/*") {
                index = self.find(index + 2, "*/").map_or(end, |close| close + 2);
                continue;
            }
            if self.at(index, "#\"") {
                index = self.find(index + 2, "\"#").map_or(end, |close| close + 2);
                continue;
            }
            match bytes[index] {
                b'"' => {
                    index = self.read_literal(index);
                    continue;
                }
                b'(' => self.stack.push(Frame::new(Kind::Paren, index)),
                b'[' => self.stack.push(Frame::new(Kind::Bracket, index)),
                b'{' => self.stack.push(Frame::new(Kind::Brace, index)),
                b')' | b']' | b'}' => {
                    if let Some(closed) = self.stack.pop() {
                        if inside_interpolation && closed.kind == Kind::Interpolation {
                            return index + 1;
                        }
                    }
                }
                b',' => {
                    if let Some(top) = self.stack.last_mut() {
                        top.comma = Some(index);
                    }
                }
                _ => {}
            }
            index += 1;
        }
        index
    }
}

pub fn literals(source: &str) -> Vec<Literal> {
    let mut scanner = Scanner {
        source,
        stack: Vec::new(),
        found: Vec::new(),
    };
    scanner.read_code(0, false);
    scanner.found
}

fn is_copy(literal: &Literal) -> bool {
    let text = INTERPOLATION.replace_all(&literal.raw, "#");
    text.split_whitespace()
        .filter(|token| LETTER.is_match(token))
        .count()
        >= 2
}

fn callee(source: &str, paren: usize) -> &str {
    let window = &source[chars_before(source, paren, 120)..paren];
    CALLEE
        .captures(window)
        .and_then(|found| found.get(1))
        .map_or("", |name| name.as_str())
}

fn argument_text<'s>(source: &'s str, literal: &Literal, frame: &Frame) -> &'s str {
    source
        .get(frame.argument_start()..literal.start)
        .unwrap_or("")
}

fn line_start(source: &str, floor: usize, before: usize) -> usize {
    source[floor..before]
        .rfind('\n')
        .map_or(0, |at| floor + at + 1)
        .max(floor)
}

fn continues_above(head: &str, above: &str) -> bool {
    CONTINUED_HEAD.iter().any(|prefix| head.starts_with(prefix))
        || CONTINUATION.iter().any(|suffix| above.ends_with(suffix))
}

fn statement_text<'s>(source: &'s str, literal: &Literal, frame: Option<&Frame>) -> &'s str {
    let floor = frame.map_or(0, |frame| frame.pos + 1);
    let mut begin = line_start(source, floor, literal.start);
    while begin > floor {
        let head = source[begin..literal.start].trim_start();
        let above_end = begin - 1;
        let above_start = line_start(source, floor, above_end);
        let above = TRAILING_COMMENT.replace_all(&source[above_start..above_end], "");
        if !continues_above(head, above.trim_end()) {
            break;
        }
        begin = above_start;
    }
    &source[begin..literal.start]
}

fn declared_type_of(header: &str) -> Option<String> {
    let last = DECLARATION.find_iter(header).last()?;
    let header = &header[last.start()..];
    RETURN_TYPE
        .captures(header)
        .or_else(|| PROPERTY_TYPE.captures(header))
        .map(|found| found[1].to_string())
}

fn block_type(source: &str, frames: &[Frame]) -> Option<String> {
    for frame in frames.iter().rev() {
        if frame.kind != Kind::Brace {
            return None;
        }
        let window = &source[chars_before(source, frame.pos, 400)..frame.pos];
        let cut = ['{', '}', ';']
            .iter()
            .filter_map(|mark| window.rfind(*mark))
            .max();
        let header = window[cut.map_or(0, |at| at + 1)..].trim();
        if CONTROL_FLOW.is_match(header) && !DECLARATION.is_match(header) {
            continue;
        }
        return declared_type_of(header);
    }
    None
}

pub struct Localizing {
    calls: HashSet<String>,
    labels: HashSet<(String, String)>,
}

fn owner_at(owners: &[(usize, String)], position: usize) -> String {
    owners
        .iter()
        .rev()
        .find(|(start, _)| *start < position)
        .map(|(_, name)| name.clone())
        .unwrap_or_default()
}

fn parameters(list: &str) -> Vec<String> {
    PARAMETER
        .captures_iter(list)
        .map(|found| found[1].to_string())
        .collect()
}

pub fn localizing_names(sources: &[&str]) -> Localizing {
    let mut calls: HashSet<String> = LOCALIZING_CALLS
        .iter()
        .map(|name| name.to_string())
        .collect();
    let mut labels = HashSet::new();
    for source in sources {
        let owners: Vec<(usize, String)> = OWNER
            .captures_iter(source)
            .map(|found| (found.get(0).expect("a match").start(), found[1].to_string()))
            .collect();
        for found in UNLABELED.captures_iter(source) {
            let start = found.get(0).expect("a match").start();
            match found
                .get(1)
                .map(|name| name.as_str())
                .filter(|name| !name.is_empty())
            {
                Some(name) => calls.insert(name.to_string()),
                None => calls.insert(owner_at(&owners, start)),
            };
        }
        for found in FUNCTION.captures_iter(source) {
            for name in parameters(&found[2]) {
                labels.insert((found[1].to_string(), name));
            }
        }
        for found in MEMBER.captures_iter(source) {
            let owner = owner_at(&owners, found.get(0).expect("a match").start());
            let names = match found.get(1) {
                Some(name) if !name.as_str().is_empty() => vec![name.as_str().to_string()],
                _ => parameters(found.get(2).map_or("", |list| list.as_str())),
            };
            for name in names {
                labels.insert((owner.clone(), name));
            }
        }
    }
    Localizing { calls, labels }
}

fn ternary_of_literals(source: &str, literal: &Literal, argument: &str) -> bool {
    if OPEN_TERNARY.is_match(argument) {
        return ELSE_LITERAL.is_match(source.get(literal.end..).unwrap_or(""));
    }
    if OPEN_ELSE.is_match(argument) && argument.contains('?') {
        return LITERAL_THEN.is_match(argument);
    }
    !argument.contains('?')
}

fn innermost(literal: &Literal) -> Option<&Frame> {
    literal.frames.last()
}

fn label_of(argument: &str) -> Option<String> {
    LABEL
        .exact
        .captures(argument)
        .ok()
        .flatten()
        .and_then(|found| found.get(1).map(|label| label.as_str().to_string()))
}

fn not_shown(source: &str, literal: &Literal) -> bool {
    let Some(frame) = innermost(literal).filter(|frame| frame.kind == Kind::Paren) else {
        return false;
    };
    let label = label_of(argument_text(source, literal, frame));
    if let Some(label) = &label {
        if CATALOG_LABELS.contains(&label.as_str()) || OPT_OUT_LABELS.contains(&label.as_str()) {
            return true;
        }
    }
    let name = callee(source, frame.pos);
    DIAGNOSTIC_CALLS.contains(&name)
        || label.is_some_and(|label| DIAGNOSTIC_ARGUMENTS.contains(&(name, label.as_str())))
}

fn is_labeled_key(names: &Localizing, name: &str, label: &str) -> bool {
    names
        .labels
        .contains(&(name.to_string(), label.to_string()))
        || SWIFTUI_LABELS.contains(&(name, label))
}

fn is_argument_key(source: &str, literal: &Literal, frame: &Frame, names: &Localizing) -> bool {
    let argument = argument_text(source, literal, frame);
    if argument.contains("??")
        || argument.contains('+')
        || !ternary_of_literals(source, literal, argument)
    {
        return false;
    }
    let name = callee(source, frame.pos);
    match label_of(argument) {
        Some(label) => is_labeled_key(names, name, &label),
        None => names.calls.contains(name),
    }
}

// A literal inside an array that a labeled call takes as localized strings,
// such as `AppShortcut(phrases: ["..."])`.
fn is_localized_array(source: &str, literal: &Literal) -> bool {
    let frames = &literal.frames;
    let (Some(bracket), count) = (frames.last(), frames.len()) else {
        return false;
    };
    if bracket.kind != Kind::Bracket || count < 2 {
        return false;
    }
    let paren = &frames[count - 2];
    if paren.kind != Kind::Paren {
        return false;
    }
    let argument = source
        .get(paren.argument_start()..bracket.pos)
        .unwrap_or("");
    let Some(label) = label_of(argument) else {
        return false;
    };
    LOCALIZED_ARRAY_LABELS.contains(&(callee(source, paren.pos), label.as_str()))
}

fn is_catalog_key(source: &str, literal: &Literal, names: &Localizing) -> bool {
    let frame = innermost(literal);
    match frame.map(|frame| frame.kind) {
        Some(Kind::Interpolation) => return false,
        Some(Kind::Paren) => {
            return is_argument_key(source, literal, frame.expect("a frame"), names)
        }
        Some(Kind::Bracket) if is_localized_array(source, literal) => return true,
        _ => {}
    }
    let statement = statement_text(source, literal, frame);
    if TYPED_BINDING.is_match(statement) {
        return true;
    }
    if statement.contains("??") || hit(&BARE_ASSIGNMENT, statement) {
        return false;
    }
    block_type(source, &literal.frames).is_some_and(|kind| LOCALIZED_TYPES.contains(&kind.as_str()))
}

pub fn line_of(source: &str, literal: &Literal) -> usize {
    super::text::line_at(source, literal.start)
}

pub fn plain_copy(source: &str, names: &Localizing) -> Vec<(usize, String)> {
    let lines: Vec<&str> = source.split('\n').collect();
    let debug = debug_lines(source);
    let mut hits = Vec::new();
    for literal in literals(source) {
        if !is_copy(&literal) || not_shown(source, &literal) {
            continue;
        }
        let number = line_of(source, &literal);
        if debug.contains(&number) || (number > 1 && NOT_COPY_PRAGMA.is_match(lines[number - 2])) {
            continue;
        }
        if !is_catalog_key(source, &literal, names) {
            hits.push((number, literal.text()));
        }
    }
    hits
}

pub fn catalog_keys(source: &str, names: &Localizing) -> Vec<Literal> {
    literals(source)
        .into_iter()
        .filter(|literal| {
            LETTER.is_match(&literal.text())
                && !literal.raw.starts_with('\n')
                && !not_shown(source, literal)
                && is_catalog_key(source, literal, names)
        })
        .collect()
}

pub fn debug_lines(source: &str) -> HashSet<usize> {
    let mut inside = HashSet::new();
    let mut stack: Vec<bool> = Vec::new();
    for (index, line) in source.split('\n').enumerate() {
        let directive = line.trim();
        if directive.starts_with("#if") {
            stack.push(directive == "#if DEBUG");
        } else if (directive.starts_with("#else") || directive.starts_with("#elseif"))
            && !stack.is_empty()
        {
            *stack.last_mut().expect("a branch") = false;
        } else if directive.starts_with("#endif") && !stack.is_empty() {
            stack.pop();
        } else if stack.iter().any(|debug| *debug) {
            inside.insert(index + 1);
        }
    }
    inside
}
