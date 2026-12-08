use std::io::{Read, Write};
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::{OutputSink, SandboxError, SandboxOutput};

const POLL: Duration = Duration::from_millis(20);

pub(crate) fn isolate(cmd: &mut Command) {
    cmd.process_group(0);
    let inherited = open_fds();
    unsafe {
        cmd.pre_exec(move || scrub_fds(&inherited));
    }
}

#[cfg(target_os = "macos")]
pub(crate) fn isolate_in_session(cmd: &mut Command) {
    let inherited = open_fds();
    unsafe {
        cmd.pre_exec(move || {
            if libc::setsid() == -1 {
                return Err(std::io::Error::last_os_error());
            }
            scrub_fds(&inherited)
        });
    }
}

pub(crate) fn run_to_completion(
    mut cmd: Command,
    stdin: Option<&str>,
    timeout: Duration,
    on_output: Option<OutputSink>,
    on_spawn: Option<Box<dyn FnOnce(i32) + Send>>,
) -> Result<SandboxOutput, SandboxError> {
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let mut child = cmd
        .spawn()
        .map_err(|e| SandboxError::Spawn(format!("spawn: {e}")))?;
    let pgid = child.id() as i32;
    if let Some(on_spawn) = on_spawn {
        on_spawn(pgid);
    }

    let mut out_pipe = child.stdout.take();
    let mut err_pipe = child.stderr.take();
    let err_sink = on_output.clone();
    let out_handle = std::thread::spawn(move || read_capped(out_pipe.as_mut(), on_output));
    let err_handle = std::thread::spawn(move || read_capped(err_pipe.as_mut(), err_sink));

    let stdin_owned = stdin.map(str::to_owned);
    let mut in_pipe = child.stdin.take();
    let in_handle = std::thread::spawn(move || {
        if let Some(mut handle) = in_pipe.take() {
            if let Some(input) = stdin_owned {
                let _ = handle.write_all(input.as_bytes());
            }
        }
    });

    let deadline = Instant::now() + timeout;
    let mut timed_out = false;
    let mut reaped_elsewhere = false;
    let exited = loop {
        match peek_exited(pgid) {
            Ok(Peek::Exited) => break true,
            Ok(Peek::Reaped) => {
                reaped_elsewhere = true;
                break true;
            }
            Ok(Peek::Running) => {
                if Instant::now() >= deadline {
                    timed_out = true;
                    break false;
                }
                std::thread::sleep(POLL);
            }
            Err(e) => return Err(SandboxError::Spawn(format!("wait: {e}"))),
        }
    };

    if !reaped_elsewhere {
        kill_group(pgid);
    }
    let status = if reaped_elsewhere {
        None
    } else {
        match child.wait() {
            Ok(s) if exited => Some(s),
            Ok(_) => None,
            Err(e) => return Err(SandboxError::Spawn(format!("wait: {e}"))),
        }
    };

    let _ = in_handle.join();
    let stdout = out_handle.join().unwrap_or_default();
    let stderr = err_handle.join().unwrap_or_default();

    Ok(SandboxOutput {
        exit_code: status.and_then(|s| s.code()),
        stdout,
        stderr,
        timed_out,
    })
}

const SCAN_CEILING: libc::c_int = 65_536;

fn open_fds() -> Vec<libc::c_int> {
    let dir = if cfg!(target_os = "linux") {
        "/proc/self/fd"
    } else {
        "/dev/fd"
    };
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .filter_map(|e| e.ok())
        .filter_map(|e| e.file_name().to_str().and_then(|n| n.parse().ok()))
        .filter(|fd: &libc::c_int| *fd >= SCAN_CEILING)
        .collect()
}

fn scrub_fds(high: &[libc::c_int]) -> std::io::Result<()> {
    #[cfg(target_os = "linux")]
    {
        const CLOSE_RANGE_CLOEXEC: usize = 2;
        let rc = unsafe {
            libc::syscall(
                libc::SYS_close_range,
                3,
                libc::c_uint::MAX,
                CLOSE_RANGE_CLOEXEC,
            )
        };
        if rc == 0 {
            return Ok(());
        }
    }

    unsafe {
        let mut lim: libc::rlimit = std::mem::zeroed();
        let max = if libc::getrlimit(libc::RLIMIT_NOFILE, &mut lim) == 0 && lim.rlim_cur > 3 {
            SCAN_CEILING.min(lim.rlim_cur as libc::c_int)
        } else {
            SCAN_CEILING
        };
        for fd in 3..max {
            set_cloexec(fd);
        }
    }

    for &fd in high {
        set_cloexec(fd);
    }
    Ok(())
}

fn set_cloexec(fd: libc::c_int) {
    unsafe {
        let flags = libc::fcntl(fd, libc::F_GETFD);
        if flags >= 0 {
            libc::fcntl(fd, libc::F_SETFD, flags | libc::FD_CLOEXEC);
        }
    }
}

fn peek_exited(pid: i32) -> std::io::Result<Peek> {
    unsafe {
        let mut info: libc::siginfo_t = std::mem::zeroed();
        let rc = libc::waitid(
            libc::P_PID,
            pid as libc::id_t,
            &mut info,
            libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
        );
        if rc == 0 {
            return Ok(if info.si_signo != 0 {
                Peek::Exited
            } else {
                Peek::Running
            });
        }
        let err = std::io::Error::last_os_error();
        if err.raw_os_error() == Some(libc::ECHILD) {
            Ok(Peek::Reaped)
        } else {
            Err(err)
        }
    }
}

enum Peek {
    Running,
    Exited,
    Reaped,
}

pub fn group_alive(pgid: i32) -> bool {
    if pgid <= 1 {
        return false;
    }
    if unsafe { libc::kill(-pgid, 0) } == 0 {
        return true;
    }
    cfg!(target_os = "macos") && std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
}

pub fn kill_group(pgid: i32) {
    if pgid > 1 {
        #[cfg(target_os = "macos")]
        crate::work_user::kill_group(pgid);
        unsafe {
            libc::kill(-pgid, libc::SIGKILL);
        }
    }
}

/// How much of a command's stdout or stderr is kept. Past this the pipe is
/// left unread, and a command still writing gets SIGPIPE.
pub const OUTPUT_CAP_BYTES: usize = 1024 * 1024;
const READ_CAP: usize = OUTPUT_CAP_BYTES;

fn read_capped(pipe: Option<&mut impl Read>, sink: Option<OutputSink>) -> String {
    let mut buf = Vec::new();
    if let Some(p) = pipe {
        let mut chunk = [0u8; 8192];
        while buf.len() < READ_CAP {
            match p.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => {
                    let room = READ_CAP - buf.len();
                    let kept = &chunk[..n.min(room)];
                    if let Some(sink) = &sink {
                        (sink.0)(kept);
                    }
                    buf.extend_from_slice(kept);
                }
                Err(ref e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
        }
    }
    String::from_utf8_lossy(&buf).into_owned()
}
