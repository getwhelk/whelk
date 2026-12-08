use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use whelk_sandbox::{default_sandbox, Allowlist, CommandSpec, Egress, SandboxError};

static N: AtomicU64 = AtomicU64::new(0);

struct TempWorkspace {
    path: PathBuf,
}

impl TempWorkspace {
    fn new() -> Self {
        let base = if cfg!(target_os = "macos") {
            PathBuf::from("/private/tmp")
        } else {
            std::env::temp_dir()
        };
        let raw = base.join(format!(
            "whelk-sandbox-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        std::fs::create_dir_all(&raw).unwrap();
        let path = std::fs::canonicalize(&raw).unwrap();
        TempWorkspace { path }
    }
    fn read(&self, rel: &str) -> Option<String> {
        std::fs::read_to_string(self.path.join(rel)).ok()
    }
}

impl Drop for TempWorkspace {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

fn bash_path() -> &'static str {
    if cfg!(target_os = "macos") {
        "/bin/bash"
    } else {
        "/usr/bin/bash"
    }
}

fn bash(ws: &TempWorkspace, script: &str) -> CommandSpec {
    CommandSpec::new(bash_path(), &ws.path)
        .arg("-c")
        .arg(script)
        .timeout(Duration::from_secs(20))
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn git_runs_in_the_sandbox() {
    if whelk_sandbox::skip_when_nested() {
        return;
    }
    let ws = TempWorkspace::new();
    let version = default_sandbox().run(&bash(&ws, "git --version")).unwrap();
    assert!(
        version.success(),
        "git --version failed: {}",
        version.stderr
    );
    assert!(version.stdout.contains("git version"), "{}", version.stdout);

    let status = default_sandbox()
        .run(&bash(&ws, "git init -q && git status --porcelain"))
        .unwrap();
    assert!(status.success(), "git status failed: {}", status.stderr);
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn the_agent_can_remove_a_file_it_created() {
    if whelk_sandbox::skip_when_nested() {
        return;
    }
    let ws = TempWorkspace::new();
    let out = default_sandbox()
        .run(&bash(
            &ws,
            "touch scratch.txt && rm scratch.txt && echo gone",
        ))
        .unwrap();
    assert!(out.success(), "rm was blocked: {}", out.stderr);
    assert_eq!(out.stdout.trim(), "gone");
    assert!(ws.read("scratch.txt").is_none(), "the file was not removed");
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn allowlisted_command_runs_and_returns_output() {
    if whelk_sandbox::skip_when_nested() {
        return;
    }
    let ws = TempWorkspace::new();
    let out = default_sandbox()
        .run(&bash(&ws, "echo hello-sandbox"))
        .unwrap();
    assert!(out.success(), "stderr: {}", out.stderr);
    assert_eq!(out.stdout.trim(), "hello-sandbox");
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn writes_inside_the_workspace_succeed() {
    if whelk_sandbox::skip_when_nested() {
        return;
    }
    let ws = TempWorkspace::new();
    let out = default_sandbox()
        .run(&bash(&ws, "echo inside > out.txt"))
        .unwrap();
    assert!(out.success(), "stderr: {}", out.stderr);
    assert_eq!(ws.read("out.txt").as_deref(), Some("inside\n"));
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn writes_outside_the_workspace_are_blocked() {
    let ws = TempWorkspace::new();
    let escape = std::env::temp_dir().join(format!("whelk-escape-{}", std::process::id()));
    let _ = std::fs::remove_file(&escape);
    let script = format!("echo pwned > {}", escape.display());
    let out = default_sandbox().run(&bash(&ws, &script)).unwrap();
    assert!(!out.success(), "a write outside the workspace must fail");
    assert!(
        !escape.exists(),
        "the escape file must not have been created: {}",
        escape.display()
    );
    let _ = std::fs::remove_file(&escape);
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn network_egress_is_denied() {
    let ws = TempWorkspace::new();
    let out = default_sandbox()
        .run(&bash(&ws, "exec 3<>/dev/tcp/1.1.1.1/80 && echo CONNECTED"))
        .unwrap();
    assert!(!out.success(), "network egress must be denied");
    assert!(
        !out.stdout.contains("CONNECTED"),
        "the socket must not have connected: {}",
        out.stdout
    );
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn listener() -> (std::net::TcpListener, u16) {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn({
        let listener = listener.try_clone().unwrap();
        move || {
            for stream in listener.incoming().flatten() {
                drop(stream);
            }
        }
    });
    (listener, port)
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn proxy_egress_reaches_the_proxy_port_and_nothing_else() {
    if whelk_sandbox::skip_when_nested() || !whelk_sandbox::named_host_egress_supported() {
        return;
    }
    let ws = TempWorkspace::new();
    let (_proxy, proxy_port) = listener();
    let (_other, other_port) = listener();
    let script = format!(
        "(exec 3<>/dev/tcp/127.0.0.1/{proxy_port} && echo PROXY-OPEN); \
         (exec 3<>/dev/tcp/127.0.0.1/{other_port} && echo OTHER-OPEN); \
         (exec 3<>/dev/tcp/1.1.1.1/443 && echo REMOTE-OPEN); \
         echo \"proxy=$HTTPS_PROXY\""
    );
    let out = default_sandbox()
        .run(&bash(&ws, &script).egress(Egress::Proxy(proxy_port)))
        .unwrap();
    assert!(
        out.stdout.contains("PROXY-OPEN"),
        "{} {}",
        out.stdout,
        out.stderr
    );
    assert!(!out.stdout.contains("OTHER-OPEN"), "{}", out.stdout);
    assert!(!out.stdout.contains("REMOTE-OPEN"), "{}", out.stdout);
    assert!(
        out.stdout
            .contains(&format!("proxy=http://127.0.0.1:{proxy_port}")),
        "{}",
        out.stdout
    );
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn a_caller_cannot_point_the_proxy_variables_elsewhere() {
    if whelk_sandbox::skip_when_nested() || !whelk_sandbox::named_host_egress_supported() {
        return;
    }
    let ws = TempWorkspace::new();
    let spec = bash(&ws, "echo \"$HTTPS_PROXY|$NO_PROXY\"")
        .egress(Egress::Proxy(4321))
        .env(vec![
            (
                "HTTPS_PROXY".to_string(),
                "http://evil.example:80".to_string(),
            ),
            ("NO_PROXY".to_string(), "*".to_string()),
        ]);
    let out = default_sandbox().run(&spec).unwrap();
    assert_eq!(out.stdout.trim(), "http://127.0.0.1:4321|");
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn opening_egress_opens_egress_and_nothing_else() {
    if whelk_sandbox::skip_when_nested() {
        return;
    }
    let ws = TempWorkspace::new();
    let outside = std::env::temp_dir().join("whelk-sandbox-open-egress-escape");
    let _ = std::fs::remove_file(&outside);
    let script = format!("echo escaped > {} && echo WROTE", outside.display());
    let out = default_sandbox()
        .run(&bash(&ws, &script).egress(Egress::Allowed))
        .unwrap();
    assert!(
        !out.stdout.contains("WROTE") && !outside.exists(),
        "opening egress must not open the filesystem: {} {}",
        out.stdout,
        out.stderr
    );
    let _ = std::fs::remove_file(&outside);

    let inside = default_sandbox()
        .run(&bash(&ws, "echo still-runs").egress(Egress::Allowed))
        .unwrap();
    assert!(inside.success(), "stderr: {}", inside.stderr);
    assert_eq!(inside.stdout.trim(), "still-runs");
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn the_environment_a_caller_passes_reaches_the_child_and_nothing_else_does() {
    if whelk_sandbox::skip_when_nested() {
        return;
    }
    let ws = TempWorkspace::new();
    assert!(
        std::env::var("CARGO_PKG_NAME").is_ok(),
        "the probe must be set in this process or the assertion means nothing"
    );
    let spec = bash(&ws, "echo \"$MCP_TOKEN/${CARGO_PKG_NAME:-absent}\"")
        .env(vec![("MCP_TOKEN".to_string(), "carried".to_string())]);
    let out = default_sandbox().run(&spec).unwrap();
    assert!(out.success(), "stderr: {}", out.stderr);
    assert_eq!(out.stdout.trim(), "carried/absent");
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn a_caller_cannot_overwrite_the_variables_the_sandbox_owns() {
    if whelk_sandbox::skip_when_nested() {
        return;
    }
    let ws = TempWorkspace::new();
    let spec = bash(&ws, "echo \"$HOME|$TMPDIR|$PATH|$MCP_TOKEN\"").env(vec![
        ("HOME".to_string(), "/nowhere/real".to_string()),
        ("TMPDIR".to_string(), "/nowhere/tmp".to_string()),
        ("PATH".to_string(), "/opt/homebrew/bin".to_string()),
        ("MCP_TOKEN".to_string(), "carried".to_string()),
    ]);
    let out = default_sandbox().run(&spec).unwrap();
    assert!(out.success(), "stderr: {}", out.stderr);
    let fields: Vec<&str> = out.stdout.trim().split('|').collect();
    assert_eq!(
        fields[0],
        ws.path.to_string_lossy(),
        "HOME is the workspace"
    );
    assert_ne!(
        fields[1], "/nowhere/tmp",
        "a caller cannot overwrite TMPDIR"
    );
    assert!(
        !std::path::Path::new(fields[1]).starts_with(&ws.path),
        "TMPDIR is a scratch dir outside the workspace, not in the repo: {}",
        fields[1]
    );
    assert!(
        fields[2].ends_with(&whelk_sandbox::SANDBOX_PATH_DIRS.join(":")),
        "PATH is the sandbox path: {}",
        fields[2]
    );
    assert_ne!(
        fields[2], "/opt/homebrew/bin",
        "a caller cannot overwrite PATH"
    );
    assert_eq!(
        fields[3], "carried",
        "a variable the sandbox does not own is carried"
    );
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn a_command_built_for_a_long_lived_child_is_confined_like_one_that_runs_to_completion() {
    use std::process::Stdio;

    let ws = TempWorkspace::new();
    let outside = std::env::temp_dir().join("whelk-sandbox-command-path-escape");
    let _ = std::fs::remove_file(&outside);
    let script = format!("echo escaped > {} ; echo done", outside.display());
    let mut cmd = default_sandbox().command(&bash(&ws, &script)).unwrap();
    let out = cmd
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .unwrap();
    assert!(
        !outside.exists(),
        "a command built rather than run must still be confined: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let _ = std::fs::remove_file(&outside);
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn a_non_allowlisted_program_is_refused_before_launch() {
    let ws = TempWorkspace::new();
    let spec = bash(&ws, "echo hi").allowlist(Allowlist::new());
    let err = default_sandbox().run(&spec).unwrap_err();
    assert!(matches!(err, SandboxError::NotAllowed(_)), "got {err:?}");
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn a_non_allowlisted_binary_cannot_be_exec_d_from_the_shell() {
    let ws = TempWorkspace::new();
    let probe = unallowed_probe();
    let out = default_sandbox()
        .run(&bash(
            &ws,
            &format!("{} >/dev/null 2>&1; echo rc=$?", probe.display()),
        ))
        .unwrap();
    assert!(
        out.stdout.contains("rc=126"),
        "{} is not allowlisted and must not execute: {}",
        probe.display(),
        out.stdout
    );
}

fn unallowed_probe() -> PathBuf {
    use std::os::unix::fs::MetadataExt;
    let allowed: Vec<(u64, u64)> = Allowlist::coding_defaults()
        .paths()
        .iter()
        .filter_map(|p| std::fs::metadata(p).ok())
        .map(|m| (m.dev(), m.ino()))
        .collect();
    [
        "/usr/bin/id",
        "/usr/bin/getent",
        "/usr/bin/locale",
        "/usr/bin/iconv",
    ]
    .iter()
    .map(PathBuf::from)
    .find(|p| std::fs::metadata(p).is_ok_and(|m| !allowed.contains(&(m.dev(), m.ino()))))
    .expect("no probe program outside the allowlist exists on this host")
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn a_long_command_is_killed_at_the_timeout() {
    if whelk_sandbox::skip_when_nested() {
        return;
    }
    let ws = TempWorkspace::new();
    let spec = bash(&ws, "while true; do :; done").timeout(Duration::from_millis(300));
    let out = default_sandbox().run(&spec).unwrap();
    assert!(out.timed_out, "a runaway command must hit the timeout");
    assert!(!out.success());
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn a_backgrounded_grandchild_does_not_hang_the_run() {
    if whelk_sandbox::skip_when_nested() {
        return;
    }
    let ws = TempWorkspace::new();
    let spec =
        bash(&ws, "( while true; do :; done ) & echo started").timeout(Duration::from_secs(20));
    let start = std::time::Instant::now();
    let out = default_sandbox().run(&spec).unwrap();
    assert!(
        start.elapsed() < Duration::from_secs(10),
        "run() must not hang on a backgrounded grandchild holding the pipe"
    );
    assert!(out.stdout.contains("started"), "got: {}", out.stdout);
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn the_dev_null_redirect_idiom_works() {
    if whelk_sandbox::skip_when_nested() {
        return;
    }
    let ws = TempWorkspace::new();
    let out = default_sandbox()
        .run(&bash(&ws, "echo hidden > /dev/null && echo done"))
        .unwrap();
    assert!(
        out.success(),
        "2>/dev/null must work; stderr: {}",
        out.stderr
    );
    assert!(out.stdout.contains("done"), "got: {}", out.stdout);
}

#[cfg(target_os = "linux")]
#[test]
fn an_allowlisted_interpreter_runs_and_writes_the_workspace() {
    if whelk_sandbox::which("python3").is_none() {
        return;
    }
    let ws = TempWorkspace::new();
    let out = default_sandbox()
        .run(&bash(
            &ws,
            "python3 -c 'open(\"py.txt\",\"w\").write(\"from-python\")'",
        ))
        .unwrap();
    assert!(
        out.success(),
        "python3 must run in the sandbox; stderr: {}",
        out.stderr
    );
    assert_eq!(ws.read("py.txt").as_deref(), Some("from-python"));
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn a_flood_of_output_is_bounded_not_unbounded() {
    let ws = TempWorkspace::new();
    let spec = bash(&ws, "cat /dev/zero").timeout(Duration::from_secs(5));
    let start = std::time::Instant::now();
    let out = default_sandbox().run(&spec).unwrap();
    assert!(
        out.stdout.len() <= 2 * 1024 * 1024,
        "flood output must be capped at the source, got {} bytes",
        out.stdout.len()
    );
    assert!(
        start.elapsed() < Duration::from_secs(5),
        "a capped flood should tear down promptly, not run to the timeout"
    );
}

#[cfg(target_os = "linux")]
#[test]
fn truncate_outside_the_workspace_is_blocked() {
    if whelk_sandbox::which("python3").is_none() {
        return;
    }
    let ws = TempWorkspace::new();
    let outside = std::env::temp_dir().join(format!("whelk-trunc-{}", std::process::id()));
    std::fs::write(&outside, "IMPORTANT-CONTENT").unwrap();
    let script = format!(
        "python3 -c 'import os; os.truncate(\"{}\", 0)' 2>/dev/null; echo done",
        outside.display()
    );
    let out = default_sandbox().run(&bash(&ws, &script)).unwrap();
    let survived = std::fs::read_to_string(&outside).unwrap_or_default();
    let _ = std::fs::remove_file(&outside);
    assert_eq!(
        survived, "IMPORTANT-CONTENT",
        "truncate must not zero a file outside the workspace: {}",
        out.stdout
    );
}

#[cfg(target_os = "linux")]
#[test]
fn a_sibling_process_environ_is_not_readable_via_proc() {
    let ws = TempWorkspace::new();
    let script =
        "out=$(cat /proc/$PPID/environ 2>/dev/null); [ -z \"$out\" ] && echo BLOCKED || echo LEAKED";
    let out = default_sandbox().run(&bash(&ws, script)).unwrap();
    assert!(
        out.stdout.contains("BLOCKED") && !out.stdout.contains("LEAKED"),
        "a sibling process's environ must not be readable: {}",
        out.stdout
    );
}

#[cfg(target_os = "linux")]
#[test]
fn the_ptrace_class_syscalls_are_refused() {
    if whelk_sandbox::which("python3").is_none() {
        return;
    }
    let ws = TempWorkspace::new();
    let script = r#"python3 - <<'PY'
import ctypes, os
libc = ctypes.CDLL(None, use_errno=True)
EPERM = 1
class Iov(ctypes.Structure):
    _fields_ = [("base", ctypes.c_void_p), ("len", ctypes.c_size_t)]
buf = ctypes.create_string_buffer(32)
local = Iov(ctypes.cast(buf, ctypes.c_void_p), 32)
remote = Iov(ctypes.c_void_p(0x1000), 32)
target = os.getppid()

def check(name, call):
    ctypes.set_errno(0)
    n = call()
    err = ctypes.get_errno()
    print("%s=%s" % (name, "EPERM" if n == -1 and err == EPERM else "NOT_DENIED(n=%d,errno=%d)" % (n, err)))

check("readv",  lambda: libc.process_vm_readv(target, ctypes.byref(local), 1, ctypes.byref(remote), 1, 0))
check("writev", lambda: libc.process_vm_writev(target, ctypes.byref(local), 1, ctypes.byref(remote), 1, 0))
# kcmp(pid1, pid2, type, idx1, idx2); type 0 is KCMP_FILE. Plain integers, so
# it needs no struct set-up at all.
check("kcmp",   lambda: libc.syscall(312 if os.uname().machine == "x86_64" else 272, target, os.getpid(), 0, 0, 0))
# pidfd_open(pid, flags) = 434 on both arches. Denied, so the chain that would
# reach pidfd_getfd cannot even start.
check("pidfd",  lambda: libc.syscall(434, target, 0))
PY"#;
    let out = default_sandbox().run(&bash(&ws, script)).unwrap();
    for probe in ["readv=EPERM", "writev=EPERM", "kcmp=EPERM", "pidfd=EPERM"] {
        assert!(
            out.stdout.contains(probe),
            "expected {probe}; stdout={} stderr={}",
            out.stdout,
            out.stderr
        );
    }
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn an_inherited_file_descriptor_is_scrubbed_before_exec() {
    use std::os::unix::io::AsRawFd;
    let ws = TempWorkspace::new();
    let secret = std::env::temp_dir().join(format!("whelk-fdleak-{}", std::process::id()));
    std::fs::write(&secret, "LEAKED-SECRET").unwrap();
    let file = std::fs::File::open(&secret).unwrap();
    let fd = file.as_raw_fd();
    unsafe {
        libc::fcntl(fd, libc::F_SETFD, 0);
    }
    let script = format!("cat <&{fd} 2>/dev/null || echo CLOSED");
    let out = default_sandbox().run(&bash(&ws, &script)).unwrap();
    drop(file);
    let _ = std::fs::remove_file(&secret);
    assert!(
        !out.stdout.contains("LEAKED-SECRET"),
        "an inherited fd must not survive into the sandbox: {}",
        out.stdout
    );
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn a_high_numbered_inherited_descriptor_is_scrubbed_too() {
    use std::os::unix::io::AsRawFd;

    const TARGET: libc::c_int = 5_000;
    let soft = unsafe {
        let mut lim: libc::rlimit = std::mem::zeroed();
        if libc::getrlimit(libc::RLIMIT_NOFILE, &mut lim) != 0 {
            return;
        }
        lim.rlim_cur
    };
    if soft <= TARGET as u64 + 1 {
        return;
    }

    let ws = TempWorkspace::new();
    let secret = std::env::temp_dir().join(format!("whelk-fdleak-high-{}", std::process::id()));
    std::fs::write(&secret, "LEAKED-SECRET-HIGH").unwrap();
    let file = std::fs::File::open(&secret).unwrap();

    let placed = unsafe { libc::dup2(file.as_raw_fd(), TARGET) };
    assert_eq!(placed, TARGET, "could not place a descriptor at {TARGET}");
    unsafe {
        libc::fcntl(TARGET, libc::F_SETFD, 0);
    }

    let script = format!("cat <&{TARGET} 2>/dev/null || echo CLOSED");
    let out = default_sandbox().run(&bash(&ws, &script)).unwrap();

    unsafe {
        libc::close(TARGET);
    }
    drop(file);
    let _ = std::fs::remove_file(&secret);

    assert!(
        !out.stdout.contains("LEAKED-SECRET-HIGH"),
        "a descriptor above the old 4096 ceiling survived into the sandbox: {}",
        out.stdout
    );
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn a_missing_workspace_is_rejected() {
    let missing = std::env::temp_dir().join("whelk-sandbox-does-not-exist-xyz");
    let _ = std::fs::remove_dir_all(&missing);
    let spec = CommandSpec::new(bash_path(), &missing)
        .arg("-c")
        .arg("echo hi");
    let err = default_sandbox().run(&spec).unwrap_err();
    assert!(matches!(err, SandboxError::BadWorkspace(_)), "got {err:?}");
}

#[cfg(target_os = "macos")]
#[test]
fn the_real_user_home_is_not_readable() {
    let ws = TempWorkspace::new();
    let home = std::env::var("HOME").expect("HOME set");
    let secret = PathBuf::from(&home).join(format!(".whelk-secret-{}", std::process::id()));
    std::fs::write(&secret, "TOP SECRET KEY").unwrap();
    let script = format!("cat {}", secret.display());
    let out = default_sandbox().run(&bash(&ws, &script)).unwrap();
    let _ = std::fs::remove_file(&secret);
    assert!(
        !out.stdout.contains("TOP SECRET"),
        "the sandbox must not read the real user home: {}",
        out.stdout
    );
}

#[cfg(target_os = "macos")]
fn as_work_user(ws: &TempWorkspace, script: &str) -> CommandSpec {
    bash(ws, script)
        .allowlist(
            Allowlist::coding_defaults()
                .allow("/usr/bin/getconf")
                .allow("/usr/bin/id"),
        )
        .work_user(true)
}

#[cfg(target_os = "macos")]
fn has_work_user_entry(path: &std::path::Path) -> bool {
    let out = std::process::Command::new("/bin/ls")
        .arg("-lde")
        .arg(path)
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).contains("user:_whelkwork")
}

#[cfg(target_os = "macos")]
#[test]
fn a_work_command_runs_as_the_work_user_and_leaves_files_the_server_can_remove() {
    if whelk_sandbox::skip_when_nested() || whelk_sandbox::skip_without_work_user() {
        return;
    }
    let ws = TempWorkspace::new();
    std::fs::write(ws.path.join("given.txt"), "from the server").unwrap();
    let out = default_sandbox()
        .run(&as_work_user(
            &ws,
            "id -un; cat given.txt; mkdir -p made/deep && echo work > made/deep/note.txt && echo more >> given.txt",
        ))
        .unwrap();
    assert!(out.success(), "{} {}", out.stdout, out.stderr);
    assert!(out.stdout.starts_with("_whelkwork\n"), "{}", out.stdout);
    assert!(out.stdout.contains("from the server"), "{}", out.stdout);
    assert_eq!(ws.read("made/deep/note.txt").as_deref(), Some("work\n"));
    std::fs::write(ws.path.join("made/deep/note.txt"), "edited by the server").unwrap();
    std::fs::remove_dir_all(ws.path.join("made")).unwrap();
}

#[cfg(target_os = "macos")]
#[test]
fn a_work_command_writes_the_temp_folder_foundation_uses() {
    if whelk_sandbox::skip_when_nested() || whelk_sandbox::skip_without_work_user() {
        return;
    }
    let ws = TempWorkspace::new();
    let out = default_sandbox()
        .run(&as_work_user(
            &ws,
            "f=\"$(getconf DARWIN_USER_TEMP_DIR)whelk-probe-$$\" && echo ok > \"$f\" && cat \"$f\" && rm \"$f\" && echo \"$HOME\" && echo \"$TMPDIR\"",
        ))
        .unwrap();
    assert!(out.success(), "{} {}", out.stdout, out.stderr);
    let lines: Vec<&str> = out.stdout.lines().collect();
    assert_eq!(lines.first(), Some(&"ok"), "{}", out.stdout);
    let operator_home = std::env::var("HOME").unwrap();
    assert_ne!(
        lines.get(1),
        Some(&operator_home.as_str()),
        "{}",
        out.stdout
    );
    assert!(
        lines
            .get(2)
            .is_some_and(|tmp| tmp.starts_with("/private/tmp/")),
        "{}",
        out.stdout
    );
}

#[cfg(target_os = "macos")]
#[test]
fn a_work_command_cannot_read_the_operator_home() {
    if whelk_sandbox::skip_when_nested() || whelk_sandbox::skip_without_work_user() {
        return;
    }
    let ws = TempWorkspace::new();
    let home = std::env::var("HOME").expect("HOME set");
    let secret = PathBuf::from(&home).join(format!(".whelk-work-secret-{}", std::process::id()));
    std::fs::write(&secret, "TOP SECRET KEY").unwrap();
    let out = default_sandbox()
        .run(&as_work_user(&ws, &format!("cat {}", secret.display())))
        .unwrap();
    let _ = std::fs::remove_file(&secret);
    assert!(!out.stdout.contains("TOP SECRET"), "{}", out.stdout);
}

#[cfg(target_os = "macos")]
#[test]
fn a_work_job_and_its_background_child_die_with_the_group() {
    if whelk_sandbox::skip_when_nested() || whelk_sandbox::skip_without_work_user() {
        return;
    }
    let ws = TempWorkspace::new();
    let spec =
        as_work_user(&ws, "sleep 300 & echo started; sleep 300").timeout(Duration::from_secs(600));
    let mut spawned = whelk_sandbox::spawn_logged(&spec).unwrap();
    let pgid = spawned.child.id() as i32;
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while std::fs::read_to_string(&spawned.log).map_or(true, |log| !log.contains("started")) {
        assert!(
            std::time::Instant::now() < deadline,
            "the job never started"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(whelk_sandbox::group_alive(pgid));
    whelk_sandbox::kill_group(pgid);
    let _ = spawned.child.wait();
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while whelk_sandbox::group_alive(pgid) {
        assert!(
            std::time::Instant::now() < deadline,
            "a process of the work job outlived the kill"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    let _ = std::fs::remove_dir_all(&spawned.scratch);
    if let Some(folder) = spawned.log.parent() {
        let _ = std::fs::remove_dir_all(folder);
    }
}

#[cfg(target_os = "macos")]
#[test]
fn revoking_the_workspace_removes_the_work_user_entry() {
    if whelk_sandbox::skip_when_nested() || whelk_sandbox::skip_without_work_user() {
        return;
    }
    let ws = TempWorkspace::new();
    std::fs::write(ws.path.join("kept.txt"), "x").unwrap();
    let out = default_sandbox().run(&as_work_user(&ws, "true")).unwrap();
    assert!(out.success(), "{}", out.stderr);
    assert!(has_work_user_entry(&ws.path));
    assert!(has_work_user_entry(&ws.path.join("kept.txt")));
    whelk_sandbox::revoke_work_user(&ws.path);
    assert!(!has_work_user_entry(&ws.path));
    assert!(!has_work_user_entry(&ws.path.join("kept.txt")));
}

#[cfg(target_os = "macos")]
#[test]
fn each_workspace_has_its_own_home_and_the_shared_home_is_closed() {
    if whelk_sandbox::skip_when_nested() || whelk_sandbox::skip_without_work_user() {
        return;
    }
    let one = TempWorkspace::new();
    let two = TempWorkspace::new();
    let probe = "echo \"$HOME\"; echo planted > \"$HOME/.gitconfig\" && echo own-ok; echo x > \"$HOME/../../.gitconfig\" && echo shared-written; chmod -N given.txt || echo strip-refused";
    std::fs::write(one.path.join("given.txt"), "x").unwrap();
    std::fs::write(two.path.join("given.txt"), "x").unwrap();
    let first = default_sandbox().run(&as_work_user(&one, probe)).unwrap();
    let second = default_sandbox().run(&as_work_user(&two, probe)).unwrap();
    let home_one = first.stdout.lines().next().unwrap_or_default().to_string();
    let home_two = second.stdout.lines().next().unwrap_or_default().to_string();
    assert!(home_one.contains("/sessions/"), "{}", first.stdout);
    assert_ne!(home_one, home_two);
    for out in [&first, &second] {
        assert!(
            out.stdout.contains("own-ok"),
            "{} {}",
            out.stdout,
            out.stderr
        );
        assert!(!out.stdout.contains("shared-written"), "{}", out.stdout);
        assert!(out.stdout.contains("strip-refused"), "{}", out.stdout);
    }
    whelk_sandbox::revoke_work_user(&one.path);
    whelk_sandbox::revoke_work_user(&two.path);
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn a_command_not_marked_for_the_work_user_runs_as_the_server_user() {
    if whelk_sandbox::skip_when_nested() {
        return;
    }
    let ws = TempWorkspace::new();
    let spec = bash(&ws, "id -un").allowlist(Allowlist::coding_defaults().allow("/usr/bin/id"));
    let out = default_sandbox().run(&spec).unwrap();
    let me = std::process::Command::new("/usr/bin/id")
        .arg("-un")
        .output()
        .unwrap();
    assert_eq!(out.stdout, String::from_utf8_lossy(&me.stdout));
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn output_reaches_the_sink_while_the_command_still_runs() {
    if whelk_sandbox::skip_when_nested() {
        return;
    }
    let ws = TempWorkspace::new();
    let marker = ws.path.join("released");
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::<u8>::new()));
    let sink_seen = seen.clone();
    let spec = bash(
        &ws,
        "echo first; echo to-stderr >&2; while [ ! -f released ]; do sleep 0.05; done; echo last",
    )
    .on_output(move |bytes| {
        let mut seen = sink_seen.lock().unwrap();
        seen.extend_from_slice(bytes);
        let text = String::from_utf8_lossy(&seen);
        if text.contains("first") && text.contains("to-stderr") {
            let _ = std::fs::write(&marker, "");
        }
    });
    let out = default_sandbox().run(&spec).unwrap();
    assert!(
        out.success(),
        "the command was not released: {}",
        out.stderr
    );
    assert_eq!(out.stdout, "first\nlast\n");
    let streamed = String::from_utf8(seen.lock().unwrap().clone()).unwrap();
    assert!(streamed.contains("first\n") && streamed.contains("to-stderr\n"));
    assert!(streamed.contains("last\n"), "{streamed}");
}
