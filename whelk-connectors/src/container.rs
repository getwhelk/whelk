use std::net::ToSocketAddrs;
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use tokio::process::Command;

use whelk_sandbox::Egress;

use crate::{Connector, ConnectorError, ConnectorTool};

const PROXY_HOST: &str = "host.docker.internal";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContainerRuntime {
    Apple,
    Docker,
    Podman,
}

impl ContainerRuntime {
    pub fn detect() -> Option<Self> {
        #[cfg(target_os = "macos")]
        if on_path("container") {
            return Some(ContainerRuntime::Apple);
        }
        if on_path("docker") {
            Some(ContainerRuntime::Docker)
        } else if on_path("podman") {
            Some(ContainerRuntime::Podman)
        } else {
            None
        }
    }

    pub fn program(self) -> &'static str {
        match self {
            ContainerRuntime::Apple => "container",
            ContainerRuntime::Docker => "docker",
            ContainerRuntime::Podman => "podman",
        }
    }

    fn pull_args(self, image: &str) -> Vec<&str> {
        match self {
            ContainerRuntime::Apple => vec!["image", "pull", image],
            ContainerRuntime::Docker | ContainerRuntime::Podman => vec!["pull", image],
        }
    }

    fn load_args(self, tar: &str) -> Vec<&str> {
        match self {
            ContainerRuntime::Apple => vec!["image", "load", "-i", tar],
            ContainerRuntime::Docker | ContainerRuntime::Podman => vec!["load", "-i", tar],
        }
    }

    fn host_reachable(self) -> bool {
        matches!(self, ContainerRuntime::Docker | ContainerRuntime::Podman)
    }
}

fn on_path(program: &str) -> bool {
    let Some(path) = std::env::var_os("PATH") else {
        return false;
    };
    std::env::split_paths(&path).any(|dir| {
        let candidate = dir.join(program);
        std::fs::metadata(&candidate)
            .map(|m| m.is_file())
            .unwrap_or(false)
    })
}

pub fn unavailable_sentence(id: &str) -> String {
    format!(
        "plugin `{id}` needs the container tier, but no container runtime is installed on this \
         server. Install Apple Container on macOS, or Docker or Podman, or run the plugin on \
         another tier."
    )
}

pub fn container_name(id: &str) -> String {
    unique_name("whelk-plugin", id)
}

pub async fn pull(runtime: ContainerRuntime, image: &str) -> Result<(), ConnectorError> {
    let status = Command::new(runtime.program())
        .args(runtime.pull_args(image))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .await
        .map_err(|why| {
            ConnectorError::Failed(format!(
                "could not run `{}` to pull the plugin image `{image}`: {why}",
                runtime.program()
            ))
        })?;
    if status.success() {
        Ok(())
    } else {
        Err(ConnectorError::Failed(format!(
            "`{}` could not pull the plugin image `{image}`. Check the image reference and that \
             this server can reach the registry.",
            runtime.program()
        )))
    }
}

pub fn run_command(
    runtime: ContainerRuntime,
    image: &str,
    args: &[String],
    egress: Egress,
    env: &[(String, String)],
    name: &str,
) -> Command {
    let mut command = Command::new(runtime.program());
    command.arg("run").arg("--rm").arg("-i");
    if matches!(runtime, ContainerRuntime::Docker | ContainerRuntime::Podman) {
        command.arg("--pull").arg("never");
    }
    command.arg("--name").arg(name);
    for flag in network_flags(runtime, egress) {
        command.arg(flag);
    }
    for (key, value) in proxy_env(runtime, egress) {
        command.arg("-e").arg(format!("{key}={value}"));
    }
    for (key, value) in env {
        command.arg("-e").arg(format!("{key}={value}"));
    }
    command.arg(image);
    command.args(args);
    command.kill_on_drop(true);
    command
}

fn network_flags(runtime: ContainerRuntime, egress: Egress) -> Vec<String> {
    match egress {
        Egress::Denied => vec!["--network".to_string(), "none".to_string()],
        Egress::Proxy(_) if runtime.host_reachable() => vec![
            "--add-host".to_string(),
            format!("{PROXY_HOST}:host-gateway"),
        ],
        Egress::Proxy(_) | Egress::Allowed => Vec::new(),
    }
}

