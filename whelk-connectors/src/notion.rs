use std::io::Write;
use std::process::Stdio;

use crate::openapi::Credential;
use crate::{Connector, ConnectorError, ConnectorTool};

const NOTION_HOST: &str = "api.notion.com";

const NOTION_VERSION: &str = "2022-06-28";

const SEARCH: &str = "search";

const READ_PAGE: &str = "read_page";

const DATABASE_QUERY: &str = "database_query";

const CREATE_PAGE: &str = "create_page";

const APPEND: &str = "append";

const DEFAULT_MAX: i64 = 10;

const MAX_LIMIT: i64 = 50;

const MAX_BLOCKS: i64 = 100;

const MAX_RESPONSE_BYTES: usize = 4 * 1024 * 1024;

pub struct NotionConnector {
    credential: Credential,
    curl: String,
    check_egress: bool,
}

impl NotionConnector {
    pub fn new(credential: Credential) -> Self {
        NotionConnector {
            credential,
            curl: "curl".to_string(),
            check_egress: true,
        }
    }

    #[cfg(test)]
    pub(crate) fn stub(curl: impl Into<String>, token: impl Into<String>) -> Self {
        let token = token.into();
        NotionConnector {
            credential: std::sync::Arc::new(move || Some(token.clone())),
            curl: curl.into(),
            check_egress: false,
        }
    }

    /// The operator's setup check: name the workspace this token reaches, or say
    /// why it does not. It calls the one endpoint that needs no id.
    pub fn check(&self) -> Result<String, ConnectorError> {
        let url = format!("https://{NOTION_HOST}/v1/users/me");
        let body = self.request("GET", &url, None)?;
        let json = parse(&body)?;
        let name = json
            .get("name")
            .and_then(serde_json::Value::as_str)
            .filter(|name| !name.is_empty())
            .or_else(|| {
                json.get("bot")
                    .and_then(|bot| bot.get("workspace_name"))
                    .and_then(serde_json::Value::as_str)
            })
            .unwrap_or("your workspace");
        Ok(format!("Notion accepted the token for {name}."))
    }
}

impl Connector for NotionConnector {
    fn id(&self) -> &str {
        "notion"
    }

    fn badged(&self) -> bool {
        true
    }

    fn egress(&self) -> crate::egress_guard::HostPolicy {
        crate::egress_guard::HostPolicy::Declared(vec![NOTION_HOST.to_string()])
    }

