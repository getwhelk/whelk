#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum DroppedItem {
    Attachment,
    ComposerText,
    Ignored,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct DropEdit {
    pub text: String,
    pub caret: u32,
}

const ATTACHMENT_SCHEMES: [&str; 2] = ["file", "content"];

#[uniffi::export]
pub fn classify_dropped_item(item: String) -> DroppedItem {
    let trimmed = item.trim();
    if trimmed.is_empty() {
        return DroppedItem::Ignored;
    }
    match url_scheme(trimmed) {
        Some(scheme) if ATTACHMENT_SCHEMES.contains(&scheme.to_ascii_lowercase().as_str()) => {
            DroppedItem::Attachment
        }
        _ => DroppedItem::ComposerText,
    }
}

#[uniffi::export]
pub fn insert_dropped_text(text: String, start: u32, end: u32, dropped: String) -> DropEdit {
    let start = (start as usize).min(text.len());
    let end = (end as usize).clamp(start, text.len());
    let (start, end) = if text.is_char_boundary(start) && text.is_char_boundary(end) {
        (start, end)
    } else {
        (text.len(), text.len())
    };
    let before = &text[..start];
    let after = &text[end..];
    let leading = needs_separator(before.chars().next_back(), dropped.chars().next());
    let trailing = needs_separator(dropped.chars().next_back(), after.chars().next());
    let mut edited = String::with_capacity(text.len() + dropped.len() + 2);
    edited.push_str(before);
    if leading {
        edited.push(' ');
    }
    edited.push_str(&dropped);
    if trailing {
        edited.push(' ');
    }
    let caret = edited.len() as u32;
    edited.push_str(after);
    DropEdit {
        text: edited,
        caret,
    }
}

#[uniffi::export]
pub fn dragged_link(text: String) -> Option<String> {
    let trimmed = text.trim();
    if trimmed.is_empty() || trimmed.contains(char::is_whitespace) {
        return None;
    }
    let scheme = url_scheme(trimmed)?.to_ascii_lowercase();
    let rest = &trimmed[scheme.len() + 1..];
    let is_web = matches!(scheme.as_str(), "http" | "https");
    (is_web && rest.starts_with("//") && rest.len() > 2).then(|| trimmed.to_string())
}

fn needs_separator(left: Option<char>, right: Option<char>) -> bool {
    matches!((left, right), (Some(left), Some(right)) if !left.is_whitespace() && !right.is_whitespace())
}

fn url_scheme(item: &str) -> Option<&str> {
    let (scheme, _) = item.split_once(':')?;
    let mut chars = scheme.chars();
    let first = chars.next()?;
    let valid = first.is_ascii_alphabetic()
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'));
    valid.then_some(scheme)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_url_is_an_attachment() {
        assert_eq!(
            classify_dropped_item("file:///Users/me/notes.md".into()),
            DroppedItem::Attachment
        );
        assert_eq!(
            classify_dropped_item("FILE:///tmp/a.png".into()),
            DroppedItem::Attachment
        );
    }

    #[test]
    fn an_android_content_uri_is_an_attachment() {
        assert_eq!(
            classify_dropped_item("content://media/external/images/1".into()),
            DroppedItem::Attachment
        );
    }

    #[test]
    fn a_web_url_goes_into_the_composer() {
        assert_eq!(
            classify_dropped_item("https://getwhelk.com/docs".into()),
            DroppedItem::ComposerText
        );
        assert_eq!(
            classify_dropped_item("http://localhost:1234/v1".into()),
            DroppedItem::ComposerText
        );
    }

    #[test]
    fn plain_text_goes_into_the_composer() {
        assert_eq!(
            classify_dropped_item("Review WHK-1430 before noon".into()),
            DroppedItem::ComposerText
        );
        assert_eq!(
            classify_dropped_item("note: file this later".into()),
            DroppedItem::ComposerText
        );
    }

    #[test]
    fn blank_text_is_ignored() {
        assert_eq!(classify_dropped_item("  \n".into()), DroppedItem::Ignored);
    }

    #[test]
    fn a_lone_web_address_drags_as_a_link() {
        assert_eq!(
            dragged_link("  https://getwhelk.com/docs\n".into()),
            Some("https://getwhelk.com/docs".to_string())
        );
        assert_eq!(
            dragged_link("HTTP://localhost:1234".into()),
            Some("HTTP://localhost:1234".to_string())
        );
    }

    #[test]
    fn prose_and_other_schemes_drag_as_text_only() {
        assert_eq!(dragged_link("see https://getwhelk.com".into()), None);
        assert_eq!(dragged_link("file:///tmp/a".into()), None);
        assert_eq!(dragged_link("mailto:me@example.com".into()), None);
        assert_eq!(dragged_link("https:".into()), None);
        assert_eq!(dragged_link("".into()), None);
    }

    #[test]
    fn a_drop_into_an_empty_composer_takes_the_text_as_it_is() {
        let edit = insert_dropped_text(String::new(), 0, 0, "hello".into());
        assert_eq!(edit.text, "hello");
        assert_eq!(edit.caret, 5);
    }

    #[test]
    fn a_drop_between_words_is_kept_apart_by_spaces() {
        let edit = insert_dropped_text("read this".into(), 4, 4, "https://a.b".into());
        assert_eq!(edit.text, "read https://a.b this");
        assert_eq!(edit.caret, 16);
    }

    #[test]
    fn a_drop_after_a_space_adds_no_second_space() {
        let edit = insert_dropped_text("see ".into(), 4, 4, "code".into());
        assert_eq!(edit.text, "see code");
        assert_eq!(edit.caret, 8);
    }

    #[test]
    fn a_drop_replaces_the_selection() {
        let edit = insert_dropped_text("keep old keep".into(), 5, 8, "new".into());
        assert_eq!(edit.text, "keep new keep");
        assert_eq!(edit.caret, 8);
    }

    #[test]
    fn a_caret_inside_a_character_appends_at_the_end() {
        let edit = insert_dropped_text("café".into(), 4, 4, "x".into());
        assert_eq!(edit.text, "café x");
        assert_eq!(edit.caret, 7);
    }

    #[test]
    fn a_caret_past_the_end_appends() {
        let edit = insert_dropped_text("abc".into(), 99, 99, "d".into());
        assert_eq!(edit.text, "abc d");
        assert_eq!(edit.caret, 5);
    }
}
