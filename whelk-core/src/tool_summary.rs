use serde_json::Value;

const SUMMARY_MAX: usize = 72;

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct ToolArgView {
    pub summary: Option<String>,
    pub language: Option<String>,
}

#[uniffi::export]
pub fn describe_tool_args(name: &str, arguments: &str) -> ToolArgView {
    let parsed = serde_json::from_str::<Value>(arguments).ok();
    ToolArgView {
        summary: arg_summary(name, parsed.as_ref()),
        language: parsed.as_ref().and_then(|value| language_tag(name, value)),
    }
}

pub fn arg_summary(name: &str, parsed: Option<&Value>) -> Option<String> {
    let pick = |key: &str| {
        parsed
            .and_then(|value| value.get(key))
            .and_then(Value::as_str)
    };
    let picked = match bare_name(name) {
        "bash" | "run_code" => pick("command").or_else(|| pick("code")),
        "edit_file" | "write_file" | "read_file" | "list_dir" => pick("path"),
        "grep" | "search" => pick("query").or_else(|| pick("pattern")),
        "glob" => pick("pattern"),
        "fetch" | "browse" => pick("url"),
        "document_write" => pick("title"),
        "document_read" => pick("document"),
        "card_pin" | "card_update" => pick("title"),
        "card_unpin" => pick("card"),
        _ => None,
    }?;
    headline(picked)
}

pub fn language_tag(name: &str, parsed: &Value) -> Option<String> {
    if !matches!(bare_name(name), "edit_file" | "write_file" | "read_file") {
        return None;
    }
    let path = parsed.get("path")?.as_str()?;
    std::path::Path::new(path)
        .extension()
        .and_then(|ext| ext.to_str())
        .map(str::to_string)
}

fn bare_name(name: &str) -> &str {
    name.rsplit('.').next().unwrap_or(name)
}

fn headline(text: &str) -> Option<String> {
    let mut lines = text.lines();
    let first = lines.next().unwrap_or("").trim();
    if first.is_empty() {
        return None;
    }
    let has_more = lines.next().is_some();
    let over = first.chars().count() > SUMMARY_MAX;
    let base: String = first.chars().take(SUMMARY_MAX).collect();
    Some(if over || has_more {
        format!("{base}\u{2026}")
    } else {
        base
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_glob_is_summarized_by_its_pattern() {
        let view = describe_tool_args("glob", r#"{"pattern":"**/*.rs","path":"src"}"#);
        assert_eq!(view.summary.as_deref(), Some("**/*.rs"));
    }

    #[test]
    fn a_long_first_line_is_capped_with_an_ellipsis() {
        let long = "x".repeat(200);
        let arguments = format!(r#"{{"command":"{long}"}}"#);
        let summary = describe_tool_args("bash", &arguments)
            .summary
            .expect("a summary");
        assert_eq!(
            summary.chars().count(),
            SUMMARY_MAX + 1,
            "the command headline caps at {SUMMARY_MAX} plus the ellipsis"
        );
        assert!(summary.ends_with('\u{2026}'));
    }

    #[test]
    fn a_multi_line_command_shows_only_its_first_line_with_an_ellipsis() {
        let arguments = r#"{"command":"set -e\nrm -rf /tmp/build\nmake"}"#;
        let summary = describe_tool_args("bash", arguments)
            .summary
            .expect("a summary");
        assert_eq!(
            summary, "set -e\u{2026}",
            "a command that continues onto later lines says so, rather than passing its first line off as the whole"
        );
    }

    #[test]
    fn an_unrecognized_tool_has_no_summary() {
        let view = describe_tool_args("github.create_issue", r#"{"title":"Fix the crash"}"#);
        assert!(
            view.summary.is_none(),
            "an unrecognized tool draws no summary, so the raw arguments block is not repeated"
        );
        assert!(view.language.is_none());
    }

    #[test]
    fn an_unparseable_argument_has_no_summary() {
        let view = describe_tool_args("bash", "not json at all");
        assert!(
            view.summary.is_none(),
            "a growing fragment of streamed JSON never parses, so no partial summary is shown"
        );
    }

    #[test]
    fn a_path_gives_its_extension_as_the_language() {
        let view = describe_tool_args("read_file", r#"{"path":"src/main.rs"}"#);
        assert_eq!(view.summary.as_deref(), Some("src/main.rs"));
        assert_eq!(view.language.as_deref(), Some("rs"));
    }

    #[test]
    fn a_namespaced_connector_tool_matches_on_its_bare_name() {
        let search = describe_tool_args("searxng.search", r#"{"query":"whelk private ai"}"#);
        assert_eq!(search.summary.as_deref(), Some("whelk private ai"));
        let fetch = describe_tool_args("web.fetch", r#"{"url":"https://example.com"}"#);
        assert_eq!(fetch.summary.as_deref(), Some("https://example.com"));
        let read = describe_tool_args("local_files.read_file", r#"{"path":"src/main.rs"}"#);
        assert_eq!(read.summary.as_deref(), Some("src/main.rs"));
        assert_eq!(read.language.as_deref(), Some("rs"));
    }

    #[test]
    fn a_non_file_tool_has_no_language() {
        let view = describe_tool_args("bash", r#"{"command":"ls"}"#);
        assert_eq!(view.summary.as_deref(), Some("ls"));
        assert!(view.language.is_none());
    }
}
