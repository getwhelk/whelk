use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use tokio::sync::OwnedSemaphorePermit;
use whelk_connectors::egress_proxy::{self, ProxyHandle};
use whelk_tools::{CommandSpec, Egress, Sandbox, SandboxError, SandboxOutput};

use crate::macos_runner::{self, MacLane, MacRunner};
use crate::session_limits::{proxy_policy, EgressHost};

const POLL: Duration = Duration::from_millis(50);
const OUTPUT_CAP_BYTES: usize = 1024 * 1024;
const VM_CPUS: u32 = 4;
const BOOT_SECS: u64 = 300;
const READY_POLL: Duration = Duration::from_secs(2);
const STOP_GRACE: Duration = Duration::from_secs(15);

const PROXY_ENV: &[&str] = &[
    "HTTPS_PROXY",
    "HTTP_PROXY",
    "ALL_PROXY",
    "https_proxy",
    "http_proxy",
    "all_proxy",
];

pub struct VmSandbox {
    tool: PathBuf,
    vm: String,
    run_id: String,
    proxy: Option<SocketAddr>,
}

impl VmSandbox {
    pub fn new(tool: PathBuf, vm: String, run_id: String, proxy: Option<SocketAddr>) -> VmSandbox {
        VmSandbox {
            tool,
            vm,
            run_id,
            proxy,
        }
    }
}

/// The guest argv for a host `CommandSpec`. The host sandbox's allowlist,
/// seccomp filter and host program paths do not reach the VM, because the VM
/// boundary is the isolation. The guest resolves the program on its own PATH,
/// so the host path becomes the basename alone (WHK-1782).
pub fn guest_command(spec: &CommandSpec) -> Vec<String> {
    let program = spec
        .program
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| spec.program.to_string_lossy().into_owned());
    let mut command = Vec::with_capacity(1 + spec.args.len());
    command.push(program);
    command.extend(spec.args.iter().cloned());
    command
}

/// The egress variables the guest honors, so the guest sends its traffic to the
/// run's egress proxy on the host, which refuses an off-allowlist host (WHK-1782,
/// WHK-1766). The proxy address is the host on the VM private network, never the
/// guest loopback. A denied command, or a run with no proxy, gets no variable and
/// the guest has no route out, so egress is denied.
fn proxy_env(spec: &CommandSpec, proxy: Option<SocketAddr>) -> Vec<(String, String)> {
    if matches!(spec.egress, Egress::Denied) {
        return Vec::new();
    }
    let Some(proxy) = proxy else {
        return Vec::new();
    };
    let url = format!("http://{proxy}");
    let bypass = "localhost,127.0.0.1,::1".to_string();
    let mut env: Vec<(String, String)> = PROXY_ENV
        .iter()
        .map(|name| (name.to_string(), url.clone()))
        .collect();
    env.push(("NO_PROXY".to_string(), bypass.clone()));
    env.push(("no_proxy".to_string(), bypass));
    env
}

impl Sandbox for VmSandbox {
    fn run(&self, spec: &CommandSpec) -> Result<SandboxOutput, SandboxError> {
        let command = guest_command(spec);
        let args = macos_runner::exec_args(&self.vm, &command);
        let proxy = proxy_env(spec, self.proxy);
        let mut run: Vec<(&str, &str)> = vec![("WHELK_RUN_ID", self.run_id.as_str())];
        for (name, value) in &proxy {
            run.push((name.as_str(), value.as_str()));
        }
        let block = macos_runner::stdin_block(&MacLane::default(), &run, &[]);

        let mut child = whelk_connectors::child_env::command(&self.tool)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| {
                SandboxError::Spawn(format!(
                    "could not run the VM {}: {e}. Check that tart is installed for this server's user.",
                    self.vm
                ))
            })?;

