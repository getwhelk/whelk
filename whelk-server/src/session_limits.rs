use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Map, Value};
use whelk_connectors::egress_guard::HostPolicy;
use whelk_connectors::egress_proxy::{self, ConnectPolicy, ProxyHandle};
use whelk_connectors::{Connector, ConnectorError, ConnectorTool};

use crate::lock::LockRecover;

pub const SESSION_KEYS: [&str; 19] = [
    "workspace",
    "git",
    "clone",
    "model",
    "model_endpoint",
    "system_prompt",
    "policy",
    "mcp",
    "mcp_servers",
    "mcp_tools",
    "skills",
    "egress_allowlist",
    "max_tool_rounds",
    "workspace_scripts",
    "local_network",
    "agent",
    "allowed_tools",
    "allowed_connectors",
    "platform",
];

pub const MAX_TOOL_TIMEOUT_SECS: u64 = 24 * 60 * 60;

pub fn tool_timeout_ceiling() -> u64 {
    static CEILING: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *CEILING.get_or_init(|| {
        let Ok(raw) = std::env::var("WHELK_TOOL_TIMEOUT_MAX_SECS") else {
            return whelk_tools::DEFAULT_MAX_TIMEOUT_SECS;
        };
        match raw.trim().parse::<u64>() {
            Ok(secs) if (1..=MAX_TOOL_TIMEOUT_SECS).contains(&secs) => secs,
            _ => {
                crate::log_warn!(
                    "WHELK_TOOL_TIMEOUT_MAX_SECS={raw:?} is not a whole number of seconds from 1 to {MAX_TOOL_TIMEOUT_SECS}, so tools keep the default ceiling of {} s.",
                    whelk_tools::DEFAULT_MAX_TIMEOUT_SECS
                );
                whelk_tools::DEFAULT_MAX_TIMEOUT_SECS
            }
        }
    })
}

pub const DEFAULT_TOOL_ROUNDS: usize = 200;
pub const MAX_TOOL_ROUNDS: usize = 1000;

pub const DSH_SESSION_KEYS: [&str; 5] = [
    "workspace",
    "model",
    "model_endpoint",
    "system_prompt",
    "policy",
];

const MCP_KEYS: [&str; 4] = ["url", "token", "name", "expires_in_secs"];
pub const DEFAULT_MCP_TTL_SECS: u64 = 3600;
pub const MAX_MCP_TTL_SECS: u64 = 86_400;
const DEFAULT_MCP_NAME: &str = "mcp";

#[derive(Debug, Default)]
pub struct SessionRequest {
    pub workspace: String,
    pub git: Option<crate::git_workspace::GitSource>,
    pub clone_grant: Option<CloneGrant>,
    pub model: String,
    pub model_endpoint: String,
    pub system_prompt: Option<String>,
    pub policy: Option<String>,
    pub mcp: Option<McpGrant>,
    pub mcp_servers: Vec<String>,
    pub mcp_tools: std::collections::BTreeMap<String, Vec<String>>,
    pub skills: Vec<String>,
    pub egress: Option<Vec<EgressHost>>,
    pub max_tool_rounds: Option<usize>,
    pub workspace_scripts: bool,
    pub local_network: bool,
    pub platform: crate::session::RunPlatform,
    pub agent: Option<String>,
}

pub struct McpGrant {
    pub name: String,
    pub url: String,
    pub token: String,
    pub ttl: Duration,
}

impl std::fmt::Debug for McpGrant {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("McpGrant")
            .field("name", &self.name)
            .field("url", &self.url)
            .field("token", &"<redacted>")
            .field("ttl", &self.ttl)
            .finish()
    }
}

const CLONE_KEYS: [&str; 2] = ["token", "expires_in_secs"];

/// A run-scoped forge credential. The caller mints a short-lived token scoped
/// to the one repository and sends it here. The server uses it only for the
/// clone, holds it in memory, and never writes it to a log or the record.
pub struct CloneGrant {
    pub token: String,
    pub ttl: Duration,
}

