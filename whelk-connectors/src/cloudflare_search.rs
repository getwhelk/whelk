use std::sync::OnceLock;

use crate::searxng::SearchHit;
use crate::ConnectorError;

pub const HOST: &str = "api.cloudflare.com";

const MAX_RESULTS: u64 = 10;

static TOKEN: OnceLock<Option<String>> = OnceLock::new();

pub fn secret_env_names() -> &'static [&'static str] {
    &["WHELK_CLOUDFLARE_WEBSEARCH_TOKEN"]
}

pub fn install_token_from_env() {
    let _ = TOKEN.set(env_value("WHELK_CLOUDFLARE_WEBSEARCH_TOKEN"));
}

fn installed_token() -> Option<String> {
    match TOKEN.get() {
        Some(held) => held.clone(),
        None => env_value("WHELK_CLOUDFLARE_WEBSEARCH_TOKEN"),
    }
}

fn env_value(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

pub struct CloudflareSearch {
    account: Option<String>,
    token: Option<String>,
    gateway: String,
    backend: Option<String>,
    curl: String,
}

impl CloudflareSearch {
    pub fn from_env() -> Self {
        CloudflareSearch {
            account: env_value("WHELK_CLOUDFLARE_WEBSEARCH_ACCOUNT"),
            token: installed_token(),
            gateway: env_value("WHELK_CLOUDFLARE_WEBSEARCH_GATEWAY")
                .unwrap_or_else(|| "default".to_string()),
            backend: env_value("WHELK_CLOUDFLARE_WEBSEARCH_BACKEND"),
            curl: "curl".to_string(),
        }
    }

    pub fn configured(&self) -> bool {
        self.account.is_some() && self.token.is_some()
    }

    pub fn from_parts(
        account: &str,
        token: &str,
        gateway: Option<&str>,
        backend: Option<&str>,
    ) -> Self {
        CloudflareSearch {
            account: Some(account.trim().to_string()),
            token: Some(token.trim().to_string()),
            gateway: gateway
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .unwrap_or("default")
                .to_string(),
            backend: backend
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_string),
            curl: "curl".to_string(),
        }
    }

    #[cfg(test)]
    pub(crate) fn stub(account: &str, token: &str, curl: impl Into<String>) -> Self {
        CloudflareSearch {
            account: Some(account.to_string()),
            token: Some(token.to_string()),
            gateway: "default".to_string(),
            backend: None,
            curl: curl.into(),
        }
    }

    pub fn search_hits(&self, query: &str) -> Result<Vec<SearchHit>, ConnectorError> {
        let query = query.trim();
        if query.is_empty() {
            return Err(ConnectorError::Failed("`query` is required.".to_string()));
        }
        let (Some(account), Some(token)) = (self.account.as_deref(), self.token.as_deref()) else {
            return Err(ConnectorError::Failed(
                "Cloudflare web search is not set up. Set WHELK_CLOUDFLARE_WEBSEARCH_ACCOUNT and \
                 WHELK_CLOUDFLARE_WEBSEARCH_TOKEN, or set WHELK_WEB_SEARCH_PROVIDER back to \
                 searxng."
                    .to_string(),
            ));
        };
        let url = format!("https://{HOST}/client/v4/accounts/{account}/ai/websearch/");
        let mut body = serde_json::json!({
            "query": query,
            "limit": MAX_RESULTS,
            "options": { "gateway": { "id": self.gateway } },
        });
        if let Some(backend) = &self.backend {
            body["provider"] = serde_json::Value::String(backend.clone());
        }
        let auth = format!("Authorization: Bearer {token}");
        let config = crate::openapi::request_config(&url, "POST", Some(&auth), Some(&body));
        let (status, text) =
            crate::openapi::run_curl(&self.curl, &url, &config).map_err(ConnectorError::Failed)?;
        parse_response(status, &text)
    }
}