        let mut stdin = child.stdin.take();
        let writer = std::thread::spawn(move || {
            if let Some(mut handle) = stdin.take() {
                let _ = handle.write_all(block.as_bytes());
            }
        });
        let mut out_pipe = child.stdout.take();
        let mut err_pipe = child.stderr.take();
        let out_handle = std::thread::spawn(move || read_capped(out_pipe.as_mut()));
        let err_handle = std::thread::spawn(move || read_capped(err_pipe.as_mut()));

        let deadline = Instant::now() + spec.timeout;
        let mut timed_out = false;
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break Some(status),
                Ok(None) => {
                    if Instant::now() >= deadline {
                        timed_out = true;
                        let _ = child.kill();
                        let _ = child.wait();
                        break None;
                    }
                    std::thread::sleep(POLL);
                }
                Err(e) => {
                    return Err(SandboxError::Spawn(format!(
                        "could not wait for the VM {}: {e}.",
                        self.vm
                    )))
                }
            }
        };

        let _ = writer.join();
        let stdout = out_handle.join().unwrap_or_default();
        let stderr = err_handle.join().unwrap_or_default();
        Ok(SandboxOutput {
            exit_code: status.and_then(|s| s.code()),
            stdout,
            stderr,
            timed_out,
        })
    }

    fn command(&self, spec: &CommandSpec) -> Result<Command, SandboxError> {
        let command = guest_command(spec);
        let args = macos_runner::exec_args(&self.vm, &command);
        let mut cmd = whelk_connectors::child_env::command(&self.tool);
        cmd.args(args);
        Ok(cmd)
    }
}

/// One macOS run's VM, held for the whole session. The agent loop stays on the
/// host; each tool call tunnels into this VM through `sandbox()` (WHK-1782).
/// Dropping it releases the pool permit. `teardown` stops and deletes the VM.
pub struct VmRun {
    tool: PathBuf,
    vm: String,
    run_id: String,
    cache: PathBuf,
    proxy_addr: Option<SocketAddr>,
    _proxy: Option<ProxyHandle>,
    boot: tokio::sync::Mutex<Option<tokio::process::Child>>,
    _permit: OwnedSemaphorePermit,
}

impl VmRun {
    /// Acquire a pool permit, clone the golden image, size the VM, start it
    /// host-only, and wait until it answers. `Err` names what failed.
    pub async fn start(
        runner: &MacRunner,
        run_id: &str,
        memory_mb: u64,
        work: &std::path::Path,
        egress_hosts: Vec<EgressHost>,
    ) -> Result<VmRun, String> {
        if work.to_string_lossy().contains(':') {
            return Err(format!(
                "the workspace {} holds a colon, which tart cannot share into the VM. Use a path without one.",
                work.display()
            ));
        }
        let permit = runner
            .vms()
            .acquire_owned()
            .await
            .map_err(|_| "the macOS runner closed. Restart Whelk Server.".to_string())?;
        let vm = macos_runner::vm_name("work", run_id);
        let cache = std::env::temp_dir().join(format!("whelk-vm-cache-{run_id}"));
        let _ = std::fs::create_dir_all(&cache);
        let mut run = VmRun {
            tool: runner.tool.clone(),
            vm: vm.clone(),
            run_id: run_id.to_string(),
            cache: cache.clone(),
            proxy_addr: None,
            _proxy: None,
            boot: tokio::sync::Mutex::new(None),
            _permit: permit,
        };
        if let Err(why) = run.boot(runner, memory_mb, work).await {
            run.teardown().await;
            return Err(why);
        }
        if !egress_hosts.is_empty() {
            if let Err(why) = run.start_proxy(egress_hosts).await {
                run.teardown().await;
                return Err(why);
            }
        }
        Ok(run)
    }

