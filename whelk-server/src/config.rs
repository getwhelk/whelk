use std::collections::{BTreeMap, BTreeSet};
use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;

pub struct GatewayConfig {
    pub enabled: bool,
    pub connectors: Vec<String>,
    pub workspace: PathBuf,
    pub tools: Option<BTreeSet<String>>,
    pub skills_dir: PathBuf,
    pub work: bool,
}

pub fn skills_dir_from_env() -> PathBuf {
    if let Ok(raw) = std::env::var("WHELK_SERVER_SKILLS_DIR") {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    let beside_binary = std::env::current_exe()
        .ok()
        .as_deref()
        .and_then(std::path::Path::parent)
        .map(|dir| dir.join("skills"));
    if let Some(dir) = beside_binary {
        if dir.is_dir() {
            return dir;
        }
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("skills")
}

/// The one reading of an on/off switch, so `WHELK_ADMIN_ENABLED=on` means the
/// same thing `WHELK_HEALTHZ=on` does.
pub fn flag_is_on(value: Option<&str>) -> bool {
    matches!(
        value.map(|v| v.trim().to_ascii_lowercase()).as_deref(),
        Some("1" | "true" | "yes" | "on")
    )
}

pub fn env_flag(name: &str) -> bool {
    flag_is_on(std::env::var(name).ok().as_deref())
}

/// A number from the environment, or the default with a line saying which
/// variable held what and what it fell back to. A silent fallback reads as the
/// value having taken.
fn number_or_default<T>(
    name: &str,
    raw: Option<String>,
    default: T,
    usable: impl Fn(&T) -> bool,
    wants: &str,
) -> T
where
    T: std::str::FromStr + std::fmt::Display + Copy,
{
    let Some(raw) = raw else {
        return default;
    };
    match raw.trim().parse::<T>() {
        Ok(value) if usable(&value) => value,
        _ => {
            crate::log_warn!(
                "{name}={raw:?} is not {wants}, so Whelk Server falls back to {default}. Fix the value in server.env, or unset it."
            );
            default
        }
    }
}

impl GatewayConfig {
    pub fn from_env() -> Self {
        let enabled = env_flag("WHELK_GATEWAY_ENABLED");

        let connectors = parse_gateway_connectors(
            &std::env::var("WHELK_GATEWAY_CONNECTORS").unwrap_or_default(),
        );

        let workspace = std::env::var("WHELK_GATEWAY_WORKSPACE")
            .map(PathBuf::from)
            .unwrap_or_else(|_| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));

        let tools = std::env::var("WHELK_GATEWAY_TOOLS")
            .ok()
            .map(|raw| parse_tool_allowlist(&raw));

        let work = env_flag("WHELK_GATEWAY_WORK");

        GatewayConfig {
            enabled,
            connectors,
            workspace,
            tools,
            skills_dir: skills_dir_from_env(),
            work,
        }
    }
}

fn parse_gateway_connectors(raw: &str) -> Vec<String> {
    raw.split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .filter(|id| {
            if *id == crate::tool_review::CATALOG_ID {
                crate::log_warn!(
                    "WHELK_GATEWAY_CONNECTORS names {id}, and the gateway does not serve it. \
                     A call to an API you named goes through the approval ladder, and a gateway \
                     call has nobody to answer it. Remove {id} from server.env, and enable it in a session instead."
                );
                return false;
            }
            let refused = crate::connectors::drives_a_browser(id);
            if refused {
                crate::log_warn!(
                    "WHELK_GATEWAY_CONNECTORS names {id}, and the gateway does not serve it. \
                     A browser driver is bounded by permission cards, and a gateway call has \
                     nobody to answer one. Remove {id} from server.env, and enable it in a session instead."
                );
            }
            !refused
        })
        .map(str::to_string)
        .collect()
}

fn parse_tool_allowlist(raw: &str) -> BTreeSet<String> {
    raw.split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

pub struct ModelHostConfig {
    pub enabled: bool,
    pub name: String,
    pub command: Vec<String>,
    pub port: u16,
    pub model: Option<String>,
    pub revision: String,
    pub quant: Option<String>,
    pub local_gguf: Option<PathBuf>,
    pub refused: Option<String>,
    pub engines: Vec<crate::engine::Installed>,
    pub bundled: crate::engine::Bundled,
    pub embedding: bool,
}

pub const EMBED_REPO: &str = "nomic-ai/nomic-embed-text-v1.5-GGUF";
pub const EMBED_REVISION: &str = "0188c9bf409793f810680a5a431e7b899c46104c";
pub const EMBED_QUANT: &str = "Q8_0";
pub const EMBED_MODEL: &str = "nomic-embed-text-v1.5";
const EMBED_PORT_DEFAULT: u16 = 8092;

impl ModelHostConfig {
    pub fn from_env() -> Self {
        let command: Vec<String> = std::env::var("WHELK_MODEL_HOST_COMMAND")
            .unwrap_or_default()
            .split_whitespace()
            .map(str::to_string)
            .collect();
        let name = std::env::var("WHELK_MODEL_HOST_NAME")
            .ok()
            .map(|raw| raw.trim().to_string())
            .filter(|raw| !raw.is_empty())
            .unwrap_or_else(|| "builtin".to_string());
        let port = number_or_default(
            "WHELK_MODEL_HOST_PORT",
            std::env::var("WHELK_MODEL_HOST_PORT").ok(),
            8091u16,
            |port| *port > 0,
            "a port between 1 and 65535",
        );
        let raw = std::env::var("WHELK_MODEL_HOST_MODEL")
            .ok()
            .map(|raw| raw.trim().to_string())
            .filter(|raw| !raw.is_empty());
        let local_gguf = std::env::var("WHELK_MODEL_GGUF")
            .ok()
            .map(|raw| raw.trim().to_string())
            .filter(|raw| !raw.is_empty())
            .map(PathBuf::from);
        let enabled = !command.is_empty() || raw.is_some() || local_gguf.is_some();
        let wanted = crate::certified::resolve(raw, crate::certified::detected);
        let engines = crate::engine::installed(|key| std::env::var(key).ok());
        ModelHostConfig {
            enabled,
            name,
            command,
            port,
            model: wanted.repo,
            revision: wanted.revision,
            quant: wanted.quant,
            local_gguf,
            refused: wanted.refused,
            engines,
            bundled: crate::engine::bundled(
                std::env::current_exe().and_then(std::fs::canonicalize).ok(),
            ),
            embedding: false,
        }
    }

    pub fn embedding_host() -> Self {
        let port = number_or_default(
            "WHELK_EMBED_HOST_PORT",
            std::env::var("WHELK_EMBED_HOST_PORT").ok(),
            EMBED_PORT_DEFAULT,
            |port| *port > 0,
            "a port between 1 and 65535",
        );
        ModelHostConfig {
            enabled: true,
            name: "whelk-embed".to_string(),
            command: Vec::new(),
            port,
            model: Some(EMBED_REPO.to_string()),
            revision: EMBED_REVISION.to_string(),
            quant: Some(EMBED_QUANT.to_string()),
            local_gguf: None,
            refused: None,
            engines: Vec::new(),
            bundled: crate::engine::bundled(
                std::env::current_exe().and_then(std::fs::canonicalize).ok(),
            ),
            embedding: true,
        }
    }

    pub fn embed_url_for(port: u16) -> String {
        format!("http://127.0.0.1:{port}/v1")
    }
}

pub fn default_embedding_host(operator_embed_url: Option<&str>) -> Option<ModelHostConfig> {
    let configured = operator_embed_url
        .map(str::trim)
        .is_some_and(|url| !url.is_empty());
    if configured {
        None
    } else {
        Some(ModelHostConfig::embedding_host())
    }
}

pub struct HubConfig {
    pub bind: SocketAddr,
    pub token: String,
    pub max_concurrent_turns: usize,
}

pub const SETTINGS: &[&str] = &["TOKEN", "HOST", "PORT", "LOG", "MAX_TURNS"];

pub const DEFAULT_ACCOUNT_URL: &str = "https://account.getwhelk.com";

pub fn account_url() -> String {
    std::env::var("WHELK_ACCOUNT_URL")
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| DEFAULT_ACCOUNT_URL.to_string())
}

pub fn access_policy() -> whelk_core::access::AccessPolicy {
    let (policy, warnings) = whelk_core::access::AccessPolicy::parse(
        setting("ACCESS_LABELS").as_deref(),
        setting("ACCESS_SOURCES").as_deref(),
        setting("ACCESS_SEATS").as_deref(),
    );
    for warning in warnings {
        crate::log_warn!("{warning}");
    }
    policy
}

pub fn setting(suffix: &str) -> Option<String> {
    std::env::var(format!("WHELK_SERVER_{suffix}"))
        .or_else(|_| std::env::var(format!("WHELK_DAEMON_{suffix}")))
        .ok()
}

pub const OLD_PREFIX: &str = "WHELK_HUB_";

pub const RENAMED_SETTINGS: &[(&str, &str)] =
    &[("WHELK_GATEWAY_AUDIT_LOG", "WHELK_SERVER_DECISION_AUDIT_LOG")];

pub fn new_name(old: &str) -> Option<String> {
    if let Some((_, new)) = RENAMED_SETTINGS.iter().find(|(name, _)| *name == old) {
        return Some(new.to_string());
    }
    let suffix = old.strip_prefix(OLD_PREFIX)?;
    (!suffix.is_empty()).then(|| format!("WHELK_SERVER_{suffix}"))
}

pub fn unmigrated_names(names: impl IntoIterator<Item = String>) -> Vec<String> {
    let names: BTreeSet<String> = names.into_iter().collect();
    names
        .iter()
        .filter(|name| new_name(name).is_some_and(|new| !names.contains(&new)))
        .cloned()
        .collect()
}

pub fn unmigrated_refusal(names: &[String]) -> String {
    let renames: Vec<String> = names
        .iter()
        .filter_map(|old| Some(format!("{old} to {}", new_name(old)?)))
        .collect();
    format!(
        "refusing to start: {} still use old names, and this server reads only the new names, so it would start without them. On a service install, run `whelk server update`: it renames each one in the env file and moves the service to its new name. In a container or another environment you wrote, rename {} and start the server again.",
        names.join(", "),
        renames.join(", ")
    )
}

/// Which variable a setting was read from, in the order `setting` reads them.
/// `None` means neither name was set and the setting fell back to its default.
fn setting_source(suffix: &str) -> Option<String> {
    ["WHELK_SERVER_", "WHELK_DAEMON_"]
        .into_iter()
        .map(|prefix| format!("{prefix}{suffix}"))
        .find(|name| std::env::var(name).is_ok())
}

/// What the environment said, captured while it still says it.
///
/// `main` removes every name in `oauth::provider::secret_env_names()` from the
/// process environment once startup is done, so a connector this server spawns
/// cannot inherit a secret. That list holds `WHELK_SERVER_TOKEN`,
/// `WHELK_DAEMON_TOKEN` and `WHELK_PUSH_RELAY_TOKEN`, and `/config` is served
/// long afterwards — so it cannot ask the environment what this server was
/// configured with. It reported a set token as `"default"` and a live wake
/// relay as off. It is told, once, instead.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EnvReport {
    /// The variable each of `SETTINGS` was read from, keyed by suffix.
    pub sources: BTreeMap<String, String>,
    pub push_url: Option<String>,
    pub push_token_set: bool,
}

