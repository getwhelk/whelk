use crate::lock::LockRecover;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

static INDEX_COUNTER: AtomicU64 = AtomicU64::new(0);

fn git_dir(workspace: &Path) -> PathBuf {
    git(workspace, &["rev-parse", "--absolute-git-dir"], None)
        .map(PathBuf::from)
        .unwrap_or_else(|_| workspace.join(".git"))
}

fn temp_index(workspace: &Path) -> PathBuf {
    git_dir(workspace).join(format!(
        "whelk-index-{}-{}",
        std::process::id(),
        INDEX_COUNTER.fetch_add(1, Ordering::SeqCst)
    ))
}

fn workspace_lock(workspace: &Path) -> Arc<Mutex<()>> {
    static LOCKS: OnceLock<Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>> = OnceLock::new();
    let key = std::fs::canonicalize(workspace).unwrap_or_else(|_| workspace.to_path_buf());
    let mut map = LOCKS
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock_recover();
    map.entry(key)
        .or_insert_with(|| Arc::new(Mutex::new(())))
        .clone()
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Checkpoint {
    pub reference: String,
    pub commit: String,
    pub turn: i64,
    pub label: String,
    pub created_at: i64,
}

pub fn is_git_repo(workspace: &Path) -> bool {
    workspace.join(".git").exists()
}

pub fn reference_for(session: &str, index: usize) -> String {
    format!("refs/whelk/checkpoints/{session}/{index}")
}

fn git(workspace: &Path, args: &[&str], index: Option<&Path>) -> Result<String, String> {
    let mut command = whelk_connectors::child_env::command("git");
    command.current_dir(workspace).args(args);
    if let Some(index) = index {
        command.env("GIT_INDEX_FILE", index);
    }
    let output = command
        .output()
        .map_err(|error| format!("cannot run git {}: {error}", args.join(" ")))?;
    if !output.status.success() {
        return Err(format!(
            "git {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

fn has_head(workspace: &Path) -> bool {
    git(workspace, &["rev-parse", "--verify", "HEAD"], None).is_ok()
}

pub fn take_checkpoint(workspace: &Path, reference: &str, label: &str) -> Result<String, String> {
    if !is_git_repo(workspace) {
        return Err("the workspace is not a git repository, so no checkpoint was taken".into());
    }
    let lock = workspace_lock(workspace);
    let _guard = lock.lock_recover();
    let index = temp_index(workspace);
    let _ = std::fs::remove_file(&index);
    if has_head(workspace) {
        git(workspace, &["read-tree", "HEAD"], Some(&index))?;
    }
    git(workspace, &["add", "-A"], Some(&index))?;
    let tree = git(workspace, &["write-tree"], Some(&index))?;
    let _ = std::fs::remove_file(&index);
    let commit = git(workspace, &["commit-tree", &tree, "-m", label], None)?;
    git(workspace, &["update-ref", reference, &commit], None)?;
    Ok(commit)
}

pub fn rewind(workspace: &Path, reference: &str) -> Result<(), String> {
    if !is_git_repo(workspace) {
        return Err("the workspace is not a git repository, so there is nothing to rewind".into());
    }
    let lock = workspace_lock(workspace);
    let _guard = lock.lock_recover();
    let tree = git(
        workspace,
        &["rev-parse", "--verify", &format!("{reference}^{{tree}}")],
        None,
    )
    .map_err(|_| format!("no checkpoint at {reference} to rewind to"))?;
    let index = temp_index(workspace);
    let _ = std::fs::remove_file(&index);
    if has_head(workspace) {
        git(workspace, &["read-tree", "HEAD"], Some(&index))?;
    }
    git(workspace, &["add", "-A"], Some(&index))?;
    git(
        workspace,
        &["read-tree", "-u", "--reset", &tree],
        Some(&index),
    )?;
    let _ = std::fs::remove_file(&index);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    struct Repo(PathBuf);

    impl Drop for Repo {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn scratch(label: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "whelk-ckpt-{label}-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::SeqCst)
        ))
    }

    fn run(dir: &Path, args: &[&str]) {
        let ok = std::process::Command::new("git")
            .current_dir(dir)
            .args(args)
            .status()
            .expect("git runs")
            .success();
        assert!(ok, "git {args:?} failed");
    }

    fn write(dir: &Path, name: &str, body: &str) {
        std::fs::write(dir.join(name), body).expect("write");
    }

    fn read(dir: &Path, name: &str) -> String {
        std::fs::read_to_string(dir.join(name)).unwrap_or_default()
    }

    fn repo() -> Repo {
        let root = scratch("repo");
        std::fs::create_dir_all(&root).expect("mkdir");
        run(&root, &["init", "-q"]);
        run(&root, &["config", "user.email", "t@t"]);
        run(&root, &["config", "user.name", "t"]);
        write(&root, "a.txt", "original\n");
        write(&root, "b.txt", "keep\n");
        run(&root, &["add", "-A"]);
        run(&root, &["commit", "-qm", "init"]);
        Repo(root)
    }

    fn head(dir: &Path) -> String {
        git(dir, &["rev-parse", "HEAD"], None).unwrap()
    }

    #[test]
    fn a_rewind_restores_a_modification_a_deletion_and_removes_an_addition() {
        let repo = repo();
        let ws = &repo.0;
        let reference = reference_for("s1", 0);
        take_checkpoint(ws, &reference, "before first write").unwrap();

        write(ws, "a.txt", "CLOBBERED\n");
        std::fs::remove_file(ws.join("b.txt")).unwrap();
        write(ws, "c.txt", "new junk\n");

        rewind(ws, &reference).unwrap();

        assert_eq!(read(ws, "a.txt"), "original\n", "a modification is undone");
        assert!(ws.join("b.txt").exists(), "a deletion is undone");
        assert_eq!(read(ws, "b.txt"), "keep\n");
        assert!(!ws.join("c.txt").exists(), "an addition is removed");
    }

    #[test]
    fn a_checkpoint_and_rewind_work_in_a_worktree_where_dot_git_is_a_file() {
        let repo = repo();
        let worktree = scratch("wt");
        run(
            &repo.0,
            &[
                "worktree",
                "add",
                "-q",
                "-b",
                "side",
                worktree.to_str().unwrap(),
            ],
        );
        let _cleanup = Repo(worktree.clone());
        let ws = &worktree;
        assert!(
            ws.join(".git").is_file(),
            "a worktree's .git is a gitlink file"
        );

        let reference = reference_for("wt1", 0);
        take_checkpoint(ws, &reference, "before first write").unwrap();
        let index_dir = git_dir(ws);
        assert!(
            index_dir.to_string_lossy().contains("/worktrees/"),
            "the temp index resolves to the worktree git dir, not the gitlink file: {index_dir:?}"
        );

        write(ws, "a.txt", "CLOBBERED\n");
        write(ws, "new.txt", "junk\n");
        rewind(ws, &reference).unwrap();
        assert_eq!(
            read(ws, "a.txt"),
            "original\n",
            "the worktree edit is undone"
        );
        assert!(
            !ws.join("new.txt").exists(),
            "the worktree addition is removed"
        );
    }

    #[test]
    fn a_checkpoint_leaves_head_and_the_branch_alone() {
        let repo = repo();
        let ws = &repo.0;
        let before = head(ws);
        let branch = git(ws, &["branch", "--show-current"], None).unwrap();

        write(ws, "a.txt", "changed\n");
        take_checkpoint(ws, &reference_for("s1", 0), "cp").unwrap();

        assert_eq!(head(ws), before, "HEAD does not move");
        assert_eq!(
            git(ws, &["branch", "--show-current"], None).unwrap(),
            branch,
            "the branch does not move"
        );
    }

    #[test]
    fn a_checkpoint_does_not_stage_the_worktree_into_the_real_index() {
        let repo = repo();
        let ws = &repo.0;
        write(ws, "a.txt", "changed\n");
        take_checkpoint(ws, &reference_for("s1", 0), "cp").unwrap();
        let staged = git(ws, &["diff", "--cached", "--name-only"], None).unwrap();
        assert!(
            staged.is_empty(),
            "the real index is untouched, so nothing is staged: {staged:?}"
        );
    }

    #[test]
    fn two_checkpoints_in_a_session_keep_distinct_refs() {
        let repo = repo();
        let ws = &repo.0;
        write(ws, "a.txt", "one\n");
        let first = take_checkpoint(ws, &reference_for("s1", 0), "cp0").unwrap();
        write(ws, "a.txt", "two\n");
        let second = take_checkpoint(ws, &reference_for("s1", 1), "cp1").unwrap();
        assert_ne!(first, second);

        rewind(ws, &reference_for("s1", 0)).unwrap();
        assert_eq!(
            read(ws, "a.txt"),
            "one\n",
            "the earlier checkpoint restores its state"
        );
    }

    #[test]
    fn a_non_repo_workspace_reports_rather_than_panics() {
        let root = scratch("nonrepo");
        std::fs::create_dir_all(&root).unwrap();
        let guard = Repo(root.clone());
        let err = take_checkpoint(&guard.0, &reference_for("s1", 0), "cp").unwrap_err();
        assert!(err.contains("not a git repository"), "{err}");
        let err = rewind(&guard.0, &reference_for("s1", 0)).unwrap_err();
        assert!(err.contains("not a git repository"), "{err}");
    }

    #[test]
    fn a_rewind_to_a_missing_checkpoint_reports() {
        let repo = repo();
        let err = rewind(&repo.0, &reference_for("s1", 9)).unwrap_err();
        assert!(err.contains("no checkpoint"), "{err}");
    }
}
