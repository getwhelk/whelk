use crate::cloudflare_search::CloudflareSearch;
use crate::egress_guard::HostPolicy;
use crate::searxng::{format_hits, SearchHit, SearxngConnector};
use crate::{Connector, ConnectorError, ConnectorTool};

enum Backend {
    Searxng(SearxngConnector),
    Cloudflare(CloudflareSearch),
}

pub struct WebSearchConnector {
    backend: Backend,
}

impl WebSearchConnector {
    pub fn from_env() -> Self {
        let provider = std::env::var("WHELK_WEB_SEARCH_PROVIDER")
            .ok()
            .map(|value| value.trim().to_ascii_lowercase());
        let backend = match provider.as_deref() {
            Some("cloudflare") => Backend::Cloudflare(CloudflareSearch::from_env()),
            _ => Backend::Searxng(SearxngConnector::from_env()),
        };
        WebSearchConnector { backend }
    }

    #[cfg(test)]
    fn with_backend(backend: Backend) -> Self {
        WebSearchConnector { backend }
    }

    fn search_hits(&self, query: &str) -> Result<Vec<SearchHit>, ConnectorError> {
        match &self.backend {
            Backend::Searxng(searxng) => searxng.search_hits(query),
            Backend::Cloudflare(cloudflare) => cloudflare.search_hits(query),
        }
    }

    /// True when a provider is configured, so web search can answer rather than
    /// dead-end at call time. A fresh server enables web search by default only
    /// when this holds.
    pub fn configured(&self) -> bool {
        match &self.backend {
            Backend::Searxng(searxng) => searxng.configured(),
            Backend::Cloudflare(cloudflare) => cloudflare.configured(),
        }
    }
}

impl Connector for WebSearchConnector {
    fn id(&self) -> &str {
        "web_search"
    }

    fn badged(&self) -> bool {
        true
    }

    fn egress(&self) -> HostPolicy {
        match &self.backend {
            Backend::Searxng(_) => HostPolicy::Configured,
            Backend::Cloudflare(_) => {
                HostPolicy::Declared(vec![crate::cloudflare_search::HOST.to_string()])
            }
        }
    }

    fn tools(&self) -> Vec<ConnectorTool> {
        let description = match &self.backend {
            Backend::Searxng(_) => {
                "Search the web via the hub's private SearXNG. Returns a list of results (title, \
                 URL, snippet). Use for current events, facts to verify, or docs."
            }
            Backend::Cloudflare(_) => {
                "Search the web via Cloudflare Web Search, a cloud provider the operator turned \
                 on. Returns a list of results (title, URL, snippet). Use for current events, \
                 facts to verify, or docs."
            }
        };
        vec![ConnectorTool {
            name: "search".to_string(),
            description: description.to_string(),
            parameters_schema: serde_json::json!({
                "type": "object",
                "properties": {
                    "query": { "type": "string", "description": "the search query" }
                },
                "required": ["query"]
            }),
            requires_permission: false,
            reaches_third_party: true,
            cost_micros: None,
        }]
    }

    fn call(&self, tool: &str, args: &serde_json::Value) -> Result<String, ConnectorError> {
        if tool != "search" {
            return Err(ConnectorError::UnknownTool(tool.to_string()));
        }
        let query = args.get("query").and_then(|v| v.as_str()).unwrap_or("");
        Ok(format_hits(&self.search_hits(query)?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn searxng_is_the_default_and_its_egress_is_configured() {
        let connector = WebSearchConnector::from_env();
        assert_eq!(connector.egress(), HostPolicy::Configured);
        assert_eq!(connector.id(), "web_search");
        assert!(connector.badged());
    }

    #[test]
    fn the_cloudflare_backend_declares_the_cloudflare_host() {
        let connector =
            WebSearchConnector::with_backend(Backend::Cloudflare(CloudflareSearch::from_env()));
        assert_eq!(
            connector.egress(),
            HostPolicy::Declared(vec!["api.cloudflare.com".to_string()])
        );
    }

    #[test]
    fn an_unknown_tool_is_rejected() {
        let connector =
            WebSearchConnector::with_backend(Backend::Searxng(SearxngConnector::new(None)));
        assert!(matches!(
            connector.call("browse", &serde_json::json!({})),
            Err(ConnectorError::UnknownTool(_))
        ));
    }
}
