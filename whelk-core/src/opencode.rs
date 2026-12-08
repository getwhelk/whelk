use std::collections::{BTreeMap, HashSet};
use std::sync::Mutex;

use serde::Deserialize;
use serde_json::Value;

use crate::chat_mapper::Outcome;
use crate::event::*;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, Deserialize, uniffi::Record)]
pub struct FileDiff {
    pub file: String,
    pub patch: String,
    pub additions: i64,
    pub deletions: i64,
    pub status: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PermissionLabels {
    pub title_template: String,
    pub allow_once: String,
    pub allow_always: String,
    pub deny: String,
}

#[derive(Deserialize)]
struct Envelope {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    properties: Value,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct MessageInfo {
    id: String,
    role: String,
    model: Option<ModelRef>,
    #[serde(rename = "modelID")]
    model_id: Option<String>,
    agent: Option<String>,
}

#[derive(Deserialize)]
struct ModelRef {
    #[serde(rename = "modelID")]
    model_id: Option<String>,
}

#[derive(Deserialize)]
struct PartDelta {
    #[serde(rename = "messageID")]
    message_id: String,
    field: String,
    delta: String,
}

#[derive(Deserialize)]
struct Part {
    id: String,
    #[serde(rename = "messageID")]
    message_id: String,
    #[serde(rename = "type")]
    kind: String,
    tool: Option<String>,
    #[serde(rename = "callID")]
    call_id: Option<String>,
    state: Option<ToolState>,
    tokens: Option<StepTokens>,
}

#[derive(Deserialize)]
struct ToolState {
    status: Option<String>,
    input: Option<Value>,
    output: Option<String>,
}

#[derive(Deserialize)]
struct StepTokens {
    input: Option<i64>,
    output: Option<i64>,
    reasoning: Option<i64>,
}

#[derive(Deserialize)]
struct ErrorBody {
    name: Option<String>,
    data: Option<ErrorData>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ErrorData {
    message: Option<String>,
    status_code: Option<i64>,
}

#[derive(Deserialize)]
struct PermissionAsked {
    id: String,
    permission: String,
    patterns: Option<Vec<String>>,
    always: Option<Vec<String>>,
    tool: Option<ToolRef>,
}

#[derive(Deserialize)]
struct ToolRef {
    #[serde(rename = "callID")]
    call_id: Option<String>,
}

pub struct OpenCodeMapper {
    session_id: String,
    labels: PermissionLabels,
    saw_idle: bool,
    saw_error: bool,
    mapped_events: u32,
    started_messages: HashSet<String>,
    open_message_id: Option<String>,
    announced_tools: Vec<String>,
    input_sent: HashSet<String>,
    ended_tools: HashSet<String>,
    counted_steps: HashSet<String>,
    prompt_tokens: i64,
    completion_tokens: i64,
    session_directory: Option<String>,
    agent_name: Option<String>,
    session_diff: Option<Vec<FileDiff>>,
}

fn field<T: for<'de> Deserialize<'de>>(properties: &Value, key: &str) -> Option<T> {
    serde_json::from_value(properties.get(key)?.clone()).ok()
}

fn session_of(properties: &Value) -> Option<&str> {
    properties.get("sessionID").and_then(Value::as_str)
}

pub fn compact_json(value: &Value) -> String {
    serde_json::to_string(value).unwrap_or_default()
}

impl OpenCodeMapper {
    pub fn new(session_id: impl Into<String>, labels: PermissionLabels) -> Self {
        Self {
            session_id: session_id.into(),
            labels,
            saw_idle: false,
            saw_error: false,
            mapped_events: 0,
            started_messages: HashSet::new(),
            open_message_id: None,
            announced_tools: Vec::new(),
            input_sent: HashSet::new(),
            ended_tools: HashSet::new(),
            counted_steps: HashSet::new(),
            prompt_tokens: 0,
            completion_tokens: 0,
            session_directory: None,
            agent_name: None,
            session_diff: None,
        }
    }

    pub fn saw_idle(&self) -> bool {
        self.saw_idle
    }

    pub fn saw_error(&self) -> bool {
        self.saw_error
    }

    pub fn mapped_events(&self) -> u32 {
        self.mapped_events
    }

    pub fn error_message_id(&self) -> Option<String> {
        self.open_message_id.clone()
    }

    pub fn take_session_diff(&mut self) -> Option<Vec<FileDiff>> {
        self.session_diff.take()
    }

    fn ours(&self, properties: &Value) -> bool {
        session_of(properties) == Some(self.session_id.as_str())
    }

