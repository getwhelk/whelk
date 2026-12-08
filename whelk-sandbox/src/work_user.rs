use std::collections::HashMap;
use std::ffi::OsString;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};

use crate::CommandSpec;

pub const NAME: &str = "_whelkwork";
const SUDO: &str = "/usr/bin/sudo";
const CHMOD: &str = "/bin/chmod";
const SANDBOX_EXEC: &str = "/usr/bin/sandbox-exec";
const SCRATCH_BASE: &str = "/private/tmp";
const BATCH: usize = 256;

const READ_WRITE: &str = "list,add_file,search,delete,add_subdirectory,delete_child,readattr,writeattr,readextattr,writeextattr,readsecurity,read,write,append,execute";
const READ_EXEC: &str = "list,search,readattr,readextattr,readsecurity,read,execute";
const INHERIT: &str = "file_inherit,directory_inherit";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkUser {
    pub home: PathBuf,
    pub private_dir: PathBuf,
}

pub fn active() -> Option<&'static WorkUser> {
    static USER: OnceLock<Option<WorkUser>> = OnceLock::new();
    USER.get_or_init(detect).as_ref()
}

fn detect() -> Option<WorkUser> {
    let record = Command::new("/usr/bin/dscl")
        .args([".", "-read", &format!("/Users/{NAME}"), "NFSHomeDirectory"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !record.status.success() {
        return None;
    }
    let home = parse_home(&String::from_utf8_lossy(&record.stdout))?;
    let temp = as_work_user(&["/usr/bin/getconf", "DARWIN_USER_TEMP_DIR"])
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !temp.status.success() {
        return None;
    }
    let private_dir = private_dir_of(&String::from_utf8_lossy(&temp.stdout))?;
    Some(WorkUser { home, private_dir })
}

pub(crate) fn parse_home(record: &str) -> Option<PathBuf> {
    let raw = record
        .lines()
        .find_map(|line| line.strip_prefix("NFSHomeDirectory:"))?
        .trim();
    let home = real_path(Path::new(raw));
    let operator_home = std::env::var_os("HOME").map(PathBuf::from);
    let safe = home.is_absolute()
        && home.components().count() >= 3
        && operator_home.is_none_or(|own| !own.starts_with(&home));
    safe.then_some(home)
}

pub(crate) fn private_dir_of(temp: &str) -> Option<PathBuf> {
    let temp = real_path(Path::new(temp.trim().trim_end_matches('/')));
    let dir = temp.parent()?.to_path_buf();
    let safe = dir.starts_with("/private/var/folders") && dir.components().count() >= 6;
    safe.then_some(dir)
}

fn real_path(path: &Path) -> PathBuf {
    if let Ok(real) = path.canonicalize() {
        return real;
    }
    match path.strip_prefix("/var") {
        Ok(rest) => Path::new("/private/var").join(rest),
        Err(_) => path.to_path_buf(),
    }
}

fn as_work_user(argv: &[&str]) -> Command {
    let mut cmd = Command::new(SUDO);
    cmd.args(["-n", "-u", NAME, "--"])
        .args(argv)
        .stdin(Stdio::null());
    cmd
}

pub(crate) fn wrap(profile: &str, spec: &CommandSpec, env: &[(String, OsString)]) -> Command {
    let mut cmd = Command::new(SUDO);
    cmd.args(["-n", "-u", NAME, "--", "/usr/bin/env", "-i"]);
    for (name, value) in env {
        let mut pair = OsString::from(name);
        pair.push("=");
        pair.push(value);
        cmd.arg(pair);
    }
    cmd.arg(SANDBOX_EXEC)
        .arg("-p")
        .arg(profile)
        .arg(&spec.program)
        .args(&spec.args)
        .env_clear();
    cmd
}

pub(crate) fn git_safe_directory(workspace: &Path) -> [(String, OsString); 3] {
    [
        ("GIT_CONFIG_COUNT".to_string(), OsString::from("1")),
        (
            "GIT_CONFIG_KEY_0".to_string(),
            OsString::from("safe.directory"),
        ),
        (
            "GIT_CONFIG_VALUE_0".to_string(),
            workspace.as_os_str().to_os_string(),
        ),
    ]
}

pub(crate) fn kill_group(pgid: i32) {
    if active().is_none() || !crate::exec::group_alive(pgid) {
        return;
    }
    let _ = as_work_user(&["/bin/kill", "-9", "--", &format!("-{pgid}")])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Kind {
    ReadWrite,
    ReadExec,
    Search,
    Home,
}

impl Kind {
    fn tag(self) -> &'static str {
        match self {
            Kind::ReadWrite => "rw",
            Kind::ReadExec => "rx",
            Kind::Search => "search",
            Kind::Home => "home",
        }
    }

    fn from_tag(tag: &str) -> Option<Kind> {
        [Kind::ReadWrite, Kind::ReadExec, Kind::Search, Kind::Home]
            .into_iter()
            .find(|kind| kind.tag() == tag)
    }

    pub(crate) fn entries(self, operator: &str) -> Vec<String> {
        match self {
            Kind::ReadWrite => vec![
                format!("user:{NAME} allow {READ_WRITE},{INHERIT}"),
                format!("user:{operator} allow {READ_WRITE},{INHERIT}"),
            ],
            Kind::ReadExec => vec![format!("user:{NAME} allow {READ_EXEC}")],
            Kind::Search => vec![format!("user:{NAME} allow search")],
            Kind::Home => Vec::new(),
        }
    }
}

pub(crate) fn revoke_entry() -> String {
    format!("user:{NAME} allow {READ_WRITE}")
}

const CREDENTIAL_FILES: &[&str] = &[
    "credentials",
    "credentials.toml",
    "gradle.properties",
    ".npmrc",
    ".netrc",
    ".pypirc",
];

pub(crate) fn is_credential(name: &std::ffi::OsStr) -> bool {
    CREDENTIAL_FILES.iter().any(|known| name == *known)
}

pub(crate) fn session_home(user: &WorkUser, workspace: &Path) -> PathBuf {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    workspace.hash(&mut hasher);
    user.home
        .join("sessions")
        .join(format!("{:016x}", hasher.finish()))
}

pub(crate) fn session_env(user: &WorkUser, workspace: &Path) -> Vec<(String, OsString)> {
    let home = session_home(user, workspace);
    vec![
        ("HOME".to_string(), home.clone().into()),
        ("CFFIXED_USER_HOME".to_string(), home.clone().into()),
        ("XDG_CACHE_HOME".to_string(), home.join(".cache").into()),
        ("npm_config_cache".to_string(), home.join(".npm").into()),
        (
            "CLANG_MODULE_CACHE_PATH".to_string(),
            home.join("ModuleCache").into(),
        ),
    ]
}

pub(crate) fn writable_folders(user: &WorkUser, workspace: &Path) -> Vec<PathBuf> {
    vec![
        session_home(user, workspace),
        user.private_dir.join("T"),
        user.private_dir.join("C"),
    ]
}

fn operator() -> Option<&'static str> {
    static NAME_OF: OnceLock<Option<String>> = OnceLock::new();
    NAME_OF
        .get_or_init(|| {
            let out = Command::new("/usr/bin/id").arg("-un").output().ok()?;
            let name = String::from_utf8(out.stdout).ok()?.trim().to_string();
            (out.status.success() && !name.is_empty() && !name.contains(char::is_whitespace))
                .then_some(name)
        })
        .as_deref()
}

pub fn ledger_path() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").filter(|home| !home.is_empty())?;
    Some(PathBuf::from(home).join("Library/Application Support/Whelk/work-user-grants"))
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct Grant {
    pub(crate) kind: Kind,
    pub(crate) workspace: PathBuf,
    pub(crate) path: PathBuf,
}

type Ledger = HashMap<Grant, u64>;

pub(crate) fn parse_ledger(text: &str) -> Ledger {
    text.lines()
        .filter_map(|line| {
            let mut fields = line.splitn(4, '\t');
            let kind = Kind::from_tag(fields.next()?)?;
            let inode = fields.next()?.parse().ok()?;
            let workspace = PathBuf::from(fields.next()?);
            let path = PathBuf::from(fields.next()?);
            (workspace.is_absolute() && path.is_absolute()).then_some((
                Grant {
                    kind,
                    workspace,
                    path,
                },
                inode,
            ))
        })
        .collect()
}

pub(crate) fn format_ledger(ledger: &Ledger) -> String {
    let mut lines: Vec<String> = ledger
        .iter()
        .map(|(grant, inode)| {
            format!(
                "{}\t{inode}\t{}\t{}",
                grant.kind.tag(),
                grant.workspace.display(),
                grant.path.display()
            )
        })
        .collect();
    lines.sort();
    lines.iter().map(|line| format!("{line}\n")).collect()
}

fn ledger() -> &'static Mutex<Ledger> {
    static LEDGER: OnceLock<Mutex<Ledger>> = OnceLock::new();
    LEDGER.get_or_init(|| {
        let text = ledger_path()
            .and_then(|path| std::fs::read_to_string(path).ok())
            .unwrap_or_default();
        Mutex::new(parse_ledger(&text))
    })
}