fn parse_response(status: u16, text: &str) -> Result<Vec<SearchHit>, ConnectorError> {
    let setup_hint = "Check the account id, the API token scopes (Workers AI read and AI Gateway \
         read), and the gateway id.";
    let value: serde_json::Value = serde_json::from_str(text).map_err(|_| {
        ConnectorError::Failed(format!(
            "Cloudflare web search answered something that is not JSON (HTTP {status}). {setup_hint}"
        ))
    })?;
    if status != 200 {
        let detail = value
            .get("errors")
            .and_then(|errors| errors.as_array())
            .and_then(|errors| errors.first())
            .and_then(|error| error.get("message"))
            .and_then(|message| message.as_str())
            .map(|message| message.to_string())
            .unwrap_or_else(|| format!("HTTP {status}"));
        return Err(ConnectorError::Failed(format!(
            "Cloudflare web search refused the request: {detail}. {setup_hint}"
        )));
    }
    let items = value
        .get("items")
        .or_else(|| value.get("result").and_then(|result| result.get("items")))
        .and_then(|items| items.as_array())
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    Ok(items
        .iter()
        .take(MAX_RESULTS as usize)
        .map(|result| SearchHit {
            title: result
                .get("title")
                .and_then(|value| value.as_str())
                .unwrap_or("(no title)")
                .to_string(),
            url: result
                .get("url")
                .and_then(|value| value.as_str())
                .unwrap_or("")
                .to_string(),
            snippet: result
                .get("description")
                .and_then(|value| value.as_str())
                .unwrap_or("")
                .trim()
                .to_string(),
        })
        .filter(|hit| !hit.url.is_empty())
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn a_result_set_parses_into_hits() {
        let json = r#"{"items":[{"url":"https://rust-lang.org","title":"Rust","description":"A language"},{"url":"https://doc.rust-lang.org/cargo","title":"Cargo","description":""}],"metadata":{"query":"rust","requestId":"r1","latencyMs":12}}"#;
        let hits = crate::stub_process::with_stub(
            "curl-stub",
            &format!("printf '%s\\n200' '{json}'\n"),
            |stub| {
                CloudflareSearch::stub("acct", "tok", stub.to_string_lossy().to_string())
                    .search_hits("rust")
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
    fn a_result_with_no_url_is_dropped() {
        let json = r#"{"items":[{"title":"No link","description":"x"},{"url":"https://ok.example","title":"Ok","description":"y"}]}"#;
        let hits = crate::stub_process::with_stub(
            "curl-stub",
            &format!("printf '%s\\n200' '{json}'\n"),
            |stub| {
                CloudflareSearch::stub("acct", "tok", stub.to_string_lossy().to_string())
                    .search_hits("x")
            },
        )
        .unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].url, "https://ok.example");
    }

    #[cfg(unix)]
    #[test]
    fn an_error_status_names_the_setup_to_check() {
        let json =
            r#"{"success":false,"errors":[{"code":7003,"message":"token is not authorized"}]}"#;
        let err = crate::stub_process::with_stub(
            "curl-stub",
            &format!("printf '%s\\n403' '{json}'\n"),
            |stub| {
                CloudflareSearch::stub("acct", "tok", stub.to_string_lossy().to_string())
                    .search_hits("x")
            },
        )
        .unwrap_err();
        assert!(
            matches!(err, ConnectorError::Failed(ref message) if message.contains("token is not authorized") && message.contains("Workers AI read")),
            "{err:?}"
        );
    }

    #[test]
    fn search_without_setup_is_actionable() {
        let search = CloudflareSearch {
            account: None,
            token: None,
            gateway: "default".to_string(),
            backend: None,
            curl: "curl".to_string(),
        };
        let err = search.search_hits("x").unwrap_err();
        assert!(
            matches!(err, ConnectorError::Failed(ref message) if message.contains("WHELK_CLOUDFLARE_WEBSEARCH_ACCOUNT")),
            "{err:?}"
        );
    }

    #[test]
    fn a_query_is_required() {
        let err = CloudflareSearch::stub("acct", "tok", "curl")
            .search_hits("   ")
            .unwrap_err();
        assert!(
            matches!(err, ConnectorError::Failed(ref message) if message.contains("query")),
            "{err:?}"
        );
    }
}
