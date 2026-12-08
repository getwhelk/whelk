use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

use serde::Deserialize;
use serde_json::Value;

use crate::chat_mapper::Outcome;
use crate::event::*;
use crate::opencode::{compact_json, outcome_named, FileDiff};

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PiLabels {
    pub allow: String,
    pub deny: String,
    pub untitled: String,
}

#[derive(Deserialize, Default)]
struct Usage {
    input: Option<i64>,
    output: Option<i64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Message {
    role: String,
    model: Option<String>,
    stop_reason: Option<String>,
    usage: Option<Usage>,
}

#[derive(Deserialize)]
struct AssistantDelta {
    #[serde(rename = "type")]
    kind: String,
    delta: Option<String>,
    reason: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ToolExecution {
    tool_call_id: String,
    tool_name: Option<String>,
    args: Option<Value>,
    result: Option<ToolResult>,
    is_error: Option<bool>,
}

#[derive(Deserialize)]
struct ToolResult {
    content: Option<Vec<TextBlock>>,
}

#[derive(Deserialize)]
struct TextBlock {
    text: Option<String>,
}

#[derive(Deserialize)]
struct UiRequest {
    id: String,
    method: String,
    title: Option<String>,
    message: Option<String>,
    options: Option<Vec<String>>,
}

fn joined(blocks: Option<Vec<TextBlock>>) -> Option<String> {
    let text = blocks
        .unwrap_or_default()
        .into_iter()
        .filter_map(|it| it.text)
        .collect::<Vec<_>>()
        .join("\n");
    (!text.is_empty()).then_some(text)
}

fn stop_reason(reason: Option<&str>) -> StopReason {
    match reason {
        Some("length") => StopReason::Length,
        Some("toolUse") => StopReason::ToolUse,
        Some("aborted") => StopReason::Cancelled,
        Some("error") => StopReason::Error,
        _ => StopReason::Natural,
    }
}

fn has_input(value: &Value) -> bool {
    value.as_object().is_none_or(|object| !object.is_empty())
}

fn option_kind(option: &str) -> PermissionOptionKind {
    let lowered = option.to_lowercase();
    if lowered.contains("always") {
        return PermissionOptionKind::AllowAlways;
    }
    let refuses = [
        "don't", "do not", "never", "deny", "reject", "block", "cancel",
    ]
    .iter()
    .any(|word| lowered.contains(word))
        || lowered == "no";
    if refuses {
        PermissionOptionKind::Deny
    } else {
        PermissionOptionKind::Allow
    }
}

pub struct PiMapper {
    labels: PiLabels,
    first_message_id: Option<String>,
    saw_settled: bool,
    saw_error: bool,
    mapped_events: u32,
    current_message_id: Option<String>,
    message_counter: u32,
    prompt_tokens: i64,
    completion_tokens: i64,
    last_stop_reason: Option<String>,
    session_directory: Option<String>,
    announced_tools: Vec<String>,
    input_sent: HashSet<String>,
    ended_tools: HashSet<String>,
    tool_info: HashMap<String, (String, Option<Value>)>,
    file_changes: Vec<FileDiff>,
}

impl PiMapper {
    pub fn new(first_message_id: Option<String>, labels: PiLabels) -> Self {
        Self {
            labels,
            first_message_id,
            saw_settled: false,
            saw_error: false,
            mapped_events: 0,
            current_message_id: None,
            message_counter: 0,
            prompt_tokens: 0,
            completion_tokens: 0,
            last_stop_reason: None,
            session_directory: None,
            announced_tools: Vec::new(),
            input_sent: HashSet::new(),
            ended_tools: HashSet::new(),
            tool_info: HashMap::new(),
            file_changes: Vec::new(),
        }
    }

    pub fn saw_settled(&self) -> bool {
        self.saw_settled
    }

    pub fn saw_error(&self) -> bool {
        self.saw_error
    }

    pub fn mapped_events(&self) -> u32 {
        self.mapped_events
    }

    pub fn error_message_id(&self) -> Option<String> {
        self.current_message_id.clone()
    }

