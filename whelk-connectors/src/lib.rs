use std::fmt;
use std::sync::Arc;

pub mod local_files;
pub mod markets;
pub use local_files::LocalFiles;

pub mod container;
pub mod mcp;
pub mod remote_mcp;
pub use mcp::McpConnector;

pub mod child_env;
mod curl_stdin;
pub mod forge;
mod git_push;
pub mod git_update;
pub mod github;
pub use forge::ForgeConnector;
pub use github::GhConnector;

pub mod notebooks;
pub mod openapi;
pub use notebooks::NotebooksConnector;
pub use openapi::OpenApiConnector;

pub use whelk_egress::{egress_guard, egress_proxy};
pub mod feeds;

pub mod browser;
pub mod google_workspace;
pub mod notion;
pub mod outlook;
pub mod sharepoint;
pub mod slack;
pub mod teams;
pub use browser::BrowserConnector;
pub use feeds::FeedsConnector;
pub use google_workspace::GoogleWorkspaceConnector;
pub use markets::MarketsConnector;
pub use notion::NotionConnector;
pub use outlook::OutlookConnector;
pub use sharepoint::SharepointConnector;
pub use slack::SlackConnector;
pub use teams::TeamsConnector;
pub use weather::{PlacesConnector, WeatherConnector};

pub mod cloudflare_search;
pub mod searxng;
pub mod web_search;
pub use cloudflare_search::CloudflareSearch;
pub use searxng::SearxngConnector;
pub use web_search::WebSearchConnector;

pub mod weather;
pub mod web_fetch;
pub use web_fetch::WebFetchConnector;

pub mod memory;
pub use memory::MemoryConnector;

pub mod doc_qa;
pub use doc_qa::DocQaConnector;

pub mod deep_research;

#[cfg(all(test, unix))]
mod stub_process;
pub use deep_research::DeepResearchConnector;

#[derive(Debug, Clone)]
pub struct ConnectorTool {
    pub name: String,
    pub description: String,
    pub parameters_schema: serde_json::Value,
    pub requires_permission: bool,
    pub reaches_third_party: bool,
    pub cost_micros: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolSource {
    pub connector_id: String,
    pub badged: bool,
    pub tier: Option<String>,
}

pub trait Connector: Send + Sync {
    fn id(&self) -> &str;
    fn badged(&self) -> bool;
    fn tools(&self) -> Vec<ConnectorTool>;
    fn call(&self, tool: &str, args: &serde_json::Value) -> Result<String, ConnectorError>;
    /// The same call, given the Work session's workspace, for a connector that
    /// runs a command in the repository (git push, gh pr create). It defaults
    /// to `call`, ignoring the workspace, because most connectors are pure
    /// network or API and never touch the filesystem (WHK-1109).
    fn call_in(
        &self,
        tool: &str,
        args: &serde_json::Value,
        _workspace: &std::path::Path,
    ) -> Result<String, ConnectorError> {
        self.call(tool, args)
    }
    /// The same call, told whether the person uses imperial units, for a
    /// connector that returns unit-bearing output (weather). It defaults to
    /// `call_in`, which ignores it, because most connectors return no units
    /// (WHK-1806). A bool, not the core `UnitSystem`, keeps this crate's
    /// dependency tree lean.
    fn call_with(
        &self,
        tool: &str,
        args: &serde_json::Value,
        workspace: &std::path::Path,
        _imperial: bool,
    ) -> Result<String, ConnectorError> {
        self.call_in(tool, args, workspace)
    }
    fn egress(&self) -> crate::egress_guard::HostPolicy;
    fn healthy(&self) -> bool {
        true
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum ConnectorError {
    UnknownConnector(String),
    UnknownTool(String),
    Unprefixed(String),
    Failed(String),
}

impl fmt::Display for ConnectorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ConnectorError::UnknownConnector(id) => {
                write!(f, "No connector `{id}` is enabled for this conversation.")
            }
            ConnectorError::UnknownTool(t) => write!(f, "No such connector tool: {t}"),
            ConnectorError::Unprefixed(name) => {
                write!(f, "`{name}` is not a `<connector>.<tool>` name.")
            }
            ConnectorError::Failed(why) => write!(f, "{why}"),
        }
    }
}

impl std::error::Error for ConnectorError {}

#[derive(Debug, Clone)]
pub struct AdvertisedTool {
    pub name: String,
    pub description: String,
    pub cost_micros: Option<u64>,
    pub parameters_schema: serde_json::Value,
    pub requires_permission: bool,
    pub reaches_third_party: bool,
}

