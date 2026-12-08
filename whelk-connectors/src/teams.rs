use std::io::Write;
use std::process::Stdio;

use crate::openapi::Credential;
use crate::{Connector, ConnectorError, ConnectorTool};

const GRAPH_HOST: &str = "graph.microsoft.com";

const TEAMS: &str = "teams";

const CHANNELS: &str = "channels";

const CHANNEL_MESSAGES: &str = "channel_messages";

const CHATS: &str = "chats";

const CHAT_MESSAGES: &str = "chat_messages";

const POST: &str = "post";

const DEFAULT_MAX: i64 = 20;

const MAX_LIMIT: i64 = 50;

const MAX_RESPONSE_BYTES: usize = 4 * 1024 * 1024;

pub struct TeamsConnector {
    credential: Credential,
    curl: String,
    check_egress: bool,
}

impl TeamsConnector {
    pub fn new(credential: Credential) -> Self {
        TeamsConnector {
            credential,
            curl: "curl".to_string(),
            check_egress: true,
        }
    }

    #[cfg(test)]
    pub(crate) fn stub(curl: impl Into<String>, token: impl Into<String>) -> Self {
        let token = token.into();
        TeamsConnector {
            credential: std::sync::Arc::new(move || Some(token.clone())),
            curl: curl.into(),
            check_egress: false,
        }
    }

    /// The operator's setup check: name the signed-in person, or say why the
    /// token does not work. It calls `/me`, which needs only the base scope.
    pub fn check(&self) -> Result<String, ConnectorError> {
        let json = parse(&self.request("GET", &url("/me"), None)?)?;
        let name = json
            .get("displayName")
            .and_then(serde_json::Value::as_str)
            .filter(|name| !name.is_empty())
            .unwrap_or("your account");
        Ok(format!("Microsoft Graph accepted the token for {name}."))
    }
}

impl Connector for TeamsConnector {
    fn id(&self) -> &str {
        "teams"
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
                name: TEAMS.to_string(),
                description: "List the Microsoft Teams you are a member of. Each row gives a team \
                     id and its name. Give a team id to channels."
                    .to_string(),
                parameters_schema: serde_json::json!({ "type": "object", "properties": {} }),
                requires_permission: false,
                reaches_third_party: true,
                cost_micros: None,
            },
            ConnectorTool {
                name: CHANNELS.to_string(),
                description: "List the channels of a team. Each row gives a channel id and its \
                     name. Give a team id and a channel id to channel_messages or post."
                    .to_string(),
                parameters_schema: serde_json::json!({
                    "type": "object",
                    "properties": {
                        "team_id": { "type": "string", "description": "the id of the team, from teams." }
                    },
                    "required": ["team_id"]
                }),
                requires_permission: false,
                reaches_third_party: true,
                cost_micros: None,
            },
            ConnectorTool {
                name: CHANNEL_MESSAGES.to_string(),
                description: "Read the recent messages in a team channel: the notifications and \
                     posts. Each message gives its id, its author and its text."
                    .to_string(),
                parameters_schema: serde_json::json!({
                    "type": "object",
                    "properties": {
                        "team_id": { "type": "string", "description": "the id of the team." },
                        "channel_id": { "type": "string", "description": "the id of the channel, from channels." },
                        "max": { "type": "integer", "description": "how many messages to return, 1 to 50. The default is 20." }
                    },
                    "required": ["team_id", "channel_id"]
                }),
                requires_permission: false,
                reaches_third_party: true,
                cost_micros: None,
            },
            ConnectorTool {
                name: CHATS.to_string(),
                description: "List your Teams chats: the one-to-one and group chats. Each row \
                     gives a chat id and its topic or kind. Give a chat id to chat_messages or post."
                    .to_string(),
                parameters_schema: serde_json::json!({
                    "type": "object",
                    "properties": {
                        "max": { "type": "integer", "description": "how many chats to return, 1 to 50. The default is 20." }
                    }
                }),
                requires_permission: false,
                reaches_third_party: true,
                cost_micros: None,
            },
            ConnectorTool {
                name: CHAT_MESSAGES.to_string(),
                description: "Read the recent messages in a Teams chat. Each message gives its id, \
                     its author and its text."
                    .to_string(),
                parameters_schema: serde_json::json!({
                    "type": "object",
                    "properties": {
                        "chat_id": { "type": "string", "description": "the id of the chat, from chats." },
                        "max": { "type": "integer", "description": "how many messages to return, 1 to 50. The default is 20." }
                    },
                    "required": ["chat_id"]
                }),
                requires_permission: false,
                reaches_third_party: true,
                cost_micros: None,
            },
            ConnectorTool {
                name: POST.to_string(),
                description: "Post a message. Give a chat id to post to a chat, or a team id and a \
                     channel id to post to a channel."
                    .to_string(),
                parameters_schema: serde_json::json!({
                    "type": "object",
                    "properties": {
                        "text": { "type": "string", "description": "the message text." },
                        "chat_id": { "type": "string", "description": "the chat to post to." },
                        "team_id": { "type": "string", "description": "the team of the channel to post to." },
                        "channel_id": { "type": "string", "description": "the channel to post to." }
                    },
                    "required": ["text"]
                }),
                requires_permission: true,
                reaches_third_party: true,
                cost_micros: None,
            },
        ]
    }

    fn call(&self, tool: &str, args: &serde_json::Value) -> Result<String, ConnectorError> {
        match tool {
            TEAMS => self.list_teams(),
            CHANNELS => self.channels(args),
            CHANNEL_MESSAGES => self.channel_messages(args),
            CHATS => self.chats(args),
            CHAT_MESSAGES => self.chat_messages(args),
            POST => self.post(args),
            other => Err(ConnectorError::UnknownTool(other.to_string())),
        }
    }
}

