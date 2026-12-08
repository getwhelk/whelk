use crate::searxng::SearxngConnector;
use crate::web_fetch::WebFetchConnector;
use crate::{Connector, ConnectorError, ConnectorTool};

const DEFAULT_SOURCES: usize = 3;
const MAX_SOURCES: usize = 8;
const EXCERPT_CHARS: usize = 1500;

pub struct DeepResearchConnector {
    search: SearxngConnector,
    fetch: WebFetchConnector,
}

impl DeepResearchConnector {
    pub fn from_env() -> Self {
        DeepResearchConnector {
            search: SearxngConnector::from_env(),
            fetch: WebFetchConnector::new(),
        }
    }

    #[cfg(test)]
    fn with(search: SearxngConnector, fetch: WebFetchConnector) -> Self {
        DeepResearchConnector { search, fetch }
    }
}

impl Default for DeepResearchConnector {
    fn default() -> Self {
        Self::from_env()
    }
}

impl Connector for DeepResearchConnector {
    fn egress(&self) -> crate::egress_guard::HostPolicy {
        // It searches through the configured SearXNG and then fetches whatever
        // the results name, so the honest declaration is the wider of the two.
        crate::egress_guard::HostPolicy::CallerNamed
    }

    fn id(&self) -> &str {
        "deep_research"
    }

    fn badged(&self) -> bool {
        true
    }

    fn tools(&self) -> Vec<ConnectorTool> {
        vec![ConnectorTool {
            name: "research".to_string(),
            description: "Research a question: searches the web and fetches the top sources, \
                          returning a numbered source digest (title / url / excerpt) to ground a \
                          cited answer. Synthesize the answer yourself and cite the [n] sources."
                .to_string(),
            parameters_schema: serde_json::json!({
                "type": "object",
                "properties": {
                    "question": { "type": "string", "description": "the research question" },
                    "max_sources": {
                        "type": "integer",
                        "description": "how many top results to fetch (default 3, max 8)"
                    }
                },
                "required": ["question"]
            }),
            requires_permission: false,
            reaches_third_party: true,
            cost_micros: None,
        }]
    }

    fn call(&self, tool: &str, args: &serde_json::Value) -> Result<String, ConnectorError> {
        if tool != "research" {
            return Err(ConnectorError::UnknownTool(tool.to_string()));
        }
        let question = args
            .get("question")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        if question.is_empty() {
            return Err(ConnectorError::Failed(
                "`question` is required.".to_string(),
            ));
        }
        let max_sources = args
            .get("max_sources")
            .and_then(|v| v.as_u64())
            .map(|n| (n as usize).clamp(1, MAX_SOURCES))
            .unwrap_or(DEFAULT_SOURCES);

        let hits = self.search.search_hits(&question)?;
        if hits.is_empty() {
            return Ok(format!("No search results for: {question}"));
        }

        let selected: Vec<_> = hits
            .iter()
            .filter(|h| !h.url.is_empty())
            .take(max_sources)
            .collect();
        if selected.is_empty() {
            return Ok(format!("No fetchable search results for: {question}"));
        }
        let excerpts: Vec<String> = std::thread::scope(|scope| {
            let handles: Vec<_> = selected
                .iter()
                .map(|hit| {
                    let fetch = &self.fetch;
                    let url = hit.url.clone();
                    scope.spawn(move || {
                        match fetch.call("fetch", &serde_json::json!({ "url": url })) {
                            Ok(body) => truncate(&clean(&body), EXCERPT_CHARS),
                            Err(e) => format!("(couldn't fetch: {e})"),
                        }
                    })
                })
                .collect();
            handles
                .into_iter()
                .map(|h| h.join().unwrap_or_else(|_| "(fetch failed)".to_string()))
                .collect()
        });
        let mut digest = format!("Research digest for: {question}\n");
        for (i, (hit, excerpt)) in selected.iter().zip(excerpts).enumerate() {
            let n = i + 1;
            digest.push_str(&format!("\n[{n}] {}\n{}\n{excerpt}\n", hit.title, hit.url));
        }
        digest.push_str(
            "\nSynthesize a concise answer to the question from these sources and cite them as [n].",
        );
        Ok(digest)
    }
}

fn clean(body: &str) -> String {
    body.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let cut: String = s.chars().take(max).collect();
    format!("{cut}…")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn research_builds_a_cited_digest() {
        let search_json = r#"{"results":[{"title":"First","url":"https://a.example/x","content":"s1"},{"title":"Second","url":"https://b.example/y","content":"s2"}]}"#;
        let out = crate::stub_process::with_stubs(
            &[
                ("dr-search", &format!("cat <<'EOF'\n{search_json}\nEOF\n")),
                ("dr-fetch", "echo \"PAGE for $*\"\n"),
            ],
            |stubs| {
                let search = SearxngConnector::with_curl(
                    Some("http://localhost".into()),
                    stubs[0].to_string_lossy().to_string(),
                );
                let fetch = WebFetchConnector::stub(stubs[1].to_string_lossy().to_string());
                DeepResearchConnector::with(search, fetch)
                    .call("research", &serde_json::json!({ "question": "what is x?" }))
            },
        )
        .unwrap();
        assert!(out.contains("Research digest for: what is x?"));
        assert!(out.contains("[1] First") && out.contains("https://a.example/x"));
        assert!(out.contains("[2] Second") && out.contains("https://b.example/y"));
        assert!(out.contains("PAGE for") && out.contains("a.example"));
        assert!(out.contains("cite them as [n]"));
    }

    #[cfg(unix)]
    #[test]
    fn research_with_no_results_is_actionable() {
        let out =
            crate::stub_process::with_stub("dr-search", "printf '{\"results\":[]}'\n", |stub| {
                let search = SearxngConnector::with_curl(
                    Some("http://localhost".into()),
                    stub.to_string_lossy().to_string(),
                );
                let fetch = WebFetchConnector::stub("true");
                DeepResearchConnector::with(search, fetch)
                    .call("research", &serde_json::json!({ "question": "asdfqwer" }))
            })
            .unwrap();
        assert!(out.contains("No search results"));
    }

    #[test]
    fn validation_and_unknown_tool() {
        let dr = DeepResearchConnector::with(
            SearxngConnector::new(None),
            WebFetchConnector::stub("true"),
        );
        assert!(dr.call("research", &serde_json::json!({})).is_err());
        assert!(matches!(
            dr.call("investigate", &serde_json::json!({ "question": "x" })),
            Err(ConnectorError::UnknownTool(_))
        ));
    }
}
