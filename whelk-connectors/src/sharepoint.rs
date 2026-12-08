use std::io::Write;
use std::process::Stdio;

use crate::openapi::Credential;
use crate::{Connector, ConnectorError, ConnectorTool};

const GRAPH_HOST: &str = "graph.microsoft.com";

const SITES: &str = "sites";

const FILES: &str = "files";

const SEARCH: &str = "search";

const DEFAULT_MAX: i64 = 20;

const MAX_LIMIT: i64 = 50;

const MAX_RESPONSE_BYTES: usize = 4 * 1024 * 1024;

pub struct SharepointConnector {
    credential: Credential,
    curl: String,
    check_egress: bool,
}

impl SharepointConnector {
    pub fn new(credential: Credential) -> Self {
        SharepointConnector {
            credential,
            curl: "curl".to_string(),
            check_egress: true,
        }
    }

    #[cfg(test)]
    pub(crate) fn stub(curl: impl Into<String>, token: impl Into<String>) -> Self {
        let token = token.into();
        SharepointConnector {
            credential: std::sync::Arc::new(move || Some(token.clone())),
            curl: curl.into(),
            check_egress: false,
        }
    }

    /// The operator's setup check: name the signed-in account, or say why the
    /// token does not work. It calls `/me`, which needs only the base scope.
    pub fn check(&self) -> Result<String, ConnectorError> {
        let json = parse(&self.request("GET", &url("/me"), None)?)?;
        let name = json
            .get("userPrincipalName")
            .or_else(|| json.get("displayName"))
            .and_then(serde_json::Value::as_str)
            .filter(|name| !name.is_empty())
            .unwrap_or("your account");
        Ok(format!("Microsoft Graph accepted the token for {name}."))
    }
}

impl Connector for SharepointConnector {
    fn id(&self) -> &str {
        "sharepoint"
    }

    fn badged(&self) -> bool {
        true
    }

    fn egress(&self) -> crate::egress_guard::HostPolicy {
        crate::egress_guard::HostPolicy::Declared(vec![GRAPH_HOST.to_string()])
    }

    fn tools(&self) -> Vec<ConnectorTool> {
        vec![
            ConnectorTool {
                name: SITES.to_string(),
                description: "Search the SharePoint sites the account can reach. Each row gives a \
                     site id and its name and URL. Give a site id to files."
                    .to_string(),
                parameters_schema: serde_json::json!({
                    "type": "object",
                    "properties": {
                        "query": { "type": "string", "description": "the text to match in a site name. Leave it out to list the sites." }
                    }
                }),
                requires_permission: false,
                reaches_third_party: true,
                cost_micros: None,
            },
            ConnectorTool {
                name: FILES.to_string(),
                description: "List the files and folders in a SharePoint site's document library. \
                     Each row gives an item id, its name, whether it is a folder, its size and its \
                     URL. Give a folder's item id to list inside it, and open a file at its URL."
                    .to_string(),
                parameters_schema: serde_json::json!({
                    "type": "object",
                    "properties": {
                        "site_id": { "type": "string", "description": "the id of the site, from sites." },
                        "folder_id": { "type": "string", "description": "the id of a folder to list. Leave it out for the library root." },
                        "max": { "type": "integer", "description": "how many items to return, 1 to 50. The default is 20." }
                    },
                    "required": ["site_id"]
                }),
                requires_permission: false,
                reaches_third_party: true,
                cost_micros: None,
            },
            ConnectorTool {
                name: SEARCH.to_string(),
                description: "Search for files across SharePoint and OneDrive by their text. Each \
                     hit gives a name and a URL."
                    .to_string(),
                parameters_schema: serde_json::json!({
                    "type": "object",
                    "properties": {
                        "query": { "type": "string", "description": "the text to search for." },
                        "max": { "type": "integer", "description": "how many hits to return, 1 to 50. The default is 20." }
                    },
                    "required": ["query"]
                }),
                requires_permission: false,
                reaches_third_party: true,
                cost_micros: None,
            },
        ]
    }

    fn call(&self, tool: &str, args: &serde_json::Value) -> Result<String, ConnectorError> {
        match tool {
            SITES => self.sites(args),
            FILES => self.files(args),
            SEARCH => self.search(args),
            other => Err(ConnectorError::UnknownTool(other.to_string())),
        }
    }
}

impl SharepointConnector {
    fn sites(&self, args: &serde_json::Value) -> Result<String, ConnectorError> {
        let query = str_arg(args, "query")
            .filter(|q| !q.trim().is_empty())
            .unwrap_or_else(|| "*".to_string());
        let path = format!("/sites?search={}", encode(&query));
        let json = parse(&self.request("GET", &url(&path), None)?)?;
        format_sites(&json)
    }