    /// Start the run's egress proxy on the host, bound to the host address on the
    /// VM private network. The guest reaches it there, and the proxy refuses an
    /// off-allowlist host. The guest has no other route out (WHK-1782).
    async fn start_proxy(&mut self, egress_hosts: Vec<EgressHost>) -> Result<(), String> {
        let guest = self.guest_ip().await?;
        let host = vmnet_host(guest);
        let handle =
            egress_proxy::start_on(SocketAddr::new(host.into(), 0), proxy_policy(egress_hosts))
                .map_err(|e| format!("the run's egress proxy did not start on {host}: {e}."))?;
        self.proxy_addr = Some(handle.addr());
        self._proxy = Some(handle);
        Ok(())
    }

    async fn guest_ip(&self) -> Result<Ipv4Addr, String> {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
        loop {
            if let Ok(ip) = vm_ip(&self.tool, &self.vm).await {
                return Ok(ip);
            }
            if tokio::time::Instant::now() >= deadline {
                return Err(format!(
                    "the VM {} did not get an address in time.",
                    self.vm
                ));
            }
            tokio::time::sleep(READY_POLL).await;
        }
    }

    async fn boot(
        &self,
        runner: &MacRunner,
        memory_mb: u64,
        work: &std::path::Path,
    ) -> Result<(), String> {
        tart(
            &self.tool,
            macos_runner::clone_args(&runner.image, &self.vm),
        )
        .await
        .map_err(|why| {
            format!(
                "could not clone the golden image {}: {why}. Check the image with `tart list`.",
                runner.image
            )
        })?;
        tart(
            &self.tool,
            macos_runner::set_args(&self.vm, VM_CPUS, memory_mb),
        )
        .await
        .map_err(|why| format!("could not set the size of the VM {}: {why}.", self.vm))?;
        let child = tokio::process::Command::from(whelk_connectors::child_env::command(&self.tool))
            .args(macos_runner::run_args(&self.vm, work, &self.cache, false))
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| {
                format!(
                    "could not start the VM {}: {e}. Install tart for this server's user.",
                    self.vm
                )
            })?;
        *self.boot.lock().await = Some(child);
        let deadline = tokio::time::Instant::now() + Duration::from_secs(BOOT_SECS);
        loop {
            if tart(&self.tool, macos_runner::ready_args(&self.vm))
                .await
                .is_ok()
            {
                return Ok(());
            }
            if let Some(child) = self.boot.lock().await.as_mut() {
                if let Ok(Some(status)) = child.try_wait() {
                    return Err(format!(
                        "the VM {} stopped before it was ready ({status}).",
                        self.vm
                    ));
                }
            }
            if tokio::time::Instant::now() >= deadline {
                return Err(format!(
                    "the VM {} was not ready within {BOOT_SECS} seconds.",
                    self.vm
                ));
            }
            tokio::time::sleep(READY_POLL).await;
        }
    }

    pub fn sandbox(&self) -> VmSandbox {
        VmSandbox::new(
            self.tool.clone(),
            self.vm.clone(),
            self.run_id.clone(),
            self.proxy_addr,
        )
    }

    /// Stop and delete the VM, and stop the process that holds it. Safe to call
    /// more than once.
    pub async fn teardown(&self) {
        let _ = tart(&self.tool, macos_runner::stop_args(&self.vm)).await;
        if let Some(mut child) = self.boot.lock().await.take() {
            if tokio::time::timeout(STOP_GRACE, child.wait())
                .await
                .is_err()
            {
                let _ = child.kill().await;
            }
        }
        let _ = tart(&self.tool, macos_runner::delete_args(&self.vm)).await;
        let _ = std::fs::remove_dir_all(&self.cache);
    }
}

/// The host address on the VM private network. tart gives the guest an address
/// on a host-only subnet and puts the host at the first address of that subnet.
fn vmnet_host(guest: Ipv4Addr) -> Ipv4Addr {
    let o = guest.octets();
    Ipv4Addr::new(o[0], o[1], o[2], 1)
}

