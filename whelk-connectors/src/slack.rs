use std::io::Write;
use std::process::Stdio;

use crate::openapi::Credential;
use crate::{Connector, ConnectorError, ConnectorTool};

const SLACK_HOST: &str = "slack.com";

const CHANNELS: &str = "channels";

const HISTORY: &str = "history";

const REPLIES: &str = "replies";

const POST: &str = "post";

const DEFAULT_MAX: i64 = 20;

const MAX_LIMIT: i64 = 100;

const MAX_RESPONSE_BYTES: usize = 4 * 1024 * 1024;

pub struct SlackConnector {
    credential: Credential,
    curl: String,
    check_egress: bool,
}

impl SlackConnector {
    pub fn new(credential: Credential) -> Self {
        SlackConnector {
            credential,
            curl: "curl".to_string(),
            check_egress: true,
        }
    }

    #[cfg(test)]
    pub(crate) fn stub(curl: impl Into<String>, token: impl Into<String>) -> Self {
        let token = token.into();
        SlackConnector {
            credential: std::sync::Arc::new(move || Some(token.clone())),
            curl: curl.into(),
            check_egress: false,
        }
    }

    /// The operator's setup check: name the workspace this token reaches, or say
    /// why it does not. It calls `auth.test`, which needs no scope.
    pub fn check(&self) -> Result<String, ConnectorError> {
        let json = self.api("POST", "auth.test", &[], None)?;
        let team = json
            .get("team")
            .and_then(serde_json::Value::as_str)
            .filter(|team| !team.is_empty())
            .unwrap_or("your workspace");
        Ok(format!("Slack accepted the token for {team}."))
    }
}

impl Connector for SlackConnector {
    fn id(&self) -> &str {
        "slack"
    }

    fn badged(&self) -> bool {
        true
    }

    fn egress(&self) -> crate::egress_guard::HostPolicy {
        crate::egress_guard::HostPolicy::Declared(vec![SLACK_HOST.to_string()])
    }

    fn tools(&self) -> Vec<ConnectorTool> {
        vec![
            ConnectorTool {
                name: CHANNELS.to_string(),
                description: "List the Slack channels this workspace connected. Each row gives a \
                     channel id and its name. Give a channel id to history or post."
                    .to_string(),
                parameters_schema: serde_json::json!({
                    "type": "object",
                    "properties": {
                        "max": { "type": "integer", "description": "how many channels to return, 1 to 100. The default is 20." }
                    }
                }),
                requires_permission: false,
                reaches_third_party: true,
                cost_micros: None,
            },
            ConnectorTool {
                name: HISTORY.to_string(),
                description: "Read the most recent messages in a Slack channel: the new \
                     notifications and posts. Each message gives its timestamp (ts), its author \
                     and its text. A message with replies gives its reply count; read the thread \
                     with replies."
                    .to_string(),
                parameters_schema: serde_json::json!({
                    "type": "object",
                    "properties": {
                        "channel": { "type": "string", "description": "the id of the channel to read, from channels." },
                        "max": { "type": "integer", "description": "how many messages to return, 1 to 100. The default is 20." }
                    },
                    "required": ["channel"]
                }),
                requires_permission: false,
                reaches_third_party: true,
                cost_micros: None,
            },
            ConnectorTool {
                name: REPLIES.to_string(),
                description: "Read a Slack thread: the parent message and its replies. Give the \
                     channel id and the thread timestamp (ts) of the parent message."
                    .to_string(),
                parameters_schema: serde_json::json!({
                    "type": "object",
                    "properties": {
                        "channel": { "type": "string", "description": "the id of the channel that holds the thread." },
                        "ts": { "type": "string", "description": "the timestamp (ts) of the thread's parent message, from history." },
                        "max": { "type": "integer", "description": "how many replies to return, 1 to 100. The default is 20." }
                    },
                    "required": ["channel", "ts"]
                }),
                requires_permission: false,
                reaches_third_party: true,
                cost_micros: None,
            },
            ConnectorTool {
                name: POST.to_string(),
                description:
                    "Post a message to a Slack channel. Give the channel id and the text. \
                     To reply in a thread, give the parent message's ts as thread_ts."
                        .to_string(),
                parameters_schema: serde_json::json!({
                    "type": "object",
                    "properties": {
                        "channel": { "type": "string", "description": "the id of the channel to post in." },
                        "text": { "type": "string", "description": "the message text." },
                        "thread_ts": { "type": "string", "description": "the ts of a parent message, to reply in its thread. Leave it out to post to the channel." }
                    },
                    "required": ["channel", "text"]
                }),
                requires_permission: true,
                reaches_third_party: true,
                cost_micros: None,
            },
        ]
    }

