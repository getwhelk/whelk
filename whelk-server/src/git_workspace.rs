use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde_json::Value;

const GIT_KEYS: [&str; 3] = ["remote", "base", "branch"];
const MARKER: &str = "whelk-session";
const CLONE_DEADLINE: Duration = Duration::from_secs(600);
const SETUP_DEADLINE: Duration = Duration::from_secs(1800);
const FINGERPRINT: &str = "whelk-base-lockfiles";

/// The lockfiles whose change refreshes a prepared base. When any of these
/// tracked files changes, the base reinstalls its dependencies.
const LOCKFILES: [&str; 14] = [
    "Cargo.lock",
    "package-lock.json",
    "pnpm-lock.yaml",
    "yarn.lock",
    "bun.lock",
    "uv.lock",
    "poetry.lock",
    "requirements.txt",
    "go.sum",
    "Gemfile.lock",
    "composer.lock",
    "Package.resolved",
    "Podfile.lock",
    "gradle.lockfile",
];

/// The setup script a repo can carry to install its dependencies into the
/// prepared base. The first that exists wins; else the operator's
/// WHELK_SERVER_WORK_SETUP command runs; else the base is a warm clone only.
const SETUP_SCRIPTS: [&str; 2] = [".whelk/setup", ".whelk/setup.sh"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitSource {
    pub remote: String,
    pub base: String,
    pub branch: String,
}

pub fn parse(value: &Value) -> Result<GitSource, String> {
    let Some(map) = value.as_object() else {
        return Err(
            "`git` must be an object: {\"remote\": ..., \"base\": ..., \"branch\": ...}."
                .to_string(),
        );
    };
    if let Some(unknown) = map.keys().find(|key| !GIT_KEYS.contains(&key.as_str())) {
        return Err(format!(
            "`git.{unknown}` is not a key POST /session takes. Send remote, base and branch."
        ));
    }
    let field = |key: &str| -> Result<String, String> {
        match map.get(key) {
            Some(Value::String(text)) if !text.trim().is_empty() => Ok(text.trim().to_string()),
            _ => Err(format!(
                "`git.{key}` is required and must be a string: the remote to clone, the ref to start from, and the branch to create."
            )),
        }
    };
    let source = GitSource {
        remote: field("remote")?,
        base: field("base")?,
        branch: field("branch")?,
    };
    if !remote_is_safe(&source.remote) {
        return Err(format!(
            "`git.remote` \"{}\" is not a remote this server clones. Use an https://, ssh://, git@host:path or file:// URL.",
            redact(&source.remote)
        ));
    }
    if !ref_is_plain(&source.base) {
        return Err(format!(
            "`git.base` \"{}\" is not a branch name or a commit. Name the ref to start from, such as main.",
            source.base
        ));
    }
    if !ref_is_plain(&source.branch) || source.branch == "HEAD" {
        return Err(format!(
            "`git.branch` \"{}\" is not a branch name. Name the branch the session creates, such as feature/short-name.",
            source.branch
        ));
    }
    Ok(source)
}

fn remote_is_safe(remote: &str) -> bool {
    let allowed_scheme = ["https://", "ssh://", "file://"]
        .iter()
        .any(|scheme| remote.starts_with(scheme))
        || (remote.contains('@') && remote.contains(':') && !remote.contains("://"));
    allowed_scheme
        && !remote.starts_with('-')
        && !remote.chars().any(|c| c.is_whitespace() || c.is_control())
}

fn ref_is_plain(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '/' | '-'))
        && !name.starts_with(['-', '/', '.'])
        && !name.ends_with(['/', '.'])
        && !name.ends_with(".lock")
        && !name.contains("..")
        && !name.contains("//")
}

pub fn redact(remote: &str) -> String {
    match remote.split_once("://") {
        Some((scheme, rest)) => match rest.split_once('/') {
            Some((authority, path)) if authority.contains('@') => {
                let host = authority.rsplit('@').next().unwrap_or(authority);
                format!("{scheme}://***@{host}/{path}")
            }
            _ => remote.to_string(),
        },
        None => remote.to_string(),
    }
}

pub fn work_root() -> PathBuf {
    crate::config::setting("WORK_ROOT")
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .map(|value| crate::session::expand_workspace(&value))
        .unwrap_or_else(|| {
            std::env::var("HOME")
                .map(PathBuf::from)
                .unwrap_or_else(|_| PathBuf::from("."))
                .join("whelk-work")
        })
}

pub fn mark(dir: &Path, session_id: &str) {
    let _ = std::fs::write(dir.join(".git").join(MARKER), session_id);
}

