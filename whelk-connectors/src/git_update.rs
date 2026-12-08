use std::path::Path;

pub enum UpdateOutcome {
    NoCommit,
    Rewritten(String),
    FetchFailed(String),
    NoUpstream,
    AlreadyCurrent { target: String },
    Updated { target: String, head: String },
    Conflict { target: String, why: String },
}

impl UpdateOutcome {
    pub fn said(&self) -> String {
        match self {
            UpdateOutcome::NoCommit => {
                "The workspace has no commit yet, so there is nothing to update.".to_string()
            }
            UpdateOutcome::Rewritten(why) => why.clone(),
            UpdateOutcome::FetchFailed(why) => {
                format!("The fetch from the upstream failed on the server: {why}")
            }
            UpdateOutcome::NoUpstream => {
                "This branch has no upstream to update from. Set one, or name the remote branch."
                    .to_string()
            }
            UpdateOutcome::AlreadyCurrent { target } => format!("Already current with {target}."),
            UpdateOutcome::Updated { target, head } => {
                format!("Updated to {} on {target}.", head.trim())
            }
            UpdateOutcome::Conflict { target, why } => format!(
                "The update from {target} hit a conflict, so nothing changed. A person must \
                 resolve it: {why}"
            ),
        }
    }

    pub fn changed(&self) -> bool {
        matches!(self, UpdateOutcome::Updated { .. })
    }

    pub fn is_ok(&self) -> bool {
        matches!(
            self,
            UpdateOutcome::Updated { .. } | UpdateOutcome::AlreadyCurrent { .. }
        )
    }
}

pub fn update(workspace: &Path, run: impl Fn(&[&str]) -> Result<String, String>) -> UpdateOutcome {
    if let Err(why) = crate::git_push::refuse_rewritten_urls(workspace) {
        return UpdateOutcome::Rewritten(why.to_string());
    }
    if run(&["rev-parse", "--verify", "-q", "HEAD"]).is_err() {
        return UpdateOutcome::NoCommit;
    }
    if let Err(why) = run(&["fetch", "--prune"]) {
        return UpdateOutcome::FetchFailed(why);
    }
    let target = run(&[
        "rev-parse",
        "--abbrev-ref",
        "--symbolic-full-name",
        "@{upstream}",
    ])
    .ok()
    .filter(|name| !name.trim().is_empty())
    .or_else(|| {
        run(&["rev-parse", "--abbrev-ref", "origin/HEAD"])
            .ok()
            .filter(|name| !name.trim().is_empty() && name.trim() != "origin/HEAD")
    })
    .or_else(|| {
        run(&["rev-parse", "--verify", "-q", "origin/main"])
            .ok()
            .map(|_| "origin/main".to_string())
    });
    let Some(target) = target else {
        return UpdateOutcome::NoUpstream;
    };
    let target = target.trim().to_string();
    let behind = run(&["rev-list", "--count", &format!("HEAD..{target}")])
        .ok()
        .map(|out| out.trim().to_string())
        .unwrap_or_else(|| "0".to_string());
    if behind == "0" {
        return UpdateOutcome::AlreadyCurrent { target };
    }
    match run(&["rebase", &target]) {
        Ok(_) => {
            let head = run(&["rev-parse", "--short", "HEAD"]).unwrap_or_default();
            UpdateOutcome::Updated { target, head }
        }
        Err(why) => {
            let _ = run(&["rebase", "--abort"]);
            UpdateOutcome::Conflict { target, why }
        }
    }
}

pub fn run_in(workspace: &Path, args: &[&str]) -> Result<String, String> {
    let output = crate::child_env::command("git")
        .args(crate::git_push::NO_PROGRAMS)
        .arg("-C")
        .arg(workspace)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .map_err(|why| format!("git did not run on the server ({why}). Install git there."))?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        Err(String::from_utf8_lossy(&output.stderr).trim().to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::process::Command;

    fn git(dir: &Path, args: &[&str]) {
        assert!(Command::new("git")
            .args(args)
            .current_dir(dir)
            .status()
            .unwrap()
            .success());
    }

    fn repo(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "whelk-git-update-{name}-{}-{:?}",
            std::process::id(),
            std::time::SystemTime::now()
        ));
        std::fs::create_dir_all(&root).unwrap();
        git(&root, &["init", "-q", "-b", "main"]);
        git(&root, &["config", "user.email", "t@example.com"]);
        git(&root, &["config", "user.name", "t"]);
        root
    }

    fn clone_of(origin: &Path, name: &str) -> PathBuf {
        let into = std::env::temp_dir().join(format!(
            "whelk-git-update-clone-{name}-{}-{:?}",
            std::process::id(),
            std::time::SystemTime::now()
        ));
        git(
            origin.parent().unwrap(),
            &[
                "clone",
                "-q",
                origin.to_str().unwrap(),
                into.to_str().unwrap(),
            ],
        );
        git(&into, &["config", "user.email", "t@example.com"]);
        git(&into, &["config", "user.name", "t"]);
        into
    }

    fn commit(dir: &Path, file: &str, body: &str) {
        std::fs::write(dir.join(file), body).unwrap();
        git(dir, &["add", "."]);
        git(dir, &["commit", "-qm", file]);
    }

    #[test]
    fn a_stale_branch_updates_and_a_current_one_says_so() {
        let origin = repo("origin");
        commit(&origin, "a.txt", "one");
        let clone = clone_of(&origin, "work");

        let current = update(&clone, |args| run_in(&clone, args));
        assert!(
            matches!(current, UpdateOutcome::AlreadyCurrent { .. }),
            "a fresh clone is current: {}",
            current.said()
        );

        commit(&origin, "b.txt", "two");
        let outcome = update(&clone, |args| run_in(&clone, args));
        assert!(
            matches!(outcome, UpdateOutcome::Updated { .. }),
            "a behind clone updates: {}",
            outcome.said()
        );
        assert!(clone.join("b.txt").exists());
    }

    #[test]
    fn a_rebase_conflict_is_reported_and_nothing_changes() {
        let origin = repo("origin-conflict");
        commit(&origin, "shared.txt", "base");
        let clone = clone_of(&origin, "conflict");

        commit(&origin, "shared.txt", "origin change");
        commit(&clone, "shared.txt", "local change");

        let outcome = update(&clone, |args| run_in(&clone, args));
        assert!(
            matches!(outcome, UpdateOutcome::Conflict { .. }),
            "a divergent edit conflicts: {}",
            outcome.said()
        );
        assert_eq!(
            std::fs::read_to_string(clone.join("shared.txt")).unwrap(),
            "local change",
            "the local tree is left as it was"
        );
    }
}