#[derive(Debug, Clone, Default)]
pub struct ToolCuration {
    hidden: std::collections::HashSet<String>,
    renamed: std::collections::HashMap<String, String>,
    described: std::collections::HashMap<String, String>,
}

impl ToolCuration {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn hide(mut self, original: impl Into<String>) -> Self {
        self.hidden.insert(original.into());
        self
    }

    pub fn rename(mut self, original: impl Into<String>, exposed: impl Into<String>) -> Self {
        self.renamed.insert(original.into(), exposed.into());
        self
    }

    pub fn describe(mut self, original: impl Into<String>, description: impl Into<String>) -> Self {
        self.described.insert(original.into(), description.into());
        self
    }

    fn is_hidden(&self, original: &str) -> bool {
        self.hidden.contains(original)
    }

    fn exposed_name(&self, original: &str) -> String {
        self.renamed
            .get(original)
            .cloned()
            .unwrap_or_else(|| original.to_string())
    }

    fn original_name<'a>(&'a self, exposed: &'a str) -> Option<&'a str> {
        if let Some((original, _)) = self.renamed.iter().find(|(_, e)| e.as_str() == exposed) {
            return Some(original);
        }
        if self.renamed.contains_key(exposed) {
            return None;
        }
        Some(exposed)
    }

    fn description_for(&self, original: &str, default: String) -> String {
        self.described.get(original).cloned().unwrap_or(default)
    }
}

struct Entry {
    connector: Arc<dyn Connector>,
    curation: ToolCuration,
    tier: Option<String>,
}

#[derive(Default)]
pub struct ConnectorRegistry {
    connectors: Vec<Entry>,
    read_only: std::collections::HashSet<String>,
}

impl ConnectorRegistry {
    pub fn new() -> Self {
        ConnectorRegistry::default()
    }

    pub fn grant_read_only(&mut self, connector_id: impl Into<String>) {
        self.read_only.insert(connector_id.into());
    }
}

/// Why a connector was not registered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RegisterError {
    /// A connector with this id is already in the registry. The first one
    /// keeps the id; the second is not advertised, dispatched or flagged.
    DuplicateId(String),
}

impl std::fmt::Display for RegisterError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RegisterError::DuplicateId(id) => write!(
                f,
                "connector id `{id}` is already registered. Ids are unique in a registry; a \
                 second one would be advertised under the first one's prefix and never reached."
            ),
        }
    }
}

impl std::error::Error for RegisterError {}

impl ConnectorRegistry {
    pub fn register(&mut self, connector: Arc<dyn Connector>) -> Result<(), RegisterError> {
        self.register_curated(connector, ToolCuration::new())
    }

    pub fn register_curated(
        &mut self,
        connector: Arc<dyn Connector>,
        curation: ToolCuration,
    ) -> Result<(), RegisterError> {
        self.refuse_duplicate(connector.id())?;
        self.connectors.push(Entry {
            connector,
            curation,
            tier: None,
        });
        Ok(())
    }

    pub fn register_tiered(
        &mut self,
        connector: Arc<dyn Connector>,
        tier: Option<String>,
    ) -> Result<(), RegisterError> {
        self.refuse_duplicate(connector.id())?;
        self.connectors.push(Entry {
            connector,
            curation: ToolCuration::new(),
            tier,
        });
        Ok(())
    }

    /// Ids are unique in a registry, in release as in debug (RD-848). Before
    /// this the only guard was a `debug_assert!`, compiled out of the build
    /// that ships: a second connector with a first one's id was pushed
    /// silently, and while dispatch and the permission flags resolved to the
    /// first, `advertised_tools` emitted both under the shared prefix.
    fn refuse_duplicate(&self, id: &str) -> Result<(), RegisterError> {
        if self.connectors.iter().any(|e| e.connector.id() == id) {
            return Err(RegisterError::DuplicateId(id.to_string()));
        }
        Ok(())
    }

    pub fn advertised_tools(&self) -> Vec<AdvertisedTool> {
        self.connectors
            .iter()
            .flat_map(|e| {
                let id = e.connector.id().to_string();
                let curation = &e.curation;
                let read_only = self.read_only.contains(&id);
                e.connector
                    .tools()
                    .into_iter()
                    .filter(move |t| !curation.is_hidden(&t.name))
                    .filter(move |t| !(read_only && t.requires_permission))
                    .map(move |t| AdvertisedTool {
                        name: format!("{id}.{}", curation.exposed_name(&t.name)),
                        description: curation.description_for(&t.name, t.description),
                        parameters_schema: t.parameters_schema,
                        requires_permission: t.requires_permission,
                        reaches_third_party: t.reaches_third_party,
                        cost_micros: t.cost_micros,
                    })
            })
            .collect()
    }

