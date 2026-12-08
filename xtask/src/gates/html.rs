use std::collections::HashMap;
use std::sync::LazyLock;

use regex::Regex;

use super::html_entities::{NAMED, WINDOWS_1252};
use super::text::{chars_before, plain, py_strip};

#[derive(Debug, PartialEq)]
pub enum Event {
    Start {
        tag: String,
        attributes: Vec<(String, Option<String>)>,
        line: usize,
    },
    End {
        tag: String,
    },
    Data(String),
}

const RAWTEXT: [&str; 6] = ["script", "style", "xmp", "iframe", "noembed", "noframes"];
const RCDATA: [&str; 2] = ["textarea", "title"];

static ENTITIES: LazyLock<HashMap<String, &'static str>> = LazyLock::new(|| {
    let mut map = HashMap::new();
    for entry in NAMED.split(' ').filter(|entry| !entry.is_empty()) {
        let (name, value) = entry.split_once('=').expect("an entity entry");
        match name.strip_suffix('*') {
            Some(legacy) => {
                map.insert(legacy.to_string(), value);
                map.insert(format!("{legacy};"), value);
            }
            None => {
                map.insert(format!("{name};"), value);
            }
        }
    }
    map
});
static CHARREF: LazyLock<Regex> =
    LazyLock::new(|| plain(r"&(#[0-9]+;?|#[xX][0-9a-fA-F]+;?|[^\t\n\x0c <&#;]{1,32};?)"));
static ATTRIBUTE_CHARREF: LazyLock<Regex> =
    LazyLock::new(|| plain(r"&(#[0-9]+|#[xX][0-9a-fA-F]+|[a-zA-Z][a-zA-Z0-9]*)[;=]?"));
static COMMENT_CLOSE: LazyLock<Regex> = LazyLock::new(|| plain(r"--!?>"));

pub fn unescape(text: &str) -> String {
    if !text.contains('&') {
        return text.to_string();
    }
    CHARREF
        .replace_all(text, |found: &regex::Captures| reference(&found[1]))
        .into_owned()
}

fn reference(body: &str) -> String {
    if let Some(number) = body.strip_prefix('#') {
        let number = number.trim_end_matches(';');
        let value = match number.strip_prefix(['x', 'X']) {
            Some(hex) => u64::from_str_radix(hex, 16),
            None => number.parse::<u64>(),
        }
        .unwrap_or(u64::MAX);
        return character(value);
    }
    if let Some(value) = ENTITIES.get(body) {
        return value.to_string();
    }
    let chars: Vec<(usize, char)> = body.char_indices().collect();
    for length in (2..chars.len()).rev() {
        let cut = chars[length].0;
        if let Some(value) = ENTITIES.get(&body[..cut]) {
            return format!("{value}{}", &body[cut..]);
        }
    }
    format!("&{body}")
}

fn character(value: u64) -> String {
    match value {
        0 => "\u{fffd}".to_string(),
        0x0d => "\r".to_string(),
        0x80..=0x9f => WINDOWS_1252
            .chars()
            .nth((value - 0x80) as usize)
            .expect("a Windows-1252 entry")
            .to_string(),
        0xd800..=0xdfff => "\u{fffd}".to_string(),
        _ if value > 0x10ffff => "\u{fffd}".to_string(),
        0x1..=0x8 | 0xb | 0xe..=0x1f | 0x7f | 0xfdd0..=0xfdef => String::new(),
        _ if value & 0xfffe == 0xfffe => String::new(),
        _ => char::from_u32(value as u32)
            .map(String::from)
            .unwrap_or_default(),
    }
}

fn unescape_attribute(value: &str) -> String {
    ATTRIBUTE_CHARREF
        .replace_all(value, |found: &regex::Captures| {
            let whole = &found[0];
            if whole.starts_with("&#") {
                return unescape(whole);
            }
            if !whole.ends_with('=') && ENTITIES.contains_key(&whole[1..]) {
                return unescape(whole);
            }
            whole.to_string()
        })
        .into_owned()
}

fn space(byte: u8) -> bool {
    matches!(byte, b'\t' | b'\n' | b'\r' | 0x0c | b' ')
}

fn letter(byte: Option<&u8>) -> bool {
    byte.is_some_and(u8::is_ascii_alphabetic)
}

struct Value {
    end: usize,
    start: usize,
}

struct Attribute {
    name_end: usize,
    value: Option<Value>,
    end: usize,
}

struct Scanner<'a> {
    bytes: &'a [u8],
}