    pub fn map(&mut self, data: &str) -> Vec<SessionEvent> {
        if self.saw_idle {
            return Vec::new();
        }
        let Ok(envelope) = serde_json::from_str::<Envelope>(data) else {
            return Vec::new();
        };
        let properties = envelope.properties;
        match envelope.kind.as_str() {
            "message.updated" if self.ours(&properties) => {
                let Some(info) = field::<MessageInfo>(&properties, "info") else {
                    return Vec::new();
                };
                self.mapped_events += 1;
                self.message_updated(info)
            }
            "message.part.delta" if self.ours(&properties) => {
                let Ok(delta) = serde_json::from_value::<PartDelta>(properties) else {
                    return Vec::new();
                };
                if delta.delta.is_empty() {
                    return Vec::new();
                }
                self.mapped_events += 1;
                let channel = match delta.field.as_str() {
                    "text" => Channel::Text,
                    "reasoning" => Channel::Reasoning,
                    _ => return Vec::new(),
                };
                vec![SessionEvent::MessageDelta(MessageDelta {
                    message_id: delta.message_id.into(),
                    channel,
                    text: delta.delta,
                    output_tokens: None,
                })]
            }
            "message.part.updated" if self.ours(&properties) => {
                let Some(part) = field::<Part>(&properties, "part") else {
                    return Vec::new();
                };
                self.mapped_events += 1;
                self.map_part(part)
            }
            "session.error" if self.ours(&properties) => {
                let Some(error) = field::<ErrorBody>(&properties, "error") else {
                    return Vec::new();
                };
                self.mapped_events += 1;
                self.saw_error = true;
                vec![SessionEvent::Error(self.session_error(error))]
            }
            "session.idle" if self.ours(&properties) => {
                self.mapped_events += 1;
                self.saw_idle = true;
                let outcome = if self.saw_error {
                    Outcome::Failed
                } else {
                    Outcome::Completed
                };
                self.terminal_events(outcome)
            }
            "permission.asked" if self.ours(&properties) => {
                let Ok(asked) = serde_json::from_value::<PermissionAsked>(properties) else {
                    return Vec::new();
                };
                self.mapped_events += 1;
                vec![SessionEvent::PermissionRequest(self.permission(asked))]
            }
            "session.diff" if self.ours(&properties) => {
                if let Some(diff) = field::<Vec<FileDiff>>(&properties, "diff") {
                    self.session_diff = Some(diff);
                }
                Vec::new()
            }
            "session.updated" if self.ours(&properties) => {
                if let Some(directory) = properties
                    .get("info")
                    .and_then(|it| it.get("directory"))
                    .and_then(Value::as_str)
                {
                    self.session_directory = Some(directory.to_string());
                }
                Vec::new()
            }
            _ => Vec::new(),
        }
    }

    fn message_updated(&mut self, info: MessageInfo) -> Vec<SessionEvent> {
        if let Some(agent) = info.agent {
            self.agent_name = Some(agent);
        }
        if info.role != "assistant" || self.started_messages.contains(&info.id) {
            return Vec::new();
        }
        let mut events = Vec::new();
        if let Some(open) = self.open_message_id.as_ref().filter(|it| **it != info.id) {
            events.push(SessionEvent::MessageEnd(MessageEnd {
                message_id: open.clone().into(),
                stop_reason: StopReason::ToolUse,
                usage: None,
            }));
        }
        self.started_messages.insert(info.id.clone());
        self.open_message_id = Some(info.id.clone());
        events.push(SessionEvent::MessageStart(MessageStart {
            message_id: info.id.into(),
            role: Role::Assistant,
            model: info.model.and_then(|it| it.model_id).or(info.model_id),
            server: None,
            supersedes: None,
            access: None,
        }));
        events
    }

    fn session_error(&self, error: ErrorBody) -> SessionError {
        let name = error.name.unwrap_or_else(|| "unknown".into());
        let status = error.data.as_ref().and_then(|it| it.status_code);
        let code = match status {
            Some(401 | 403) => ErrorCode::Auth,
            Some(_) => ErrorCode::Server,
            None if name == "APIError" => ErrorCode::Server,
            None => ErrorCode::Unknown,
        };
        let upstream = error.data.and_then(|it| it.message);
        let reason = if upstream.is_some() {
            ErrorReason::ServerSaid
        } else {
            ErrorReason::AgentServerReportedError
        };
        SessionError {
            code,
            message: upstream
                .clone()
                .or_else(|| sentence_for(reason).map(str::to_string))
                .unwrap_or_default(),
            underlying: Some(format!(
                "opencode {name}{}",
                status.map(|it| format!(" HTTP {it}")).unwrap_or_default()
            )),
            message_id: self.open_message_id.clone().map(Into::into),
            retry_after: None,
            message_key: Some(reason),
            message_args: upstream.map(|said| BTreeMap::from([("said".to_string(), said)])),
        }
    }

