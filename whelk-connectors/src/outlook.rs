use std::io::Write;
use std::process::Stdio;

use crate::openapi::Credential;
use crate::{Connector, ConnectorError, ConnectorTool};

const GRAPH_HOST: &str = "graph.microsoft.com";

const INBOX: &str = "inbox";

const READ_MAIL: &str = "read_mail";

const SEND_MAIL: &str = "send_mail";

const CALENDAR: &str = "calendar";

const CREATE_EVENT: &str = "create_event";

const DEFAULT_MAX: i64 = 20;

const MAX_LIMIT: i64 = 50;

const MAX_RESPONSE_BYTES: usize = 4 * 1024 * 1024;

pub struct OutlookConnector {
    credential: Credential,
    curl: String,
    check_egress: bool,
}

impl OutlookConnector {
    pub fn new(credential: Credential) -> Self {
        OutlookConnector {
            credential,
            curl: "curl".to_string(),
            check_egress: true,
        }
    }

    #[cfg(test)]
    pub(crate) fn stub(curl: impl Into<String>, token: impl Into<String>) -> Self {
        let token = token.into();
        OutlookConnector {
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

impl Connector for OutlookConnector {
    fn id(&self) -> &str {
        "outlook"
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
                name: INBOX.to_string(),
                description: "Read the recent messages in the Outlook inbox: the new mail. Each \
                     message gives its id, its sender, its subject and a preview. Read the full \
                     body with read_mail."
                    .to_string(),
                parameters_schema: serde_json::json!({
                    "type": "object",
                    "properties": {
                        "max": { "type": "integer", "description": "how many messages to return, 1 to 50. The default is 20." }
                    }
                }),
                requires_permission: false,
                reaches_third_party: true,
                cost_micros: None,
            },
            ConnectorTool {
                name: READ_MAIL.to_string(),
                description: "Read one Outlook message by its id: its subject, its sender and its \
                     body text."
                    .to_string(),
                parameters_schema: serde_json::json!({
                    "type": "object",
                    "properties": {
                        "message_id": { "type": "string", "description": "the id of the message, from inbox." }
                    },
                    "required": ["message_id"]
                }),
                requires_permission: false,
                reaches_third_party: true,
                cost_micros: None,
            },
            ConnectorTool {
                name: SEND_MAIL.to_string(),
                description: "Send an email from the connected Outlook account. Give the \
                     recipients, a subject and the body text."
                    .to_string(),
                parameters_schema: serde_json::json!({
                    "type": "object",
                    "properties": {
                        "to": { "type": "string", "description": "the recipient addresses, separated by commas." },
                        "subject": { "type": "string", "description": "the subject line." },
                        "body": { "type": "string", "description": "the body text." }
                    },
                    "required": ["to", "subject", "body"]
                }),
                requires_permission: true,
                reaches_third_party: true,
                cost_micros: None,
            },
            ConnectorTool {
                name: CALENDAR.to_string(),
                description: "List the upcoming events in the Outlook calendar. Each event gives \
                     its id, its subject and its start and end times."
                    .to_string(),
                parameters_schema: serde_json::json!({
                    "type": "object",
                    "properties": {
                        "max": { "type": "integer", "description": "how many events to return, 1 to 50. The default is 20." }
                    }
                }),
                requires_permission: false,
                reaches_third_party: true,
                cost_micros: None,
            },
            ConnectorTool {
                name: CREATE_EVENT.to_string(),
                description: "Create a calendar event. Give a subject, a start time and an end \
                     time as ISO 8601 (for example 2026-11-10T15:00:00). Give attendees as a \
                     comma-separated list of addresses."
                    .to_string(),
                parameters_schema: serde_json::json!({
                    "type": "object",
                    "properties": {
                        "subject": { "type": "string", "description": "the event title." },
                        "start": { "type": "string", "description": "the start, ISO 8601, for example 2026-11-10T15:00:00." },
                        "end": { "type": "string", "description": "the end, ISO 8601." },
                        "time_zone": { "type": "string", "description": "the IANA time zone, for example America/New_York. The default is UTC." },
                        "attendees": { "type": "string", "description": "the attendee addresses, separated by commas. Leave it out for none." }
                    },
                    "required": ["subject", "start", "end"]
                }),
                requires_permission: true,
                reaches_third_party: true,
                cost_micros: None,
            },
        ]
    }

    fn call(&self, tool: &str, args: &serde_json::Value) -> Result<String, ConnectorError> {
        match tool {
            INBOX => self.inbox(args),
            READ_MAIL => self.read_mail(args),
            SEND_MAIL => self.send_mail(args),
            CALENDAR => self.calendar(args),
            CREATE_EVENT => self.create_event(args),
            other => Err(ConnectorError::UnknownTool(other.to_string())),
        }
    }
}

impl OutlookConnector {
    fn inbox(&self, args: &serde_json::Value) -> Result<String, ConnectorError> {
        let path = format!(
            "/me/mailFolders/inbox/messages?$top={}&$select=id,subject,from,bodyPreview,receivedDateTime",
            bounded_max(args)
        );
        let json = parse(&self.request("GET", &url(&path), None)?)?;
        format_messages(&json)
    }