impl std::fmt::Debug for CloneGrant {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CloneGrant")
            .field("token", &"<redacted>")
            .field("ttl", &self.ttl)
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EgressHost {
    pub host: String,
    pub port: u16,
}

impl EgressHost {
    pub fn wire(&self) -> String {
        if self.host.contains(':') {
            format!("[{}]:{}", self.host, self.port)
        } else {
            format!("{}:{}", self.host, self.port)
        }
    }
}

pub fn parse_session_request(body: &Value) -> Result<SessionRequest, String> {
    let Some(map) = body.as_object() else {
        return Err(
            "the body of POST /session must be a JSON object. Send {\"workspace\": ..., \"model\": ...}."
                .to_string(),
        );
    };
    refuse_unknown(map, &SESSION_KEYS, "POST /session", "")?;
    Ok(SessionRequest {
        workspace: text(map, "workspace")?.unwrap_or_default(),
        git: map
            .get("git")
            .map(crate::git_workspace::parse)
            .transpose()?,
        model: text(map, "model")?.unwrap_or_default(),
        model_endpoint: text(map, "model_endpoint")?.unwrap_or_default(),
        system_prompt: text(map, "system_prompt")?,
        policy: text(map, "policy")?,
        clone_grant: map.get("clone").map(parse_clone).transpose()?,
        mcp: map.get("mcp").map(parse_mcp).transpose()?,
        mcp_servers: map
            .get("mcp_servers")
            .map(parse_mcp_servers)
            .transpose()?
            .unwrap_or_default(),
        mcp_tools: map
            .get("mcp_tools")
            .map(parse_mcp_tools)
            .transpose()?
            .unwrap_or_default(),
        skills: map
            .get("skills")
            .map(parse_skills)
            .transpose()?
            .unwrap_or_default(),
        egress: map.get("egress_allowlist").map(parse_egress).transpose()?,
        max_tool_rounds: map
            .get("max_tool_rounds")
            .map(parse_tool_rounds)
            .transpose()?,
        local_network: match map.get("local_network") {
            None => false,
            Some(Value::Bool(allowed)) => *allowed,
            Some(_) => {
                return Err(
                    "`local_network` must be true or false. True lets the agent's commands bind and connect on this machine's loopback, such as a test's own fake server."
                        .to_string(),
                )
            }
        },
        workspace_scripts: match map.get("workspace_scripts") {
            None => false,
            Some(Value::Bool(allowed)) => *allowed,
            Some(_) => {
                return Err(
                    "`workspace_scripts` must be true or false. True lets the agent's commands run programs and scripts in the workspace, such as scripts/precheck.sh."
                        .to_string(),
                )
            }
        },
        platform: parse_platform(map.get("platform"))?,
        agent: text(map, "agent")?,
    })
}

pub fn refuse_unavailable_macos(
    platform: crate::session::RunPlatform,
    availability: &crate::macos_runner::MacAvailability,
) -> Result<(), String> {
    if platform == crate::session::RunPlatform::Macos {
        if let crate::macos_runner::MacAvailability::Unavailable(reason) = availability {
            return Err(format!("this server cannot run a macOS session: {reason}"));
        }
    }
    Ok(())
}

fn parse_platform(value: Option<&Value>) -> Result<crate::session::RunPlatform, String> {
    match value {
        None | Some(Value::Null) => Ok(crate::session::RunPlatform::Linux),
        Some(Value::String(name)) => match name.as_str() {
            "linux" => Ok(crate::session::RunPlatform::Linux),
            "macos" => Ok(crate::session::RunPlatform::Macos),
            other => Err(format!(
                "`platform` is {other:?}, which this server does not run. Set `platform` to \"linux\" for a Linux sandbox, or \"macos\" for a macOS VM. Omit it to take \"linux\"."
            )),
        },
        Some(_) => Err(
            "`platform` must be a string. Set it to \"linux\" for a Linux sandbox, or \"macos\" for a macOS VM. Omit it to take \"linux\"."
                .to_string(),
        ),
    }
}

fn parse_tool_rounds(value: &Value) -> Result<usize, String> {
    match value.as_u64() {
        Some(rounds) if (1..=MAX_TOOL_ROUNDS as u64).contains(&rounds) => Ok(rounds as usize),
        _ => Err(format!(
            "`max_tool_rounds` must be a whole number from 1 to {MAX_TOOL_ROUNDS}. Omit it to \
             take the default of {DEFAULT_TOOL_ROUNDS}."
        )),
    }
}

pub fn refuse_unknown_keys(body: &Value, known: &[&str], what: &str) -> Result<(), String> {
    match body.as_object() {
        Some(map) => refuse_unknown(map, known, what, ""),
        None => Err(format!("the body of {what} must be a JSON object.")),
    }
}

fn refuse_unknown(
    map: &Map<String, Value>,
    known: &[&str],
    what: &str,
    prefix: &str,
) -> Result<(), String> {
    let mut unknown: Vec<String> = map
        .keys()
        .filter(|key| !known.contains(&key.as_str()))
        .map(|key| format!("`{prefix}{key}`"))
        .collect();
    if unknown.is_empty() {
        return Ok(());
    }
    unknown.sort();
    let noun = if unknown.len() == 1 { "key" } else { "keys" };
    Err(format!(
        "{what} does not take the {noun} {}. It takes {}. Remove the {noun}: this server \
         refuses a key it would not enforce rather than ignore it.",
        unknown.join(", "),
        known
            .iter()
            .map(|key| format!("`{prefix}{key}`"))
            .collect::<Vec<_>>()
            .join(", ")
    ))
}

fn text(map: &Map<String, Value>, key: &str) -> Result<Option<String>, String> {
    match map.get(key) {
        None => Ok(None),
        Some(Value::String(value)) => Ok(Some(value.clone())),
        Some(_) => Err(format!(
            "`{key}` must be a string. Send it as a JSON string."
        )),
    }
}

fn parse_clone(value: &Value) -> Result<CloneGrant, String> {
    let Some(map) = value.as_object() else {
        return Err("`clone` must be an object: {\"token\": \"...\"}.".to_string());
    };
    refuse_unknown(map, &CLONE_KEYS, "`clone`", "clone.")?;
    let token = text(map, "token")?.unwrap_or_default();
    if token.trim().is_empty() || token.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(
            "`clone.token` must be the forge token alone: not empty, with no spaces or line breaks. \
             Mint a short-lived token scoped to the one repository."
                .to_string(),
        );
    }
    let ttl = match map.get("expires_in_secs") {
        None => DEFAULT_MCP_TTL_SECS,
        Some(value) => value
            .as_u64()
            .filter(|secs| (1..=MAX_MCP_TTL_SECS).contains(secs))
            .ok_or_else(|| {
                format!(
                    "`clone.expires_in_secs` must be a whole number from 1 to {MAX_MCP_TTL_SECS}. \
                     Omit it for {DEFAULT_MCP_TTL_SECS}."
                )
            })?,
    };
    Ok(CloneGrant {
        token,
        ttl: Duration::from_secs(ttl),
    })
}

fn parse_mcp(value: &Value) -> Result<McpGrant, String> {
    let Some(map) = value.as_object() else {
        return Err(
            "`mcp` must be an object: {\"url\": \"https://host/mcp\", \"token\": \"...\"}."
                .to_string(),
        );
    };
    refuse_unknown(map, &MCP_KEYS, "`mcp`", "mcp.")?;
    let url = text(map, "url")?.unwrap_or_default().trim().to_string();
    let parsed: hyper::Uri = url.parse().map_err(|_| {
        "`mcp.url` is not a URL. Name the MCP server's streamable HTTP endpoint, such as \
         https://host/mcp."
            .to_string()
    })?;
    if !matches!(parsed.scheme_str(), Some("http" | "https")) || parsed.host().is_none() {
        return Err(
            "`mcp.url` must be an http or https URL with a host, such as https://host/mcp."
                .to_string(),
        );
    }
    if parsed.authority().is_some_and(|a| a.as_str().contains('@')) {
        return Err(
            "`mcp.url` carries credentials. Send the bearer in `mcp.token`, never in the URL."
                .to_string(),
        );
    }
    let token = text(map, "token")?.unwrap_or_default();
    if token.trim().is_empty() || token.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(
            "`mcp.token` must be the bearer token alone: not empty, with no spaces or line breaks."
                .to_string(),
        );
    }
    let name = text(map, "name")?.unwrap_or_else(|| DEFAULT_MCP_NAME.to_string());
    if !is_connector_name(&name) {
        return Err(format!(
            "`mcp.name` {name:?} must be 1 to 32 lowercase letters, digits and `_`, starting \
             with a letter. The session's tools are named `<name>.<tool>`."
        ));
    }
    if crate::connectors::catalog()
        .iter()
        .any(|entry| entry.id == name)
    {
        return Err(format!(
            "`mcp.name` {name:?} is a connector this server already has. Choose another name."
        ));
    }
    let ttl = match map.get("expires_in_secs") {
        None => DEFAULT_MCP_TTL_SECS,
        Some(value) => value
            .as_u64()
            .filter(|secs| (1..=MAX_MCP_TTL_SECS).contains(secs))
            .ok_or_else(|| {
                format!(
                    "`mcp.expires_in_secs` must be a whole number from 1 to {MAX_MCP_TTL_SECS}. \
                     Omit it for {DEFAULT_MCP_TTL_SECS}."
                )
            })?,
    };
    Ok(McpGrant {
        name,
        url,
        token,
        ttl: Duration::from_secs(ttl),
    })
}

