//! Selective network for the Linux sandbox through seccomp user notification.
//!
//! The Linux kernel filter matches syscall numbers, not addresses, so the base
//! sandbox can only deny sockets as a whole. A Work session needs to reach the
//! per-session egress proxy on loopback, or the whole of loopback for
//! local_network, and nothing else. This module installs a second seccomp
//! filter that returns a user notification for connect, bind, sendto and
//! sendmsg. The supervisor, which runs outside the sandbox, reads the target
//! address with a TOCTOU-safe recheck and allows only the addresses the policy
//! permits. The process stays in the host network namespace, so a loopback
//! address means this machine's loopback, the same as macOS.

use std::io;
use std::net::IpAddr;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::fs::FileExt;
use std::sync::OnceLock;

use libseccomp::{
    notify_id_valid, ScmpAction, ScmpFilterContext, ScmpNotifReq, ScmpNotifResp,
    ScmpNotifRespFlags, ScmpSyscall,
};

use crate::Egress;

// connect and bind cover TCP and a connected UDP socket; sendto covers an
// unconnected UDP datagram. sendmsg is deliberately not here: the child hands
// the listener fd to the supervisor through sendmsg over a socketpair, and a
// trapped sendmsg with no reader yet would deadlock. The residual sendmsg path
// to an inet address is closed by a second filter after the handoff.
const FILTERED: &[&str] = &["connect", "bind", "sendto"];

/// What the supervisor admits. The process reaches a loopback address only.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NetPolicy {
    /// Only the per-session proxy, on loopback at this port.
    ProxyOnly(u16),
    /// Any loopback address and port (local_network, no proxy).
    LoopbackOnly,
    /// Any loopback address and port (local_network with a proxy; the proxy
    /// port is a loopback port, so loopback already admits it).
    ProxyAndLoopback,
}

impl NetPolicy {
    pub(crate) fn of(egress: Egress, loopback: bool) -> Option<Self> {
        match (egress, loopback) {
            (Egress::Proxy(_), true) => Some(NetPolicy::ProxyAndLoopback),
            (Egress::Proxy(port), false) => Some(NetPolicy::ProxyOnly(port)),
            (_, true) => Some(NetPolicy::LoopbackOnly),
            _ => None,
        }
    }

    fn admits(&self, ip: IpAddr, port: u16) -> bool {
        if !ip.is_loopback() {
            return false;
        }
        match self {
            NetPolicy::ProxyOnly(proxy) => port == *proxy,
            NetPolicy::LoopbackOnly | NetPolicy::ProxyAndLoopback => true,
        }
    }
}

/// Whether this host can enforce a selective-network policy: the kernel grants
/// a seccomp notification listener. Cached, because the arm path asks on every
/// session. A probe that installs a filter would change this thread, so the
/// probe only asks the kernel for the seccomp API level.
pub fn available() -> bool {
    static OK: OnceLock<bool> = OnceLock::new();
    *OK.get_or_init(|| libseccomp::get_api() >= 6)
}

/// Install the notification filter in the calling process and return the
/// listener fd. The caller must hand the fd to the supervisor before it execs,
/// so a filtered syscall has a reader. Runs in the child, before exec.
pub(crate) fn install_filter() -> io::Result<OwnedFd> {
    let mut ctx = ScmpFilterContext::new(ScmpAction::Allow).map_err(wrap)?;
    for name in FILTERED {
        let call = ScmpSyscall::from_name(name).map_err(wrap)?;
        ctx.add_rule(ScmpAction::Notify, call).map_err(wrap)?;
    }
    ctx.load().map_err(wrap)?;
    let raw = ctx.get_notify_fd().map_err(wrap)?;
    // get_notify_fd returns a borrowed descriptor the kernel owns past the
    // context, so duplicate it into an fd this process controls.
    let dup = unsafe { libc::dup(raw) };
    if dup < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(unsafe { OwnedFd::from_raw_fd(dup) })
}

/// Read the notification fd the child sent, and watch it: for each syscall the
/// kernel holds, decide by the policy and answer. The loop ends when the child
/// exits and the kernel closes the listener.
pub(crate) fn supervise(listener: OwnedFd, policy: NetPolicy) {
    std::thread::spawn(move || {
        let fd = listener.as_raw_fd();
        loop {
            let req = match ScmpNotifReq::receive(fd) {
                Ok(req) => req,
                Err(_) => break,
            };
            let allow = decide(&req, policy, fd);
            // Confirm the notification is still the one we read before we answer.
            if notify_id_valid(fd, req.id).is_err() {
                continue;
            }
            let resp = if allow {
                ScmpNotifResp::new(req.id, 0, 0, ScmpNotifRespFlags::CONTINUE.bits())
            } else {
                ScmpNotifResp::new(req.id, 0, -libc::EACCES, 0)
            };
            let _ = resp.respond(fd);
        }
    });
}