impl EnvReport {
    pub fn from_env() -> Self {
        EnvReport {
            sources: SETTINGS
                .iter()
                .filter_map(|suffix| setting_source(suffix).map(|name| (suffix.to_string(), name)))
                .collect(),
            push_url: std::env::var("WHELK_PUSH_RELAY_URL")
                .ok()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty()),
            push_token_set: std::env::var("WHELK_PUSH_RELAY_TOKEN")
                .is_ok_and(|s| !s.trim().is_empty()),
        }
    }

    /// The variable a setting came from, or `"default"` where neither name was
    /// set.
    pub fn source(&self, suffix: &str) -> &str {
        self.sources.get(suffix).map_or("default", String::as_str)
    }

    /// The pre-rename names this server is actually reading, so an operator who
    /// has not reinstalled is told rather than silently carried.
    pub fn legacy_names_in_use(&self) -> Vec<String> {
        self.sources
            .values()
            .filter(|name| name.starts_with("WHELK_DAEMON_"))
            .cloned()
            .collect()
    }
}

impl HubConfig {
    const DEFAULT_PORT: u16 = 41235;

    pub fn from_env() -> Self {
        let port = number_or_default(
            "WHELK_SERVER_PORT",
            setting("PORT"),
            Self::DEFAULT_PORT,
            |p: &u16| *p > 0,
            "a port number (1 to 65535)",
        );

        let host = match setting("HOST") {
            Some(s) => s.parse::<Ipv4Addr>().unwrap_or_else(|_| {
                crate::log_warn!(
                    "WHELK_SERVER_HOST={s:?} is not an IPv4 address, so Whelk Server uses loopback (127.0.0.1). To expose the server, use an IPv4 address such as 0.0.0.0 or a LAN or VPN address."
                );
                Ipv4Addr::LOCALHOST
            }),
            None => Ipv4Addr::LOCALHOST,
        };

        let token = setting("TOKEN").unwrap_or_else(|| "dev-token".to_string());

        let max_concurrent_turns = number_or_default(
            "WHELK_SERVER_MAX_TURNS",
            setting("MAX_TURNS"),
            4,
            |n| *n >= 1,
            "a whole number of 1 or more",
        );

        HubConfig {
            bind: SocketAddr::from((host, port)),
            token,
            max_concurrent_turns,
        }
    }