fn parse_mcp_servers(value: &Value) -> Result<Vec<String>, String> {
    let refusal = || {
        "`mcp_servers` must be a list of the names GET /mcp/servers answers, such as \
         [\"scriptorium\"]."
            .to_string()
    };
    let entries = value.as_array().ok_or_else(refusal)?;
    let mut names: Vec<String> = Vec::new();
    for entry in entries {
        let name = entry
            .as_str()
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .ok_or_else(refusal)?;
        if !names.iter().any(|known| known == name) {
            names.push(name.to_string());
        }
    }
    Ok(names)
}

fn parse_skills(value: &Value) -> Result<Vec<String>, String> {
    let refusal = || {
        "`skills` must be a list of the skill ids that GET /skills answers, such as \
         [\"pdf\",\"xlsx\"]."
            .to_string()
    };
    let entries = value.as_array().ok_or_else(refusal)?;
    let mut ids: Vec<String> = Vec::new();
    for entry in entries {
        let id = entry
            .as_str()
            .map(str::trim)
            .filter(|id| !id.is_empty())
            .ok_or_else(refusal)?;
        if !ids.iter().any(|known| known == id) {
            ids.push(id.to_string());
        }
    }
    Ok(ids)
}

fn parse_mcp_tools(
    value: &Value,
) -> Result<std::collections::BTreeMap<String, Vec<String>>, String> {
    let refusal = || {
        "`mcp_tools` must map a granted MCP server's name to the tools the session may use, \
         such as {\"scriptorium\": [\"task_read\", \"task_append\"]}."
            .to_string()
    };
    let entries = value.as_object().ok_or_else(refusal)?;
    let mut lists = std::collections::BTreeMap::new();
    for (name, tools) in entries {
        let mut names: Vec<String> = Vec::new();
        for tool in tools
            .as_array()
            .filter(|t| !t.is_empty())
            .ok_or_else(refusal)?
        {
            let tool = tool
                .as_str()
                .map(str::trim)
                .filter(|tool| !tool.is_empty())
                .ok_or_else(refusal)?;
            if !names.iter().any(|known| known == tool) {
                names.push(tool.to_string());
            }
        }
        lists.insert(name.clone(), names);
    }
    Ok(lists)
}

pub(crate) fn is_connector_name(name: &str) -> bool {
    let mut chars = name.chars();
    name.len() <= 32
        && chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

const REGISTRY_PORT: u16 = 443;

fn registry_alias(name: &str) -> Option<&'static [&'static str]> {
    match name {
        "cargo" | "crates" => Some(&[
            "crates.io",
            "static.crates.io",
            "index.crates.io",
            "github.com",
            "codeload.github.com",
            "raw.githubusercontent.com",
        ]),
        "npm" => Some(&["registry.npmjs.org", "github.com", "codeload.github.com"]),
        "pip" | "pypi" => Some(&["pypi.org", "files.pythonhosted.org"]),
        _ => None,
    }
}

fn push_egress_host(hosts: &mut Vec<EgressHost>, host: EgressHost) {
    if !hosts.contains(&host) {
        hosts.push(host);
    }
}

fn expand_egress_token(raw: &str, hosts: &mut Vec<EgressHost>) -> Result<(), String> {
    if let Some(expanded) = registry_alias(&raw.trim().to_ascii_lowercase()) {
        for host in expanded {
            push_egress_host(
                hosts,
                EgressHost {
                    host: (*host).to_string(),
                    port: REGISTRY_PORT,
                },
            );
        }
        return Ok(());
    }
    push_egress_host(hosts, parse_egress_host(raw)?);
    Ok(())
}

fn parse_egress(value: &Value) -> Result<Vec<EgressHost>, String> {
    let Some(entries) = value.as_array() else {
        return Err(
            "`egress_allowlist` must be a list of host names and registry aliases, such as \
             [\"forge.example.net\", \"mcp.example.net:8443\", \"cargo\"]."
                .to_string(),
        );
    };
    let mut hosts: Vec<EgressHost> = Vec::new();
    for entry in entries {
        let Some(raw) = entry.as_str() else {
            return Err("each `egress_allowlist` entry must be a string.".to_string());
        };
        expand_egress_token(raw, &mut hosts)?;
    }
    Ok(hosts)
}

pub fn parse_work_egress(raw: &str) -> Result<Vec<EgressHost>, String> {
    let mut hosts: Vec<EgressHost> = Vec::new();
    for token in raw
        .split([' ', '\t', '\r', '\n', ','])
        .filter(|token| !token.trim().is_empty())
    {
        expand_egress_token(token, &mut hosts)?;
    }
    Ok(hosts)
}

pub fn merge_egress(
    session: Option<Vec<EgressHost>>,
    work_hosts: Vec<EgressHost>,
) -> Vec<EgressHost> {
    let mut hosts = session.unwrap_or_default();
    for host in work_hosts {
        push_egress_host(&mut hosts, host);
    }
    hosts
}

fn parse_egress_host(raw: &str) -> Result<EgressHost, String> {
    let refuse = |why: &str| {
        format!(
            "`egress_allowlist` entry {raw:?} {why}. Name a host, or a host and a port, such as \
             forge.example.net or forge.example.net:8443."
        )
    };
    let entry = raw.trim();
    if entry.is_empty() {
        return Err(refuse("is empty"));
    }
    if entry.contains("://") || entry.contains(['/', '?', '#', '@', '*']) {
        return Err(refuse(
            "is not a host name: a scheme, a path, credentials and a wildcard are refused",
        ));
    }
    let (host, port) = if let Some(rest) = entry.strip_prefix('[') {
        let (host, tail) = rest
            .split_once(']')
            .ok_or_else(|| refuse("opens an IPv6 bracket and does not close it"))?;
        let port = match tail.strip_prefix(':') {
            Some(port) => port
                .parse()
                .map_err(|_| refuse("has a port that is not a number"))?,
            None if tail.is_empty() => 443,
            None => return Err(refuse("has text after the IPv6 address")),
        };
        (host.to_string(), port)
    } else {
        match entry.rsplit_once(':') {
            Some((host, port)) => (
                host.to_string(),
                port.parse()
                    .map_err(|_| refuse("has a port that is not a number"))?,
            ),
            None => (entry.to_string(), 443),
        }
    };
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    let valid = !host.is_empty()
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | ':'));
    if !valid || port == 0 {
        return Err(refuse("is not a host name and port"));
    }
    Ok(EgressHost { host, port })
}

fn normalize_host(host: &str) -> String {
    host.trim_matches(['[', ']'])
        .trim_end_matches('.')
        .to_ascii_lowercase()
}

fn host_admitted(hosts: &[EgressHost], asked: &str, port: u16) -> bool {
    hosts.iter().any(|h| h.host == asked && h.port == port)
}

