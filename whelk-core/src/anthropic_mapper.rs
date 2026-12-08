use crate::anthropic_wire::{self, AnthropicEvent};
use crate::chat_mapper::Outcome;
use crate::event::*;
use crate::sse::ServerSentEvent;
use std::collections::HashMap;

#[derive(Debug)]
pub struct AnthropicStreamMapper {
    assistant_message_id: MessageId,
    requested_model: String,
    saw_done: bool,
    decoded_chunks: u32,
    started_message: bool,
    finish_reason: Option<String>,
    saw_error: bool,
    prompt_tokens: i64,
    completion_tokens: i64,
    tool_ids: HashMap<i64, ToolCallId>,
    tool_order: Vec<i64>,
}

impl AnthropicStreamMapper {
    pub fn new(assistant_message_id: MessageId, requested_model: impl Into<String>) -> Self {
        AnthropicStreamMapper {
            assistant_message_id,
            requested_model: requested_model.into(),
            saw_done: false,
            decoded_chunks: 0,
            started_message: false,
            finish_reason: None,
            saw_error: false,
            prompt_tokens: 0,
            completion_tokens: 0,
            tool_ids: HashMap::new(),
            tool_order: Vec::new(),
        }
    }

    pub fn saw_done(&self) -> bool {
        self.saw_done
    }

    pub fn decoded_chunks(&self) -> u32 {
        self.decoded_chunks
    }

    pub fn error_message_id(&self) -> Option<MessageId> {
        if self.started_message {
            Some(self.assistant_message_id.clone())
        } else {
            None
        }
    }

    pub fn saw_finish_reason(&self) -> bool {
        self.finish_reason.is_some()
    }

    fn text_delta(&self, channel: Channel, text: &str) -> Vec<SessionEvent> {
        vec![SessionEvent::MessageDelta(MessageDelta {
            message_id: self.assistant_message_id.clone(),
            channel,
            text: text.to_string(),
            output_tokens: (self.completion_tokens > 0).then_some(self.completion_tokens as u32),
        })]
    }