fn proxy_env(runtime: ContainerRuntime, egress: Egress) -> Vec<(String, String)> {
    let Egress::Proxy(port) = egress else {
        return Vec::new();
    };
    if !runtime.host_reachable() {
        return Vec::new();
    }
    let url = format!("http://{PROXY_HOST}:{port}");
    ["HTTP_PROXY", "HTTPS_PROXY", "http_proxy", "https_proxy"]
        .iter()
        .map(|key| (key.to_string(), url.clone()))
        .collect()
}

const SIDECAR_PORT: u16 = 8080;
pub const DEFAULT_SIDECAR_IMAGE: &str = "whelk-egress-proxy:dev";
pub const BUNDLED_SIDECAR_IMAGE: &str = "whelk-egress-proxy:release";

pub fn sidecar_image() -> String {
    std::env::var("WHELK_EGRESS_SIDECAR_IMAGE")
        .unwrap_or_else(|_| DEFAULT_SIDECAR_IMAGE.to_string())
}

pub async fn load_image(
    runtime: ContainerRuntime,
    tar: &std::path::Path,
) -> Result<(), ConnectorError> {
    let tar = tar.to_string_lossy();
    let status = Command::new(runtime.program())
        .args(runtime.load_args(&tar))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .await
        .map_err(|why| {
            ConnectorError::Failed(format!(
                "could not run `{}` to load the egress sidecar image from {tar}: {why}",
                runtime.program()
            ))
        })?;
    if status.success() {
        Ok(())
    } else {
        Err(ConnectorError::Failed(format!(
            "`{}` could not load the egress sidecar image from {tar}. The bundled archive may be \
             missing or invalid.",
            runtime.program()
        )))
    }
}

fn unique_name(prefix: &str, id: &str) -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
    let safe: String = id
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    format!("{prefix}-{safe}-{}-{nanos}-{seq}", std::process::id())
}

struct ContainerStop {
    program: &'static str,
    name: String,
}

impl Drop for ContainerStop {
    fn drop(&mut self) {
        let _ = std::process::Command::new(self.program)
            .args(["rm", "-f", &self.name])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    }
}

/// The egress sidecar for the Apple Container backend: a `whelk-egress-proxy`
/// container that sits on both the internet and the plugin's internal link
/// network and admits only the declared hosts. Dropping it removes the sidecar
/// container and the link network.
pub struct Sidecar {
    program: &'static str,
    network: String,
    name: String,
}

impl Sidecar {
    pub fn network(&self) -> &str {
        &self.network
    }
}

impl Drop for Sidecar {
    fn drop(&mut self) {
        let _ = std::process::Command::new(self.program)
            .args(["rm", "-f", &self.name])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        let _ = std::process::Command::new(self.program)
            .args(["network", "delete", &self.network])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    }
}

async fn run_ok(program: &str, args: &[&str]) -> Result<(), ConnectorError> {
    let status = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .await
        .map_err(|why| {
            ConnectorError::Failed(format!(
                "could not run `{program} {}`: {why}",
                args.join(" ")
            ))
        })?;
    if status.success() {
        Ok(())
    } else {
        Err(ConnectorError::Failed(format!(
            "`{program} {}` failed",
            args.join(" ")
        )))
    }
}

fn link_ip_from_inspect(json: &str, network: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(json).ok()?;
    let networks = value
        .as_array()?
        .first()?
        .get("status")?
        .get("networks")?
        .as_array()?;
    for net in networks {
        if net.get("network")?.as_str()? == network {
            let addr = net.get("ipv4Address")?.as_str()?;
            return Some(addr.split('/').next()?.to_string());
        }
    }
    None
}

async fn sidecar_link_ip(
    program: &str,
    name: &str,
    network: &str,
) -> Result<String, ConnectorError> {
    let out = Command::new(program)
        .args(["inspect", name])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .await
        .map_err(|why| {
            ConnectorError::Failed(format!("could not inspect the egress sidecar: {why}"))
        })?;
    let text = String::from_utf8_lossy(&out.stdout);
    link_ip_from_inspect(&text, network).ok_or_else(|| {
        ConnectorError::Failed(
            "the egress sidecar did not report an address on the link network".to_string(),
        )
    })
}

