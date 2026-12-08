use std::path::PathBuf;
use std::sync::Arc;

use whelk_connectors::openapi::Credential;
use whelk_connectors::{
    BrowserConnector, ConnectorRegistry, DeepResearchConnector, DocQaConnector, FeedsConnector,
    ForgeConnector, GhConnector, GoogleWorkspaceConnector, LocalFiles, MarketsConnector,
    MemoryConnector, NotebooksConnector, NotionConnector, OutlookConnector, PlacesConnector,
    SharepointConnector, SlackConnector, TeamsConnector, WeatherConnector, WebFetchConnector,
    WebSearchConnector,
};

pub fn core_tool_source(source: whelk_connectors::ToolSource) -> whelk_core::event::ToolSource {
    let whelk_connectors::ToolSource {
        connector_id,
        badged,
        tier,
    } = source;
    whelk_core::event::ToolSource {
        connector_id,
        badged,
        tier,
    }
}

pub fn core_egress(
    policy: whelk_connectors::egress_guard::HostPolicy,
) -> whelk_core::connector_egress::ConnectorEgress {
    use whelk_connectors::egress_guard::HostPolicy;
    use whelk_core::connector_egress::ConnectorEgress;
    match policy {
        HostPolicy::Declared(hosts) => ConnectorEgress::Declared { hosts },
        HostPolicy::Configured => ConnectorEgress::Configured,
        HostPolicy::CallerNamed => ConnectorEgress::CallerNamed,
        HostPolicy::NoHost => ConnectorEgress::NoHost,
        HostPolicy::Unknown => ConnectorEgress::Unknown,
    }
}

pub fn egress_as_built(
    registry: &ConnectorRegistry,
    connector_id: &str,
) -> whelk_core::connector_egress::ConnectorEgress {
    match registry.egress_for(connector_id) {
        Some(policy) => core_egress(policy),
        None if mcp_spec(connector_id).is_some() => {
            core_egress(whelk_connectors::egress_guard::HostPolicy::NoHost)
        }
        None if connector_id == crate::tool_review::CATALOG_ID => {
            core_egress(whelk_connectors::egress_guard::HostPolicy::Configured)
        }
        None => core_egress(whelk_connectors::egress_guard::HostPolicy::Unknown),
    }
}

pub fn catalog_manifest(
    registry: &ConnectorRegistry,
    id: &str,
    display_name: &str,
) -> whelk_core::plugin::PluginManifest {
    use whelk_core::plugin::{
        Lifecycle, ManifestTool, Placement, PluginManifest, Transport, CURRENT_VERSION,
    };
    let prefix = format!("{id}.");
    let tools = registry
        .advertised_tools()
        .into_iter()
        .filter_map(|tool| {
            tool.name.strip_prefix(&prefix).map(|name| ManifestTool {
                name: name.to_string(),
                description: tool.description,
                reaches_third_party: tool.reaches_third_party,
            })
        })
        .collect();
    PluginManifest {
        version: CURRENT_VERSION,
        id: id.to_string(),
        name: display_name.to_string(),
        author: None,
        origin: None,
        icon: None,
        transport: Transport::InProcess,
        tools,
        auth: vec![],
        placement: Placement::InProcess,
        egress: egress_as_built(registry, id),
        lifecycle: Lifecycle::Shared,
        runtime: None,
        boundary: None,
        fingerprint: None,
        signed_by: None,
        signature: None,
    }
}

pub struct CatalogEntry {
    pub id: &'static str,
    pub display_name: &'static str,
    pub badged: bool,
}