    fn tools(&self) -> Vec<ConnectorTool> {
        vec![
            ConnectorTool {
                name: SEARCH.to_string(),
                description: "Search the Notion workspace. Give a query to find the pages and \
                     databases whose titles match. Each result gives an id and a URL."
                    .to_string(),
                parameters_schema: serde_json::json!({
                    "type": "object",
                    "properties": {
                        "query": { "type": "string", "description": "the text to match in a title. Leave it out to list the most recent pages and databases." },
                        "only": { "type": "string", "enum": ["page", "database"], "description": "limit the results to pages, or to databases." },
                        "max": { "type": "integer", "description": "how many results to return, 1 to 50. The default is 10." }
                    }
                }),
                requires_permission: false,
                reaches_third_party: true,
                cost_micros: None,
            },
            ConnectorTool {
                name: READ_PAGE.to_string(),
                description:
                    "Read one Notion page by its id: its title and the text of its blocks."
                        .to_string(),
                parameters_schema: serde_json::json!({
                    "type": "object",
                    "properties": {
                        "page_id": { "type": "string", "description": "the id of the page to read, from a search result or a page URL." }
                    },
                    "required": ["page_id"]
                }),
                requires_permission: false,
                reaches_third_party: true,
                cost_micros: None,
            },
            ConnectorTool {
                name: DATABASE_QUERY.to_string(),
                description:
                    "List the pages in a Notion database by its id. Each row gives a page \
                     id and its title."
                        .to_string(),
                parameters_schema: serde_json::json!({
                    "type": "object",
                    "properties": {
                        "database_id": { "type": "string", "description": "the id of the database to query, from a search result or a database URL." },
                        "max": { "type": "integer", "description": "how many rows to return, 1 to 50. The default is 10." }
                    },
                    "required": ["database_id"]
                }),
                requires_permission: false,
                reaches_third_party: true,
                cost_micros: None,
            },
            ConnectorTool {
                name: CREATE_PAGE.to_string(),
                description: "Create a page under an existing Notion page. Give the parent page \
                     id, a title, and optional text. Each line of the text becomes a paragraph."
                    .to_string(),
                parameters_schema: serde_json::json!({
                    "type": "object",
                    "properties": {
                        "parent_page_id": { "type": "string", "description": "the id of the page that holds the new page." },
                        "title": { "type": "string", "description": "the title of the new page." },
                        "text": { "type": "string", "description": "the body text. Each line becomes one paragraph. Leave it out for an empty page." }
                    },
                    "required": ["parent_page_id", "title"]
                }),
                requires_permission: true,
                reaches_third_party: true,
                cost_micros: None,
            },
            ConnectorTool {
                name: APPEND.to_string(),
                description:
                    "Append text to a Notion page or block. Each line becomes a paragraph."
                        .to_string(),
                parameters_schema: serde_json::json!({
                    "type": "object",
                    "properties": {
                        "block_id": { "type": "string", "description": "the id of the page or block to append to." },
                        "text": { "type": "string", "description": "the text to append. Each line becomes one paragraph." }
                    },
                    "required": ["block_id", "text"]
                }),
                requires_permission: true,
                reaches_third_party: true,
                cost_micros: None,
            },
        ]
    }

    fn call(&self, tool: &str, args: &serde_json::Value) -> Result<String, ConnectorError> {
        match tool {
            SEARCH => self.search(args),
            READ_PAGE => self.read_page(args),
            DATABASE_QUERY => self.database_query(args),
            CREATE_PAGE => self.create_page(args),
            APPEND => self.append(args),
            other => Err(ConnectorError::UnknownTool(other.to_string())),
        }
    }
}

impl NotionConnector {
    fn search(&self, args: &serde_json::Value) -> Result<String, ConnectorError> {
        let mut payload = serde_json::json!({ "page_size": bounded_max(args) });
        if let Some(query) = str_arg(args, "query").filter(|q| !q.is_empty()) {
            payload["query"] = serde_json::Value::String(query);
        }
        if let Some(only) = str_arg(args, "only").filter(|o| o == "page" || o == "database") {
            payload["filter"] = serde_json::json!({ "property": "object", "value": only });
        }
        let url = format!("https://{NOTION_HOST}/v1/search");
        let body = self.request("POST", &url, Some(&payload))?;
        format_results(&body)
    }

    fn read_page(&self, args: &serde_json::Value) -> Result<String, ConnectorError> {
        let page_id = required(args, "page_id")?;
        let page_url = format!("https://{NOTION_HOST}/v1/pages/{}", encode(&page_id));
        let page = parse(&self.request("GET", &page_url, None)?)?;
        let title = object_title(&page);
        let blocks_url = format!(
            "https://{NOTION_HOST}/v1/blocks/{}/children?page_size={MAX_BLOCKS}",
            encode(&page_id)
        );
        let blocks = parse(&self.request("GET", &blocks_url, None)?)?;
        let text = block_text(&blocks);
        let heading = if title.is_empty() {
            "(untitled page)".to_string()
        } else {
            title
        };
        if text.trim().is_empty() {
            Ok(format!("{heading}\n\nThe page has no text blocks."))
        } else {
            Ok(format!("{heading}\n\n{}", text.trim_end()))
        }
    }

    fn database_query(&self, args: &serde_json::Value) -> Result<String, ConnectorError> {
        let database_id = required(args, "database_id")?;
        let payload = serde_json::json!({ "page_size": bounded_max(args) });
        let url = format!(
            "https://{NOTION_HOST}/v1/databases/{}/query",
            encode(&database_id)
        );
        let body = self.request("POST", &url, Some(&payload))?;
        format_rows(&body)
    }

