use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use landlock::{
    Access, AccessFs, CompatLevel, Compatible, PathBeneath, PathFd, Ruleset, RulesetAttr,
    RulesetCreatedAttr, RulesetStatus, ABI,
};

use crate::exec::run_to_completion;
use crate::{validate, CommandSpec, Egress, Sandbox, SandboxError, SandboxOutput};

pub struct LandlockSandbox;

impl LandlockSandbox {
    pub fn new() -> Self {
        LandlockSandbox
    }
}

impl Default for LandlockSandbox {
    fn default() -> Self {
        Self::new()
    }
}

impl Sandbox for LandlockSandbox {
    fn run(&self, spec: &CommandSpec) -> Result<SandboxOutput, SandboxError> {
        let scratch = crate::make_scratch_dir().map_err(|e| SandboxError::Spawn(e.to_string()))?;
        let policy = crate::linux_notify::NetPolicy::of(spec.egress, spec.loopback);
        let pair = match policy {
            Some(_) => Some(net_socketpair().map_err(|e| SandboxError::Spawn(e.to_string()))?),
            None => None,
        };
        let child_fd = pair.as_ref().map(|(_, child)| child.as_raw_fd());
        let cmd = match self.command_in(spec, Some(&scratch), child_fd) {
            Ok(cmd) => cmd,
            Err(e) => {
                let _ = std::fs::remove_dir_all(&scratch);
                return Err(e);
            }
        };
        let on_spawn: Option<Box<dyn FnOnce(i32) + Send>> = match (pair, policy) {
            (Some((parent, child)), Some(policy)) => Some(Box::new(move |pid| {
                // The forked child inherited its own copy of the sending end.
                drop(child);
                match recv_fd(parent.as_raw_fd()) {
                    Ok(listener) => crate::linux_notify::supervise(listener, policy),
                    // No listener means the filtered syscall would block forever.
                    Err(_) => unsafe {
                        libc::kill(-pid, libc::SIGKILL);
                    },
                }
                drop(parent);
            })),
            _ => None,
        };
        let result = run_to_completion(
            cmd,
            spec.stdin.as_deref(),
            spec.timeout,
            spec.on_output.clone(),
            on_spawn,
        );
        let _ = std::fs::remove_dir_all(&scratch);
        result
    }

    fn command(&self, spec: &CommandSpec) -> Result<Command, SandboxError> {
        self.command_in(spec, None, None)
    }

    fn command_with_scratch(
        &self,
        spec: &CommandSpec,
        scratch: &std::path::Path,
    ) -> Result<Command, SandboxError> {
        self.command_in(spec, Some(scratch), None)
    }
}

impl LandlockSandbox {
    fn command_in(
        &self,
        spec: &CommandSpec,
        scratch: Option<&Path>,
        child_sync_fd: Option<RawFd>,
    ) -> Result<Command, SandboxError> {
        let workspace = validate(spec)?;
        let net = crate::linux_notify::NetPolicy::of(spec.egress, spec.loopback);
        if net.is_some() && child_sync_fd.is_none() {
            return Err(SandboxError::Unsupported(
                "a Work session that reaches the network must run through the sandbox run path, \
                 which holds the egress supervisor"
                    .to_string(),
            ));
        }
        let notify_fd = net.and(child_sync_fd);
        let allowlist: Vec<PathBuf> = spec.allowlist.paths().to_vec();
        let roots: Vec<PathBuf> = spec.read_exec_roots.clone();
        let caches: Vec<PathBuf> = spec.cache_dirs.clone();
        let workspace_exec = spec.allow_workspace_exec;

        let mut cmd = Command::new(&spec.program);
        cmd.args(&spec.args)
            .current_dir(crate::working_dir(spec, &workspace)?)
            .env_clear()
            .env("PATH", crate::sandbox_path(&spec.path_dirs))
            .env("HOME", &workspace)
            .env("TMPDIR", scratch.unwrap_or(&workspace))
            .env("LANG", "en_US.UTF-8");
        for (name, value) in &spec.env {
            if !crate::caller_may_set(name) {
                continue;
            }
            cmd.env(name, value);
        }
        for (name, value) in crate::egress_env(spec.egress, spec.loopback) {
            cmd.env(name, value);
        }
        cmd.env(
            "JAVA_TOOL_OPTIONS",
            crate::java_tool_options(spec, scratch.unwrap_or(&workspace)),
        );

        let ws_for_child = workspace.clone();
        let scratch_for_child = scratch.map(|p| p.to_path_buf());
        let egress = spec.egress;
        unsafe {
            cmd.pre_exec(move || {
                confine(
                    &ws_for_child,
                    scratch_for_child.as_deref(),
                    &allowlist,
                    &roots,
                    &caches,
                    workspace_exec,
                    egress,
                    notify_fd,
                )
            });
        }

        crate::exec::isolate(&mut cmd);
        Ok(cmd)
    }
}