pub fn owner_of(dir: &Path) -> Option<String> {
    std::fs::read_to_string(dir.join(".git").join(MARKER))
        .ok()
        .map(|id| id.trim().to_string())
        .filter(|id| !id.is_empty())
}

pub fn sweep(root: &Path, keep: &std::collections::HashSet<String>) -> usize {
    let Ok(entries) = std::fs::read_dir(root) else {
        return 0;
    };
    entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|dir| owner_of(dir).is_some_and(|id| !keep.contains(&id)))
        .filter(|dir| std::fs::remove_dir_all(dir).is_ok())
        .count()
}

pub fn prepare(
    source: &GitSource,
    root: &Path,
    token: Option<&str>,
    cancelled: &AtomicBool,
) -> Result<PathBuf, String> {
    make_root(root)?;
    if base_prepare_enabled() {
        return prepare_from_base(
            source,
            root,
            &base_root(),
            crate::config::setting("WORK_SETUP")
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty())
                .as_deref(),
            token,
            cancelled,
        );
    }
    let dir = root.join(folder_name(&source.branch));
    let result = clone_and_branch(source, &dir, token).and_then(|()| cancel_check(cancelled));
    if result.is_err() {
        let _ = std::fs::remove_dir_all(&dir);
    }
    result.map(|()| dir)
}

fn make_root(root: &Path) -> Result<(), String> {
    std::fs::create_dir_all(root).map_err(|e| {
        format!(
            "this server could not make its work folder {} ({e}). Set WHELK_SERVER_WORK_ROOT to a folder it can write.",
            root.display()
        )
    })
}

fn cancel_check(cancelled: &AtomicBool) -> Result<(), String> {
    if cancelled.load(Ordering::SeqCst) {
        Err(
            "the request went away before the clone finished, so the clone was removed."
                .to_string(),
        )
    } else {
        Ok(())
    }
}

/// True when the operator asked the server to keep a prepared Work base.
pub fn base_prepare_enabled() -> bool {
    crate::config::flag_is_on(crate::config::setting("WORK_PREPARE").as_deref())
}

/// The folder that holds the prepared bases, one per remote and base ref.
fn base_root() -> PathBuf {
    crate::config::setting("WORK_BASE_ROOT")
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .map(|value| crate::session::expand_workspace(&value))
        .unwrap_or_else(|| work_root().join(".bases"))
}

fn fnv1a(bytes: &[u8]) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{hash:016x}")
}

/// The base folder name for a remote and its base ref. It is stable across
/// restarts, so a second session for the same repo reuses the same base.
fn base_key(source: &GitSource) -> String {
    fnv1a(format!("{}\n{}", source.remote, source.base).as_bytes())
}

/// One lock per base key, so two sessions for the same repo never build or
/// refresh the base at the same time.
fn base_lock(key: &str) -> Arc<Mutex<()>> {
    use crate::lock::LockRecover;
    static LOCKS: OnceLock<Mutex<HashMap<String, Arc<Mutex<()>>>>> = OnceLock::new();
    let mut map = LOCKS
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock_recover();
    Arc::clone(map.entry(key.to_string()).or_default())
}

fn prepare_from_base(
    source: &GitSource,
    root: &Path,
    bases: &Path,
    setup: Option<&str>,
    token: Option<&str>,
    cancelled: &AtomicBool,
) -> Result<PathBuf, String> {
    use crate::lock::LockRecover;
    make_root(root)?;
    let key = base_key(source);
    let lock = base_lock(&key);
    let _guard = lock.lock_recover();
    let base = bases.join(&key);
    ensure_base(source, &base, setup, token, cancelled)?;
    let dir = root.join(folder_name(&source.branch));
    let result = snapshot(&base, &dir)
        .and_then(|()| cancel_check(cancelled))
        .and_then(|()| {
            run(
                git(Some(&dir))
                    .args(["checkout", "--quiet", "-b", &source.branch])
                    .arg("--"),
                &format!("check out {}", source.branch),
                &source.remote,
            )
        });
    if result.is_err() {
        let _ = std::fs::remove_dir_all(&dir);
    }
    result.map(|()| dir)
}

/// Build the base when it is missing; otherwise refresh it. A build must
/// succeed, because the session has no tree without it. A refresh keeps the
/// warm base over a transient fetch failure, but when it cannot bring the base
/// to the requested ref it rebuilds, so a session never snapshots a base that
/// is stuck on a ref the remote no longer has. A rebuild fails loudly when the
/// ref is truly gone, rather than serving old code without a word.
fn ensure_base(
    source: &GitSource,
    base: &Path,
    setup: Option<&str>,
    token: Option<&str>,
    cancelled: &AtomicBool,
) -> Result<(), String> {
    if base.join(".git").is_dir() && refresh_base(source, base, setup, token) {
        return Ok(());
    }
    let _ = std::fs::remove_dir_all(base);
    let built = build_base(source, base, setup, token, cancelled);
    if built.is_err() {
        let _ = std::fs::remove_dir_all(base);
    }
    built
}