    fn create_page(&self, args: &serde_json::Value) -> Result<String, ConnectorError> {
        let parent = required(args, "parent_page_id")?;
        let title = required(args, "title")?;
        let mut payload = serde_json::json!({
            "parent": { "page_id": parent },
            "properties": {
                "title": { "title": [ { "text": { "content": title } } ] }
            }
        });
        let children = paragraphs(str_arg(args, "text").as_deref().unwrap_or(""));
        if !children.is_empty() {
            payload["children"] = serde_json::Value::Array(children);
        }
        let url = format!("https://{NOTION_HOST}/v1/pages");
        let answer = self.request("POST", &url, Some(&payload))?;
        let created = parse(&answer)?;
        let link = created
            .get("url")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("");
        if link.is_empty() {
            Ok(format!("Created the page \"{title}\"."))
        } else {
            Ok(format!("Created the page \"{title}\". It is at {link}."))
        }
    }

    fn append(&self, args: &serde_json::Value) -> Result<String, ConnectorError> {
        let block_id = required(args, "block_id")?;
        let text = required(args, "text")?;
        let children = paragraphs(&text);
        if children.is_empty() {
            return Err(ConnectorError::Failed("`text` is required.".to_string()));
        }
        let count = children.len();
        let payload = serde_json::json!({ "children": children });
        let url = format!(
            "https://{NOTION_HOST}/v1/blocks/{}/children",
            encode(&block_id)
        );
        self.request("PATCH", &url, Some(&payload))?;
        let word = if count == 1 {
            "paragraph"
        } else {
            "paragraphs"
        };
        Ok(format!("Appended {count} {word}."))
    }

    fn request(
        &self,
        method: &str,
        url: &str,
        body: Option<&serde_json::Value>,
    ) -> Result<String, ConnectorError> {
        let policy = self.egress();
        let target = crate::egress_guard::parse_http_url(url).map_err(ConnectorError::Failed)?;
        if !policy.admits(&target.host) {
            return Err(ConnectorError::Failed(policy.refusal(&target.host)));
        }
        let token = (self.credential)().ok_or_else(|| {
            ConnectorError::Failed(
                "Whelk has no Notion access token for this server. Connect Notion on the server, \
                 in Connectors, then try again."
                    .to_string(),
            )
        })?;
        let auth = crate::openapi::auth_line(None, &token);
        let config = config_for(url, method, &auth, body);

        let mut command = crate::child_env::command(&self.curl);
        command.args([
            "-q",
            "--noproxy",
            "*",
            "-sS",
            "--connect-timeout",
            "5",
            "--max-time",
            "30",
            "--max-filesize",
            &MAX_RESPONSE_BYTES.to_string(),
            "--proto",
            "=https",
        ]);
        if self.check_egress {
            let addr = crate::egress_guard::validated_addr(&target.host, target.port)
                .map_err(ConnectorError::Failed)?
                .ip();
            command.arg("--resolve");
            command.arg(format!("{}:{}:{}", target.host, target.port, addr));
        }
        command.args(["-K", "-"]);
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        let mut child = command.spawn().map_err(|e| {
            ConnectorError::Failed(format!(
                "Could not run curl for the Notion call: {e}. Install curl on the server."
            ))
        })?;
        if let Some(mut stdin) = child.stdin.take() {
            match stdin.write_all(config.as_bytes()) {
                Err(e) if e.kind() != std::io::ErrorKind::BrokenPipe => {
                    return Err(ConnectorError::Failed(format!(
                        "Could not hand the request to curl: {e}"
                    )));
                }
                _ => {}
            }
        }
        let output = child
            .wait_with_output()
            .map_err(|e| ConnectorError::Failed(format!("curl did not finish: {e}")))?;
        if !output.status.success() {
            let reason = String::from_utf8_lossy(&output.stderr).trim().to_string();
            return Err(ConnectorError::Failed(format!(
                "The Notion service could not be reached. {reason}"
            )));
        }
        let text = String::from_utf8_lossy(&output.stdout).to_string();
        let (raw_body, code) = text.rsplit_once('\n').unwrap_or(("", text.as_str()));
        let status = code.trim().parse::<u16>().unwrap_or(0);
        if !(200..300).contains(&status) {
            return Err(ConnectorError::Failed(error_sentence(
                NOTION_HOST,
                status,
                raw_body,
            )));
        }
        Ok(raw_body.to_string())
    }
}

