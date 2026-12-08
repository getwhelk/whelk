use serde::{Deserialize, Serialize};

pub const SESSION_ARCHIVE_VERSION: u32 = 1;

pub const REDACTED: &str = "[redacted]";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArchivedSession {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_by: Option<String>,
    pub workspace: String,
    pub model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub system_prompt: Option<String>,
    pub policy: String,
    pub created_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArchivedSessionEvent {
    pub seq: i64,
    pub at: i64,
    pub event: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArchivedSeal {
    pub seq: i64,
    pub chain: String,
    pub device: String,
    pub signature: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionArchive {
    pub version: u32,
    pub exported_at_ms: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exported_from: Option<String>,
    pub session: ArchivedSession,
    #[serde(default)]
    pub prompts: Vec<String>,
    pub events: Vec<ArchivedSessionEvent>,
    #[serde(default)]
    pub seals: Vec<ArchivedSeal>,
    #[serde(default)]
    pub redacted_fields: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionArchiveProblem {
    Malformed,
    UnsupportedVersion { version: u32 },
}

impl std::fmt::Display for SessionArchiveProblem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Malformed => f.write_str("that is not a session archive"),
            Self::UnsupportedVersion { version } => write!(
                f,
                "this archive is version {version}, which this build does not read; update it"
            ),
        }
    }
}

pub fn encode_session_archive(archive: &SessionArchive) -> String {
    serde_json::to_string_pretty(archive).unwrap_or_else(|_| String::from("{}"))
}

pub fn decode_session_archive(text: &str) -> Result<SessionArchive, SessionArchiveProblem> {
    #[derive(Deserialize)]
    struct VersionPeek {
        version: u32,
    }
    if let Ok(peek) = serde_json::from_str::<VersionPeek>(text) {
        if peek.version > SESSION_ARCHIVE_VERSION {
            return Err(SessionArchiveProblem::UnsupportedVersion {
                version: peek.version,
            });
        }
    }
    serde_json::from_str::<SessionArchive>(text).map_err(|_| SessionArchiveProblem::Malformed)
}

pub fn redact(mut archive: SessionArchive, fields: &[String]) -> SessionArchive {
    let fields: Vec<String> = fields
        .iter()
        .map(|f| f.trim().to_string())
        .filter(|f| !f.is_empty())
        .collect();
    for event in &mut archive.events {
        redact_value(&mut event.event, &fields);
    }
    for prompt in &mut archive.prompts {
        *prompt = scrub_secrets(prompt);
    }
    if let Some(prompt) = archive.session.system_prompt.as_mut() {
        *prompt = scrub_secrets(prompt);
    }
    archive.redacted_fields = fields;
    archive
}

fn redact_value(value: &mut serde_json::Value, fields: &[String]) {
    match value {
        serde_json::Value::Object(map) => {
            for (key, inner) in map.iter_mut() {
                if key != "type" && fields.iter().any(|f| f == key) {
                    *inner = serde_json::Value::String(REDACTED.to_string());
                } else {
                    redact_value(inner, fields);
                }
            }
        }
        serde_json::Value::Array(items) => {
            for item in items {
                redact_value(item, fields);
            }
        }
        serde_json::Value::String(text) => {
            let scrubbed = scrub_secrets(text);
            if scrubbed != *text {
                *text = scrubbed;
            }
        }
        _ => {}
    }
}

pub fn scrub_secrets(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix("Bearer ") {
            out.push_str("Bearer ");
            let (value, tail) = split_value(after);
            out.push_str(if value.is_empty() { "" } else { REDACTED });
            rest = tail;
            continue;
        }
        if rest.starts_with("sk-") && at_word_start(text, text.len() - rest.len()) {
            let (value, tail) = split_value(rest);
            out.push_str(if value.len() > 8 { REDACTED } else { value });
            rest = tail;
            continue;
        }
        if rest.starts_with("WHELK_") {
            let (name, tail) = split_name(rest);
            if (name.ends_with("_TOKEN") || name.ends_with("_KEY"))
                && tail.starts_with('=')
                && at_word_start(text, text.len() - rest.len())
            {
                out.push_str(name);
                out.push('=');
                let (value, tail) = split_value(&tail[1..]);
                out.push_str(if value.is_empty() { "" } else { REDACTED });
                rest = tail;
                continue;
            }
        }
        let mut chars = rest.chars();
        if let Some(c) = chars.next() {
            out.push(c);
            rest = chars.as_str();
        }
    }
    out
}