fn build_base(
    source: &GitSource,
    base: &Path,
    setup: Option<&str>,
    token: Option<&str>,
    cancelled: &AtomicBool,
) -> Result<(), String> {
    if let Some(parent) = base.parent() {
        make_root(parent)?;
    }
    let mut clone = git(None);
    clone
        .args(["clone", "--quiet", "--"])
        .arg(&source.remote)
        .arg(base);
    apply_clone_credentials(&mut clone, &source.remote, token)?;
    run(
        &mut clone,
        &format!("clone the base of {}", redact(&source.remote)),
        &source.remote,
    )?;
    let start = resolve_start(base, source)?;
    run(
        git(Some(base))
            .args(["checkout", "--quiet", &start])
            .arg("--"),
        &format!("check out the base at {start}"),
        &source.remote,
    )?;
    cancel_check(cancelled)?;
    run_setup(base, setup)?;
    store_fingerprint(base, &lockfile_fingerprint(base));
    Ok(())
}

/// Bring the base to the latest of its ref and reinstall when a lockfile
/// changed. It returns whether the base is usable as it stands. A fetch that
/// fails keeps the warm base, because the fetch failure is usually transient
/// and the base still holds working code. A ref that no longer resolves, or a
/// reset that fails, returns false, so the caller rebuilds rather than serve a
/// base that cannot reach the requested ref.
fn refresh_base(source: &GitSource, base: &Path, setup: Option<&str>, token: Option<&str>) -> bool {
    let mut fetch = git(Some(base));
    fetch.args(["fetch", "--quiet", "origin"]);
    if apply_clone_credentials(&mut fetch, &source.remote, token).is_err()
        || run(&mut fetch, "fetch the base", &source.remote).is_err()
    {
        return true;
    }
    let Ok(start) = resolve_start(base, source) else {
        return false;
    };
    if run(
        git(Some(base)).args(["reset", "--quiet", "--hard", &start]),
        "update the base",
        &source.remote,
    )
    .is_err()
    {
        return false;
    }
    let fingerprint = lockfile_fingerprint(base);
    if stored_fingerprint(base).as_deref() != Some(fingerprint.as_str())
        && run_setup(base, setup).is_ok()
    {
        store_fingerprint(base, &lockfile_fingerprint(base));
    }
    true
}

/// Install the base's dependencies. A repo setup script wins; else the
/// operator's command runs; else the base is a warm clone with no install.
/// The script runs on the server, with the network, at the same trust as the
/// clone, not inside the session sandbox, because an install needs the network
/// that the sandbox denies.
fn run_setup(base: &Path, setup: Option<&str>) -> Result<(), String> {
    let mut command = if let Some(script) = SETUP_SCRIPTS
        .iter()
        .map(|rel| base.join(rel))
        .find(|path| path.is_file())
    {
        let mut command = whelk_connectors::child_env::command("sh");
        command.arg(script);
        command
    } else if let Some(setup) = setup.filter(|value| !value.trim().is_empty()) {
        let mut command = whelk_connectors::child_env::command("sh");
        command.arg("-c").arg(setup);
        command
    } else {
        return Ok(());
    };
    command
        .current_dir(base)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("WHELK_WORK_BASE", base);
    run_bounded(
        &mut command,
        SETUP_DEADLINE,
        "install the base dependencies",
    )
}

/// A fingerprint of the tracked lockfiles, so a base reinstalls only when a
/// lockfile changes, not on every code change.
fn lockfile_fingerprint(base: &Path) -> String {
    let Ok(listed) = git(Some(base)).args(["ls-files", "-z"]).output() else {
        return String::new();
    };
    if !listed.status.success() {
        return String::new();
    }
    let mut parts: Vec<String> = listed
        .stdout
        .split(|byte| *byte == 0)
        .filter(|path| !path.is_empty())
        .map(|path| String::from_utf8_lossy(path).into_owned())
        .filter(|path| {
            let name = path.rsplit('/').next().unwrap_or(path);
            LOCKFILES.contains(&name)
        })
        .filter_map(|path| {
            std::fs::read(base.join(&path))
                .ok()
                .map(|bytes| format!("{path}:{}", fnv1a(&bytes)))
        })
        .collect();
    parts.sort();
    fnv1a(parts.join("\n").as_bytes())
}