    pub fn owns(&self, prefixed_name: &str) -> bool {
        split(prefixed_name)
            .map(|(id, _)| self.connectors.iter().any(|e| e.connector.id() == id))
            .unwrap_or(false)
    }

    pub fn source_for(&self, prefixed_name: &str) -> Option<ToolSource> {
        let (id, _) = split(prefixed_name)?;
        self.connectors
            .iter()
            .find(|e| e.connector.id() == id)
            .map(|e| ToolSource {
                connector_id: e.connector.id().to_string(),
                badged: e.connector.badged(),
                tier: e.tier.clone(),
            })
    }

    pub fn egress_for(&self, connector_id: &str) -> Option<crate::egress_guard::HostPolicy> {
        self.connectors
            .iter()
            .find(|e| e.connector.id() == connector_id)
            .map(|e| e.connector.egress())
    }

    pub fn requires_permission(&self, prefixed_name: &str) -> bool {
        self.tool_flag(prefixed_name, |t| t.requires_permission)
    }

    pub fn cost_micros(&self, prefixed_name: &str) -> Option<u64> {
        let (id, exposed) = split(prefixed_name)?;
        let entry = self.connectors.iter().find(|e| e.connector.id() == id)?;
        let original = entry.curation.original_name(exposed)?;
        entry
            .connector
            .tools()
            .iter()
            .find(|t| t.name == original)
            .and_then(|t| t.cost_micros)
    }

    pub fn reaches_third_party(&self, prefixed_name: &str) -> bool {
        self.tool_flag(prefixed_name, |t| t.reaches_third_party)
    }

    fn tool_flag(&self, prefixed_name: &str, read: impl Fn(&ConnectorTool) -> bool) -> bool {
        let Some((id, exposed)) = split(prefixed_name) else {
            return true;
        };
        match self.connectors.iter().find(|e| e.connector.id() == id) {
            Some(e) => {
                let Some(original) = e.curation.original_name(exposed) else {
                    return true;
                };
                if e.curation.is_hidden(original) {
                    return true;
                }
                e.connector
                    .tools()
                    .iter()
                    .find(|t| t.name == original)
                    .map(read)
                    .unwrap_or(true)
            }
            None => true,
        }
    }

    pub fn dispatch(
        &self,
        prefixed_name: &str,
        args: &serde_json::Value,
        workspace: &std::path::Path,
    ) -> Result<String, ConnectorError> {
        self.dispatch_units(prefixed_name, args, workspace, false)
    }

    pub fn dispatch_units(
        &self,
        prefixed_name: &str,
        args: &serde_json::Value,
        workspace: &std::path::Path,
        imperial: bool,
    ) -> Result<String, ConnectorError> {
        let Some((id, exposed)) = split(prefixed_name) else {
            return Err(ConnectorError::Unprefixed(prefixed_name.to_string()));
        };
        let entry = self
            .connectors
            .iter()
            .find(|e| e.connector.id() == id)
            .ok_or_else(|| ConnectorError::UnknownConnector(id.to_string()))?;
        let original = entry
            .curation
            .original_name(exposed)
            .filter(|original| !entry.curation.is_hidden(original))
            .ok_or_else(|| ConnectorError::UnknownTool(prefixed_name.to_string()))?;
        let writes = || {
            entry
                .connector
                .tools()
                .iter()
                .find(|t| t.name == original)
                .is_none_or(|t| t.requires_permission)
        };
        if self.read_only.contains(id) && writes() {
            return Err(ConnectorError::Failed(format!(
                "`{prefixed_name}` writes, and {id} has a read-only grant on this server, so it did not run. To let it write, change the access of {id} to read and write in Connectors."
            )));
        }
        entry
            .connector
            .call_with(original, args, workspace, imperial)
    }
}

fn split(prefixed: &str) -> Option<(&str, &str)> {
    let (id, tool) = prefixed.split_once('.')?;
    (!id.is_empty() && !tool.is_empty()).then_some((id, tool))
}