    fn read_mail(&self, args: &serde_json::Value) -> Result<String, ConnectorError> {
        let id = required(args, "message_id")?;
        let path = format!("/me/messages/{}", encode(&id));
        let json = parse(&self.request("GET", &url(&path), None)?)?;
        let subject = json
            .get("subject")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("(no subject)");
        let sender = sender_address(&json);
        let body = json
            .get("body")
            .and_then(|body| body.get("content"))
            .and_then(serde_json::Value::as_str)
            .map(strip_html)
            .unwrap_or_default();
        Ok(format!(
            "From: {sender}\nSubject: {subject}\n\n{}",
            body.trim()
        ))
    }

    fn send_mail(&self, args: &serde_json::Value) -> Result<String, ConnectorError> {
        let to = required(args, "to")?;
        let subject = required(args, "subject")?;
        let body = required(args, "body")?;
        let recipients: Vec<serde_json::Value> = to
            .split(',')
            .map(str::trim)
            .filter(|address| !address.is_empty())
            .map(|address| serde_json::json!({ "emailAddress": { "address": address } }))
            .collect();
        if recipients.is_empty() {
            return Err(ConnectorError::Failed(
                "`to` names no recipient.".to_string(),
            ));
        }
        let count = recipients.len();
        let payload = serde_json::json!({
            "message": {
                "subject": subject,
                "body": { "contentType": "Text", "content": body },
                "toRecipients": recipients
            }
        });
        self.request("POST", &url("/me/sendMail"), Some(&payload))?;
        let word = if count == 1 {
            "recipient"
        } else {
            "recipients"
        };
        Ok(format!("Sent the email to {count} {word}."))
    }

    fn calendar(&self, args: &serde_json::Value) -> Result<String, ConnectorError> {
        let path = format!(
            "/me/events?$top={}&$orderby=start/dateTime&$select=id,subject,start,end",
            bounded_max(args)
        );
        let json = parse(&self.request("GET", &url(&path), None)?)?;
        format_events(&json)
    }

    fn create_event(&self, args: &serde_json::Value) -> Result<String, ConnectorError> {
        let subject = required(args, "subject")?;
        let start = required(args, "start")?;
        let end = required(args, "end")?;
        let zone = str_arg(args, "time_zone")
            .filter(|zone| !zone.is_empty())
            .unwrap_or_else(|| "UTC".to_string());
        let mut payload = serde_json::json!({
            "subject": subject,
            "start": { "dateTime": start, "timeZone": zone },
            "end": { "dateTime": end, "timeZone": zone }
        });
        if let Some(attendees) = str_arg(args, "attendees").filter(|a| !a.trim().is_empty()) {
            let list: Vec<serde_json::Value> = attendees
                .split(',')
                .map(str::trim)
                .filter(|address| !address.is_empty())
                .map(|address| serde_json::json!({ "emailAddress": { "address": address }, "type": "required" }))
                .collect();
            if !list.is_empty() {
                payload["attendees"] = serde_json::Value::Array(list);
            }
        }
        let answer = parse(&self.request("POST", &url("/me/events"), Some(&payload))?)?;
        let link = answer
            .get("webLink")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("");
        if link.is_empty() {
            Ok(format!("Created the event \"{subject}\"."))
        } else {
            Ok(format!("Created the event \"{subject}\". It is at {link}."))
        }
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
                "Whelk has no Microsoft token for this server. Connect Outlook on the server, in \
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
            "Microsoft Graph refused the call with HTTP {status}: {detail}. Reconnect Outlook on \
             the server, in Connectors, and grant the mail and calendar scopes."
        );
    }
    format!("Microsoft Graph answered HTTP {status}: {detail}")
}

