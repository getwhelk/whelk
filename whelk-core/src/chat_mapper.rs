use crate::event::*;
use crate::openai_wire::{ChatCompletionChunk, WireErrorBody, WireToolCallDelta};
use crate::sse::ServerSentEvent;
use crate::text_tool_calls::{TextPiece, TextToolCallScanner};
use std::collections::HashMap;

fn nonempty_arguments(tool_call: &WireToolCallDelta) -> Option<&str> {
    tool_call
        .function
        .as_ref()?
        .arguments
        .as_deref()
        .filter(|s| !s.is_empty())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Completed,
    Cancelled,
    Failed,
}

#[derive(Debug)]
pub struct ChatStreamMapper {
    assistant_message_id: MessageId,
    requested_model: String,
    saw_done: bool,
    decoded_chunks: u32,
    started_message: bool,
    open_tool_calls: HashMap<i64, ToolCallId>,
    tool_call_order: Vec<i64>,
    // A provider that streams tool calls with no `index` gets one minted per
    // call id, below zero so it never collides with a real index; a delta
    // with neither index nor id continues the last one minted.
    indexless_by_id: HashMap<String, i64>,
    last_indexless: Option<i64>,
    text_scanner: TextToolCallScanner,
    text_tool_calls: Vec<ToolCallId>,
    finish_reason: Option<String>,
    usage: Option<TokenUsage>,
    finished: bool,
}

impl ChatStreamMapper {
    pub fn new(assistant_message_id: MessageId, requested_model: impl Into<String>) -> Self {
        ChatStreamMapper {
            assistant_message_id,
            requested_model: requested_model.into(),
            saw_done: false,
            decoded_chunks: 0,
            started_message: false,
            open_tool_calls: HashMap::new(),
            tool_call_order: Vec::new(),
            indexless_by_id: HashMap::new(),
            last_indexless: None,
            text_scanner: TextToolCallScanner::new(),
            text_tool_calls: Vec::new(),
            finish_reason: None,
            usage: None,
            finished: false,
        }
    }

