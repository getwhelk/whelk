use std::path::Path;

use whelk_core::event::ContextSnapshot;

#[derive(Debug, PartialEq, Eq)]
pub enum MentionError {
    OutsideWorkspace(String),
}

impl std::fmt::Display for MentionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            MentionError::OutsideWorkspace(path) => write!(
                f,
                "{path} is outside this session's workspace, so it was not read. \
                 Mention a path inside the folder the session was armed in."
            ),
        }
    }
}

pub fn resolve(
    workspace: &Path,
    message_id: &str,
    mention: &str,
) -> Result<ContextSnapshot, MentionError> {
    whelk_core::mention::resolve_local(workspace, message_id, mention)
        .map_err(|_| MentionError::OutsideWorkspace(mention.to_string()))
}

pub fn candidates(workspace: &Path, prefix: &str) -> Candidates {
    whelk_core::mention::local_candidates(workspace, prefix)
}

pub use whelk_core::mention::{Candidates, MAX_CANDIDATES};

#[cfg(test)]
mod tests {
    use super::*;
    use whelk_core::event::SnapshotLimit;

    fn workspace(name: &str) -> std::path::PathBuf {
        let root =
            std::env::temp_dir().join(format!("whelk-mention-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("a workspace");
        root
    }

    fn write(root: &Path, relative: &str, contents: &[u8]) {
        let path = root.join(relative);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("a parent");
        }
        std::fs::write(path, contents).expect("a file");
    }

    #[test]
    fn a_mention_of_one_file_carries_that_file() {
        let root = workspace("one-file");
        write(&root, "notes.md", b"the whole file");

        let snapshot = resolve(&root, "m1", "notes.md").expect("resolves");

        assert_eq!(snapshot.text, "the whole file");
        assert_eq!(snapshot.files.len(), 1);
        assert_eq!(snapshot.files[0].path, "notes.md");
        assert_eq!(snapshot.limit, SnapshotLimit::None);
    }

    #[test]
    fn a_mention_of_a_folder_carries_its_files_in_a_stable_order() {
        let root = workspace("folder");
        write(&root, "docs/b.md", b"second ");
        write(&root, "docs/a.md", b"first ");

        let snapshot = resolve(&root, "m1", "docs").expect("resolves");

        assert_eq!(
            snapshot
                .files
                .iter()
                .map(|f| f.path.as_str())
                .collect::<Vec<_>>(),
            vec!["docs/a.md", "docs/b.md"]
        );
        assert_eq!(snapshot.text, "first second ");
    }

    #[test]
    fn a_version_control_directory_is_never_walked_and_the_omission_is_said() {
        let root = workspace("vcs");
        write(&root, "a.md", b"text");
        write(&root, ".git/objects/deadbeef", b"not for a model");

        let snapshot = resolve(&root, "m1", ".").expect("resolves");

        assert_eq!(snapshot.files.len(), 1);
        assert_eq!(snapshot.files[0].path, "a.md");
        assert_eq!(snapshot.limit, SnapshotLimit::Excluded);
    }

    #[test]
    fn a_file_with_a_nul_byte_is_left_out_and_said() {
        let root = workspace("binary");
        write(&root, "a.md", b"text");
        write(&root, "logo.png", b"\x89PNG\x00\x00 binary");

        let snapshot = resolve(&root, "m1", ".").expect("resolves");

        assert_eq!(snapshot.files.len(), 1);
        assert_eq!(snapshot.limit, SnapshotLimit::Binary);
    }

    #[test]
    fn a_path_that_climbs_out_of_the_workspace_is_refused() {
        let root = workspace("escape");

        assert_eq!(
            resolve(&root, "m1", "../../etc/passwd"),
            Err(MentionError::OutsideWorkspace(
                "../../etc/passwd".to_string()
            ))
        );
    }

    #[test]
    fn an_absolute_path_is_refused_for_the_same_reason() {
        let root = workspace("absolute");

        assert!(resolve(&root, "m1", "/etc/passwd").is_err());
    }

    #[test]
    fn a_path_that_is_not_there_is_an_empty_snapshot_rather_than_a_failure() {
        let root = workspace("missing");

        let snapshot = resolve(&root, "m1", "nothing-here.md").expect("resolves");

        assert!(snapshot.text.is_empty());
        assert!(snapshot.files.is_empty());
        assert_eq!(snapshot.mention, "nothing-here.md");
    }

    #[test]
    fn the_snapshot_names_the_turn_and_the_mention_as_typed() {
        let root = workspace("fields");
        write(&root, "a.md", b"x");

        let snapshot = resolve(&root, "m7", "a.md").expect("resolves");

        assert_eq!(snapshot.message_id.0, "m7");
        assert_eq!(snapshot.mention, "a.md");
        let canonical = root.canonicalize().expect("canonical");
        assert_eq!(
            snapshot.root.as_deref(),
            Some(canonical.display().to_string().as_str())
        );
    }

    #[test]
    fn an_empty_prefix_lists_the_top_of_the_workspace() {
        let root = workspace("candidates-top");
        write(&root, "a.md", b"x");
        write(&root, "docs/b.md", b"x");

        let found = candidates(&root, "");

        assert_eq!(found.names, vec!["a.md".to_string(), "docs/".to_string()]);
        assert_eq!(found.total, 2);
    }

    #[test]
    fn a_directory_is_marked_because_a_mention_of_one_carries_everything_under_it() {
        let root = workspace("candidates-dir");
        write(&root, "docs/b.md", b"x");

        assert_eq!(candidates(&root, "").names, vec!["docs/".to_string()]);
    }

    #[test]
    fn a_prefix_with_a_separator_lists_that_directory_and_narrows_on_the_rest() {
        let root = workspace("candidates-nested");
        write(&root, "src/main.rs", b"x");
        write(&root, "src/lib.rs", b"x");

        assert_eq!(
            candidates(&root, "src/ma").names,
            vec!["src/main.rs".to_string()]
        );
    }

    #[test]
    fn narrowing_matches_anywhere_in_a_name_rather_than_only_at_its_start() {
        let root = workspace("candidates-substring");
        write(&root, "src/main.rs", b"x");
        write(&root, "src/format.rs", b"x");
        write(&root, "src/notes.md", b"x");

        assert_eq!(
            candidates(&root, "src/rs").names,
            vec!["src/format.rs".to_string(), "src/main.rs".to_string()]
        );
    }

    #[test]
    fn narrowing_folds_case_the_core_way_rather_than_the_platforms() {
        let root = workspace("candidates-case");
        write(&root, "README.md", b"x");

        assert_eq!(
            candidates(&root, "readme").names,
            vec!["README.md".to_string()]
        );
    }

    #[test]
    fn a_version_control_directory_is_not_offered() {
        let root = workspace("candidates-vcs");
        write(&root, "a.md", b"x");
        write(&root, ".git/config", b"x");

        assert_eq!(candidates(&root, "").names, vec!["a.md".to_string()]);
    }

    #[test]
    fn a_prefix_that_climbs_out_of_the_workspace_offers_nothing() {
        let root = workspace("candidates-escape");
        write(&root, "a.md", b"x");

        assert!(candidates(&root, "../").names.is_empty());
    }

    #[test]
    fn the_list_is_bounded_and_sorted_so_it_is_stable() {
        let root = workspace("candidates-bound");
        for index in 0..MAX_CANDIDATES + 20 {
            write(&root, &format!("f{index:03}.md"), b"x");
        }

        let found = candidates(&root, "");

        assert_eq!(found.names.len(), MAX_CANDIDATES);
        assert_eq!(found.total, MAX_CANDIDATES + 20);
        let mut sorted = found.names.clone();
        sorted.sort();
        assert_eq!(found.names, sorted);
    }
}