    fn call(&self, tool: &str, args: &serde_json::Value) -> Result<String, ConnectorError> {
        match tool {
            CHANNELS => self.channels(args),
            HISTORY => self.history(args),
            REPLIES => self.replies(args),
            POST => self.post(args),
            other => Err(ConnectorError::UnknownTool(other.to_string())),
        }
    }
}

impl SlackConnector {
    fn channels(&self, args: &serde_json::Value) -> Result<String, ConnectorError> {
        let limit = bounded_max(args).to_string();
        let query = [
            ("types", "public_channel,private_channel"),
            ("exclude_archived", "true"),
            ("limit", limit.as_str()),
        ];
        let json = self.api("GET", "conversations.list", &query, None)?;
        format_channels(&json)
    }

    fn history(&self, args: &serde_json::Value) -> Result<String, ConnectorError> {
        let channel = required(args, "channel")?;
        let limit = bounded_max(args).to_string();
        let query = [("channel", channel.as_str()), ("limit", limit.as_str())];
        let json = self.api("GET", "conversations.history", &query, None)?;
        format_messages(&json, "The channel has no messages.")
    }

    fn replies(&self, args: &serde_json::Value) -> Result<String, ConnectorError> {
        let channel = required(args, "channel")?;
        let ts = required(args, "ts")?;
        let limit = bounded_max(args).to_string();
        let query = [
            ("channel", channel.as_str()),
            ("ts", ts.as_str()),
            ("limit", limit.as_str()),
        ];
        let json = self.api("GET", "conversations.replies", &query, None)?;
        format_messages(&json, "The thread has no messages.")
    }

    fn post(&self, args: &serde_json::Value) -> Result<String, ConnectorError> {
        let channel = required(args, "channel")?;
        let text = required(args, "text")?;
        let mut payload = serde_json::json!({ "channel": channel, "text": text });
        if let Some(thread_ts) = str_arg(args, "thread_ts").filter(|value| !value.is_empty()) {
            payload["thread_ts"] = serde_json::Value::String(thread_ts);
        }
        let json = self.api("POST", "chat.postMessage", &[], Some(&payload))?;
        let ts = json
            .get("ts")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("");
        if ts.is_empty() {
            Ok(format!("Posted to {channel}."))
        } else {
            Ok(format!("Posted to {channel} at {ts}."))
        }
    }

