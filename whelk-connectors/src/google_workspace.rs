use std::io::Write;
use std::process::Stdio;

use crate::openapi::Credential;
use crate::{Connector, ConnectorError, ConnectorTool};

const GMAIL_HOST: &str = "gmail.googleapis.com";

const GOOGLEAPIS_HOST: &str = "www.googleapis.com";

const DOCS_HOST: &str = "docs.googleapis.com";

const GMAIL_READ: &str = "gmail_read";

const GMAIL_SEND: &str = "gmail_send";

const CALENDAR_LIST: &str = "calendar_list";

const CALENDAR_CREATE_EVENT: &str = "calendar_create_event";

const DOCS_READ: &str = "docs_read";

const DEFAULT_MAX: i64 = 10;

const MAX_LIMIT: i64 = 50;

const MAX_RESPONSE_BYTES: usize = 4 * 1024 * 1024;

pub struct GoogleWorkspaceConnector {
    credential: Credential,
    curl: String,
    check_egress: bool,
}

impl GoogleWorkspaceConnector {
    pub fn new(credential: Credential) -> Self {
        GoogleWorkspaceConnector {
            credential,
            curl: "curl".to_string(),
            check_egress: true,
        }
    }

    #[cfg(test)]
    pub(crate) fn stub(curl: impl Into<String>, token: impl Into<String>) -> Self {
        let token = token.into();
        GoogleWorkspaceConnector {
            credential: std::sync::Arc::new(move || Some(token.clone())),
            curl: curl.into(),
            check_egress: false,
        }
    }
}

impl Connector for GoogleWorkspaceConnector {
    fn id(&self) -> &str {
        "google_workspace"
    }

    fn badged(&self) -> bool {
        true
    }

    fn egress(&self) -> crate::egress_guard::HostPolicy {
        crate::egress_guard::HostPolicy::Declared(vec![
            GMAIL_HOST.to_string(),
            GOOGLEAPIS_HOST.to_string(),
            DOCS_HOST.to_string(),
        ])
    }

    fn tools(&self) -> Vec<ConnectorTool> {
        vec![
            ConnectorTool {
                name: GMAIL_READ.to_string(),
                description: "Read Gmail. Give a query to list the matching messages with their \
                     ids. Give an id to read one message: its headers, its snippet and its text \
                     body."
                    .to_string(),
                parameters_schema: serde_json::json!({
                    "type": "object",
                    "properties": {
                        "query": { "type": "string", "description": "a Gmail search, for example from:alice is:unread. Leave it out to list the newest messages." },
                        "id": { "type": "string", "description": "the id of one message to read in full. It overrides the query." },
                        "max": { "type": "integer", "description": "how many messages to list, 1 to 50. The default is 10." }
                    }
                }),
                requires_permission: false,
                reaches_third_party: true,
                cost_micros: None,
            },
            ConnectorTool {
                name: GMAIL_SEND.to_string(),
                description: "Send an email from the person's Gmail account.".to_string(),
                parameters_schema: serde_json::json!({
                    "type": "object",
                    "properties": {
                        "to": { "type": "string", "description": "the recipient address." },
                        "subject": { "type": "string", "description": "the subject line." },
                        "body": { "type": "string", "description": "the plain text body." }
                    },
                    "required": ["to", "subject", "body"]
                }),
                requires_permission: true,
                reaches_third_party: true,
                cost_micros: None,
            },
            ConnectorTool {
                name: CALENDAR_LIST.to_string(),
                description: "List events on the person's primary Google Calendar in a time range."
                    .to_string(),
                parameters_schema: serde_json::json!({
                    "type": "object",
                    "properties": {
                        "time_min": { "type": "string", "description": "the start of the range, RFC3339, for example 2026-11-01T00:00:00Z." },
                        "time_max": { "type": "string", "description": "the end of the range, RFC3339." },
                        "max": { "type": "integer", "description": "how many events to list, 1 to 50. The default is 10." }
                    }
                }),
                requires_permission: false,
                reaches_third_party: true,
                cost_micros: None,
            },
            ConnectorTool {
                name: CALENDAR_CREATE_EVENT.to_string(),
                description: "Create an event on the person's primary Google Calendar.".to_string(),
                parameters_schema: serde_json::json!({
                    "type": "object",
                    "properties": {
                        "summary": { "type": "string", "description": "the event title." },
                        "start": { "type": "string", "description": "the start time, RFC3339." },
                        "end": { "type": "string", "description": "the end time, RFC3339." },
                        "attendees": {
                            "type": "array",
                            "items": { "type": "string" },
                            "description": "the email addresses to invite."
                        },
                        "description": { "type": "string", "description": "the event description." }
                    },
                    "required": ["summary", "start", "end"]
                }),
                requires_permission: true,
                reaches_third_party: true,
                cost_micros: None,
            },
            ConnectorTool {
                name: DOCS_READ.to_string(),
                description: "Read the text of a Google Doc by its document id.".to_string(),
                parameters_schema: serde_json::json!({
                    "type": "object",
                    "properties": {
                        "document_id": { "type": "string", "description": "the Google Docs document id, from the document URL." }
                    },
                    "required": ["document_id"]
                }),
                requires_permission: false,
                reaches_third_party: true,
                cost_micros: None,
            },
        ]
    }