impl Scanner<'_> {
    fn at(&self, index: usize) -> Option<u8> {
        self.bytes.get(index).copied()
    }

    fn skip(&self, mut index: usize, keep: impl Fn(u8) -> bool) -> usize {
        while self.at(index).is_some_and(&keep) {
            index += 1;
        }
        index
    }

    fn tag_name_end(&self, start: usize) -> usize {
        self.skip(start + 1, |byte| {
            !space(byte) && byte != b'/' && byte != b'>'
        })
    }

    fn find(&self, from: usize, wanted: u8) -> Option<usize> {
        self.bytes
            .get(from..)?
            .iter()
            .position(|byte| *byte == wanted)
            .map(|offset| from + offset)
    }

    fn value(&self, after_name: usize) -> Option<Value> {
        let equals = self.skip(after_name, space);
        if self.at(equals) != Some(b'=') {
            return None;
        }
        let first = equals + 1;
        let start = self.skip(first, space);
        match self.at(start) {
            Some(quote @ (b'\'' | b'"')) => match self.find(start + 1, quote) {
                Some(close) => Some(Value {
                    start,
                    end: close + 1,
                }),
                None if start > first => Some(Value {
                    start: start - 1,
                    end: start - 1,
                }),
                None => None,
            },
            _ => Some(Value {
                start,
                end: self.skip(start, |byte| !space(byte) && byte != b'>'),
            }),
        }
    }

    fn attribute(
        &self,
        start: usize,
        trailing: impl Fn(&Self, usize) -> usize,
    ) -> Option<Attribute> {
        let before = start.checked_sub(1).and_then(|index| self.at(index))?;
        if !matches!(before, b'\'' | b'"' | b'/') && !space(before) {
            return None;
        }
        let first = self.at(start)?;
        if space(first) || first == b'/' || first == b'>' {
            return None;
        }
        let name_end = self.skip(start + 1, |byte| {
            !space(byte) && byte != b'/' && byte != b'=' && byte != b'>'
        });
        let value = self.value(name_end);
        let after = value.as_ref().map_or(name_end, |value| value.end);
        Some(Attribute {
            name_end,
            value,
            end: trailing(self, after),
        })
    }

    fn loose_trailing(&self, index: usize) -> usize {
        self.skip(index, |byte| space(byte) || byte == b'/')
    }

    fn strict_trailing(&self, mut index: usize) -> usize {
        loop {
            match self.at(index) {
                Some(byte) if space(byte) => index += 1,
                Some(b'/') if self.at(index + 1) != Some(b'>') => index += 1,
                _ => return index,
            }
        }
    }

    fn tag_end(&self, start: usize) -> usize {
        let mut index = self.loose_trailing(self.tag_name_end(start));
        while let Some(attribute) = self.attribute(index, Self::loose_trailing) {
            index = attribute.end;
        }
        if self.at(index) == Some(b'>') {
            index += 1;
        }
        index
    }
}

struct Tokenizer<'a> {
    text: &'a str,
    scan: Scanner<'a>,
    events: Vec<Event>,
    rawtext: Option<(String, bool)>,
    line: usize,
    counted: usize,
}

pub fn parse(text: &str) -> Vec<Event> {
    let mut tokenizer = Tokenizer {
        text,
        scan: Scanner {
            bytes: text.as_bytes(),
        },
        events: Vec::new(),
        rawtext: None,
        line: 1,
        counted: 0,
    };
    tokenizer.run();
    tokenizer.events
}