    pub fn map(&mut self, sse: &ServerSentEvent) -> Vec<SessionEvent> {
        if self.saw_done {
            return Vec::new();
        }
        let Some(event) = anthropic_wire::decode(&sse.data) else {
            return Vec::new();
        };

        match event {
            AnthropicEvent::MessageStart(start) => {
                self.decoded_chunks += 1;
                if self.started_message {
                    // A repeated start is the same message again; its input
                    // tokens were counted the first time.
                    return Vec::new();
                }
                self.started_message = true;
                self.prompt_tokens = self.prompt_tokens.saturating_add(
                    start
                        .message
                        .usage
                        .and_then(|u| u.input_tokens)
                        .unwrap_or(0)
                        .max(0),
                );
                vec![SessionEvent::MessageStart(MessageStart {
                    message_id: self.assistant_message_id.clone(),
                    role: Role::Assistant,
                    model: Some(
                        start
                            .message
                            .model
                            .unwrap_or_else(|| self.requested_model.clone()),
                    ),
                    server: None,
                    supersedes: None,
                    access: None,
                })]
            }

            AnthropicEvent::ContentBlockStart(started) => {
                self.decoded_chunks += 1;
                if started.content_block.type_ != "tool_use" {
                    return Vec::new();
                }
                let id: ToolCallId = started
                    .content_block
                    .id
                    .unwrap_or_else(|| {
                        format!("{}-tool-{}", self.assistant_message_id.0, started.index)
                    })
                    .into();
                self.tool_ids.insert(started.index, id.clone());
                self.tool_order.push(started.index);
                vec![SessionEvent::ToolCallStart(ToolCallStart {
                    tool_call_id: id,
                    message_id: self.assistant_message_id.clone(),
                    name: started.content_block.name.unwrap_or_default(),
                    source: None,
                    access: None,
                })]
            }

            AnthropicEvent::ContentBlockDelta(delta) => {
                self.decoded_chunks += 1;
                match delta.delta.type_.as_str() {
                    "text_delta" => match delta.delta.text.as_deref().filter(|t| !t.is_empty()) {
                        Some(text) => self.text_delta(Channel::Text, text),
                        None => Vec::new(),
                    },
                    "thinking_delta" => {
                        match delta.delta.thinking.as_deref().filter(|t| !t.is_empty()) {
                            Some(thinking) => self.text_delta(Channel::Reasoning, thinking),
                            None => Vec::new(),
                        }
                    }
                    "input_json_delta" => {
                        let fragment = delta
                            .delta
                            .partial_json
                            .as_deref()
                            .filter(|f| !f.is_empty());
                        match (self.tool_ids.get(&delta.index), fragment) {
                            (Some(id), Some(fragment)) => {
                                vec![SessionEvent::ToolCallUpdate(ToolCallUpdate {
                                    tool_call_id: id.clone(),
                                    arguments_fragment: fragment.to_string(),
                                })]
                            }
                            _ => Vec::new(),
                        }
                    }
                    _ => Vec::new(),
                }
            }

            AnthropicEvent::ContentBlockStop => {
                self.decoded_chunks += 1;
                Vec::new()
            }

            AnthropicEvent::MessageDelta(message) => {
                self.decoded_chunks += 1;
                if let Some(reason) = message.delta.stop_reason {
                    self.finish_reason = Some(reason);
                }
                self.completion_tokens = self.completion_tokens.saturating_add(
                    message
                        .usage
                        .and_then(|u| u.output_tokens)
                        .unwrap_or(0)
                        .max(0),
                );
                Vec::new()
            }

            AnthropicEvent::Error(failure) => {
                self.decoded_chunks += 1;
                self.saw_error = true;
                self.saw_done = true;
                let name = failure.error.type_.unwrap_or_else(|| "unknown".to_string());
                let code = match name.as_str() {
                    "authentication_error" | "permission_error" => ErrorCode::Auth,
                    _ => ErrorCode::Server,
                };
                let (message, message_key, message_args) = match failure.error.message {
                    Some(upstream) => (
                        upstream.clone(),
                        ErrorReason::ServerSaid,
                        Some([("said".to_string(), upstream)].into_iter().collect()),
                    ),
                    None => (
                        "The cloud model reported an error.".to_string(),
                        ErrorReason::CloudModelReportedError,
                        None,
                    ),
                };
                vec![SessionEvent::Error(SessionError {
                    code,
                    message,
                    underlying: Some(format!("anthropic {name}")),
                    message_id: self.error_message_id(),
                    retry_after: None,
                    message_key: Some(message_key),
                    message_args,
                })]
            }

            AnthropicEvent::MessageStop => {
                self.saw_done = true;
                Vec::new()
            }

            AnthropicEvent::Ignored => Vec::new(),
        }
    }

    pub fn finish(&mut self, outcome: Outcome) -> Vec<SessionEvent> {
        let mut events: Vec<SessionEvent> = Vec::new();
        let tool_status = if outcome == Outcome::Completed && !self.saw_error {
            ToolCallStatus::Completed
        } else {
            ToolCallStatus::Cancelled
        };
        for index in &self.tool_order {
            if let Some(id) = self.tool_ids.get(index) {
                events.push(SessionEvent::ToolCallEnd(ToolCallEnd {
                    tool_call_id: id.clone(),
                    status: tool_status,
                    result: None,
                    parts: None,
                    model_view: None,
                }));
            }
        }
        if self.started_message {
            let total = self.prompt_tokens.saturating_add(self.completion_tokens);
            let usage = (total > 0).then_some(TokenUsage {
                prompt_tokens: Some(self.prompt_tokens),
                completion_tokens: Some(self.completion_tokens),
                total_tokens: Some(total),
            });
            events.push(SessionEvent::MessageEnd(MessageEnd {
                message_id: self.assistant_message_id.clone(),
                stop_reason: self.stop_reason(outcome),
                usage,
            }));
        }
        events.push(SessionEvent::Done);
        events
    }

    fn stop_reason(&self, outcome: Outcome) -> StopReason {
        if self.saw_error {
            return StopReason::Error;
        }
        match outcome {
            Outcome::Cancelled => StopReason::Cancelled,
            Outcome::Failed => StopReason::Error,
            Outcome::Completed => match self.finish_reason.as_deref() {
                Some("max_tokens") => StopReason::Length,
                Some("tool_use") => StopReason::ToolUse,
                _ => StopReason::Natural,
            },
        }
    }
}
