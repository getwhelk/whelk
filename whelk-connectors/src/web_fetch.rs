use std::io::Read;
use std::process::Stdio;

use crate::{Connector, ConnectorError, ConnectorTool};

const MAX_RESPONSE_BYTES: usize = 512 * 1024;
// The readable text the model sees is capped well below the raw read, so one
// fetch of a big page cannot grow a transcript to hundreds of kilobytes.
const MAX_TEXT_BYTES: usize = 48 * 1024;
// Below this, a page with a script tag is a JavaScript shell with nothing to
// read (an empty root div), not a short article.
const MIN_READABLE_CHARS: usize = 24;

pub struct WebFetchConnector {
    curl: String,
    check_ssrf: bool,
}

impl WebFetchConnector {
    pub fn new() -> Self {
        WebFetchConnector {
            curl: "curl".to_string(),
            check_ssrf: true,
        }
    }

    #[cfg(test)]
    pub(crate) fn stub(curl: impl Into<String>) -> Self {
        WebFetchConnector {
            curl: curl.into(),
            check_ssrf: false,
        }
    }
}

impl Default for WebFetchConnector {
    fn default() -> Self {
        Self::new()
    }
}

impl Connector for WebFetchConnector {
    fn egress(&self) -> crate::egress_guard::HostPolicy {
        crate::egress_guard::HostPolicy::CallerNamed
    }

    fn id(&self) -> &str {
        "web_fetch"
    }

    fn badged(&self) -> bool {
        true
    }

    fn tools(&self) -> Vec<ConnectorTool> {
        vec![ConnectorTool {
            name: "fetch".to_string(),
            description: "Fetch an http(s) URL from the hub and return its readable text, with \
                          the markup stripped and the size capped. A page that only a browser \
                          can render says so and points at web_search. Use it to read a page \
                          found via web_search."
                .to_string(),
            parameters_schema: serde_json::json!({
                "type": "object",
                "properties": {
                    "url": { "type": "string", "description": "the http(s) URL to fetch" }
                },
                "required": ["url"]
            }),
            requires_permission: false,
            reaches_third_party: true,
            cost_micros: None,
        }]
    }

    fn call(&self, tool: &str, args: &serde_json::Value) -> Result<String, ConnectorError> {
        if tool != "fetch" {
            return Err(ConnectorError::UnknownTool(tool.to_string()));
        }
        let url = args
            .get("url")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        if url.is_empty() {
            return Err(ConnectorError::Failed("`url` is required.".to_string()));
        }
        let target = crate::egress_guard::parse_http_url(&url).map_err(ConnectorError::Failed)?;

        let mut extra_args: Vec<String> = Vec::new();
        if self.check_ssrf {
            let addr = crate::egress_guard::validated_addr(&target.host, target.port)
                .map_err(ConnectorError::Failed)?
                .ip();
            extra_args.push("--resolve".to_string());
            extra_args.push(format!("{}:{}:{}", target.host, target.port, addr));
        }

        let mut cmd = crate::child_env::command(&self.curl);
        cmd.args([
            "-q",
            "--noproxy",
            "*",
            "-sS",
            "--proto",
            "=http,https",
            "--globoff",
            "--connect-timeout",
            "5",
            "--max-time",
            "20",
        ]);
        for a in &extra_args {
            cmd.arg(a);
        }
        cmd.arg(&url);

        let mut child = cmd
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| ConnectorError::Failed(format!("couldn't run curl for web fetch: {e}")))?;
        let mut body = Vec::new();
        if let Some(mut out) = child.stdout.take() {
            let _ = out
                .by_ref()
                .take(MAX_RESPONSE_BYTES as u64)
                .read_to_end(&mut body);
            let _ = std::io::copy(&mut out, &mut std::io::sink());
        }
        let status = child
            .wait()
            .map_err(|e| ConnectorError::Failed(format!("curl: {e}")))?;
        if !status.success() {
            return Err(ConnectorError::Failed(format!(
                "web fetch of {url} failed (curl exit {}) — unreachable host or a \
                 blocked protocol.",
                status.code().unwrap_or(-1)
            )));
        }
        let raw = String::from_utf8_lossy(&body).into_owned();
        Ok(readable_response(&raw, &url))
    }
}

fn looks_like_html(s: &str) -> bool {
    let head = s.trim_start();
    let head = &head[..head.len().min(2048)].to_ascii_lowercase();
    head.starts_with("<!doctype html")
        || head.starts_with("<html")
        || head.contains("<html")
        || head.contains("<body")
        || head.contains("<div")
}