pub fn catalog() -> &'static [CatalogEntry] {
    &[
        CatalogEntry {
            id: "local_files",
            display_name: "Local files",
            badged: false,
        },
        CatalogEntry {
            id: "github",
            display_name: "GitHub",
            badged: true,
        },
        CatalogEntry {
            id: "forge",
            display_name: "Forge",
            badged: false,
        },
        CatalogEntry {
            id: "notion",
            display_name: "Notion",
            badged: true,
        },
        CatalogEntry {
            id: "slack",
            display_name: "Slack",
            badged: true,
        },
        CatalogEntry {
            id: "teams",
            display_name: "Microsoft Teams",
            badged: true,
        },
        CatalogEntry {
            id: "outlook",
            display_name: "Outlook",
            badged: true,
        },
        CatalogEntry {
            id: "sharepoint",
            display_name: "SharePoint",
            badged: true,
        },
        CatalogEntry {
            id: "google_drive",
            display_name: "Google Drive",
            badged: true,
        },
        CatalogEntry {
            id: "google_workspace",
            display_name: "Google Workspace",
            badged: true,
        },
        CatalogEntry {
            id: "web_search",
            display_name: "Web search",
            badged: true,
        },
        CatalogEntry {
            id: "weather",
            display_name: "Weather",
            badged: true,
        },
        CatalogEntry {
            id: "places",
            display_name: "Places",
            badged: true,
        },
        CatalogEntry {
            id: "markets",
            display_name: "Exchange rates",
            badged: true,
        },
        CatalogEntry {
            id: "news",
            display_name: "News",
            badged: true,
        },
        CatalogEntry {
            id: "web_fetch",
            display_name: "Web fetch",
            badged: true,
        },
        CatalogEntry {
            id: "memory",
            display_name: "Memory",
            badged: false,
        },
        CatalogEntry {
            id: "doc_qa",
            display_name: "Doc Q&A",
            badged: false,
        },
        CatalogEntry {
            id: "notebooks",
            display_name: "Notebooks",
            badged: false,
        },
        CatalogEntry {
            id: "deep_research",
            display_name: "Deep research",
            badged: true,
        },
        CatalogEntry {
            id: "browser",
            display_name: "Headless browser",
            badged: true,
        },
        CatalogEntry {
            id: "chrome_devtools",
            display_name: "Chrome (DevTools)",
            badged: true,
        },
        CatalogEntry {
            id: "safari",
            display_name: "Safari",
            badged: true,
        },
        CatalogEntry {
            id: "apis",
            display_name: "Your APIs",
            badged: true,
        },
    ]
}

pub struct McpSpec {
    pub program: &'static str,
    pub args: &'static [&'static str],
    pub token_env: &'static str,
    pub env: &'static [(&'static str, &'static str)],
    pub free_tools: &'static [&'static str],
    pub confinement: Confinement,
    /// Why this connector cannot be started today, when it cannot. A spec
    /// that carries a sentence is refused at enable time with it, rather than
    /// spawning a server that fails for a reason nobody can read (RD-1006).
    pub broken: Option<&'static str>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Confinement {
    Sandboxed,
    BrowserDriver,
}

pub fn mcp_spec(id: &str) -> Option<McpSpec> {
    match id {
        "google_drive" => Some(McpSpec {
            program: "npx",
            args: &["-y", "@modelcontextprotocol/server-gdrive"],
            token_env: "GDRIVE_ACCESS_TOKEN",
            env: &[],
            free_tools: &[],
            confinement: Confinement::Sandboxed,
            broken: Some(GOOGLE_DRIVE_NOT_YET),
        }),
        "chrome_devtools" => Some(McpSpec {
            program: "npx",
            args: &[
                "-y",
                "chrome-devtools-mcp@1.9.0",
                "--no-usage-statistics",
                "--no-performance-crux",
                "--redact-network-headers",
            ],
            token_env: "",
            env: &[
                ("CHROME_DEVTOOLS_MCP_NO_USAGE_STATISTICS", "1"),
                ("CHROME_DEVTOOLS_MCP_NO_UPDATE_CHECKS", "1"),
            ],
            free_tools: CHROME_DEVTOOLS_FREE_TOOLS,
            confinement: Confinement::BrowserDriver,
            broken: None,
        }),
        "safari" => Some(McpSpec {
            program: "/usr/bin/safaridriver",
            args: &["--mcp"],
            token_env: "",
            env: &[],
            free_tools: SAFARI_FREE_TOOLS,
            confinement: Confinement::BrowserDriver,
            broken: SAFARI_UNAVAILABLE,
        }),
        _ => None,
    }
}

pub fn drives_a_browser(id: &str) -> bool {
    mcp_spec(id).is_some_and(|spec| spec.confinement == Confinement::BrowserDriver)
}