fn stored_fingerprint(base: &Path) -> Option<String> {
    std::fs::read_to_string(base.join(".git").join(FINGERPRINT))
        .ok()
        .map(|text| text.trim().to_string())
        .filter(|text| !text.is_empty())
}

fn store_fingerprint(base: &Path, fingerprint: &str) {
    let _ = std::fs::write(base.join(".git").join(FINGERPRINT), fingerprint);
}

/// Copy the base into the session folder. On a copy-on-write filesystem such
/// as APFS, the copy shares blocks and finishes in a moment, so the installed
/// dependencies arrive with no second install. A plain copy is the fallback.
fn snapshot(base: &Path, dest: &Path) -> Result<(), String> {
    let cow = if cfg!(target_os = "macos") {
        &["-c", "-R"][..]
    } else {
        &["-a", "--reflink=auto"][..]
    };
    if Command::new("cp")
        .args(cow)
        .arg(base)
        .arg(dest)
        .status()
        .is_ok_and(|status| status.success())
        && dest.join(".git").is_dir()
    {
        return Ok(());
    }
    let _ = std::fs::remove_dir_all(dest);
    let copied = Command::new("cp")
        .arg("-R")
        .arg(base)
        .arg(dest)
        .status()
        .map_err(|e| format!("this server could not copy the prepared base ({e})."))?;
    if copied.success() && dest.join(".git").is_dir() {
        Ok(())
    } else {
        Err("this server could not copy the prepared base into the session folder.".to_string())
    }
}

fn run_bounded(command: &mut Command, deadline: Duration, what: &str) -> Result<(), String> {
    let mut child = command
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| format!("this server could not {what} ({e})."))?;
    let mut said = child.stderr.take();
    let reader = std::thread::spawn(move || {
        let mut text = String::new();
        if let Some(said) = said.as_mut() {
            let _ = std::io::Read::read_to_string(said, &mut text);
        }
        text
    });
    let stop = Instant::now() + deadline;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if Instant::now() < stop => std::thread::sleep(Duration::from_millis(100)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };
    let said = reader.join().unwrap_or_default();
    let said = said.trim();
    match status {
        Some(status) if status.success() => Ok(()),
        Some(_) => Err(format!("the step to {what} failed: {said}")),
        None => Err(format!(
            "the step to {what} did not finish within {} minutes, so it was stopped.",
            deadline.as_secs() / 60
        )),
    }
}

fn folder_name(branch: &str) -> String {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let stem: String = branch
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("{stem}-{nonce:x}-{}", NEXT.fetch_add(1, Ordering::Relaxed))
}

fn remote_is_ssh(remote: &str) -> bool {
    remote.starts_with("ssh://") || (!remote.contains("://") && remote.contains('@'))
}

fn remote_is_github_https(remote: &str) -> bool {
    remote.starts_with("https://github.com/") || remote.starts_with("https://github.com:")
}

/// The origin (scheme and host) of an https remote, for a credential key.
fn https_origin(remote: &str) -> Option<String> {
    let rest = remote.strip_prefix("https://")?;
    let authority = rest.split('/').next().unwrap_or(rest);
    let host = authority.rsplit('@').next().unwrap_or(authority);
    (!host.is_empty()).then(|| format!("https://{host}"))
}

/// Give the clone a credential without putting one in the remote or on the
/// command line. A run-scoped token, when the caller sends one, authenticates
/// the clone through a credential helper that reads the token from the
/// environment, so the token never reaches the command line or the remote
/// string. Without a token, an SSH remote uses the server-managed key and a
/// GitHub HTTPS remote borrows the gh CLI's stored credential. A public HTTPS
/// remote needs neither.
fn apply_clone_credentials(
    command: &mut Command,
    remote: &str,
    token: Option<&str>,
) -> Result<(), String> {
    if let Some(token) = token.filter(|value| !value.is_empty()) {
        let Some(origin) = https_origin(remote) else {
            return Err(
                "a clone token needs an https remote with a host. An ssh remote uses the server key."
                    .to_string(),
            );
        };
        command
            .env("GIT_CONFIG_COUNT", "1")
            .env("GIT_CONFIG_KEY_0", format!("credential.{origin}.helper"))
            .env(
                "GIT_CONFIG_VALUE_0",
                "!f() { echo username=x; echo \"password=$WHELK_CLONE_TOKEN\"; }; f",
            )
            .env("WHELK_CLONE_TOKEN", token);
        return Ok(());
    }
    if remote_is_ssh(remote) {
        command.env(
            "GIT_SSH_COMMAND",
            crate::ssh_key::git_ssh_command().map_err(|why| why.to_string())?,
        );
    } else if remote_is_github_https(remote) {
        command
            .env("GIT_CONFIG_COUNT", "1")
            .env("GIT_CONFIG_KEY_0", "credential.https://github.com.helper")
            .env("GIT_CONFIG_VALUE_0", "!gh auth git-credential");
    }
    Ok(())
}