#[cfg(test)]
mod egress_declaration_tests {
    use crate::egress_guard::HostPolicy;
    use crate::Connector;

    #[test]
    fn the_github_connector_is_bound_to_github() {
        let policy = crate::github::GhConnector::new().egress();
        assert!(policy.admits("api.github.com"));
        assert!(policy.admits("objects.githubusercontent.com"));
        assert!(
            !policy.admits("evil.example"),
            "an undeclared public host must be refused before the permission gate"
        );
        assert!(!policy.admits("attacker.tld"));
        assert!(!policy.admits("api.gitlab.com"));
    }

    #[test]
    fn the_weather_connector_is_bound_to_open_meteo() {
        let policy = crate::weather::WeatherConnector::new().egress();
        assert!(policy.admits("api.open-meteo.com"));
        assert!(policy.admits("geocoding-api.open-meteo.com"));
        assert!(!policy.admits("example.com"));
        assert!(!policy.admits("open-meteo.com"));
    }

    #[test]
    fn the_google_workspace_connector_is_bound_to_the_three_google_api_hosts() {
        let policy =
            crate::google_workspace::GoogleWorkspaceConnector::new(std::sync::Arc::new(|| None))
                .egress();
        assert!(policy.admits("gmail.googleapis.com"));
        assert!(policy.admits("www.googleapis.com"));
        assert!(policy.admits("docs.googleapis.com"));
        assert!(!policy.admits("googleapis.com"));
        assert!(!policy.admits("accounts.google.com"));
        assert!(!policy.admits("evil.example"));
    }

    #[test]
    fn the_markets_connector_is_bound_to_frankfurter() {
        let policy = crate::markets::MarketsConnector::new().egress();
        assert!(policy.admits("api.frankfurter.dev"));
        assert!(!policy.admits("example.com"));
        assert!(!policy.admits("frankfurter.dev"));
    }

    #[test]
    fn the_news_connector_is_bounded_by_its_configuration() {
        let policy = crate::feeds::FeedsConnector::new(vec![]).egress();
        assert_eq!(policy, HostPolicy::Configured);
    }

    #[test]
    fn the_local_files_connector_reaches_nothing() {
        let policy = crate::local_files::LocalFiles::new(std::path::PathBuf::from(".")).egress();
        assert_eq!(policy, HostPolicy::NoHost);
        assert!(!policy.admits("example.com"));
    }

    #[test]
    fn the_caller_named_connectors_are_bound_by_the_permission_scope() {
        assert_eq!(
            crate::web_fetch::WebFetchConnector::new().egress(),
            HostPolicy::CallerNamed
        );
        assert_eq!(
            crate::browser::BrowserConnector::new().egress(),
            HostPolicy::CallerNamed
        );
        assert_eq!(
            crate::deep_research::DeepResearchConnector::from_env().egress(),
            HostPolicy::CallerNamed,
            "it fetches the hosts its search results name"
        );
    }

    #[test]
    fn the_registry_answers_each_connector_egress_as_built() {
        let mut registry = crate::ConnectorRegistry::new();
        registry
            .register(std::sync::Arc::new(crate::markets::MarketsConnector::new()))
            .expect("registers");
        assert_eq!(
            registry.egress_for("markets"),
            Some(HostPolicy::Declared(vec!["api.frankfurter.dev".into()]))
        );
        assert_eq!(registry.egress_for("weather"), None);
    }

    #[test]
    fn the_configured_endpoint_connectors_say_so() {
        assert_eq!(
            crate::searxng::SearxngConnector::from_env().egress(),
            HostPolicy::Configured
        );
    }
}

#[cfg(test)]
mod github_operator_env_tests {
    use crate::egress_guard::HostPolicy;
    use crate::Connector;

    #[test]
    fn the_declaration_follows_gh_host_when_the_operator_set_one() {
        unsafe { std::env::set_var("GH_HOST", "github.acme.com") };
        let policy = crate::github::GhConnector::new().egress();
        unsafe { std::env::remove_var("GH_HOST") };

        assert!(policy.admits("github.acme.com"));
        assert!(policy.admits("api.github.com"));
        assert!(!policy.admits("evil.example"));

        let plain = crate::github::GhConnector::new().egress();
        assert!(!plain.admits("github.acme.com"));
        assert_eq!(
            plain,
            HostPolicy::Declared(vec![
                "api.github.com".into(),
                "github.com".into(),
                "*.githubusercontent.com".into(),
                "uploads.github.com".into(),
            ])
        );
    }
}