fn save(ledger: &Ledger) {
    let Some(path) = ledger_path() else { return };
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let staged = path.with_extension(format!("tmp.{}", std::process::id()));
    if std::fs::write(&staged, format_ledger(ledger)).is_ok() {
        let _ = std::fs::rename(&staged, &path);
    }
}

fn inode(path: &Path) -> Option<u64> {
    std::fs::symlink_metadata(path)
        .ok()
        .filter(|meta| meta.is_dir())
        .map(|meta| meta.ino())
}

pub(crate) fn wanted(spec: &CommandSpec, workspace: &Path, user: &WorkUser) -> Vec<Grant> {
    let grant = |kind, path: &Path| Grant {
        kind,
        workspace: workspace.to_path_buf(),
        path: path.to_path_buf(),
    };
    let mut wanted = vec![grant(Kind::ReadWrite, workspace)];
    wanted.extend(
        spec.cache_dirs
            .iter()
            .map(|dir| grant(Kind::ReadWrite, dir)),
    );
    wanted.extend(
        spec.read_exec_roots
            .iter()
            .filter(|root| !open_to_others(root))
            .map(|root| grant(Kind::ReadExec, root)),
    );
    let own = unsafe { libc::getuid() };
    let mut ancestors: Vec<PathBuf> = Vec::new();
    for item in &wanted {
        for dir in closed_ancestors(&item.path, own) {
            if !ancestors.contains(&dir) {
                ancestors.push(dir);
            }
        }
    }
    wanted.extend(ancestors.iter().map(|dir| grant(Kind::Search, dir)));
    wanted.push(grant(Kind::Home, &session_home(user, workspace)));
    wanted
}