fn sender_address(message: &serde_json::Value) -> String {
    message
        .get("from")
        .and_then(|from| from.get("emailAddress"))
        .and_then(|email| {
            email
                .get("address")
                .or_else(|| email.get("name"))
                .and_then(serde_json::Value::as_str)
        })
        .unwrap_or("unknown")
        .to_string()
}

fn format_messages(json: &serde_json::Value) -> Result<String, ConnectorError> {
    let rows = values(json);
    if rows.is_empty() {
        return Ok("The inbox has no messages.".to_string());
    }
    let mut out = String::new();
    for row in rows {
        let id = row
            .get("id")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("?");
        let sender = sender_address(row);
        let subject = row
            .get("subject")
            .and_then(serde_json::Value::as_str)
            .filter(|subject| !subject.is_empty())
            .unwrap_or("(no subject)");
        let preview = row
            .get("bodyPreview")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        out.push_str(&format!(
            "[{id}] {sender} — {subject}: {}\n",
            clip(&preview, 160)
        ));
    }
    out.push_str("Give a message id to read_mail.");
    Ok(out)
}

fn format_events(json: &serde_json::Value) -> Result<String, ConnectorError> {
    let rows = values(json);
    if rows.is_empty() {
        return Ok("The calendar has no upcoming events.".to_string());
    }
    let mut out = String::new();
    for row in rows {
        let id = row
            .get("id")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("?");
        let subject = row
            .get("subject")
            .and_then(serde_json::Value::as_str)
            .filter(|subject| !subject.is_empty())
            .unwrap_or("(no subject)");
        let start = event_time(row, "start");
        let end = event_time(row, "end");
        out.push_str(&format!("[{id}] {start} to {end}: {subject}\n"));
    }
    out.push_str("Each time is in the event's own time zone.");
    Ok(out)
}

fn event_time(event: &serde_json::Value, key: &str) -> String {
    event
        .get(key)
        .and_then(|slot| slot.get("dateTime"))
        .and_then(serde_json::Value::as_str)
        .unwrap_or("?")
        .to_string()
}

/// A Graph message body is HTML. Replace each tag with a space and collapse the
/// result, so the model reads the text, not the markup, and words on either
/// side of a tag like `</p><p>` do not run together.
fn strip_html(html: &str) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    for ch in html.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => {
                in_tag = false;
                out.push(' ');
            }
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
        let policy = OutlookConnector::stub("curl", "t").egress();
        assert!(policy.admits(GRAPH_HOST));
        assert!(!policy.admits("outlook.office.com"));
        assert!(!policy.admits("evil.example"));
    }

    #[test]
    fn the_read_tools_are_free_and_the_write_tools_park() {
        let connector = OutlookConnector::stub("curl", "t");
        assert!(connector.badged());
        let flag = |name: &str| {
            connector
                .tools()
                .into_iter()
                .find(|tool| tool.name == name)
                .map(|tool| tool.requires_permission)
                .unwrap()
        };
        assert!(!flag(INBOX));
        assert!(!flag(READ_MAIL));
        assert!(!flag(CALENDAR));
        assert!(flag(SEND_MAIL));
        assert!(flag(CREATE_EVENT));
        for tool in connector.tools() {
            assert!(tool.reaches_third_party, "{}", tool.name);
        }
    }

    #[test]
    fn an_unknown_tool_is_refused_by_name() {
        let err = OutlookConnector::stub("curl", "t").call("delete_mail", &serde_json::json!({}));
        assert!(matches!(err, Err(ConnectorError::UnknownTool(_))));
    }

    #[test]
    fn a_missing_required_field_names_the_argument() {
        let err = OutlookConnector::stub("curl", "t")
            .call("read_mail", &serde_json::json!({}))
            .unwrap_err();
        assert!(
            err.to_string().contains("`message_id` is required"),
            "{err}"
        );
    }

    #[test]
    fn inbox_rows_show_sender_subject_and_preview() {
        let body = serde_json::json!({
            "value": [
                { "id": "M1", "subject": "Lunch",
                  "from": { "emailAddress": { "address": "ada@example.com" } },
                  "bodyPreview": "are you free\n  today" }
            ]
        });
        let out = format_messages(&body).unwrap();
        assert!(
            out.contains("[M1] ada@example.com — Lunch: are you free today"),
            "{out}"
        );
        let empty = format_messages(&serde_json::json!({ "value": [] })).unwrap();
        assert!(empty.contains("no messages"), "{empty}");
    }

    #[test]
    fn events_show_the_start_end_and_subject() {
        let body = serde_json::json!({
            "value": [
                { "id": "E1", "subject": "Review",
                  "start": { "dateTime": "2026-11-10T15:00:00.0000000" },
                  "end": { "dateTime": "2026-11-10T15:30:00.0000000" } }
            ]
        });
        let out = format_events(&body).unwrap();
        assert!(
            out.contains("[E1] 2026-11-10T15:00:00.0000000 to 2026-11-10T15:30:00.0000000: Review"),
            "{out}"
        );
    }

    #[test]
    fn strip_html_removes_tags_and_collapses_whitespace() {
        assert_eq!(strip_html("<p>a<br>b</p>"), "a b");
    }

    #[test]
    fn an_http_401_tells_the_person_to_reconnect() {
        let sentence = error_sentence(
            401,
            &serde_json::json!({ "error": { "code": "InvalidAuthenticationToken", "message": "Token expired." } }).to_string(),
        );
        assert!(sentence.contains("Token expired."), "{sentence}");
        assert!(sentence.contains("Reconnect Outlook"), "{sentence}");
    }
}