impl TeamsConnector {
    fn list_teams(&self) -> Result<String, ConnectorError> {
        let json = parse(&self.request("GET", &url("/me/joinedTeams"), None)?)?;
        format_named(
            &json,
            "team",
            "You are not a member of any team.",
            "Give a team id to channels.",
        )
    }

    fn channels(&self, args: &serde_json::Value) -> Result<String, ConnectorError> {
        let team = required(args, "team_id")?;
        let path = format!("/teams/{}/channels", encode(&team));
        let json = parse(&self.request("GET", &url(&path), None)?)?;
        format_named(
            &json,
            "channel",
            "The team has no channels.",
            "Give a team id and a channel id to channel_messages.",
        )
    }

    fn channel_messages(&self, args: &serde_json::Value) -> Result<String, ConnectorError> {
        let team = required(args, "team_id")?;
        let channel = required(args, "channel_id")?;
        let path = format!(
            "/teams/{}/channels/{}/messages?$top={}",
            encode(&team),
            encode(&channel),
            bounded_max(args)
        );
        let json = parse(&self.request("GET", &url(&path), None)?)?;
        format_messages(&json, "The channel has no messages.")
    }

    fn chats(&self, args: &serde_json::Value) -> Result<String, ConnectorError> {
        let path = format!("/me/chats?$top={}", bounded_max(args));
        let json = parse(&self.request("GET", &url(&path), None)?)?;
        format_chats(&json)
    }

    fn chat_messages(&self, args: &serde_json::Value) -> Result<String, ConnectorError> {
        let chat = required(args, "chat_id")?;
        let path = format!(
            "/chats/{}/messages?$top={}",
            encode(&chat),
            bounded_max(args)
        );
        let json = parse(&self.request("GET", &url(&path), None)?)?;
        format_messages(&json, "The chat has no messages.")
    }

    fn post(&self, args: &serde_json::Value) -> Result<String, ConnectorError> {
        let text = required(args, "text")?;
        let payload = serde_json::json!({ "body": { "content": text } });
        let (path, where_to) =
            if let Some(chat) = str_arg(args, "chat_id").filter(|v| !v.is_empty()) {
                (
                    format!("/chats/{}/messages", encode(&chat)),
                    format!("chat {chat}"),
                )
            } else {
                let team = required(args, "team_id")?;
                let channel = required(args, "channel_id")?;
                (
                    format!(
                        "/teams/{}/channels/{}/messages",
                        encode(&team),
                        encode(&channel)
                    ),
                    format!("channel {channel}"),
                )
            };
        self.request("POST", &url(&path), Some(&payload))?;
        Ok(format!("Posted to {where_to}."))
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
                "Whelk has no Microsoft token for this server. Connect Teams on the server, in \
                 Connectors, then try again."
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
            "Microsoft Graph refused the call with HTTP {status}: {detail}. Reconnect Teams on the \
             server, in Connectors, and grant the Teams scopes."
        );
    }
    format!("Microsoft Graph answered HTTP {status}: {detail}")
}