    /// One Slack Web API call. It builds the method URL, adds the query for a
    /// GET or the JSON body for a POST, runs the request, and reads Slack's
    /// `ok` field. Slack answers HTTP 200 even for a logical failure, so a
    /// successful HTTP status is not a successful call; the `ok` field is.
    fn api(
        &self,
        http_method: &str,
        method: &str,
        query: &[(&str, &str)],
        body: Option<&serde_json::Value>,
    ) -> Result<serde_json::Value, ConnectorError> {
        let mut url = format!("https://{SLACK_HOST}/api/{method}");
        if !query.is_empty() {
            let pairs: Vec<String> = query
                .iter()
                .map(|(key, value)| format!("{}={}", encode(key), encode(value)))
                .collect();
            url.push('?');
            url.push_str(&pairs.join("&"));
        }
        let raw = self.request(http_method, &url, body)?;
        let json = parse(&raw)?;
        if json.get("ok").and_then(serde_json::Value::as_bool) != Some(true) {
            let error = json
                .get("error")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("unknown_error");
            return Err(ConnectorError::Failed(error_sentence(method, error)));
        }
        Ok(json)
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
                "Whelk has no Slack access token for this server. Connect Slack on the server, \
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
                "Could not run curl for the Slack call: {e}. Install curl on the server."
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
                "The Slack service could not be reached. {reason}"
            )));
        }
        let text = String::from_utf8_lossy(&output.stdout).to_string();
        let (raw_body, code) = text.rsplit_once('\n').unwrap_or(("", text.as_str()));
        let status = code.trim().parse::<u16>().unwrap_or(0);
        if !(200..300).contains(&status) {
            return Err(ConnectorError::Failed(format!(
                "{SLACK_HOST} answered HTTP {status}: {}",
                clip(raw_body.trim(), 400)
            )));
        }
        Ok(raw_body.to_string())
    }
}

/// Map a Slack `error` code to a sentence that says what to do. An auth or
/// scope failure tells the operator to reconnect Slack with the scope.
fn error_sentence(method: &str, error: &str) -> String {
    match error {
        "not_authed" | "invalid_auth" | "token_revoked" | "account_inactive" => format!(
            "Slack refused the call: {error}. Reconnect Slack on the server, in Connectors."
        ),
        "missing_scope" | "not_allowed_token_type" => format!(
            "Slack refused {method}: {error}. The Slack app is missing a scope for this call. \
             Reconnect Slack and grant the channels, history and chat scopes."
        ),
        "channel_not_found" => {
            "Slack has no channel with that id. List the channels with channels, and use an id \
             from there."
                .to_string()
        }
        "not_in_channel" => {
            "The Slack app is not in that channel. Add the app to the channel in Slack, then try \
             again."
                .to_string()
        }
        other => format!("Slack refused {method}: {other}."),
    }
}

fn format_channels(json: &serde_json::Value) -> Result<String, ConnectorError> {
    let channels = json
        .get("channels")
        .and_then(serde_json::Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    if channels.is_empty() {
        return Ok(
            "No channels are connected. Add the Slack app to a channel in Slack.".to_string(),
        );
    }
    let mut out = String::new();
    for channel in channels {
        let id = channel
            .get("id")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("?");
        let name = channel
            .get("name")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("(unnamed)");
        let private = channel
            .get("is_private")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false);
        if private {
            out.push_str(&format!("{id}: #{name} (private)\n"));
        } else {
            out.push_str(&format!("{id}: #{name}\n"));
        }
    }
    out.push_str("Give a channel id to history, or to post.");
    Ok(out)
}

