use crate::{Connector, ConnectorError, ConnectorTool};

const MAX_RESULTS: usize = 10;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchHit {
    pub title: String,
    pub url: String,
    pub snippet: String,
}

pub struct SearxngConnector {
    endpoint: Option<String>,
    curl: String,
    id: String,
}

impl SearxngConnector {
    pub fn from_env() -> Self {
        SearxngConnector {
            endpoint: std::env::var("WHELK_SEARXNG_URL")
                .ok()
                .filter(|s| !s.trim().is_empty()),
            curl: "curl".to_string(),
            id: "web_search".to_string(),
        }
    }

    pub fn new(endpoint: Option<String>) -> Self {
        SearxngConnector {
            endpoint,
            curl: "curl".to_string(),
            id: "web_search".to_string(),
        }
    }

    /// The same connector under a chosen id, so a SearXNG container plugin
    /// serves under its own plugin id rather than the first-party web_search id.
    pub fn with_id(endpoint: Option<String>, id: impl Into<String>) -> Self {
        SearxngConnector {
            endpoint,
            curl: "curl".to_string(),
            id: id.into(),
        }
    }

    /// True when an endpoint is set, so web search can answer rather than
    /// dead-end at call time.
    pub fn configured(&self) -> bool {
        self.endpoint.is_some()
    }

    pub fn with_curl(endpoint: Option<String>, curl: impl Into<String>) -> Self {
        SearxngConnector {
            endpoint,
            curl: curl.into(),
            id: "web_search".to_string(),
        }
    }
}

impl Connector for SearxngConnector {
    fn egress(&self) -> crate::egress_guard::HostPolicy {
        crate::egress_guard::HostPolicy::Configured
    }

    fn id(&self) -> &str {
        &self.id
    }

    fn badged(&self) -> bool {
        true
    }