/// Format a Graph collection of objects that each carry `id` and `displayName`.
fn format_named(
    json: &serde_json::Value,
    noun: &str,
    empty: &str,
    footer: &str,
) -> Result<String, ConnectorError> {
    let rows = values(json);
    if rows.is_empty() {
        return Ok(empty.to_string());
    }
    let mut out = String::new();
    for row in rows {
        let id = row
            .get("id")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("?");
        let name = row
            .get("displayName")
            .and_then(serde_json::Value::as_str)
            .filter(|name| !name.is_empty())
            .unwrap_or("(unnamed)");
        out.push_str(&format!("{noun} {id}: {name}\n"));
    }
    out.push_str(footer);
    Ok(out)
}

fn format_chats(json: &serde_json::Value) -> Result<String, ConnectorError> {
    let rows = values(json);
    if rows.is_empty() {
        return Ok("You have no chats.".to_string());
    }
    let mut out = String::new();
    for row in rows {
        let id = row
            .get("id")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("?");
        let topic = row
            .get("topic")
            .and_then(serde_json::Value::as_str)
            .filter(|topic| !topic.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| {
                row.get("chatType")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("chat")
                    .to_string()
            });
        out.push_str(&format!("chat {id}: {topic}\n"));
    }
    out.push_str("Give a chat id to chat_messages, or to post.");
    Ok(out)
}

fn format_messages(json: &serde_json::Value, empty: &str) -> Result<String, ConnectorError> {
    let rows = values(json);
    if rows.is_empty() {
        return Ok(empty.to_string());
    }
    let mut out = String::new();
    for row in rows {
        let id = row
            .get("id")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("?");
        let author = row
            .get("from")
            .and_then(|from| from.get("user"))
            .and_then(|user| user.get("displayName"))
            .and_then(serde_json::Value::as_str)
            .unwrap_or("unknown");
        let text = row
            .get("body")
            .and_then(|body| body.get("content"))
            .and_then(serde_json::Value::as_str)
            .map(strip_html)
            .unwrap_or_default();
        out.push_str(&format!("[{id}] {author}: {}\n", text.trim()));
    }
    out.push_str("Give an id to post as a reply target, or a chat or channel to post.");
    Ok(out)
}

/// A Teams message body is HTML. Replace the tags with nothing and collapse the
/// result, so the model reads the text, not the markup.
fn strip_html(html: &str) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    for ch in html.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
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
        let policy = TeamsConnector::stub("curl", "t").egress();
        assert!(policy.admits(GRAPH_HOST));
        assert!(!policy.admits("login.microsoftonline.com"));
        assert!(!policy.admits("microsoft.com"));
        assert!(!policy.admits("evil.example"));
    }

    #[test]
    fn the_read_tools_are_free_and_post_parks() {
        let connector = TeamsConnector::stub("curl", "t");
        assert!(connector.badged());
        let flag = |name: &str| {
            connector
                .tools()
                .into_iter()
                .find(|tool| tool.name == name)
                .map(|tool| tool.requires_permission)
                .unwrap()
        };
        assert!(!flag(TEAMS));
        assert!(!flag(CHANNELS));
        assert!(!flag(CHANNEL_MESSAGES));
        assert!(!flag(CHATS));
        assert!(!flag(CHAT_MESSAGES));
        assert!(flag(POST));
        for tool in connector.tools() {
            assert!(tool.reaches_third_party, "{}", tool.name);
        }
    }

    #[test]
    fn an_unknown_tool_is_refused_by_name() {
        let err = TeamsConnector::stub("curl", "t").call("delete_message", &serde_json::json!({}));
        assert!(matches!(err, Err(ConnectorError::UnknownTool(_))));
    }

    #[test]
    fn a_missing_required_field_names_the_argument() {
        let err = TeamsConnector::stub("curl", "t")
            .call("channels", &serde_json::json!({}))
            .unwrap_err();
        assert!(err.to_string().contains("`team_id` is required"), "{err}");
    }

    #[test]
    fn post_needs_a_chat_or_a_channel() {
        let err = TeamsConnector::stub("curl", "t")
            .call("post", &serde_json::json!({ "text": "hi" }))
            .unwrap_err();
        assert!(err.to_string().contains("`team_id` is required"), "{err}");
    }

    #[test]
    fn teams_and_channels_read_as_lines_and_an_empty_set_says_so() {
        let body = serde_json::json!({
            "value": [
                { "id": "T1", "displayName": "Platform" },
                { "id": "T2", "displayName": "Design" }
            ]
        });
        let out = format_named(&body, "team", "none", "footer").unwrap();
        assert!(out.contains("team T1: Platform"), "{out}");
        assert!(out.contains("team T2: Design"), "{out}");
        let empty = format_named(&serde_json::json!({ "value": [] }), "team", "none", "f").unwrap();
        assert_eq!(empty, "none");
    }

    #[test]
    fn messages_show_the_author_and_strip_the_html_body() {
        let body = serde_json::json!({
            "value": [
                { "id": "M1", "from": { "user": { "displayName": "Ada" } },
                  "body": { "content": "<p>hello <b>team</b></p>" } }
            ]
        });
        let out = format_messages(&body, "empty").unwrap();
        assert!(out.contains("[M1] Ada: hello team"), "{out}");
    }

    #[test]
    fn strip_html_removes_tags_and_collapses_whitespace() {
        assert_eq!(strip_html("<div>a\n  b</div>"), "a b");
        assert_eq!(strip_html("plain"), "plain");
    }

    #[test]
    fn an_http_401_tells_the_person_to_reconnect() {
        let sentence = error_sentence(
            401,
            &serde_json::json!({ "error": { "code": "InvalidAuthenticationToken", "message": "Access token is empty." } }).to_string(),
        );
        assert!(sentence.contains("Access token is empty."), "{sentence}");
        assert!(sentence.contains("Reconnect Teams"), "{sentence}");
    }
}