/// Starts the egress sidecar for an Apple Container plugin with declared hosts.
/// Returns the proxy URL the plugin reaches it at, and a guard that tears the
/// sidecar and the link network down when dropped.
pub async fn start_sidecar(
    id: &str,
    hosts: &[String],
    image: &str,
) -> Result<(String, Sidecar), ConnectorError> {
    let program = ContainerRuntime::Apple.program();
    let network = unique_name("whelk-link", id);
    let name = unique_name("whelk-sidecar", id);
    run_ok(program, &["network", "create", "--internal", &network]).await?;
    let guard = Sidecar {
        program,
        network: network.clone(),
        name: name.clone(),
    };
    let port_env = format!("WHELK_EGRESS_PORT={SIDECAR_PORT}");
    let hosts_env = format!("WHELK_EGRESS_HOSTS={}", hosts.join(","));
    run_ok(
        program,
        &[
            "run",
            "-d",
            "--rm",
            "--name",
            &name,
            "--network",
            "default",
            "--network",
            &network,
            "-e",
            &port_env,
            "-e",
            &hosts_env,
            image,
        ],
    )
    .await?;
    let ip = sidecar_link_ip(program, &name, &network).await?;
    Ok((format!("http://{ip}:{SIDECAR_PORT}"), guard))
}

/// The plugin's run command when it reaches the internet only through the
/// sidecar: it joins the internal link network and sends its egress to the
/// sidecar through the standard proxy environment.
pub fn run_command_linked(
    image: &str,
    args: &[String],
    network: &str,
    proxy_url: &str,
    env: &[(String, String)],
    name: &str,
) -> Command {
    let mut command = Command::new(ContainerRuntime::Apple.program());
    command
        .arg("run")
        .arg("--rm")
        .arg("-i")
        .arg("--name")
        .arg(name)
        .arg("--network")
        .arg(network);
    for key in ["HTTP_PROXY", "HTTPS_PROXY", "http_proxy", "https_proxy"] {
        command.arg("-e").arg(format!("{key}={proxy_url}"));
    }
    for (key, value) in env {
        command.arg("-e").arg(format!("{key}={value}"));
    }
    command.arg(image);
    command.args(args);
    command.kill_on_drop(true);
    command
}

pub const APPLE_GATEWAY: &str = "192.168.64.1";

/// The host that reaches a published container port on each runtime. Docker and
/// Podman publish to loopback; Apple Container reaches the guest through its
/// gateway address.
pub fn service_host(runtime: ContainerRuntime) -> &'static str {
    match runtime {
        ContainerRuntime::Apple => APPLE_GATEWAY,
        ContainerRuntime::Docker | ContainerRuntime::Podman => "127.0.0.1",
    }
}

pub fn service_url(runtime: ContainerRuntime, host_port: u16) -> String {
    format!("http://{}:{host_port}", service_host(runtime))
}

/// A long-lived, port-published container that serves HTTP, such as SearXNG.
/// Dropping it removes the container and its egress sidecar, if any.
pub struct ServiceContainer {
    program: &'static str,
    name: String,
    _sidecar: Option<Sidecar>,
}

impl Drop for ServiceContainer {
    fn drop(&mut self) {
        let _ = std::process::Command::new(self.program)
            .args(["rm", "-f", &self.name])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    }
}

/// The run command for a detached, port-published HTTP-service container on a
/// host-reachable runtime (Docker or Podman). Egress to the declared hosts goes
/// through the host proxy, the same wall a stdio container plugin uses.
pub fn service_command(
    runtime: ContainerRuntime,
    image: &str,
    container_port: u16,
    host_port: u16,
    egress: Egress,
    env: &[(String, String)],
    name: &str,
) -> Command {
    let mut command = Command::new(runtime.program());
    command.arg("run").arg("-d").arg("--rm");
    if matches!(runtime, ContainerRuntime::Docker | ContainerRuntime::Podman) {
        command.arg("--pull").arg("never");
    }
    command.arg("--name").arg(name);
    command
        .arg("--publish")
        .arg(format!("127.0.0.1:{host_port}:{container_port}"));
    for flag in network_flags(runtime, egress) {
        command.arg(flag);
    }
    for (key, value) in proxy_env(runtime, egress) {
        command.arg("-e").arg(format!("{key}={value}"));
    }
    for (key, value) in env {
        command.arg("-e").arg(format!("{key}={value}"));
    }
    command.arg(image);
    command
}