pub const CHROME_DEVTOOLS_FREE_TOOLS: &[&str] = &[
    "take_snapshot",
    "take_screenshot",
    "list_pages",
    "select_page",
    "list_console_messages",
    "get_console_message",
    "list_network_requests",
    "get_network_request",
    "performance_analyze_insight",
    "wait_for",
];

pub const SAFARI_FREE_TOOLS: &[&str] = &[
    "list_tabs",
    "page_info",
    "get_page_content",
    "screenshot",
    "switch_tab",
    "browser_console_messages",
    "list_network_requests",
    "wait_for_navigation",
];

#[cfg(target_os = "macos")]
const SAFARI_UNAVAILABLE: Option<&str> = None;

#[cfg(not(target_os = "macos"))]
const SAFARI_UNAVAILABLE: Option<&str> = Some(
    "Safari runs only on macOS, so this server cannot drive it. Run Whelk Server on a Mac \
     to use the Safari connector, or enable Chrome (DevTools) here instead.",
);

/// The Drive connector's honest state (RD-1006): the package it would spawn
/// is deprecated and reads its credentials from files this server never
/// writes, so the token the OAuth flow minted never reaches it, and its one
/// tool lists files that `drive.file` cannot see. Until it is replaced by a
/// connector that reads the token, enabling it is refused with this sentence
/// instead of a failed spawn.
pub const GOOGLE_DRIVE_NOT_YET: &str = "The Google Drive connector does not work end to end yet: \
the server it would start never reads the token you connected, so nothing it did would reach \
your files. It stays off until it is replaced; the OAuth connection you made is kept.";

pub fn is_known(id: &str) -> bool {
    catalog().iter().any(|c| c.id == id)
}

pub fn catalog_registry(workspace_root: PathBuf) -> ConnectorRegistry {
    let ids: Vec<String> = catalog().iter().map(|c| c.id.to_string()).collect();
    registry_for(&ids, workspace_root)
}

pub fn registry_for(enabled: &[String], workspace_root: PathBuf) -> ConnectorRegistry {
    registry_for_agent(enabled, workspace_root, None)
}

pub fn registry_for_agent(
    enabled: &[String],
    workspace_root: PathBuf,
    memory_path: Option<PathBuf>,
) -> ConnectorRegistry {
    let mut registry = ConnectorRegistry::new();
    for entry in catalog() {
        if !enabled.iter().any(|id| id == entry.id)
            || !crate::managed_policy::allows_connector(entry.id)
        {
            continue;
        }
        let registered = match entry.id {
            "local_files" => registry.register(Arc::new(LocalFiles::new(workspace_root.clone()))),
            "github" => registry.register(Arc::new(GhConnector::new())),
            "forge" => registry.register(Arc::new(ForgeConnector::from_env())),
            "web_search" => registry.register(Arc::new(WebSearchConnector::from_env())),
            "web_fetch" => registry.register(Arc::new(WebFetchConnector::new())),
            "weather" => registry.register(Arc::new(WeatherConnector::new())),
            "places" => registry.register(Arc::new(PlacesConnector::new())),
            "news" => registry.register(Arc::new(FeedsConnector::from_env())),
            "markets" => registry.register(Arc::new(MarketsConnector::new())),
            "memory" => registry.register(Arc::new(match memory_path.clone() {
                Some(path) => MemoryConnector::at(path),
                None => MemoryConnector::from_env(),
            })),
            "doc_qa" => {
                registry.register(Arc::new(DocQaConnector::from_env(workspace_root.clone())))
            }
            "notebooks" => registry.register(Arc::new(NotebooksConnector::from_env(
                workspace_root.clone(),
            ))),
            "deep_research" => registry.register(Arc::new(DeepResearchConnector::from_env())),
            "browser" => registry.register(Arc::new(BrowserConnector::new())),
            "google_workspace" => registry.register(Arc::new(GoogleWorkspaceConnector::new(
                google_workspace_credential(),
            ))),
            "notion" => registry.register(Arc::new(NotionConnector::new(notion_credential()))),
            "slack" => registry.register(Arc::new(SlackConnector::new(slack_credential()))),
            "teams" => registry.register(Arc::new(TeamsConnector::new(teams_credential()))),
            "outlook" => registry.register(Arc::new(OutlookConnector::new(outlook_credential()))),
            "sharepoint" => {
                registry.register(Arc::new(SharepointConnector::new(sharepoint_credential())))
            }
            _ => Ok(()),
        };
        if let Err(why) = registered {
            // The catalog's ids are distinct by construction; this is the
            // sentence a future duplicate would say instead of shadowing.
            crate::log_error!("a first-party connector was not registered: {why}");
        }
    }
    registry
}