    fn files(&self, args: &serde_json::Value) -> Result<String, ConnectorError> {
        let site = required(args, "site_id")?;
        let location = match str_arg(args, "folder_id").filter(|id| !id.trim().is_empty()) {
            Some(folder) => format!("items/{}/children", encode(&folder)),
            None => "root/children".to_string(),
        };
        let path = format!(
            "/sites/{}/drive/{}?$top={}&$select=id,name,webUrl,size,folder,file",
            encode(&site),
            location,
            bounded_max(args)
        );
        let json = parse(&self.request("GET", &url(&path), None)?)?;
        format_files(&json)
    }

    fn search(&self, args: &serde_json::Value) -> Result<String, ConnectorError> {
        let query = required(args, "query")?;
        let payload = serde_json::json!({
            "requests": [ {
                "entityTypes": ["driveItem"],
                "query": { "queryString": query },
                "from": 0,
                "size": bounded_max(args)
            } ]
        });
        let json = parse(&self.request("POST", &url("/search/query"), Some(&payload))?)?;
        format_hits(&json)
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
                "Whelk has no Microsoft token for this server. Connect SharePoint on the server, \
                 in Connectors, then try again."
                    .to_string(),
            )
        })?;
        let auth = crate::openapi::auth_line(None, &token);
        let config = crate::openapi::request_config(url, method, Some(&auth), body);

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
                "Could not run curl for the Microsoft Graph call: {e}. Install curl on the server."
            ))
        })?;
        if let Some(mut stdin) = child.stdin.take() {
            stdin.write_all(config.as_bytes()).map_err(|e| {
                ConnectorError::Failed(format!("Could not hand the request to curl: {e}"))
            })?;
        }
        let output = child
            .wait_with_output()
            .map_err(|e| ConnectorError::Failed(format!("curl did not finish: {e}")))?;
        if !output.status.success() {
            let reason = String::from_utf8_lossy(&output.stderr).trim().to_string();
            return Err(ConnectorError::Failed(format!(
                "The Microsoft Graph service could not be reached. {reason}"
            )));
        }
        let text = String::from_utf8_lossy(&output.stdout).to_string();
        let (raw_body, code) = text.rsplit_once('\n').unwrap_or(("", text.as_str()));
        let status = code.trim().parse::<u16>().unwrap_or(0);
        if !(200..300).contains(&status) {
            return Err(ConnectorError::Failed(error_sentence(status, raw_body)));
        }
        Ok(raw_body.to_string())
    }
}

fn url(path: &str) -> String {
    format!("https://{GRAPH_HOST}/v1.0{path}")
}

fn error_sentence(status: u16, body: &str) -> String {
    let detail = parse(body)
        .ok()
        .and_then(|value| {
            value
                .get("error")
                .and_then(|error| error.get("message"))
                .and_then(serde_json::Value::as_str)
                .map(str::to_string)
        })
        .unwrap_or_else(|| clip(body.trim(), 400));
    if status == 401 || status == 403 {
        return format!(
            "Microsoft Graph refused the call with HTTP {status}: {detail}. Reconnect SharePoint \
             on the server, in Connectors, and grant the Sites and Files scopes."
        );
    }
    format!("Microsoft Graph answered HTTP {status}: {detail}")
}

fn format_sites(json: &serde_json::Value) -> Result<String, ConnectorError> {
    let rows = values(json);
    if rows.is_empty() {
        return Ok("No sites matched.".to_string());
    }
    let mut out = String::new();
    for row in rows {
        let id = row
            .get("id")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("?");
        let name = row
            .get("displayName")
            .or_else(|| row.get("name"))
            .and_then(serde_json::Value::as_str)
            .filter(|name| !name.is_empty())
            .unwrap_or("(unnamed)");
        let web = row
            .get("webUrl")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("");
        if web.is_empty() {
            out.push_str(&format!("site {id}: {name}\n"));
        } else {
            out.push_str(&format!("site {id}: {name} ({web})\n"));
        }
    }
    out.push_str("Give a site id to files.");
    Ok(out)
}

