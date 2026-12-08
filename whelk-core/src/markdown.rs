pub const BULLET_GLYPH: &str = "\u{2022}";

#[uniffi::export]
pub fn bullet_glyph() -> String {
    BULLET_GLYPH.to_string()
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum MarkdownBlock {
    Heading {
        level: u8,
        spans: Vec<MarkdownSpan>,
    },
    Paragraph {
        spans: Vec<MarkdownSpan>,
    },
    Code {
        language: String,
        text: String,
    },
    Bullet {
        marker: String,
        spans: Vec<MarkdownSpan>,
    },
    Quote {
        spans: Vec<MarkdownSpan>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum MarkdownSpan {
    Text { text: String },
    Bold { text: String },
    Italic { text: String },
    Code { text: String },
    Link { text: String, href: String },
}

#[uniffi::export]
pub fn parse_blocks(markdown: String) -> Vec<MarkdownBlock> {
    let lines: Vec<&str> = markdown.lines().collect();
    let mut blocks: Vec<MarkdownBlock> = Vec::new();
    let mut paragraph = String::new();
    let mut index = 0;

    fn flush(paragraph: &mut String, blocks: &mut Vec<MarkdownBlock>) {
        if !paragraph.trim().is_empty() {
            blocks.push(MarkdownBlock::Paragraph {
                spans: parse_inline(paragraph.trim().to_string()),
            });
        }
        paragraph.clear();
    }

    while index < lines.len() {
        let line = lines[index];
        let trimmed = line.trim_start();

        if trimmed.starts_with("```") {
            flush(&mut paragraph, &mut blocks);
            let language = trimmed.trim_start_matches('`').trim().to_string();
            let mut code = String::new();
            index += 1;
            while index < lines.len() && !lines[index].trim_start().starts_with("```") {
                code.push_str(lines[index]);
                code.push('\n');
                index += 1;
            }
            index += 1;
            blocks.push(MarkdownBlock::Code {
                language,
                text: code.trim_end().to_string(),
            });
            continue;
        }

        if line.starts_with('#') {
            flush(&mut paragraph, &mut blocks);
            let level = line.chars().take_while(|c| *c == '#').count();
            blocks.push(MarkdownBlock::Heading {
                level: level.clamp(1, 6) as u8,
                spans: parse_inline(line[level..].trim().to_string()),
            });
            index += 1;
            continue;
        }

        if let Some(rest) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
        {
            flush(&mut paragraph, &mut blocks);
            blocks.push(MarkdownBlock::Bullet {
                marker: String::new(),
                spans: parse_inline(rest.trim().to_string()),
            });
            index += 1;
            continue;
        }

        if let Some((marker, rest)) = ordered_item(trimmed) {
            flush(&mut paragraph, &mut blocks);
            blocks.push(MarkdownBlock::Bullet {
                marker,
                spans: parse_inline(rest),
            });
            index += 1;
            continue;
        }

        if trimmed == ">" || trimmed.starts_with("> ") {
            flush(&mut paragraph, &mut blocks);
            blocks.push(MarkdownBlock::Quote {
                spans: parse_inline(trimmed.trim_start_matches('>').trim().to_string()),
            });
            index += 1;
            continue;
        }

        if line.trim().is_empty() {
            flush(&mut paragraph, &mut blocks);
            index += 1;
            continue;
        }

        if !paragraph.is_empty() {
            paragraph.push(' ');
        }
        paragraph.push_str(line.trim());
        index += 1;
    }

    flush(&mut paragraph, &mut blocks);
    blocks
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct MarkdownChunks {
    pub reset: bool,
    pub closed: String,
    pub open: String,
}

#[derive(Default, uniffi::Object)]
pub struct MarkdownStream {
    closed: std::sync::Mutex<String>,
}

#[uniffi::export]
impl MarkdownStream {
    #[uniffi::constructor]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn advance(&self, markdown: String) -> MarkdownChunks {
        let mut closed = self.closed.lock().unwrap_or_else(|held| held.into_inner());
        let reset = !markdown.starts_with(closed.as_str());
        if reset {
            closed.clear();
        }
        let split = closed_through(&markdown, closed.len());
        let newly = markdown[closed.len()..split].to_string();
        closed.push_str(&newly);
        MarkdownChunks {
            reset,
            closed: newly,
            open: markdown[split..].to_string(),
        }
    }
}

pub fn closed_through(markdown: &str, from: usize) -> usize {
    let mut split = from;
    let mut start = from;
    let mut toggled = false;
    let mut fence: Option<(char, usize)> = None;
    let mut after_blank = false;
    for line in markdown[from..].split_inclusive('\n') {
        let body = line.trim_end_matches(['\n', '\r']);
        let outside = !toggled && fence.is_none();
        if outside
            && after_blank
            && body.starts_with(|c: char| !c.is_whitespace())
            && !starts_list_item(body)
        {
            split = start;
        }
        toggled ^= body.trim_start().starts_with("```");
        fence = fence_after(fence, body);
        after_blank = !toggled && fence.is_none() && body.trim().is_empty();
        start += line.len();
    }
    split
}

fn starts_list_item(line: &str) -> bool {
    let digits = line.bytes().take_while(u8::is_ascii_digit).count();
    let rest = &line[digits..];
    let after = if digits > 0 {
        rest.strip_prefix(['.', ')'])
    } else {
        rest.strip_prefix(['-', '*', '+'])
    };
    after.is_some_and(|after| after.is_empty() || after.starts_with([' ', '\t']))
}

fn fence_after(open: Option<(char, usize)>, line: &str) -> Option<(char, usize)> {
    let rest = line.trim_start_matches(' ');
    if line.len() - rest.len() > 3 {
        return open;
    }
    let Some(marker) = rest.chars().next().filter(|c| *c == '`' || *c == '~') else {
        return open;
    };
    let run = rest.chars().take_while(|c| *c == marker).count();
    match open {
        Some((held, length))
            if held == marker && run >= length && rest[run..].trim().is_empty() =>
        {
            None
        }
        Some(held) => Some(held),
        None if run >= 3 => Some((marker, run)),
        None => None,
    }
}

fn ordered_item(line: &str) -> Option<(String, String)> {
    let digits: String = line.chars().take_while(char::is_ascii_digit).collect();
    if digits.is_empty() || digits.len() > 3 {
        return None;
    }
    let rest = &line[digits.len()..];
    let rest = rest.strip_prefix('.').or_else(|| rest.strip_prefix(')'))?;
    if !rest.starts_with(char::is_whitespace) {
        return None;
    }
    Some((format!("{digits}."), rest.trim().to_string()))
}

#[uniffi::export]
pub fn parse_inline(text: String) -> Vec<MarkdownSpan> {
    let chars: Vec<char> = text.chars().collect();
    let mut spans: Vec<MarkdownSpan> = Vec::new();
    let mut plain = String::new();
    let mut index = 0;

    fn flush(plain: &mut String, spans: &mut Vec<MarkdownSpan>) {
        if !plain.is_empty() {
            spans.push(MarkdownSpan::Text {
                text: std::mem::take(plain),
            });
        }
    }

    while index < chars.len() {
        if chars[index] == '`' {
            if let Some(end) = find_from(&chars, index + 1, &['`']) {
                flush(&mut plain, &mut spans);
                spans.push(MarkdownSpan::Code {
                    text: chars[index + 1..end].iter().collect(),
                });
                index = end + 1;
                continue;
            }
            plain.extend(&chars[index..]);
            break;
        }

        if chars[index] == '*' && chars.get(index + 1) == Some(&'*') {
            if let Some(end) = find_pair(&chars, index + 2) {
                flush(&mut plain, &mut spans);
                spans.push(MarkdownSpan::Bold {
                    text: chars[index + 2..end].iter().collect(),
                });
                index = end + 2;
                continue;
            }
            plain.extend(&chars[index..]);
            break;
        }

        if chars[index] == '*' || chars[index] == '_' {
            let marker = chars[index];
            if let Some(end) = find_from(&chars, index + 1, &[marker]) {
                flush(&mut plain, &mut spans);
                spans.push(MarkdownSpan::Italic {
                    text: chars[index + 1..end].iter().collect(),
                });
                index = end + 1;
                continue;
            }
            plain.extend(&chars[index..]);
            break;
        }

        if chars[index] == '[' {
            if let Some(link) = link_at(&chars, index) {
                flush(&mut plain, &mut spans);
                index = link.1;
                spans.push(link.0);
                continue;
            }
            plain.push(chars[index]);
            index += 1;
            continue;
        }

        plain.push(chars[index]);
        index += 1;
    }

    flush(&mut plain, &mut spans);
    spans
}

fn find_from(chars: &[char], from: usize, any_of: &[char]) -> Option<usize> {
    (from..chars.len()).find(|index| any_of.contains(&chars[*index]))
}

fn find_pair(chars: &[char], from: usize) -> Option<usize> {
    (from..chars.len().saturating_sub(1))
        .find(|index| chars[*index] == '*' && chars[index + 1] == '*')
}

fn link_at(chars: &[char], open: usize) -> Option<(MarkdownSpan, usize)> {
    let close = find_from(chars, open, &[']'])?;
    if chars.get(close + 1) != Some(&'(') {
        return None;
    }
    let end = find_from(chars, close + 2, &[')'])?;
    Some((
        MarkdownSpan::Link {
            text: chars[open + 1..close].iter().collect(),
            href: chars[close + 2..end].iter().collect(),
        },
        end + 1,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(value: &str) -> MarkdownSpan {
        MarkdownSpan::Text {
            text: value.to_string(),
        }
    }

    #[test]
    fn a_wrapped_sentence_is_one_paragraph() {
        let blocks = parse_blocks("one line\nand its continuation".to_string());
        assert_eq!(
            blocks,
            vec![MarkdownBlock::Paragraph {
                spans: vec![text("one line and its continuation")]
            }]
        );
    }

    #[test]
    fn a_blank_line_separates_paragraphs() {
        let blocks = parse_blocks("first\n\nsecond".to_string());
        assert_eq!(blocks.len(), 2);
    }

    #[test]
    fn headings_carry_their_level() {
        let blocks = parse_blocks("# One\n### Three".to_string());
        assert_eq!(
            blocks,
            vec![
                MarkdownBlock::Heading {
                    level: 1,
                    spans: vec![text("One")]
                },
                MarkdownBlock::Heading {
                    level: 3,
                    spans: vec![text("Three")]
                },
            ]
        );
    }

    #[test]
    fn an_absurd_heading_level_is_clamped() {
        let blocks = parse_blocks("######## deep".to_string());
        assert!(matches!(
            blocks.first(),
            Some(MarkdownBlock::Heading { level: 6, .. })
        ));
    }

    #[test]
    fn a_fence_carries_its_language() {
        let blocks = parse_blocks("```rust\nfn main() {}\n```".to_string());
        assert_eq!(
            blocks,
            vec![MarkdownBlock::Code {
                language: "rust".to_string(),
                text: "fn main() {}".to_string()
            }]
        );
    }

    #[test]
    fn an_unclosed_fence_still_produces_a_block() {
        let blocks = parse_blocks("```python\nprint(1)".to_string());
        assert_eq!(
            blocks,
            vec![MarkdownBlock::Code {
                language: "python".to_string(),
                text: "print(1)".to_string()
            }]
        );
    }

    #[test]
    fn a_bare_fence_has_no_language() {
        let blocks = parse_blocks("```\nplain\n```".to_string());
        assert_eq!(
            blocks,
            vec![MarkdownBlock::Code {
                language: String::new(),
                text: "plain".to_string()
            }]
        );
    }

    #[test]
    fn bullets_and_ordered_items() {
        let blocks = parse_blocks("- one\n* two\n1. three\n2) four".to_string());
        assert_eq!(
            blocks,
            vec![
                MarkdownBlock::Bullet {
                    marker: String::new(),
                    spans: vec![text("one")]
                },
                MarkdownBlock::Bullet {
                    marker: String::new(),
                    spans: vec![text("two")]
                },
                MarkdownBlock::Bullet {
                    marker: "1.".to_string(),
                    spans: vec![text("three")]
                },
                MarkdownBlock::Bullet {
                    marker: "2.".to_string(),
                    spans: vec![text("four")]
                },
            ]
        );
    }

    #[test]
    fn a_long_number_is_not_an_ordered_item() {
        let blocks = parse_blocks("20264. not a list".to_string());
        assert!(matches!(
            blocks.first(),
            Some(MarkdownBlock::Paragraph { .. })
        ));
    }

    #[test]
    fn a_number_without_a_separator_is_prose() {
        let blocks = parse_blocks("42 things".to_string());
        assert!(matches!(
            blocks.first(),
            Some(MarkdownBlock::Paragraph { .. })
        ));
    }

    #[test]
    fn quotes_are_their_own_block() {
        let blocks = parse_blocks("> quoted".to_string());
        assert_eq!(
            blocks,
            vec![MarkdownBlock::Quote {
                spans: vec![text("quoted")]
            }]
        );
    }

    #[test]
    fn inline_marks_are_split_out() {
        assert_eq!(
            parse_inline("a **b** c *d* e `f`".to_string()),
            vec![
                text("a "),
                MarkdownSpan::Bold {
                    text: "b".to_string()
                },
                text(" c "),
                MarkdownSpan::Italic {
                    text: "d".to_string()
                },
                text(" e "),
                MarkdownSpan::Code {
                    text: "f".to_string()
                },
            ]
        );
    }

    #[test]
    fn emphasis_inside_code_is_literal() {
        assert_eq!(
            parse_inline("`a ** b`".to_string()),
            vec![MarkdownSpan::Code {
                text: "a ** b".to_string()
            }]
        );
    }

    #[test]
    fn an_unclosed_marker_stays_text() {
        for input in ["a **b", "a `b", "a *b", "a _b"] {
            let spans = parse_inline(input.to_string());
            assert_eq!(spans, vec![text(input)], "{input} was not left as text");
        }
    }

    #[test]
    fn a_link_carries_its_target() {
        assert_eq!(
            parse_inline("see [docs](https://getwhelk.com/docs) now".to_string()),
            vec![
                text("see "),
                MarkdownSpan::Link {
                    text: "docs".to_string(),
                    href: "https://getwhelk.com/docs".to_string()
                },
                text(" now"),
            ]
        );
    }

    #[test]
    fn a_bracket_that_is_not_a_link_is_text() {
        assert_eq!(
            parse_inline("an [aside] here".to_string()),
            vec![text("an [aside] here")]
        );
        assert_eq!(parse_inline("[a] (b)".to_string()), vec![text("[a] (b)")]);
    }

    #[test]
    fn multibyte_text_survives() {
        let spans = parse_inline("こんにちは **世界** です".to_string());
        assert_eq!(
            spans,
            vec![
                text("こんにちは "),
                MarkdownSpan::Bold {
                    text: "世界".to_string()
                },
                text(" です"),
            ]
        );
    }

    #[test]
    fn empty_input_is_no_blocks() {
        assert!(parse_blocks(String::new()).is_empty());
        assert!(parse_blocks("   \n\n  ".to_string()).is_empty());
    }

    fn answer_with_code() -> String {
        let block = "The record keeps every word, and **nothing** leaves it.\n\
                     1. one\n\n2. two\n\n```rust\nfn main() {\n\nlet total = 1;\n}\n```\n\n\
                     ~~~\nkept\n\nstill code\n~~~\n\n> quoted\n\n";
        block.repeat(20_000 / block.len() + 1)
    }

    #[test]
    fn a_streamed_answer_parses_each_closed_block_once_and_matches_a_full_parse() {
        let answer = answer_with_code();
        let stream = MarkdownStream::new();
        let mut closed: Vec<MarkdownBlock> = Vec::new();
        let (mut parsed, mut reparsed) = (0, 0);
        for end in (1..=200).map(|flush| answer.len() * flush / 200) {
            let chunks = stream.advance(answer[..end].to_string());
            assert!(!chunks.reset);
            parsed += chunks.closed.len() + chunks.open.len();
            reparsed += end;
            closed.extend(parse_blocks(chunks.closed));
            let mut shown = closed.clone();
            shown.extend(parse_blocks(chunks.open));
            assert_eq!(shown, parse_blocks(answer[..end].to_string()), "at {end}");
        }
        assert!(
            parsed * 20 < reparsed,
            "parsed {parsed} bytes, a full re-parse is {reparsed}"
        );
    }

    #[test]
    fn a_blank_line_inside_a_fence_is_not_a_place_to_cut() {
        assert_eq!(closed_through("```\nfn a() {}\n\nfn b() {}\n", 0), 0);
        assert_eq!(closed_through("~~~\nx\n\ny\n", 0), 0);
        assert_eq!(closed_through("one\n\n    indented\n", 0), 0);
        assert_eq!(closed_through("one\n\ntwo", 0), 5);
        assert_eq!(closed_through("1. one\n\n2. two\n\n- three", 0), 0);
        assert_eq!(closed_through("- one\n\n**bold**", 0), 7);
    }

    #[test]
    fn text_that_does_not_extend_the_last_starts_again() {
        let stream = MarkdownStream::new();
        stream.advance("one\n\ntwo".to_string());
        let chunks = stream.advance("other\n\nthree".to_string());
        assert!(chunks.reset);
        assert_eq!(chunks.closed, "other\n\n");
        assert_eq!(chunks.open, "three");
    }
}