fn cap(mut s: String) -> String {
    if s.len() > MAX_TEXT_BYTES {
        let mut end = MAX_TEXT_BYTES;
        while end > 0 && !s.is_char_boundary(end) {
            end -= 1;
        }
        s.truncate(end);
        s.push_str("\n…[truncated]");
    }
    s
}

/// Turn a fetched response into something a model can read. Plain content comes
/// back as-is, capped. For HTML, extract the readable text and drop the markup;
/// a page that only a browser can render (a JavaScript app, or one that routes
/// to a not-found page) reports the reason and points at web_search, instead of
/// dumping its raw HTML into the transcript (WHK-1717).
fn readable_response(raw: &str, url: &str) -> String {
    if !looks_like_html(raw) {
        return cap(raw.to_string());
    }
    let lower = raw.to_ascii_lowercase();
    if let Some(href) = canonical_href(&lower) {
        if href.contains("/404") || href.contains("not-found") || href.contains("/errors/") {
            return format!(
                "This page routes to a not-found page, so its HTML holds no content to read. \
                 Search for the fact with web_search, or fetch a page that serves plain HTML. \
                 (url: {url})"
            );
        }
    }
    let text = readable(raw, &lower);
    let trimmed = text.trim();
    if trimmed.chars().count() < MIN_READABLE_CHARS && lower.contains("<script") {
        return format!(
            "This page needs JavaScript to show its content, so its HTML holds almost nothing to \
             read. Search for the fact with web_search, or fetch a page that serves plain HTML. \
             (url: {url})"
        );
    }
    cap(trimmed.to_string())
}

/// The href of the page's `rel="canonical"` link, lowercased, if it has one.
fn canonical_href(lower: &str) -> Option<String> {
    let mut i = 0;
    while let Some(rel) = lower[i..].find("<link") {
        let start = i + rel;
        let end = lower[start..]
            .find('>')
            .map(|e| start + e + 1)
            .unwrap_or(lower.len());
        let tag = &lower[start..end];
        if tag.contains("canonical") {
            if let Some(h) = tag.find("href=") {
                let after = tag[h + 5..].trim_start_matches(['"', '\'']);
                let val: String = after
                    .chars()
                    .take_while(|&c| !matches!(c, '"' | '\'' | ' ' | '>'))
                    .collect();
                if !val.is_empty() {
                    return Some(val);
                }
            }
        }
        i = end;
    }
    None
}

/// Strip the markup to readable text: script, style and comments go, block tags
/// become line breaks, inline tags become spaces, and the common entities
/// decode. `lower` is `raw` lowercased, so a tag match never depends on case.
fn readable(raw: &str, lower: &str) -> String {
    const BLOCK: &[&str] = &[
        "<p",
        "</p",
        "<br",
        "<div",
        "</div",
        "<li",
        "</li",
        "<h1",
        "<h2",
        "<h3",
        "<h4",
        "<h5",
        "<h6",
        "<tr",
        "</tr",
        "</table",
        "<ul",
        "</ul",
        "<ol",
        "</ol",
        "<section",
        "</section",
    ];
    let mut out = String::with_capacity(raw.len() / 2);
    let mut i = 0;
    while i < raw.len() {
        let Some(rel) = raw[i..].find('<') else {
            out.push_str(&raw[i..]);
            break;
        };
        let lt = i + rel;
        out.push_str(&raw[i..lt]);
        let rest = &lower[lt..];
        if rest.starts_with("<!--") {
            match lower[lt..].find("-->") {
                Some(e) => i = lt + e + 3,
                None => break,
            }
        } else if rest.starts_with("<script") {
            match lower[lt..].find("</script>") {
                Some(e) => i = lt + e + "</script>".len(),
                None => break,
            }
        } else if rest.starts_with("<style") {
            match lower[lt..].find("</style>") {
                Some(e) => i = lt + e + "</style>".len(),
                None => break,
            }
        } else {
            match raw[lt..].find('>') {
                Some(e) => {
                    let tag = &lower[lt..lt + e];
                    out.push(if BLOCK.iter().any(|t| tag.starts_with(t)) {
                        '\n'
                    } else {
                        ' '
                    });
                    i = lt + e + 1;
                }
                None => break,
            }
        }
    }
    finish(&out)
}