fn resolve_admitted(asked: &str, port: u16) -> Result<SocketAddr, String> {
    whelk_connectors::egress_guard::operator_addrs(asked, port)?
        .into_iter()
        .next()
        .ok_or_else(|| format!("`{asked}` did not resolve to an address."))
}

pub fn proxy_policy(hosts: Vec<EgressHost>) -> ConnectPolicy {
    Arc::new(move |host: &str, port: u16| -> Result<SocketAddr, String> {
        let asked = normalize_host(host);
        if !host_admitted(&hosts, &asked, port) {
            let named: Vec<String> = hosts.iter().map(EgressHost::wire).collect();
            return Err(format!(
                "this session may reach {}, and a command asked for `{asked}:{port}`.",
                if named.is_empty() {
                    "no host".to_string()
                } else {
                    named.join(", ")
                }
            ));
        }
        resolve_admitted(&asked, port)
    })
}

/// What the person answered when the proxy asked to reach a third-party host.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EgressDecision {
    Allow,
    Deny,
}

/// Raises the in-the-moment approval for a third-party host and blocks for the
/// answer. whelk-server supplies it; it emits a `PermissionRequest` on the
/// session and waits on the reply (`crate::session::egress_ask`).
pub type EgressAsk = Arc<dyn Fn(&str, u16) -> EgressDecision + Send + Sync>;

/// The egress policy that makes an un-approved third-party host an approval,
/// not a refusal (WHK-1689). The pre-approved allowlist is the convenience that
/// skips the ask; the metadata and unroutable addresses stay a hard refusal and
/// never reach the person.
pub fn asking_proxy_policy(hosts: Arc<Mutex<Vec<EgressHost>>>, ask: EgressAsk) -> ConnectPolicy {
    Arc::new(move |host: &str, port: u16| -> Result<SocketAddr, String> {
        let asked = normalize_host(host);
        if host_admitted(&hosts.lock_recover(), &asked, port) {
            return resolve_admitted(&asked, port);
        }
        let addrs = whelk_connectors::egress_guard::operator_addrs(&asked, port)?;
        let has_third_party = addrs
            .iter()
            .any(|sa| !whelk_connectors::egress_guard::is_operator_local(sa.ip()));
        if !has_third_party {
            return addrs
                .into_iter()
                .next()
                .ok_or_else(|| format!("`{asked}` did not resolve to an address."));
        }
        match ask(&asked, port) {
            EgressDecision::Allow => addrs
                .into_iter()
                .find(|sa| !whelk_connectors::egress_guard::is_operator_local(sa.ip()))
                .ok_or_else(|| format!("`{asked}` did not resolve to a reachable address.")),
            EgressDecision::Deny => Err(format!(
                "the agent did not get permission to reach `{asked}:{port}`."
            )),
        }
    })
}

pub struct SessionEgress {
    hosts: Arc<Mutex<Vec<EgressHost>>>,
    proxy: ProxyHandle,
}

impl SessionEgress {
    pub fn start(hosts: Vec<EgressHost>) -> Result<Self, String> {
        let proxy = egress_proxy::start(proxy_policy(hosts.clone())).map_err(|err| {
            format!("the session's egress proxy did not start: {err}. Try again, or omit egress_allowlist to run with egress denied.")
        })?;
        Ok(Self {
            hosts: Arc::new(Mutex::new(hosts)),
            proxy,
        })
    }

    pub fn start_asking(
        hosts: Arc<Mutex<Vec<EgressHost>>>,
        ask: EgressAsk,
    ) -> Result<Self, String> {
        let proxy = egress_proxy::start(asking_proxy_policy(hosts.clone(), ask)).map_err(|err| {
            format!("the session's egress proxy did not start: {err}. Try again to run the Work session.")
        })?;
        Ok(Self { hosts, proxy })
    }

    pub fn hosts_snapshot(&self) -> Vec<EgressHost> {
        self.hosts.lock_recover().clone()
    }

    pub fn sandbox_egress(&self) -> whelk_connectors::mcp::Egress {
        whelk_connectors::mcp::Egress::Proxy(self.proxy.addr().port())
    }
}

pub struct SessionMcp {
    name: String,
    inner: Arc<dyn Connector>,
    expires_at: Option<Instant>,
    only: Option<std::collections::BTreeSet<String>>,
}

impl SessionMcp {
    pub fn new(name: String, inner: Arc<dyn Connector>, ttl: Duration) -> Self {
        Self {
            name,
            inner,
            expires_at: Some(Instant::now() + ttl),
            only: None,
        }
    }

    pub fn lasting(name: String, inner: Arc<dyn Connector>) -> Self {
        Self {
            name,
            inner,
            expires_at: None,
            only: None,
        }
    }

    pub fn limited_to(mut self, tools: &[String]) -> Result<Self, String> {
        let offered: Vec<String> = self.inner.tools().into_iter().map(|t| t.name).collect();
        let unknown: Vec<&str> = tools
            .iter()
            .filter(|tool| !offered.contains(tool))
            .map(String::as_str)
            .collect();
        if !unknown.is_empty() {
            return Err(format!(
                "`mcp_tools` names {} for `{}`, which that server does not offer. It offers {}. \
                 Name only tools from that list.",
                unknown.join(", "),
                self.name,
                offered.join(", ")
            ));
        }
        self.only = Some(tools.iter().cloned().collect());
        Ok(self)
    }

    fn allows(&self, tool: &str) -> bool {
        self.only.as_ref().is_none_or(|only| only.contains(tool))
    }

    fn outside_the_list(&self, tool: &str) -> ConnectorError {
        ConnectorError::Failed(format!(
            "`{}.{tool}` is not one of the tools this session took from `{}`. Create a session \
             whose `mcp_tools` names it.",
            self.name, self.name
        ))
    }

    pub async fn connect(grant: &McpGrant, head_timeout: Duration) -> Result<Self, String> {
        let connector = whelk_connectors::remote_mcp::RemoteMcpConnector::connect_waiting(
            grant.name.clone(),
            &grant.url,
            Some(&grant.token),
            head_timeout,
        )
        .await
        .map_err(|err| {
            format!(
                "the MCP server at {} did not accept the session's grant: {}. Check the URL and \
                 that the token is live, then create the session again.",
                grant.url,
                scrub(&err.to_string(), &grant.token)
            )
        })?;
        Ok(Self::new(
            grant.name.clone(),
            Arc::new(connector),
            grant.ttl,
        ))
    }

    pub fn expired(&self) -> bool {
        self.expires_at.is_some_and(|at| Instant::now() >= at)
    }

    fn refusal(&self) -> ConnectorError {
        ConnectorError::Failed(format!(
            "the session's MCP grant `{}` has expired, so its tools are gone. Create a new \
             session with a fresh token.",
            self.name
        ))
    }
}

