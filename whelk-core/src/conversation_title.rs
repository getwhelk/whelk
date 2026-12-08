pub const TITLE_LIMIT: usize = 48;

pub const NEW_CONVERSATION_TITLE: &str = "New chat";

#[uniffi::export]
pub fn first_message_title(text: String, attachment: Option<String>, fallback: String) -> String {
    let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if !words.is_empty() {
        return words.chars().take(TITLE_LIMIT).collect();
    }
    attachment
        .map(|name| name.trim().to_string())
        .filter(|name| !name.is_empty())
        .unwrap_or(fallback)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn titled(text: &str, attachment: Option<&str>) -> String {
        first_message_title(
            text.to_string(),
            attachment.map(str::to_string),
            "Attachment".to_string(),
        )
    }

    #[test]
    fn a_title_is_the_first_message_on_one_line_and_cut_at_the_limit() {
        assert_eq!(
            titled("  fix the\n\nflaky   test ", None),
            "fix the flaky test"
        );
        let long = "word ".repeat(30);
        let title = titled(&long, None);
        assert_eq!(title.chars().count(), TITLE_LIMIT);
        assert!(long.starts_with(&title));
    }

    #[test]
    fn a_title_counts_characters_not_bytes() {
        let snails = "\u{1f40c}".repeat(60);
        assert_eq!(titled(&snails, None).chars().count(), TITLE_LIMIT);
    }

    #[test]
    fn a_message_with_no_text_takes_its_attachment_and_then_the_fallback() {
        assert_eq!(titled(" \n", Some("plan.pdf")), "plan.pdf");
        assert_eq!(titled("", Some("  ")), "Attachment");
        assert_eq!(titled("", None), "Attachment");
    }
}