fn at_word_start(text: &str, at: usize) -> bool {
    at == 0
        || text[..at]
            .chars()
            .next_back()
            .is_none_or(|c| !(c.is_alphanumeric() || c == '_' || c == '-'))
}

fn split_value(text: &str) -> (&str, &str) {
    let end = text
        .find(|c: char| c.is_whitespace() || c == '"' || c == '\'' || c == ',' || c == ';')
        .unwrap_or(text.len());
    text.split_at(end)
}

fn split_name(text: &str) -> (&str, &str) {
    let end = text
        .find(|c: char| !(c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_'))
        .unwrap_or(text.len());
    text.split_at(end)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> SessionArchive {
        SessionArchive {
            version: SESSION_ARCHIVE_VERSION,
            exported_at_ms: 1_700_000_000_000,
            exported_from: Some("hub.local".into()),
            session: ArchivedSession {
                id: "ses_3".into(),
                created_by: None,
                workspace: "/srv/work".into(),
                model: "whelk/code".into(),
                system_prompt: Some("Be terse. WHELK_SERVER_TOKEN=abc123".into()),
                policy: "writes".into(),
                created_at_ms: 1_699_999_000_000,
            },
            prompts: vec!["curl it".into()],
            events: vec![
                ArchivedSessionEvent {
                    seq: 0,
                    at: 1,
                    event: serde_json::json!({"type":"message_start","message_id":"m1","role":"user"}),
                },
                ArchivedSessionEvent {
                    seq: 1,
                    at: 2,
                    event: serde_json::json!({
                        "type":"tool_call_end","tool_call_id":"t1","status":"completed",
                        "result":"curl -H 'Authorization: Bearer whk_secret_token_9' https://x, key sk-abcdefghijklmnop"
                    }),
                },
            ],
            seals: Vec::new(),
            redacted_fields: Vec::new(),
        }
    }

    #[test]
    fn an_archive_round_trips_and_a_newer_version_is_refused() {
        let text = encode_session_archive(&sample());
        let back = decode_session_archive(&text).expect("decodes");
        assert_eq!(back, sample());
        assert_eq!(
            decode_session_archive(&text.replacen("\"version\": 1", "\"version\": 9", 1)),
            Err(SessionArchiveProblem::UnsupportedVersion { version: 9 })
        );
        assert_eq!(
            decode_session_archive("{not json"),
            Err(SessionArchiveProblem::Malformed)
        );
    }

    #[test]
    fn secrets_are_scrubbed_on_every_export_and_named_fields_on_request() {
        let plain = redact(sample(), &[]);
        let result = plain.events[1].event["result"].as_str().unwrap();
        assert!(
            !result.contains("whk_secret_token_9") && !result.contains("sk-abcdefghijklmnop"),
            "{result}"
        );
        assert!(
            result.contains("Bearer [redacted]") && result.contains("key [redacted]"),
            "{result}"
        );
        assert_eq!(
            plain.session.system_prompt.as_deref(),
            Some("Be terse. WHELK_SERVER_TOKEN=[redacted]")
        );

        let narrowed = redact(sample(), &["result".to_string()]);
        assert_eq!(narrowed.events[1].event["result"], REDACTED);
        assert_eq!(
            narrowed.events[1].event["type"], "tool_call_end",
            "the type is never blanked"
        );
        assert_eq!(narrowed.redacted_fields, vec!["result".to_string()]);
    }

    #[test]
    fn a_word_that_merely_contains_a_key_shape_is_left_alone() {
        assert_eq!(
            scrub_secrets("task-1 asks for sk-1"),
            "task-1 asks for sk-1"
        );
        assert_eq!(
            scrub_secrets("desk-abcdefghijklmnop"),
            "desk-abcdefghijklmnop"
        );
        assert_eq!(scrub_secrets("MYWHELK_HUB_TOKEN=x"), "MYWHELK_HUB_TOKEN=x");
        assert_eq!(scrub_secrets("Bearer "), "Bearer ");
        assert_eq!(
            scrub_secrets("Bearer whk_first_token_value then sk-abcdefghijklmnop after"),
            "Bearer [redacted] then [redacted] after",
            "a second secret after a first replacement is still found at a word start"
        );
    }
}
