use std::path::PathBuf;
use std::time::Duration;

#[cfg(unix)]
mod exec;
pub use exec::{group_alive, kill_group, OUTPUT_CAP_BYTES};
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub mod linux_notify;
#[cfg(target_os = "macos")]
mod macos;
pub mod toolchain;
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
mod unsupported;
#[cfg(target_os = "macos")]
pub mod work_user;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Allowlist {
    paths: Vec<PathBuf>,
}

impl Allowlist {
    pub fn new() -> Self {
        Allowlist { paths: Vec::new() }
    }

    pub fn allow(mut self, path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        if path.is_absolute() && !self.paths.contains(&path) {
            self.paths.push(path);
        }
        self
    }

    pub fn allow_from_path(self, name: &str) -> Self {
        match which(name) {
            Some(p) => self.allow(p),
            None => self,
        }
    }

    pub fn allow_from_env_path(self, name: &str) -> Self {
        match which_on_env_path(name) {
            Some(p) => self.allow(p),
            None => self,
        }
    }

    pub fn brought_program(program: &std::path::Path) -> Self {
        let mut allowlist = Allowlist::coding_defaults().allow(program);
        for name in CODING_NAMES {
            allowlist = allowlist.allow_from_env_path(name);
        }
        allowlist
    }

    pub fn contains(&self, path: &std::path::Path) -> bool {
        self.paths.iter().any(|p| p == path)
    }

    pub fn paths(&self) -> &[PathBuf] {
        &self.paths
    }

    pub fn is_empty(&self) -> bool {
        self.paths.is_empty()
    }

    pub fn coding_defaults() -> Self {
        CODING_NAMES
            .iter()
            .fold(Allowlist::new(), |a, n| a.allow_from_path(n))
    }

    /// Add the binaries of every toolchain the workspace declares, resolved
    /// against the caller's PATH so a home-installed toolchain (mise, rustup)
    /// is found (WHK-1108). A name that resolves nowhere is simply skipped.
    pub fn allow_toolchain(self, workspace: &std::path::Path) -> Self {
        self.allow_toolchains(&crate::toolchain::detect(workspace))
    }