    pub fn take_file_changes(&mut self) -> Vec<FileDiff> {
        std::mem::take(&mut self.file_changes)
    }

    pub fn map(&mut self, line: &str) -> Vec<SessionEvent> {
        if self.saw_settled {
            return Vec::new();
        }
        let Ok(value) = serde_json::from_str::<Value>(line) else {
            return Vec::new();
        };
        let parse = |key: Option<&str>| -> Option<Value> {
            match key {
                Some(key) => value.get(key).cloned(),
                None => Some(value.clone()),
            }
        };
        match value.get("type").and_then(Value::as_str) {
            Some("session") => {
                if let Some(cwd) = value.get("cwd").and_then(Value::as_str) {
                    self.session_directory = Some(cwd.to_string());
                }
                Vec::new()
            }
            Some("message_start") => {
                let Some(message) = parse(Some("message"))
                    .and_then(|it| serde_json::from_value::<Message>(it).ok())
                else {
                    return Vec::new();
                };
                if message.role != "assistant" {
                    return Vec::new();
                }
                self.mapped_events += 1;
                self.start_message(message.model)
            }
            Some("message_update") => parse(Some("assistantMessageEvent"))
                .and_then(|it| serde_json::from_value::<AssistantDelta>(it).ok())
                .map(|delta| self.map_delta(delta))
                .unwrap_or_default(),
            Some("message_end") => {
                let Some(message) = parse(Some("message"))
                    .and_then(|it| serde_json::from_value::<Message>(it).ok())
                else {
                    return Vec::new();
                };
                self.mapped_events += 1;
                let usage = message.usage.unwrap_or_default();
                self.prompt_tokens = self.prompt_tokens.saturating_add(usage.input.unwrap_or(0));
                self.completion_tokens = self
                    .completion_tokens
                    .saturating_add(usage.output.unwrap_or(0));
                if let Some(reason) = message.stop_reason {
                    self.last_stop_reason = Some(reason);
                }
                Vec::new()
            }
            Some("tool_execution_start") => parse(None)
                .and_then(|it| serde_json::from_value::<ToolExecution>(it).ok())
                .map(|start| self.tool_start(start))
                .unwrap_or_default(),
            Some("tool_execution_end") => parse(None)
                .and_then(|it| serde_json::from_value::<ToolExecution>(it).ok())
                .map(|end| self.tool_end(end))
                .unwrap_or_default(),
            Some("extension_ui_request") => parse(None)
                .and_then(|it| serde_json::from_value::<UiRequest>(it).ok())
                .map(|request| self.permission(request))
                .unwrap_or_default(),
            Some("agent_settled") => {
                self.mapped_events += 1;
                self.saw_settled = true;
                let outcome = if self.saw_error {
                    Outcome::Failed
                } else {
                    Outcome::Completed
                };
                self.terminal_events(outcome)
            }
            _ => Vec::new(),
        }
    }

    fn start_message(&mut self, model: Option<String>) -> Vec<SessionEvent> {
        let mut events = Vec::new();
        if let Some(open) = self.current_message_id.take() {
            events.push(SessionEvent::MessageEnd(MessageEnd {
                message_id: open.into(),
                stop_reason: StopReason::ToolUse,
                usage: None,
            }));
        }
        self.message_counter += 1;
        let id = (self.message_counter == 1)
            .then(|| self.first_message_id.clone())
            .flatten()
            .unwrap_or_else(|| format!("pi-msg-{}", self.message_counter));
        self.current_message_id = Some(id.clone());
        events.push(SessionEvent::MessageStart(MessageStart {
            message_id: id.into(),
            role: Role::Assistant,
            model,
            server: None,
            supersedes: None,
            access: None,
        }));
        events
    }