#[allow(clippy::too_many_arguments)]
fn confine(
    workspace: &Path,
    scratch: Option<&Path>,
    allowlist: &[PathBuf],
    roots: &[PathBuf],
    caches: &[PathBuf],
    workspace_exec: bool,
    egress: Egress,
    notify_fd: Option<RawFd>,
) -> io::Result<()> {
    no_new_privs()?;
    apply_landlock(workspace, scratch, allowlist, roots, caches, workspace_exec)
        .map_err(|e| io::Error::other(format!("landlock: {e}")))?;
    if let Some(sync) = notify_fd {
        let listener = crate::linux_notify::install_filter()?;
        send_fd(sync, listener.as_raw_fd())?;
        // The parent holds its own copy through SCM_RIGHTS, so ours can close.
        drop(listener);
    }
    apply_seccomp(egress, notify_fd.is_some())
        .map_err(|e| io::Error::other(format!("seccomp: {e}")))?;
    Ok(())
}

fn no_new_privs() -> io::Result<()> {
    let rc = unsafe { libc::syscall(libc::SYS_prctl, 38, 1, 0, 0, 0) };
    if rc != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

fn apply_landlock(
    workspace: &Path,
    scratch: Option<&Path>,
    allowlist: &[PathBuf],
    roots: &[PathBuf],
    caches: &[PathBuf],
    workspace_exec: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let abi = ABI::V3;
    let read = AccessFs::ReadFile | AccessFs::ReadDir;
    let read_exec = read | AccessFs::Execute;
    let read_write = AccessFs::from_all(abi) & !AccessFs::Execute;

    let mut ruleset = Ruleset::default()
        .set_compatibility(CompatLevel::HardRequirement)
        .handle_access(AccessFs::Truncate)?
        .set_compatibility(CompatLevel::BestEffort)
        .handle_access(AccessFs::from_all(abi))?
        .create()?;

    // Shared libraries are read and mapped, never executed, so the lib dirs
    // are read-only: `ld-linux … /usr/bin/curl` must not be a way to start a
    // program the allowlist did not name. The loaders themselves, and git's
    // helper directory, are the executables that live there.
    for dir in ["/usr/lib", "/usr/lib64", "/lib", "/lib64"] {
        if let Ok(fd) = PathFd::new(dir) {
            ruleset = ruleset.add_rule(PathBeneath::new(fd, read))?;
        }
    }
    for path in [
        "/lib64/ld-linux-x86-64.so.2",
        "/lib/ld-linux-aarch64.so.1",
        "/lib/ld-musl-x86_64.so.1",
        "/lib/ld-musl-aarch64.so.1",
        "/usr/libexec",
        "/usr/lib/git-core",
        "/usr/libexec/git-core",
        // The C compiler's own helper binaries (collect2, cc1) live under the
        // gcc lib dir; a compiled build execs them through `cc`, so they are
        // exec dirs like git-core, not the read-only shared-library case
        // above (WHK-1108).
        "/usr/lib/gcc",
        "/usr/libexec/gcc",
    ] {
        if let Ok(fd) = PathFd::new(path) {
            ruleset = ruleset.add_rule(PathBeneath::new(fd, read_exec))?;
        }
    }
    for dir in [
        "/usr/bin",
        "/bin",
        "/sbin",
        "/usr/sbin",
        "/etc",
        "/usr/share",
    ] {
        if let Ok(fd) = PathFd::new(dir) {
            ruleset = ruleset.add_rule(PathBeneath::new(fd, read))?;
        }
    }
    let dev_rw = AccessFs::ReadFile | AccessFs::WriteFile;
    for (path, access) in [
        ("/dev/null", dev_rw),
        ("/dev/zero", AccessFs::ReadFile.into()),
        ("/dev/full", dev_rw),
        ("/dev/random", AccessFs::ReadFile.into()),
        ("/dev/urandom", AccessFs::ReadFile.into()),
        ("/dev/tty", dev_rw),
    ] {
        if let Ok(fd) = PathFd::new(path) {
            ruleset = ruleset.add_rule(PathBeneath::new(fd, access))?;
        }
    }
    for entry in [
        "/proc/self",
        "/proc/cpuinfo",
        "/proc/meminfo",
        "/proc/stat",
        "/proc/loadavg",
        "/proc/uptime",
        "/proc/version",
        "/proc/sys",
    ] {
        if let Ok(fd) = PathFd::new(entry) {
            ruleset = ruleset.add_rule(PathBeneath::new(fd, read))?;
        }
    }

    // A build or test runs the artifacts it compiled under the workspace, so
    // the workspace gains Execute when the spec asks (WHK-1108).
    let ws_access = if workspace_exec {
        AccessFs::from_all(abi)
    } else {
        read_write
    };
    ruleset = ruleset.add_rule(PathBeneath::new(PathFd::new(workspace)?, ws_access))?;
    if let Some(scratch) = scratch {
        ruleset = ruleset.add_rule(PathBeneath::new(PathFd::new(scratch)?, ws_access))?;
    }
    for cache in caches {
        if let Ok(fd) = PathFd::new(cache) {
            ruleset = ruleset.add_rule(PathBeneath::new(fd, ws_access))?;
        }
    }

    for path in allowlist {
        if let Ok(fd) = PathFd::new(path) {
            ruleset = ruleset.add_rule(PathBeneath::new(fd, read_exec))?;
        }
    }

    // A detected toolchain's install roots: read and exec, never write, so a
    // build under ~/.cargo, ~/.gradle or a mise dir can run its helper binaries
    // and read its support files (WHK-1108).
    for root in roots {
        if let Ok(fd) = PathFd::new(root) {
            ruleset = ruleset.add_rule(PathBeneath::new(fd, read_exec))?;
        }
    }

    let status = ruleset.restrict_self()?;
    if status.ruleset == RulesetStatus::NotEnforced {
        return Err("Landlock is not enforced on this kernel — refusing to run a tool without the filesystem jail".into());
    }
    Ok(())
}

fn apply_seccomp(egress: Egress, notify_network: bool) -> Result<(), seccompiler::Error> {
    use seccompiler::{apply_filter, SeccompAction, SeccompFilter, SeccompRule, TargetArch};
    use std::collections::BTreeMap;

    #[cfg(target_arch = "x86_64")]
    let arch = TargetArch::x86_64;
    #[cfg(target_arch = "aarch64")]
    let arch = TargetArch::aarch64;

    let mut base: Vec<i64> = sys::DENIED.to_vec();
    // When the notify filter governs the network, the socket syscalls must pass
    // this filter so the notification can run; the notify supervisor is the
    // boundary. io_uring stays denied in DENIED, so there is no path around it.
    if egress != Egress::Allowed && !notify_network {
        base.extend_from_slice(sys::DENIED_NETWORK);
    }
    // The notify filter governs connect, bind and sendto. sendmsg and sendmmsg
    // can also send a datagram to an address, and the child uses sendmsg once
    // to hand the listener fd to the supervisor before this filter loads, so
    // they are denied here rather than in the notify filter. A tool reaches the
    // network through the proxy, which it connects to, so it needs neither.
    if notify_network {
        base.extend_from_slice(sys::DENIED_SENDMSG);
    }

    #[cfg_attr(not(target_arch = "x86_64"), allow(unused_mut))]
    let mut denied: Vec<i64> = base.clone();
    #[cfg(target_arch = "x86_64")]
    {
        denied.extend(base.iter().map(|nr| nr | sys::X32_SYSCALL_BIT));
        denied.extend(
            sys::X32_SPECIAL_DENIED
                .iter()
                .map(|nr| nr | sys::X32_SYSCALL_BIT),
        );
    }
    let rules: BTreeMap<i64, Vec<SeccompRule>> =
        denied.iter().map(|nr| (*nr, Vec::new())).collect();

    let filter = SeccompFilter::new(
        rules,
        SeccompAction::Allow,
        SeccompAction::Errno(sys::EPERM),
        arch,
    )?;
    let program: seccompiler::BpfProgram = filter.try_into()?;
    apply_filter(&program)?;
    Ok(())
}

mod sys {
    pub const EPERM: u32 = 1;

    #[cfg(target_arch = "x86_64")]
    pub const X32_SYSCALL_BIT: i64 = 0x4000_0000;

    #[cfg(target_arch = "x86_64")]
    pub const X32_SPECIAL_DENIED: &[i64] = &[521, 528, 539, 540];

    // The classic mount family (mount 165, umount2 166, pivot_root 155) and
    // the new mount API (open_tree 428, move_mount 429, fsopen 430, fsconfig
    // 431, fsmount 432, fspick 433, mount_setattr 442), which a statically
    // linked tool can drive without ever calling mount(2). unshare (272) and
    // setns (308) go with them: a fresh user namespace hands its owner
    // CAP_SYS_ADMIN inside it, which is what the mount denial is for. clone3
    // (435) stays open on purpose: glibc creates every thread through it and
    // falls back to clone only on ENOSYS, and its flags live behind a pointer
    // seccomp cannot read; the namespace flags it could carry are what
    // unshare and setns would have granted, and those are closed.
    #[cfg(target_arch = "x86_64")]
    pub const DENIED: &[i64] = &[
        425, 426, 427, 101, 310, 311, 312, 434, 438, 165, 166, 169, 246, 175, 313, 176, 155, 428,
        429, 430, 431, 432, 433, 442, 272, 308,
    ];

    #[cfg(target_arch = "x86_64")]
    pub const DENIED_NETWORK: &[i64] = &[41, 42, 49];

    // sendmsg (46) and sendmmsg (307): the datagram send paths the notify
    // filter does not take, denied when the notify filter is active.
    #[cfg(target_arch = "x86_64")]
    pub const DENIED_SENDMSG: &[i64] = &[46, 307];

    // The same families on the generic table: the new mount API shares its
    // numbers (428 to 433, 442); unshare is 97 and setns 268.
    #[cfg(target_arch = "aarch64")]
    pub const DENIED: &[i64] = &[
        425, 426, 427, 117, 270, 271, 272, 434, 438, 40, 39, 142, 104, 105, 273, 106, 41, 428, 429,
        430, 431, 432, 433, 442, 97, 268,
    ];

    #[cfg(target_arch = "aarch64")]
    pub const DENIED_NETWORK: &[i64] = &[198, 203, 200];

    // sendmsg (211) and sendmmsg (269) on the generic table.
    #[cfg(target_arch = "aarch64")]
    pub const DENIED_SENDMSG: &[i64] = &[211, 269];
}

/// A connected UNIX socket pair. The parent keeps the first end and reads the
/// listener fd; the child inherits the second and sends it. The parent end is
/// close-on-exec so it does not leak into another spawn; the child end stays
/// inheritable until the fd scrub closes it after the listener is sent.
fn net_socketpair() -> io::Result<(OwnedFd, OwnedFd)> {
    let mut fds = [0 as RawFd; 2];
    let rc = unsafe { libc::socketpair(libc::AF_UNIX, libc::SOCK_STREAM, 0, fds.as_mut_ptr()) };
    if rc != 0 {
        return Err(io::Error::last_os_error());
    }
    unsafe {
        let flags = libc::fcntl(fds[0], libc::F_GETFD);
        if flags >= 0 {
            libc::fcntl(fds[0], libc::F_SETFD, flags | libc::FD_CLOEXEC);
        }
        Ok((OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])))
    }
}