fn clone_and_branch(source: &GitSource, dir: &Path, token: Option<&str>) -> Result<(), String> {
    let mut clone = git(None);
    clone
        .args(["clone", "--quiet", "--no-checkout", "--"])
        .arg(&source.remote)
        .arg(dir);
    apply_clone_credentials(&mut clone, &source.remote, token)?;
    run(
        &mut clone,
        &format!("clone {}", redact(&source.remote)),
        &source.remote,
    )?;
    let start = resolve_start(dir, source)?;
    run(
        git(Some(dir))
            .args(["checkout", "--quiet", "-b", &source.branch, &start])
            .arg("--"),
        &format!("check out {} from {start}", source.branch),
        &source.remote,
    )
}

/// The ref a session branches from: `origin/<base>` when the clone has it,
/// else the bare `<base>`, else a refusal that names the missing ref.
fn resolve_start(dir: &Path, source: &GitSource) -> Result<String, String> {
    [format!("origin/{}", source.base), source.base.clone()]
        .into_iter()
        .find(|candidate| {
            git(Some(dir))
                .args(["rev-parse", "--verify", "--quiet"])
                .arg(format!("{candidate}^{{commit}}"))
                .output()
                .is_ok_and(|out| out.status.success())
        })
        .ok_or_else(|| {
            format!(
                "{} has no branch or commit \"{}\". Name a ref that exists on the remote.",
                redact(&source.remote),
                source.base
            )
        })
}

fn git(dir: Option<&Path>) -> Command {
    let mut command = whelk_connectors::child_env::command("git");
    command
        .args([
            "-c",
            "protocol.allow=never",
            "-c",
            "protocol.https.allow=always",
            "-c",
            "protocol.ssh.allow=always",
            "-c",
            "protocol.file.allow=always",
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "filter.lfs.smudge=",
            "-c",
            "filter.lfs.process=",
            "-c",
            "filter.lfs.required=false",
            "-c",
            "http.lowSpeedLimit=1000",
            "-c",
            "http.lowSpeedTime=60",
        ])
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_LFS_SKIP_SMUDGE", "1")
        .env(
            "GIT_SSH_COMMAND",
            "ssh -o BatchMode=yes -o ConnectTimeout=20",
        );
    if let Some(dir) = dir {
        command.arg("-C").arg(dir);
    }
    command
}