/// The run command for a detached, port-published HTTP-service container on
/// Apple Container: it publishes its port for the host and reaches the internet
/// only through the egress sidecar on the link network.
pub fn service_command_linked(
    image: &str,
    container_port: u16,
    host_port: u16,
    network: &str,
    proxy_url: &str,
    env: &[(String, String)],
    name: &str,
) -> Command {
    let mut command = Command::new(ContainerRuntime::Apple.program());
    command
        .arg("run")
        .arg("-d")
        .arg("--rm")
        .arg("--name")
        .arg(name)
        .arg("--publish")
        .arg(format!("127.0.0.1:{host_port}:{container_port}"))
        .arg("--network")
        .arg("default")
        .arg("--network")
        .arg(network);
    for key in ["HTTP_PROXY", "HTTPS_PROXY", "http_proxy", "https_proxy"] {
        command.arg("-e").arg(format!("{key}={proxy_url}"));
    }
    for (key, value) in env {
        command.arg("-e").arg(format!("{key}={value}"));
    }
    command.arg(image);
    command
}

/// Runs a service container to completion of its detached start, and returns a
/// guard that removes it when dropped.
pub async fn spawn_service(
    mut command: Command,
    runtime: ContainerRuntime,
    name: String,
    sidecar: Option<Sidecar>,
) -> Result<ServiceContainer, ConnectorError> {
    let status = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .await
        .map_err(|why| {
            ConnectorError::Failed(format!(
                "could not run `{}` to start the service container `{name}`: {why}",
                runtime.program()
            ))
        })?;
    if !status.success() {
        return Err(ConnectorError::Failed(format!(
            "`{}` could not start the service container `{name}`.",
            runtime.program()
        )));
    }
    Ok(ServiceContainer {
        program: runtime.program(),
        name,
        _sidecar: sidecar,
    })
}

/// Whether the service behind a published port is serving HTTP yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ServiceState {
    /// A GET to the health path returned a 2xx or 3xx status.
    Serving,
    /// The port accepts a connection but did not answer the health path with a
    /// success status. A container can accept TCP before it serves HTTP.
    Open,
    /// Nothing accepts a connection on the port.
    Down,
}

const PROBE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(1);

/// Probes a published service port. It connects, sends an HTTP/1.0 GET to the
/// health path, and reads the status line. A 2xx or 3xx status is `Serving`. A
/// port that accepts the connection but does not answer with a success status
/// is `Open`, which is the boot race this guards. A refused connection is
/// `Down`.
fn probe_service(addr: &str, health_path: &str) -> ServiceState {
    use std::io::{Read, Write};
    let Some(socket) = addr
        .to_socket_addrs()
        .ok()
        .and_then(|mut addrs| addrs.next())
    else {
        return ServiceState::Down;
    };
    let Ok(mut stream) = std::net::TcpStream::connect_timeout(&socket, PROBE_TIMEOUT) else {
        return ServiceState::Down;
    };
    let _ = stream.set_read_timeout(Some(PROBE_TIMEOUT));
    let _ = stream.set_write_timeout(Some(PROBE_TIMEOUT));
    let path = if health_path.starts_with('/') {
        health_path.to_string()
    } else {
        format!("/{health_path}")
    };
    let request = format!("GET {path} HTTP/1.0\r\nHost: {addr}\r\nConnection: close\r\n\r\n");
    if stream.write_all(request.as_bytes()).is_err() {
        return ServiceState::Open;
    }
    let mut head = Vec::new();
    let mut chunk = [0u8; 256];
    loop {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(read) => {
                head.extend_from_slice(&chunk[..read]);
                if head.contains(&b'\n') || head.len() >= 1024 {
                    break;
                }
            }
            Err(_) => break,
        }
    }
    match status_code(&head) {
        Some(code) if (200..400).contains(&code) => ServiceState::Serving,
        _ => ServiceState::Open,
    }
}