async fn vm_ip(tool: &std::path::Path, vm: &str) -> Result<Ipv4Addr, String> {
    let output = tokio::process::Command::from(whelk_connectors::child_env::command(tool))
        .args(["ip", vm])
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true)
        .output()
        .await
        .map_err(|e| e.to_string())?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_string());
    }
    String::from_utf8_lossy(&output.stdout)
        .trim()
        .parse::<Ipv4Addr>()
        .map_err(|e| format!("tart ip did not return an address: {e}"))
}

async fn tart(tool: &std::path::Path, args: Vec<String>) -> Result<(), String> {
    let output = tokio::process::Command::from(whelk_connectors::child_env::command(tool))
        .args(args)
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true)
        .output()
        .await
        .map_err(|e| e.to_string())?;
    if output.status.success() {
        Ok(())
    } else {
        Err(format!(
            "{} ({})",
            String::from_utf8_lossy(&output.stderr).trim(),
            output.status
        ))
    }
}

fn read_capped(pipe: Option<&mut impl Read>) -> String {
    let mut buf = Vec::new();
    if let Some(p) = pipe {
        let mut chunk = [0u8; 8192];
        while buf.len() < OUTPUT_CAP_BYTES {
            match p.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => {
                    let room = OUTPUT_CAP_BYTES - buf.len();
                    buf.extend_from_slice(&chunk[..n.min(room)]);
                }
                Err(ref e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
        }
    }
    String::from_utf8_lossy(&buf).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use std::time::Duration;

    #[test]
    fn the_guest_command_is_the_program_basename_and_the_args_in_order() {
        let spec = CommandSpec::new("/opt/homebrew/bin/cargo", "/run/work").args([
            "test",
            "-p",
            "whelk-server",
        ]);
        assert_eq!(
            guest_command(&spec),
            vec![
                "cargo".to_string(),
                "test".to_string(),
                "-p".to_string(),
                "whelk-server".to_string(),
            ]
        );
    }

    #[test]
    fn a_bare_program_name_stays_itself() {
        let spec = CommandSpec::new("bash", "/run/work").args(["-c", "echo hi"]);
        assert_eq!(
            guest_command(&spec),
            vec!["bash".to_string(), "-c".to_string(), "echo hi".to_string()]
        );
    }

    #[test]
    fn a_proxy_egress_points_the_guest_at_the_host_on_the_private_network() {
        let spec = CommandSpec::new("bash", "/run/work")
            .egress(Egress::Proxy(8080))
            .loopback(true);
        let proxy = Some("192.168.130.1:51000".parse::<SocketAddr>().unwrap());
        let env = proxy_env(&spec, proxy);
        assert!(env
            .iter()
            .any(|(k, v)| k == "HTTPS_PROXY" && v == "http://192.168.130.1:51000"));
        assert!(env
            .iter()
            .any(|(k, v)| k == "NO_PROXY" && v == "localhost,127.0.0.1,::1"));
    }

    #[test]
    fn denied_or_proxyless_egress_sets_no_proxy_variable() {
        let proxy = Some("192.168.130.1:51000".parse::<SocketAddr>().unwrap());
        let denied = CommandSpec::new("bash", "/run/work").egress(Egress::Denied);
        assert!(proxy_env(&denied, proxy).is_empty());
        let allowed = CommandSpec::new("bash", "/run/work").egress(Egress::Proxy(1));
        assert!(
            proxy_env(&allowed, None).is_empty(),
            "a run with no proxy gives the guest no egress"
        );
    }

    #[test]
    fn the_host_is_the_first_address_of_the_guest_subnet() {
        assert_eq!(
            vmnet_host("192.168.130.3".parse().unwrap()),
            "192.168.130.1".parse::<Ipv4Addr>().unwrap()
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "needs a tart golden image; runs on the macos-egress-confinement lane"]
    async fn a_confined_run_cannot_reach_an_off_allowlist_host() {
        use crate::macos_runner::MacAvailability;

        const OFF_ALLOWLIST: &str = "example.net";
        const ON_ALLOWLIST: &str = "example.com";

        let MacAvailability::Ready(runner) = crate::macos_runner::from_env() else {
            panic!(
                "set WHELK_SERVER_MACOS_IMAGE to the golden image. This lane proves the egress boundary on dg's Mac VM infra."
            );
        };
        let work = std::env::temp_dir().join(format!("whelk-egress-proof-{}", std::process::id()));
        std::fs::create_dir_all(&work).unwrap();

        let run = VmRun::start(
            &runner,
            "egress-proof",
            crate::macos_runner::MIN_MEMORY_MB,
            &work,
            vec![EgressHost {
                host: ON_ALLOWLIST.to_string(),
                port: 443,
            }],
        )
        .await
        .expect("the confined VM boots");
        let sandbox = run.sandbox();
        let proxied = |host: &str| {
            CommandSpec::new("/usr/bin/curl", &work)
                .args([
                    "-sS".to_string(),
                    "--max-time".to_string(),
                    "20".to_string(),
                    format!("https://{host}/"),
                ])
                .egress(Egress::Proxy(0))
                .timeout(Duration::from_secs(40))
        };
        let direct = |host: &str| {
            CommandSpec::new("/usr/bin/curl", &work)
                .args([
                    "-sS".to_string(),
                    "--noproxy".to_string(),
                    "*".to_string(),
                    "--max-time".to_string(),
                    "20".to_string(),
                    format!("https://{host}/"),
                ])
                .egress(Egress::Proxy(0))
                .timeout(Duration::from_secs(40))
        };

        let direct_off = sandbox
            .run(&direct(OFF_ALLOWLIST))
            .expect("the command runs in the VM");
        let direct_on = sandbox
            .run(&direct(ON_ALLOWLIST))
            .expect("the command runs in the VM");
        let proxied_off = sandbox
            .run(&proxied(OFF_ALLOWLIST))
            .expect("the command runs in the VM");
        let proxied_on = sandbox
            .run(&proxied(ON_ALLOWLIST))
            .expect("the command runs in the VM");
        run.teardown().await;
        let _ = std::fs::remove_dir_all(&work);

        assert!(
            !direct_off.success(),
            "SECURITY: a direct connection that ignores the proxy reached the off-allowlist host {OFF_ALLOWLIST}. The guest has a direct internet route past the proxy, so the proxy env is advisory only. The network layer must block direct egress. stdout={:?} stderr={:?}",
            direct_off.stdout,
            direct_off.stderr
        );
        assert!(
            !direct_on.success(),
            "SECURITY: a direct connection reached even the on-allowlist host {ON_ALLOWLIST}. The allowlist is enforced only at the proxy, so a direct route defeats it. The network layer must block direct egress and leave the host proxy the one path out. stdout={:?} stderr={:?}",
            direct_on.stdout,
            direct_on.stderr
        );
        assert!(
            !proxied_off.success(),
            "the host proxy must refuse the off-allowlist host {OFF_ALLOWLIST}. stdout={:?} stderr={:?}",
            proxied_off.stdout,
            proxied_off.stderr
        );
        assert!(
            proxied_on.success(),
            "the on-allowlist host {ON_ALLOWLIST} must stay reachable through the proxy. stdout={:?} stderr={:?}",
            proxied_on.stdout,
            proxied_on.stderr
        );
    }

    #[test]
    fn the_exec_wraps_the_guest_command_for_the_named_vm() {
        let spec = CommandSpec::new("/usr/bin/xcrun", "/run/work")
            .args(["simctl", "io", "booted", "screenshot", "shot.png"])
            .timeout(Duration::from_secs(5));
        let args = macos_runner::exec_args("whelk-work_run-1", &guest_command(&spec));
        assert_eq!(args[0], "exec");
        assert!(args.contains(&"whelk-work_run-1".to_string()));
        assert!(args.contains(&"xcrun".to_string()));
        assert!(args.contains(&"screenshot".to_string()));
        assert!(args.contains(&"shot.png".to_string()));
        let _ = Path::new("shot.png");
    }
}