const GOOGLE_WORKSPACE_ID: &str = "google_workspace";

const TOKEN_EXPIRY_SKEW_SECS: i64 = 60;

fn google_workspace_credential() -> Credential {
    Arc::new(fresh_google_workspace_token)
}

/// The Google Workspace connector, built with the operator's stored OAuth
/// token. The brain-digest ingest task uses it to read gmail and calendar. Its
/// credential resolves lazily, so a read returns an auth error until the
/// operator connects Google Workspace.
pub fn google_workspace_connector() -> GoogleWorkspaceConnector {
    GoogleWorkspaceConnector::new(google_workspace_credential())
}

fn fresh_google_workspace_token() -> Option<String> {
    fresh_refreshing_token(GOOGLE_WORKSPACE_ID)
}

/// An OAuth access token for a connector whose provider issues short-lived
/// tokens with a refresh token (Google, Microsoft). It returns the stored
/// token while it is fresh, and refreshes it when it is inside the expiry skew.
fn fresh_refreshing_token(connector_id: &str) -> Option<String> {
    let store = crate::oauth::store::TokenStore::new();
    let token = store.get(connector_id).ok().flatten()?;
    if !token_is_expired(token.expires_at) {
        return Some(token.access_token);
    }
    let refresh_token = token.refresh_token.clone()?;
    let config = crate::oauth::provider::OAuthConfig::from_env().provider(connector_id)?;
    let refreshed = crate::oauth::flow::refresh(&config, &refresh_token).ok()?;
    let _ = store.set(connector_id, &refreshed);
    Some(refreshed.access_token)
}

const NOTION_ID: &str = "notion";

fn notion_credential() -> Credential {
    Arc::new(fresh_notion_token)
}

fn fresh_notion_token() -> Option<String> {
    let store = crate::oauth::store::TokenStore::new();
    let token = store.get(NOTION_ID).ok().flatten()?;
    Some(token.access_token)
}

/// The operator's Notion setup check: call the Notion API with the stored
/// token and report the workspace it reaches, or why it does not.
pub fn notion_check() -> Result<String, String> {
    NotionConnector::new(notion_credential())
        .check()
        .map_err(|why| why.to_string())
}

const SLACK_ID: &str = "slack";

fn slack_credential() -> Credential {
    Arc::new(fresh_slack_token)
}

fn fresh_slack_token() -> Option<String> {
    let store = crate::oauth::store::TokenStore::new();
    let token = store.get(SLACK_ID).ok().flatten()?;
    Some(token.access_token)
}

/// The operator's Slack setup check: call `auth.test` with the stored token and
/// report the workspace it reaches, or why it does not.
pub fn slack_check() -> Result<String, String> {
    SlackConnector::new(slack_credential())
        .check()
        .map_err(|why| why.to_string())
}

const TEAMS_ID: &str = "teams";

fn teams_credential() -> Credential {
    Arc::new(|| fresh_refreshing_token(TEAMS_ID))
}

/// The operator's Teams setup check: call Microsoft Graph `/me` with the stored
/// token and report the signed-in account, or why it does not work.
pub fn teams_check() -> Result<String, String> {
    TeamsConnector::new(teams_credential())
        .check()
        .map_err(|why| why.to_string())
}

const OUTLOOK_ID: &str = "outlook";

fn outlook_credential() -> Credential {
    Arc::new(|| fresh_refreshing_token(OUTLOOK_ID))
}

/// The operator's Outlook setup check: call Microsoft Graph `/me` with the
/// stored token and report the signed-in account, or why it does not work.
pub fn outlook_check() -> Result<String, String> {
    OutlookConnector::new(outlook_credential())
        .check()
        .map_err(|why| why.to_string())
}

const SHAREPOINT_ID: &str = "sharepoint";

fn sharepoint_credential() -> Credential {
    Arc::new(|| fresh_refreshing_token(SHAREPOINT_ID))
}