fn format_files(json: &serde_json::Value) -> Result<String, ConnectorError> {
    let rows = values(json);
    if rows.is_empty() {
        return Ok("The folder has no items.".to_string());
    }
    let mut out = String::new();
    for row in rows {
        let id = row
            .get("id")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("?");
        let name = row
            .get("name")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("(unnamed)");
        let is_folder = row.get("folder").is_some();
        let web = row
            .get("webUrl")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("");
        let kind = if is_folder { "folder" } else { "file" };
        let size = row
            .get("size")
            .and_then(serde_json::Value::as_i64)
            .map(|bytes| format!(" {bytes} bytes"))
            .unwrap_or_default();
        if web.is_empty() {
            out.push_str(&format!("{kind} {id}: {name}{size}\n"));
        } else {
            out.push_str(&format!("{kind} {id}: {name}{size} ({web})\n"));
        }
    }
    out.push_str("Give a folder id to files, and open a file at its URL.");
    Ok(out)
}

fn format_hits(json: &serde_json::Value) -> Result<String, ConnectorError> {
    let mut out = String::new();
    let mut count = 0;
    let empty: Vec<serde_json::Value> = Vec::new();
    let responses = json
        .get("value")
        .and_then(serde_json::Value::as_array)
        .unwrap_or(&empty);
    for response in responses {
        let containers = response
            .get("hitsContainers")
            .and_then(serde_json::Value::as_array)
            .unwrap_or(&empty);
        for container in containers {
            let hits = container
                .get("hits")
                .and_then(serde_json::Value::as_array)
                .unwrap_or(&empty);
            for hit in hits {
                let resource = hit.get("resource");
                let name = resource
                    .and_then(|r| r.get("name"))
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("(unnamed)");
                let web = resource
                    .and_then(|r| r.get("webUrl"))
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("");
                if web.is_empty() {
                    out.push_str(&format!("{name}\n"));
                } else {
                    out.push_str(&format!("{name} ({web})\n"));
                }
                count += 1;
            }
        }
    }
    if count == 0 {
        return Ok("No files matched.".to_string());
    }
    out.push_str("Open a file at its URL.");
    Ok(out)
}

