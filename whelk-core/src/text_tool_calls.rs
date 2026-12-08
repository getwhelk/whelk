use serde_json::{Map, Value};

const OPEN: &str = "<tool_call>";
const CLOSE: &str = "</tool_call>";
const MAX_CALL_BYTES: usize = 4 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TextPiece {
    Text(String),
    Call { name: String, arguments: String },
}

#[derive(Debug, Default)]
pub struct TextToolCallScanner {
    pending: String,
    in_call: bool,
    line: Line,
}

#[derive(Debug, Clone)]
struct Line {
    blank: bool,
    head: String,
    fenced: bool,
}

impl Default for Line {
    fn default() -> Self {
        Line {
            blank: true,
            head: String::new(),
            fenced: false,
        }
    }
}

impl Line {
    fn feed(&mut self, text: &str) {
        for c in text.chars() {
            if c == '\n' {
                if self.head == "```" {
                    self.fenced = !self.fenced;
                }
                self.blank = true;
                self.head.clear();
            } else if !(self.blank && (c == ' ' || c == '\t')) {
                self.blank = false;
                if self.head.len() < 3 {
                    self.head.push(c);
                }
            }
        }
    }

    fn opens_call(&self) -> bool {
        self.blank && !self.fenced
    }

    fn end_call(&mut self) {
        self.blank = true;
        self.head.clear();
    }
}

enum Opening {
    At(usize),
    Partial(usize),
    Absent,
}

impl TextToolCallScanner {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, chunk: &str) -> Vec<TextPiece> {
        self.pending.push_str(chunk);
        let mut pieces = Vec::new();
        loop {
            if self.in_call {
                if let Some(end) = self.pending.find(CLOSE) {
                    let body: String = self.pending.drain(..end + CLOSE.len()).collect();
                    let body = &body[..end];
                    self.in_call = false;
                    match parse_call(body) {
                        Some(call) => self.call(call, &mut pieces),
                        None => self.text(format!("{OPEN}{body}{CLOSE}"), &mut pieces),
                    }
                    continue;
                }
                if self.pending.len() > MAX_CALL_BYTES {
                    self.in_call = false;
                    let body = std::mem::take(&mut self.pending);
                    self.text(format!("{OPEN}{body}"), &mut pieces);
                }
                break;
            }
            match self.opening() {
                Opening::At(at) => {
                    let before: String = self.pending.drain(..at + OPEN.len()).collect();
                    self.text(before[..at].to_string(), &mut pieces);
                    self.in_call = true;
                }
                Opening::Partial(at) => {
                    let before: String = self.pending.drain(..at).collect();
                    self.text(before, &mut pieces);
                    break;
                }
                Opening::Absent => {
                    let all = std::mem::take(&mut self.pending);
                    self.text(all, &mut pieces);
                    break;
                }
            }
        }
        pieces
    }

    pub fn finish(&mut self, parse_open_call: bool) -> Vec<TextPiece> {
        let rest = std::mem::take(&mut self.pending);
        let mut pieces = Vec::new();
        if std::mem::take(&mut self.in_call) {
            match parse_call(&rest).filter(|_| parse_open_call) {
                Some(call) => self.call(call, &mut pieces),
                None => self.text(format!("{OPEN}{rest}"), &mut pieces),
            }
        } else {
            self.text(rest, &mut pieces);
        }
        pieces
    }

    fn call(&mut self, call: TextPiece, pieces: &mut Vec<TextPiece>) {
        self.line.end_call();
        pieces.push(call);
    }

    fn text(&mut self, text: String, pieces: &mut Vec<TextPiece>) {
        if text.is_empty() {
            return;
        }
        self.line.feed(&text);
        match pieces.last_mut() {
            Some(TextPiece::Text(last)) => last.push_str(&text),
            _ => pieces.push(TextPiece::Text(text)),
        }
    }

    fn opening(&self) -> Opening {
        let mut line = self.line.clone();
        let mut fed = 0;
        for (at, _) in self.pending.match_indices('<') {
            line.feed(&self.pending[fed..at]);
            fed = at;
            if !line.opens_call() {
                continue;
            }
            let rest = &self.pending[at..];
            if rest.starts_with(OPEN) {
                return Opening::At(at);
            }
            if OPEN.starts_with(rest) {
                return Opening::Partial(at);
            }
        }
        Opening::Absent
    }
}

fn parse_call(body: &str) -> Option<TextPiece> {
    let body = body.trim();
    let (name, arguments) = if body.starts_with('{') {
        json_call(body)?
    } else {
        xml_call(body)?
    };
    if name.is_empty() || name.contains(|c: char| c.is_whitespace() || c == '<' || c == '>') {
        return None;
    }
    Some(TextPiece::Call {
        name,
        arguments: Value::Object(arguments).to_string(),
    })
}

fn json_call(body: &str) -> Option<(String, Map<String, Value>)> {
    let Value::Object(mut call) = serde_json::from_str(body).ok()? else {
        return None;
    };
    let name = call.get("name")?.as_str()?.trim().to_string();
    let arguments = match call
        .remove("arguments")
        .or_else(|| call.remove("parameters"))
    {
        None | Some(Value::Null) => Map::new(),
        Some(Value::Object(arguments)) => arguments,
        Some(Value::String(encoded)) => match serde_json::from_str(&encoded).ok()? {
            Value::Object(arguments) => arguments,
            _ => return None,
        },
        Some(_) => return None,
    };
    Some((name, arguments))
}

fn xml_call(body: &str) -> Option<(String, Map<String, Value>)> {
    let (name, mut rest) = body.strip_prefix("<function=")?.split_once('>')?;
    let mut arguments = Map::new();
    loop {
        rest = rest.trim_start();
        if let Some(after) = rest.strip_prefix("</function>") {
            return after
                .trim()
                .is_empty()
                .then(|| (name.trim().to_string(), arguments));
        }
        let (key, after) = rest.strip_prefix("<parameter=")?.split_once('>')?;
        let (value, after) = after.split_once("</parameter>")?;
        let key = key.trim();
        if key.is_empty() || key.contains('<') {
            return None;
        }
        arguments.insert(key.to_string(), parameter_value(value));
        rest = after;
    }
}

fn parameter_value(raw: &str) -> Value {
    let raw = raw.strip_prefix('\n').unwrap_or(raw);
    let raw = raw.strip_suffix('\n').unwrap_or(raw);
    match serde_json::from_str::<Value>(raw.trim()) {
        Ok(value @ (Value::Number(_) | Value::Bool(_) | Value::Object(_) | Value::Array(_))) => {
            value
        }
        _ => Value::String(raw.to_string()),
    }
}