/// The operator's SharePoint setup check: call Microsoft Graph `/me` with the
/// stored token and report the signed-in account, or why it does not work.
pub fn sharepoint_check() -> Result<String, String> {
    SharepointConnector::new(sharepoint_credential())
        .check()
        .map_err(|why| why.to_string())
}

fn token_is_expired(expires_at: Option<i64>) -> bool {
    match expires_at {
        Some(at) => now_unix() + TOKEN_EXPIRY_SKEW_SECS >= at,
        None => false,
    }
}

fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// The connectors a fresh session enables by default, so a question like "what
/// is the weather" works with no setup. Each call still goes through the
/// permission ladder and the declared-host egress wall, so a default here offers
/// a tool and never opens egress on its own. The client can disable any of them.
/// `WHELK_DEFAULT_CONNECTORS` overrides the set, and an empty value turns it off.
pub fn default_session_connectors() -> Vec<String> {
    default_session_connectors_from(
        std::env::var("WHELK_DEFAULT_CONNECTORS").ok().as_deref(),
        WebSearchConnector::from_env().configured(),
    )
}

fn default_session_connectors_from(
    override_raw: Option<&str>,
    web_search_configured: bool,
) -> Vec<String> {
    if let Some(raw) = override_raw {
        return raw
            .split(',')
            .map(str::trim)
            .filter(|id| !id.is_empty())
            .map(str::to_string)
            .collect();
    }
    let mut ids = vec!["weather".to_string(), "web_fetch".to_string()];
    if web_search_configured {
        ids.push("web_search".to_string());
    }
    ids
}

#[cfg(test)]
mod tests {
    use super::core_tool_source;
    use super::default_session_connectors_from;

    #[test]
    fn the_golden_default_enables_weather_and_web_fetch_without_a_search_provider() {
        assert_eq!(
            default_session_connectors_from(None, false),
            vec!["weather".to_string(), "web_fetch".to_string()]
        );
    }

    #[test]
    fn the_golden_default_adds_web_search_when_a_provider_is_configured() {
        assert_eq!(
            default_session_connectors_from(None, true),
            vec![
                "weather".to_string(),
                "web_fetch".to_string(),
                "web_search".to_string()
            ]
        );
    }

    #[test]
    fn an_operator_list_overrides_the_default_and_an_empty_value_turns_it_off() {
        assert_eq!(
            default_session_connectors_from(Some("weather, markets"), true),
            vec!["weather".to_string(), "markets".to_string()]
        );
        assert!(default_session_connectors_from(Some(""), true).is_empty());
    }

    #[test]
    fn each_first_party_connector_presents_a_manifest_that_matches_its_egress() {
        let ids: Vec<String> = super::catalog().iter().map(|c| c.id.to_string()).collect();
        let registry = super::registry_for(&ids, std::path::PathBuf::from("."));
        let mut checked = 0;
        for entry in super::catalog() {
            let Some(policy) = registry.egress_for(entry.id) else {
                continue;
            };
            let manifest = super::catalog_manifest(&registry, entry.id, entry.display_name);
            assert_eq!(
                manifest.egress,
                super::core_egress(policy),
                "{} manifest egress must equal its Connector::egress()",
                entry.id
            );
            assert_eq!(manifest.placement, whelk_core::plugin::Placement::InProcess);
            assert_eq!(manifest.lifecycle, whelk_core::plugin::Lifecycle::Shared);
            let json = whelk_core::plugin::encode_manifest(&manifest);
            assert_eq!(
                whelk_core::plugin::decode_manifest(&json),
                Some(manifest),
                "{} manifest must round-trip",
                entry.id
            );
            checked += 1;
        }
        assert!(
            checked >= 10,
            "expected many first-party manifests, got {checked}"
        );
    }

    #[test]
    fn a_catalog_manifest_round_trips_with_unknown_fields() {
        let registry = super::registry_for(&["github".to_string()], std::path::PathBuf::from("."));
        let manifest = super::catalog_manifest(&registry, "github", "GitHub");
        let json = whelk_core::plugin::encode_manifest(&manifest);
        let with_extra = json.replace("{\"version\":1", "{\"version\":1,\"future_field\":7");
        assert!(whelk_core::plugin::decode_manifest(&with_extra).is_some());
    }