fn decide(req: &ScmpNotifReq, policy: NetPolicy, fd: RawFd) -> bool {
    // Read the address from the process that made the syscall. That is
    // req.pid, which may be a descendant of the sandboxed command, such as a
    // shell subshell, so it is not the pid the run path started.
    let mem = match std::fs::File::open(format!("/proc/{}/mem", req.pid)) {
        Ok(mem) => mem,
        Err(_) => return false,
    };
    let (addr_ptr, len_from) = match arg_layout(req.data.syscall) {
        Some(layout) => layout,
        // A syscall we do not read the address of: refuse, to fail closed.
        None => return false,
    };
    let addr_arg = req.data.args[addr_ptr];
    // A send with no address is a connected socket; the connect was filtered.
    if addr_arg == 0 {
        return true;
    }
    let len = match len_from {
        LenFrom::Arg(index) => req.data.args[index] as usize,
        LenFrom::MsgName => {
            // sendmsg: args[1] is a msghdr; read msg_name and msg_namelen.
            let mut header = [0u8; 16];
            if read_child(&mem, req.data.args[1], &mut header, fd, req.id).is_err() {
                return false;
            }
            let name = u64::from_ne_bytes(header[0..8].try_into().unwrap());
            let namelen = u32::from_ne_bytes(header[8..12].try_into().unwrap()) as usize;
            if name == 0 {
                return true;
            }
            return parse_and_admit(&mem, name, namelen, policy, fd, req.id);
        }
    };
    parse_and_admit(&mem, addr_arg, len, policy, fd, req.id)
}

fn parse_and_admit(
    mem: &std::fs::File,
    addr: u64,
    len: usize,
    policy: NetPolicy,
    fd: RawFd,
    id: u64,
) -> bool {
    if !(2..=128).contains(&len) {
        return false;
    }
    let mut buf = [0u8; 128];
    if read_child(mem, addr, &mut buf[..len], fd, id).is_err() {
        return false;
    }
    let family = u16::from_ne_bytes([buf[0], buf[1]]);
    match family as i32 {
        libc::AF_UNIX => true,
        libc::AF_INET if len >= 8 => {
            let port = u16::from_be_bytes([buf[2], buf[3]]);
            let ip = IpAddr::from([buf[4], buf[5], buf[6], buf[7]]);
            policy.admits(ip, port)
        }
        libc::AF_INET6 if len >= 24 => {
            let port = u16::from_be_bytes([buf[2], buf[3]]);
            let mut octets = [0u8; 16];
            octets.copy_from_slice(&buf[8..24]);
            let ip = IpAddr::from(octets);
            policy.admits(ip, port)
        }
        _ => false,
    }
}

/// Read from the child, then confirm the notification is still valid, so the
/// bytes belong to the syscall we are judging and not a reused address.
fn read_child(
    mem: &std::fs::File,
    addr: u64,
    buf: &mut [u8],
    fd: RawFd,
    id: u64,
) -> io::Result<()> {
    mem.read_exact_at(buf, addr)?;
    notify_id_valid(fd, id).map_err(wrap)?;
    Ok(())
}

enum LenFrom {
    Arg(usize),
    MsgName,
}

fn arg_layout(syscall: ScmpSyscall) -> Option<(usize, LenFrom)> {
    let name = |n: &str| ScmpSyscall::from_name(n).ok() == Some(syscall);
    if name("connect") || name("bind") {
        Some((1, LenFrom::Arg(2)))
    } else if name("sendto") {
        Some((4, LenFrom::Arg(5)))
    } else if name("sendmsg") {
        Some((1, LenFrom::MsgName))
    } else {
        None
    }
}

fn wrap<E: std::fmt::Display>(e: E) -> io::Error {
    io::Error::other(e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proxy_only_admits_the_proxy_port_on_loopback_and_nothing_else() {
        let policy = NetPolicy::ProxyOnly(8080);
        assert!(policy.admits(IpAddr::from([127, 0, 0, 1]), 8080));
        assert!(!policy.admits(IpAddr::from([127, 0, 0, 1]), 9090));
        assert!(!policy.admits(IpAddr::from([10, 0, 0, 5]), 8080));
        assert!(!policy.admits(IpAddr::from([1, 1, 1, 1]), 8080));
    }

    #[test]
    fn loopback_admits_any_loopback_port_and_no_public_address() {
        let policy = NetPolicy::LoopbackOnly;
        assert!(policy.admits(IpAddr::from([127, 0, 0, 1]), 1234));
        assert!(policy.admits("::1".parse().unwrap(), 443));
        assert!(!policy.admits(IpAddr::from([192, 168, 1, 2]), 1234));
        assert!(!policy.admits(IpAddr::from([169, 254, 169, 254]), 80));
    }

    #[test]
    fn policy_of_maps_the_egress_and_loopback_flags() {
        assert_eq!(
            NetPolicy::of(Egress::Proxy(42), false),
            Some(NetPolicy::ProxyOnly(42))
        );
        assert_eq!(
            NetPolicy::of(Egress::Proxy(42), true),
            Some(NetPolicy::ProxyAndLoopback)
        );
        assert_eq!(
            NetPolicy::of(Egress::Denied, true),
            Some(NetPolicy::LoopbackOnly)
        );
        assert_eq!(NetPolicy::of(Egress::Denied, false), None);
        assert_eq!(NetPolicy::of(Egress::Allowed, false), None);
    }
}
