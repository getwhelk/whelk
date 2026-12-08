use std::path::{Path, PathBuf};

pub fn plain(pattern: &str) -> regex::Regex {
    regex::Regex::new(pattern).expect("a valid pattern")
}

pub struct Fancy {
    quick: regex::Regex,
    pub exact: fancy_regex::Regex,
}

impl Fancy {
    pub fn may_match(&self, text: &str) -> bool {
        self.quick.is_match(text)
    }
}

pub fn fancy(pattern: &str) -> Fancy {
    Fancy {
        quick: plain(&without_lookaround(pattern)),
        exact: fancy_regex::Regex::new(pattern).expect("a valid pattern"),
    }
}

pub fn hit(pattern: &Fancy, text: &str) -> bool {
    pattern.may_match(text) && pattern.exact.is_match(text).unwrap_or(false)
}

const LOOKAROUNDS: [&str; 4] = ["(?<!", "(?<=", "(?!", "(?="];

fn without_lookaround(pattern: &str) -> String {
    let chars: Vec<char> = pattern.chars().collect();
    let mut kept = String::new();
    let mut index = 0;
    while index < chars.len() {
        let rest: String = chars[index..chars.len().min(index + 4)].iter().collect();
        if LOOKAROUNDS.iter().any(|open| rest.starts_with(open)) {
            index = group_end(&chars, index);
            continue;
        }
        let next = token_end(&chars, index);
        kept.extend(&chars[index..next]);
        index = next;
    }
    kept
}

fn token_end(chars: &[char], index: usize) -> usize {
    match chars[index] {
        '\\' => (index + 2).min(chars.len()),
        '[' => class_end(chars, index),
        _ => index + 1,
    }
}

fn class_end(chars: &[char], open: usize) -> usize {
    let mut index = open + 1;
    if chars.get(index) == Some(&'^') {
        index += 1;
    }
    if chars.get(index) == Some(&']') {
        index += 1;
    }
    while index < chars.len() && chars[index] != ']' {
        index = token_end(chars, index);
    }
    (index + 1).min(chars.len())
}

fn group_end(chars: &[char], open: usize) -> usize {
    let mut depth = 0;
    let mut index = open;
    while index < chars.len() {
        match chars[index] {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return index + 1;
                }
            }
            _ => {}
        }
        index = token_end(chars, index);
    }
    index
}

pub fn read_text(path: &Path) -> Result<String, String> {
    let bytes = std::fs::read(path).map_err(|error| {
        format!(
            "{} cannot be read: {error}. Restore it from git, then run the gate again.",
            path.display()
        )
    })?;
    let text = String::from_utf8(bytes).map_err(|_| {
        format!(
            "{} is not UTF-8. Save it as UTF-8, then run the gate again.",
            path.display()
        )
    })?;
    Ok(universal_newlines(text))
}

pub fn read_text_lossy(path: &Path) -> Result<String, String> {
    let bytes = std::fs::read(path).map_err(|error| {
        format!(
            "{} cannot be read: {error}. Restore it from git, then run the gate again.",
            path.display()
        )
    })?;
    Ok(universal_newlines(
        String::from_utf8_lossy(&bytes).into_owned(),
    ))
}

fn universal_newlines(text: String) -> String {
    if text.contains('\r') {
        text.replace("\r\n", "\n").replace('\r', "\n")
    } else {
        text
    }
}

pub fn files_under(base: &Path, wanted: &dyn Fn(&str) -> bool) -> Vec<PathBuf> {
    let mut found = Vec::new();
    collect_files(base, wanted, &mut found);
    found.sort();
    found
}

fn collect_files(dir: &Path, wanted: &dyn Fn(&str) -> bool, found: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let is_dir = entry.file_type().is_ok_and(|kind| kind.is_dir());
        if is_dir {
            collect_files(&path, wanted, found);
        } else if path.is_file() && wanted(&entry.file_name().to_string_lossy()) {
            found.push(path);
        }
    }
}