    pub fn allow_toolchains(mut self, toolchains: &[crate::toolchain::Toolchain]) -> Self {
        for &toolchain in toolchains {
            for name in toolchain.programs() {
                if let Some(bin) = crate::toolchain::locate(toolchain, name) {
                    self = self.allow(bin);
                }
            }
        }
        self
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Egress {
    #[default]
    Denied,
    Allowed,
    Proxy(u16),
}

pub fn can_start() -> bool {
    #[cfg(target_os = "macos")]
    {
        static CAN: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *CAN.get_or_init(|| {
            std::process::Command::new("/usr/bin/sandbox-exec")
                .args(["-p", "(version 1)(allow default)", "/usr/bin/true"])
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .is_ok_and(|status| status.success())
        })
    }
    #[cfg(not(target_os = "macos"))]
    {
        true
    }
}

pub fn skip_when_nested() -> bool {
    if can_start() {
        return false;
    }
    assert!(
        std::env::var_os("WHELK_SANDBOX_REQUIRED").is_none(),
        "the sandbox could not start in a run that requires it. This test must run where Seatbelt can start, outside another sandbox."
    );
    true
}

pub fn work_user_active() -> bool {
    #[cfg(target_os = "macos")]
    {
        work_user::active().is_some()
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

pub fn skip_without_work_user() -> bool {
    if work_user_active() {
        return false;
    }
    assert!(
        std::env::var_os("WHELK_WORK_USER_REQUIRED").is_none(),
        "the work user is required in this run and is not available. Run `whelk server install` to add it, then check that `sudo -n -u _whelkwork /usr/bin/true` succeeds."
    );
    eprintln!("skipped: the user _whelkwork is not set up on this machine");
    true
}

pub fn work_user_report() -> String {
    if work_user_active() {
        "Work commands run as the user _whelkwork, with its own home and temp folder, inside the sandbox.".to_string()
    } else if cfg!(target_os = "macos") {
        "Work commands run as this server's own user, inside the sandbox, because the user _whelkwork is not set up. Run `whelk server install` to add it. Until then, a tool that ignores TMPDIR, such as Foundation or a Swift build, cannot write its temp files.".to_string()
    } else {
        "Work commands run as this server's own user, inside the sandbox.".to_string()
    }
}

pub fn revoke_work_user(workspace: &std::path::Path) {
    #[cfg(target_os = "macos")]
    work_user::revoke(workspace);
    #[cfg(not(target_os = "macos"))]
    let _ = workspace;
}

pub fn sweep_work_user(keep: &std::collections::HashSet<PathBuf>) -> usize {
    #[cfg(target_os = "macos")]
    {
        work_user::sweep(keep)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = keep;
        0
    }
}

pub fn loopback_supported() -> bool {
    cfg!(target_os = "macos") || linux_selective_network()
}

pub fn named_host_egress_supported() -> bool {
    cfg!(target_os = "macos") || linux_selective_network()
}

/// Whether Linux can hold a loopback-only or proxy-only network policy through
/// the seccomp notification filter. False on a kernel too old for the listener.
fn linux_selective_network() -> bool {
    #[cfg(target_os = "linux")]
    {
        linux_notify::available()
    }
    #[cfg(not(target_os = "linux"))]
    {
        false
    }
}

const PROXY_ENV: &[&str] = &[
    "HTTPS_PROXY",
    "HTTP_PROXY",
    "ALL_PROXY",
    "https_proxy",
    "http_proxy",
    "all_proxy",
];

pub(crate) fn egress_env(egress: Egress, loopback: bool) -> Vec<(&'static str, String)> {
    let Egress::Proxy(port) = egress else {
        return Vec::new();
    };
    let bypass = if loopback {
        "localhost,127.0.0.1,::1".to_string()
    } else {
        String::new()
    };
    let proxy = format!("http://127.0.0.1:{port}");
    let mut env: Vec<(&'static str, String)> = PROXY_ENV
        .iter()
        .map(|name| (*name, proxy.clone()))
        .collect();
    env.push(("NO_PROXY", bypass.clone()));
    env.push(("no_proxy", bypass.clone()));
    env
}

pub(crate) fn java_tool_options(spec: &CommandSpec, tmp: &std::path::Path) -> String {
    let mut options = format!("-Djava.io.tmpdir={}", tmp.display());
    if let Egress::Proxy(port) = spec.egress {
        options.push_str(&format!(
            " -Dhttp.proxyHost=127.0.0.1 -Dhttp.proxyPort={port} -Dhttps.proxyHost=127.0.0.1 -Dhttps.proxyPort={port}"
        ));
        if spec.loopback {
            options.push_str(" -Dhttp.nonProxyHosts=localhost|127.0.0.1|::1");
        }
    }
    options
}

pub fn work_cache_dir() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    if let Some(dir) = std::env::var_os("WHELK_WORK_CACHE").filter(|dir| !dir.is_empty()) {
        let dir = PathBuf::from(dir);
        return match (dir.strip_prefix("~"), home) {
            (Ok(rest), Some(home)) => Some(home.join(rest)),
            _ => Some(dir),
        };
    }
    let home = home?;
    if cfg!(target_os = "macos") {
        Some(home.join("Library/Caches/Whelk/work"))
    } else {
        let cache = std::env::var_os("XDG_CACHE_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".cache"));
        Some(cache.join("whelk/work"))
    }
}

pub type OutputFn = dyn Fn(&[u8]) + Send + Sync;

#[derive(Clone)]
pub struct OutputSink(pub std::sync::Arc<OutputFn>);

impl std::fmt::Debug for OutputSink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("OutputSink")
    }
}

#[derive(Debug, Clone)]
pub struct CommandSpec {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub workspace: PathBuf,
    pub allowlist: Allowlist,
    pub stdin: Option<String>,
    pub timeout: Duration,
    pub egress: Egress,
    pub env: Vec<(String, String)>,
    /// Directories opened read and exec on top of the workspace, for a detected
    /// toolchain that lives outside it (WHK-1108). Never writable, and never the
    /// whole home: `toolchain::read_exec_roots` computes a bounded set.
    pub read_exec_roots: Vec<PathBuf>,
    /// Whether binaries under the workspace may be exec'd. A build or test runs
    /// the artifacts it just compiled (a `cargo test` binary, a `gradle` daemon
    /// jar's helper), so `run_tests`/`run_build` set this. Off for the shell and
    /// snippet tools, where the workspace is written but not run (WHK-1108).
    pub allow_workspace_exec: bool,
    pub path_dirs: Vec<PathBuf>,
    pub cwd: Option<PathBuf>,
    pub loopback: bool,
    pub cache_dirs: Vec<PathBuf>,
    pub work_user: bool,
    pub on_output: Option<OutputSink>,
}

impl CommandSpec {
    pub fn new(program: impl Into<PathBuf>, workspace: impl Into<PathBuf>) -> Self {
        CommandSpec {
            program: program.into(),
            args: Vec::new(),
            workspace: workspace.into(),
            allowlist: Allowlist::coding_defaults(),
            stdin: None,
            timeout: Duration::from_secs(30),
            egress: Egress::Denied,
            env: Vec::new(),
            read_exec_roots: Vec::new(),
            allow_workspace_exec: false,
            path_dirs: Vec::new(),
            cwd: None,
            loopback: false,
            cache_dirs: Vec::new(),
            work_user: false,
            on_output: None,
        }
    }

    pub fn on_output(mut self, sink: impl Fn(&[u8]) + Send + Sync + 'static) -> Self {
        self.on_output = Some(OutputSink(std::sync::Arc::new(sink)));
        self
    }

    pub fn arg(mut self, a: impl Into<String>) -> Self {
        self.args.push(a.into());
        self
    }

    pub fn args<I, S>(mut self, args: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.args.extend(args.into_iter().map(Into::into));
        self
    }

    pub fn allowlist(mut self, allowlist: Allowlist) -> Self {
        self.allowlist = allowlist;
        self
    }

    pub fn stdin(mut self, stdin: impl Into<String>) -> Self {
        self.stdin = Some(stdin.into());
        self
    }

    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    pub fn egress(mut self, egress: Egress) -> Self {
        self.egress = egress;
        self
    }

    pub fn env(mut self, env: Vec<(String, String)>) -> Self {
        self.env = env;
        self
    }

    pub fn read_exec_roots(mut self, roots: Vec<PathBuf>) -> Self {
        self.read_exec_roots = roots;
        self
    }

    pub fn allow_workspace_exec(mut self, allow: bool) -> Self {
        self.allow_workspace_exec = allow;
        self
    }

    pub fn path_dirs(mut self, dirs: Vec<PathBuf>) -> Self {
        self.path_dirs = dirs;
        self
    }

    pub fn cwd(mut self, dir: impl Into<PathBuf>) -> Self {
        self.cwd = Some(dir.into());
        self
    }

    pub fn loopback(mut self, allowed: bool) -> Self {
        self.loopback = allowed;
        self
    }

    pub fn cache_dirs(mut self, dirs: Vec<PathBuf>) -> Self {
        self.cache_dirs = dirs;
        self
    }

    pub fn work_user(mut self, as_work_user: bool) -> Self {
        self.work_user = as_work_user;
        self
    }
}

#[derive(Debug, Clone)]
pub struct SandboxOutput {
    pub exit_code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    pub timed_out: bool,
}

impl SandboxOutput {
    pub fn success(&self) -> bool {
        !self.timed_out && self.exit_code == Some(0)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SandboxError {
    NotAllowed(String),
    BadWorkspace(String),
    Spawn(String),
    Unsupported(String),
}

impl std::fmt::Display for SandboxError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SandboxError::NotAllowed(p) => {
                write!(
                    f,
                    "`{p}` is not in the executable allowlist and was blocked."
                )
            }
            SandboxError::BadWorkspace(p) => {
                write!(
                    f,
                    "The workspace `{p}` is not an existing absolute directory."
                )
            }
            SandboxError::Spawn(why) => write!(f, "Couldn't run the sandboxed command: {why}"),
            SandboxError::Unsupported(why) => write!(f, "No sandbox is available here: {why}"),
        }
    }
}

impl std::error::Error for SandboxError {}

pub trait Sandbox: Send + Sync {
    fn run(&self, spec: &CommandSpec) -> Result<SandboxOutput, SandboxError>;

    fn command(&self, spec: &CommandSpec) -> Result<std::process::Command, SandboxError>;

    fn command_with_scratch(
        &self,
        spec: &CommandSpec,
        _scratch: &std::path::Path,
    ) -> Result<std::process::Command, SandboxError> {
        self.command(spec)
    }
}

pub struct Spawned {
    pub child: std::process::Child,
    pub scratch: PathBuf,
    pub log: PathBuf,
}

pub fn spawn_logged(spec: &CommandSpec) -> Result<Spawned, SandboxError> {
    let private = |e: std::io::Error| SandboxError::Spawn(e.to_string());
    let scratch = scratch_for(spec).map_err(private)?;
    let log = match make_scratch_dir() {
        Ok(folder) => folder.join("output.log"),
        Err(e) => {
            let _ = std::fs::remove_dir_all(&scratch);
            return Err(private(e));
        }
    };
    match spawn_in(spec, &log, &scratch) {
        Ok(child) => Ok(Spawned {
            child,
            scratch,
            log,
        }),
        Err(e) => {
            let _ = std::fs::remove_dir_all(&scratch);
            if let Some(folder) = log.parent() {
                let _ = std::fs::remove_dir_all(folder);
            }
            Err(e)
        }
    }
}

fn spawn_in(
    spec: &CommandSpec,
    log: &std::path::Path,
    scratch: &std::path::Path,
) -> Result<std::process::Child, SandboxError> {
    let mut cmd = default_sandbox().command_with_scratch(spec, scratch)?;
    use std::os::unix::fs::OpenOptionsExt;
    let out = std::fs::OpenOptions::new()
        .create_new(true)
        .append(true)
        .mode(0o600)
        .open(log)
        .map_err(|e| SandboxError::Spawn(format!("the job log {}: {e}", log.display())))?;
    let err = out
        .try_clone()
        .map_err(|e| SandboxError::Spawn(format!("the job log {}: {e}", log.display())))?;
    cmd.stdin(std::process::Stdio::null())
        .stdout(out)
        .stderr(err);
    cmd.spawn()
        .map_err(|e| SandboxError::Spawn(format!("spawn: {e}")))
}

pub fn supported() -> bool {
    cfg!(any(target_os = "macos", target_os = "linux"))
}

pub fn default_sandbox() -> Box<dyn Sandbox> {
    #[cfg(target_os = "macos")]
    {
        Box::new(macos::SeatbeltSandbox::new())
    }
    #[cfg(target_os = "linux")]
    {
        Box::new(linux::LandlockSandbox::new())
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        Box::new(unsupported::UnsupportedSandbox)
    }
}

pub(crate) fn validate(spec: &CommandSpec) -> Result<PathBuf, SandboxError> {
    if !spec.workspace.is_absolute() {
        return Err(SandboxError::BadWorkspace(
            spec.workspace.display().to_string(),
        ));
    }
    let ws = spec
        .workspace
        .canonicalize()
        .map_err(|_| SandboxError::BadWorkspace(spec.workspace.display().to_string()))?;
    if !ws.is_dir() {
        return Err(SandboxError::BadWorkspace(ws.display().to_string()));
    }
    if !spec.allowlist.contains(&spec.program) {
        return Err(SandboxError::NotAllowed(spec.program.display().to_string()));
    }
    if spec.loopback && !loopback_supported() {
        return Err(SandboxError::Unsupported(
            "this kernel is too old for the seccomp notification listener, so the sandbox \
             cannot open loopback alone without opening every socket. Update the kernel, or \
             run the command without local network"
                .to_string(),
        ));
    }
    if matches!(spec.egress, Egress::Proxy(_)) && !named_host_egress_supported() {
        return Err(SandboxError::Unsupported(
            "this kernel is too old for the seccomp notification listener, so the sandbox \
             cannot hold egress to named hosts without opening every socket. Update the \
             kernel, or run the command with egress denied"
                .to_string(),
        ));
    }
    Ok(ws)
}

pub(crate) fn working_dir(
    spec: &CommandSpec,
    workspace: &std::path::Path,
) -> Result<PathBuf, SandboxError> {
    let Some(cwd) = &spec.cwd else {
        return Ok(workspace.to_path_buf());
    };
    let cwd = workspace
        .join(cwd)
        .canonicalize()
        .map_err(|_| SandboxError::BadWorkspace(cwd.display().to_string()))?;
    if cwd.is_dir() && cwd.starts_with(workspace) {
        Ok(cwd)
    } else {
        Err(SandboxError::BadWorkspace(cwd.display().to_string()))
    }
}

/// Where a program may be found: the system dirs, and the two places a
/// developer machine installs toolchains. A program is still only run when the
/// allowlist names it.
pub const SANDBOX_PATH_DIRS: &[&str] = &[
    "/usr/bin",
    "/bin",
    "/usr/sbin",
    "/sbin",
    "/opt/homebrew/bin",
    "/usr/local/bin",
];

pub const SANDBOX_OWNED_ENV: &[&str] =
    &["PATH", "HOME", "TMPDIR", "LANG", "DEVELOPER_DIR", "SDKROOT"];

/// Whether a caller-supplied variable reaches the command. The sandbox owns
/// the variables above, and the loader's own knobs (`LD_PRELOAD`,
/// `LD_LIBRARY_PATH`, every `DYLD_*`) are refused too: Landlock's execute
/// denial and Seatbelt's profile would stop what they load, and a variable
/// nobody legitimately sets from a tool call is not worth relying on that.
pub fn caller_may_set(name: &str) -> bool {
    !SANDBOX_OWNED_ENV.contains(&name) && !name.starts_with("LD_") && !name.starts_with("DYLD_")
}

const CODING_NAMES: &[&str] = &[
    "bash", "sh", "ls", "cat", "head", "tail", "wc", "grep", "egrep", "fgrep", "rg", "find", "sed",
    "awk", "cut", "sort", "uniq", "tr", "echo", "printf", "basename", "dirname", "realpath",
    "true", "false", "env", "date", "diff", "git", "python3", "node", "cargo", "rustc", "make",
    "cp", "mv", "rm", "rmdir", "mkdir", "touch", "stat", "tee", "xargs", "sleep", "chmod", "ln",
    "install", "uname", "readlink", "mktemp", "which", "perl", "shasum", "tar", "gzip", "cmp",
    "patch", "expr", "seq",
    // The C build tools any compiled language links through. They are shims in
    // /usr/bin; the compiler they reach under the Xcode developer dir is exec'd
    // by the developer-tools rule on macOS (WHK-1108).
    "cc", "clang", "clang++", "c++", "ld", "ar", "as", "ranlib", "strip",
];

#[cfg(unix)]
pub(crate) fn sandbox_path(extra: &[PathBuf]) -> String {
    extra
        .iter()
        .map(|dir| dir.to_string_lossy().into_owned())
        .chain(SANDBOX_PATH_DIRS.iter().map(|dir| dir.to_string()))
        .collect::<Vec<_>>()
        .join(":")
}

pub fn operator_git_identity() -> Vec<(String, String)> {
    static IDENTITY: std::sync::OnceLock<Vec<(String, String)>> = std::sync::OnceLock::new();
    IDENTITY
        .get_or_init(|| {
            let read = |key: &str| {
                let git = which_on_env_path("git").or_else(|| which("git"))?;
                let output = std::process::Command::new(git)
                    .args(["config", "--global", "--get", key])
                    .output()
                    .ok()?;
                let value = String::from_utf8_lossy(&output.stdout).trim().to_string();
                (output.status.success() && !value.is_empty()).then_some(value)
            };
            let mut env = Vec::new();
            if let Some(name) = read("user.name") {
                env.push(("GIT_AUTHOR_NAME".to_string(), name.clone()));
                env.push(("GIT_COMMITTER_NAME".to_string(), name));
            }
            if let Some(email) = read("user.email") {
                env.push(("GIT_AUTHOR_EMAIL".to_string(), email.clone()));
                env.push(("GIT_COMMITTER_EMAIL".to_string(), email));
            }
            env
        })
        .clone()
}

#[cfg(unix)]
pub(crate) fn scratch_for(spec: &CommandSpec) -> std::io::Result<PathBuf> {
    #[cfg(target_os = "macos")]
    if spec.work_user && work_user::active().is_some() {
        return work_user::make_scratch();
    }
    #[cfg(not(target_os = "macos"))]
    let _ = spec;
    make_scratch_dir()
}

#[cfg(unix)]
pub(crate) fn make_scratch_dir() -> std::io::Result<PathBuf> {
    make_scratch_dir_in(&std::env::temp_dir())
}

#[cfg(unix)]
pub(crate) fn make_scratch_dir_in(base: &std::path::Path) -> std::io::Result<PathBuf> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    for _ in 0..128 {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0)
            ^ COUNTER
                .fetch_add(1, Ordering::Relaxed)
                .wrapping_mul(0x9E37_79B9_7F4A_7C15);
        let path = base.join(format!("whelk-work-{}-{:016x}", std::process::id(), nonce));
        match std::fs::DirBuilder::new().mode(0o700).create(&path) {
            Ok(()) => {
                std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700))?;
                let meta = std::fs::symlink_metadata(&path)?;
                if meta.is_dir() && !meta.file_type().is_symlink() {
                    return std::fs::canonicalize(&path);
                }
                let _ = std::fs::remove_dir_all(&path);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        "could not create a private scratch directory in the temp dir",
    ))
}

