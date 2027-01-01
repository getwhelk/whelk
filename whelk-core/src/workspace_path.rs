#[derive(uniffi::Error, Clone, Copy, PartialEq, Eq, Debug)]
pub enum WorkspacePathProblem {
    Relative,
}

impl std::fmt::Display for WorkspacePathProblem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            WorkspacePathProblem::Relative => "the path is not absolute",
        })
    }
}

#[uniffi::export]
pub fn workspace_path(raw: String) -> Result<Option<String>, WorkspacePathProblem> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed == "~" || trimmed.starts_with("~/") || trimmed.starts_with('/') {
        return Ok(Some(trimmed.to_string()));
    }
    Err(WorkspacePathProblem::Relative)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_field_means_no_workspace() {
        assert_eq!(workspace_path("".into()), Ok(None));
        assert_eq!(workspace_path("   ".into()), Ok(None));
    }

    #[test]
    fn a_path_is_trimmed_before_the_server_sees_it() {
        assert_eq!(
            workspace_path("  /srv/workshop  ".into()),
            Ok(Some("/srv/workshop".into()))
        );
    }

    #[test]
    fn a_tilde_path_is_left_for_the_server_to_expand() {
        assert_eq!(workspace_path("~".into()), Ok(Some("~".into())));
        assert_eq!(workspace_path("~/src".into()), Ok(Some("~/src".into())));
    }

    #[test]
    fn a_relative_path_is_refused() {
        assert_eq!(
            workspace_path("src".into()),
            Err(WorkspacePathProblem::Relative)
        );
        assert_eq!(
            workspace_path("./src".into()),
            Err(WorkspacePathProblem::Relative)
        );
        assert_eq!(
            workspace_path("~other/src".into()),
            Err(WorkspacePathProblem::Relative)
        );
    }
}
