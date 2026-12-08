pub fn clamp(text: &str, caret: Option<usize>) -> usize {
    let mut at = caret.unwrap_or(text.len()).min(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

pub fn line_start(text: &str, caret: usize) -> usize {
    text[..caret].rfind('\n').map_or(0, |at| at + 1)
}

pub fn line_end(text: &str, caret: usize) -> usize {
    text[caret..].find('\n').map_or(text.len(), |at| caret + at)
}

pub fn before(text: &str, caret: usize) -> usize {
    text[..caret]
        .char_indices()
        .next_back()
        .map_or(0, |(at, _)| at)
}

pub fn after(text: &str, caret: usize) -> usize {
    text[caret..]
        .chars()
        .next()
        .map_or(caret, |it| caret + it.len_utf8())
}

fn column_in(text: &str, start: usize, column: usize) -> usize {
    let end = line_end(text, start);
    text[start..end]
        .char_indices()
        .nth(column)
        .map_or(end, |(at, _)| start + at)
}

pub fn up(text: &str, caret: usize) -> Option<usize> {
    let start = line_start(text, caret);
    if start == 0 {
        return None;
    }
    let column = text[start..caret].chars().count();
    Some(column_in(text, line_start(text, start - 1), column))
}

pub fn down(text: &str, caret: usize) -> Option<usize> {
    let end = line_end(text, caret);
    if end == text.len() {
        return None;
    }
    let column = text[line_start(text, caret)..caret].chars().count();
    Some(column_in(text, end + 1, column))
}

pub fn insert(text: &mut String, caret: usize, typed: &str) -> usize {
    text.insert_str(caret, typed);
    caret + typed.len()
}

pub fn backspace(text: &mut String, caret: usize) -> usize {
    let from = before(text, caret);
    text.replace_range(from..caret, "");
    from
}

pub fn delete(text: &mut String, caret: usize) -> usize {
    let to = after(text, caret);
    text.replace_range(caret..to, "");
    caret
}

pub fn kill_to_line_start(text: &mut String, caret: usize) -> usize {
    let from = line_start(text, caret);
    text.replace_range(from..caret, "");
    from
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn home_and_end_stay_on_the_caret_line() {
        let text = "first line\nsecond";
        assert_eq!(line_start(text, 14), 11);
        assert_eq!(line_end(text, 3), 10);
        assert_eq!(line_end(text, 12), text.len());
    }

    #[test]
    fn up_and_down_keep_the_column_and_stop_at_the_edges() {
        let text = "abcdef\nxy\nlonger line";
        assert_eq!(up(text, 2), None);
        assert_eq!(down(text, 4), Some(9));
        assert_eq!(down(text, 8), Some(11));
        assert_eq!(up(text, 12), Some(9));
        assert_eq!(down(text, 15), None);
    }

    #[test]
    fn kill_removes_only_the_text_before_the_caret_on_its_line() {
        let mut text = "keep\ndrop this|tail".to_string();
        let caret = kill_to_line_start(&mut text, 14);
        assert_eq!(text, "keep\n|tail");
        assert_eq!(caret, 5);
    }

    #[test]
    fn editing_steps_over_whole_characters() {
        let mut text = "a\u{e9}b".to_string();
        let caret = backspace(&mut text, 3);
        assert_eq!((text.as_str(), caret), ("ab", 1));
        let caret = insert(&mut text, caret, "\u{1f40c}");
        assert_eq!(text, "a\u{1f40c}b");
        assert_eq!(before(&text, caret), 1);
        assert_eq!(delete(&mut text, 1), 1);
        assert_eq!(text, "ab");
        assert_eq!(clamp("a\u{e9}", Some(2)), 1);
    }
}