fn finish(s: &str) -> String {
    let decoded = s
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&nbsp;", " ");
    let mut out = String::with_capacity(decoded.len());
    let mut ws = false;
    let mut nl = false;
    for ch in decoded.chars() {
        if ch.is_whitespace() {
            ws = true;
            nl |= ch == '\n';
        } else {
            if !out.is_empty() {
                if nl {
                    out.push('\n');
                } else if ws {
                    out.push(' ');
                }
            }
            ws = false;
            nl = false;
            out.push(ch);
        }
    }
    out.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn fetch_returns_the_body() {
        let out =
            crate::stub_process::with_stub("fetch-stub", "printf '<html>hi</html>'\n", |stub| {
                WebFetchConnector::stub(stub.to_string_lossy().to_string()).call(
                    "fetch",
                    &serde_json::json!({ "url": "http://example.com/x" }),
                )
            })
            .unwrap();
        assert_eq!(out, "hi");
    }

    #[test]
    fn readable_strips_markup_and_script() {
        let html = "<html><head><title>T</title><style>.a{color:red}</style>\
            <script>var x = 1 < 2;</script></head><body><h1>Giants schedule</h1>\
            <p>Week 1: at Dallas</p><p>Week 2: vs Washington</p></body></html>";
        let out = readable_response(html, "http://example.com");
        assert!(out.contains("Giants schedule"), "{out}");
        assert!(out.contains("Week 1: at Dallas"), "{out}");
        assert!(!out.contains('<'), "no markup remains: {out}");
        assert!(
            !out.contains("color:red") && !out.contains("var x"),
            "script/style gone: {out}"
        );
    }

    #[test]
    fn a_page_routing_to_not_found_reports_instead_of_dumping() {
        let html = "<html><head><link rel=\"canonical\" href=\"https://www.nfl.com/errors/404\"/>\
            </head><body><div id=\"root\"></div><script>app()</script></body></html>";
        let out = readable_response(html, "https://www.nfl.com/teams/x/schedule/");
        assert!(out.contains("not-found"), "{out}");
        assert!(out.contains("web_search"), "{out}");
        assert!(out.len() < 400, "it does not dump the page: {out}");
    }

    #[test]
    fn a_javascript_app_with_no_readable_text_points_at_search() {
        let html = "<html><body><div id=\"root\"></div>\
            <script>window.__DATA__ = {};renderApp();</script></body></html>";
        let out = readable_response(html, "http://example.com/app");
        assert!(
            out.contains("JavaScript") && out.contains("web_search"),
            "{out}"
        );
    }

    #[test]
    fn readable_text_is_capped() {
        let filler = "word ".repeat(40 * 1024);
        let html = format!("<html><body><p>{filler}</p></body></html>");
        let out = readable_response(&html, "http://example.com");
        assert!(out.len() <= MAX_TEXT_BYTES + 32, "capped: {}", out.len());
        assert!(out.ends_with("…[truncated]"), "says it was cut");
    }

    #[cfg(unix)]
    #[test]
    fn a_curl_failure_is_actionable() {
        let err =
            crate::stub_process::with_stub("fetch-stub", "echo 'boom' 1>&2\nexit 7\n", |stub| {
                WebFetchConnector::stub(stub.to_string_lossy().to_string())
                    .call("fetch", &serde_json::json!({ "url": "http://example.com" }))
            })
            .unwrap_err();
        assert!(
            matches!(err, ConnectorError::Failed(ref m) if m.contains("failed")),
            "{err:?}"
        );
    }

    #[test]
    fn fetch_of_a_private_url_is_refused_before_any_request() {
        let c = WebFetchConnector::new();
        let err = c
            .call(
                "fetch",
                &serde_json::json!({ "url": "http://169.254.169.254/latest/meta-data/" }),
            )
            .unwrap_err();
        assert!(
            matches!(err, ConnectorError::Failed(ref m) if m.contains("private/loopback/link-local")),
            "{err:?}"
        );
    }

    #[test]
    fn fetch_of_the_cloud_metadata_address_is_refused_before_any_request() {
        let c = WebFetchConnector::new();
        let err = c
            .call(
                "fetch",
                &serde_json::json!({ "url": "http://192.0.0.192/latest/meta-data/" }),
            )
            .unwrap_err();
        assert!(
            matches!(err, ConnectorError::Failed(ref m) if m.contains("192.0.0.192")),
            "{err:?}"
        );
    }

    #[test]
    fn missing_url_and_unknown_tool() {
        let c = WebFetchConnector::new();
        assert!(c.call("fetch", &serde_json::json!({})).is_err());
        assert!(matches!(
            c.call("browse", &serde_json::json!({ "url": "http://x" })),
            Err(ConnectorError::UnknownTool(_))
        ));
    }
}