#[cfg(all(test, unix))]
mod subprocess_tests {
    use super::*;

    const ECHO_ARGV: &str = "for a in \"$@\"; do printf '%s\\n' \"$a\"; done\n";

    fn sink_path(tag: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!(
            "whelk-outlook-{tag}-{}-{:?}.txt",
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
            OutlookConnector::stub(stub.to_string_lossy().to_string(), "graph-secret")
                .call("inbox", &serde_json::json!({}))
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
    fn sending_mail_posts_the_message_with_recipients_on_stdin() {
        let sink = sink_path("send");
        let script = format!("cat > '{}'; printf '\\n202'\n", sink.display());
        let out = crate::stub_process::with_stub("curl-sink", &script, |stub| {
            OutlookConnector::stub(stub.to_string_lossy().to_string(), "graph-token").call(
                "send_mail",
                &serde_json::json!({ "to": "ada@example.com, bob@example.com", "subject": "Hi", "body": "hello" }),
            )
        })
        .unwrap();
        assert!(out.contains("Sent the email to 2 recipients"), "{out}");
        let config = std::fs::read_to_string(&sink).unwrap();
        let _ = std::fs::remove_file(&sink);
        assert!(
            config.contains("url = \"https://graph.microsoft.com/v1.0/me/sendMail\""),
            "{config}"
        );
        assert!(config.contains("request = \"POST\""), "{config}");
        assert!(config.contains("ada@example.com"), "{config}");
        assert!(config.contains("bob@example.com"), "{config}");
    }

    #[test]
    fn creating_an_event_posts_the_subject_times_and_zone() {
        let sink = sink_path("event");
        let script = format!(
            "cat > '{}'; printf '%s' '{{\"webLink\":\"https://outlook.office.com/e/1\"}}'; printf '\\n201'\n",
            sink.display()
        );
        let out = crate::stub_process::with_stub("curl-sink", &script, |stub| {
            OutlookConnector::stub(stub.to_string_lossy().to_string(), "graph-token").call(
                "create_event",
                &serde_json::json!({
                    "subject": "Sync",
                    "start": "2026-11-10T15:00:00",
                    "end": "2026-11-10T15:30:00",
                    "time_zone": "America/New_York",
                    "attendees": "ada@example.com"
                }),
            )
        })
        .unwrap();
        assert!(out.contains("https://outlook.office.com/e/1"), "{out}");
        let config = std::fs::read_to_string(&sink).unwrap();
        let _ = std::fs::remove_file(&sink);
        assert!(
            config.contains("url = \"https://graph.microsoft.com/v1.0/me/events\""),
            "{config}"
        );
        assert!(config.contains("America/New_York"), "{config}");
        assert!(config.contains("ada@example.com"), "{config}");
        assert!(config.contains("2026-11-10T15:00:00"), "{config}");
    }

    #[test]
    fn a_missing_token_is_an_actionable_error_and_runs_no_curl() {
        let connector = OutlookConnector {
            credential: std::sync::Arc::new(|| None),
            curl: "/bin/false".to_string(),
            check_egress: false,
        };
        let err = connector.call("inbox", &serde_json::json!({})).unwrap_err();
        assert!(err.to_string().contains("Connect Outlook"), "{err}");
    }
}