    #[test]
    fn a_token_is_expired_once_it_is_inside_the_skew_window() {
        let now = super::now_unix();
        assert!(!super::token_is_expired(Some(now + 3600)));
        assert!(super::token_is_expired(Some(now + 10)));
        assert!(super::token_is_expired(Some(now - 100)));
        assert!(!super::token_is_expired(None));
    }

    #[test]
    fn google_workspace_is_catalogued_and_declares_its_egress() {
        let registry = super::registry_for(
            &["google_workspace".to_string()],
            std::path::PathBuf::from("."),
        );
        use whelk_connectors::egress_guard::HostPolicy;
        assert_eq!(
            registry.egress_for("google_workspace"),
            Some(HostPolicy::Declared(vec![
                "gmail.googleapis.com".into(),
                "www.googleapis.com".into(),
                "docs.googleapis.com".into(),
            ]))
        );
    }

    #[test]
    fn drive_says_it_cannot_start_and_notion_is_first_party() {
        let drive = super::mcp_spec("google_drive").expect("catalogued");
        assert!(drive
            .broken
            .is_some_and(|why| why.contains("does not work end to end")));
        assert!(
            super::mcp_spec("notion").is_none(),
            "notion is a first-party in-process connector, not a brought MCP server"
        );
        assert!(super::is_known("notion"), "notion stays in the catalog");
    }

    #[test]
    fn a_browser_connector_takes_no_token_runs_as_a_driver_and_frees_only_reads() {
        let cases: [(&str, &[&str], &[&str]); 2] = [
            (
                "chrome_devtools",
                &["take_snapshot", "list_pages", "list_network_requests"],
                &[
                    "navigate_page",
                    "new_page",
                    "click",
                    "fill",
                    "fill_form",
                    "evaluate_script",
                    "upload_file",
                    "take_heapsnapshot",
                    "performance_start_trace",
                    "lighthouse_audit",
                ],
            ),
            (
                "safari",
                &["list_tabs", "page_info", "get_page_content"],
                &[
                    "navigate_to_url",
                    "create_tab",
                    "close_tab",
                    "evaluate_javascript",
                    "page_interactions",
                    "browser_dialogs",
                    "get_network_request",
                ],
            ),
        ];
        for (id, reads, actions) in cases {
            let spec = super::mcp_spec(id).expect("catalogued");
            assert!(spec.token_env.is_empty(), "{id} needs no token");
            assert_eq!(spec.confinement, super::Confinement::BrowserDriver);
            for read in reads {
                assert!(spec.free_tools.contains(read), "{id}.{read} is a card");
            }
            for action in actions {
                assert!(
                    !spec.free_tools.contains(action),
                    "{id}.{action} acts on the page and stays armed"
                );
            }
            let entry = super::catalog()
                .iter()
                .find(|c| c.id == id)
                .expect("in catalog");
            assert!(entry.badged, "{id} is badged in the transcript");
        }
    }

    #[test]
    fn the_chrome_connector_reports_nothing_to_google_and_redacts_headers() {
        let chrome = super::mcp_spec("chrome_devtools").expect("catalogued");
        assert!(chrome.args.contains(&"--no-usage-statistics"));
        assert!(chrome.args.contains(&"--no-performance-crux"));
        assert!(chrome.args.contains(&"--redact-network-headers"));
        assert!(chrome
            .env
            .contains(&("CHROME_DEVTOOLS_MCP_NO_USAGE_STATISTICS", "1")));
        assert!(chrome
            .env
            .contains(&("CHROME_DEVTOOLS_MCP_NO_UPDATE_CHECKS", "1")));
    }

    #[test]
    fn safari_is_offered_only_where_safari_exists() {
        let safari = super::mcp_spec("safari").expect("catalogued");
        assert_eq!(safari.broken.is_none(), cfg!(target_os = "macos"));
        assert_eq!(
            super::mcp_spec("chrome_devtools")
                .expect("catalogued")
                .broken,
            None
        );
    }

    #[test]
    fn a_token_connector_stays_in_the_sandbox() {
        assert_eq!(
            super::mcp_spec("google_drive")
                .expect("catalogued")
                .confinement,
            super::Confinement::Sandboxed
        );
    }