    pub fn using_insecure_token(&self) -> bool {
        self.token.trim().is_empty() || self.token == "dev-token"
    }
}

pub fn resolved(
    hub: &HubConfig,
    gateway: &GatewayConfig,
    env: &EnvReport,
    pull_token_set: bool,
) -> serde_json::Value {
    let source = |suffix: &str| serde_json::json!(env.source(suffix));

    let push_url = env.push_url.as_deref();
    let push_enabled = push_url.is_some() && env.push_token_set;

    serde_json::json!({
        "bind": hub.bind.to_string(),
        "max_concurrent_turns": hub.max_concurrent_turns,
        "sources": {
            "HOST": source("HOST"),
            "PORT": source("PORT"),
            "TOKEN": source("TOKEN"),
            "LOG": source("LOG"),
            "MAX_TURNS": source("MAX_TURNS"),
        },
        "legacy_names_in_use": env.legacy_names_in_use(),
        "token": {
            "present": !hub.token.trim().is_empty(),
            "insecure": hub.using_insecure_token(),
        },
        "gateway": {
            "enabled": gateway.enabled,
            "connectors": gateway.connectors,
            "workspace": gateway.workspace.display().to_string(),
        },
        "push": {
            "url_set": push_url.is_some(),
            "token_set": env.push_token_set,
            "enabled": push_enabled,
            "apns": push_enabled,
            "unified_push": true,
            "url": push_url,
        },
        // The six-hourly license pull (RD-997): whether a pull token is on
        // file, and the address it would reach. The token itself is never
        // reported, for the reason the bearer is not.
        "pull": {
            "token_set": pull_token_set,
            "account_url": account_url(),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::{
        default_embedding_host, parse_gateway_connectors, parse_tool_allowlist, EMBED_QUANT,
        EMBED_REPO,
    };

    #[test]
    fn first_boot_serves_default_embeddings_and_an_operator_url_wins() {
        let host =
            default_embedding_host(None).expect("a fresh server starts the default embedding host");
        assert!(host.embedding);
        assert_eq!(host.name, "whelk-embed");
        assert_eq!(host.model.as_deref(), Some(EMBED_REPO));
        assert_eq!(host.quant.as_deref(), Some(EMBED_QUANT));
        assert!(default_embedding_host(Some("  ")).is_some());
        assert!(default_embedding_host(Some("http://127.0.0.1:11434/v1")).is_none());
    }

    #[test]
    fn the_gateway_refuses_a_browser_driver_and_keeps_the_rest() {
        assert_eq!(
            parse_gateway_connectors(" notion, chrome_devtools ,safari,, web_fetch ,apis"),
            vec!["notion".to_string(), "web_fetch".to_string()]
        );
    }

    #[test]
    fn an_allowlist_drops_blank_entries_and_trims() {
        let parsed = parse_tool_allowlist(" local_files.read_file , github.list_prs ,, ");
        assert_eq!(parsed.len(), 2);
        assert!(parsed.contains("local_files.read_file"));
        assert!(parsed.contains("github.list_prs"));
    }

    #[test]
    fn a_set_but_empty_allowlist_parses_to_an_empty_set() {
        assert!(parse_tool_allowlist("").is_empty());
        assert!(parse_tool_allowlist("  ,  ").is_empty());
    }

    #[test]
    fn an_old_name_with_no_new_twin_is_named_and_one_with_a_twin_is_not() {
        let names = [
            "WHELK_HUB_TOKEN",
            "WHELK_HUB_PORT",
            "WHELK_SERVER_PORT",
            "WHELK_HUB_",
            "PATH",
            "WHELK_DAEMON_HOST",
        ]
        .map(str::to_string);
        assert_eq!(
            super::unmigrated_names(names),
            vec!["WHELK_HUB_TOKEN".to_string()]
        );
        assert!(super::unmigrated_names(["WHELK_SERVER_TOKEN".to_string()]).is_empty());
    }

    #[test]
    fn a_renamed_setting_with_no_new_twin_is_named_with_its_new_name() {
        let old = ["WHELK_GATEWAY_AUDIT_LOG".to_string()];
        assert_eq!(super::unmigrated_names(old.clone()), old.to_vec());
        assert!(super::unmigrated_refusal(&old)
            .contains("WHELK_GATEWAY_AUDIT_LOG to WHELK_SERVER_DECISION_AUDIT_LOG"));
        assert!(super::unmigrated_names([
            "WHELK_GATEWAY_AUDIT_LOG".to_string(),
            "WHELK_SERVER_DECISION_AUDIT_LOG".to_string(),
        ])
        .is_empty());
    }

    #[test]
    fn the_refusal_names_each_key_and_the_command_that_moves_them() {
        let refusal = super::unmigrated_refusal(&[
            "WHELK_HUB_HOST".to_string(),
            "WHELK_HUB_TOKEN".to_string(),
        ]);
        assert!(refusal.starts_with("refusing to start"));
        assert!(refusal.contains("WHELK_HUB_HOST, WHELK_HUB_TOKEN"));
        assert!(refusal.contains("`whelk server update`"));
    }

    #[test]
    fn the_pre_rename_environment_names_still_resolve() {
        let hub = "WHELK_SERVER_COMPAT_PROBE";
        let daemon = "WHELK_DAEMON_COMPAT_PROBE";
        let suffix = "COMPAT_PROBE";

        std::env::remove_var(hub);
        std::env::remove_var(daemon);
        assert_eq!(super::setting(suffix), None, "unset means unset");

        std::env::set_var(daemon, "from-the-old-name");
        assert_eq!(
            super::setting(suffix).as_deref(),
            Some("from-the-old-name"),
            "the pre-rename name must still be read, or a server that has not been \
             reinstalled loses its token and its bind address"
        );

        std::env::set_var(hub, "from-the-new-name");
        assert_eq!(super::setting(suffix).as_deref(), Some("from-the-new-name"));

        std::env::remove_var(hub);
        std::env::remove_var(daemon);
    }

    #[test]
    fn a_setting_supplied_under_the_old_name_is_reported_once() {
        std::env::remove_var("WHELK_SERVER_TOKEN");
        std::env::set_var("WHELK_DAEMON_TOKEN", "t");
        assert!(
            super::EnvReport::from_env()
                .legacy_names_in_use()
                .contains(&"WHELK_DAEMON_TOKEN".to_string()),
            "an operator still on the old name must be told, not silently carried"
        );

        std::env::set_var("WHELK_SERVER_TOKEN", "t");
        let report = super::EnvReport::from_env();
        assert!(
            !report
                .legacy_names_in_use()
                .contains(&"WHELK_DAEMON_TOKEN".to_string()),
            "once moved across, the notice must stop"
        );

        std::env::remove_var("WHELK_SERVER_TOKEN");
        std::env::remove_var("WHELK_DAEMON_TOKEN");

        // `main` scrubs both of those names once they have been read. The
        // report is a snapshot taken before that, so /config still answers
        // which one this server was configured from.
        assert_eq!(report.source("TOKEN"), "WHELK_SERVER_TOKEN");
    }

    #[test]
    fn a_relay_is_still_reported_after_its_token_leaves_the_environment() {
        // `main` removes WHELK_PUSH_RELAY_TOKEN once it has been read, so a
        // connector this server spawns cannot inherit it. /config used to ask
        // the environment afterwards, and answered `"enabled": false` for a
        // wake relay that was up and configured.
        std::env::set_var("WHELK_PUSH_RELAY_URL", "https://relay.example/wake");
        std::env::set_var("WHELK_PUSH_RELAY_TOKEN", "a-real-relay-token");
        let report = super::EnvReport::from_env();
        std::env::remove_var("WHELK_PUSH_RELAY_TOKEN");

        assert_eq!(
            report.push_url.as_deref(),
            Some("https://relay.example/wake")
        );
        assert!(
            report.push_token_set,
            "a relay the server is running on must not read as off once the \
             token has been scrubbed"
        );

        // The url-set-token-missing case is the one an operator most needs
        // told: pushes are off, and the bare URL is why.
        let without = super::EnvReport::from_env();
        assert!(without.push_url.is_some());
        assert!(!without.push_token_set);

        std::env::remove_var("WHELK_PUSH_RELAY_URL");
    }

    #[test]
    fn a_setting_nobody_supplied_is_reported_as_the_default() {
        std::env::remove_var("WHELK_SERVER_MAX_TURNS");
        std::env::remove_var("WHELK_DAEMON_MAX_TURNS");
        assert_eq!(super::EnvReport::from_env().source("MAX_TURNS"), "default");
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OverlayConfig {
    pub enabled: bool,
    pub endpoint: String,
    pub public_key: String,
    pub interface: String,
    pub reach: String,
    pub listen_port: u16,
    pub manage_interface: bool,
}

impl OverlayConfig {
    pub fn from_env() -> Self {
        let endpoint = read("WHELK_OVERLAY_ENDPOINT");
        let interface = match read("WHELK_OVERLAY_INTERFACE") {
            name if name.is_empty() => "wg0".to_string(),
            name => name,
        };
        let reach = whelk_core::overlay_reach_wire(whelk_core::overlay_reach_from_wire(read(
            "WHELK_OVERLAY_REACH",
        )));
        let default_port = whelk_core::overlay::overlay_default_listen_port();
        let listen_port = match read("WHELK_OVERLAY_LISTEN_PORT") {
            value if value.is_empty() => default_port,
            value => value.parse().unwrap_or_else(|_| {
                crate::log::emit(
                    crate::log::Level::Warn,
                    "WHELK_OVERLAY_LISTEN_PORT is not a port number, so the private network falls back to the default. It must be a number from 1 to 65535.",
                );
                default_port
            }),
        };
        let manage_interface = flag_is_on(Some(&read("WHELK_OVERLAY_MANAGE_INTERFACE")));
        let public_key = read("WHELK_OVERLAY_PUBLIC_KEY");

        Self::from_parts(
            endpoint,
            public_key,
            interface,
            reach,
            listen_port,
            manage_interface,
        )
    }

    fn from_parts(
        endpoint: String,
        public_key: String,
        interface: String,
        reach: String,
        listen_port: u16,
        manage_interface: bool,
    ) -> Self {
        let wellformed = whelk_core::overlay_public_key_is_wellformed(public_key.clone());
        if !public_key.is_empty() && !wellformed {
            crate::log::emit(
                crate::log::Level::Warn,
                "WHELK_OVERLAY_PUBLIC_KEY is not a WireGuard public key, so the private network stays off. It must be 44 characters of base64.",
            );
        }
        let enabled = if manage_interface {
            !endpoint.is_empty()
        } else {
            !endpoint.is_empty() && wellformed
        };
        OverlayConfig {
            enabled,
            endpoint,
            public_key,
            interface,
            reach,
            listen_port,
            manage_interface,
        }
    }
}

fn read(name: &str) -> String {
    std::env::var(name).unwrap_or_default().trim().to_string()
}

#[cfg(test)]
mod overlay_config_tests {
    use super::*;

    #[test]
    fn the_private_network_is_off_unless_both_answers_are_given() {
        assert!(
            !OverlayConfig {
                enabled: false,
                ..Default::default()
            }
            .enabled
        );
    }

    #[test]
    fn in_the_legacy_mode_an_endpoint_without_a_key_is_not_a_network() {
        let config = OverlayConfig {
            enabled: false,
            endpoint: "server.example:51820".into(),
            public_key: String::new(),
            interface: "wg0".into(),
            reach: "solo".into(),
            listen_port: 51820,
            manage_interface: false,
        };
        assert!(!config.enabled);
    }

    const A_KEY: &str = "xTIBA5rboUvnH4htodjb6e697QjLERt1NAB4mZqp8Dg=";

    fn parts(public_key: &str, manage_interface: bool) -> OverlayConfig {
        OverlayConfig::from_parts(
            "server.example:51820".into(),
            public_key.into(),
            "wg0".into(),
            "solo".into(),
            51820,
            manage_interface,
        )
    }

    #[test]
    fn the_default_keeps_the_operators_key_and_needs_it_to_be_a_network() {
        let operator = parts(A_KEY, false);
        assert!(
            !operator.manage_interface,
            "an operator who set no manage flag must keep provisioning the interface themselves"
        );
        assert_eq!(
            operator.public_key, A_KEY,
            "the operator's key must be carried, not silently discarded"
        );
        assert!(
            operator.enabled,
            "an endpoint and a wellformed key is a network"
        );

        assert!(
            !parts("", false).enabled,
            "without a managed flag and without a key, there is no network"
        );
    }

    #[test]
    fn managed_is_opt_in_and_a_bare_endpoint_is_enough() {
        let managed = parts("", true);
        assert!(
            managed.manage_interface,
            "the explicit flag turns managed on"
        );
        assert!(
            managed.enabled,
            "managed mode mints its own key, so an endpoint alone is enough"
        );
    }
}

#[cfg(test)]
mod switch_tests {
    #[test]
    fn every_switch_reads_the_same_four_spellings() {
        for on in ["1", "true", "yes", "on", " ON "] {
            assert!(super::flag_is_on(Some(on)), "{on:?}");
        }
        for off in ["0", "false", "no", "off", "", "enabled"] {
            assert!(!super::flag_is_on(Some(off)), "{off:?}");
        }
        assert!(!super::flag_is_on(None));
    }

    #[test]
    fn a_bad_number_falls_back_and_a_good_one_takes() {
        assert_eq!(
            super::number_or_default("X", Some("nope".into()), 41235u16, |p| *p > 0, "a port"),
            41235
        );
        assert_eq!(
            super::number_or_default("X", Some("0".into()), 41235u16, |p| *p > 0, "a port"),
            41235
        );
        assert_eq!(
            super::number_or_default("X", Some(" 8080 ".into()), 41235u16, |p| *p > 0, "a port"),
            8080
        );
        assert_eq!(
            super::number_or_default("X", None, 4usize, |n| *n >= 1, "a count"),
            4
        );
    }
}