fn scrub(text: &str, secret: &str) -> String {
    if secret.is_empty() {
        text.to_string()
    } else {
        text.replace(secret, "<redacted>")
    }
}

impl Connector for SessionMcp {
    fn id(&self) -> &str {
        &self.name
    }

    fn badged(&self) -> bool {
        self.inner.badged()
    }

    fn tools(&self) -> Vec<ConnectorTool> {
        if self.expired() {
            Vec::new()
        } else {
            self.inner
                .tools()
                .into_iter()
                .filter(|tool| self.allows(&tool.name))
                .collect()
        }
    }

    fn call(&self, tool: &str, args: &Value) -> Result<String, ConnectorError> {
        if self.expired() {
            return Err(self.refusal());
        }
        if !self.allows(tool) {
            return Err(self.outside_the_list(tool));
        }
        self.inner.call(tool, args)
    }

    fn call_in(
        &self,
        tool: &str,
        args: &Value,
        workspace: &std::path::Path,
    ) -> Result<String, ConnectorError> {
        if self.expired() {
            return Err(self.refusal());
        }
        if !self.allows(tool) {
            return Err(self.outside_the_list(tool));
        }
        self.inner.call_in(tool, args, workspace)
    }

    fn egress(&self) -> HostPolicy {
        self.inner.egress()
    }

