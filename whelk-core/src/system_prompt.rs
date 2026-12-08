#[derive(Debug, Clone, uniffi::Record)]
pub struct PinnedFile {
    pub filename: String,
    pub content: String,
}

#[derive(Debug, Clone, Default, uniffi::Record)]
pub struct SystemPromptParts {
    pub conversation: Option<String>,
    pub app_default: Option<String>,
    pub project: Option<String>,
    pub files: Vec<PinnedFile>,
}

fn present(value: Option<&String>) -> Option<&str> {
    value
        .map(|text| text.trim())
        .filter(|text| !text.is_empty())
}

#[uniffi::export]
pub fn compose_system_prompt(parts: SystemPromptParts) -> Option<String> {
    let base = present(parts.conversation.as_ref())
        .or_else(|| present(parts.app_default.as_ref()))
        .map(str::to_string);

    let mut composed: Vec<String> = Vec::new();
    if let Some(project) = present(parts.project.as_ref()) {
        composed.push(project.to_string());
    }
    for file in &parts.files {
        composed.push(format!(
            "<file name=\"{}\">\n{}\n</file>",
            file.filename, file.content
        ));
    }
    if let Some(base) = base {
        composed.push(base);
    }

    (!composed.is_empty()).then(|| composed.join("\n\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(filename: &str, content: &str) -> PinnedFile {
        PinnedFile {
            filename: filename.to_string(),
            content: content.to_string(),
        }
    }

    #[test]
    fn the_conversations_own_prompt_replaces_the_default() {
        let composed = compose_system_prompt(SystemPromptParts {
            conversation: Some("Answer in French.".to_string()),
            app_default: Some("Answer briefly.".to_string()),
            ..Default::default()
        });
        assert_eq!(composed.as_deref(), Some("Answer in French."));
    }

    #[test]
    fn the_default_applies_when_the_conversation_names_none() {
        let composed = compose_system_prompt(SystemPromptParts {
            conversation: None,
            app_default: Some("Answer briefly.".to_string()),
            ..Default::default()
        });
        assert_eq!(composed.as_deref(), Some("Answer briefly."));
    }

    #[test]
    fn a_blank_prompt_is_no_prompt() {
        let composed = compose_system_prompt(SystemPromptParts {
            conversation: Some("   \n ".to_string()),
            app_default: Some("Answer briefly.".to_string()),
            ..Default::default()
        });
        assert_eq!(composed.as_deref(), Some("Answer briefly."));
    }

    #[test]
    fn a_project_prepends_its_standing_context() {
        let composed = compose_system_prompt(SystemPromptParts {
            conversation: Some("Answer in French.".to_string()),
            app_default: Some("Ignored.".to_string()),
            project: Some("This is the Whelk repository.".to_string()),
            files: vec![file("README.md", "# Whelk")],
        })
        .expect("composed");
        assert_eq!(
            composed,
            "This is the Whelk repository.\n\n<file name=\"README.md\">\n# Whelk\n</file>\n\n\
             Answer in French."
        );
    }

    #[test]
    fn files_stand_without_a_project_prompt() {
        let composed = compose_system_prompt(SystemPromptParts {
            project: Some("  ".to_string()),
            files: vec![file("a.txt", "one"), file("b.txt", "two")],
            ..Default::default()
        })
        .expect("composed");
        assert_eq!(
            composed,
            "<file name=\"a.txt\">\none\n</file>\n\n<file name=\"b.txt\">\ntwo\n</file>"
        );
    }

    #[test]
    fn an_empty_pinned_file_is_still_a_file() {
        let composed = compose_system_prompt(SystemPromptParts {
            files: vec![file("TODO.md", "")],
            ..Default::default()
        })
        .expect("composed");
        assert_eq!(composed, "<file name=\"TODO.md\">\n\n</file>");
    }

    #[test]
    fn nothing_composes_to_nothing() {
        assert_eq!(compose_system_prompt(SystemPromptParts::default()), None);
        assert_eq!(
            compose_system_prompt(SystemPromptParts {
                conversation: Some(String::new()),
                app_default: Some("   ".to_string()),
                project: Some("\n".to_string()),
                files: Vec::new(),
            }),
            None
        );
    }
}