    fn call(&self, tool: &str, args: &serde_json::Value) -> Result<String, ConnectorError> {
        match tool {
            GMAIL_READ => self.gmail_read(args),
            GMAIL_SEND => self.gmail_send(args),
            CALENDAR_LIST => self.calendar_list(args),
            CALENDAR_CREATE_EVENT => self.calendar_create_event(args),
            DOCS_READ => self.docs_read(args),
            other => Err(ConnectorError::UnknownTool(other.to_string())),
        }
    }
}

impl GoogleWorkspaceConnector {
    fn gmail_read(&self, args: &serde_json::Value) -> Result<String, ConnectorError> {
        if let Some(id) = str_arg(args, "id").filter(|id| !id.is_empty()) {
            let url = format!(
                "https://{GMAIL_HOST}/gmail/v1/users/me/messages/{}?format=full",
                encode(&id)
            );
            let body = self.request("GET", &url, None)?;
            return format_message(&body);
        }
        let max = bounded_max(args);
        let mut params = vec![("maxResults".to_string(), max.to_string())];
        if let Some(query) = str_arg(args, "query").filter(|q| !q.is_empty()) {
            params.push(("q".to_string(), query));
        }
        let url = with_query(
            &format!("https://{GMAIL_HOST}/gmail/v1/users/me/messages"),
            &params,
        );
        let body = self.request("GET", &url, None)?;
        format_message_list(&body)
    }