#[cfg(all(test, unix))]
mod subprocess_tests {
    use super::*;

    const ECHO_ARGV: &str = "for a in \"$@\"; do printf '%s\\n' \"$a\"; done\n";

    fn sink_path(tag: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!(
            "whelk-teams-{tag}-{}-{:?}.txt",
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
            TeamsConnector::stub(stub.to_string_lossy().to_string(), "graph-secret")
                .call("teams", &serde_json::json!({}))
        })
        .unwrap_err();
        let argv = err.to_string();
        assert!(argv.contains("--proto"), "{argv}");
        assert!(argv.contains("=https"), "{argv}");
        assert!(argv.contains("-K"), "{argv}");
        assert!(!argv.contains("-L"), "{argv}");
        assert!(
            !argv.contains("graph-secret"),
            "the access token must never ride argv: {argv}"
        );
    }

    #[test]
    fn channel_messages_gets_the_path_with_top_and_the_bearer_on_stdin() {
        let sink = sink_path("channel_messages");
        let script = format!(
            "cat > '{}'; printf '%s' '{{\"value\":[]}}'; printf '\\n200'\n",
            sink.display()
        );
        let out = crate::stub_process::with_stub("curl-sink", &script, |stub| {
            TeamsConnector::stub(stub.to_string_lossy().to_string(), "graph-token").call(
                "channel_messages",
                &serde_json::json!({ "team_id": "T1", "channel_id": "C1", "max": 5 }),
            )
        })
        .unwrap();
        assert!(out.contains("no messages"), "{out}");
        let config = std::fs::read_to_string(&sink).unwrap();
        let _ = std::fs::remove_file(&sink);
        assert!(
            config.contains(
                "url = \"https://graph.microsoft.com/v1.0/teams/T1/channels/C1/messages?$top=5\""
            ),
            "{config}"
        );
        assert!(config.contains("request = \"GET\""), "{config}");
        assert!(
            config.contains("header = \"Authorization: Bearer graph-token\""),
            "{config}"
        );
    }

    #[test]
    fn posting_to_a_chat_posts_the_body_content_as_json() {
        let sink = sink_path("post");
        let script = format!(
            "cat > '{}'; printf '%s' '{{\"id\":\"M9\"}}'; printf '\\n201'\n",
            sink.display()
        );
        let out = crate::stub_process::with_stub("curl-sink", &script, |stub| {
            TeamsConnector::stub(stub.to_string_lossy().to_string(), "graph-token").call(
                "post",
                &serde_json::json!({ "chat_id": "19:abc", "text": "hi team" }),
            )
        })
        .unwrap();
        assert!(out.contains("Posted to chat 19:abc"), "{out}");
        let config = std::fs::read_to_string(&sink).unwrap();
        let _ = std::fs::remove_file(&sink);
        assert!(
            config.contains("url = \"https://graph.microsoft.com/v1.0/chats/19%3Aabc/messages\""),
            "{config}"
        );
        assert!(config.contains("request = \"POST\""), "{config}");
        assert!(config.contains("hi team"), "{config}");
    }

    #[test]
    fn a_missing_token_is_an_actionable_error_and_runs_no_curl() {
        let connector = TeamsConnector {
            credential: std::sync::Arc::new(|| None),
            curl: "/bin/false".to_string(),
            check_egress: false,
        };
        let err = connector.call("teams", &serde_json::json!({})).unwrap_err();
        assert!(err.to_string().contains("Connect Teams"), "{err}");
    }
}
