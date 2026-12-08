use crate::chat_resume::{valid_turn_id, TURN_HEADER};
use crate::event::{sentence_for, sentence_with_args, ErrorCode, ErrorReason, SessionError};
use crate::reasoning::{reasoning_effort_openai, ReasoningEffort};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;

const SERVER_SAID_LIMIT: usize = 200;

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct ChatWireMessage {
    pub role: String,
    pub content: String,
    pub image_urls: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct ChatWireTurn {
    pub base_url: String,
    pub api_key: Option<String>,
    pub dialect: String,
    pub conversation_id: Option<String>,
    pub assistant_message_id: String,
    pub model: String,
    pub system_prompt: Option<String>,
    pub messages: Vec<ChatWireMessage>,
    pub temperature: Option<f64>,
    pub max_tokens: Option<i64>,
    pub reasoning_effort: Option<ReasoningEffort>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct WireHeader {
    pub name: String,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct WireRequest {
    pub url: String,
    pub method: String,
    pub headers: Vec<WireHeader>,
    pub body: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ListedModel {
    pub id: String,
    pub owned_by: Option<String>,
    pub exposure: Option<String>,
    pub reasoning: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum TransportFailure {
    TimedOut,
    ConnectionLost,
    CannotConnect,
    UnknownHost,
    Offline,
    TransportSecurity,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum ChatFailure {
    InvalidBaseUrl {
        raw: String,
    },
    Http {
        status: u16,
        body: Vec<u8>,
        retry_after: Option<String>,
        now_seconds: i64,
    },
    Transport {
        kind: TransportFailure,
        detail: String,
    },
    ConnectivityTimeout {
        seconds: u32,
    },
    Unclassified {
        detail: String,
    },
}

pub fn api_prefix(dialect: &str) -> &'static str {
    if dialect == "open_webui" {
        "api"
    } else {
        "v1"
    }
}

pub fn endpoint_url(base_url: &str, path: &str, prefix: &str) -> Option<String> {
    let trimmed = base_url.trim().trim_end_matches('/');
    let (scheme, rest) = trimmed.split_once("://")?;
    let authority = rest.split('/').next().unwrap_or_default();
    let valid_scheme = !scheme.is_empty() && scheme.chars().all(|c| c.is_ascii_alphanumeric());
    if !valid_scheme || authority.is_empty() || trimmed.contains(char::is_whitespace) {
        return None;
    }
    if rest.contains('/') {
        Some(format!("{trimmed}/{path}"))
    } else {
        Some(format!("{trimmed}/{prefix}/{path}"))
    }
}

pub fn wire_message(message: &ChatWireMessage) -> Value {
    if message.image_urls.is_empty() {
        return json!({ "role": message.role, "content": message.content });
    }
    let text = (!message.content.trim().is_empty())
        .then(|| json!({ "type": "text", "text": message.content }));
    let parts: Vec<Value> = text
        .into_iter()
        .chain(
            message
                .image_urls
                .iter()
                .map(|url| json!({ "type": "image_url", "image_url": { "url": url } })),
        )
        .collect();
    json!({ "role": message.role, "content": parts })
}

pub fn chat_body(turn: &ChatWireTurn) -> Value {
    body(
        &turn.model,
        turn.system_prompt.as_deref(),
        &turn.messages,
        (turn.temperature, turn.max_tokens),
        turn.reasoning_effort,
        &turn.dialect,
    )
}

pub fn history_body(
    model: &str,
    system_prompt: Option<&str>,
    history: &[(String, String)],
    images: &[String],
    reasoning_effort: Option<ReasoningEffort>,
    dialect: &str,
) -> Value {
    let last_user = history.iter().rposition(|(role, _)| role == "user");
    let messages: Vec<ChatWireMessage> = history
        .iter()
        .enumerate()
        .map(|(index, (role, content))| ChatWireMessage {
            role: role.clone(),
            content: content.clone(),
            image_urls: if Some(index) == last_user {
                images.to_vec()
            } else {
                Vec::new()
            },
        })
        .collect();
    body(
        model,
        system_prompt,
        &messages,
        (None, None),
        reasoning_effort,
        dialect,
    )
}

fn body(
    model: &str,
    system_prompt: Option<&str>,
    messages: &[ChatWireMessage],
    (temperature, max_tokens): (Option<f64>, Option<i64>),
    reasoning_effort: Option<ReasoningEffort>,
    dialect: &str,
) -> Value {
    let system = system_prompt
        .filter(|prompt| !prompt.trim().is_empty())
        .map(|prompt| json!({ "role": "system", "content": prompt }));
    let messages: Vec<Value> = system
        .into_iter()
        .chain(messages.iter().map(wire_message))
        .collect();
    let mut body = Map::new();
    body.insert("model".into(), json!(model));
    body.insert("messages".into(), Value::Array(messages));
    body.insert("stream".into(), Value::Bool(true));
    if let Some(temperature) = temperature {
        body.insert("temperature".into(), json!(temperature));
    }
    if let Some(max_tokens) = max_tokens {
        body.insert("max_tokens".into(), json!(max_tokens));
    }
    if let Some(effort) = reasoning_effort {
        body.insert(
            "reasoning_effort".into(),
            json!(reasoning_effort_openai(effort)),
        );
    }
    if crate::engine_hints::sends_stream_options(dialect) {
        body.insert("stream_options".into(), json!({ "include_usage": true }));
    }
    let mut body = Value::Object(body);
    crate::engine_hints::apply_request_extras(dialect, &mut body);
    body
}

pub fn header(name: &str, value: &str) -> WireHeader {
    WireHeader {
        name: name.to_string(),
        value: value.to_string(),
    }
}

fn auth(api_key: Option<&str>) -> Option<WireHeader> {
    api_key
        .map(str::trim)
        .filter(|key| !key.is_empty())
        .map(|key| header("Authorization", &format!("Bearer {key}")))
}

#[uniffi::export]
pub fn openai_chat_request(turn: ChatWireTurn) -> Option<WireRequest> {
    let url = endpoint_url(
        &turn.base_url,
        "chat/completions",
        api_prefix(&turn.dialect),
    )?;
    let mut headers = vec![
        header("Content-Type", "application/json"),
        header("Accept", "text/event-stream"),
    ];
    headers.extend(auth(turn.api_key.as_deref()));
    if let Some(conversation) = turn.conversation_id.as_deref().filter(|it| !it.is_empty()) {
        headers.push(header("X-Whelk-Conversation", conversation));
    }
    if valid_turn_id(&turn.assistant_message_id) {
        headers.push(header(TURN_HEADER, &turn.assistant_message_id));
    }
    Some(WireRequest {
        url,
        method: "POST".into(),
        headers,
        body: Some(chat_body(&turn).to_string()),
    })
}

fn get(url: String, accept: &str, api_key: Option<&str>) -> WireRequest {
    let mut headers = vec![header("Accept", accept)];
    headers.extend(auth(api_key));
    WireRequest {
        url,
        method: "GET".into(),
        headers,
        body: None,
    }
}

#[uniffi::export]
pub fn openai_models_request(
    base_url: String,
    api_key: Option<String>,
    dialect: String,
) -> Option<WireRequest> {
    let url = endpoint_url(&base_url, "models", api_prefix(&dialect))?;
    Some(get(url, "application/json", api_key.as_deref()))
}

#[uniffi::export]
pub fn openai_resume_request(
    base_url: String,
    api_key: Option<String>,
    dialect: String,
    path: String,
) -> Option<WireRequest> {
    let url = endpoint_url(&base_url, &path, api_prefix(&dialect))?;
    Some(get(url, "text/event-stream", api_key.as_deref()))
}

#[uniffi::export]
pub fn openai_models_from_body(body: Vec<u8>) -> Option<Vec<ListedModel>> {
    let value: Value = serde_json::from_slice(&body).ok()?;
    let listed = value
        .get("data")
        .and_then(Value::as_array)
        .map(|data| data.iter().filter_map(listed_model).collect())
        .unwrap_or_default();
    Some(listed)
}

fn listed_model(entry: &Value) -> Option<ListedModel> {
    let text = |key: &str| entry.get(key).and_then(Value::as_str).map(str::to_string);
    let id = text("id")?;
    let reasoning = crate::reasoning::is_reasoning_model(id.clone());
    Some(ListedModel {
        id,
        owned_by: text("owned_by"),
        exposure: text("whelk_exposure").filter(|it| matches!(it.as_str(), "local" | "cloud")),
        reasoning,
    })
}

#[uniffi::export]
pub fn transport_failure_is_transient(kind: TransportFailure) -> bool {
    matches!(
        kind,
        TransportFailure::CannotConnect
            | TransportFailure::UnknownHost
            | TransportFailure::ConnectionLost
            | TransportFailure::Offline
    )
}

pub fn server_sentence(body: &str) -> Option<String> {
    let trimmed = body.trim();
    if trimmed.is_empty() || trimmed.starts_with('<') {
        return None;
    }
    let said = match serde_json::from_str::<Value>(trimmed) {
        Ok(Value::Object(object)) => said_in(&object)?,
        Ok(_) => return None,
        Err(_) if trimmed.starts_with('{') || trimmed.starts_with('[') => return None,
        Err(_) => trimmed.to_string(),
    };
    let said = said.trim();
    if said.is_empty() {
        return None;
    }
    Some(if said.chars().count() > SERVER_SAID_LIMIT {
        format!(
            "{}…",
            said.chars().take(SERVER_SAID_LIMIT).collect::<String>()
        )
    } else {
        said.to_string()
    })
}

fn said_in(object: &Map<String, Value>) -> Option<String> {
    match object.get("error") {
        Some(Value::String(said)) => Some(said.clone()),
        Some(Value::Object(nested)) => nested
            .get("message")
            .and_then(Value::as_str)
            .map(str::to_string),
        _ => object
            .get("message")
            .and_then(Value::as_str)
            .map(str::to_string),
    }
}

pub fn retry_after_seconds(raw: Option<&str>, now_seconds: i64) -> Option<i64> {
    let value = raw?.trim();
    if value.is_empty() {
        return None;
    }
    if let Ok(delta) = value.parse::<i64>() {
        return Some(now_seconds + delta.max(0));
    }
    http_date_seconds(value)
}

fn http_date_seconds(value: &str) -> Option<i64> {
    let parts: Vec<&str> = value.split_whitespace().collect();
    let [_, day, month, year, time, "GMT"] = parts.as_slice() else {
        return None;
    };
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let month = MONTHS.iter().position(|name| name == month)? as i64 + 1;
    let (day, year): (i64, i64) = (day.parse().ok()?, year.parse().ok()?);
    let clock: Vec<i64> = time
        .split(':')
        .map(|part| part.parse().ok())
        .collect::<Option<_>>()?;
    let [hour, minute, second] = clock.as_slice() else {
        return None;
    };
    let shifted = if month <= 2 { year - 1 } else { year };
    let era = shifted.div_euclid(400);
    let year_of_era = shifted - era * 400;
    let day_of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    let days = era * 146_097 + day_of_era - 719_468;
    Some(days * 86_400 + hour * 3_600 + minute * 60 + second)
}

pub(crate) fn failure_session_error(
    reason: ErrorReason,
    code: ErrorCode,
    underlying: String,
    args: &[(&str, String)],
) -> SessionError {
    let args: BTreeMap<String, String> = args
        .iter()
        .map(|(key, value)| (key.to_string(), value.clone()))
        .collect();
    SessionError {
        code,
        message: sentence_with_args(reason, &args)
            .or_else(|| sentence_for(reason).map(str::to_string))
            .or_else(|| args.get("said").cloned())
            .unwrap_or_else(|| "The server failed. Check the server's logs.".to_string()),
        underlying: Some(underlying),
        message_id: None,
        retry_after: None,
        message_key: Some(reason),
        message_args: (!args.is_empty()).then_some(args),
    }
}

fn classify(failure: &ChatFailure, unclassified: ErrorReason) -> SessionError {
    match failure {
        ChatFailure::InvalidBaseUrl { raw } => failure_session_error(
            ErrorReason::InvalidBaseUrl,
            ErrorCode::Unknown,
            format!("invalid base URL: {raw}"),
            &[],
        ),
        ChatFailure::Http {
            status: 429,
            retry_after,
            now_seconds,
            ..
        } => match retry_after_seconds(retry_after.as_deref(), *now_seconds) {
            Some(at) => SessionError {
                retry_after: Some(at),
                ..failure_session_error(
                    ErrorReason::RateLimitedUntil,
                    ErrorCode::RateLimited,
                    format!("HTTP 429, resets {at}"),
                    &[("resets_at", at.to_string())],
                )
            },
            None => failure_session_error(
                ErrorReason::RateLimited,
                ErrorCode::RateLimited,
                "HTTP 429, resets unstated".to_string(),
                &[],
            ),
        },
        ChatFailure::Http { status, body, .. } => classify_status(*status, body),
        ChatFailure::Transport { kind, detail } => {
            let reason = match kind {
                TransportFailure::TimedOut => ErrorReason::ModelSlowToRespond,
                TransportFailure::ConnectionLost => ErrorReason::ConnectionDropped,
                TransportFailure::TransportSecurity => ErrorReason::TransportSecurityBlocked,
                _ => ErrorReason::ServerUnreachable,
            };
            failure_session_error(reason, ErrorCode::Network, detail.clone(), &[])
        }
        ChatFailure::ConnectivityTimeout { seconds } => failure_session_error(
            ErrorReason::NoNetworkPath,
            ErrorCode::Network,
            format!("gave up waiting for connectivity after {seconds}s"),
            &[],
        ),
        ChatFailure::Unclassified { detail } => {
            failure_session_error(unclassified, ErrorCode::Unknown, detail.clone(), &[])
        }
    }
}

fn classify_status(status: u16, body: &[u8]) -> SessionError {
    let text = String::from_utf8_lossy(body);
    let trimmed = text.trim();
    let underlying = format!(
        "HTTP {status}: {}",
        if trimmed.is_empty() {
            "no body"
        } else {
            trimmed
        }
    );
    let code = if matches!(status, 401 | 403) {
        ErrorCode::Auth
    } else {
        ErrorCode::Server
    };
    let generic = matches!(status, 401 | 403 | 404);
    match server_sentence(trimmed).filter(|said| !generic || said.contains(' ')) {
        Some(said) => {
            failure_session_error(ErrorReason::ServerSaid, code, underlying, &[("said", said)])
        }
        None => match status {
            401 | 403 => failure_session_error(ErrorReason::ApiKeyRejected, code, underlying, &[]),
            404 => failure_session_error(ErrorReason::NoChatEndpoint, code, underlying, &[]),
            _ => failure_session_error(
                ErrorReason::ServerErrorStatus,
                code,
                underlying,
                &[("status", status.to_string())],
            ),
        },
    }
}

pub fn chat_failure_error(
    failure: &ChatFailure,
    message_id: Option<String>,
    attempts: u32,
) -> SessionError {
    failure_error(
        failure,
        message_id,
        attempts,
        ErrorReason::ServerFailedUnclassified,
    )
}

pub fn failure_error(
    failure: &ChatFailure,
    message_id: Option<String>,
    attempts: u32,
    unclassified: ErrorReason,
) -> SessionError {
    let mut error = classify(failure, unclassified);
    error.message_id = message_id.map(Into::into);
    if attempts > 1 {
        error.underlying = error
            .underlying
            .map(|it| format!("{it} (after {attempts} attempts)"));
    }
    error
}

#[uniffi::export]
pub fn chat_failure_error_json(
    failure: ChatFailure,
    message_id: Option<String>,
    attempts: u32,
) -> String {
    serde_json::to_string(&chat_failure_error(&failure, message_id, attempts)).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn turn(reasoning_effort: Option<ReasoningEffort>) -> ChatWireTurn {
        ChatWireTurn {
            base_url: "http://localhost:1234".into(),
            api_key: None,
            dialect: "openai".into(),
            conversation_id: None,
            assistant_message_id: "m1".into(),
            model: "gpt-oss".into(),
            system_prompt: None,
            messages: vec![ChatWireMessage {
                role: "user".into(),
                content: "hello".into(),
                image_urls: Vec::new(),
            }],
            temperature: None,
            max_tokens: None,
            reasoning_effort,
        }
    }

    #[test]
    fn a_reasoning_effort_reaches_the_openai_body() {
        let body = chat_body(&turn(Some(ReasoningEffort::Medium)));
        assert_eq!(body["reasoning_effort"], json!("medium"));
    }

    #[test]
    fn no_effort_leaves_the_field_out_of_the_openai_body() {
        let body = chat_body(&turn(None));
        assert!(body.get("reasoning_effort").is_none());
    }
}