    fn permission(&self, asked: PermissionAsked) -> PermissionRequest {
        let patterns = asked.patterns.unwrap_or_default();
        let option = |id: &str, label: &str, kind| PermissionOption {
            id: id.to_string().into(),
            label: label.to_string(),
            kind,
        };
        PermissionRequest {
            request_id: asked.id.into(),
            tool_call_id: asked.tool.and_then(|it| it.call_id).map(Into::into),
            title: self
                .labels
                .title_template
                .replace("{permission}", &asked.permission),
            detail: (!patterns.is_empty()).then(|| patterns.join(", ")),
            options: vec![
                option("once", &self.labels.allow_once, PermissionOptionKind::Allow),
                option(
                    "always",
                    &self.labels.allow_always,
                    PermissionOptionKind::AllowAlways,
                ),
                option("reject", &self.labels.deny, PermissionOptionKind::Deny),
            ],
            kind: Some(asked.permission),
            patterns: (!patterns.is_empty()).then_some(patterns),
            always_scope: asked.always.filter(|it| !it.is_empty()),
            working_directory: self.session_directory.clone(),
            agent: self.agent_name.clone(),
            reversibility: None,
            anchor: None,
        }
    }

    fn map_part(&mut self, part: Part) -> Vec<SessionEvent> {
        match part.kind.as_str() {
            "tool" => {
                let Some(call_id) = part.call_id else {
                    return Vec::new();
                };
                let mut events = Vec::new();
                if !self.announced_tools.contains(&call_id) {
                    self.announced_tools.push(call_id.clone());
                    events.push(SessionEvent::ToolCallStart(ToolCallStart {
                        tool_call_id: call_id.clone().into(),
                        message_id: part.message_id.into(),
                        name: part.tool.unwrap_or_default(),
                        source: None,
                        access: None,
                    }));
                }
                let state = part.state;
                if let Some(input) = state
                    .as_ref()
                    .and_then(|it| it.input.as_ref())
                    .filter(|it| it.as_object().is_none_or(|object| !object.is_empty()))
                {
                    if self.input_sent.insert(call_id.clone()) {
                        events.push(SessionEvent::ToolCallUpdate(ToolCallUpdate {
                            tool_call_id: call_id.clone().into(),
                            arguments_fragment: compact_json(input),
                        }));
                    }
                }
                let status = state.as_ref().and_then(|it| it.status.as_deref());
                if matches!(status, Some("completed" | "error"))
                    && self.ended_tools.insert(call_id.clone())
                {
                    events.push(SessionEvent::ToolCallEnd(ToolCallEnd {
                        tool_call_id: call_id.into(),
                        status: if status == Some("completed") {
                            ToolCallStatus::Completed
                        } else {
                            ToolCallStatus::Failed
                        },
                        result: state.and_then(|it| it.output),
                        parts: None,
                        model_view: None,
                    }));
                }
                events
            }
            "step-finish" => {
                if self.counted_steps.insert(part.id) {
                    let tokens = part.tokens;
                    let take = |pick: fn(&StepTokens) -> Option<i64>| {
                        tokens.as_ref().and_then(pick).unwrap_or(0)
                    };
                    self.prompt_tokens = self.prompt_tokens.saturating_add(take(|it| it.input));
                    self.completion_tokens = self
                        .completion_tokens
                        .saturating_add(take(|it| it.output))
                        .saturating_add(take(|it| it.reasoning));
                }
                Vec::new()
            }
            _ => Vec::new(),
        }
    }

    pub fn finish(&mut self, outcome: Outcome) -> Vec<SessionEvent> {
        if self.saw_idle {
            return Vec::new();
        }
        self.saw_idle = true;
        self.terminal_events(outcome)
    }

    fn terminal_events(&mut self, outcome: Outcome) -> Vec<SessionEvent> {
        let mut events = Vec::new();
        let status = if outcome == Outcome::Completed {
            ToolCallStatus::Completed
        } else {
            ToolCallStatus::Cancelled
        };
        for call_id in self.announced_tools.clone() {
            if self.ended_tools.insert(call_id.clone()) {
                events.push(SessionEvent::ToolCallEnd(ToolCallEnd {
                    tool_call_id: call_id.into(),
                    status,
                    result: None,
                    parts: None,
                    model_view: None,
                }));
            }
        }
        if let Some(open) = self.open_message_id.take() {
            let total = self.prompt_tokens.saturating_add(self.completion_tokens);
            events.push(SessionEvent::MessageEnd(MessageEnd {
                message_id: open.into(),
                stop_reason: match outcome {
                    Outcome::Completed => StopReason::Natural,
                    Outcome::Cancelled => StopReason::Cancelled,
                    Outcome::Failed => StopReason::Error,
                },
                usage: (total > 0).then_some(TokenUsage {
                    prompt_tokens: Some(self.prompt_tokens),
                    completion_tokens: Some(self.completion_tokens),
                    total_tokens: Some(total),
                }),
            }));
        }
        events.push(SessionEvent::Done);
        events
    }
}

fn lines(events: Vec<SessionEvent>) -> Vec<String> {
    events
        .iter()
        .filter_map(|event| serde_json::to_string(event).ok())
        .collect()
}

pub fn outcome_named(outcome: &str) -> Outcome {
    match outcome {
        "completed" => Outcome::Completed,
        "cancelled" => Outcome::Cancelled,
        _ => Outcome::Failed,
    }
}

#[derive(uniffi::Object)]
pub struct OpenCodeStreamDecoder {
    mapper: Mutex<OpenCodeMapper>,
}

#[uniffi::export]
impl OpenCodeStreamDecoder {
    #[uniffi::constructor]
    pub fn new(session_id: String, labels: PermissionLabels) -> Self {
        Self {
            mapper: Mutex::new(OpenCodeMapper::new(session_id, labels)),
        }
    }