fn values(json: &serde_json::Value) -> &[serde_json::Value] {
    json.get("value")
        .and_then(serde_json::Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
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
    serde_json::from_str(body).map_err(|e| {
        ConnectorError::Failed(format!("The Microsoft Graph answer could not be read: {e}"))
    })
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
    fn the_declared_host_is_microsoft_graph() {
        let policy = SharepointConnector::stub("curl", "t").egress();
        assert!(policy.admits(GRAPH_HOST));
        assert!(!policy.admits("contoso.sharepoint.com"));
        assert!(!policy.admits("evil.example"));
    }

    #[test]
    fn every_tool_is_a_free_badged_read() {
        let connector = SharepointConnector::stub("curl", "t");
        assert!(connector.badged());
        for tool in connector.tools() {
            assert!(
                !tool.requires_permission,
                "{} must be a free read",
                tool.name
            );
            assert!(tool.reaches_third_party, "{}", tool.name);
        }
    }

    #[test]
    fn an_unknown_tool_is_refused_by_name() {
        let err =
            SharepointConnector::stub("curl", "t").call("delete_file", &serde_json::json!({}));
        assert!(matches!(err, Err(ConnectorError::UnknownTool(_))));
    }

    #[test]
    fn a_missing_required_field_names_the_argument() {
        let err = SharepointConnector::stub("curl", "t")
            .call("files", &serde_json::json!({}))
            .unwrap_err();
        assert!(err.to_string().contains("`site_id` is required"), "{err}");
    }

    #[test]
    fn sites_read_as_lines_and_an_empty_set_says_so() {
        let body = serde_json::json!({
            "value": [
                { "id": "S1", "displayName": "Platform", "webUrl": "https://x.sharepoint.com/sites/platform" }
            ]
        });
        let out = format_sites(&body).unwrap();
        assert!(
            out.contains("site S1: Platform (https://x.sharepoint.com/sites/platform)"),
            "{out}"
        );
        let empty = format_sites(&serde_json::json!({ "value": [] })).unwrap();
        assert!(empty.contains("No sites matched"), "{empty}");
    }

    #[test]
    fn files_mark_folders_and_show_size() {
        let body = serde_json::json!({
            "value": [
                { "id": "F1", "name": "Docs", "folder": { "childCount": 3 }, "webUrl": "https://x/docs" },
                { "id": "F2", "name": "plan.txt", "file": { "mimeType": "text/plain" }, "size": 42, "webUrl": "https://x/plan.txt" }
            ]
        });
        let out = format_files(&body).unwrap();
        assert!(out.contains("folder F1: Docs"), "{out}");
        assert!(out.contains("file F2: plan.txt 42 bytes"), "{out}");
    }

    #[test]
    fn search_reads_hits_from_the_nested_shape() {
        let body = serde_json::json!({
            "value": [ { "hitsContainers": [ { "hits": [
                { "resource": { "name": "spec.md", "webUrl": "https://x/spec.md" } }
            ] } ] } ]
        });
        let out = format_hits(&body).unwrap();
        assert!(out.contains("spec.md (https://x/spec.md)"), "{out}");
        let empty = format_hits(
            &serde_json::json!({ "value": [ { "hitsContainers": [ { "hits": [] } ] } ] }),
        )
        .unwrap();
        assert!(empty.contains("No files matched"), "{empty}");
    }

    #[test]
    fn an_http_403_tells_the_person_to_reconnect() {
        let sentence = error_sentence(
            403,
            &serde_json::json!({ "error": { "code": "accessDenied", "message": "Access denied." } }).to_string(),
        );
        assert!(sentence.contains("Access denied."), "{sentence}");
        assert!(sentence.contains("Reconnect SharePoint"), "{sentence}");
    }
}

#[cfg(all(test, unix))]
mod subprocess_tests {
    use super::*;

    const ECHO_ARGV: &str = "for a in \"$@\"; do printf '%s\\n' \"$a\"; done\n";

    fn sink_path(tag: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!(
            "whelk-sharepoint-{tag}-{}-{:?}.txt",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }

    #[test]
    fn a_read_pins_https_reads_the_config_from_stdin_and_never_rides_the_token_on_argv() {
        let err = crate::stub_process::with_stub("curl-stub", ECHO_ARGV, |stub| {
            SharepointConnector::stub(stub.to_string_lossy().to_string(), "graph-secret")
                .call("sites", &serde_json::json!({}))
        })
        .unwrap_err();
        let argv = err.to_string();
        assert!(argv.contains("--proto"), "{argv}");
        assert!(argv.contains("=https"), "{argv}");
        assert!(argv.contains("-K"), "{argv}");
        assert!(
            !argv.contains("graph-secret"),
            "the access token must never ride argv: {argv}"
        );
    }

    #[test]
    fn files_gets_the_root_children_path_with_the_bearer_on_stdin() {
        let sink = sink_path("files");
        let script = format!(
            "cat > '{}'; printf '%s' '{{\"value\":[]}}'; printf '\\n200'\n",
            sink.display()
        );
        let out = crate::stub_process::with_stub("curl-sink", &script, |stub| {
            SharepointConnector::stub(stub.to_string_lossy().to_string(), "graph-token")
                .call("files", &serde_json::json!({ "site_id": "S1", "max": 5 }))
        })
        .unwrap();
        assert!(out.contains("no items"), "{out}");
        let config = std::fs::read_to_string(&sink).unwrap();
        let _ = std::fs::remove_file(&sink);
        assert!(
            config.contains(
                "url = \"https://graph.microsoft.com/v1.0/sites/S1/drive/root/children?$top=5"
            ),
            "{config}"
        );
        assert!(
            config.contains("header = \"Authorization: Bearer graph-token\""),
            "{config}"
        );
    }

    #[test]
    fn search_posts_the_drive_item_query() {
        let sink = sink_path("search");
        let script = format!(
            "cat > '{}'; printf '%s' '{{\"value\":[]}}'; printf '\\n200'\n",
            sink.display()
        );
        let out = crate::stub_process::with_stub("curl-sink", &script, |stub| {
            SharepointConnector::stub(stub.to_string_lossy().to_string(), "graph-token")
                .call("search", &serde_json::json!({ "query": "roadmap" }))
        })
        .unwrap();
        assert!(out.contains("No files matched"), "{out}");
        let config = std::fs::read_to_string(&sink).unwrap();
        let _ = std::fs::remove_file(&sink);
        assert!(
            config.contains("url = \"https://graph.microsoft.com/v1.0/search/query\""),
            "{config}"
        );
        assert!(config.contains("request = \"POST\""), "{config}");
        assert!(config.contains("driveItem"), "{config}");
        assert!(config.contains("roadmap"), "{config}");
    }

    #[test]
    fn a_missing_token_is_an_actionable_error_and_runs_no_curl() {
        let connector = SharepointConnector {
            credential: std::sync::Arc::new(|| None),
            curl: "/bin/false".to_string(),
            check_egress: false,
        };
        let err = connector.call("sites", &serde_json::json!({})).unwrap_err();
        assert!(err.to_string().contains("Connect SharePoint"), "{err}");
    }
}