fn format_messages(json: &serde_json::Value, empty: &str) -> Result<String, ConnectorError> {
    let messages = json
        .get("messages")
        .and_then(serde_json::Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    if messages.is_empty() {
        return Ok(empty.to_string());
    }
    let mut out = String::new();
    for message in messages {
        let ts = message
            .get("ts")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("?");
        let author = message
            .get("user")
            .and_then(serde_json::Value::as_str)
            .or_else(|| message.get("bot_id").and_then(serde_json::Value::as_str))
            .unwrap_or("unknown");
        let text = message
            .get("text")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("")
            .trim();
        let replies = message
            .get("reply_count")
            .and_then(serde_json::Value::as_i64)
            .unwrap_or(0);
        out.push_str(&format!("[{ts}] {author}: {text}"));
        if replies > 0 {
            let word = if replies == 1 { "reply" } else { "replies" };
            out.push_str(&format!(" ({replies} {word}; read with replies)"));
        }
        out.push('\n');
    }
    out.push_str(
        "A ts is a message timestamp. Give a channel and a ts to replies, or to post as thread_ts.",
    );
    Ok(out)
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
        .map_err(|e| ConnectorError::Failed(format!("The Slack answer could not be read: {e}")))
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
    fn the_declared_host_is_slack() {
        let policy = SlackConnector::stub("curl", "t").egress();
        assert!(policy.admits(SLACK_HOST));
        assert!(!policy.admits("api.slack.com"));
        assert!(!policy.admits("files.slack.com"));
        assert!(!policy.admits("evil.example"));
    }

    #[test]
    fn the_read_tools_are_free_and_post_parks() {
        let connector = SlackConnector::stub("curl", "t");
        assert!(connector.badged());
        let flag = |name: &str| {
            connector
                .tools()
                .into_iter()
                .find(|tool| tool.name == name)
                .map(|tool| tool.requires_permission)
                .unwrap()
        };
        assert!(!flag(CHANNELS));
        assert!(!flag(HISTORY));
        assert!(!flag(REPLIES));
        assert!(flag(POST));
        for tool in connector.tools() {
            assert!(tool.reaches_third_party, "{}", tool.name);
        }
    }

    #[test]
    fn an_unknown_tool_is_refused_by_name() {
        let err = SlackConnector::stub("curl", "t").call("delete_message", &serde_json::json!({}));
        assert!(matches!(err, Err(ConnectorError::UnknownTool(_))));
    }

    #[test]
    fn a_missing_required_field_names_the_argument() {
        let err = SlackConnector::stub("curl", "t")
            .call("history", &serde_json::json!({}))
            .unwrap_err();
        assert!(err.to_string().contains("`channel` is required"), "{err}");
    }

    #[test]
    fn channels_read_as_lines_and_an_empty_set_says_so() {
        let body = serde_json::json!({
            "ok": true,
            "channels": [
                { "id": "C1", "name": "general", "is_private": false },
                { "id": "C2", "name": "secrets", "is_private": true }
            ]
        });
        let out = format_channels(&body).unwrap();
        assert!(out.contains("C1: #general"), "{out}");
        assert!(out.contains("C2: #secrets (private)"), "{out}");
        let empty = format_channels(&serde_json::json!({ "ok": true, "channels": [] })).unwrap();
        assert!(empty.contains("No channels are connected"), "{empty}");
    }

    #[test]
    fn messages_show_the_ts_author_text_and_reply_count() {
        let body = serde_json::json!({
            "ok": true,
            "messages": [
                { "ts": "1700000000.000100", "user": "U1", "text": "hello", "reply_count": 2 },
                { "ts": "1700000001.000200", "user": "U2", "text": "no replies" }
            ]
        });
        let out = format_messages(&body, "empty").unwrap();
        assert!(
            out.contains("[1700000000.000100] U1: hello (2 replies; read with replies)"),
            "{out}"
        );
        assert!(out.contains("[1700000001.000200] U2: no replies"), "{out}");
        let empty = format_messages(
            &serde_json::json!({ "ok": true, "messages": [] }),
            "The channel has no messages.",
        )
        .unwrap();
        assert!(empty.contains("no messages"), "{empty}");
    }

    #[test]
    fn a_missing_scope_error_tells_the_person_to_reconnect_with_the_scope() {
        let sentence = error_sentence("conversations.history", "missing_scope");
        assert!(sentence.contains("missing a scope"), "{sentence}");
        assert!(sentence.contains("Reconnect Slack"), "{sentence}");
    }

    #[test]
    fn an_invalid_auth_error_tells_the_person_to_reconnect() {
        let sentence = error_sentence("auth.test", "invalid_auth");
        assert!(sentence.contains("Reconnect Slack"), "{sentence}");
    }
}

#[cfg(all(test, unix))]
mod subprocess_tests {
    use super::*;

    const ECHO_ARGV: &str = "for a in \"$@\"; do printf '%s\\n' \"$a\"; done\n";

    fn sink_path(tag: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!(
            "whelk-slack-{tag}-{}-{:?}.txt",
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
            SlackConnector::stub(stub.to_string_lossy().to_string(), "xoxb-secret")
                .call("channels", &serde_json::json!({}))
        })
        .unwrap_err();
        let argv = err.to_string();
        assert!(argv.contains("--proto"), "{argv}");
        assert!(argv.contains("=https"), "{argv}");
        assert!(argv.contains("-K"), "{argv}");
        assert!(!argv.contains("-L"), "{argv}");
        assert!(
            !argv.contains("xoxb-secret"),
            "the access token must never ride argv: {argv}"
        );
    }

    #[test]
    fn history_gets_the_channel_and_limit_on_the_query_with_the_bearer_on_stdin() {
        let sink = sink_path("history");
        let script = format!(
            "cat > '{}'; printf '%s' '{{\"ok\":true,\"messages\":[]}}'; printf '\\n200'\n",
            sink.display()
        );
        let out = crate::stub_process::with_stub("curl-sink", &script, |stub| {
            SlackConnector::stub(stub.to_string_lossy().to_string(), "xoxb-token").call(
                "history",
                &serde_json::json!({ "channel": "C123", "max": 5 }),
            )
        })
        .unwrap();
        assert!(out.contains("no messages"), "{out}");
        let config = std::fs::read_to_string(&sink).unwrap();
        let _ = std::fs::remove_file(&sink);
        assert!(
            config.contains(
                "url = \"https://slack.com/api/conversations.history?channel=C123&limit=5\""
            ),
            "{config}"
        );
        assert!(config.contains("request = \"GET\""), "{config}");
        assert!(
            config.contains("header = \"Authorization: Bearer xoxb-token\""),
            "{config}"
        );
    }

    #[test]
    fn posting_posts_the_channel_text_and_thread_ts_as_json() {
        let sink = sink_path("post");
        let script = format!(
            "cat > '{}'; printf '%s' '{{\"ok\":true,\"ts\":\"1700000002.000300\"}}'; printf '\\n200'\n",
            sink.display()
        );
        let out = crate::stub_process::with_stub("curl-sink", &script, |stub| {
            SlackConnector::stub(stub.to_string_lossy().to_string(), "xoxb-token").call(
                "post",
                &serde_json::json!({ "channel": "C9", "text": "hi team", "thread_ts": "1700000000.000100" }),
            )
        })
        .unwrap();
        assert!(out.contains("1700000002.000300"), "{out}");
        let config = std::fs::read_to_string(&sink).unwrap();
        let _ = std::fs::remove_file(&sink);
        assert!(
            config.contains("url = \"https://slack.com/api/chat.postMessage\""),
            "{config}"
        );
        assert!(config.contains("request = \"POST\""), "{config}");
        assert!(config.contains("hi team"), "{config}");
        assert!(config.contains("1700000000.000100"), "{config}");
    }

    #[test]
    fn a_logical_error_with_http_200_is_surfaced_not_swallowed() {
        let script =
            "printf '%s' '{\"ok\":false,\"error\":\"channel_not_found\"}'; printf '\\n200'\n";
        let err = crate::stub_process::with_stub("curl-sink", script, |stub| {
            SlackConnector::stub(stub.to_string_lossy().to_string(), "xoxb-token")
                .call("history", &serde_json::json!({ "channel": "C404" }))
        })
        .unwrap_err();
        assert!(err.to_string().contains("no channel with that id"), "{err}");
    }

    #[test]
    fn a_missing_token_is_an_actionable_error_and_runs_no_curl() {
        let connector = SlackConnector {
            credential: std::sync::Arc::new(|| None),
            curl: "/bin/false".to_string(),
            check_egress: false,
        };
        let err = connector
            .call("channels", &serde_json::json!({}))
            .unwrap_err();
        assert!(err.to_string().contains("Connect Slack"), "{err}");
    }
}