    fn map_delta(&mut self, delta: AssistantDelta) -> Vec<SessionEvent> {
        let channel = match delta.kind.as_str() {
            "text_delta" => Some(Channel::Text),
            "thinking_delta" => Some(Channel::Reasoning),
            _ => None,
        };
        if let (Some(channel), Some(text), Some(open)) = (
            channel,
            delta.delta.filter(|it| !it.is_empty()),
            self.current_message_id.clone(),
        ) {
            self.mapped_events += 1;
            return vec![SessionEvent::MessageDelta(MessageDelta {
                message_id: open.into(),
                channel,
                text,
                output_tokens: None,
            })];
        }
        if delta.kind == "error" && delta.reason.as_deref() != Some("aborted") {
            self.mapped_events += 1;
            self.saw_error = true;
            let reason = ErrorReason::AgentReportedError;
            return vec![SessionEvent::Error(SessionError {
                code: ErrorCode::Server,
                message: sentence_for(reason).unwrap_or_default().to_string(),
                underlying: Some(format!(
                    "pi assistant error{}",
                    delta
                        .reason
                        .map(|it| format!(" ({it})"))
                        .unwrap_or_default()
                )),
                message_id: self.current_message_id.clone().map(Into::into),
                retry_after: None,
                message_key: Some(reason),
                message_args: None,
            })];
        }
        Vec::new()
    }

    fn announce(&mut self, call_id: &str, name: Option<&str>, open: &str) -> Option<SessionEvent> {
        if self.announced_tools.iter().any(|it| it == call_id) {
            return None;
        }
        self.announced_tools.push(call_id.to_string());
        Some(SessionEvent::ToolCallStart(ToolCallStart {
            tool_call_id: call_id.to_string().into(),
            message_id: open.to_string().into(),
            name: name.unwrap_or_default().to_string(),
            source: None,
            access: None,
        }))
    }

    fn tool_start(&mut self, start: ToolExecution) -> Vec<SessionEvent> {
        let Some(open) = self.current_message_id.clone() else {
            return Vec::new();
        };
        self.mapped_events += 1;
        self.tool_info.insert(
            start.tool_call_id.clone(),
            (
                start.tool_name.clone().unwrap_or_default(),
                start.args.clone(),
            ),
        );
        let mut events: Vec<SessionEvent> = self
            .announce(&start.tool_call_id, start.tool_name.as_deref(), &open)
            .into_iter()
            .collect();
        if let Some(args) = start.args.filter(has_input) {
            if self.input_sent.insert(start.tool_call_id.clone()) {
                events.push(SessionEvent::ToolCallUpdate(ToolCallUpdate {
                    tool_call_id: start.tool_call_id.into(),
                    arguments_fragment: compact_json(&args),
                }));
            }
        }
        events
    }

    fn tool_end(&mut self, end: ToolExecution) -> Vec<SessionEvent> {
        let Some(open) = self.current_message_id.clone() else {
            return Vec::new();
        };
        self.mapped_events += 1;
        let mut events: Vec<SessionEvent> = self
            .announce(&end.tool_call_id, end.tool_name.as_deref(), &open)
            .into_iter()
            .collect();
        if !self.ended_tools.insert(end.tool_call_id.clone()) {
            return events;
        }
        let failed = end.is_error.unwrap_or(false);
        events.push(SessionEvent::ToolCallEnd(ToolCallEnd {
            tool_call_id: end.tool_call_id.clone().into(),
            status: if failed {
                ToolCallStatus::Failed
            } else {
                ToolCallStatus::Completed
            },
            result: joined(end.result.and_then(|it| it.content)),
            parts: None,
            model_view: None,
        }));
        if !failed {
            if let Some((name, args)) = self.tool_info.get(&end.tool_call_id) {
                if let Some(diff) = pi_file_diff(name.clone(), args.as_ref().map(compact_json)) {
                    self.file_changes.push(diff);
                }
            }
        }
        events
    }

