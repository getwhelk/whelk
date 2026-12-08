use std::collections::BTreeSet;
use std::sync::LazyLock;

use regex::Regex;

use super::text::{
    files_under, is_py_space, line_number, line_starts, plain, py_split, py_strip, read_text,
    relative,
};
use super::Outcome;
use crate::tree::Tree;

const ONES: [&str; 20] = [
    "zero",
    "one",
    "two",
    "three",
    "four",
    "five",
    "six",
    "seven",
    "eight",
    "nine",
    "ten",
    "eleven",
    "twelve",
    "thirteen",
    "fourteen",
    "fifteen",
    "sixteen",
    "seventeen",
    "eighteen",
    "nineteen",
];
const TENS: [&str; 8] = [
    "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety",
];

static DOLLAR_FIGURE: LazyLock<Regex> = LazyLock::new(|| plain(r"\$(\d[\d,]*)"));
static DOLLAR_WORDS: LazyLock<Regex> =
    LazyLock::new(|| plain(r"(?i)\b((?:[a-z]+[- ])*[a-z]+) dollars\b"));
static SEATS: LazyLock<Regex> =
    LazyLock::new(|| plain(r"(?i)\b((?:[a-z]+[- ])*[a-z]+|\d+) seats\b"));
static RELEASE_PLATE: LazyLock<Regex> = LazyLock::new(|| plain(r#"<p class="plate-no">v\d"#));
static PLATE_SECTION: LazyLock<Regex> =
    LazyLock::new(|| plain(r#"<section class="plate-section""#));

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Dollars,
    Seats,
}

enum Value {
    Number(String),
    Phrase(String),
}

struct Claim {
    line: usize,
    kind: Kind,
    value: Value,
    context: String,
}

pub fn run(tree: &Tree, _: &[String]) -> Outcome {
    let site = tree.path("site");
    let mut pages = Vec::new();
    for path in files_under(&site, &|name| name.ends_with(".html")) {
        if path.parent() != Some(site.as_path()) {
            continue;
        }
        match read_text(&path) {
            Ok(text) => pages.push((relative(&tree.root, &path), text)),
            Err(problem) => return Outcome::fail(vec![format!("lint-pricing: {problem}")]),
        }
    }
    let findings = check(&pages);
    if findings.is_empty() {
        return Outcome::pass(vec![
            "each price on a page is the Enterprise seat price.".to_string()
        ]);
    }
    let count = findings.len();
    let mut lines: Vec<String> = findings
        .into_iter()
        .map(|(path, line, message)| format!("{path}:{line}: {message}"))
        .collect();
    lines.push(String::new());
    lines.push(format!(
        "{count} price claim(s) on a page that are not the Enterprise seat price (F4)."
    ));
    Outcome::fail(lines)
}

const SEAT_PRICES: [&str; 2] = ["25", "250"];
const SEAT_PRICE: &str = "$25 per seat per month, or $250 per seat per year";

fn check(pages: &[(String, String)]) -> Vec<(String, usize, String)> {
    let mut findings = BTreeSet::new();
    for (path, html) in pages {
        for claim in claims(&without_released_entries(html)) {
            let value = match claim.value {
                Value::Number(number) => number,
                Value::Phrase(phrase) => match trailing(&phrase) {
                    Some(phrase) => phrase,
                    None => continue,
                },
            };
            if claim.kind == Kind::Dollars && SEAT_PRICES.contains(&value.as_str()) {
                continue;
            }
            let message = if claim.kind == Kind::Dollars {
                format!("'{value}' is a price that is not the seat price. Quote only {SEAT_PRICE}")
            } else {
                format!("'{value}' is a seat count, and Enterprise has no seat minimum. Quote only {SEAT_PRICE}")
            };
            findings.insert((
                path.clone(),
                claim.line,
                format!("{message} (F4, ADR-0189): {}", claim.context),
            ));
        }
    }
    findings.into_iter().collect()
}

struct Flat {
    text: String,
    char_at_byte: Vec<usize>,
    chars: Vec<char>,
    origin: Vec<usize>,
}

fn flatten(html: &str) -> Flat {
    let mut text = String::with_capacity(html.len());
    let mut origin = Vec::new();
    let mut previous_space = false;
    for (index, char) in html.char_indices() {
        if is_py_space(char) {
            if previous_space {
                continue;
            }
            text.push(' ');
            previous_space = true;
        } else {
            text.push(char);
            previous_space = false;
        }
        origin.push(index);
    }
    let mut char_at_byte = vec![0; text.len() + 1];
    let mut count = 0;
    for (byte, char) in text.char_indices() {
        for slot in &mut char_at_byte[byte..byte + char.len_utf8()] {
            *slot = count;
        }
        count += 1;
    }
    char_at_byte[text.len()] = count;
    let chars = text.chars().collect();
    Flat {
        text,
        char_at_byte,
        chars,
        origin,
    }
}

fn claims(html: &str) -> Vec<Claim> {
    let flat = flatten(html);
    let starts = line_starts(html);
    let line_of = |byte: usize| {
        let offset = flat.char_at_byte[byte];
        let raw = flat.origin.get(offset).copied().unwrap_or(html.len());
        line_number(&starts, raw)
    };
    let context = |byte: usize| {
        let offset = flat.char_at_byte[byte];
        let from = offset.saturating_sub(60);
        let to = (offset + 60).min(flat.chars.len());
        let window: String = flat.chars[from..to].iter().collect();
        py_strip(&window).to_string()
    };
    let mut out = Vec::new();
    for found in DOLLAR_FIGURE.captures_iter(&flat.text) {
        let start = found.get(0).expect("a match").start();
        out.push(Claim {
            line: line_of(start),
            kind: Kind::Dollars,
            value: Value::Number(integer(&found[1].replace(',', ""))),
            context: context(start),
        });
    }
    for found in DOLLAR_WORDS.captures_iter(&flat.text) {
        let start = found.get(0).expect("a match").start();
        out.push(Claim {
            line: line_of(start),
            kind: Kind::Dollars,
            value: Value::Phrase(found[1].to_lowercase()),
            context: context(start),
        });
    }
    for found in SEATS.captures_iter(&flat.text) {
        let start = found.get(0).expect("a match").start();
        let token = found[1].to_lowercase();
        let value = if !token.is_empty() && token.chars().all(char::is_numeric) {
            Value::Number(integer(&token))
        } else {
            Value::Phrase(token)
        };
        out.push(Claim {
            line: line_of(start),
            kind: Kind::Seats,
            value,
            context: context(start),
        });
    }
    out
}

fn integer(digits: &str) -> String {
    let ascii: String = digits
        .chars()
        .map(|char| {
            char.to_digit(10)
                .map_or(char, |digit| char::from(b'0' + digit as u8))
        })
        .collect();
    let trimmed = ascii.trim_start_matches('0');
    if trimmed.is_empty() {
        "0".to_string()
    } else {
        trimmed.to_string()
    }
}

fn trailing(phrase: &str) -> Option<String> {
    let spaced = phrase.replace('-', " ");
    let last = *py_split(&spaced).last()?;
    let number =
        ONES.contains(&last) || TENS.contains(&last) || last == "hundred" || last == "thousand";
    number.then(|| phrase.to_string())
}

fn without_released_entries(html: &str) -> String {
    let bytes = html.as_bytes();
    let mut blank = vec![false; html.len()];
    for found in PLATE_SECTION.find_iter(html) {
        let start = found.start();
        let mut depth: i64 = 0;
        let mut index = start;
        while index < bytes.len() {
            let rest = &bytes[index..];
            if rest.starts_with(b"<section") {
                depth += 1;
                index += "<section".len();
                continue;
            }
            if rest.starts_with(b"</section>") {
                depth -= 1;
                index += "</section>".len();
                if depth == 0 {
                    break;
                }
                continue;
            }
            index += 1;
        }
        if depth != 0 || !RELEASE_PLATE.is_match(&html[start..index]) {
            continue;
        }
        for slot in &mut blank[start..index] {
            *slot = true;
        }
    }
    html.char_indices()
        .map(|(byte, char)| {
            if blank[byte] && !is_py_space(char) {
                ' '
            } else {
                char
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn count(html: &str) -> usize {
        check(&[("x.html".to_string(), html.to_string())]).len()
    }

    #[test]
    fn each_self_test_case() {
        let cases = [
            ("free-and-open copy passes", "<p>Free and open for everyone.</p>", 0),
            ("a per-seat price is caught", "<p>$19 a seat, monthly</p>", 1),
            ("a total and a floor are two findings", "<p>Five seats, $95 a month</p>", 2),
            ("a seat floor alone is caught", "<p>sold five seats at a time</p>", 1),
            (
                "a spelled-out price is caught",
                "<p>priced per seat at nineteen dollars a month</p>",
                1,
            ),
            (
                "a claim wrapped across lines is still read",
                "<p>per seat at nineteen\n        dollars a month</p>",
                1,
            ),
            (
                "a dated release entry keeps the figures it announced",
                "<section class=\"plate-section\" id=\"everything-v0-2-0-beta-20260803\"><p class=\"plate-no\">v0.2.0-beta.20260803</p><p>Teams is $29 a seat, so $145 a month.</p></section>",
                0,
            ),
            (
                "the same figure outside a release entry is caught",
                "<section class=\"plate-section\"><p class=\"plate-no\">Pricing</p><p>Teams is $29 a seat.</p></section>",
                1,
            ),
            (
                "a release entry whose tags do not balance blanks nothing",
                "<section class=\"plate-section\" id=\"everything-v0-2-0-beta-20260803\"><p class=\"plate-no\">v0.2.0-beta.20260803</p><section><p>Teams is $29 a seat.</p></section><p>Teams is $29 a seat.</p>",
                2,
            ),
            (
                "a release entry does not excuse the rest of its page",
                "<section class=\"plate-section\" id=\"everything-v0-2-0-beta-20260803\"><p class=\"plate-no\">v0.2.0-beta.20260803</p><p>Teams is $29 a seat.</p></section><p>Enterprise is $49 a seat.</p>",
                1,
            ),
            (
                "the seat price passes",
                "<p>$25 per seat per month, or $250 per seat per year.</p>",
                0,
            ),
            ("a price near the seat price is caught", "<p>$24 a seat, monthly</p>", 1),
            ("a seat minimum next to the seat price is caught", "<p>$25 a seat, ten seats at least</p>", 1),
            ("ordinary prose is left alone", "<p>a few dollars either way</p>", 0),
            ("prose about seats is left alone", "<p>a team adds seats later</p>", 0),
        ];
        let wrong: Vec<String> = cases
            .iter()
            .filter(|(_, html, expected)| count(html) != *expected)
            .map(|(name, html, expected)| {
                format!("{name}: {} findings, expected {expected}", count(html))
            })
            .collect();
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    #[test]
    fn a_finding_names_its_line_value_and_context() {
        let found = check(&[(
            "x.html".to_string(),
            "<p>one</p>\n<p>per seat at nineteen\n dollars, and 007 seats</p>".to_string(),
        )]);
        let context = ": <p>one</p> <p>per seat at nineteen dollars, and 007 seats</p>";
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].1, 2);
        assert!(found[0].2.starts_with("'per seat at nineteen' is a price"));
        assert!(found[0].2.ends_with(context));
        assert_eq!(found[1].1, 3);
        assert!(found[1].2.starts_with("'7' is a seat count"));
        assert!(found[1].2.ends_with(context));
    }
}