    fn gmail_send(&self, args: &serde_json::Value) -> Result<String, ConnectorError> {
        let to = required(args, "to")?;
        let subject = required(args, "subject")?;
        let body = required(args, "body")?;
        let raw = base64url_encode(rfc822(&to, &subject, &body).as_bytes());
        let payload = serde_json::json!({ "raw": raw });
        let url = format!("https://{GMAIL_HOST}/gmail/v1/users/me/messages/send");
        let answer = self.request("POST", &url, Some(&payload))?;
        let id = serde_json::from_str::<serde_json::Value>(&answer)
            .ok()
            .and_then(|value| {
                value
                    .get("id")
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_string)
            })
            .unwrap_or_default();
        if id.is_empty() {
            Ok(format!("Sent the message to {to}."))
        } else {
            Ok(format!(
                "Sent the message to {to}. The Gmail message id is {id}."
            ))
        }
    }

    fn calendar_list(&self, args: &serde_json::Value) -> Result<String, ConnectorError> {
        let max = bounded_max(args);
        let mut params = vec![
            ("maxResults".to_string(), max.to_string()),
            ("singleEvents".to_string(), "true".to_string()),
            ("orderBy".to_string(), "startTime".to_string()),
        ];
        if let Some(time_min) = str_arg(args, "time_min").filter(|s| !s.is_empty()) {
            params.push(("timeMin".to_string(), time_min));
        }
        if let Some(time_max) = str_arg(args, "time_max").filter(|s| !s.is_empty()) {
            params.push(("timeMax".to_string(), time_max));
        }
        let url = with_query(
            &format!("https://{GOOGLEAPIS_HOST}/calendar/v3/calendars/primary/events"),
            &params,
        );
        let body = self.request("GET", &url, None)?;
        format_events(&body)
    }

    fn calendar_create_event(&self, args: &serde_json::Value) -> Result<String, ConnectorError> {
        let summary = required(args, "summary")?;
        let start = required(args, "start")?;
        let end = required(args, "end")?;
        let mut payload = serde_json::json!({
            "summary": summary,
            "start": { "dateTime": start },
            "end": { "dateTime": end },
        });
        if let Some(description) = str_arg(args, "description").filter(|s| !s.is_empty()) {
            payload["description"] = serde_json::Value::String(description);
        }
        let attendees = attendee_list(args);
        if !attendees.is_empty() {
            payload["attendees"] = serde_json::Value::Array(
                attendees
                    .into_iter()
                    .map(|email| serde_json::json!({ "email": email }))
                    .collect(),
            );
        }
        let url = format!("https://{GOOGLEAPIS_HOST}/calendar/v3/calendars/primary/events");
        let answer = self.request("POST", &url, Some(&payload))?;
        let link = serde_json::from_str::<serde_json::Value>(&answer)
            .ok()
            .and_then(|value| {
                value
                    .get("htmlLink")
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_string)
            })
            .unwrap_or_default();
        if link.is_empty() {
            Ok(format!("Created the event \"{summary}\"."))
        } else {
            Ok(format!("Created the event \"{summary}\". It is at {link}."))
        }
    }

    fn docs_read(&self, args: &serde_json::Value) -> Result<String, ConnectorError> {
        let document_id = required(args, "document_id")?;
        let url = format!("https://{DOCS_HOST}/v1/documents/{}", encode(&document_id));
        let body = self.request("GET", &url, None)?;
        format_document(&body)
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
                "Whelk has no Google access token for this server. Connect Google Workspace on \
                 the server, in Connectors, then try again."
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
                "Could not run curl for the Google Workspace call: {e}. Install curl on the server."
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
                "The Google Workspace service could not be reached. {reason}"
            )));
        }
        let text = String::from_utf8_lossy(&output.stdout).to_string();
        let (raw_body, code) = text.rsplit_once('\n').unwrap_or(("", text.as_str()));
        let status = code.trim().parse::<u16>().unwrap_or(0);
        if !(200..300).contains(&status) {
            return Err(ConnectorError::Failed(error_sentence(
                target.host.as_str(),
                status,
                raw_body,
            )));
        }
        Ok(raw_body.to_string())
    }
}

fn error_sentence(host: &str, status: u16, body: &str) -> String {
    let detail = serde_json::from_str::<serde_json::Value>(body)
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
            "{host} refused the call with HTTP {status}: {detail}. Reconnect Google Workspace on \
             the server, in Connectors."
        );
    }
    format!("{host} answered HTTP {status}: {detail}")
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

fn attendee_list(args: &serde_json::Value) -> Vec<String> {
    match args.get("attendees") {
        Some(serde_json::Value::Array(items)) => items
            .iter()
            .filter_map(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|email| !email.is_empty())
            .map(str::to_string)
            .collect(),
        Some(serde_json::Value::String(one)) if !one.trim().is_empty() => {
            vec![one.trim().to_string()]
        }
        _ => Vec::new(),
    }
}

fn rfc822(to: &str, subject: &str, body: &str) -> String {
    format!(
        "To: {to}\r\nSubject: {subject}\r\nContent-Type: text/plain; charset=\"UTF-8\"\r\n\r\n{body}"
    )
}

fn with_query(base: &str, params: &[(String, String)]) -> String {
    if params.is_empty() {
        return base.to_string();
    }
    let query = params
        .iter()
        .map(|(key, value)| format!("{}={}", encode(key), encode(value)))
        .collect::<Vec<_>>()
        .join("&");
    format!("{base}?{query}")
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

fn base64url_encode(input: &[u8]) -> String {
    const ALPHA: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(ALPHA[(n >> 18 & 63) as usize] as char);
        out.push(ALPHA[(n >> 12 & 63) as usize] as char);
        if chunk.len() > 1 {
            out.push(ALPHA[(n >> 6 & 63) as usize] as char);
        }
        if chunk.len() > 2 {
            out.push(ALPHA[(n & 63) as usize] as char);
        }
    }
    out
}