/// The curl config for a Notion call. It reuses the shared builder and adds the
/// `Notion-Version` header that every Notion request needs. The builder always
/// writes the Accept header, so the version header rides beside it.
fn config_for(url: &str, method: &str, auth: &str, body: Option<&serde_json::Value>) -> String {
    let base = crate::openapi::request_config(url, method, Some(auth), body);
    base.replacen(
        "header = \"Accept: application/json\"\n",
        &format!("header = \"Accept: application/json\"\nheader = \"Notion-Version: {NOTION_VERSION}\"\n"),
        1,
    )
}

fn error_sentence(host: &str, status: u16, body: &str) -> String {
    let detail = parse(body)
        .ok()
        .and_then(|value| {
            value
                .get("message")
                .and_then(serde_json::Value::as_str)
                .map(str::to_string)
        })
        .unwrap_or_else(|| clip(body.trim(), 400));
    if status == 401 || status == 403 {
        return format!(
            "{host} refused the call with HTTP {status}: {detail}. Reconnect Notion on the \
             server, in Connectors, and share the pages with the integration."
        );
    }
    format!("{host} answered HTTP {status}: {detail}")
}

fn paragraphs(text: &str) -> Vec<serde_json::Value> {
    text.lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| {
            serde_json::json!({
                "object": "block",
                "type": "paragraph",
                "paragraph": { "rich_text": [ { "type": "text", "text": { "content": line } } ] }
            })
        })
        .collect()
}