    fn tools(&self) -> Vec<ConnectorTool> {
        vec![ConnectorTool {
            name: "search".to_string(),
            description: "Search the web via the hub's private SearXNG. Returns a list of results \
                 (title, URL, snippet). Use for current events, facts to verify, or docs."
                .to_string(),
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

impl SearxngConnector {
    pub fn search_hits(&self, query: &str) -> Result<Vec<SearchHit>, ConnectorError> {
        let query = query.trim();
        if query.is_empty() {
            return Err(ConnectorError::Failed("`query` is required.".to_string()));
        }
        let Some(endpoint) = self.endpoint.as_deref() else {
            return Err(ConnectorError::Failed(
                "Web search isn't configured on this hub — set WHELK_SEARXNG_URL to your \
                 self-hosted SearXNG endpoint (e.g. http://127.0.0.1:8888)."
                    .to_string(),
            ));
        };
        parse_hits(&self.fetch_search_body(endpoint, query)?)
    }

    fn fetch_search_body(&self, endpoint: &str, query: &str) -> Result<String, ConnectorError> {
        let url = format!("{}/search", endpoint.trim_end_matches('/'));
        let guard = crate::egress_guard::curl_guard_args(&url).map_err(ConnectorError::Failed)?;
        let mut command = crate::child_env::command(&self.curl);
        command.args(&guard);
        command.args([
            "-sS",
            "--connect-timeout",
            "5",
            "--max-time",
            "15",
            "--max-filesize",
            "10485760",
            "--proto",
            "=http,https",
        ]);
        command.args([
            "-G",
            "--data-urlencode",
            &format!("q={query}"),
            "-d",
            "format=json",
            &url,
        ]);
        let output = command.output().map_err(|e| {
            ConnectorError::Failed(format!("couldn't run curl for web search: {e}"))
        })?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            let detail = stderr.trim();
            return Err(ConnectorError::Failed(if detail.is_empty() {
                format!(
                    "web search request to {url} failed — is the SearXNG endpoint reachable \
                     from the hub?"
                )
            } else {
                format!("web search request failed: {detail}")
            }));
        }
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    }
}

fn parse_hits(body: &str) -> Result<Vec<SearchHit>, ConnectorError> {
    let value: serde_json::Value = serde_json::from_str(body).map_err(|e| {
        ConnectorError::Failed(format!(
            "SearXNG answered something that is not JSON. Enable `json` under `search.formats` in its settings.yml (the default is html only); a public instance will not, so run your own. ({e})"
        ))
    })?;
    let results = value
        .get("results")
        .and_then(|r| r.as_array())
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    Ok(results
        .iter()
        .take(MAX_RESULTS)
        .map(|r| SearchHit {
            title: r
                .get("title")
                .and_then(|x| x.as_str())
                .unwrap_or("(no title)")
                .to_string(),
            url: r
                .get("url")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_string(),
            snippet: r
                .get("content")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .trim()
                .to_string(),
        })
        .collect())
}

pub(crate) fn format_hits(hits: &[SearchHit]) -> String {
    if hits.is_empty() {
        return "No results.".to_string();
    }
    let mut out = String::new();
    for h in hits {
        out.push_str(&format!("- {}\n  {}\n", h.title, h.url));
        if !h.snippet.is_empty() {
            out.push_str(&format!("  {}\n", h.snippet));
        }
    }
    out.trim_end().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn search_parses_results() {
        let json = r#"{"results":[{"title":"Rust","url":"https://rust-lang.org","content":"A language"},{"title":"Cargo","url":"https://doc.rust-lang.org/cargo","content":""}]}"#;
        let out = crate::stub_process::with_stub(
            "curl-stub",
            &format!("cat <<'EOF'\n{json}\nEOF\n"),
            |stub| {
                SearxngConnector::with_curl(
                    Some("http://localhost:8888".into()),
                    stub.to_string_lossy().to_string(),
                )
                .call("search", &serde_json::json!({ "query": "rust lang" }))
            },
        )
        .unwrap();
        assert!(out.contains("Rust"));
        assert!(out.contains("https://rust-lang.org"));
        assert!(out.contains("A language"));
        assert!(out.contains("https://doc.rust-lang.org/cargo"));
    }

    #[cfg(unix)]
    #[test]
    fn search_hits_returns_structured_results() {
        let json = r#"{"results":[{"title":"Rust","url":"https://rust-lang.org","content":" A language "},{"title":"Cargo","url":"https://doc.rust-lang.org/cargo","content":""}]}"#;
        let hits = crate::stub_process::with_stub(
            "curl-stub",
            &format!("cat <<'EOF'\n{json}\nEOF\n"),
            |stub| {
                SearxngConnector::with_curl(
                    Some("http://localhost:8888".into()),
                    stub.to_string_lossy().to_string(),
                )
                .search_hits("rust lang")
            },
        )
        .unwrap();
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].title, "Rust");
        assert_eq!(hits[0].url, "https://rust-lang.org");
        assert_eq!(hits[0].snippet, "A language");
        assert_eq!(hits[1].snippet, "");
    }

    #[cfg(unix)]
    #[test]
    fn search_reports_no_results() {
        let out =
            crate::stub_process::with_stub("curl-stub", "printf '{\"results\":[]}'\n", |stub| {
                SearxngConnector::with_curl(
                    Some("http://localhost:8888".into()),
                    stub.to_string_lossy().to_string(),
                )
                .call("search", &serde_json::json!({ "query": "asdfqwer" }))
            })
            .unwrap();
        assert_eq!(out, "No results.");
    }

    #[test]
    fn search_without_an_endpoint_is_actionable() {
        let c = SearxngConnector::new(None);
        let err = c
            .call("search", &serde_json::json!({ "query": "x" }))
            .unwrap_err();
        assert!(
            matches!(err, ConnectorError::Failed(ref m) if m.contains("WHELK_SEARXNG_URL")),
            "{err:?}"
        );
    }

    #[test]
    fn search_requires_a_query() {
        let c = SearxngConnector::new(Some("http://localhost:8888".into()));
        let err = c
            .call("search", &serde_json::json!({ "query": "  " }))
            .unwrap_err();
        assert!(
            matches!(err, ConnectorError::Failed(ref m) if m.contains("query")),
            "{err:?}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_curl_failure_surfaces_an_actionable_error() {
        let err = crate::stub_process::with_stub(
            "curl-stub",
            "echo 'could not resolve host' 1>&2\nexit 6\n",
            |stub| {
                SearxngConnector::with_curl(
                    Some("http://localhost:8888".into()),
                    stub.to_string_lossy().to_string(),
                )
                .call("search", &serde_json::json!({ "query": "x" }))
            },
        )
        .unwrap_err();
        assert!(
            matches!(err, ConnectorError::Failed(ref m) if m.contains("could not resolve host")),
            "{err:?}"
        );
        let refused = SearxngConnector::new(Some("http://169.254.169.254".into()))
            .call("search", &serde_json::json!({ "query": "x" }))
            .unwrap_err();
        assert!(
            matches!(refused, ConnectorError::Failed(ref m) if m.contains("cloud-metadata")),
            "{refused:?}"
        );
    }

    #[test]
    fn unknown_tool_is_rejected() {
        let c = SearxngConnector::new(Some("http://localhost:8888".into()));
        assert!(matches!(
            c.call("browse", &serde_json::json!({})),
            Err(ConnectorError::UnknownTool(_))
        ));
    }
}