    #[test]
    fn notion_is_first_party_and_declares_its_host() {
        let registry = super::registry_for(&["notion".to_string()], std::path::PathBuf::from("."));
        use whelk_connectors::egress_guard::HostPolicy;
        assert_eq!(
            registry.egress_for("notion"),
            Some(HostPolicy::Declared(vec!["api.notion.com".into()]))
        );
    }

    #[test]
    fn slack_is_first_party_and_declares_its_host() {
        let registry = super::registry_for(&["slack".to_string()], std::path::PathBuf::from("."));
        use whelk_connectors::egress_guard::HostPolicy;
        assert_eq!(
            registry.egress_for("slack"),
            Some(HostPolicy::Declared(vec!["slack.com".into()]))
        );
        assert!(super::is_known("slack"), "slack stays in the catalog");
        assert!(
            super::mcp_spec("slack").is_none(),
            "slack is a first-party in-process connector, not a brought MCP server"
        );
    }

    #[test]
    fn teams_is_first_party_and_declares_the_graph_host() {
        let registry = super::registry_for(&["teams".to_string()], std::path::PathBuf::from("."));
        use whelk_connectors::egress_guard::HostPolicy;
        assert_eq!(
            registry.egress_for("teams"),
            Some(HostPolicy::Declared(vec!["graph.microsoft.com".into()]))
        );
        assert!(super::is_known("teams"), "teams stays in the catalog");
        assert!(
            super::mcp_spec("teams").is_none(),
            "teams is a first-party in-process connector, not a brought MCP server"
        );
    }

    #[test]
    fn outlook_is_first_party_and_declares_the_graph_host() {
        let registry = super::registry_for(&["outlook".to_string()], std::path::PathBuf::from("."));
        use whelk_connectors::egress_guard::HostPolicy;
        assert_eq!(
            registry.egress_for("outlook"),
            Some(HostPolicy::Declared(vec!["graph.microsoft.com".into()]))
        );
        assert!(super::is_known("outlook"), "outlook stays in the catalog");
        assert!(
            super::mcp_spec("outlook").is_none(),
            "outlook is a first-party in-process connector, not a brought MCP server"
        );
    }

    #[test]
    fn sharepoint_is_first_party_and_declares_the_graph_host() {
        let registry =
            super::registry_for(&["sharepoint".to_string()], std::path::PathBuf::from("."));
        use whelk_connectors::egress_guard::HostPolicy;
        assert_eq!(
            registry.egress_for("sharepoint"),
            Some(HostPolicy::Declared(vec!["graph.microsoft.com".into()]))
        );
        assert!(
            super::is_known("sharepoint"),
            "sharepoint stays in the catalog"
        );
        assert!(
            super::mcp_spec("sharepoint").is_none(),
            "sharepoint is a first-party in-process connector, not a brought MCP server"
        );
    }

    #[test]
    fn a_badged_connector_keeps_its_attribution_on_the_wire() {
        let mapped = core_tool_source(whelk_connectors::ToolSource {
            connector_id: "github".to_string(),
            badged: true,
            tier: None,
        });
        assert_eq!(mapped.connector_id, "github");
        assert!(mapped.badged);
        assert_eq!(mapped.tier, None);
    }

    #[test]
    fn an_unbadged_connector_is_not_badged_on_the_wire() {
        let mapped = core_tool_source(whelk_connectors::ToolSource {
            connector_id: "local_files".to_string(),
            badged: false,
            tier: None,
        });
        assert!(!mapped.badged);
        assert_eq!(mapped.connector_id, "local_files");
    }

    #[test]
    fn a_manifest_tier_rides_to_the_wire_as_its_token() {
        let mapped = core_tool_source(whelk_connectors::ToolSource {
            connector_id: "acmenotes".to_string(),
            badged: true,
            tier: Some("verified".to_string()),
        });
        assert_eq!(mapped.tier.as_deref(), Some("verified"));
    }

    #[test]
    fn an_unknown_tier_token_still_rides_the_wire() {
        let mapped = core_tool_source(whelk_connectors::ToolSource {
            connector_id: "acmenotes".to_string(),
            badged: true,
            tier: Some("platinum".to_string()),
        });
        assert_eq!(mapped.tier.as_deref(), Some("platinum"));
    }
}