    fn healthy(&self) -> bool {
        !self.expired() && self.inner.healthy()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn refused(body: Value) -> String {
        parse_session_request(&body).unwrap_err()
    }

    #[test]
    fn an_unknown_key_is_refused_and_named() {
        let why = refused(json!({ "workspace": "/w", "model": "m", "write_root": "/w" }));
        assert!(why.contains("`write_root`"), "{why}");
        assert!(
            why.contains("`egress_allowlist`"),
            "the refusal lists what is taken: {why}"
        );
        let why = refused(json!({ "workspace": "/w", "model": "m", "b": 1, "a": 2 }));
        assert!(why.contains("keys `a`, `b`"), "{why}");
    }

    #[test]
    fn an_unknown_key_inside_mcp_is_refused_and_named() {
        let why = refused(json!({
            "workspace": "/w", "model": "m",
            "mcp": { "url": "https://mcp.example/mcp", "token": "t", "scope": "all" }
        }));
        assert!(why.contains("`mcp.scope`"), "{why}");
    }

    #[test]
    fn a_wrong_type_is_refused_not_read_as_empty() {
        assert!(refused(json!({ "workspace": 7, "model": "m" }))
            .contains("`workspace` must be a string"));
        assert!(refused(json!(["workspace"])).contains("JSON object"));
        assert!(
            refused(json!({ "workspace": "/w", "model": "m", "egress_allowlist": "a" }))
                .contains("must be a list")
        );
    }

    #[test]
    fn tool_rounds_are_a_whole_number_within_the_ceiling() {
        let rounds = |value| {
            parse_session_request(&json!({ "workspace": "/w", "max_tool_rounds": value }))
                .map(|request| request.max_tool_rounds)
        };
        assert_eq!(rounds(json!(60)).unwrap(), Some(60));
        assert_eq!(
            rounds(json!(MAX_TOOL_ROUNDS)).unwrap(),
            Some(MAX_TOOL_ROUNDS)
        );
        for bad in [
            json!(0),
            json!(MAX_TOOL_ROUNDS + 1),
            json!(-3),
            json!(2.5),
            json!("60"),
        ] {
            let why = rounds(bad.clone()).unwrap_err();
            assert!(why.contains("`max_tool_rounds`"), "{bad}: {why}");
        }
        assert_eq!(
            parse_session_request(&json!({ "workspace": "/w" }))
                .unwrap()
                .max_tool_rounds,
            None
        );
    }

    #[test]
    fn the_keys_every_client_sends_still_parse() {
        let parsed = parse_session_request(&json!({
            "workspace": "/w", "model": "m", "model_endpoint": "http://127.0.0.1:1/v1",
            "system_prompt": "p", "policy": "network_only"
        }))
        .unwrap();
        assert_eq!(parsed.workspace, "/w");
        assert_eq!(parsed.policy.as_deref(), Some("network_only"));
        assert!(parsed.mcp.is_none() && parsed.egress.is_none());
        assert!(parse_session_request(&json!({})).is_ok());
    }

    #[test]
    fn the_platform_defaults_to_linux_and_parses_the_two_values() {
        use crate::session::RunPlatform;
        let platform = |body| parse_session_request(&body).map(|request| request.platform);
        assert_eq!(
            platform(json!({ "workspace": "/w" })).unwrap(),
            RunPlatform::Linux
        );
        assert_eq!(
            platform(json!({ "workspace": "/w", "platform": "linux" })).unwrap(),
            RunPlatform::Linux
        );
        assert_eq!(
            platform(json!({ "workspace": "/w", "platform": "macos" })).unwrap(),
            RunPlatform::Macos
        );
    }

    #[test]
    fn an_unknown_platform_names_the_two_values() {
        let why = refused(json!({ "workspace": "/w", "platform": "windows" }));
        assert!(why.contains("\"linux\""), "{why}");
        assert!(why.contains("\"macos\""), "{why}");
        let why = refused(json!({ "workspace": "/w", "platform": 7 }));
        assert!(why.contains("must be a string"), "{why}");
    }

    #[test]
    fn a_macos_session_is_refused_when_no_macos_runner_is_ready() {
        use crate::macos_runner::MacAvailability;
        use crate::session::RunPlatform;
        let unavailable =
            MacAvailability::Unavailable("set WHELK_SERVER_MACOS_IMAGE and restart.".to_string());
        let why = refuse_unavailable_macos(RunPlatform::Macos, &unavailable).unwrap_err();
        assert!(why.contains("cannot run a macOS session"), "{why}");
        assert!(why.contains("WHELK_SERVER_MACOS_IMAGE"), "{why}");
        assert!(refuse_unavailable_macos(RunPlatform::Linux, &unavailable).is_ok());
    }

    #[test]
    fn a_clone_grant_keeps_its_token_and_hides_it() {
        let parsed = parse_session_request(&json!({
            "git": { "remote": "https://forge.example.net/srv/repo.git", "base": "main", "branch": "b" },
            "model": "m",
            "clone": { "token": "ghs_runsecret", "expires_in_secs": 120 }
        }))
        .unwrap();
        let grant = parsed.clone_grant.unwrap();
        assert_eq!(grant.token, "ghs_runsecret");
        assert_eq!(grant.ttl, Duration::from_secs(120));
        assert!(!format!("{grant:?}").contains("ghs_runsecret"));
    }

    #[test]
    fn a_clone_grant_with_a_bad_token_or_ttl_is_refused() {
        for (clone, expected) in [
            (json!({ "token": "" }), "`clone.token`"),
            (json!({ "token": "a b" }), "`clone.token`"),
            (
                json!({ "token": "t", "expires_in_secs": 0 }),
                "`clone.expires_in_secs`",
            ),
            (json!({ "token": "t", "scope": "repo" }), "clone.scope"),
        ] {
            let why = parse_session_request(&json!({
                "git": { "remote": "https://h/r.git", "base": "main", "branch": "b" },
                "model": "m", "clone": clone
            }))
            .unwrap_err();
            assert!(why.contains(expected), "{why}");
        }
    }

    #[test]
    fn an_mcp_grant_defaults_its_name_and_expiry_and_hides_its_token() {
        let parsed = parse_session_request(&json!({
            "workspace": "/w", "model": "m",
            "mcp": { "url": "https://mcp.example/mcp", "token": "scr_secret" }
        }))
        .unwrap();
        let grant = parsed.mcp.unwrap();
        assert_eq!(grant.name, "mcp");
        assert_eq!(grant.ttl, Duration::from_secs(DEFAULT_MCP_TTL_SECS));
        assert!(!format!("{grant:?}").contains("scr_secret"));
    }

    #[test]
    fn an_mcp_grant_that_cannot_be_held_is_refused() {
        for (mcp, expected) in [
            (json!({ "url": "https://h/mcp" }), "`mcp.token`"),
            (
                json!({ "url": "https://h/mcp", "token": "a b" }),
                "`mcp.token`",
            ),
            (
                json!({ "url": "ftp://h/mcp", "token": "t" }),
                "http or https",
            ),
            (
                json!({ "url": "https://u:p@h/mcp", "token": "t" }),
                "credentials",
            ),
            (
                json!({ "url": "https://h/mcp", "token": "t", "expires_in_secs": 0 }),
                "from 1 to",
            ),
            (
                json!({ "url": "https://h/mcp", "token": "t", "expires_in_secs": 90000 }),
                "from 1 to",
            ),
            (
                json!({ "url": "https://h/mcp", "token": "t", "name": "Bad-Name" }),
                "`mcp.name`",
            ),
            (
                json!({ "url": "https://h/mcp", "token": "t", "name": "github" }),
                "already has",
            ),
        ] {
            let why = refused(json!({ "workspace": "/w", "model": "m", "mcp": mcp }));
            assert!(why.contains(expected), "{expected}: {why}");
            assert!(!why.contains("secret"), "{why}");
        }
    }

    #[test]
    fn egress_entries_are_host_names_with_a_port() {
        let parsed = parse_session_request(&json!({
            "workspace": "/w", "model": "m",
            "egress_allowlist": ["Forge.Example.net.", "mcp.example.net:8443", "forge.example.net", "[::1]:9"]
        }))
        .unwrap();
        let wire: Vec<String> = parsed
            .egress
            .unwrap()
            .iter()
            .map(EgressHost::wire)
            .collect();
        assert_eq!(
            wire,
            ["forge.example.net:443", "mcp.example.net:8443", "[::1]:9"]
        );
        for bad in [
            "https://forge.example.net",
            "*.example.net",
            "forge.example.net/git",
            "",
            "u@h",
            "h:x",
            "h:0",
        ] {
            let why =
                refused(json!({ "workspace": "/w", "model": "m", "egress_allowlist": [bad] }));
            assert!(why.contains("`egress_allowlist` entry"), "{bad}: {why}");
        }
    }

    #[test]
    fn the_proxy_policy_admits_a_named_host_and_port_and_refuses_the_rest_by_name() {
        let policy = proxy_policy(vec![
            EgressHost {
                host: "localhost".into(),
                port: 8443,
            },
            EgressHost {
                host: "forge.example.net".into(),
                port: 443,
            },
        ]);
        assert!(policy("LOCALHOST.", 8443).is_ok());
        let wrong_port = policy("localhost", 22).unwrap_err();
        assert!(wrong_port.contains("`localhost:22`"), "{wrong_port}");
        let stranger = policy("evil.example", 443).unwrap_err();
        assert!(
            stranger.contains("forge.example.net:443") && stranger.contains("evil.example"),
            "{stranger}"
        );
        let metadata = proxy_policy(vec![EgressHost {
            host: "169.254.169.254".into(),
            port: 80,
        }]);
        assert!(metadata("169.254.169.254", 80)
            .unwrap_err()
            .contains("cloud-metadata"));
    }

    fn wire(hosts: &[EgressHost]) -> Vec<String> {
        hosts.iter().map(EgressHost::wire).collect()
    }

    #[test]
    fn a_registry_alias_expands_to_its_hosts_and_a_plain_host_is_unchanged() {
        let parsed = parse_session_request(&json!({
            "workspace": "/w", "model": "m",
            "egress_allowlist": ["cargo", "npm", "pip", "forge.example.net:8443"]
        }))
        .unwrap();
        let got = wire(&parsed.egress.unwrap());
        for host in [
            "crates.io:443",
            "static.crates.io:443",
            "index.crates.io:443",
            "github.com:443",
            "codeload.github.com:443",
            "raw.githubusercontent.com:443",
            "registry.npmjs.org:443",
            "pypi.org:443",
            "files.pythonhosted.org:443",
            "forge.example.net:8443",
        ] {
            assert!(got.contains(&host.to_string()), "{host}: {got:?}");
        }
        assert_eq!(got.iter().filter(|h| *h == "github.com:443").count(), 1);
        assert_eq!(
            parse_work_egress("crates").unwrap(),
            parse_work_egress("cargo").unwrap()
        );
        assert_eq!(
            parse_work_egress("pypi").unwrap(),
            parse_work_egress("pip").unwrap()
        );
    }

    #[test]
    fn the_work_egress_setting_parses_hosts_aliases_and_keeps_a_port() {
        assert!(parse_work_egress("").unwrap().is_empty());
        let got =
            wire(&parse_work_egress("cargo, mcp.example.net:8443 forge.example.net").unwrap());
        assert!(got.contains(&"crates.io:443".to_string()), "{got:?}");
        assert!(got.contains(&"mcp.example.net:8443".to_string()), "{got:?}");
        assert!(
            got.contains(&"forge.example.net:443".to_string()),
            "{got:?}"
        );
        assert!(parse_work_egress("not a host/name").is_err());
    }

    #[test]
    fn the_work_egress_setting_merges_into_the_session_egress_without_duplicates() {
        let unset = merge_egress(None, parse_work_egress("").unwrap());
        assert!(unset.is_empty());

        let setting_only = merge_egress(None, parse_work_egress("cargo").unwrap());
        assert!(
            wire(&setting_only).contains(&"crates.io:443".to_string()),
            "a build with the setting on reaches crates.io at the policy level: {:?}",
            wire(&setting_only)
        );

        let session = parse_work_egress("forge.example.net npm").unwrap();
        let merged = wire(&merge_egress(
            Some(session),
            parse_work_egress("cargo npm").unwrap(),
        ));
        assert!(
            merged.contains(&"forge.example.net:443".to_string()),
            "{merged:?}"
        );
        assert!(merged.contains(&"crates.io:443".to_string()), "{merged:?}");
        assert!(
            merged.contains(&"registry.npmjs.org:443".to_string()),
            "{merged:?}"
        );
        assert_eq!(
            merged
                .iter()
                .filter(|h| *h == "registry.npmjs.org:443")
                .count(),
            1
        );
    }

    #[test]
    fn the_proxy_still_refuses_the_metadata_address_with_the_registries_allowed() {
        let mut hosts = merge_egress(None, parse_work_egress("cargo").unwrap());
        push_egress_host(
            &mut hosts,
            EgressHost {
                host: "169.254.169.254".into(),
                port: 80,
            },
        );
        let policy = proxy_policy(hosts);
        assert!(policy("169.254.169.254", 80)
            .unwrap_err()
            .contains("cloud-metadata"));
        let stranger = policy("evil.example", 443).unwrap_err();
        assert!(stranger.contains("crates.io:443"), "{stranger}");
    }

    fn counting_ask(
        count: Arc<std::sync::atomic::AtomicUsize>,
        decision: EgressDecision,
    ) -> EgressAsk {
        Arc::new(move |_host: &str, _port: u16| {
            count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            decision
        })
    }

    #[test]
    fn the_asking_policy_never_asks_for_the_metadata_or_an_unroutable_address() {
        let asks = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let hosts = Arc::new(Mutex::new(Vec::new()));
        let policy = asking_proxy_policy(hosts, counting_ask(asks.clone(), EgressDecision::Allow));
        for literal in [
            "169.254.169.254",
            "100.100.100.200",
            "192.0.0.192",
            "169.254.0.1",
            "0.0.0.0",
            "255.255.255.255",
        ] {
            assert!(
                policy(literal, 80).is_err(),
                "{literal} must be refused, never asked"
            );
        }
        assert_eq!(
            asks.load(std::sync::atomic::Ordering::SeqCst),
            0,
            "the metadata and unroutable addresses must never raise an approval"
        );
    }

    #[test]
    fn the_asking_policy_lets_loopback_lan_and_tailnet_connect_without_asking() {
        let asks = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let hosts = Arc::new(Mutex::new(Vec::new()));
        let policy = asking_proxy_policy(hosts, counting_ask(asks.clone(), EgressDecision::Deny));
        for literal in ["127.0.0.1", "10.0.0.5", "192.168.1.9", "100.64.0.1"] {
            assert!(policy(literal, 443).is_ok(), "{literal} must connect");
        }
        assert_eq!(
            asks.load(std::sync::atomic::Ordering::SeqCst),
            0,
            "an operator-local address must not raise an approval"
        );
    }

    #[test]
    fn the_asking_policy_asks_for_a_third_party_host_and_connects_on_allow() {
        let asks = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let hosts = Arc::new(Mutex::new(Vec::new()));
        let allow = asking_proxy_policy(hosts, counting_ask(asks.clone(), EgressDecision::Allow));
        let addr = allow("1.1.1.1", 443).unwrap();
        assert_eq!(addr.port(), 443);
        assert_eq!(asks.load(std::sync::atomic::Ordering::SeqCst), 1);

        let denies = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let hosts = Arc::new(Mutex::new(Vec::new()));
        let deny = asking_proxy_policy(hosts, counting_ask(denies.clone(), EgressDecision::Deny));
        assert!(deny("1.1.1.1", 443)
            .unwrap_err()
            .contains("did not get permission"));
        assert_eq!(denies.load(std::sync::atomic::Ordering::SeqCst), 1);
    }

    #[test]
    fn an_already_approved_host_connects_without_asking() {
        let asks = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let hosts = Arc::new(Mutex::new(vec![EgressHost {
            host: "1.1.1.1".into(),
            port: 443,
        }]));
        let policy = asking_proxy_policy(hosts, counting_ask(asks.clone(), EgressDecision::Deny));
        assert!(policy("1.1.1.1", 443).is_ok());
        assert_eq!(
            asks.load(std::sync::atomic::Ordering::SeqCst),
            0,
            "a pre-approved host must not raise an approval"
        );
    }

    #[test]
    fn approving_for_the_session_stops_the_next_connect_from_asking() {
        let asks = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let hosts: Arc<Mutex<Vec<EgressHost>>> = Arc::new(Mutex::new(Vec::new()));
        let remember = hosts.clone();
        let count = asks.clone();
        let ask: EgressAsk = Arc::new(move |host: &str, port: u16| {
            count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            remember.lock_recover().push(EgressHost {
                host: host.to_string(),
                port,
            });
            EgressDecision::Allow
        });
        let policy = asking_proxy_policy(hosts, ask);
        assert!(policy("1.1.1.1", 443).is_ok());
        assert!(policy("1.1.1.1", 443).is_ok());
        assert_eq!(
            asks.load(std::sync::atomic::Ordering::SeqCst),
            1,
            "the second connect to an approved-for-session host must not ask again"
        );
    }

    struct Stub;

    impl Connector for Stub {
        fn id(&self) -> &str {
            "scr"
        }
        fn badged(&self) -> bool {
            true
        }
        fn tools(&self) -> Vec<ConnectorTool> {
            vec![ConnectorTool {
                name: "task_read".into(),
                description: String::new(),
                parameters_schema: json!({}),
                requires_permission: false,
                reaches_third_party: true,
                cost_micros: None,
            }]
        }
        fn call(&self, _tool: &str, _args: &Value) -> Result<String, ConnectorError> {
            Ok("ok".into())
        }
        fn egress(&self) -> HostPolicy {
            HostPolicy::NoHost
        }
    }

    #[test]
    fn named_mcp_servers_are_a_list_of_names_without_repeats() {
        let request = parse_session_request(&json!({
            "workspace": "/w",
            "model": "m",
            "mcp_servers": ["scriptorium", " personal ", "scriptorium"],
        }))
        .unwrap();
        assert_eq!(request.mcp_servers, vec!["scriptorium", "personal"]);
        for bad in [json!("scriptorium"), json!([7]), json!([""])] {
            let why = refused(json!({ "workspace": "/w", "model": "m", "mcp_servers": bad }));
            assert!(why.contains("GET /mcp/servers"), "{why}");
        }
        let none = parse_session_request(&json!({ "workspace": "/w", "model": "m" })).unwrap();
        assert!(none.mcp_servers.is_empty());
    }

    #[test]
    fn skills_are_a_list_of_ids_without_repeats() {
        let request = parse_session_request(&json!({
            "workspace": "/w",
            "model": "m",
            "skills": ["pdf", " xlsx ", "pdf"],
        }))
        .unwrap();
        assert_eq!(request.skills, vec!["pdf", "xlsx"]);
        for bad in [json!("pdf"), json!([7]), json!([""])] {
            let why = refused(json!({ "workspace": "/w", "model": "m", "skills": bad }));
            assert!(why.contains("GET /skills"), "{why}");
        }
        let none = parse_session_request(&json!({ "workspace": "/w", "model": "m" })).unwrap();
        assert!(none.skills.is_empty());
    }

    #[test]
    fn a_tool_list_is_a_map_of_named_lists_and_nothing_else() {
        for refused in [
            json!({ "mcp_tools": ["scr"] }),
            json!({ "mcp_tools": { "scr": "task_read" } }),
            json!({ "mcp_tools": { "scr": [] } }),
            json!({ "mcp_tools": { "scr": [" "] } }),
        ] {
            let mut body = json!({ "workspace": "/w", "model": "m" });
            body.as_object_mut()
                .unwrap()
                .extend(refused.as_object().unwrap().clone());
            assert!(
                parse_session_request(&body)
                    .unwrap_err()
                    .contains("`mcp_tools`"),
                "{body}"
            );
        }
        let parsed = parse_session_request(&json!({
            "workspace": "/w",
            "model": "m",
            "mcp_tools": { "scr": ["task_read", " task_read ", "task_append"] },
        }))
        .expect("parses");
        assert_eq!(
            parsed.mcp_tools.get("scr"),
            Some(&vec!["task_read".to_string(), "task_append".to_string()])
        );
    }

    #[test]
    fn a_limited_grant_offers_and_runs_only_its_tools() {
        let open = SessionMcp::lasting("scr".into(), Arc::new(Stub));
        let name = open.tools()[0].name.clone();
        let why = SessionMcp::lasting("scr".into(), Arc::new(Stub))
            .limited_to(&["shred".to_string()])
            .err()
            .expect("an unknown tool is refused");
        assert!(why.contains("shred") && why.contains(&name), "{why}");

        let kept = SessionMcp::lasting("scr".into(), Arc::new(Stub))
            .limited_to(std::slice::from_ref(&name))
            .expect("a known tool is taken");
        assert_eq!(kept.tools().len(), 1);
        assert!(kept.call("shred", &json!({})).is_err());
    }

    #[test]
    fn a_lasting_grant_does_not_expire() {
        let lasting = SessionMcp::lasting("scr".into(), Arc::new(Stub));
        assert!(lasting.healthy() && lasting.tools().len() == 1);
    }

    #[test]
    fn an_expired_grant_offers_no_tools_refuses_calls_and_reports_unhealthy() {
        let live = SessionMcp::new("scr".into(), Arc::new(Stub), Duration::from_secs(60));
        assert!(live.healthy() && live.tools().len() == 1);
        assert_eq!(live.call("task_read", &json!({})).unwrap(), "ok");
        let spent = SessionMcp::new("scr".into(), Arc::new(Stub), Duration::ZERO);
        assert!(!spent.healthy());
        assert!(spent.tools().is_empty());
        let why = spent.call("task_read", &json!({})).unwrap_err().to_string();
        assert!(
            why.contains("expired") && why.contains("fresh token"),
            "{why}"
        );
    }

    #[test]
    fn a_session_drops_an_expired_grant_from_its_tools() {
        let store = crate::session::SessionStore::new();
        let (session, _inbox) =
            store.create_owned(None, "/w".into(), "http://x".into(), None, "m".into(), None);
        session.set_live_connector(
            "scr",
            Arc::new(SessionMcp::new(
                "scr".into(),
                Arc::new(Stub),
                Duration::ZERO,
            )),
        );
        assert!(!session.connector_registry().owns("scr.task_read"));
        assert!(
            !session.has_live_connector("scr"),
            "the expired grant is reaped, not kept"
        );
    }

    #[test]
    fn delete_drops_the_grant_and_the_egress_proxy_even_while_the_session_is_held() {
        let store = crate::session::SessionStore::new();
        let (session, _inbox) =
            store.create_owned(None, "/w".into(), "http://x".into(), None, "m".into(), None);
        let stub: Arc<dyn Connector> = Arc::new(Stub);
        let watch = Arc::downgrade(&stub);
        session.set_live_connector(
            "scr",
            Arc::new(SessionMcp::new("scr".into(), stub, Duration::from_secs(60))),
        );
        session.set_egress(
            SessionEgress::start(vec![EgressHost {
                host: "localhost".into(),
                port: 1,
            }])
            .unwrap(),
        );
        let whelk_connectors::mcp::Egress::Proxy(port) = session.sandbox_egress() else {
            panic!("a session with an allowlist runs its tools through the proxy");
        };
        assert!(session.connector_registry().owns("scr.task_read"));

        assert!(store.remove(&session.id));

        assert!(
            watch.upgrade().is_none(),
            "the grant and its bearer are dropped"
        );
        assert!(!session.connector_registry().owns("scr.task_read"));
        assert_eq!(
            session.sandbox_egress(),
            whelk_connectors::mcp::Egress::Denied
        );
        std::thread::sleep(Duration::from_millis(200));
        assert!(
            std::net::TcpStream::connect(("127.0.0.1", port)).is_err(),
            "the proxy stops listening when its session is deleted"
        );
    }

    #[test]
    fn workspace_scripts_is_off_unless_asked_for_and_must_be_a_boolean() {
        let off = parse_session_request(&json!({ "workspace": "/w" })).unwrap();
        let on = parse_session_request(&json!({ "workspace": "/w", "workspace_scripts": true }))
            .unwrap();
        let refused = refused(json!({ "workspace": "/w", "workspace_scripts": "yes" }));

        assert!(!off.workspace_scripts);
        assert!(on.workspace_scripts);
        assert!(refused.contains("`workspace_scripts`"), "{refused}");
    }

    #[test]
    fn a_tool_scope_and_a_connector_scope_are_accepted_keys() {
        parse_session_request(&json!({
            "workspace": "/w",
            "allowed_tools": ["read_file", "bash"],
            "allowed_connectors": ["weather"]
        }))
        .expect("the scope keys are accepted on POST /session");
    }

    #[test]
    fn local_network_is_off_unless_asked_for_and_must_be_a_boolean() {
        let off = parse_session_request(&json!({ "workspace": "/w" })).unwrap();
        let on =
            parse_session_request(&json!({ "workspace": "/w", "local_network": true })).unwrap();
        let refused = refused(json!({ "workspace": "/w", "local_network": 1 }));

        assert!(!off.local_network);
        assert!(on.local_network);
        assert!(refused.contains("`local_network`"), "{refused}");
    }
}