fn format_results(body: &str) -> Result<String, ConnectorError> {
    let json = parse(body)?;
    let results = json
        .get("results")
        .and_then(serde_json::Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    if results.is_empty() {
        return Ok("No pages or databases matched.".to_string());
    }
    let mut out = String::new();
    for result in results {
        let kind = result
            .get("object")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("item");
        let id = result
            .get("id")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("?");
        let title = object_title(result);
        let title = if title.is_empty() {
            "(untitled)".to_string()
        } else {
            title
        };
        let url = result
            .get("url")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("");
        if url.is_empty() {
            out.push_str(&format!("{kind} {id}: {title}\n"));
        } else {
            out.push_str(&format!("{kind} {id}: {title} ({url})\n"));
        }
    }
    out.push_str("Give a page id to read_page, or a database id to database_query.");
    Ok(out)
}

fn format_rows(body: &str) -> Result<String, ConnectorError> {
    let json = parse(body)?;
    let rows = json
        .get("results")
        .and_then(serde_json::Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    if rows.is_empty() {
        return Ok("The database has no rows.".to_string());
    }
    let mut out = String::new();
    for row in rows {
        let id = row
            .get("id")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("?");
        let title = object_title(row);
        let title = if title.is_empty() {
            "(untitled)".to_string()
        } else {
            title
        };
        out.push_str(&format!("page {id}: {title}\n"));
    }
    out.push_str("Give a page id to read_page.");
    Ok(out)
}

/// A Notion object's title. A page carries it as the one property of type
/// `title`; a database carries it as a top-level `title` rich-text array.
fn object_title(object: &serde_json::Value) -> String {
    if let Some(rich) = object.get("title").and_then(serde_json::Value::as_array) {
        return rich_text_plain(rich);
    }
    if let Some(properties) = object
        .get("properties")
        .and_then(serde_json::Value::as_object)
    {
        for value in properties.values() {
            let is_title = value
                .get("type")
                .and_then(serde_json::Value::as_str)
                .map(|kind| kind == "title")
                .unwrap_or(false);
            if is_title {
                if let Some(rich) = value.get("title").and_then(serde_json::Value::as_array) {
                    return rich_text_plain(rich);
                }
            }
        }
    }
    String::new()
}

fn block_text(blocks: &serde_json::Value) -> String {
    let results = blocks
        .get("results")
        .and_then(serde_json::Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let mut out = String::new();
    for block in results {
        let Some(kind) = block.get("type").and_then(serde_json::Value::as_str) else {
            continue;
        };
        let Some(rich) = block
            .get(kind)
            .and_then(|value| value.get("rich_text"))
            .and_then(serde_json::Value::as_array)
        else {
            continue;
        };
        let line = rich_text_plain(rich);
        if !line.is_empty() {
            out.push_str(&line);
            out.push('\n');
        }
    }
    out
}

fn rich_text_plain(rich: &[serde_json::Value]) -> String {
    rich.iter()
        .filter_map(|span| {
            span.get("plain_text")
                .and_then(serde_json::Value::as_str)
                .or_else(|| {
                    span.get("text")
                        .and_then(|text| text.get("content"))
                        .and_then(serde_json::Value::as_str)
                })
        })
        .collect::<String>()
}

fn required(args: &serde_json::Value, key: &str) -> Result<String, ConnectorError> {
    str_arg(args, key)
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| ConnectorError::Failed(format!("`{key}` is required.")))
}

fn str_arg(args: &serde_json::Value, key: &str) -> Option<String> {
    args.get(key)
        .and_then(serde_json::Value::as_str)
        .map(str::to_string)
}

fn bounded_max(args: &serde_json::Value) -> i64 {
    args.get("max")
        .and_then(serde_json::Value::as_i64)
        .unwrap_or(DEFAULT_MAX)
        .clamp(1, MAX_LIMIT)
}

fn encode(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

fn parse(body: &str) -> Result<serde_json::Value, ConnectorError> {
    serde_json::from_str(body)
        .map_err(|e| ConnectorError::Failed(format!("The Notion answer could not be read: {e}")))
}

fn clip(text: &str, limit: usize) -> String {
    if text.chars().count() <= limit {
        return text.to_string();
    }
    text.chars().take(limit).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_declared_host_is_the_notion_api() {
        let policy = NotionConnector::stub("curl", "t").egress();
        assert!(policy.admits(NOTION_HOST));
        assert!(!policy.admits("notion.com"));
        assert!(!policy.admits("notion.so"));
        assert!(!policy.admits("evil.example"));
    }

    #[test]
    fn the_read_tools_are_free_and_the_write_tools_park() {
        let connector = NotionConnector::stub("curl", "t");
        assert!(connector.badged());
        let flag = |name: &str| {
            connector
                .tools()
                .into_iter()
                .find(|tool| tool.name == name)
                .map(|tool| tool.requires_permission)
                .unwrap()
        };
        assert!(!flag(SEARCH));
        assert!(!flag(READ_PAGE));
        assert!(!flag(DATABASE_QUERY));
        assert!(flag(CREATE_PAGE));
        assert!(flag(APPEND));
        for tool in connector.tools() {
            assert!(tool.reaches_third_party, "{}", tool.name);
        }
    }

    #[test]
    fn an_unknown_tool_is_refused_by_name() {
        let err = NotionConnector::stub("curl", "t").call("delete_page", &serde_json::json!({}));
        assert!(matches!(err, Err(ConnectorError::UnknownTool(_))));
    }

    #[test]
    fn a_missing_required_field_names_the_argument() {
        let err = NotionConnector::stub("curl", "t")
            .call("read_page", &serde_json::json!({}))
            .unwrap_err();
        assert!(err.to_string().contains("`page_id` is required"), "{err}");
    }

    #[test]
    fn the_config_carries_the_notion_version_header_beside_accept() {
        let config = config_for(
            "https://api.notion.com/v1/search",
            "POST",
            "Authorization: Bearer t",
            Some(&serde_json::json!({ "query": "x" })),
        );
        assert!(
            config.contains("header = \"Accept: application/json\""),
            "{config}"
        );
        assert!(
            config.contains("header = \"Notion-Version: 2022-06-28\""),
            "{config}"
        );
        assert!(config.contains("request = \"POST\""), "{config}");
    }

    #[test]
    fn a_title_reads_from_a_page_property_and_from_a_database() {
        let page = serde_json::json!({
            "properties": {
                "Name": { "type": "title", "title": [ { "plain_text": "Weekly plan" } ] },
                "Tags": { "type": "multi_select", "multi_select": [] }
            }
        });
        assert_eq!(object_title(&page), "Weekly plan");
        let database = serde_json::json!({
            "object": "database",
            "title": [ { "plain_text": "Projects" } ]
        });
        assert_eq!(object_title(&database), "Projects");
        assert_eq!(object_title(&serde_json::json!({})), "");
    }

    #[test]
    fn search_results_read_as_lines_and_an_empty_set_says_so() {
        let body = serde_json::json!({
            "results": [
                { "object": "page", "id": "p1", "url": "https://notion.so/p1",
                  "properties": { "Name": { "type": "title", "title": [ { "plain_text": "Notes" } ] } } },
                { "object": "database", "id": "d1", "url": "https://notion.so/d1",
                  "title": [ { "plain_text": "Tasks" } ] }
            ]
        })
        .to_string();
        let out = format_results(&body).unwrap();
        assert!(
            out.contains("page p1: Notes (https://notion.so/p1)"),
            "{out}"
        );
        assert!(
            out.contains("database d1: Tasks (https://notion.so/d1)"),
            "{out}"
        );
        let empty = format_results(&serde_json::json!({ "results": [] }).to_string()).unwrap();
        assert!(empty.contains("No pages or databases matched"), "{empty}");
    }

    #[test]
    fn block_text_joins_paragraphs_and_headings() {
        let body = serde_json::json!({
            "results": [
                { "type": "heading_1", "heading_1": { "rich_text": [ { "plain_text": "Title" } ] } },
                { "type": "paragraph", "paragraph": { "rich_text": [ { "plain_text": "A line." } ] } },
                { "type": "divider", "divider": {} }
            ]
        })
        .to_string();
        let out = block_text(&parse(&body).unwrap());
        assert!(out.contains("Title"), "{out}");
        assert!(out.contains("A line."), "{out}");
    }

    #[test]
    fn paragraphs_skip_blank_lines() {
        let blocks = paragraphs("first\n\nsecond\n");
        assert_eq!(blocks.len(), 2);
        assert_eq!(
            blocks[0]["paragraph"]["rich_text"][0]["text"]["content"],
            "first"
        );
    }

    #[test]
    fn an_http_401_tells_the_person_to_reconnect() {
        let sentence = error_sentence(
            NOTION_HOST,
            401,
            &serde_json::json!({ "object": "error", "status": 401, "code": "unauthorized", "message": "API token is invalid." }).to_string(),
        );
        assert!(sentence.contains("API token is invalid."), "{sentence}");
        assert!(sentence.contains("Reconnect Notion"), "{sentence}");
    }
}

#[cfg(all(test, unix))]
mod subprocess_tests {
    use super::*;

    const ECHO_ARGV: &str = "for a in \"$@\"; do printf '%s\\n' \"$a\"; done\n";

    fn sink_path(tag: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!(
            "whelk-notion-{tag}-{}-{:?}.txt",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }

    #[test]
    fn a_read_pins_https_reads_the_config_from_stdin_and_never_follows_a_redirect() {
        let err = crate::stub_process::with_stub("curl-stub", ECHO_ARGV, |stub| {
            NotionConnector::stub(stub.to_string_lossy().to_string(), "test-token")
                .call("read_page", &serde_json::json!({ "page_id": "PAGE1" }))
        })
        .unwrap_err();
        let argv = err.to_string();
        assert!(argv.contains("--proto"), "{argv}");
        assert!(argv.contains("=https"), "{argv}");
        assert!(argv.contains("-K"), "{argv}");
        assert!(!argv.contains("-L"), "{argv}");
        assert!(
            !argv.contains("test-token"),
            "the access token must never ride argv: {argv}"
        );
    }

    #[test]
    fn a_search_posts_to_the_search_endpoint_with_the_bearer_and_version_on_stdin() {
        let sink = sink_path("search");
        let script = format!(
            "cat > '{}'; printf '%s' '{{\"results\":[]}}'; printf '\\n200'\n",
            sink.display()
        );
        let out = crate::stub_process::with_stub("curl-sink", &script, |stub| {
            NotionConnector::stub(stub.to_string_lossy().to_string(), "test-token").call(
                "search",
                &serde_json::json!({ "query": "plan", "only": "page" }),
            )
        })
        .unwrap();
        assert!(out.contains("No pages or databases matched"), "{out}");
        let config = std::fs::read_to_string(&sink).unwrap();
        let _ = std::fs::remove_file(&sink);
        assert!(
            config.contains("url = \"https://api.notion.com/v1/search\""),
            "{config}"
        );
        assert!(config.contains("request = \"POST\""), "{config}");
        assert!(
            config.contains("header = \"Authorization: Bearer test-token\""),
            "{config}"
        );
        assert!(
            config.contains("header = \"Notion-Version: 2022-06-28\""),
            "{config}"
        );
        assert!(config.contains("\\\"query\\\":\\\"plan\\\""), "{config}");
    }

    #[test]
    fn creating_a_page_posts_the_parent_title_and_paragraphs() {
        let sink = sink_path("create");
        let script = format!(
            "cat > '{}'; printf '%s' '{{\"url\":\"https://notion.so/new\"}}'; printf '\\n200'\n",
            sink.display()
        );
        let out = crate::stub_process::with_stub("curl-sink", &script, |stub| {
            NotionConnector::stub(stub.to_string_lossy().to_string(), "test-token").call(
                "create_page",
                &serde_json::json!({
                    "parent_page_id": "PARENT1",
                    "title": "New page",
                    "text": "line one\nline two"
                }),
            )
        })
        .unwrap();
        assert!(out.contains("https://notion.so/new"), "{out}");
        let config = std::fs::read_to_string(&sink).unwrap();
        let _ = std::fs::remove_file(&sink);
        assert!(
            config.contains("url = \"https://api.notion.com/v1/pages\""),
            "{config}"
        );
        assert!(
            config.contains("\\\"page_id\\\":\\\"PARENT1\\\""),
            "{config}"
        );
        assert!(config.contains("New page"), "{config}");
        assert!(config.contains("line one"), "{config}");
        assert!(config.contains("line two"), "{config}");
    }

    #[test]
    fn append_patches_the_block_children_endpoint() {
        let sink = sink_path("append");
        let script = format!(
            "cat > '{}'; printf '%s' '{{\"results\":[]}}'; printf '\\n200'\n",
            sink.display()
        );
        let out = crate::stub_process::with_stub("curl-sink", &script, |stub| {
            NotionConnector::stub(stub.to_string_lossy().to_string(), "test-token").call(
                "append",
                &serde_json::json!({ "block_id": "BLOCK1", "text": "a note" }),
            )
        })
        .unwrap();
        assert!(out.contains("Appended 1 paragraph"), "{out}");
        let config = std::fs::read_to_string(&sink).unwrap();
        let _ = std::fs::remove_file(&sink);
        assert!(
            config.contains("url = \"https://api.notion.com/v1/blocks/BLOCK1/children\""),
            "{config}"
        );
        assert!(config.contains("request = \"PATCH\""), "{config}");
    }

    #[test]
    fn a_missing_token_is_an_actionable_error_and_runs_no_curl() {
        let connector = NotionConnector {
            credential: std::sync::Arc::new(|| None),
            curl: "/bin/false".to_string(),
            check_egress: false,
        };
        let err = connector
            .call("read_page", &serde_json::json!({ "page_id": "P1" }))
            .unwrap_err();
        assert!(err.to_string().contains("Connect Notion"), "{err}");
    }
}