pub(crate) fn grant(spec: &CommandSpec, workspace: &Path, user: &WorkUser) -> Result<(), String> {
    let operator = operator().ok_or_else(|| {
        "the server could not read its own user name, so it cannot share the workspace with the work user".to_string()
    })?;
    let mut ledger = ledger().lock().unwrap_or_else(|e| e.into_inner());
    let mut changed = false;
    for item in wanted(spec, workspace, user) {
        let now = if item.kind == Kind::Home {
            0
        } else {
            let Some(now) = inode(&item.path) else {
                continue;
            };
            now
        };
        if ledger.get(&item) == Some(&now) {
            continue;
        }
        apply(item.kind, &item.path, operator)?;
        ledger.insert(item, now);
        changed = true;
    }
    if changed {
        save(&ledger);
    }
    Ok(())
}

pub(crate) fn undo_list(ledger: &mut Ledger, workspace: &Path) -> Vec<Grant> {
    let mine: Vec<Grant> = ledger
        .keys()
        .filter(|grant| grant.workspace == workspace)
        .cloned()
        .collect();
    for grant in &mine {
        ledger.remove(grant);
    }
    mine.into_iter()
        .filter(|grant| {
            !ledger
                .keys()
                .any(|other| other.kind == grant.kind && other.path == grant.path)
        })
        .collect()
}

pub fn revoke(workspace: &Path) {
    let Some(user) = active() else { return };
    let workspace = workspace
        .canonicalize()
        .unwrap_or_else(|_| workspace.to_path_buf());
    let mut ledger = ledger().lock().unwrap_or_else(|e| e.into_inner());
    revoke_locked(&mut ledger, &workspace, user);
}

fn revoke_locked(ledger: &mut Ledger, workspace: &Path, user: &WorkUser) {
    let undo = undo_list(ledger, workspace);
    if undo.is_empty() {
        return;
    }
    for grant in &undo {
        undo_grant(grant);
    }
    if !ledger.keys().any(|grant| grant.kind == Kind::ReadWrite) {
        wipe_private_folders(user);
    }
    save(ledger);
}

