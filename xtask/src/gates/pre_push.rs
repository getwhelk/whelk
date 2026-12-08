use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use super::args::plain_run;
use super::Outcome;
use crate::tree::Tree;

const GATE: &str = "test-pre-push";
const HOOK: &str = ".githooks/pre-push";
const MARK: &str = "FAKE PRECHECK RAN";
const ZERO: &str = "0000000000000000000000000000000000000000";

static SCRATCH: AtomicU32 = AtomicU32::new(0);

pub fn run(tree: &Tree, args: &[String]) -> Outcome {
    if let Err(problem) = plain_run(GATE, args) {
        return Outcome::usage(problem);
    }
    match cases(&tree.path(HOOK)) {
        Ok((failures, count)) if failures.is_empty() => {
            Outcome::pass(vec![format!("{GATE}: {count} cases pass.")])
        }
        Ok((failures, _)) => Outcome::refuse(
            failures
                .into_iter()
                .map(|failure| format!("{GATE}: {failure}"))
                .collect(),
        ),
        Err(problem) => Outcome::refuse(vec![format!("{GATE}: {problem}")]),
    }
}

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Result<Scratch, String> {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |it| it.as_nanos());
        let path = std::env::temp_dir().join(format!(
            "xtask-{GATE}-{}-{nanos}-{}",
            std::process::id(),
            SCRATCH.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&path).map_err(|error| {
            format!(
                "cannot make a temporary directory at {}: {error}. Free space in the temporary directory, then run the gate again.",
                path.display()
            )
        })?;
        Ok(Scratch(path))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn clean_env(command: &mut Command) -> &mut Command {
    command
        .env_clear()
        .envs(std::env::vars_os().filter(|(name, _)| !name.to_string_lossy().starts_with("GIT_")))
}

fn git(repo: &Path, args: &[&str]) -> Result<String, String> {
    let output = clean_env(Command::new("git").arg("-C").arg(repo).args(args))
        .env("GIT_AUTHOR_NAME", "t")
        .env("GIT_AUTHOR_EMAIL", "t@t")
        .env("GIT_COMMITTER_NAME", "t")
        .env("GIT_COMMITTER_EMAIL", "t@t")
        .stdin(Stdio::null())
        .output()
        .map_err(|error| {
            format!("git could not start: {error}. Install git, then run the gate again.")
        })?;
    if !output.status.success() {
        return Err(format!(
            "git {} failed in the test repository: {}. Check that git works here, then run the gate again.",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

fn commit(repo: &Path, name: &str) -> Result<String, String> {
    std::fs::write(repo.join(name), name)
        .map_err(|error| format!("cannot write {name} in the test repository: {error}"))?;
    git(repo, &["add", name])?;
    git(repo, &["commit", "-q", "--no-verify", "-m", name])?;
    git(repo, &["rev-parse", "HEAD"])
}

struct Shas {
    base: String,
    main: String,
    feature: String,
}

fn build(root: &Path) -> Result<(PathBuf, Shas), String> {
    let repo = root.join("repo");
    let scripts = repo.join("scripts");
    std::fs::create_dir_all(&scripts)
        .map_err(|error| format!("cannot make the test repository: {error}"))?;
    git(&repo, &["init", "-q", "-b", "main"])?;
    let precheck = scripts.join("precheck.sh");
    std::fs::write(&precheck, format!("#!/bin/sh\necho '{MARK}'\n"))
        .and_then(|()| std::fs::set_permissions(&precheck, std::fs::Permissions::from_mode(0o755)))
        .map_err(|error| format!("cannot write the fake precheck.sh: {error}"))?;
    let base = commit(&repo, "base")?;
    let main = commit(&repo, "main")?;
    git(&repo, &["update-ref", "refs/remotes/origin/main", &main])?;
    git(&repo, &["checkout", "-q", "-b", "feature"])?;
    let feature = commit(&repo, "feature")?;
    Ok((
        repo,
        Shas {
            base,
            main,
            feature,
        },
    ))
}

fn hook(hook: &Path, repo: &Path, lines: &[String]) -> Result<String, String> {
    let mut child = clean_env(&mut Command::new("bash"))
        .arg(hook)
        .arg("origin")
        .arg(repo.join("remote.git"))
        .current_dir(repo)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| {
            format!("bash could not start: {error}. Install bash, then run the gate again.")
        })?;
    let input: String = lines.iter().map(|line| format!("{line}\n")).collect();
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(input.as_bytes());
    }
    let output = child
        .wait_with_output()
        .map_err(|error| format!("the hook did not finish: {error}"))?;
    Ok(format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    ))
}

fn line(sha: &str, reference: &str) -> String {
    format!("{reference} {sha} {reference} {ZERO}")
}

fn cases(hook_path: &Path) -> Result<(Vec<String>, usize), String> {
    if !hook_path.is_file() {
        return Err(format!(
            "{} is missing. Restore the hook from git, then run the gate again.",
            hook_path.display()
        ));
    }
    let scratch = Scratch::new()?;
    let (repo, shas) = build(&scratch.0)?;
    let beta = "refs/heads/beta";
    let cases: Vec<(&str, Vec<String>, bool)> = vec![
        (
            "the tip of origin/main",
            vec![line(&shas.main, beta)],
            false,
        ),
        (
            "an older commit of origin/main",
            vec![line(&shas.base, beta)],
            false,
        ),
        (
            "two refs, both on origin/main",
            vec![line(&shas.main, beta), line(&shas.base, "refs/heads/live")],
            false,
        ),
        (
            "a commit not on origin/main",
            vec![line(&shas.feature, "refs/heads/feature")],
            true,
        ),
        (
            "one ref on main and one not",
            vec![
                line(&shas.main, beta),
                line(&shas.feature, "refs/heads/feature"),
            ],
            true,
        ),
        (
            "a delete only",
            vec![format!("(delete) {ZERO} refs/heads/old {}", shas.base)],
            false,
        ),
    ];
    let mut failures = Vec::new();
    for (label, refs, runs) in &cases {
        let out = hook(hook_path, &repo, refs)?;
        if out.contains(MARK) != *runs {
            failures.push(format!(
                "{label}: precheck {}. Output:\n{out}",
                if *runs { "did not run" } else { "ran" }
            ));
        }
        if !runs && !out.contains("skipping precheck") && !out.contains("nothing to check") {
            failures.push(format!(
                "{label}: the hook skipped with no line that says why. Output:\n{out}"
            ));
        }
    }
    git(&repo, &["update-ref", "-d", "refs/remotes/origin/main"])?;
    let out = hook(hook_path, &repo, &[line(&shas.main, beta)])?;
    if !out.contains(MARK) {
        failures.push(format!(
            "with no origin/main, precheck must run. Output:\n{out}"
        ));
    }
    Ok((failures, cases.len() + 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hook_skips_precheck_only_with_a_reason() {
        let root = crate::tree::repo_root();
        let (failures, count) = cases(&root.join(HOOK)).expect("the cases run");
        assert!(failures.is_empty(), "{failures:#?}");
        assert_eq!(count, 7);
    }

    #[test]
    fn a_hook_that_always_skips_is_caught() {
        let scratch = Scratch::new().expect("a temporary directory");
        let hook = scratch.0.join("pre-push");
        std::fs::write(
            &hook,
            "#!/bin/bash\ncat >/dev/null\necho 'pre-push: skipping precheck'\n",
        )
        .expect("the hook");
        let (failures, _) = cases(&hook).expect("the cases run");
        assert_eq!(failures.len(), 3, "{failures:#?}");
    }

    #[test]
    fn the_scratch_directory_is_removed() {
        let path = {
            let scratch = Scratch::new().expect("a temporary directory");
            scratch.0.clone()
        };
        assert!(!path.exists());
    }
}