    pub fn push_frame(&self, data: String) -> Vec<String> {
        lines(self.mapper.lock().unwrap().map(&data))
    }

    pub fn finish(&self, outcome: String) -> Vec<String> {
        lines(self.mapper.lock().unwrap().finish(outcome_named(&outcome)))
    }

    pub fn saw_idle(&self) -> bool {
        self.mapper.lock().unwrap().saw_idle()
    }

    pub fn saw_error(&self) -> bool {
        self.mapper.lock().unwrap().saw_error()
    }

    pub fn mapped_events(&self) -> u32 {
        self.mapper.lock().unwrap().mapped_events()
    }

    pub fn error_message_id(&self) -> Option<String> {
        self.mapper.lock().unwrap().error_message_id()
    }

    pub fn take_session_diff(&self) -> Option<Vec<FileDiff>> {
        self.mapper.lock().unwrap().take_session_diff()
    }
}

#[uniffi::export]
pub fn opencode_file_diffs(body: String) -> Option<Vec<FileDiff>> {
    serde_json::from_str(&body).ok()
}

fn opencode_call(
    method: &str,
    path: String,
    body: Option<Value>,
    timeout_seconds: u32,
) -> crate::hub_wire::HubCall {
    crate::hub_wire::HubCall {
        method: method.into(),
        path,
        query: Vec::new(),
        body: body.map(|it| it.to_string()),
        timeout_seconds,
        event_stream: false,
    }
}

fn opencode_segment(raw: &str) -> String {
    raw.bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                (byte as char).to_string()
            }
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct OpenCodeSession {
    pub id: String,
    pub directory: Option<String>,
}

#[uniffi::export]
pub fn opencode_create_session_call(timeout_seconds: u32) -> crate::hub_wire::HubCall {
    opencode_call(
        "POST",
        "session".into(),
        Some(serde_json::json!({})),
        timeout_seconds,
    )
}

#[uniffi::export]
pub fn opencode_session(body: String) -> Option<OpenCodeSession> {
    let value: Value = serde_json::from_str(&body).ok()?;
    Some(OpenCodeSession {
        id: value.get("id")?.as_str()?.to_string(),
        directory: value
            .get("directory")
            .and_then(Value::as_str)
            .map(str::to_string),
    })
}

#[uniffi::export]
pub fn opencode_permission_call(
    session_id: String,
    request_id: String,
    option_id: String,
) -> crate::hub_wire::HubCall {
    opencode_call(
        "POST",
        format!(
            "session/{}/permissions/{}",
            opencode_segment(&session_id),
            opencode_segment(&request_id)
        ),
        Some(serde_json::json!({ "response": option_id })),
        0,
    )
}

#[uniffi::export]
pub fn opencode_diff_call(session_id: String) -> crate::hub_wire::HubCall {
    opencode_call(
        "GET",
        format!("session/{}/diff", opencode_segment(&session_id)),
        None,
        15,
    )
}

#[uniffi::export]
pub fn opencode_events_call() -> crate::hub_wire::HubCall {
    crate::hub_wire::HubCall {
        event_stream: true,
        ..opencode_call("GET", "event".into(), None, 0)
    }
}

#[uniffi::export]
pub fn opencode_message_call(
    session_id: String,
    text: String,
    model: String,
    timeout_seconds: u32,
) -> crate::hub_wire::HubCall {
    let mut body = serde_json::json!({ "parts": [{ "type": "text", "text": text }] });
    if let Some((provider, model)) = model.split_once('/') {
        body["model"] = serde_json::json!({ "providerID": provider, "modelID": model });
    }
    opencode_call(
        "POST",
        format!("session/{}/message", opencode_segment(&session_id)),
        Some(body),
        timeout_seconds,
    )
}

#[uniffi::export]
pub fn opencode_abort_call(session_id: String) -> crate::hub_wire::HubCall {
    opencode_call(
        "POST",
        format!("session/{}/abort", opencode_segment(&session_id)),
        None,
        0,
    )
}