pub fn relative(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

pub fn split_lines(text: &str) -> Vec<&str> {
    let mut lines = Vec::new();
    let mut start = 0;
    let mut chars = text.char_indices().peekable();
    while let Some((index, char)) = chars.next() {
        if !is_line_boundary(char) {
            continue;
        }
        lines.push(&text[start..index]);
        start = index + char.len_utf8();
        if char == '\r' && chars.peek().is_some_and(|(_, next)| *next == '\n') {
            chars.next();
            start += 1;
        }
    }
    if start < text.len() {
        lines.push(&text[start..]);
    }
    lines
}

pub fn line_starts(text: &str) -> Vec<usize> {
    let mut starts = vec![0];
    let mut chars = text.char_indices().peekable();
    while let Some((index, char)) = chars.next() {
        if !is_line_boundary(char) {
            continue;
        }
        let mut next = index + char.len_utf8();
        if char == '\r' && chars.peek().is_some_and(|(_, after)| *after == '\n') {
            chars.next();
            next += 1;
        }
        starts.push(next);
    }
    if starts.last() != Some(&text.len()) {
        starts.push(text.len());
    }
    starts
}

pub fn line_number(starts: &[usize], position: usize) -> usize {
    1 + starts[1..].partition_point(|start| *start <= position)
}

fn is_line_boundary(char: char) -> bool {
    matches!(
        char,
        '\n' | '\r'
            | '\x0b'
            | '\x0c'
            | '\x1c'
            | '\x1d'
            | '\x1e'
            | '\u{85}'
            | '\u{2028}'
            | '\u{2029}'
    )
}

pub fn chars_before(text: &str, position: usize, count: usize) -> usize {
    text[..position]
        .char_indices()
        .rev()
        .take(count)
        .last()
        .map_or(position, |(index, _)| index)
}

pub fn chars_after(text: &str, position: usize, count: usize) -> usize {
    text[position..]
        .char_indices()
        .nth(count)
        .map_or(text.len(), |(index, _)| position + index)
}

pub fn first_chars(text: &str, count: usize) -> &str {
    &text[..chars_after(text, 0, count)]
}

pub fn line_at(text: &str, position: usize) -> usize {
    text.as_bytes()[..position]
        .iter()
        .filter(|byte| **byte == b'\n')
        .count()
        + 1
}

pub fn joined_words(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn is_py_space(char: char) -> bool {
    char.is_whitespace() || ('\x1c'..='\x1f').contains(&char)
}

pub fn py_split(text: &str) -> Vec<&str> {
    text.split(is_py_space)
        .filter(|word| !word.is_empty())
        .collect()
}

pub fn py_strip(text: &str) -> &str {
    text.trim_matches(is_py_space)
}

pub fn py_repr(text: &str) -> String {
    let quote = if text.contains('\'') && !text.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut out = String::from(quote);
    for char in text.chars() {
        match char {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            _ if char == quote => {
                out.push('\\');
                out.push(char);
            }
            _ => out.push(char),
        }
    }
    out.push(quote);
    out
}

pub fn py_list_repr<S: AsRef<str>>(items: &[S]) -> String {
    let inner: Vec<String> = items.iter().map(|item| py_repr(item.as_ref())).collect();
    format!("[{}]", inner.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_quick_filter_drops_only_lookaround() {
        assert_eq!(
            without_lookaround(r"(?<![A-Za-z.])Color\.(red)\b"),
            r"Color\.(red)\b"
        );
        assert_eq!(
            without_lookaround(r"&(?!mdash;)[a-z]+;|&#(?!8212)\d+;"),
            r"&[a-z]+;|&#\d+;"
        );
        assert_eq!(without_lookaround(r"a(?=\n\s*\)|(x))b[(?=]"), r"ab[(?=]");
        assert!(hit(&fancy(r"(?<![!=<>])!(?![=~])"), "Go!"));
        assert!(!hit(&fancy(r"(?<![!=<>])!(?![=~])"), "a != b"));
    }

    #[test]
    fn split_lines_follows_python_splitlines() {
        assert_eq!(split_lines("a\nb\r\nc\rd\n"), vec!["a", "b", "c", "d"]);
        assert_eq!(split_lines("a\n\nb"), vec!["a", "", "b"]);
        assert!(split_lines("").is_empty());
    }

    #[test]
    fn character_windows_count_characters_not_bytes() {
        let text = "a\u{2014}b\u{2014}c";
        assert_eq!(&text[chars_before(text, text.len(), 2)..], "\u{2014}c");
        assert_eq!(&text[chars_before(text, text.len(), 99)..], text);
        assert_eq!(first_chars(text, 3), "a\u{2014}b");
        assert_eq!(first_chars(text, 99), text);
    }
    #[test]
    fn line_numbers_follow_python_splitlines_offsets() {
        let text = "a\r\nb\u{2028}c\n";
        let starts = line_starts(text);
        assert_eq!(starts, vec![0, 3, 7, 9]);
        assert_eq!(line_number(&starts, 0), 1);
        assert_eq!(line_number(&starts, 3), 2);
        assert_eq!(line_number(&starts, 7), 3);
        assert_eq!(line_number(&starts, 9), 4);
        assert_eq!(line_starts("ab"), vec![0, 2]);
        assert_eq!(line_starts(""), vec![0]);
    }

    #[test]
    fn python_whitespace_and_repr() {
        assert_eq!(py_split(" a\u{1c}b\u{a0}c  "), vec!["a", "b", "c"]);
        assert_eq!(py_strip("\u{1f} x \n"), "x");
        assert_eq!(py_repr("a'b"), "\"a'b\"");
        assert_eq!(py_repr("a"), "'a'");
        assert_eq!(py_list_repr(&["%1$s", "%2$d"]), "['%1$s', '%2$d']");
        assert_eq!(py_list_repr::<&str>(&[]), "[]");
    }
}
