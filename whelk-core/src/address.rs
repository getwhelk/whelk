pub fn usable(typed: &str) -> Option<String> {
    let trimmed = typed.trim();
    if trimmed.is_empty() {
        return None;
    }
    let absolute = if trimmed.contains("://") {
        trimmed.to_string()
    } else {
        format!("http://{trimmed}")
    };

    let (scheme, rest) = absolute.split_once("://")?;
    if !matches!(scheme, "http" | "https") {
        return None;
    }
    let authority = rest.split(['/', '?', '#']).next()?;
    let host = authority.rsplit_once(':').map_or(authority, |(h, _)| h);
    if host.is_empty() || host.contains(char::is_whitespace) {
        return None;
    }
    Some(absolute.trim_end_matches('/').to_string())
}

pub fn chat_base(base_url: &str) -> String {
    let trimmed = base_url.trim_end_matches('/');
    let has_path = trimmed
        .split_once("://")
        .is_some_and(|(_, rest)| rest.contains('/'));
    if has_path {
        trimmed.to_string()
    } else {
        format!("{trimmed}/v1")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scheme_that_is_not_http_is_refused() {
        for typed in ["ftp://box:21", "file://etc", "ws://hub.local:41235"] {
            assert_eq!(usable(typed), None, "{typed}");
        }
        assert_eq!(
            usable("localhost:1234"),
            Some("http://localhost:1234".to_string())
        );
    }

    #[test]
    fn an_address_that_is_not_one_is_refused() {
        for typed in ["", "   ", "my hub", "http://", "http:// ", "://x"] {
            assert_eq!(usable(typed), None, "{typed}");
        }
    }

    #[test]
    fn a_pasted_path_and_a_trailing_slash_are_kept_and_trimmed() {
        assert_eq!(
            usable("https://hub.example/openai/v1/"),
            Some("https://hub.example/openai/v1".to_string())
        );
    }

    #[test]
    fn a_base_with_no_path_gains_the_prefix() {
        assert_eq!(
            chat_base("http://localhost:1234"),
            "http://localhost:1234/v1"
        );
        assert_eq!(chat_base("http://box:1234/"), "http://box:1234/v1");
    }

    #[test]
    fn a_pasted_path_is_left_alone() {
        assert_eq!(chat_base("http://box:1234/v1"), "http://box:1234/v1");
        assert_eq!(
            chat_base("https://gw.example/openai/v1"),
            "https://gw.example/openai/v1"
        );
    }
}