/// Reads the numeric status from an HTTP status line like `HTTP/1.1 200 OK`.
fn status_code(head: &[u8]) -> Option<u16> {
    let line = head.split(|byte| *byte == b'\n').next()?;
    let text = std::str::from_utf8(line).ok()?;
    text.split_whitespace().nth(1)?.parse().ok()
}

/// Waits until a GET to the service's health path returns a success status, so
/// the first tool call does not race the container's boot. A port that accepts
/// a connection but does not serve HTTP yet is not ready.
pub async fn wait_until_ready(
    addr: &str,
    health_path: &str,
    timeout: std::time::Duration,
) -> Result<(), ConnectorError> {
    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        let (probe_addr, probe_path) = (addr.to_string(), health_path.to_string());
        let state = tokio::task::spawn_blocking(move || probe_service(&probe_addr, &probe_path))
            .await
            .unwrap_or(ServiceState::Down);
        if state == ServiceState::Serving {
            return Ok(());
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(ConnectorError::Failed(format!(
                "the service container did not serve a success status at {addr}{health_path} \
                 within {} seconds.",
                timeout.as_secs()
            )));
        }
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    }
}

/// Fronts an HTTP-service container with an in-process connector (such as the
/// web search connector pointed at the container's port) and keeps the
/// container alive for as long as the connector lives. healthy() probes the
/// port, so a dead container is reaped.
pub struct HttpServiceConnector {
    inner: std::sync::Arc<dyn Connector>,
    probe: String,
    health_path: String,
    _container: ServiceContainer,
}

impl HttpServiceConnector {
    pub fn new(
        inner: std::sync::Arc<dyn Connector>,
        probe: impl Into<String>,
        health_path: impl Into<String>,
        container: ServiceContainer,
    ) -> Self {
        HttpServiceConnector {
            inner,
            probe: probe.into(),
            health_path: health_path.into(),
            _container: container,
        }
    }
}

impl Connector for HttpServiceConnector {
    fn id(&self) -> &str {
        self.inner.id()
    }
    fn badged(&self) -> bool {
        self.inner.badged()
    }
    fn tools(&self) -> Vec<ConnectorTool> {
        self.inner.tools()
    }
    fn call(&self, tool: &str, args: &serde_json::Value) -> Result<String, ConnectorError> {
        self.inner.call(tool, args)
    }
    fn call_in(
        &self,
        tool: &str,
        args: &serde_json::Value,
        workspace: &std::path::Path,
    ) -> Result<String, ConnectorError> {
        self.inner.call_in(tool, args, workspace)
    }
    fn egress(&self) -> crate::egress_guard::HostPolicy {
        self.inner.egress()
    }
    fn healthy(&self) -> bool {
        probe_service(&self.probe, &self.health_path) != ServiceState::Down
    }
}

pub struct ContainerConnector {
    inner: crate::mcp::McpConnector,
    _stop: ContainerStop,
    _sidecar: Option<Sidecar>,
}

impl ContainerConnector {
    pub async fn connect(
        id: &str,
        badged: bool,
        runtime: ContainerRuntime,
        command: Command,
        name: String,
        sidecar: Option<Sidecar>,
    ) -> Result<Self, ConnectorError> {
        let inner = crate::mcp::McpConnector::connect(id, badged, command).await?;
        Ok(ContainerConnector {
            inner,
            _stop: ContainerStop {
                program: runtime.program(),
                name,
            },
            _sidecar: sidecar,
        })
    }
}

impl Connector for ContainerConnector {
    fn id(&self) -> &str {
        self.inner.id()
    }

    fn badged(&self) -> bool {
        self.inner.badged()
    }

    fn tools(&self) -> Vec<ConnectorTool> {
        self.inner.tools()
    }

    fn call(&self, tool: &str, args: &serde_json::Value) -> Result<String, ConnectorError> {
        self.inner.call(tool, args)
    }