fn run(command: &mut Command, what: &str, remote: &str) -> Result<(), String> {
    let mut child = command
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| {
            format!("this server could not run git to {what} ({e}). Install git on it.")
        })?;
    let mut pipe = child.stderr.take();
    let reader = std::thread::spawn(move || {
        let mut said = String::new();
        if let Some(pipe) = pipe.as_mut() {
            let _ = std::io::Read::read_to_string(pipe, &mut said);
        }
        said
    });
    let deadline = Instant::now() + CLONE_DEADLINE;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(100)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };
    let said = reader.join().unwrap_or_default();
    let said = said.trim().replace(remote, &redact(remote));
    match status {
        Some(status) if status.success() => Ok(()),
        Some(_) => Err(format!("git could not {what}: {said}")),
        None => Err(format!(
            "git could not {what} within {} minutes, so it was stopped. Check the remote, or clone a smaller repository.",
            CLONE_DEADLINE.as_secs() / 60
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_remote_is_read_as_ssh_or_github_https_for_the_credential() {
        assert!(remote_is_ssh("git@github.com:owner/repo.git"));
        assert!(remote_is_ssh("ssh://git@example.com/owner/repo.git"));
        assert!(!remote_is_ssh("https://github.com/owner/repo.git"));
        assert!(remote_is_github_https("https://github.com/owner/repo.git"));
        assert!(!remote_is_github_https("https://gitlab.com/owner/repo.git"));
        assert!(!remote_is_github_https("git@github.com:owner/repo.git"));
    }

    #[test]
    fn the_origin_is_the_scheme_and_host_of_an_https_remote() {
        assert_eq!(
            https_origin("https://github.com/owner/repo.git").as_deref(),
            Some("https://github.com")
        );
        assert_eq!(
            https_origin("https://forge.example.net/srv/repo.git").as_deref(),
            Some("https://forge.example.net")
        );
        assert_eq!(https_origin("git@github.com:owner/repo.git"), None);
    }

    #[test]
    fn a_clone_token_authenticates_through_a_helper_and_never_the_command_line() {
        use std::ffi::OsStr;
        let mut command = git(None);
        command
            .args(["clone", "--"])
            .arg("https://forge.example.net/srv/repo.git");
        apply_clone_credentials(
            &mut command,
            "https://forge.example.net/srv/repo.git",
            Some("tok_secret"),
        )
        .unwrap();
        let envs: Vec<(std::ffi::OsString, Option<std::ffi::OsString>)> = command
            .get_envs()
            .map(|(k, v)| (k.to_os_string(), v.map(|v| v.to_os_string())))
            .collect();
        assert!(
            envs.iter()
                .any(|(k, v)| k == OsStr::new("WHELK_CLONE_TOKEN")
                    && v.as_deref() == Some(OsStr::new("tok_secret"))),
            "the token is passed through the environment"
        );
        assert!(
            command
                .get_args()
                .all(|arg| arg != OsStr::new("tok_secret")),
            "the token is never a command-line argument"
        );
        let helper = envs
            .iter()
            .find(|(k, _)| k == OsStr::new("GIT_CONFIG_VALUE_0"))
            .and_then(|(_, v)| v.clone())
            .unwrap();
        assert!(
            !helper.to_string_lossy().contains("tok_secret"),
            "the helper reads the env var, so the token is not in the config value"
        );
        let mut ssh = git(None);
        assert!(
            apply_clone_credentials(&mut ssh, "git@host:srv/repo.git", Some("tok")).is_err(),
            "an ssh remote cannot carry a run token"
        );
    }

    fn git_in(dir: &Path, args: &[&str]) {
        let status = Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@t"])
            .args(args)
            .current_dir(dir)
            .status()
            .unwrap();
        assert!(status.success(), "git {args:?}");
    }

    fn origin_with_main(name: &str) -> (PathBuf, String) {
        let root =
            std::env::temp_dir().join(format!("whelk-git-workspace-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let seed = root.join("seed");
        std::fs::create_dir_all(&seed).unwrap();
        git_in(&seed, &["init", "-q", "-b", "main"]);
        std::fs::write(seed.join("a.txt"), "a\n").unwrap();
        git_in(&seed, &["add", "a.txt"]);
        git_in(&seed, &["commit", "-q", "-m", "a"]);
        git_in(&root, &["clone", "-q", "--bare", "seed", "origin.git"]);
        let remote = format!("file://{}", root.join("origin.git").display());
        (root, remote)
    }

    fn current_branch(dir: &Path) -> String {
        let out = Command::new("git")
            .args(["-C"])
            .arg(dir)
            .args(["rev-parse", "--abbrev-ref", "HEAD"])
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    #[test]
    fn a_session_tree_is_cloned_at_the_base_on_a_new_branch() {
        let (root, remote) = origin_with_main("clone");
        let source = parse(&serde_json::json!({
            "remote": remote, "base": "main", "branch": "feature/x"
        }))
        .unwrap();

        let dir = prepare(&source, &root.join("work"), None, &AtomicBool::new(false)).unwrap();

        assert_eq!(current_branch(&dir), "feature/x");
        assert_eq!(std::fs::read_to_string(dir.join("a.txt")).unwrap(), "a\n");
        assert!(dir.starts_with(root.join("work")));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_missing_base_is_refused_and_leaves_no_folder() {
        let (root, remote) = origin_with_main("missing");
        let source = parse(&serde_json::json!({
            "remote": remote, "base": "nope", "branch": "feature/x"
        }))
        .unwrap();

        let refused =
            prepare(&source, &root.join("work"), None, &AtomicBool::new(false)).unwrap_err();

        assert!(
            refused.contains("no branch or commit \"nope\""),
            "{refused}"
        );
        assert_eq!(std::fs::read_dir(root.join("work")).unwrap().count(), 0);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_cancelled_clone_leaves_no_folder() {
        let (root, remote) = origin_with_main("cancelled");
        let source = parse(&serde_json::json!({
            "remote": remote, "base": "main", "branch": "feature/x"
        }))
        .unwrap();

        let refused =
            prepare(&source, &root.join("work"), None, &AtomicBool::new(true)).unwrap_err();

        assert!(refused.contains("went away"), "{refused}");
        assert_eq!(std::fs::read_dir(root.join("work")).unwrap().count(), 0);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_sweep_removes_only_clones_no_live_session_owns() {
        let (root, remote) = origin_with_main("sweep");
        let source = parse(&serde_json::json!({
            "remote": remote, "base": "main", "branch": "feature/x"
        }))
        .unwrap();
        let work = root.join("work");
        let kept = prepare(&source, &work, None, &AtomicBool::new(false)).unwrap();
        let orphan = prepare(&source, &work, None, &AtomicBool::new(false)).unwrap();
        let unmarked = work.join("someone-elses-folder");
        std::fs::create_dir_all(&unmarked).unwrap();
        mark(&kept, "ses_live");
        mark(&orphan, "ses_gone");

        let removed = sweep(&work, &["ses_live".to_string()].into_iter().collect());

        assert_eq!(removed, 1);
        assert!(kept.exists() && unmarked.exists() && !orphan.exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_credential_in_a_remote_never_reaches_a_message() {
        assert_eq!(
            redact("https://bot:s3cret@forge.example.net/srv/repo.git"),
            "https://***@forge.example.net/srv/repo.git"
        );
        assert_eq!(redact("git@host:srv/repo.git"), "git@host:srv/repo.git");
        let refused = parse(&serde_json::json!({
            "remote": "https://bot:s3cret@forge.example.net/x y", "base": "main", "branch": "b"
        }))
        .unwrap_err();
        assert!(!refused.contains("s3cret"), "{refused}");
        let failed = prepare(
            &parse(&serde_json::json!({
                "remote": "https://bot:s3cret@127.0.0.1:9/repo.git", "base": "main", "branch": "b"
            }))
            .unwrap(),
            &std::env::temp_dir().join(format!("whelk-redact-{}", std::process::id())),
            None,
            &AtomicBool::new(false),
        )
        .unwrap_err();
        assert!(!failed.contains("s3cret"), "{failed}");
    }

    #[test]
    fn a_remote_or_ref_that_could_be_an_option_or_a_transport_is_refused() {
        for remote in [
            "-uhelper",
            "ext::sh -c touch% /tmp/x",
            "/local/path",
            "https://host/repo with space",
            "",
        ] {
            assert!(
                parse(&serde_json::json!({ "remote": remote, "base": "main", "branch": "b" }))
                    .is_err(),
                "{remote:?}"
            );
        }
        for name in ["--upload-pack=x", "a..b", "+main", "a b", "x:y"] {
            assert!(
                parse(
                    &serde_json::json!({ "remote": "https://h/r.git", "base": name, "branch": "b" })
                )
                .is_err(),
                "base {name:?}"
            );
            assert!(
                parse(&serde_json::json!({ "remote": "https://h/r.git", "base": "main", "branch": name }))
                    .is_err(),
                "branch {name:?}"
            );
        }
        assert!(parse(&serde_json::json!({
            "remote": "git@forge.example.net:srv/repo.git", "base": "main", "branch": "feature/x", "depth": 1
        }))
        .is_err());
        assert!(parse(&serde_json::json!({
            "remote": "git@forge.example.net:srv/repo.git", "base": "main", "branch": "feature/x"
        }))
        .is_ok());
    }

    #[test]
    fn a_base_key_is_stable_and_names_the_remote_and_the_base_ref() {
        let key = |remote: &str, base: &str| {
            base_key(&GitSource {
                remote: remote.into(),
                base: base.into(),
                branch: "x".into(),
            })
        };
        assert_eq!(
            key("https://h/r.git", "main"),
            key("https://h/r.git", "main"),
            "the same remote and base give the same base"
        );
        assert_ne!(
            key("https://h/r.git", "main"),
            key("https://h/r.git", "dev")
        );
        assert_ne!(
            key("https://h/a.git", "main"),
            key("https://h/b.git", "main")
        );
    }

    fn git_push_main(seed: &Path, bare: &Path) {
        let status = Command::new("git")
            .arg("-C")
            .arg(seed)
            .args(["push", "--quiet"])
            .arg(bare)
            .arg("HEAD:main")
            .status()
            .unwrap();
        assert!(status.success(), "push to the bare origin");
    }

    fn origin_with_setup(name: &str, counter: &Path) -> (PathBuf, String, PathBuf, PathBuf) {
        let root = std::env::temp_dir().join(format!("whelk-base-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let seed = root.join("seed");
        std::fs::create_dir_all(seed.join(".whelk")).unwrap();
        git_in(&seed, &["init", "-q", "-b", "main"]);
        std::fs::write(seed.join("Cargo.lock"), "v1\n").unwrap();
        std::fs::write(
            seed.join(".whelk/setup"),
            format!(
                "#!/bin/sh\necho ran >> \"{}\"\necho installed > dep-marker\n",
                counter.display()
            ),
        )
        .unwrap();
        git_in(&seed, &["add", "."]);
        git_in(&seed, &["commit", "-q", "-m", "seed"]);
        git_in(&root, &["clone", "-q", "--bare", "seed", "origin.git"]);
        let bare = root.join("origin.git");
        let remote = format!("file://{}", bare.display());
        (root, remote, seed, bare)
    }

    fn lines_in(path: &Path) -> usize {
        std::fs::read_to_string(path)
            .map(|text| text.lines().count())
            .unwrap_or(0)
    }

    #[test]
    fn a_prepared_base_installs_once_and_each_session_snapshots_it() {
        let root_marker =
            std::env::temp_dir().join(format!("whelk-base-count-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root_marker);
        std::fs::create_dir_all(&root_marker).unwrap();
        let counter = root_marker.join("setup-count");
        let (root, remote, seed, bare) = origin_with_setup("snapshot", &counter);
        let bases = root.join("bases");
        let work = root.join("work");
        let source = |branch: &str| {
            parse(&serde_json::json!({ "remote": remote, "base": "main", "branch": branch }))
                .unwrap()
        };

        let first = prepare_from_base(
            &source("feature/x"),
            &work,
            &bases,
            None,
            None,
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(current_branch(&first), "feature/x");
        assert_eq!(
            std::fs::read_to_string(first.join("dep-marker")).unwrap(),
            "installed\n",
            "the installed, untracked dependency marker rode along in the snapshot"
        );
        assert_eq!(lines_in(&counter), 1, "the base installed once");

        let second = prepare_from_base(
            &source("feature/y"),
            &work,
            &bases,
            None,
            None,
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(current_branch(&second), "feature/y");
        assert!(second.join("dep-marker").exists());
        assert_eq!(
            lines_in(&counter),
            1,
            "no reinstall without a lockfile change"
        );

        std::fs::write(seed.join("Cargo.lock"), "v2\n").unwrap();
        git_in(&seed, &["commit", "-q", "-am", "bump the lockfile"]);
        git_push_main(&seed, &bare);

        let third = prepare_from_base(
            &source("feature/z"),
            &work,
            &bases,
            None,
            None,
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(
            std::fs::read_to_string(third.join("Cargo.lock")).unwrap(),
            "v2\n",
            "the session carries the latest code"
        );
        assert_eq!(
            lines_in(&counter),
            2,
            "the base reinstalled on the lockfile change"
        );

        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_dir_all(&root_marker);
    }

    #[test]
    fn a_transient_remote_outage_keeps_the_warm_base() {
        let root_marker =
            std::env::temp_dir().join(format!("whelk-base-outage-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root_marker);
        std::fs::create_dir_all(&root_marker).unwrap();
        let counter = root_marker.join("setup-count");
        let (root, remote, _seed, bare) = origin_with_setup("outage", &counter);
        let bases = root.join("bases");
        let work = root.join("work");
        let source = |branch: &str| {
            parse(&serde_json::json!({ "remote": remote, "base": "main", "branch": branch }))
                .unwrap()
        };

        let first = prepare_from_base(
            &source("feature/x"),
            &work,
            &bases,
            None,
            None,
            &AtomicBool::new(false),
        )
        .unwrap();
        assert!(first.join("dep-marker").exists());
        assert_eq!(lines_in(&counter), 1);

        std::fs::remove_dir_all(&bare).unwrap();

        let second = prepare_from_base(
            &source("feature/y"),
            &work,
            &bases,
            None,
            None,
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(current_branch(&second), "feature/y");
        assert!(
            second.join("dep-marker").exists(),
            "the warm base still started the session when the remote was unreachable"
        );
        assert_eq!(
            lines_in(&counter),
            1,
            "the outage did not force a reinstall"
        );

        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_dir_all(&root_marker);
    }

    #[test]
    fn a_base_with_no_setup_is_a_warm_clone_a_session_copies() {
        let (root, remote) = origin_with_main("warm");
        let bases = root.join("bases");
        let work = root.join("work");
        let source =
            parse(&serde_json::json!({ "remote": remote, "base": "main", "branch": "feature/x" }))
                .unwrap();

        let dir =
            prepare_from_base(&source, &work, &bases, None, None, &AtomicBool::new(false)).unwrap();

        assert_eq!(current_branch(&dir), "feature/x");
        assert_eq!(std::fs::read_to_string(dir.join("a.txt")).unwrap(), "a\n");
        assert!(!dir.join("dep-marker").exists(), "no setup, no install");
        let _ = std::fs::remove_dir_all(&root);
    }
}