pub fn which_on_env_path(name: &str) -> Option<PathBuf> {
    if name.contains('/') {
        let p = PathBuf::from(name);
        return p.is_file().then_some(p);
    }
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path).find_map(|dir| {
        let candidate = dir.join(name);
        candidate.is_file().then_some(candidate)
    })
}

pub fn which(name: &str) -> Option<PathBuf> {
    if name.contains('/') {
        let p = PathBuf::from(name);
        return p.is_file().then_some(p);
    }
    for dir in SANDBOX_PATH_DIRS {
        let candidate = std::path::Path::new(dir).join(name);
        if candidate.is_file() {
            // A Homebrew binary is a symlink into the Cellar, and the profile
            // allows the file that runs, so the resolved path is the answer.
            return Some(candidate.canonicalize().unwrap_or(candidate));
        }
    }
    None
}

#[cfg(test)]
mod env_tests {
    use super::caller_may_set;

    #[test]
    fn the_loader_knobs_and_the_owned_variables_never_come_from_the_caller() {
        for name in [
            "PATH",
            "HOME",
            "TMPDIR",
            "LANG",
            "DEVELOPER_DIR",
            "LD_PRELOAD",
            "LD_LIBRARY_PATH",
            "DYLD_INSERT_LIBRARIES",
        ] {
            assert!(!caller_may_set(name), "{name} must not reach the command");
        }
        for name in ["RUST_LOG", "CARGO_HOME", "MY_APP_SETTING"] {
            assert!(caller_may_set(name), "{name} is the caller's to set");
        }
    }
}

#[cfg(test)]
mod allowlist_tests {
    use super::CODING_NAMES;

    #[test]
    fn the_agent_can_manage_files_it_creates() {
        for name in ["rm", "rmdir", "mv", "cp", "mkdir", "touch"] {
            assert!(
                CODING_NAMES.contains(&name),
                "{name} must be allowlisted so a Work session can clean up its own files"
            );
        }
    }
}