fn base64url_decode(input: &str) -> Option<Vec<u8>> {
    let value = |c: u8| -> Option<u32> {
        match c {
            b'A'..=b'Z' => Some((c - b'A') as u32),
            b'a'..=b'z' => Some((c - b'a' + 26) as u32),
            b'0'..=b'9' => Some((c - b'0' + 52) as u32),
            b'-' | b'+' => Some(62),
            b'_' | b'/' => Some(63),
            _ => None,
        }
    };
    let cleaned: Vec<u8> = input
        .bytes()
        .filter(|b| !matches!(b, b'=' | b'\r' | b'\n' | b' '))
        .collect();
    let mut out = Vec::with_capacity(cleaned.len() / 4 * 3);
    for chunk in cleaned.chunks(4) {
        let mut acc = 0u32;
        for &c in chunk {
            acc = (acc << 6) | value(c)?;
        }
        let shift = (4 - chunk.len()) * 6;
        acc <<= shift;
        let bytes = chunk.len() - 1;
        for i in 0..bytes {
            out.push(((acc >> (16 - i * 8)) & 0xFF) as u8);
        }
    }
    Some(out)
}

fn format_message_list(body: &str) -> Result<String, ConnectorError> {
    let json = parse(body)?;
    let messages = json
        .get("messages")
        .and_then(serde_json::Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    if messages.is_empty() {
        return Ok("No messages matched.".to_string());
    }
    let mut out = String::new();
    for message in messages {
        let id = message
            .get("id")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("?");
        let thread = message
            .get("threadId")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("?");
        out.push_str(&format!("id {id}, thread {thread}\n"));
    }
    out.push_str("Give an id to gmail_read to read one message in full.");
    Ok(out)
}

fn format_message(body: &str) -> Result<String, ConnectorError> {
    let json = parse(body)?;
    let headers = json
        .get("payload")
        .and_then(|payload| payload.get("headers"))
        .and_then(serde_json::Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let header = |name: &str| -> String {
        headers
            .iter()
            .find(|entry| {
                entry
                    .get("name")
                    .and_then(serde_json::Value::as_str)
                    .map(|value| value.eq_ignore_ascii_case(name))
                    .unwrap_or(false)
            })
            .and_then(|entry| entry.get("value").and_then(serde_json::Value::as_str))
            .unwrap_or("")
            .to_string()
    };
    let mut out = String::new();
    out.push_str(&format!("From: {}\n", header("From")));
    out.push_str(&format!("To: {}\n", header("To")));
    out.push_str(&format!("Subject: {}\n", header("Subject")));
    out.push_str(&format!("Date: {}\n", header("Date")));
    if let Some(snippet) = json.get("snippet").and_then(serde_json::Value::as_str) {
        out.push_str(&format!("Snippet: {snippet}\n"));
    }
    out.push('\n');
    match json.get("payload").and_then(plain_text_body) {
        Some(text) if !text.trim().is_empty() => out.push_str(text.trim_end()),
        _ => out.push_str(
            json.get("snippet")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("The message has no text body."),
        ),
    }
    Ok(out)
}

fn plain_text_body(payload: &serde_json::Value) -> Option<String> {
    let mime = payload
        .get("mimeType")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("");
    if mime == "text/plain" {
        if let Some(data) = payload
            .get("body")
            .and_then(|body| body.get("data"))
            .and_then(serde_json::Value::as_str)
        {
            let bytes = base64url_decode(data)?;
            return Some(String::from_utf8_lossy(&bytes).to_string());
        }
    }
    if let Some(parts) = payload.get("parts").and_then(serde_json::Value::as_array) {
        for part in parts {
            if let Some(text) = plain_text_body(part) {
                return Some(text);
            }
        }
    }
    None
}

fn format_events(body: &str) -> Result<String, ConnectorError> {
    let json = parse(body)?;
    let events = json
        .get("items")
        .and_then(serde_json::Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    if events.is_empty() {
        return Ok("No events in that range.".to_string());
    }
    let mut out = String::new();
    for event in events {
        let summary = event
            .get("summary")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("(no title)");
        let start = event_time(event.get("start"));
        let end = event_time(event.get("end"));
        out.push_str(&format!("{summary}: {start} to {end}\n"));
    }
    Ok(out.trim_end().to_string())
}

fn event_time(slot: Option<&serde_json::Value>) -> String {
    slot.and_then(|value| {
        value
            .get("dateTime")
            .or_else(|| value.get("date"))
            .and_then(serde_json::Value::as_str)
    })
    .unwrap_or("unknown")
    .to_string()
}

fn format_document(body: &str) -> Result<String, ConnectorError> {
    let json = parse(body)?;
    let title = json
        .get("title")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("");
    let content = json
        .get("body")
        .and_then(|body| body.get("content"))
        .and_then(serde_json::Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let mut text = String::new();
    for element in content {
        let Some(paragraph) = element.get("paragraph") else {
            continue;
        };
        let runs = paragraph
            .get("elements")
            .and_then(serde_json::Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        for run in runs {
            if let Some(piece) = run
                .get("textRun")
                .and_then(|run| run.get("content"))
                .and_then(serde_json::Value::as_str)
            {
                text.push_str(piece);
            }
        }
    }
    if text.trim().is_empty() {
        return Ok(format!("{title} has no readable text."));
    }
    if title.is_empty() {
        Ok(text.trim_end().to_string())
    } else {
        Ok(format!("{title}\n\n{}", text.trim_end()))
    }
}

fn parse(body: &str) -> Result<serde_json::Value, ConnectorError> {
    serde_json::from_str(body)
        .map_err(|e| ConnectorError::Failed(format!("The Google answer could not be read: {e}")))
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
    fn the_three_declared_hosts_match_the_apis() {
        let policy = GoogleWorkspaceConnector::stub("curl", "t").egress();
        assert!(policy.admits(GMAIL_HOST));
        assert!(policy.admits(GOOGLEAPIS_HOST));
        assert!(policy.admits(DOCS_HOST));
        assert!(!policy.admits("googleapis.com"));
        assert!(!policy.admits("evil.example"));
    }

    #[test]
    fn the_read_tools_are_free_and_the_write_tools_park() {
        let connector = GoogleWorkspaceConnector::stub("curl", "t");
        assert!(connector.badged());
        let flag = |name: &str| {
            connector
                .tools()
                .into_iter()
                .find(|tool| tool.name == name)
                .map(|tool| tool.requires_permission)
                .unwrap()
        };
        assert!(!flag(GMAIL_READ));
        assert!(!flag(CALENDAR_LIST));
        assert!(!flag(DOCS_READ));
        assert!(flag(GMAIL_SEND));
        assert!(flag(CALENDAR_CREATE_EVENT));
        for tool in connector.tools() {
            assert!(tool.reaches_third_party, "{}", tool.name);
        }
    }

    #[test]
    fn an_unknown_tool_is_refused_by_name() {
        let err = GoogleWorkspaceConnector::stub("curl", "t")
            .call("gmail_delete", &serde_json::json!({}));
        assert!(matches!(err, Err(ConnectorError::UnknownTool(_))));
    }

    #[test]
    fn base64url_round_trips_and_matches_the_url_alphabet() {
        assert_eq!(base64url_encode(b"hi"), "aGk");
        assert_eq!(base64url_encode(&[0xfb, 0xff]), "-_8");
        for sample in [
            "".as_bytes(),
            b"f",
            b"fo",
            b"foo",
            b"foob",
            b"Hello, Whelk!\r\n",
        ] {
            let encoded = base64url_encode(sample);
            assert!(!encoded.contains('='), "{encoded}");
            assert!(!encoded.contains('+'), "{encoded}");
            assert!(!encoded.contains('/'), "{encoded}");
            assert_eq!(base64url_decode(&encoded).unwrap(), sample, "{encoded}");
        }
    }

    #[test]
    fn a_send_builds_an_rfc822_message_with_the_headers_and_body() {
        let message = rfc822("a@b.com", "Hi there", "The body line.");
        assert!(message.contains("To: a@b.com\r\n"), "{message}");
        assert!(message.contains("Subject: Hi there\r\n"), "{message}");
        assert!(message.ends_with("\r\n\r\nThe body line."), "{message}");
    }

    #[test]
    fn a_missing_send_field_names_the_argument() {
        let err = GoogleWorkspaceConnector::stub("curl", "t")
            .call(
                "gmail_send",
                &serde_json::json!({"to": "a@b.com", "subject": "x"}),
            )
            .unwrap_err();
        assert!(err.to_string().contains("`body` is required"), "{err}");
    }

    #[test]
    fn a_message_list_names_the_ids_and_an_empty_list_says_so() {
        let body = serde_json::json!({
            "messages": [
                {"id": "a1", "threadId": "t1"},
                {"id": "a2", "threadId": "t2"}
            ]
        })
        .to_string();
        let out = format_message_list(&body).unwrap();
        assert!(out.contains("id a1, thread t1"), "{out}");
        assert!(out.contains("id a2, thread t2"), "{out}");
        let empty = format_message_list(&serde_json::json!({}).to_string()).unwrap();
        assert!(empty.contains("No messages matched"), "{empty}");
    }

    #[test]
    fn one_message_reads_its_headers_snippet_and_plain_text_body() {
        let body = serde_json::json!({
            "snippet": "a short preview",
            "payload": {
                "headers": [
                    {"name": "From", "value": "alice@example.com"},
                    {"name": "Subject", "value": "Lunch"},
                    {"name": "Date", "value": "Mon, 1 Jun 2026 10:00:00 +0000"}
                ],
                "mimeType": "multipart/alternative",
                "parts": [
                    {"mimeType": "text/plain", "body": {"data": base64url_encode(b"Hello from the body.")}}
                ]
            }
        })
        .to_string();
        let out = format_message(&body).unwrap();
        assert!(out.contains("From: alice@example.com"), "{out}");
        assert!(out.contains("Subject: Lunch"), "{out}");
        assert!(out.contains("Hello from the body."), "{out}");
    }

    #[test]
    fn events_read_as_lines_and_an_empty_range_says_so() {
        let body = serde_json::json!({
            "items": [
                {"summary": "Standup", "start": {"dateTime": "2026-11-01T09:00:00Z"},
                 "end": {"dateTime": "2026-11-01T09:15:00Z"}}
            ]
        })
        .to_string();
        let out = format_events(&body).unwrap();
        assert!(
            out.contains("Standup: 2026-11-01T09:00:00Z to 2026-11-01T09:15:00Z"),
            "{out}"
        );
        let empty = format_events(&serde_json::json!({"items": []}).to_string()).unwrap();
        assert!(empty.contains("No events"), "{empty}");
    }

    #[test]
    fn a_document_reads_its_title_and_paragraph_text() {
        let body = serde_json::json!({
            "title": "Plan",
            "body": { "content": [
                { "paragraph": { "elements": [
                    { "textRun": { "content": "First line.\n" } },
                    { "textRun": { "content": "Second line.\n" } }
                ] } }
            ] }
        })
        .to_string();
        let out = format_document(&body).unwrap();
        assert!(out.starts_with("Plan"), "{out}");
        assert!(out.contains("First line."), "{out}");
        assert!(out.contains("Second line."), "{out}");
    }

    #[test]
    fn an_http_401_tells_the_person_to_reconnect() {
        let sentence = error_sentence(
            GMAIL_HOST,
            401,
            &serde_json::json!({"error": {"message": "Invalid Credentials"}}).to_string(),
        );
        assert!(sentence.contains("Invalid Credentials"), "{sentence}");
        assert!(
            sentence.contains("Reconnect Google Workspace"),
            "{sentence}"
        );
    }
}

#[cfg(all(test, unix))]
mod subprocess_tests {
    use super::*;

    const ECHO_ARGV: &str = "for a in \"$@\"; do printf '%s\\n' \"$a\"; done\n";

    fn sink_path(tag: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!(
            "whelk-gw-{tag}-{}-{:?}.txt",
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
            GoogleWorkspaceConnector::stub(stub.to_string_lossy().to_string(), "test-token")
                .call("docs_read", &serde_json::json!({"document_id": "DOC1"}))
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
    fn a_send_posts_to_the_gmail_endpoint_with_the_bearer_on_stdin_and_a_base64url_raw() {
        let sink = sink_path("send");
        let script = format!(
            "cat > '{}'; printf '%s' '{{\"id\":\"sent-1\"}}'; printf '\\n200'\n",
            sink.display()
        );
        let out = crate::stub_process::with_stub("curl-sink", &script, |stub| {
            GoogleWorkspaceConnector::stub(stub.to_string_lossy().to_string(), "test-token").call(
                "gmail_send",
                &serde_json::json!({
                    "to": "bob@example.com",
                    "subject": "Hi",
                    "body": "Hello Bob."
                }),
            )
        })
        .unwrap();
        assert!(out.contains("sent-1"), "{out}");
        let config = std::fs::read_to_string(&sink).unwrap();
        let _ = std::fs::remove_file(&sink);
        assert!(
            config.contains("https://gmail.googleapis.com/gmail/v1/users/me/messages/send"),
            "{config}"
        );
        assert!(config.contains("request = \"POST\""), "{config}");
        assert!(
            config.contains("header = \"Authorization: Bearer test-token\""),
            "{config}"
        );
        let expected_raw =
            base64url_encode(rfc822("bob@example.com", "Hi", "Hello Bob.").as_bytes());
        assert!(config.contains(&expected_raw), "{config}");
    }

    #[test]
    fn creating_an_event_posts_the_body_fields_to_the_calendar_endpoint() {
        let sink = sink_path("event");
        let script = format!(
            "cat > '{}'; printf '%s' '{{\"htmlLink\":\"https://cal/x\"}}'; printf '\\n200'\n",
            sink.display()
        );
        let out = crate::stub_process::with_stub("curl-sink", &script, |stub| {
            GoogleWorkspaceConnector::stub(stub.to_string_lossy().to_string(), "test-token").call(
                "calendar_create_event",
                &serde_json::json!({
                    "summary": "Sync",
                    "start": "2026-11-02T10:00:00Z",
                    "end": "2026-11-02T10:30:00Z",
                    "attendees": ["carol@example.com"],
                    "description": "weekly"
                }),
            )
        })
        .unwrap();
        assert!(out.contains("https://cal/x"), "{out}");
        let config = std::fs::read_to_string(&sink).unwrap();
        let _ = std::fs::remove_file(&sink);
        assert!(
            config.contains("https://www.googleapis.com/calendar/v3/calendars/primary/events"),
            "{config}"
        );
        assert!(config.contains("request = \"POST\""), "{config}");
        assert!(config.contains("carol@example.com"), "{config}");
        assert!(config.contains("\\\"summary\\\":\\\"Sync\\\""), "{config}");
    }

    #[test]
    fn a_list_hits_the_calendar_events_url() {
        let sink = sink_path("list");
        let script = format!(
            "cat > '{}'; printf '%s' '{{\"items\":[]}}'; printf '\\n200'\n",
            sink.display()
        );
        let out = crate::stub_process::with_stub("curl-sink", &script, |stub| {
            GoogleWorkspaceConnector::stub(stub.to_string_lossy().to_string(), "test-token").call(
                "calendar_list",
                &serde_json::json!({"time_min": "2026-11-01T00:00:00Z"}),
            )
        })
        .unwrap();
        assert!(out.contains("No events"), "{out}");
        let config = std::fs::read_to_string(&sink).unwrap();
        let _ = std::fs::remove_file(&sink);
        assert!(
            config.contains("https://www.googleapis.com/calendar/v3/calendars/primary/events?"),
            "{config}"
        );
        assert!(
            config.contains("timeMin=2026-11-01T00%3A00%3A00Z"),
            "{config}"
        );
        assert!(config.contains("orderBy=startTime"), "{config}");
    }

    #[test]
    fn a_missing_token_is_an_actionable_error_and_runs_no_curl() {
        let connector = GoogleWorkspaceConnector {
            credential: std::sync::Arc::new(|| None),
            curl: "/bin/false".to_string(),
            check_egress: false,
        };
        let err = connector
            .call("docs_read", &serde_json::json!({"document_id": "DOC1"}))
            .unwrap_err();
        assert!(
            err.to_string().contains("Connect Google Workspace"),
            "{err}"
        );
    }
}