pub fn sweep(keep: &std::collections::HashSet<PathBuf>) -> usize {
    let Some(user) = active() else { return 0 };
    let keep: std::collections::HashSet<PathBuf> = keep
        .iter()
        .map(|dir| dir.canonicalize().unwrap_or_else(|_| dir.clone()))
        .collect();
    let mut ledger = ledger().lock().unwrap_or_else(|e| e.into_inner());
    let mut stale: Vec<PathBuf> = ledger
        .keys()
        .map(|grant| grant.workspace.clone())
        .filter(|workspace| !keep.contains(workspace))
        .collect();
    stale.sort();
    stale.dedup();
    for workspace in &stale {
        revoke_locked(&mut ledger, workspace, user);
    }
    stale.len()
}

fn undo_grant(grant: &Grant) {
    let entry = [revoke_entry()];
    match grant.kind {
        Kind::ReadWrite | Kind::ReadExec => {
            if grant.path.is_dir() {
                chmod_tree(&grant.path, "-a", &entry, false);
            }
        }
        Kind::Search => {
            let _ = chmod_paths("-a", &entry[0], std::slice::from_ref(&grant.path));
        }
        Kind::Home => {
            let path = grant.path.to_string_lossy().into_owned();
            let _ = as_work_user(&["/bin/rm", "-rf", "--", &path])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
    }
}

fn wipe_private_folders(user: &WorkUser) {
    let temp = user.private_dir.join("T").to_string_lossy().into_owned();
    let cache = user.private_dir.join("C").to_string_lossy().into_owned();
    let _ = as_work_user(&[
        "/usr/bin/find",
        &temp,
        &cache,
        "-mindepth",
        "1",
        "-maxdepth",
        "1",
        "-exec",
        "/bin/rm",
        "-rf",
        "--",
        "{}",
        "+",
    ])
    .stdout(Stdio::null())
    .stderr(Stdio::null())
    .status();
}
pub(crate) fn make_scratch() -> std::io::Result<PathBuf> {
    let dir = crate::make_scratch_dir_in(Path::new(SCRATCH_BASE))?;
    let operator = operator().ok_or_else(|| {
        std::io::Error::other("the server could not read its own user name for the scratch folder")
    })?;
    if !chmod_each(
        "+a",
        &Kind::ReadWrite.entries(operator),
        std::slice::from_ref(&dir),
    ) {
        let _ = std::fs::remove_dir_all(&dir);
        return Err(std::io::Error::other(format!(
            "the server could not share the scratch folder {} with the work user {NAME}",
            dir.display()
        )));
    }
    Ok(dir)
}

pub(crate) fn make_shim_dir() -> std::io::Result<PathBuf> {
    let dir = crate::make_scratch_dir_in(Path::new(SCRATCH_BASE))?;
    open_for_reading(std::slice::from_ref(&dir))?;
    Ok(dir)
}

pub(crate) fn open_for_reading(paths: &[PathBuf]) -> std::io::Result<()> {
    let entry = format!("user:{NAME} allow {READ_EXEC}");
    chmod_paths("+a", &entry, paths)
}

fn open_to_others(path: &Path) -> bool {
    std::fs::metadata(path).is_ok_and(|meta| meta.mode() & 0o005 == 0o005)
        && closed_ancestors(path, unsafe { libc::getuid() }).is_empty()
}

pub(crate) fn closed_ancestors(path: &Path, own: u32) -> Vec<PathBuf> {
    path.ancestors()
        .skip(1)
        .filter(|dir| {
            std::fs::metadata(dir)
                .is_ok_and(|meta| meta.is_dir() && meta.uid() == own && meta.mode() & 0o001 == 0)
        })
        .map(Path::to_path_buf)
        .collect()
}

fn make_session_home(path: &Path) -> bool {
    let sessions = path.parent().map(|dir| dir.to_string_lossy().into_owned());
    let path = path.to_string_lossy().into_owned();
    let Some(sessions) = sessions else {
        return false;
    };
    as_work_user(&["/bin/mkdir", "-p", "-m", "700", "--", &sessions, &path])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

fn apply(kind: Kind, path: &Path, operator: &str) -> Result<(), String> {
    let entries = kind.entries(operator);
    let shared = match kind {
        Kind::ReadWrite => chmod_tree(path, "+a", &entries, false),
        Kind::ReadExec => chmod_tree(path, "+a", &entries, true),
        Kind::Search => chmod_each("+a", &entries, &[path.to_path_buf()]),
        Kind::Home => make_session_home(path),
    };
    if shared {
        Ok(())
    } else {
        Err(format!(
            "the server could not share {} with the work user {NAME}. Check that this server's user owns that folder",
            path.display()
        ))
    }
}

fn chmod_each(op: &str, entries: &[String], paths: &[PathBuf]) -> bool {
    entries
        .iter()
        .all(|entry| chmod_paths(op, entry, paths).is_ok())
}

fn chmod_tree(root: &Path, op: &str, entries: &[String], skip_credentials: bool) -> bool {
    let root_ok = chmod_each(op, entries, &[root.to_path_buf()]);
    let mut batch = Vec::with_capacity(BATCH);
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(children) = std::fs::read_dir(&dir) else {
            continue;
        };
        for child in children.flatten() {
            let Ok(kind) = child.file_type() else {
                continue;
            };
            if kind.is_dir() {
                stack.push(child.path());
            } else if !kind.is_file() || (skip_credentials && is_credential(&child.file_name())) {
                continue;
            }
            batch.push(child.path());
            if batch.len() >= BATCH {
                chmod_each(op, entries, &batch);
                batch.clear();
            }
        }
    }
    if !batch.is_empty() {
        chmod_each(op, entries, &batch);
    }
    root_ok
}

fn chmod_paths(op: &str, ace: &str, paths: &[PathBuf]) -> std::io::Result<()> {
    let status = Command::new(CHMOD)
        .arg("-h")
        .arg(op)
        .arg(ace)
        .args(paths)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?;
    if status.success() {
        Ok(())
    } else {
        Err(std::io::Error::other(format!("chmod {op} exited {status}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_root(tag: &str) -> PathBuf {
        let root =
            std::env::temp_dir().join(format!("whelk-work-user-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        root.canonicalize().unwrap()
    }

    fn acl_of(path: &Path) -> String {
        let out = Command::new("/bin/ls")
            .arg("-lde")
            .arg(path)
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout).into_owned()
    }

    #[test]
    fn the_installer_names_the_same_user_ledger_and_entry_as_the_sandbox() {
        let script = include_str!("../../whelk-server/packaging/install-launchagent.sh");
        assert!(script.contains(&format!("WORK_USER=\"{NAME}\"")));
        assert!(script
            .contains("WORK_GRANTS=\"$HOME/Library/Application Support/Whelk/work-user-grants\""));
        assert!(script.contains(&format!(
            "WORK_ENTRY=\"user:$WORK_USER allow {READ_WRITE}\""
        )));
        for kind in [Kind::ReadWrite, Kind::ReadExec, Kind::Search] {
            assert!(script.contains(kind.tag()), "{}", kind.tag());
        }
        let home = std::env::var("HOME").unwrap();
        assert_eq!(
            ledger_path(),
            Some(PathBuf::from(home).join("Library/Application Support/Whelk/work-user-grants"))
        );
    }

    #[test]
    fn the_installer_rule_keeps_work_commands_out_of_the_system_log_and_passes_visudo() {
        let script = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../whelk-server/packaging/install-launchagent.sh"
        );
        let out = Command::new("/bin/sh")
            .arg(script)
            .arg("--self-test")
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(
            out.status.success(),
            "{stdout}{}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(
            stdout.contains(&format!("ALL = ({NAME}) NOPASSWD: ALL")),
            "{stdout}"
        );
        assert!(
            stdout.contains(&format!("Defaults>{NAME} !syslog, !logfile")),
            "{stdout}"
        );
        let text = include_str!("../../whelk-server/packaging/install-launchagent.sh");
        assert!(text.contains("read -r kind inode owner path"));
        assert!(text.contains("-user \"$user\" -exec chown -h \"$operator:$op_group\""));
        let line = format_ledger(&HashMap::from([(
            Grant {
                kind: Kind::ReadWrite,
                workspace: PathBuf::from("/w"),
                path: PathBuf::from("/w"),
            },
            1,
        )]));
        assert_eq!(line, "rw\t1\t/w\t/w\n");
    }

    #[test]
    fn the_home_comes_from_the_directory_record_and_is_never_a_root() {
        assert_eq!(
            parse_home("NFSHomeDirectory: /private/var/_whelkwork\n"),
            Some(PathBuf::from("/private/var/_whelkwork"))
        );
        assert_eq!(parse_home("NFSHomeDirectory: /\n"), None);
        assert_eq!(parse_home("NFSHomeDirectory: relative/home\n"), None);
        assert_eq!(parse_home("No such key: NFSHomeDirectory\n"), None);
    }

    #[test]
    fn the_private_folder_is_the_parent_of_the_users_own_temp_folder() {
        assert_eq!(
            private_dir_of("/var/folders/zz/zyxvpxvq6csfxvn_n000000000000/T/\n"),
            Some(PathBuf::from(
                "/private/var/folders/zz/zyxvpxvq6csfxvn_n000000000000"
            ))
        );
        assert_eq!(private_dir_of("/tmp/\n"), None);
        assert_eq!(private_dir_of("/private/var/folders/T/\n"), None);
    }

    #[test]
    fn the_ledger_survives_a_round_trip_and_drops_lines_it_cannot_read() {
        let mut ledger = Ledger::new();
        ledger.insert(grant(Kind::ReadWrite, "/Users/a/ws", "/Users/a/ws"), 42);
        ledger.insert(grant(Kind::Search, "/Users/a/ws", "/Users/a"), 7);
        ledger.insert(
            grant(
                Kind::Home,
                "/Users/a/ws",
                "/private/var/_whelkwork/sessions/1",
            ),
            0,
        );
        let text = format_ledger(&ledger);
        assert_eq!(parse_ledger(&text), ledger);
        let noisy = format!(
            "{text}rw\tnot-a-number\t/w\t/x\nzz\t1\t/w\t/y\nrx\t3\t/w\trelative\nrx\t3\t/x\n"
        );
        assert_eq!(parse_ledger(&noisy), ledger);
    }

    fn grant(kind: Kind, workspace: &str, path: &str) -> Grant {
        Grant {
            kind,
            workspace: PathBuf::from(workspace),
            path: PathBuf::from(path),
        }
    }

    #[test]
    fn a_retired_workspace_undoes_every_grant_no_other_workspace_still_holds() {
        let mut ledger = Ledger::new();
        for workspace in ["/Users/a/one", "/Users/a/two"] {
            ledger.insert(grant(Kind::ReadWrite, workspace, workspace), 1);
            ledger.insert(grant(Kind::Search, workspace, "/Users/a"), 2);
            ledger.insert(grant(Kind::ReadExec, workspace, "/Users/a/.cargo"), 3);
        }
        ledger.insert(
            grant(
                Kind::Home,
                "/Users/a/one",
                "/private/var/_whelkwork/sessions/1",
            ),
            0,
        );
        let mut undo = undo_list(&mut ledger, Path::new("/Users/a/one"));
        undo.sort_by(|a, b| a.path.cmp(&b.path));
        let paths: Vec<&Path> = undo.iter().map(|grant| grant.path.as_path()).collect();
        assert_eq!(
            paths,
            [
                Path::new("/Users/a/one"),
                Path::new("/private/var/_whelkwork/sessions/1")
            ]
        );
        assert!(ledger
            .keys()
            .all(|grant| grant.workspace == Path::new("/Users/a/two")));

        let mut undo = undo_list(&mut ledger, Path::new("/Users/a/two"));
        undo.sort_by(|a, b| a.path.cmp(&b.path));
        let kinds: Vec<Kind> = undo.iter().map(|grant| grant.kind).collect();
        assert_eq!(kinds, [Kind::Search, Kind::ReadExec, Kind::ReadWrite]);
        assert!(ledger.is_empty());
    }

    #[test]
    fn each_workspace_gets_its_own_home_under_the_work_users_home() {
        let user = WorkUser {
            home: PathBuf::from("/private/var/_whelkwork"),
            private_dir: PathBuf::from("/private/var/folders/zz/abc"),
        };
        let one = session_home(&user, Path::new("/Users/a/one"));
        let two = session_home(&user, Path::new("/Users/a/two"));
        assert_ne!(one, two);
        assert_eq!(
            one.parent(),
            Some(Path::new("/private/var/_whelkwork/sessions"))
        );
        assert_eq!(one, session_home(&user, Path::new("/Users/a/one")));
        assert!(!writable_folders(&user, Path::new("/Users/a/one")).contains(&user.home));
    }

    #[test]
    fn a_read_grant_skips_credential_files_and_is_not_inherited() {
        for name in ["credentials", "credentials.toml", "gradle.properties"] {
            assert!(is_credential(std::ffi::OsStr::new(name)), "{name}");
        }
        assert!(!is_credential(std::ffi::OsStr::new("config.toml")));
        let root = temp_root("credentials");
        let cargo = root.join(".cargo");
        std::fs::create_dir_all(cargo.join("bin")).unwrap();
        std::fs::write(cargo.join("credentials.toml"), "token").unwrap();
        std::fs::write(cargo.join("bin/cargo"), "bin").unwrap();
        let entries = ["user:nobody allow read".to_string()];
        assert!(chmod_tree(&cargo, "+a", &entries, true));
        assert!(acl_of(&cargo.join("bin/cargo")).contains("user:nobody"));
        assert!(!acl_of(&cargo.join("credentials.toml")).contains("user:nobody"));
        for entry in Kind::ReadExec.entries("operator") {
            assert!(!entry.contains("inherit"), "{entry}");
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_entries_give_the_work_user_no_right_to_change_owners_or_entries() {
        for kind in [Kind::ReadWrite, Kind::ReadExec, Kind::Search] {
            for entry in kind.entries("operator") {
                assert!(!entry.contains("writesecurity"), "{entry}");
                assert!(!entry.contains("chown"), "{entry}");
            }
        }
        let read_write = Kind::ReadWrite.entries("operator");
        assert!(read_write[0].starts_with("user:_whelkwork allow "));
        assert!(read_write[1].starts_with("user:operator allow "));
        assert_eq!(
            Kind::Search.entries("operator"),
            ["user:_whelkwork allow search"]
        );
        assert!(revoke_entry().contains("search"));
    }

    #[test]
    fn a_closed_ancestor_is_one_this_user_owns_and_others_cannot_search() {
        use std::os::unix::fs::PermissionsExt;
        let root = temp_root("ancestors");
        let closed = root.join("closed");
        let open = closed.join("open");
        std::fs::create_dir_all(open.join("ws")).unwrap();
        std::fs::set_permissions(&closed, std::fs::Permissions::from_mode(0o700)).unwrap();
        std::fs::set_permissions(&open, std::fs::Permissions::from_mode(0o755)).unwrap();
        let own = unsafe { libc::getuid() };
        let found = closed_ancestors(&open.join("ws"), own);
        assert!(found.contains(&closed), "{found:?}");
        assert!(!found.contains(&open), "{found:?}");
        assert!(!found.iter().any(|dir| dir == Path::new("/")), "{found:?}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_tree_grant_never_follows_a_link_out_of_the_tree() {
        let root = temp_root("links");
        let tree = root.join("tree");
        let outside = root.join("outside");
        std::fs::create_dir_all(tree.join("sub")).unwrap();
        std::fs::create_dir_all(outside.join("dir")).unwrap();
        std::fs::write(tree.join("sub/file"), "x").unwrap();
        std::fs::write(outside.join("secret"), "s").unwrap();
        std::os::unix::fs::symlink(outside.join("secret"), tree.join("link")).unwrap();
        std::os::unix::fs::symlink(outside.join("dir"), tree.join("sub/dirlink")).unwrap();

        let entries = ["user:nobody allow read".to_string()];
        assert!(chmod_tree(&tree, "+a", &entries, false));
        assert!(acl_of(&tree.join("sub/file")).contains("user:nobody"));
        assert!(acl_of(&tree.join("sub")).contains("user:nobody"));
        assert!(!acl_of(&outside.join("secret")).contains("user:nobody"));
        assert!(!acl_of(&outside.join("dir")).contains("user:nobody"));

        assert!(chmod_tree(&tree, "-a", &entries, false));
        assert!(!acl_of(&tree.join("sub/file")).contains("user:nobody"));
        let _ = std::fs::remove_dir_all(&root);
    }
}