fn send_fd(socket: RawFd, fd: RawFd) -> io::Result<()> {
    let mut byte = [0u8; 1];
    let mut iov = libc::iovec {
        iov_base: byte.as_mut_ptr() as *mut libc::c_void,
        iov_len: 1,
    };
    let mut control = [0u8; 32];
    let mut msg: libc::msghdr = unsafe { std::mem::zeroed() };
    msg.msg_iov = &mut iov;
    msg.msg_iovlen = 1;
    msg.msg_control = control.as_mut_ptr() as *mut libc::c_void;
    msg.msg_controllen = unsafe { libc::CMSG_SPACE(std::mem::size_of::<RawFd>() as u32) } as _;
    unsafe {
        let cmsg = libc::CMSG_FIRSTHDR(&msg);
        (*cmsg).cmsg_level = libc::SOL_SOCKET;
        (*cmsg).cmsg_type = libc::SCM_RIGHTS;
        (*cmsg).cmsg_len = libc::CMSG_LEN(std::mem::size_of::<RawFd>() as u32) as _;
        std::ptr::copy_nonoverlapping(&fd, libc::CMSG_DATA(cmsg) as *mut RawFd, 1);
        if libc::sendmsg(socket, &msg, 0) < 0 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

fn recv_fd(socket: RawFd) -> io::Result<OwnedFd> {
    let mut byte = [0u8; 1];
    let mut iov = libc::iovec {
        iov_base: byte.as_mut_ptr() as *mut libc::c_void,
        iov_len: 1,
    };
    let mut control = [0u8; 32];
    let mut msg: libc::msghdr = unsafe { std::mem::zeroed() };
    msg.msg_iov = &mut iov;
    msg.msg_iovlen = 1;
    msg.msg_control = control.as_mut_ptr() as *mut libc::c_void;
    msg.msg_controllen = control.len() as _;
    unsafe {
        if libc::recvmsg(socket, &mut msg, 0) < 0 {
            return Err(io::Error::last_os_error());
        }
        let cmsg = libc::CMSG_FIRSTHDR(&msg);
        if cmsg.is_null()
            || (*cmsg).cmsg_type != libc::SCM_RIGHTS
            || (*cmsg).cmsg_level != libc::SOL_SOCKET
        {
            return Err(io::Error::other("the child sent no listener fd"));
        }
        let fd = std::ptr::read_unaligned(libc::CMSG_DATA(cmsg) as *const RawFd);
        Ok(OwnedFd::from_raw_fd(fd))
    }
}

#[cfg(test)]
mod filter_tests {
    use super::sys;

    /// The mount API that never calls mount(2), and the namespace calls
    /// that would hand a tool CAP_SYS_ADMIN inside a namespace of its own.
    #[test]
    fn the_new_mount_api_and_the_namespace_calls_are_denied() {
        let wanted: &[i64] = if cfg!(target_arch = "x86_64") {
            &[428, 429, 430, 431, 432, 433, 442, 272, 308]
        } else {
            &[428, 429, 430, 431, 432, 433, 442, 97, 268]
        };
        for nr in wanted {
            assert!(sys::DENIED.contains(nr), "syscall {nr} is not denied");
        }
    }

    /// seccompiler's program checks the audit arch before the number and
    /// kills the process on a mismatch, so an i386 `int 0x80` from a 64-bit
    /// tool never reaches the allow rule. This reads the filter rather than
    /// trapping a real i386 call: the intent is what has to stay true.
    #[test]
    fn a_foreign_arch_syscall_is_killed_rather_than_allowed() {
        use seccompiler::{SeccompAction, SeccompFilter, TargetArch};
        use std::collections::BTreeMap;
        let arch = if cfg!(target_arch = "x86_64") {
            TargetArch::x86_64
        } else {
            TargetArch::aarch64
        };
        let filter = SeccompFilter::new(
            BTreeMap::new(),
            SeccompAction::Allow,
            SeccompAction::Errno(sys::EPERM),
            arch,
        )
        .expect("a filter");
        let program: seccompiler::BpfProgram = filter.try_into().expect("bpf");
        // SECCOMP_RET_KILL_PROCESS is 0x8000_0000: the arch check's action.
        assert!(
            program.iter().any(|insn| insn.k == 0x8000_0000),
            "the filter carries no kill action for a foreign arch"
        );
    }
}
