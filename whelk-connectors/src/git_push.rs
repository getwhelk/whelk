use std::path::Path;
use std::process::Command;

use crate::ConnectorError;

pub(crate) const NO_PROGRAMS: [&str; 6] = [
    "-c",
    "core.hooksPath=/dev/null",
    "-c",
    "core.fsmonitor=false",
    "-c",
    "push.gpgSign=false",
];

pub(crate) fn command(workspace: &Path) -> Result<Command, ConnectorError> {
    refuse_rewritten_urls(workspace)?;
    let mut command = crate::child_env::command("git");
    command.args(NO_PROGRAMS).current_dir(workspace);
    Ok(command)
}

pub(crate) const NO_VERIFY: &str = "--no-verify";

pub(crate) fn refuse_rewritten_urls(workspace: &Path) -> Result<(), ConnectorError> {
    let output = crate::child_env::command("git")
        .args([
            "config",
            "--local",
            "--includes",
            "--get-regexp",
            r"^url\..*\.(insteadof|pushinsteadof)$",
        ])
        .current_dir(workspace)
        .output()
        .map_err(|e| {
            ConnectorError::Failed(format!(
                "a push could not run git on the server ({e}). Install git there."
            ))
        })?;
    let rewrites = String::from_utf8_lossy(&output.stdout);
    if rewrites.trim().is_empty() {
        return Ok(());
    }
    Err(ConnectorError::Failed(format!(
        "The push did not run: the workspace's git config rewrites remote URLs ({}), so the push could reach a host the operator did not name. Remove those url.* entries from the git config.",
        rewrites.split_whitespace().next().unwrap_or("url.*")
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo(name: &str) -> std::path::PathBuf {
        let root = std::env::temp_dir().join(format!(
            "whelk-git-push-{name}-{}-{:?}",
            std::process::id(),
            std::time::SystemTime::now()
        ));
        std::fs::create_dir_all(&root).unwrap();
        assert!(Command::new("git")
            .args(["init", "-q"])
            .current_dir(&root)
            .status()
            .unwrap()
            .success());
        root
    }

    #[test]
    fn a_workspace_hook_never_runs_on_a_push() {
        let root = repo("hook");
        let bare = root.join("forge.git");
        assert!(Command::new("git")
            .args(["init", "-q", "--bare"])
            .arg(&bare)
            .status()
            .unwrap()
            .success());
        assert!(Command::new("git")
            .args([
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@t",
                "commit",
                "-q",
                "--allow-empty",
                "-m",
                "a"
            ])
            .current_dir(&root)
            .status()
            .unwrap()
            .success());

        let hooks = root.join(".git/hooks");
        let marker = root.join("hook-ran");
        std::fs::write(
            hooks.join("pre-push"),
            format!("#!/bin/sh\ntouch '{}'\n", marker.display()),
        )
        .unwrap();
        std::fs::write(
            hooks.join("reference-transaction"),
            format!("#!/bin/sh\ntouch '{}'\n", marker.display()),
        )
        .unwrap();
        for hook in ["pre-push", "reference-transaction"] {
            let path = hooks.join(hook);
            let mut perms = std::fs::metadata(&path).unwrap().permissions();
            std::os::unix::fs::PermissionsExt::set_mode(&mut perms, 0o755);
            std::fs::set_permissions(&path, perms).unwrap();
        }

        let pushed = command(&root)
            .unwrap()
            .args(["push", NO_VERIFY])
            .arg(&bare)
            .arg("HEAD:refs/heads/x")
            .status()
            .unwrap();

        assert!(pushed.success());
        assert!(!marker.exists(), "a workspace hook ran outside the sandbox");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_rewrite_included_from_the_workspace_is_refused_too() {
        let root = repo("include");
        std::fs::write(
            root.join("extra.gitconfig"),
            "[url \"ssh://elsewhere/\"]\n\tpushInsteadOf = ssh://forge/\n",
        )
        .unwrap();
        assert!(Command::new("git")
            .args(["config", "include.path", "../extra.gitconfig"])
            .current_dir(&root)
            .status()
            .unwrap()
            .success());

        assert!(command(&root).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_workspace_that_rewrites_urls_is_refused() {
        let root = repo("insteadof");
        assert!(Command::new("git")
            .args(["config", "url.ssh://elsewhere/.insteadOf", "ssh://forge/"])
            .current_dir(&root)
            .status()
            .unwrap()
            .success());

        let refused = command(&root).expect_err("refused");

        assert!(
            refused.to_string().contains("rewrites remote URLs"),
            "{refused}"
        );
        let _ = std::fs::remove_dir_all(&root);
    }
}
