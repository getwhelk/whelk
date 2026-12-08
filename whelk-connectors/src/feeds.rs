use crate::{Connector, ConnectorError, ConnectorTool};

const PER_FEED: usize = 8;

const MAX_FEED_BYTES: usize = 5 * 1024 * 1024;

const MAX_FEEDS: usize = 20;

pub struct FeedsConnector {
    feeds: Vec<String>,
    curl: String,
}

impl FeedsConnector {
    pub fn from_env() -> Self {
        FeedsConnector::new(
            std::env::var("WHELK_FEEDS")
                .unwrap_or_default()
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect(),
        )
    }

    pub fn new(feeds: Vec<String>) -> Self {
        FeedsConnector {
            feeds: feeds.into_iter().take(MAX_FEEDS).collect(),
            curl: "curl".to_string(),
        }
    }

    pub fn with_curl(feeds: Vec<String>, curl: impl Into<String>) -> Self {
        FeedsConnector {
            feeds: feeds.into_iter().take(MAX_FEEDS).collect(),
            curl: curl.into(),
        }
    }
}

impl Connector for FeedsConnector {
    fn id(&self) -> &str {
        "news"
    }

    fn badged(&self) -> bool {
        true
    }

    fn egress(&self) -> crate::egress_guard::HostPolicy {
        crate::egress_guard::HostPolicy::Configured
    }

    fn tools(&self) -> Vec<ConnectorTool> {
        vec![ConnectorTool {
            name: "headlines".to_string(),
            description: "Recent headlines from the feeds this hub subscribes to. Returns a \
                 title, a link and a date for each. Use for what has happened lately in the \
                 sources the operator chose."
                .to_string(),
            parameters_schema: serde_json::json!({
                "type": "object",
                "properties": {
                    "contains": {
                        "type": "string",
                        "description": "optional: keep only headlines containing this text"
                    }
                }
            }),
            requires_permission: false,
            reaches_third_party: true,
            cost_micros: None,
        }]
    }

    fn call(&self, tool: &str, args: &serde_json::Value) -> Result<String, ConnectorError> {
        if tool != "headlines" {
            return Err(ConnectorError::UnknownTool(tool.to_string()));
        }
        if self.feeds.is_empty() {
            return Err(ConnectorError::Failed(
                "No feeds are configured on this hub. Set WHELK_FEEDS to a comma-separated list \
                 of feed URLs."
                    .to_string(),
            ));
        }
        let filter = args
            .get("contains")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();

        let mut out = String::new();
        let mut reached = 0usize;
        for feed in &self.feeds {
            match self.fetch(feed) {
                Ok(body) => {
                    reached += 1;
                    for item in parse_feed(&body)
                        .into_iter()
                        .filter(|item| {
                            filter.is_empty() || item.title.to_ascii_lowercase().contains(&filter)
                        })
                        .take(PER_FEED)
                    {
                        out.push_str(&item.line());
                        out.push('\n');
                    }
                }
                Err(why) => out.push_str(&format!("({feed} did not answer: {why})\n")),
            }
        }
        if reached == 0 {
            return Err(ConnectorError::Failed(
                "None of the configured feeds answered.".to_string(),
            ));
        }
        if out.trim().is_empty() {
            return Ok("No headlines matched.".to_string());
        }
        Ok(out.trim_end().to_string())
    }
}