    /// The slot an index-less tool call lands in: its id's, minted the first
    /// time that id is seen, or the last minted slot when it names no id.
    fn indexless_slot(&mut self, id: Option<&str>) -> i64 {
        if let Some(id) = id.filter(|id| !id.is_empty()) {
            if let Some(slot) = self.indexless_by_id.get(id) {
                return *slot;
            }
            let slot = -(self.indexless_by_id.len() as i64) - 1;
            self.indexless_by_id.insert(id.to_string(), slot);
            self.last_indexless = Some(slot);
            return slot;
        }
        match self.last_indexless {
            Some(slot) => slot,
            None => {
                let slot = -1;
                self.last_indexless = Some(slot);
                slot
            }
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

    pub fn finish_reason(&self) -> Option<&str> {
        self.finish_reason.as_deref()
    }

    pub fn usage(&self) -> Option<&TokenUsage> {
        self.usage.as_ref()
    }

    pub fn map(&mut self, sse: &ServerSentEvent) -> Vec<SessionEvent> {
        if self.saw_done {
            return Vec::new();
        }
        if sse.data == "[DONE]" {
            self.saw_done = true;
            let pieces = self.text_scanner.finish(true);
            return self.text_pieces(pieces);
        }
        let chunk: ChatCompletionChunk = match serde_json::from_str(&sse.data) {
            Ok(chunk) => chunk,
            Err(_) => return Vec::new(),
        };
        self.decoded_chunks += 1;

        let mut events: Vec<SessionEvent> = Vec::new();
        if !self.started_message {
            self.started_message = true;
            events.push(SessionEvent::MessageStart(MessageStart {
                message_id: self.assistant_message_id.clone(),
                role: Role::Assistant,
                model: Some(
                    chunk
                        .model
                        .clone()
                        .unwrap_or_else(|| self.requested_model.clone()),
                ),
                server: None,
                supersedes: None,
                access: None,
            }));
        }
        if let Some(wire_usage) = &chunk.usage {
            self.usage = Some(wire_usage.token_usage());
        }
        if chunk.choices.is_none() {
            if let Some(message) = serde_json::from_str::<WireErrorBody>(&sse.data)
                .ok()
                .and_then(|body| body.error.message)
                .filter(|message| !message.trim().is_empty())
            {
                events.push(SessionEvent::Error(SessionError {
                    code: ErrorCode::Server,
                    message,
                    underlying: None,
                    message_id: self.error_message_id(),
                    retry_after: None,
                    message_key: Some(ErrorReason::ServerErrorStatus),
                    message_args: None,
                }));
                events.extend(self.finish(Outcome::Failed));
                self.saw_done = true;
                return events;
            }
        }
        let Some(choice) = chunk.choices.as_ref().and_then(|c| c.first()) else {
            return events;
        };

        if let Some(delta) = &choice.delta {
            if let Some(reasoning) = delta.reasoning_delta().filter(|r| !r.is_empty()) {
                events.push(SessionEvent::MessageDelta(MessageDelta {
                    message_id: self.assistant_message_id.clone(),
                    channel: Channel::Reasoning,
                    text: reasoning.to_string(),
                    output_tokens: self.live_output_tokens(),
                }));
            }
            if let Some(content) = delta.content.as_deref().filter(|c| !c.is_empty()) {
                let pieces = self.text_scanner.push(content);
                events.extend(self.text_pieces(pieces));
            }
            for tool_call in delta.tool_calls.iter().flatten() {
                let index = match tool_call.index {
                    Some(index) => index,
                    None => self.indexless_slot(tool_call.id.as_deref()),
                };
                if let Some(open_id) = self.open_tool_calls.get(&index).cloned() {
                    if let Some(fragment) = nonempty_arguments(tool_call) {
                        events.push(SessionEvent::ToolCallUpdate(ToolCallUpdate {
                            tool_call_id: open_id,
                            arguments_fragment: fragment.to_string(),
                        }));
                    }
                } else {
                    let id: ToolCallId = tool_call
                        .id
                        .clone()
                        .unwrap_or_else(|| {
                            format!("{}-tool-{}", self.assistant_message_id.0, index)
                        })
                        .into();
                    self.open_tool_calls.insert(index, id.clone());
                    self.tool_call_order.push(index);
                    events.push(SessionEvent::ToolCallStart(ToolCallStart {
                        tool_call_id: id.clone(),
                        message_id: self.assistant_message_id.clone(),
                        name: tool_call
                            .function
                            .as_ref()
                            .and_then(|f| f.name.clone())
                            .unwrap_or_default(),
                        source: None,
                        access: None,
                    }));
                    if let Some(fragment) = nonempty_arguments(tool_call) {
                        events.push(SessionEvent::ToolCallUpdate(ToolCallUpdate {
                            tool_call_id: id,
                            arguments_fragment: fragment.to_string(),
                        }));
                    }
                }
            }
        }
        if let Some(reason) = &choice.finish_reason {
            self.finish_reason = Some(reason.clone());
            let pieces = self.text_scanner.finish(true);
            events.extend(self.text_pieces(pieces));
        }
        events
    }

    fn text_pieces(&mut self, pieces: Vec<TextPiece>) -> Vec<SessionEvent> {
        let mut events = Vec::new();
        for piece in pieces {
            match piece {
                TextPiece::Text(text) => {
                    events.push(SessionEvent::MessageDelta(MessageDelta {
                        message_id: self.assistant_message_id.clone(),
                        channel: Channel::Text,
                        text,
                        output_tokens: self.live_output_tokens(),
                    }));
                }
                TextPiece::Call { name, arguments } => {
                    let id: ToolCallId = format!(
                        "{}-text-tool-{}",
                        self.assistant_message_id.0,
                        self.text_tool_calls.len()
                    )
                    .into();
                    self.text_tool_calls.push(id.clone());
                    events.push(SessionEvent::ToolCallStart(ToolCallStart {
                        tool_call_id: id.clone(),
                        message_id: self.assistant_message_id.clone(),
                        name,
                        source: None,
                        access: None,
                    }));
                    events.push(SessionEvent::ToolCallUpdate(ToolCallUpdate {
                        tool_call_id: id,
                        arguments_fragment: arguments,
                    }));
                }
            }
        }
        events
    }

    pub fn finish(&mut self, outcome: Outcome) -> Vec<SessionEvent> {
        if self.finished {
            return Vec::new();
        }
        self.finished = true;
        let pieces = self.text_scanner.finish(outcome == Outcome::Completed);
        let mut events = self.text_pieces(pieces);
        let tool_status = if outcome == Outcome::Completed {
            ToolCallStatus::Completed
        } else {
            ToolCallStatus::Cancelled
        };
        for index in &self.tool_call_order {
            if let Some(id) = self.open_tool_calls.get(index) {
                events.push(SessionEvent::ToolCallEnd(ToolCallEnd {
                    tool_call_id: id.clone(),
                    status: tool_status,
                    result: None,
                    parts: None,
                    model_view: None,
                }));
            }
        }
        for id in &self.text_tool_calls {
            events.push(SessionEvent::ToolCallEnd(ToolCallEnd {
                tool_call_id: id.clone(),
                status: tool_status,
                result: None,
                parts: None,
                model_view: None,
            }));
        }
        if self.started_message {
            events.push(SessionEvent::MessageEnd(MessageEnd {
                message_id: self.assistant_message_id.clone(),
                stop_reason: self.stop_reason(outcome),
                usage: self.usage.clone(),
            }));
        }
        events.push(SessionEvent::Done);
        events
    }

    fn live_output_tokens(&self) -> Option<u32> {
        self.usage
            .as_ref()
            .and_then(|usage| usage.completion_tokens)
            .filter(|&tokens| tokens > 0)
            .map(|tokens| tokens as u32)
    }

    fn stop_reason(&self, outcome: Outcome) -> StopReason {
        match outcome {
            Outcome::Cancelled => StopReason::Cancelled,
            Outcome::Failed => StopReason::Error,
            Outcome::Completed => match self.finish_reason.as_deref() {
                Some("length") => StopReason::Length,
                Some("tool_calls") | Some("function_call") => StopReason::ToolUse,
                _ if !self.text_tool_calls.is_empty() => StopReason::ToolUse,
                _ => StopReason::Natural,
            },
        }
    }
}

#[cfg(test)]
mod indexless_tests {
    use super::*;
    use crate::sse::ServerSentEvent;

    fn frame(data: &str) -> ServerSentEvent {
        ServerSentEvent {
            event: None,
            data: data.to_string(),
            last_event_id: None,
            retry: None,
        }
    }

    #[test]
    fn two_index_less_tool_calls_with_their_own_ids_are_two_calls() {
        let mut mapper = ChatStreamMapper::new(MessageId("m".into()), "qwen3");
        let first = r#"{"choices":[{"index":0,"delta":{"tool_calls":[{"id":"call_a","type":"function","function":{"name":"read_file","arguments":"{\"path\":\"a\"}"}}]}}]}"#;
        let second = r#"{"choices":[{"index":0,"delta":{"tool_calls":[{"id":"call_b","type":"function","function":{"name":"read_file","arguments":"{\"path\":\"b\"}"}}]}}]}"#;
        let mut starts = Vec::new();
        for data in [first, second] {
            for event in mapper.map(&frame(data)) {
                if let SessionEvent::ToolCallStart(start) = event {
                    starts.push(start.tool_call_id.0);
                }
            }
        }
        assert_eq!(starts, vec!["call_a".to_string(), "call_b".to_string()]);
    }

    #[test]
    fn an_index_less_fragment_with_no_id_continues_the_last_call() {
        let mut mapper = ChatStreamMapper::new(MessageId("m".into()), "qwen3");
        let open = r#"{"choices":[{"index":0,"delta":{"tool_calls":[{"id":"call_a","type":"function","function":{"name":"bash","arguments":"{\"comm"}}]}}]}"#;
        let more = r#"{"choices":[{"index":0,"delta":{"tool_calls":[{"function":{"arguments":"and\":\"ls\"}"}}]}}]}"#;
        let mut updates = 0;
        let mut starts = 0;
        for data in [open, more] {
            for event in mapper.map(&frame(data)) {
                match event {
                    SessionEvent::ToolCallStart(_) => starts += 1,
                    SessionEvent::ToolCallUpdate(update) => {
                        updates += 1;
                        assert_eq!(update.tool_call_id.0, "call_a");
                    }
                    _ => {}
                }
            }
        }
        assert_eq!((starts, updates), (1, 2));
    }
}