    fn permission(&mut self, request: UiRequest) -> Vec<SessionEvent> {
        if request.method != "select" && request.method != "confirm" {
            return Vec::new();
        }
        self.mapped_events += 1;
        let options = if request.method == "confirm" {
            vec![
                PermissionOption {
                    id: "true".to_string().into(),
                    label: self.labels.allow.clone(),
                    kind: PermissionOptionKind::Allow,
                },
                PermissionOption {
                    id: "false".to_string().into(),
                    label: self.labels.deny.clone(),
                    kind: PermissionOptionKind::Deny,
                },
            ]
        } else {
            request
                .options
                .unwrap_or_default()
                .into_iter()
                .map(|option| PermissionOption {
                    id: option.clone().into(),
                    kind: option_kind(&option),
                    label: option,
                })
                .collect()
        };
        vec![SessionEvent::PermissionRequest(PermissionRequest {
            request_id: request.id.into(),
            tool_call_id: None,
            title: request
                .title
                .unwrap_or_else(|| self.labels.untitled.clone()),
            detail: request.message,
            options,
            kind: None,
            patterns: None,
            always_scope: None,
            working_directory: self.session_directory.clone(),
            agent: None,
            reversibility: None,
            anchor: None,
        })]
    }

    pub fn finish(&mut self, outcome: Outcome) -> Vec<SessionEvent> {
        if self.saw_settled {
            return Vec::new();
        }
        self.saw_settled = true;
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
        if let Some(open) = self.current_message_id.take() {
            let total = self.prompt_tokens.saturating_add(self.completion_tokens);
            events.push(SessionEvent::MessageEnd(MessageEnd {
                message_id: open.into(),
                stop_reason: match outcome {
                    Outcome::Completed => stop_reason(self.last_stop_reason.as_deref()),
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

fn hunk(file: &str, old: &str, new: &str) -> (String, i64, i64) {
    let split = |text: &str| -> Vec<String> {
        if text.is_empty() {
            Vec::new()
        } else {
            text.split('\n').map(str::to_string).collect()
        }
    };
    let (old_lines, new_lines) = (split(old), split(new));
    let mut body = format!(
        "--- {file}\n+++ {file}\n@@ -1,{} +1,{} @@\n",
        old_lines.len(),
        new_lines.len()
    );
    body += &old_lines
        .iter()
        .map(|it| format!("-{it}"))
        .collect::<Vec<_>>()
        .join("\n");
    if !old_lines.is_empty() && !new_lines.is_empty() {
        body.push('\n');
    }
    body += &new_lines
        .iter()
        .map(|it| format!("+{it}"))
        .collect::<Vec<_>>()
        .join("\n");
    (body, new_lines.len() as i64, old_lines.len() as i64)
}

#[uniffi::export]
pub fn pi_file_diff(tool_name: String, args_json: Option<String>) -> Option<FileDiff> {
    let args: Value = serde_json::from_str(&args_json?).ok()?;
    let field = |key: &str| args.get(key).and_then(Value::as_str);
    let file = field("filePath").filter(|it| !it.is_empty())?;
    let (old, new, status) = match tool_name.as_str() {
        "edit" => (field("oldText")?, field("newText")?, "modified"),
        "write" => ("", field("content")?, "added"),
        _ => return None,
    };
    let (patch, additions, deletions) = hunk(file, old, new);
    Some(FileDiff {
        file: file.to_string(),
        patch,
        additions,
        deletions,
        status: status.to_string(),
    })
}

#[uniffi::export]
pub fn pi_file_diff_merge(existing: FileDiff, new: FileDiff) -> FileDiff {
    let body = new
        .patch
        .find("@@")
        .map_or(new.patch.as_str(), |at| &new.patch[at..]);
    FileDiff {
        patch: format!("{}\n{body}", existing.patch),
        additions: existing.additions + new.additions,
        deletions: existing.deletions + new.deletions,
        status: if existing.status == new.status {
            existing.status.clone()
        } else {
            "modified".to_string()
        },
        file: existing.file,
    }
}

#[derive(Deserialize)]
struct Entry {
    #[serde(rename = "type")]
    kind: String,
    id: String,
    message: Option<EntryMessage>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum EntryContent {
    Text(String),
    Blocks(Vec<EntryBlock>),
}

#[derive(Deserialize)]
struct EntryBlock {
    #[serde(rename = "type")]
    kind: String,
    text: Option<String>,
    thinking: Option<String>,
    id: Option<String>,
    name: Option<String>,
    arguments: Option<Value>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EntryMessage {
    role: String,
    content: EntryContent,
    model: Option<String>,
    stop_reason: Option<String>,
    usage: Option<Usage>,
    tool_call_id: Option<String>,
    is_error: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PiEntriesAnswer {
    pub command: String,
    pub id: Option<String>,
    pub success: Option<bool>,
    pub leaf_id: Option<String>,
    pub events: Vec<String>,
}

fn assistant(id: String, message: EntryMessage, supersedes: Option<String>) -> Vec<SessionEvent> {
    let message_id: MessageId = id.into();
    let mut events = vec![SessionEvent::MessageStart(MessageStart {
        message_id: message_id.clone(),
        role: Role::Assistant,
        model: message.model,
        server: None,
        supersedes: supersedes.map(Into::into),
        access: None,
    })];
    if let EntryContent::Blocks(blocks) = message.content {
        for block in blocks {
            match block.kind.as_str() {
                "text" | "thinking" => {
                    let (channel, text) = if block.kind == "text" {
                        (Channel::Text, block.text)
                    } else {
                        (Channel::Reasoning, block.thinking)
                    };
                    if let Some(text) = text.filter(|it| !it.is_empty()) {
                        events.push(SessionEvent::MessageDelta(MessageDelta {
                            message_id: message_id.clone(),
                            channel,
                            text,
                            output_tokens: None,
                        }));
                    }
                }
                "toolCall" => {
                    let Some(call_id) = block.id else { continue };
                    events.push(SessionEvent::ToolCallStart(ToolCallStart {
                        tool_call_id: call_id.clone().into(),
                        message_id: message_id.clone(),
                        name: block.name.unwrap_or_default(),
                        source: None,
                        access: None,
                    }));
                    if let Some(args) = block.arguments.filter(has_input) {
                        events.push(SessionEvent::ToolCallUpdate(ToolCallUpdate {
                            tool_call_id: call_id.into(),
                            arguments_fragment: compact_json(&args),
                        }));
                    }
                }
                _ => {}
            }
        }
    }
    let usage = message.usage.and_then(|usage| {
        let total = usage
            .input
            .unwrap_or(0)
            .saturating_add(usage.output.unwrap_or(0));
        (total > 0).then_some(TokenUsage {
            prompt_tokens: usage.input,
            completion_tokens: usage.output,
            total_tokens: Some(total),
        })
    });
    events.push(SessionEvent::MessageEnd(MessageEnd {
        message_id,
        stop_reason: stop_reason(message.stop_reason.as_deref()),
        usage,
    }));
    events
}

fn tool_result(message: EntryMessage) -> Vec<SessionEvent> {
    let Some(call_id) = message.tool_call_id else {
        return Vec::new();
    };
    let result = match message.content {
        EntryContent::Text(text) => (!text.is_empty()).then_some(text),
        EntryContent::Blocks(blocks) => joined(Some(
            blocks
                .into_iter()
                .map(|it| TextBlock { text: it.text })
                .collect(),
        )),
    };
    vec![SessionEvent::ToolCallEnd(ToolCallEnd {
        tool_call_id: call_id.into(),
        status: if message.is_error.unwrap_or(false) {
            ToolCallStatus::Failed
        } else {
            ToolCallStatus::Completed
        },
        result,
        parts: None,
        model_view: None,
    })]
}

#[uniffi::export]
pub fn pi_entries(response: String, superseding: Vec<String>) -> Option<PiEntriesAnswer> {
    let value: Value = serde_json::from_str(&response).ok()?;
    let command = value.get("command")?.as_str()?.to_string();
    let success = value.get("success").and_then(Value::as_bool);
    let id = value.get("id").and_then(Value::as_str).map(str::to_string);
    let leaf_id = value
        .get("data")
        .and_then(|it| it.get("leafId"))
        .and_then(Value::as_str)
        .map(str::to_string);
    let entries: Vec<Entry> = value
        .get("data")
        .and_then(|it| it.get("entries"))
        .map(|it| serde_json::from_value(it.clone()).ok())
        .unwrap_or(Some(Vec::new()))?;
    let start = entries
        .iter()
        .rposition(|it| {
            it.kind == "message" && it.message.as_ref().is_some_and(|m| m.role == "user")
        })
        .map_or(0, |at| at + 1);
    let mut events = Vec::new();
    let mut assistant_index = 0;
    for entry in entries.into_iter().skip(start) {
        let Some(message) = entry.message.filter(|_| entry.kind == "message") else {
            continue;
        };
        match message.role.as_str() {
            "assistant" => {
                let supersedes = superseding.get(assistant_index).cloned();
                assistant_index += 1;
                events.extend(assistant(entry.id, message, supersedes));
            }
            "toolResult" => events.extend(tool_result(message)),
            _ => {}
        }
    }
    if !events.is_empty() {
        events.push(SessionEvent::Done);
    }
    Some(PiEntriesAnswer {
        command,
        id,
        success,
        leaf_id,
        events: events
            .iter()
            .filter_map(|it| serde_json::to_string(it).ok())
            .collect(),
    })
}

#[derive(uniffi::Object)]
pub struct PiStreamDecoder {
    mapper: Mutex<PiMapper>,
}

#[uniffi::export]
impl PiStreamDecoder {
    #[uniffi::constructor]
    pub fn new(first_message_id: Option<String>, labels: PiLabels) -> Self {
        Self {
            mapper: Mutex::new(PiMapper::new(first_message_id, labels)),
        }
    }

    pub fn push_line(&self, line: String) -> Vec<String> {
        let events = self.mapper.lock().unwrap().map(&line);
        events
            .iter()
            .filter_map(|it| serde_json::to_string(it).ok())
            .collect()
    }

    pub fn finish(&self, outcome: String) -> Vec<String> {
        let events = self.mapper.lock().unwrap().finish(outcome_named(&outcome));
        events
            .iter()
            .filter_map(|it| serde_json::to_string(it).ok())
            .collect()
    }

    pub fn saw_settled(&self) -> bool {
        self.mapper.lock().unwrap().saw_settled()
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

    pub fn take_file_changes(&self) -> Vec<FileDiff> {
        self.mapper.lock().unwrap().take_file_changes()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum PiCommand {
    Prompt { message: String },
    Steer { message: String },
    Abort,
    PermissionSelect { id: String, value: String },
    PermissionConfirm { id: String, confirmed: bool },
    GetEntries { since: Option<String>, id: String },
}

#[uniffi::export]
pub fn pi_permission_command(id: String, option_id: String) -> PiCommand {
    match option_id.as_str() {
        "true" => PiCommand::PermissionConfirm {
            id,
            confirmed: true,
        },
        "false" => PiCommand::PermissionConfirm {
            id,
            confirmed: false,
        },
        _ => PiCommand::PermissionSelect {
            id,
            value: option_id,
        },
    }
}

#[uniffi::export]
pub fn pi_command_line(command: PiCommand) -> String {
    let value = match command {
        PiCommand::Prompt { message } => {
            serde_json::json!({ "type": "prompt", "message": message })
        }
        PiCommand::Steer { message } => serde_json::json!({ "type": "steer", "message": message }),
        PiCommand::Abort => serde_json::json!({ "type": "abort" }),
        PiCommand::PermissionSelect { id, value } => {
            serde_json::json!({ "type": "extension_ui_response", "id": id, "value": value })
        }
        PiCommand::PermissionConfirm { id, confirmed } => {
            serde_json::json!({ "type": "extension_ui_response", "id": id, "confirmed": confirmed })
        }
        PiCommand::GetEntries { since, id } => match since {
            Some(since) => serde_json::json!({ "type": "get_entries", "id": id, "since": since }),
            None => serde_json::json!({ "type": "get_entries", "id": id }),
        },
    };
    value.to_string()
}