impl FeedsConnector {
    fn fetch(&self, url: &str) -> Result<String, ConnectorError> {
        let guard = crate::egress_guard::curl_guard_args(url).map_err(ConnectorError::Failed)?;
        let output = crate::child_env::command(&self.curl)
            .args(&guard)
            .args([
                "-sS",
                "--connect-timeout",
                "5",
                "--max-time",
                "15",
                "--proto",
                "=http,https",
                url,
            ])
            .output()
            .map_err(|e| ConnectorError::Failed(format!("could not run curl: {e}")))?;
        if !output.status.success() {
            return Err(ConnectorError::Failed(
                String::from_utf8_lossy(&output.stderr).trim().to_string(),
            ));
        }
        let mut body = output.stdout;
        body.truncate(MAX_FEED_BYTES);
        Ok(String::from_utf8_lossy(&body).to_string())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Headline {
    pub title: String,
    pub link: String,
    pub date: String,
}

impl Headline {
    fn line(&self) -> String {
        match (self.date.is_empty(), self.link.is_empty()) {
            (true, true) => self.title.clone(),
            (true, false) => format!("{}: {}", self.title, self.link),
            (false, true) => format!("{} ({})", self.title, self.date),
            (false, false) => format!("{} ({}): {}", self.title, self.date, self.link),
        }
    }
}

pub fn parse_feed(body: &str) -> Vec<Headline> {
    let mut out = Vec::new();
    for chunk in blocks(body, "item")
        .into_iter()
        .chain(blocks(body, "entry"))
    {
        let title = text_of(&chunk, "title");
        if title.is_empty() {
            continue;
        }
        out.push(Headline {
            title,
            link: link_of(&chunk),
            date: [
                text_of(&chunk, "pubDate"),
                text_of(&chunk, "published"),
                text_of(&chunk, "updated"),
            ]
            .into_iter()
            .find(|d| !d.is_empty())
            .unwrap_or_default(),
        });
    }
    out
}

fn blocks(body: &str, tag: &str) -> Vec<String> {
    let mut out = Vec::new();
    let open = format!("<{tag}");
    let close = format!("</{tag}>");
    let mut rest = body;
    while let Some(start) = rest.find(&open) {
        let after = &rest[start + open.len()..];
        if !after.starts_with('>') && !after.starts_with(' ') && !after.starts_with('\n') {
            rest = &rest[start + open.len()..];
            continue;
        }
        let Some(end) = after.find(&close) else { break };
        out.push(after[..end].to_string());
        rest = &after[end + close.len()..];
    }
    out
}

fn text_of(block: &str, tag: &str) -> String {
    let open = format!("<{tag}");
    let close = format!("</{tag}>");
    let Some(start) = block.find(&open) else {
        return String::new();
    };
    let after = &block[start + open.len()..];
    let Some(content_start) = after.find('>') else {
        return String::new();
    };
    let content = &after[content_start + 1..];
    let Some(end) = content.find(&close) else {
        return String::new();
    };
    unescape(content[..end].trim())
}

fn link_of(block: &str) -> String {
    let text = text_of(block, "link");
    if !text.is_empty() {
        return text;
    }
    let Some(start) = block.find("<link") else {
        return String::new();
    };
    let after = &block[start..];
    let Some(href) = after.find("href=") else {
        return String::new();
    };
    let value = &after[href + "href=".len()..];
    let quote = value.chars().next().filter(|c| *c == '"' || *c == '\'');
    match quote {
        Some(q) => value[1..]
            .find(q)
            .map(|end| unescape(&value[1..=end]))
            .unwrap_or_default(),
        None => String::new(),
    }
}

fn unescape(text: &str) -> String {
    let text = match text.strip_prefix("<![CDATA[") {
        Some(inner) => inner.strip_suffix("]]>").unwrap_or(inner),
        None => text,
    };
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
        .trim()
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unconfigured_hub_says_what_to_set() {
        let err = FeedsConnector::new(vec![])
            .call("headlines", &serde_json::json!({}))
            .unwrap_err();
        assert!(err.to_string().contains("WHELK_FEEDS"), "{err}");
    }

    #[test]
    fn the_egress_bound_is_the_operators_own_list() {
        assert_eq!(
            FeedsConnector::new(vec!["https://example.com/feed".to_string()]).egress(),
            crate::egress_guard::HostPolicy::Configured
        );
    }

    #[test]
    fn the_feed_list_is_capped() {
        let many: Vec<String> = (0..100)
            .map(|n| format!("https://h{n}.example/feed"))
            .collect();
        assert_eq!(FeedsConnector::new(many).feeds.len(), MAX_FEEDS);
    }

    #[test]
    fn an_unknown_tool_is_refused_by_name() {
        let err = FeedsConnector::new(vec![]).call("subscribe", &serde_json::json!({}));
        assert!(matches!(err, Err(ConnectorError::UnknownTool(_))));
    }
}

#[cfg(test)]
mod subprocess_tests {
    use super::*;

    const RSS_ONE: &str =
        "<rss><channel><item><title>Only story</title><link>https://localhost/1</link></item></channel></rss>";

    #[cfg(unix)]
    #[test]
    fn headlines_come_back_through_the_subprocess() {
        let out = crate::stub_process::with_stub(
            "curl-stub",
            &format!("cat <<'EOF'\n{RSS_ONE}\nEOF\n"),
            |stub| {
                FeedsConnector::with_curl(
                    vec!["https://localhost/feed".to_string()],
                    stub.to_string_lossy().to_string(),
                )
                .call("headlines", &serde_json::json!({}))
            },
        )
        .unwrap();
        assert!(out.contains("Only story"), "{out}");
        assert!(out.contains("https://localhost/1"), "{out}");
    }

    #[cfg(unix)]
    #[test]
    fn a_dead_feed_does_not_take_the_working_ones_with_it() {
        let script = format!(
            "case \"$*\" in *good*) cat <<'EOF'\n{RSS_ONE}\nEOF\n;; *) printf 'host is down\\n' 1>&2; exit 7;; esac\n"
        );
        let out = crate::stub_process::with_stub("curl-stub", &script, |stub| {
            FeedsConnector::with_curl(
                vec![
                    "https://localhost/good".to_string(),
                    "https://localhost/dead".to_string(),
                ],
                stub.to_string_lossy().to_string(),
            )
            .call("headlines", &serde_json::json!({}))
        })
        .unwrap();
        assert!(
            out.contains("Only story"),
            "the working feed was lost: {out}"
        );
        assert!(out.contains("dead"), "{out}");
        assert!(out.contains("host is down"), "{out}");
    }

    #[cfg(unix)]
    #[test]
    fn no_feed_answering_is_an_error() {
        let err = crate::stub_process::with_stub(
            "curl-stub",
            "printf 'down\\n' 1>&2; exit 7\n",
            |stub| {
                FeedsConnector::with_curl(
                    vec!["https://localhost/a".to_string()],
                    stub.to_string_lossy().to_string(),
                )
                .call("headlines", &serde_json::json!({}))
            },
        )
        .unwrap_err();
        assert!(
            err.to_string().contains("None of the configured feeds"),
            "{err}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_match_past_the_cap_is_still_found() {
        let mut feed = String::from("<rss><channel>");
        for n in 0..12 {
            feed.push_str(&format!("<item><title>Filler {n}</title></item>"));
        }
        feed.push_str("<item><title>The needle</title></item></channel></rss>");
        let out = crate::stub_process::with_stub(
            "curl-stub",
            &format!("cat <<'EOF'\n{feed}\nEOF\n"),
            |stub| {
                FeedsConnector::with_curl(
                    vec!["https://localhost/feed".to_string()],
                    stub.to_string_lossy().to_string(),
                )
                .call("headlines", &serde_json::json!({ "contains": "needle" }))
            },
        )
        .unwrap();
        assert!(out.contains("The needle"), "{out}");
        assert!(
            !out.contains("Filler"),
            "the filter let everything through: {out}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn the_request_does_not_follow_redirects() {
        let printed = crate::stub_process::with_stub(
            "curl-stub",
            "for a in \"$@\"; do printf '%s\\n' \"$a\"; done\n",
            |stub| {
                FeedsConnector::with_curl(
                    vec!["https://localhost/feed".to_string()],
                    stub.to_string_lossy().to_string(),
                )
                .fetch("https://localhost/feed")
            },
        )
        .unwrap();
        assert!(!printed.contains("-L"), "{printed}");
        assert!(!printed.contains("--max-redirs"), "{printed}");
        assert!(printed.contains("--proto"), "{printed}");
        assert!(
            printed.contains("--resolve\nlocalhost:443:"),
            "the feed host is pinned to the address the guard checked: {printed}"
        );
    }
}

#[cfg(test)]
mod parsing_tests {
    use super::*;

    const RSS: &str = r#"<?xml version="1.0"?>
<rss version="2.0"><channel>
  <title>A publication</title>
  <item>
    <title>First story</title>
    <link>https://example.com/1</link>
    <pubDate>Tue, 12 Aug 2026 07:00:00 GMT</pubDate>
  </item>
  <item>
    <title><![CDATA[Second &amp; story]]></title>
    <link>https://example.com/2</link>
    <pubDate>Mon, 11 Aug 2026 07:00:00 GMT</pubDate>
  </item>
</channel></rss>"#;

    const ATOM: &str = r#"<?xml version="1.0"?>
<feed xmlns="http://www.w3.org/2005/Atom">
  <title>A publication</title>
  <entry>
    <title>An entry</title>
    <link rel="alternate" href="https://example.com/a"/>
    <published>2026-08-12T07:00:00Z</published>
  </entry>
</feed>"#;

    #[test]
    fn rss_items_come_out_in_order() {
        let items = parse_feed(RSS);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].title, "First story");
        assert_eq!(items[0].link, "https://example.com/1");
        assert!(items[0].date.contains("12 Aug 2026"));
    }

    #[test]
    fn the_feeds_own_title_is_not_an_item() {
        let titles: Vec<_> = parse_feed(RSS).into_iter().map(|i| i.title).collect();
        assert!(!titles.contains(&"A publication".to_string()), "{titles:?}");
    }

    #[test]
    fn cdata_and_entities_are_read_as_text() {
        assert_eq!(parse_feed(RSS)[1].title, "Second & story");
    }

    #[test]
    fn an_atom_entry_finds_its_link_in_the_attribute() {
        let items = parse_feed(ATOM);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].title, "An entry");
        assert_eq!(items[0].link, "https://example.com/a");
        assert_eq!(items[0].date, "2026-08-12T07:00:00Z");
    }

    #[test]
    fn a_longer_tag_name_is_not_a_match() {
        let body = "<itemized><title>Not a story</title></itemized>";
        assert!(parse_feed(body).is_empty());
    }

    #[test]
    fn an_item_with_no_title_is_skipped() {
        let body = "<item><link>https://example.com/x</link></item>";
        assert!(parse_feed(body).is_empty());
    }

    #[test]
    fn an_item_with_no_link_or_date_still_reads_as_a_headline() {
        let items = parse_feed("<item><title>Just a title</title></item>");
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].line(), "Just a title");
    }

    #[test]
    fn an_escaped_entity_is_not_decoded_twice() {
        let items = parse_feed("<item><title>a &amp;lt; b</title></item>");
        assert_eq!(items[0].title, "a &lt; b");
    }

    #[test]
    fn a_document_that_is_not_a_feed_yields_nothing_rather_than_failing() {
        assert!(parse_feed("<html><body>hello</body></html>").is_empty());
        assert!(parse_feed("").is_empty());
        assert!(parse_feed("<item><title>unterminated").is_empty());
    }
}