impl Tokenizer<'_> {
    fn line_at(&mut self, index: usize) -> usize {
        self.line += self.text.as_bytes()[self.counted..index]
            .iter()
            .filter(|byte| **byte == b'\n')
            .count();
        self.counted = index;
        self.line
    }

    fn data(&mut self, from: usize, to: usize, escapable: bool) {
        let raw = &self.text[from..to];
        let data = if escapable {
            unescape(raw)
        } else {
            raw.to_string()
        };
        self.events.push(Event::Data(data));
    }

    fn next_stop(&self, from: usize) -> Option<usize> {
        let length = self.text.len();
        match &self.rawtext {
            None => match self.scan.find(from, b'<') {
                Some(stop) => Some(stop),
                None => {
                    let window = from.max(chars_before(self.text, length, 34));
                    let amp = self.text[window..].rfind('&').map(|at| window + at);
                    match amp {
                        Some(amp)
                            if !self.text[amp..].bytes().any(|byte| {
                                matches!(byte, b'\t' | b'\n' | b'\r' | 0x0c | b' ' | b';')
                            }) =>
                        {
                            None
                        }
                        _ => Some(length),
                    }
                }
            },
            Some((element, _)) if element == "plaintext" => Some(length),
            Some((element, _)) => self.rawtext_end(from, element),
        }
    }

    fn rawtext_end(&self, from: usize, element: &str) -> Option<usize> {
        let bytes = self.text.as_bytes();
        let mut index = from;
        while let Some(open) = self.scan.find(index, b'<') {
            let name_start = open + 2;
            let name_end = name_start + element.len();
            let closes = bytes.get(open + 1) == Some(&b'/')
                && bytes
                    .get(name_start..name_end)
                    .is_some_and(|name| name.eq_ignore_ascii_case(element.as_bytes()))
                && bytes
                    .get(name_end)
                    .is_some_and(|byte| space(*byte) || *byte == b'/' || *byte == b'>');
            if closes {
                return Some(open);
            }
            index = open + 1;
        }
        None
    }

    fn run(&mut self) {
        let length = self.text.len();
        let mut index = 0;
        while index < length {
            let Some(stop) = self.next_stop(index) else {
                break;
            };
            if index < stop {
                let escapable = self
                    .rawtext
                    .as_ref()
                    .is_none_or(|(_, escapable)| *escapable);
                self.data(index, stop, escapable);
            }
            index = stop;
            if index == length {
                break;
            }
            let rest = &self.text[index..];
            let next = if letter(self.scan.bytes.get(index + 1)) {
                self.start_tag(index)
            } else if rest.starts_with("</") {
                self.end_tag(index)
            } else if rest.starts_with("<!--") {
                self.comment(index)
            } else if rest.starts_with("<?") {
                self.scan.find(index + 2, b'>').map(|close| close + 1)
            } else if rest.starts_with("<!") {
                self.declaration(index)
            } else if index + 1 < length {
                self.events.push(Event::Data("<".to_string()));
                Some(index + 1)
            } else {
                None
            };
            match next {
                Some(next) => index = next,
                None => break,
            }
        }
    }

    fn start_tag(&mut self, start: usize) -> Option<usize> {
        let end = self.scan.tag_end(start + 1);
        if self.scan.at(end - 1) != Some(b'>') {
            return None;
        }
        let name_end = self.scan.tag_name_end(start + 1);
        let tag = self.text[start + 1..name_end].to_lowercase();
        let mut index = self.scan.strict_trailing(name_end);
        let mut attributes = Vec::new();
        while index < end {
            let Some(attribute) = self.scan.attribute(index, Scanner::strict_trailing) else {
                break;
            };
            let name = self.text[index..attribute.name_end].to_lowercase();
            let value = attribute.value.map(|value| {
                let raw = &self.text[value.start..value.end];
                let unquoted = if raw.len() >= 2
                    && (raw.starts_with('\'') && raw.ends_with('\'')
                        || raw.starts_with('"') && raw.ends_with('"'))
                {
                    &raw[1..raw.len() - 1]
                } else {
                    raw
                };
                if unquoted.is_empty() {
                    String::new()
                } else {
                    unescape_attribute(unquoted)
                }
            });
            attributes.push((name, value));
            index = attribute.end;
        }
        let closing = py_strip(&self.text[index..end]);
        if closing != ">" && closing != "/>" {
            self.data(start, end, false);
            return Some(end);
        }
        let line = self.line_at(start);
        self.events.push(Event::Start {
            tag: tag.clone(),
            attributes,
            line,
        });
        if closing.ends_with("/>") {
            self.events.push(Event::End { tag });
        } else if RAWTEXT.contains(&tag.as_str()) || tag == "plaintext" {
            self.rawtext = Some((tag, false));
        } else if RCDATA.contains(&tag.as_str()) {
            self.rawtext = Some((tag, true));
        }
        Some(end)
    }

    fn end_tag(&mut self, start: usize) -> Option<usize> {
        self.scan.find(start + 2, b'>')?;
        if !letter(self.scan.bytes.get(start + 2)) {
            if self.scan.at(start + 2) == Some(b'>') {
                return Some(start + 3);
            }
            return self.scan.find(start + 2, b'>').map(|close| close + 1);
        }
        let end = self.scan.tag_end(start + 2);
        if self.scan.at(end - 1) != Some(b'>') {
            return None;
        }
        let name_end = self.scan.tag_name_end(start + 2);
        let tag = self.text[start + 2..name_end].to_lowercase();
        self.events.push(Event::End { tag });
        self.rawtext = None;
        Some(end)
    }

    fn comment(&self, start: usize) -> Option<usize> {
        let body = start + 4;
        let rest = &self.text[body..];
        if rest.starts_with('>') {
            return Some(body + 1);
        }
        if rest.starts_with("->") {
            return Some(body + 2);
        }
        COMMENT_CLOSE.find(rest).map(|close| body + close.end())
    }

    fn declaration(&self, start: usize) -> Option<usize> {
        let rest = &self.text[start..];
        if let Some(body) = rest.strip_prefix("<![CDATA[") {
            return body.find("]]>").map(|close| start + 9 + close + 3);
        }
        if rest.len() >= 9 && rest.as_bytes()[..9].eq_ignore_ascii_case(b"<!doctype") {
            return self.scan.find(start + 9, b'>').map(|close| close + 1);
        }
        self.scan.find(start + 2, b'>').map(|close| close + 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn start(tag: &str, attributes: &[(&str, Option<&str>)], line: usize) -> Event {
        Event::Start {
            tag: tag.to_string(),
            attributes: attributes
                .iter()
                .map(|(name, value)| (name.to_string(), value.map(str::to_string)))
                .collect(),
            line,
        }
    }

    fn end(tag: &str) -> Event {
        Event::End {
            tag: tag.to_string(),
        }
    }

    fn data(text: &str) -> Event {
        Event::Data(text.to_string())
    }

    #[test]
    fn tags_attributes_data_and_lines() {
        assert_eq!(
            parse("<!doctype html>\n<P Class=\"a b\" id=x hidden>Hi &amp; bye</p>\n<br/><img src='y' />"),
            vec![
                data("\n"),
                start("p", &[("class", Some("a b")), ("id", Some("x")), ("hidden", None)], 2),
                data("Hi & bye"),
                end("p"),
                data("\n"),
                start("br", &[], 3),
                end("br"),
                start("img", &[("src", Some("y"))], 3),
                end("img"),
            ]
        );
    }

    #[test]
    fn comments_declarations_and_instructions_are_dropped() {
        assert_eq!(
            parse("a<!-- x <p> -->b<!---->c<!-->d<?pi x?>e<![CDATA[<p>]]>f<!bogus>g</>h</ x>i"),
            vec![
                data("a"),
                data("b"),
                data("c"),
                data("d"),
                data("e"),
                data("f"),
                data("g"),
                data("h"),
                data("i"),
            ]
        );
    }

    #[test]
    fn script_and_style_are_raw_text() {
        assert_eq!(
            parse("<script>if (a < b && c) { x = '</p>'; }</script >x<title>A &amp; B</title>"),
            vec![
                start("script", &[], 1),
                data("if (a < b && c) { x = '</p>'; }"),
                end("script"),
                data("x"),
                start("title", &[], 1),
                data("A & B"),
                end("title"),
            ]
        );
    }

    #[test]
    fn character_references_follow_html_unescape() {
        assert_eq!(
            unescape("&middot; &quot;x&quot; &#x27;&#39; &copy2026 &nbsp;&bogus; &#128; &#0; &amp"),
            "\u{b7} \"x\" '' \u{a9}2026 \u{a0}&bogus; \u{20ac} \u{fffd} &"
        );
        assert_eq!(
            unescape("&#x110000; &#xd800; &#1; &#65"),
            "\u{fffd} \u{fffd}  A"
        );
    }

    #[test]
    fn attribute_references_need_an_exact_name() {
        assert_eq!(
            parse("<a title=\"&amp;x &ampx &copy= &#65;\" class=a&amp;b>"),
            vec![start(
                "a",
                &[("title", Some("&x &ampx &copy= A")), ("class", Some("a&b"))],
                1
            )]
        );
    }

    #[test]
    fn a_stray_angle_bracket_is_data() {
        assert_eq!(
            parse("a < b <3 c<"),
            vec![data("a "), data("<"), data(" b "), data("<"), data("3 c")]
        );
    }

    #[test]
    fn an_unterminated_tag_stops_the_parse() {
        assert_eq!(parse("a<p class=\"x>b"), vec![data("a")]);
        assert_eq!(parse("a<p class=\"x\"b"), vec![data("a")]);
    }

    #[test]
    fn trailing_text_waits_when_a_reference_may_be_cut() {
        assert_eq!(parse("<p>x &amp"), vec![start("p", &[], 1)]);
        assert_eq!(parse("<p>x &amp;"), vec![start("p", &[], 1), data("x &")]);
    }

    #[test]
    fn a_value_with_an_unclosed_quote_after_a_space_is_empty() {
        assert_eq!(
            parse("<p a= \"x>y</p>"),
            vec![
                start("p", &[("a", Some("")), ("\"x", None)], 1),
                data("y"),
                end("p"),
            ]
        );
    }
}