    fn egress(&self) -> crate::egress_guard::HostPolicy {
        self.inner.egress()
    }

    fn healthy(&self) -> bool {
        self.inner.healthy()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rendered(command: &Command) -> Vec<String> {
        let std = command.as_std();
        std::iter::once(std.get_program().to_string_lossy().to_string())
            .chain(std.get_args().map(|a| a.to_string_lossy().to_string()))
            .collect()
    }

    #[test]
    fn a_service_container_publishes_its_port_detached_and_carries_the_proxy_env() {
        let command = service_command(
            ContainerRuntime::Podman,
            "searxng@sha256:abc",
            8080,
            41999,
            Egress::Proxy(8731),
            &[("SEARXNG_SETTINGS".to_string(), "x".to_string())],
            "whelk-plugin-searxng-1",
        );
        let words = rendered(&command);
        assert_eq!(words[0], "podman");
        assert!(words.windows(2).any(|w| w == ["run", "-d"]), "{words:?}");
        assert!(
            words
                .windows(2)
                .any(|w| w == ["--publish", "127.0.0.1:41999:8080"]),
            "{words:?}"
        );
        assert!(
            words
                .iter()
                .any(|w| w == "HTTP_PROXY=http://host.docker.internal:8731"),
            "{words:?}"
        );
        assert!(words.iter().any(|w| w == "SEARXNG_SETTINGS=x"), "{words:?}");
        assert_eq!(words.last().unwrap(), "searxng@sha256:abc");
        assert!(!words.iter().any(|w| w == "-i"), "a service is not stdio");
    }

    #[test]
    fn an_apple_service_container_publishes_and_joins_the_sidecar_link() {
        let command = service_command_linked(
            "searxng@sha256:abc",
            8080,
            42000,
            "whelk-link-searxng-1",
            "http://10.0.0.2:8080",
            &[],
            "whelk-plugin-searxng-1",
        );
        let words = rendered(&command);
        assert_eq!(words[0], "container");
        assert!(
            words
                .windows(2)
                .any(|w| w == ["--publish", "127.0.0.1:42000:8080"]),
            "{words:?}"
        );
        assert!(
            words
                .windows(2)
                .any(|w| w == ["--network", "whelk-link-searxng-1"]),
            "{words:?}"
        );
        assert!(
            words
                .iter()
                .any(|w| w == "HTTPS_PROXY=http://10.0.0.2:8080"),
            "{words:?}"
        );
    }

    #[test]
    fn the_service_host_reaches_loopback_on_docker_and_the_gateway_on_apple() {
        assert_eq!(service_host(ContainerRuntime::Docker), "127.0.0.1");
        assert_eq!(service_host(ContainerRuntime::Podman), "127.0.0.1");
        assert_eq!(service_host(ContainerRuntime::Apple), APPLE_GATEWAY);
        assert_eq!(
            service_url(ContainerRuntime::Podman, 41999),
            "http://127.0.0.1:41999"
        );
    }

    #[test]
    fn the_http_service_connector_delegates_identity_and_probes_the_port_for_health() {
        use std::sync::Arc;
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let inner: Arc<dyn Connector> = Arc::new(crate::searxng::SearxngConnector::with_id(
            Some(format!("http://127.0.0.1:{port}")),
            "searxng",
        ));
        let container = ServiceContainer {
            program: "true",
            name: "whelk-test-noop".to_string(),
            _sidecar: None,
        };
        let connector =
            HttpServiceConnector::new(inner, format!("127.0.0.1:{port}"), "/", container);
        assert_eq!(connector.id(), "searxng", "it serves under the plugin id");
        assert!(connector.tools().iter().any(|tool| tool.name == "search"));
        assert!(
            connector.healthy(),
            "an open port reads healthy; TCP connect is the fallback when it serves no HTTP yet"
        );
        drop(listener);
        let dead = HttpServiceConnector::new(
            Arc::new(crate::searxng::SearxngConnector::new(None)),
            "127.0.0.1:1".to_string(),
            "/",
            ServiceContainer {
                program: "true",
                name: "whelk-test-noop-2".to_string(),
                _sidecar: None,
            },
        );
        assert!(
            !dead.healthy(),
            "a port that nothing accepts on reads unhealthy, so reap drops it"
        );
    }

    #[tokio::test]
    async fn readiness_waits_for_an_http_success_not_a_bare_open_port() {
        use std::io::{Read, Write};

        // A port that accepts a connection but never answers HTTP is the boot
        // race: readiness must not treat it as ready.
        let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let silent_addr = silent.local_addr().unwrap().to_string();
        assert!(
            wait_until_ready(&silent_addr, "/", std::time::Duration::from_millis(400))
                .await
                .is_err(),
            "a port that accepts TCP but serves no HTTP is not ready"
        );

        // A port that answers the health path with a 200 is ready.
        let serving = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let serving_addr = serving.local_addr().unwrap().to_string();
        std::thread::spawn(move || {
            for stream in serving.incoming() {
                let Ok(mut stream) = stream else { break };
                let mut buf = [0u8; 256];
                let _ = stream.read(&mut buf);
                let _ = stream.write_all(b"HTTP/1.0 200 OK\r\nContent-Length: 0\r\n\r\n");
            }
        });
        assert!(
            wait_until_ready(&serving_addr, "/", std::time::Duration::from_secs(3))
                .await
                .is_ok(),
            "a port that serves a 200 at the health path is ready"
        );
    }

    #[test]
    fn a_denied_container_gets_no_network_and_no_proxy_env() {
        let command = run_command(
            ContainerRuntime::Docker,
            "acme@sha256:abc",
            &[],
            Egress::Denied,
            &[],
            "whelk-plugin-acme-1",
        );
        let words = rendered(&command);
        assert_eq!(words[0], "docker");
        assert!(
            words.windows(2).any(|w| w == ["--network", "none"]),
            "{words:?}"
        );
        assert!(
            !words.iter().any(|w| w.starts_with("HTTP_PROXY=")),
            "{words:?}"
        );
        assert_eq!(words.last().unwrap(), "acme@sha256:abc");
    }

    #[test]
    fn a_proxy_container_reaches_the_host_gateway_and_carries_the_proxy_env() {
        let command = run_command(
            ContainerRuntime::Docker,
            "acme@sha256:abc",
            &[],
            Egress::Proxy(8731),
            &[],
            "whelk-plugin-acme-1",
        );
        let words = rendered(&command);
        assert!(
            words
                .windows(2)
                .any(|w| w == ["--add-host", "host.docker.internal:host-gateway"]),
            "{words:?}"
        );
        assert!(
            words.contains(&"HTTP_PROXY=http://host.docker.internal:8731".to_string()),
            "{words:?}"
        );
        assert!(
            words.contains(&"https_proxy=http://host.docker.internal:8731".to_string()),
            "{words:?}"
        );
        assert!(
            !words.windows(2).any(|w| w == ["--network", "none"]),
            "{words:?}"
        );
    }

    #[test]
    fn the_in_container_command_and_env_follow_the_image() {
        let command = run_command(
            ContainerRuntime::Podman,
            "acme@sha256:abc",
            &["serve".to_string(), "--stdio".to_string()],
            Egress::Denied,
            &[("TOKEN".to_string(), "t".to_string())],
            "whelk-plugin-acme-1",
        );
        let words = rendered(&command);
        assert_eq!(words[0], "podman");
        assert!(words.contains(&"-e".to_string()));
        assert!(words.contains(&"TOKEN=t".to_string()), "{words:?}");
        let image_at = words.iter().position(|w| w == "acme@sha256:abc").unwrap();
        assert_eq!(&words[image_at + 1..], &["serve", "--stdio"], "{words:?}");
    }

    #[test]
    fn the_runtime_program_name_matches_the_backend() {
        assert_eq!(ContainerRuntime::Apple.program(), "container");
        assert_eq!(ContainerRuntime::Docker.program(), "docker");
        assert_eq!(ContainerRuntime::Podman.program(), "podman");
    }

    #[test]
    fn apple_container_pulls_with_the_image_subcommand() {
        assert_eq!(
            ContainerRuntime::Apple.pull_args("acme@sha256:abc"),
            vec!["image", "pull", "acme@sha256:abc"]
        );
        assert_eq!(
            ContainerRuntime::Docker.pull_args("acme@sha256:abc"),
            vec!["pull", "acme@sha256:abc"]
        );
    }

    #[test]
    fn apple_container_loads_an_oci_tar_with_the_image_subcommand() {
        assert_eq!(
            ContainerRuntime::Apple.load_args("/tmp/whelk-egress-proxy.tar"),
            vec!["image", "load", "-i", "/tmp/whelk-egress-proxy.tar"]
        );
        assert_eq!(
            ContainerRuntime::Docker.load_args("/tmp/whelk-egress-proxy.tar"),
            vec!["load", "-i", "/tmp/whelk-egress-proxy.tar"]
        );
    }

    #[test]
    fn a_denied_apple_container_gets_no_network_and_no_pull_never() {
        let command = run_command(
            ContainerRuntime::Apple,
            "acme@sha256:abc",
            &[],
            Egress::Denied,
            &[],
            "whelk-plugin-acme-1",
        );
        let words = rendered(&command);
        assert_eq!(words[0], "container");
        assert!(
            words.windows(2).any(|w| w == ["--network", "none"]),
            "{words:?}"
        );
        assert!(!words.contains(&"--pull".to_string()), "{words:?}");
        assert!(
            !words
                .windows(2)
                .any(|w| w == ["--add-host", "host.docker.internal:host-gateway"]),
            "Apple Container cannot reach the host gateway: {words:?}"
        );
    }

    #[test]
    fn the_container_name_is_unique_and_runtime_safe() {
        let one = container_name("acme/web search");
        let two = container_name("acme/web search");
        assert_ne!(one, two);
        assert!(one.starts_with("whelk-plugin-acme-web-search-"), "{one}");
        assert!(
            one.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'),
            "{one}"
        );
    }

    #[test]
    fn the_unavailable_sentence_names_the_runtimes_and_a_way_out() {
        let sentence = unavailable_sentence("acme");
        assert!(sentence.contains("Apple Container"), "{sentence}");
        assert!(sentence.contains("Docker"), "{sentence}");
        assert!(sentence.contains("Podman"), "{sentence}");
        assert!(sentence.contains("another tier"), "{sentence}");
    }

    #[test]
    fn the_sidecar_link_ip_comes_from_the_named_network() {
        let json = r#"[{"id":"x","status":{"networks":[
            {"network":"default","ipv4Address":"192.168.64.9/24"},
            {"network":"whelk-link-acme","ipv4Address":"192.168.129.2/24"}
        ]}}]"#;
        assert_eq!(
            link_ip_from_inspect(json, "whelk-link-acme").as_deref(),
            Some("192.168.129.2")
        );
        assert_eq!(link_ip_from_inspect(json, "missing"), None);
    }

    #[test]
    fn a_linked_plugin_joins_the_link_network_and_sends_egress_to_the_sidecar() {
        let command = run_command_linked(
            "acme@sha256:abc",
            &["serve".to_string()],
            "whelk-link-acme",
            "http://192.168.129.2:8080",
            &[("TOKEN".to_string(), "t".to_string())],
            "whelk-plugin-acme-1",
        );
        let words = rendered(&command);
        assert_eq!(words[0], "container");
        assert!(
            words
                .windows(2)
                .any(|w| w == ["--network", "whelk-link-acme"]),
            "{words:?}"
        );
        assert!(
            words.contains(&"HTTP_PROXY=http://192.168.129.2:8080".to_string()),
            "{words:?}"
        );
        assert!(words.contains(&"TOKEN=t".to_string()), "{words:?}");
        assert!(!words.contains(&"--pull".to_string()), "{words:?}");
        let image_at = words.iter().position(|w| w == "acme@sha256:abc").unwrap();
        assert_eq!(&words[image_at + 1..], &["serve"], "{words:?}");
    }

    #[test]
    fn the_sidecar_image_is_configurable() {
        std::env::remove_var("WHELK_EGRESS_SIDECAR_IMAGE");
        assert_eq!(sidecar_image(), DEFAULT_SIDECAR_IMAGE);
    }
}
