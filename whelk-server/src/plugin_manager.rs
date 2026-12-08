use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use crate::lock::LockRecover;
use whelk_connectors::egress_proxy::ProxyHandle;
use whelk_connectors::{Connector, ConnectorError};
use whelk_core::connector_egress::ConnectorEgress;
use whelk_core::plugin::{Lifecycle, Placement, Runtime, Transport};

use crate::plugin_install::InstalledManifest;

const START_TIMEOUT: Duration = Duration::from_secs(30);
const PULL_TIMEOUT: Duration = Duration::from_secs(300);
const SERVICE_READY_TIMEOUT: Duration = Duration::from_secs(60);

pub struct Prepared {
    pub connector: Arc<dyn Connector>,
    pub proxy: Option<ProxyHandle>,
    pub shared: bool,
}

struct SharedPlugin {
    connector: Arc<dyn Connector>,
    _proxy: Option<ProxyHandle>,
}

#[derive(Clone, Default)]
pub struct PluginManager {
    shared: Arc<std::sync::Mutex<HashMap<String, SharedPlugin>>>,
    spawning: Arc<std::sync::Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>>,
}

impl PluginManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub async fn ensure_available(
        &self,
        installed: &InstalledManifest,
        workspace_root: &Path,
        env: Vec<(String, String)>,
        bearer: Option<String>,
    ) -> Result<Prepared, ConnectorError> {
        let id = installed.manifest.id.clone();
        match installed.manifest.lifecycle {
            Lifecycle::PerSession => {
                let (connector, proxy) = self.start(installed, workspace_root, env, bearer).await?;
                Ok(Prepared {
                    connector,
                    proxy,
                    shared: false,
                })
            }
            Lifecycle::Shared => {
                let connector = self
                    .ensure_shared(&id, installed, workspace_root, env, bearer)
                    .await?;
                Ok(Prepared {
                    connector,
                    proxy: None,
                    shared: true,
                })
            }
        }
    }

    async fn ensure_shared(
        &self,
        id: &str,
        installed: &InstalledManifest,
        workspace_root: &Path,
        env: Vec<(String, String)>,
        bearer: Option<String>,
    ) -> Result<Arc<dyn Connector>, ConnectorError> {
        if let Some(existing) = self.healthy(id) {
            return Ok(existing);
        }
        let gate = self.gate(id);
        let _guard = gate.lock().await;
        if let Some(existing) = self.healthy(id) {
            return Ok(existing);
        }
        let (connector, proxy) = self.start(installed, workspace_root, env, bearer).await?;
        self.shared.lock_recover().insert(
            id.to_string(),
            SharedPlugin {
                connector: connector.clone(),
                _proxy: proxy,
            },
        );
        Ok(connector)
    }

    async fn start(
        &self,
        installed: &InstalledManifest,
        workspace_root: &Path,
        env: Vec<(String, String)>,
        bearer: Option<String>,
    ) -> Result<(Arc<dyn Connector>, Option<ProxyHandle>), ConnectorError> {
        let id = installed.manifest.id.clone();
        match &installed.manifest.placement {
            Placement::InProcess => Err(ConnectorError::Failed(format!(
                "plugin `{id}` is placed in process, which is for a first-party connector, not a \
                 brought plugin"
            ))),
            Placement::Container => {
                let Some(Runtime::Container { image }) = &installed.manifest.runtime else {
                    return Err(ConnectorError::Failed(format!(
                        "plugin `{id}` is placed container but names no container image"
                    )));
                };
                if !matches!(
                    installed.manifest.transport,
                    Transport::Stdio { .. } | Transport::HttpService { .. }
                ) {
                    return Err(ConnectorError::Failed(format!(
                        "plugin `{id}` on the container tier needs a stdio transport for its MCP \
                         server, or an http_service transport for a service it fronts"
                    )));
                }
                let Some(runtime) = whelk_connectors::container::ContainerRuntime::detect() else {
                    return Err(ConnectorError::Failed(
                        whelk_connectors::container::unavailable_sentence(&id),
                    ));
                };
                match tokio::time::timeout(
                    PULL_TIMEOUT,
                    whelk_connectors::container::pull(runtime, image),
                )
                .await
                {
                    Ok(result) => result?,
                    Err(_) => {
                        return Err(ConnectorError::Failed(format!(
                            "plugin `{id}` did not finish pulling its image within {} seconds",
                            PULL_TIMEOUT.as_secs()
                        )))
                    }
                }
                let name = whelk_connectors::container::container_name(&id);
                match &installed.manifest.transport {
                    Transport::Stdio { command, args, .. } => {
                        self.start_stdio_container(
                            &id,
                            image,
                            command,
                            args,
                            &installed.egress,
                            &env,
                            runtime,
                            name,
                        )
                        .await
                    }
                    Transport::HttpService {
                        container_port,
                        health_path,
                    } => {
                        self.start_http_service_container(
                            &id,
                            image,
                            *container_port,
                            health_path,
                            &installed.manifest.tools,
                            &installed.egress,
                            &env,
                            runtime,
                            name,
                        )
                        .await
                    }
                    _ => Err(ConnectorError::Failed(format!(
                        "plugin `{id}` on the container tier needs a stdio transport for its MCP \
                         server, or an http_service transport for a service it fronts"
                    ))),
                }
            }
            Placement::Remote => {
                let Transport::Remote { url } = &installed.manifest.transport else {
                    return Err(ConnectorError::Failed(format!(
                        "plugin `{id}` is placed remote but names no remote transport"
                    )));
                };
                let connect = whelk_connectors::remote_mcp::RemoteMcpConnector::connect_with_bearer(
                    &id,
                    url,
                    bearer.as_deref(),
                );
                let connector = bounded(&id, connect).await?;
                Ok((Arc::new(connector), None))
            }
            Placement::Sandboxed { .. } => {
                let Transport::Stdio { command, args, .. } = &installed.manifest.transport else {
                    return Err(ConnectorError::Failed(format!(
                        "plugin `{id}` is placed sandboxed but names no stdio transport"
                    )));
                };
                let (egress, proxy) = effective_egress(&id, &installed.egress);
                let mut spawned = whelk_connectors::mcp::McpConnector::sandboxed(
                    command,
                    args,
                    workspace_root,
                    egress,
                    env,
                )?;
                spawned.kill_on_drop(true);
                let connect = whelk_connectors::mcp::McpConnector::connect(&id, true, spawned);
                let connector = bounded(&id, connect).await?;
                Ok((Arc::new(connector), proxy))
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn start_stdio_container(
        &self,
        id: &str,
        image: &str,
        command: &str,
        args: &[String],
        egress: &ConnectorEgress,
        env: &[(String, String)],
        runtime: whelk_connectors::container::ContainerRuntime,
        name: String,
    ) -> Result<(Arc<dyn Connector>, Option<ProxyHandle>), ConnectorError> {
        use whelk_connectors::container::ContainerRuntime;
        let in_container: Vec<String> = if command.trim().is_empty() {
            args.to_vec()
        } else {
            std::iter::once(command.to_string())
                .chain(args.iter().cloned())
                .collect()
        };
        if runtime == ContainerRuntime::Apple {
            // Apple Container isolates the guest from host services, so a
            // declared-egress plugin reaches the internet only through a
            // sidecar proxy that admits the declared hosts.
            if let Some(hosts) = declared_egress_hosts(id, egress) {
                let sidecar_image = crate::egress_sidecar::image(runtime).await?;
                let (proxy_url, sidecar) = match tokio::time::timeout(
                    START_TIMEOUT,
                    whelk_connectors::container::start_sidecar(id, &hosts, &sidecar_image),
                )
                .await
                {
                    Ok(result) => result?,
                    Err(_) => {
                        return Err(ConnectorError::Failed(format!(
                            "plugin `{id}` did not start its egress sidecar within {} seconds",
                            START_TIMEOUT.as_secs()
                        )))
                    }
                };
                let run = whelk_connectors::container::run_command_linked(
                    image,
                    &in_container,
                    sidecar.network(),
                    &proxy_url,
                    env,
                    &name,
                );
                let connect = whelk_connectors::container::ContainerConnector::connect(
                    id,
                    true,
                    runtime,
                    run,
                    name,
                    Some(sidecar),
                );
                let connector = bounded(id, connect).await?;
                return Ok((Arc::new(connector), None));
            }
            let run = whelk_connectors::container::run_command(
                runtime,
                image,
                &in_container,
                whelk_connectors::mcp::Egress::Denied,
                env,
                &name,
            );
            let connect = whelk_connectors::container::ContainerConnector::connect(
                id, true, runtime, run, name, None,
            );
            let connector = bounded(id, connect).await?;
            return Ok((Arc::new(connector), None));
        }
        let (egress_mode, proxy) = effective_egress(id, egress);
        let run = whelk_connectors::container::run_command(
            runtime,
            image,
            &in_container,
            egress_mode,
            env,
            &name,
        );
        let connect = whelk_connectors::container::ContainerConnector::connect(
            id, true, runtime, run, name, None,
        );
        let connector = bounded(id, connect).await?;
        Ok((Arc::new(connector), proxy))
    }

    #[allow(clippy::too_many_arguments)]
    async fn start_http_service_container(
        &self,
        id: &str,
        image: &str,
        container_port: u16,
        health_path: &str,
        tools: &[whelk_core::plugin::ManifestTool],
        egress: &ConnectorEgress,
        env: &[(String, String)],
        runtime: whelk_connectors::container::ContainerRuntime,
        name: String,
    ) -> Result<(Arc<dyn Connector>, Option<ProxyHandle>), ConnectorError> {
        use whelk_connectors::container::{self, ContainerRuntime};
        if !tools.iter().any(|tool| tool.name == "search") {
            return Err(ConnectorError::Failed(format!(
                "plugin `{id}` serves an http service but declares no `search` tool, so this \
                 server has no in-process front for it"
            )));
        }
        let Some(host_port) = free_local_port() else {
            return Err(ConnectorError::Failed(format!(
                "plugin `{id}` could not reserve a local port to publish its service on"
            )));
        };
        let (service, proxy) = if runtime == ContainerRuntime::Apple {
            if let Some(hosts) = declared_egress_hosts(id, egress) {
                let sidecar_image = crate::egress_sidecar::image(runtime).await?;
                let (proxy_url, sidecar) = match tokio::time::timeout(
                    START_TIMEOUT,
                    container::start_sidecar(id, &hosts, &sidecar_image),
                )
                .await
                {
                    Ok(result) => result?,
                    Err(_) => {
                        return Err(ConnectorError::Failed(format!(
                            "plugin `{id}` did not start its egress sidecar within {} seconds",
                            START_TIMEOUT.as_secs()
                        )))
                    }
                };
                let run = container::service_command_linked(
                    image,
                    container_port,
                    host_port,
                    sidecar.network(),
                    &proxy_url,
                    env,
                    &name,
                );
                (
                    container::spawn_service(run, runtime, name, Some(sidecar)).await?,
                    None,
                )
            } else {
                let run = container::service_command(
                    runtime,
                    image,
                    container_port,
                    host_port,
                    whelk_connectors::mcp::Egress::Denied,
                    env,
                    &name,
                );
                (
                    container::spawn_service(run, runtime, name, None).await?,
                    None,
                )
            }
        } else {
            let (egress_mode, proxy) = effective_egress(id, egress);
            let run = container::service_command(
                runtime,
                image,
                container_port,
                host_port,
                egress_mode,
                env,
                &name,
            );
            (
                container::spawn_service(run, runtime, name, None).await?,
                proxy,
            )
        };
        let probe = format!("{}:{host_port}", container::service_host(runtime));
        container::wait_until_ready(&probe, health_path, SERVICE_READY_TIMEOUT).await?;
        let endpoint = container::service_url(runtime, host_port);
        let inner: Arc<dyn Connector> = Arc::new(
            whelk_connectors::searxng::SearxngConnector::with_id(Some(endpoint), id),
        );
        let connector = container::HttpServiceConnector::new(inner, probe, health_path, service);
        Ok((Arc::new(connector), proxy))
    }

    fn healthy(&self, id: &str) -> Option<Arc<dyn Connector>> {
        let mut shared = self.shared.lock_recover();
        match shared.get(id) {
            Some(plugin) if plugin.connector.healthy() => Some(plugin.connector.clone()),
            Some(_) => {
                shared.remove(id);
                None
            }
            None => None,
        }
    }

    fn gate(&self, id: &str) -> Arc<tokio::sync::Mutex<()>> {
        self.spawning
            .lock_recover()
            .entry(id.to_string())
            .or_default()
            .clone()
    }

    pub fn reap(&self) -> Vec<String> {
        let mut shared = self.shared.lock_recover();
        let dead: Vec<String> = shared
            .iter()
            .filter(|(_, plugin)| !plugin.connector.healthy())
            .map(|(id, _)| id.clone())
            .collect();
        for id in &dead {
            shared.remove(id);
        }
        dead
    }
}

fn free_local_port() -> Option<u16> {
    std::net::TcpListener::bind("127.0.0.1:0")
        .ok()?
        .local_addr()
        .ok()
        .map(|addr| addr.port())
}

async fn bounded<C, F>(id: &str, connect: F) -> Result<C, ConnectorError>
where
    F: std::future::Future<Output = Result<C, ConnectorError>>,
{
    match tokio::time::timeout(START_TIMEOUT, connect).await {
        Ok(result) => result,
        Err(_) => Err(ConnectorError::Failed(format!(
            "plugin `{id}` did not finish its startup handshake within {} seconds",
            START_TIMEOUT.as_secs()
        ))),
    }
}

fn declared_egress_hosts(id: &str, egress: &ConnectorEgress) -> Option<Vec<String>> {
    let operator_allows = whelk_connectors::mcp::McpConnector::opened_egress()
        .iter()
        .any(|opened| opened == id);
    if !operator_allows {
        return None;
    }
    match egress {
        ConnectorEgress::Declared { hosts } => {
            let hosts: Vec<String> = hosts
                .iter()
                .filter(|host| !host.trim().is_empty())
                .cloned()
                .collect();
            (!hosts.is_empty()).then_some(hosts)
        }
        _ => None,
    }
}

pub fn effective_egress(
    id: &str,
    egress: &ConnectorEgress,
) -> (
    whelk_connectors::mcp::Egress,
    Option<whelk_connectors::egress_proxy::ProxyHandle>,
) {
    let operator_allows = whelk_connectors::mcp::McpConnector::opened_egress()
        .iter()
        .any(|opened| opened == id);
    effective_egress_with(operator_allows, egress)
}

pub fn effective_egress_with(
    operator_allows: bool,
    egress: &ConnectorEgress,
) -> (
    whelk_connectors::mcp::Egress,
    Option<whelk_connectors::egress_proxy::ProxyHandle>,
) {
    use whelk_connectors::mcp::Egress;
    if !operator_allows {
        return (Egress::Denied, None);
    }
    match egress {
        ConnectorEgress::Declared { hosts } if hosts.iter().any(|host| !host.trim().is_empty()) => {
            let policy = whelk_connectors::egress_guard::HostPolicy::Declared(hosts.clone());
            match whelk_connectors::egress_proxy::start(
                whelk_connectors::egress_proxy::declared_policy(policy),
            ) {
                Ok(handle) => {
                    let port = handle.addr().port();
                    (Egress::Proxy(port), Some(handle))
                }
                Err(why) => {
                    crate::log_error!(
                        "a plugin egress proxy did not start, so its network stays denied: {why}"
                    );
                    (Egress::Denied, None)
                }
            }
        }
        _ => (Egress::Denied, None),
    }
}

#[cfg(test)]
impl PluginManager {
    fn insert_shared_for_test(&self, id: &str, connector: Arc<dyn Connector>) {
        self.shared.lock_recover().insert(
            id.to_string(),
            SharedPlugin {
                connector,
                _proxy: None,
            },
        );
    }

    fn shared_len(&self) -> usize {
        self.shared.lock_recover().len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};
    use whelk_connectors::ConnectorTool;
    use whelk_core::plugin::{ConnectorTier, PluginManifest};

    struct Stub {
        alive: Arc<AtomicBool>,
    }

    fn stub() -> (Arc<dyn Connector>, Arc<AtomicBool>) {
        let alive = Arc::new(AtomicBool::new(true));
        (
            Arc::new(Stub {
                alive: alive.clone(),
            }),
            alive,
        )
    }

    impl Connector for Stub {
        fn id(&self) -> &str {
            "stub"
        }
        fn badged(&self) -> bool {
            true
        }
        fn tools(&self) -> Vec<ConnectorTool> {
            Vec::new()
        }
        fn call(&self, _tool: &str, _args: &serde_json::Value) -> Result<String, ConnectorError> {
            Ok(String::new())
        }
        fn egress(&self) -> whelk_connectors::egress_guard::HostPolicy {
            whelk_connectors::egress_guard::HostPolicy::NoHost
        }
        fn healthy(&self) -> bool {
            self.alive.load(Ordering::SeqCst)
        }
    }

    fn installed(
        placement: Placement,
        transport: Transport,
        lifecycle: Lifecycle,
    ) -> InstalledManifest {
        let manifest = PluginManifest {
            version: whelk_core::plugin::CURRENT_VERSION,
            id: "acme".into(),
            name: "Acme".into(),
            author: None,
            origin: None,
            icon: None,
            transport,
            tools: vec![],
            auth: vec![],
            placement: placement.clone(),
            egress: ConnectorEgress::NoHost,
            lifecycle,
            runtime: None,
            boundary: None,
            fingerprint: None,
            signed_by: None,
            signature: None,
        };
        InstalledManifest {
            manifest,
            tier: ConnectorTier::Unsigned,
            placement,
            egress: ConnectorEgress::NoHost,
        }
    }

    #[tokio::test]
    async fn a_container_plugin_without_an_image_fails_clearly_rather_than_hanging() {
        let manager = PluginManager::new();
        let manifest = installed(
            Placement::Container,
            Transport::InProcess,
            Lifecycle::PerSession,
        );
        let Err(ConnectorError::Failed(sentence)) = manager
            .ensure_available(&manifest, Path::new("."), vec![], None)
            .await
        else {
            panic!("expected a clear failure sentence");
        };
        assert!(sentence.contains("container image"), "{sentence}");
    }

    #[tokio::test]
    #[ignore = "needs Docker or Podman and the mcp/time image; run with --ignored"]
    async fn a_real_container_plugin_starts_and_lists_its_tools_over_stdio() {
        let manager = PluginManager::new();
        let mut manifest = installed(
            Placement::Container,
            Transport::Stdio {
                command: String::new(),
                args: vec![],
                network: false,
            },
            Lifecycle::PerSession,
        );
        manifest.manifest.runtime = Some(Runtime::Container {
            image:
                "mcp/time@sha256:9c46a918633fb474bf8035e3ee90ebac6bcf2b18ccb00679ac4c179cba0ebfcf"
                    .into(),
        });
        let Ok(prepared) = manager
            .ensure_available(&manifest, Path::new("."), vec![], None)
            .await
        else {
            panic!("a real container plugin starts and completes its MCP handshake");
        };
        assert!(prepared.connector.healthy());
        let tools: Vec<String> = prepared
            .connector
            .tools()
            .into_iter()
            .map(|tool| tool.name)
            .collect();
        assert!(
            tools.iter().any(|name| name == "get_current_time"),
            "{tools:?}"
        );
    }

    #[tokio::test]
    #[ignore = "needs Apple Container, the mcp/time image, and the whelk-egress-proxy:dev sidecar image; run with --ignored"]
    async fn a_declared_egress_plugin_runs_through_the_apple_sidecar() {
        std::env::set_var("WHELK_MCP_STDIO_NETWORK", "acme");
        let manager = PluginManager::new();
        let mut manifest = installed(
            Placement::Container,
            Transport::Stdio {
                command: String::new(),
                args: vec![],
                network: false,
            },
            Lifecycle::PerSession,
        );
        manifest.manifest.runtime = Some(Runtime::Container {
            image:
                "mcp/time@sha256:9c46a918633fb474bf8035e3ee90ebac6bcf2b18ccb00679ac4c179cba0ebfcf"
                    .into(),
        });
        manifest.egress = ConnectorEgress::Declared {
            hosts: vec!["example.com".into()],
        };
        let result = manager
            .ensure_available(&manifest, Path::new("."), vec![], None)
            .await;
        std::env::remove_var("WHELK_MCP_STDIO_NETWORK");
        let Ok(prepared) = result else {
            panic!("a declared-egress plugin starts behind the Apple sidecar and handshakes");
        };
        assert!(prepared.connector.healthy());
        let tools: Vec<String> = prepared
            .connector
            .tools()
            .into_iter()
            .map(|tool| tool.name)
            .collect();
        assert!(
            tools.iter().any(|name| name == "get_current_time"),
            "{tools:?}"
        );
    }

    #[tokio::test]
    async fn a_container_plugin_with_an_image_but_no_stdio_transport_fails_clearly() {
        let manager = PluginManager::new();
        let mut manifest = installed(
            Placement::Container,
            Transport::Remote {
                url: "https://acme.example".into(),
            },
            Lifecycle::PerSession,
        );
        manifest.manifest.runtime = Some(Runtime::Container {
            image: "acme@sha256:abc".into(),
        });
        let Err(ConnectorError::Failed(sentence)) = manager
            .ensure_available(&manifest, Path::new("."), vec![], None)
            .await
        else {
            panic!("a container plugin needs a stdio transport for its MCP server");
        };
        assert!(sentence.contains("stdio transport"), "{sentence}");
    }

    #[tokio::test]
    async fn an_http_service_plugin_without_a_search_tool_fails_clearly() {
        let manager = PluginManager::new();
        let mut manifest = installed(
            Placement::Container,
            Transport::HttpService {
                container_port: 8080,
                health_path: "/".into(),
            },
            Lifecycle::Shared,
        );
        manifest.manifest.runtime = Some(Runtime::Container {
            image: format!("searxng/searxng@sha256:{}", "e".repeat(64)),
        });
        let err = manager.start_http_service_container(
            "searxng",
            "searxng/searxng@sha256:e",
            8080,
            "/",
            &manifest.manifest.tools,
            &manifest.egress,
            &[],
            whelk_connectors::container::ContainerRuntime::Docker,
            "whelk-plugin-searxng-test".to_string(),
        );
        let Err(ConnectorError::Failed(sentence)) = err.await else {
            panic!("an http service with no search tool is refused");
        };
        assert!(sentence.contains("no `search` tool"), "{sentence}");
    }

    #[tokio::test]
    #[ignore = "needs Docker or Podman and the searxng/searxng image and network; run with --ignored"]
    async fn a_real_searxng_container_serves_web_search_over_its_published_port() {
        std::env::set_var("WHELK_MCP_STDIO_NETWORK", "searxng");
        let manager = PluginManager::new();
        let mut manifest = installed(
            Placement::Container,
            Transport::HttpService {
                container_port: 8080,
                health_path: "/".into(),
            },
            Lifecycle::Shared,
        );
        manifest.manifest.id = "searxng".into();
        manifest.manifest.tools = vec![whelk_core::plugin::ManifestTool {
            name: "search".into(),
            description: "search".into(),
            reaches_third_party: true,
        }];
        manifest.manifest.runtime = Some(Runtime::Container {
            image:
                "searxng/searxng@sha256:0000000000000000000000000000000000000000000000000000000000000000"
                    .into(),
        });
        manifest.egress = ConnectorEgress::Declared {
            hosts: vec!["duckduckgo.com".into()],
        };
        manifest.manifest.egress = manifest.egress.clone();
        let prepared = manager
            .ensure_available(&manifest, Path::new("."), vec![], None)
            .await
            .expect("searxng container starts and the port is reachable");
        std::env::remove_var("WHELK_MCP_STDIO_NETWORK");
        assert!(prepared.connector.healthy());
        assert!(prepared
            .connector
            .tools()
            .iter()
            .any(|tool| tool.name == "search"));
    }

    #[tokio::test]
    async fn an_in_process_plugin_is_refused_as_a_first_party_connector() {
        let manager = PluginManager::new();
        let manifest = installed(
            Placement::InProcess,
            Transport::InProcess,
            Lifecycle::PerSession,
        );
        assert!(matches!(
            manager
                .ensure_available(&manifest, Path::new("."), vec![], None)
                .await,
            Err(ConnectorError::Failed(_))
        ));
    }

    #[tokio::test]
    async fn a_remote_placement_with_no_remote_transport_is_refused() {
        let manager = PluginManager::new();
        let manifest = installed(
            Placement::Remote,
            Transport::InProcess,
            Lifecycle::PerSession,
        );
        let Err(ConnectorError::Failed(sentence)) = manager
            .ensure_available(&manifest, Path::new("."), vec![], None)
            .await
        else {
            panic!("a remote placement needs a remote transport");
        };
        assert!(sentence.contains("remote"), "{sentence}");
    }

    #[tokio::test(start_paused = true)]
    async fn a_slow_handshake_ends_with_a_clear_sentence_not_a_hang() {
        let why = bounded("acme", async {
            tokio::time::sleep(START_TIMEOUT * 2).await;
            Ok::<(), ConnectorError>(())
        })
        .await
        .expect_err("a slow handshake times out");
        let ConnectorError::Failed(sentence) = why else {
            panic!("expected a clear sentence");
        };
        assert!(sentence.contains("30 seconds"), "{sentence}");
    }

    #[tokio::test]
    async fn a_shared_plugin_is_reused_without_a_second_start() {
        let manager = PluginManager::new();
        let (connector, _alive) = stub();
        manager.insert_shared_for_test("acme", connector);
        let manifest = installed(
            Placement::Container,
            Transport::InProcess,
            Lifecycle::Shared,
        );
        let Ok(prepared) = manager
            .ensure_available(&manifest, Path::new("."), vec![], None)
            .await
        else {
            panic!("the cached shared instance is reused, so the container start never runs");
        };
        assert!(prepared.shared);
        assert!(prepared.proxy.is_none());
    }

    #[tokio::test]
    async fn a_dead_shared_plugin_is_dropped_on_reap_and_on_lookup() {
        let manager = PluginManager::new();
        let (connector, alive) = stub();
        manager.insert_shared_for_test("acme", connector);
        assert_eq!(manager.shared_len(), 1);
        alive.store(false, Ordering::SeqCst);
        assert!(manager.healthy("acme").is_none());
        assert_eq!(manager.shared_len(), 0);
        let (connector, alive) = stub();
        manager.insert_shared_for_test("acme", connector);
        alive.store(false, Ordering::SeqCst);
        assert_eq!(manager.reap(), vec!["acme".to_string()]);
    }

    #[test]
    fn the_operator_switch_and_the_manifest_together_decide_egress() {
        use whelk_connectors::mcp::Egress;
        let declared = ConnectorEgress::Declared {
            hosts: vec!["api.acme.example".into()],
        };
        let (denied, proxy) = effective_egress_with(false, &declared);
        assert_eq!(denied, Egress::Denied);
        assert!(proxy.is_none());
        let (none, proxy) = effective_egress_with(true, &ConnectorEgress::NoHost);
        assert_eq!(none, Egress::Denied);
        assert!(proxy.is_none());
        let (allowed, proxy) = effective_egress_with(true, &declared);
        assert!(proxy.is_some());
        assert!(matches!(allowed, Egress::Proxy(_)));
        let blank = ConnectorEgress::Declared {
            hosts: vec!["   ".into()],
        };
        let (denied, proxy) = effective_egress_with(true, &blank);
        assert_eq!(denied, Egress::Denied);
        assert!(proxy.is_none());
    }
}
