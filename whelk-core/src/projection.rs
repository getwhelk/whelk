use crate::event::*;
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[allow(clippy::large_enum_variant)]
pub enum Segment {
    Text(String),
    Reasoning(String),
    ToolCall(ToolCallView),
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ToolCallView {
    pub id: ToolCallId,
    pub name: String,
    pub arguments: String,
    pub status: Option<ToolCallStatus>,
    pub result: Option<String>,
    #[serde(default)]
    pub parts: Vec<ToolResultPart>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_view: Option<ModelView>,
    pub source: Option<ToolSource>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub live_output: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<ChildSessionView>,
    #[serde(skip)]
    pub revision: u64,
}

pub const LIVE_OUTPUT_TAIL_BYTES: usize = 32 * 1024;

pub const LIVE_OUTPUT_SHOWN_LINES: u32 = 12;

#[uniffi::export]
pub fn live_output_tail(output: String, max_lines: u32) -> String {
    let trimmed = output.trim_end_matches(['\n', '\r']);
    let lines: Vec<&str> = trimmed.lines().collect();
    let keep = lines.len().saturating_sub(max_lines as usize);
    lines[keep..].join("\n")
}

#[uniffi::export]
pub fn live_output_shown_lines() -> u32 {
    LIVE_OUTPUT_SHOWN_LINES
}

fn keep_tail(output: &mut String, limit: usize) {
    if output.len() <= limit {
        return;
    }
    let mut cut = output.len() - limit;
    while !output.is_char_boundary(cut) {
        cut += 1;
    }
    if let Some(newline) = output[cut..].find('\n') {
        cut += newline + 1;
    }
    output.drain(..cut);
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ChildSessionView {
    pub session_id: String,
    pub prompt: String,
    #[serde(default)]
    pub tools: Vec<String>,
    pub status: Option<ToolCallStatus>,
    pub answer: Option<String>,
    #[serde(default)]
    pub waiting: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CouncilColumn {
    pub server: String,
    pub message_id: MessageId,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CouncilView {
    pub council_id: String,
    pub seats: Vec<crate::event::CouncilSeat>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chairman: Option<String>,
    #[serde(default)]
    pub opinions: Vec<CouncilColumn>,
    #[serde(default)]
    pub rankings: Vec<crate::event::CouncilRanking>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub synthesis: Option<MessageId>,
    #[serde(default)]
    pub reviewed: bool,
    #[serde(default)]
    pub done: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct TranscriptMessage {
    pub id: MessageId,
    pub role: Role,
    pub model: Option<String>,
    pub server: Option<String>,
    pub supersedes: Option<MessageId>,
    pub segments: Vec<Segment>,
    pub stop_reason: Option<StopReason>,
    pub usage: Option<TokenUsage>,
    pub error: Option<SessionError>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_delta_at_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_at_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_tokens: Option<u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mentions: Vec<ContextSnapshot>,
}

impl TranscriptMessage {
    fn new(id: MessageId, role: Role) -> Self {
        TranscriptMessage {
            id,
            role,
            model: None,
            server: None,
            supersedes: None,
            segments: Vec::new(),
            stop_reason: None,
            usage: None,
            mentions: Vec::new(),
            error: None,
            started_at_ms: None,
            first_delta_at_ms: None,
            ended_at_ms: None,
            output_tokens: None,
        }
    }

    pub fn is_streaming(&self) -> bool {
        self.stop_reason.is_none() && self.error.is_none()
    }

    pub fn text(&self) -> String {
        self.segments
            .iter()
            .filter_map(|s| match s {
                Segment::Text(t) => Some(t.as_str()),
                _ => None,
            })
            .collect()
    }

    pub fn badged_source_count(&self) -> usize {
        let mut ids = std::collections::BTreeSet::new();
        for segment in &self.segments {
            if let Segment::ToolCall(view) = segment {
                if let Some(source) = &view.source {
                    if source.badged {
                        ids.insert(source.connector_id.as_str());
                    }
                }
            }
        }
        ids.len()
    }

    pub fn reasoning_text(&self) -> String {
        self.segments
            .iter()
            .filter_map(|s| match s {
                Segment::Reasoning(t) => Some(t.as_str()),
                _ => None,
            })
            .collect()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct TranscriptBoundary {
    pub armed: bool,
    pub harness: Option<String>,
    pub host: Option<String>,
    pub workspace: Option<String>,
    pub session_id: Option<String>,
    pub seeded_from_transcript: bool,
    pub after_message_count: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case", tag = "state")]
pub enum TurnState {
    #[default]
    Idle,
    Accepted {
        #[serde(skip_serializing_if = "Option::is_none")]
        model: Option<String>,
    },
    Streaming,
    Parked,
}

impl TurnState {
    pub fn is_running(&self) -> bool {
        !matches!(self, TurnState::Idle)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case", tag = "state")]
pub enum SessionPhase {
    #[default]
    Idle,
    Accepted {
        #[serde(skip_serializing_if = "Option::is_none")]
        model: Option<String>,
    },
    Streaming,
    AwaitingApproval,
    Failed,
}

impl SessionPhase {
    pub fn is_running(&self) -> bool {
        matches!(
            self,
            SessionPhase::Accepted { .. }
                | SessionPhase::Streaming
                | SessionPhase::AwaitingApproval
        )
    }

    pub fn is_idle(&self) -> bool {
        matches!(self, SessionPhase::Idle)
    }

    pub fn is_streaming(&self) -> bool {
        matches!(self, SessionPhase::Streaming)
    }

    pub fn awaits_approval(&self) -> bool {
        matches!(self, SessionPhase::AwaitingApproval)
    }

    pub fn accepted_model(&self) -> Option<&str> {
        match self {
            SessionPhase::Accepted { model } => model.as_deref(),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct TranscriptState {
    pub messages: Vec<TranscriptMessage>,
    pub boundaries: Vec<TranscriptBoundary>,
    pub turn_error: Option<SessionError>,
    pub pending_permission: Option<PermissionRequest>,
    #[serde(default)]
    pub queued_prompts: Vec<QueuedPrompt>,
    #[serde(default)]
    pub phase: SessionPhase,
    #[serde(default)]
    pub councils: Vec<CouncilView>,
}

impl TranscriptState {
    pub fn is_streaming(&self) -> bool {
        match self.phase {
            SessionPhase::Streaming => true,
            SessionPhase::AwaitingApproval => self
                .messages
                .last()
                .is_some_and(|message| message.role == Role::Assistant),
            _ => false,
        }
    }

    pub fn turn_running(&self) -> bool {
        self.is_streaming() || matches!(self.phase, SessionPhase::Accepted { .. })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct QueuedPrompt {
    pub id: QueueId,
    pub text: String,
    pub reason: QueueReason,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub not_before: Option<i64>,
    #[serde(default)]
    pub state: crate::outbox::OutboxState,
}

impl TranscriptState {
    pub fn total_usage(&self) -> TokenUsage {
        let mut prompt = 0i64;
        let mut completion = 0i64;
        for message in &self.messages {
            if let Some(usage) = &message.usage {
                prompt = prompt.saturating_add(usage.prompt_tokens.unwrap_or(0).max(0));
                completion = completion.saturating_add(usage.completion_tokens.unwrap_or(0).max(0));
            }
        }
        TokenUsage {
            prompt_tokens: Some(prompt),
            completion_tokens: Some(completion),
            total_tokens: Some(prompt.saturating_add(completion)),
        }
    }
}

#[derive(Default)]
pub struct Folder {
    state: TranscriptState,
    turn_state: TurnState,
    index_by_message: HashMap<MessageId, usize>,
    message_by_tool_call: HashMap<ToolCallId, MessageId>,
    tool_call_by_child: HashMap<String, ToolCallId>,
    superseded: HashSet<MessageId>,
    pending_boundaries: Vec<(AgentBoundary, usize)>,
    dirty_from: Option<usize>,
    appended: Option<Appended>,
    open_council: Option<usize>,
    replayed: HashSet<MessageId>,
}

#[derive(Clone, Copy)]
struct Appended {
    index: usize,
    segments: usize,
    bytes: usize,
}

fn mark(dirty_from: &mut Option<usize>, index: usize) {
    *dirty_from = Some(dirty_from.map_or(index, |from| from.min(index)));
}

fn note_append(
    dirty_from: &mut Option<usize>,
    appended: &mut Option<Appended>,
    index: usize,
    message: &TranscriptMessage,
) {
    if dirty_from.is_some_and(|from| from <= index) {
        return;
    }
    match *appended {
        Some(open) if open.index == index => {}
        Some(open) => {
            mark(dirty_from, open.index.min(index));
            *appended = None;
        }
        None => {
            *appended = Some(Appended {
                index,
                segments: message.segments.len(),
                bytes: match message.segments.last() {
                    Some(Segment::Text(text) | Segment::Reasoning(text)) => text.len(),
                    _ => 0,
                },
            });
        }
    }
}

fn replayed_user_message(
    event: &SessionEvent,
    state: &TranscriptState,
    index_by_message: &HashMap<MessageId, usize>,
    replayed: &mut HashSet<MessageId>,
) -> bool {
    match event {
        SessionEvent::MessageStart(start) if start.role == Role::User => {
            let held = index_by_message
                .get(&start.message_id)
                .and_then(|&index| state.messages.get(index))
                .is_some_and(|message| !message.is_streaming());
            if held {
                replayed.insert(start.message_id.clone());
            }
            held
        }
        SessionEvent::MessageDelta(delta) => replayed.contains(&delta.message_id),
        SessionEvent::MessageEnd(end) => replayed.remove(&end.message_id),
        _ => false,
    }
}

impl Folder {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn apply(&mut self, events: &[SessionEvent]) {
        self.apply_timed(events.iter().map(|event| (None, event)));
    }

    pub fn apply_timed<'a>(
        &mut self,
        events: impl Iterator<Item = (Option<i64>, &'a SessionEvent)>,
    ) {
        let state = &mut self.state;
        let turn_state = &mut self.turn_state;
        let index_by_message = &mut self.index_by_message;
        let message_by_tool_call = &mut self.message_by_tool_call;
        let tool_call_by_child = &mut self.tool_call_by_child;
        let superseded = &mut self.superseded;
        let pending_boundaries = &mut self.pending_boundaries;
        let dirty_from = &mut self.dirty_from;
        let appended = &mut self.appended;
        let open_council = &mut self.open_council;
        let replayed = &mut self.replayed;

        for (at, event) in events {
            if replayed_user_message(event, state, index_by_message, replayed) {
                continue;
            }
            match event {
                SessionEvent::MessageStart(start) => {
                    if let Some(old) = &start.supersedes {
                        if let Some(&index) = index_by_message.get(old) {
                            mark(dirty_from, index);
                        }
                        superseded.insert(old.clone());
                    }
                    // A second start for a message already open (a replayed
                    // stream, a retried turn) refreshes the one bubble rather
                    // than leaving an empty orphan and moving the deltas.
                    if let Some(&index) = index_by_message.get(&start.message_id) {
                        mark(dirty_from, index);
                        let message = &mut state.messages[index];
                        message.model = start.model.clone().or(message.model.take());
                        message.server = start.server.clone().or(message.server.take());
                        message.supersedes = start.supersedes.clone().or(message.supersedes.take());
                    } else {
                        let mut message =
                            TranscriptMessage::new(start.message_id.clone(), start.role);
                        message.model = start.model.clone();
                        message.server = start.server.clone();
                        message.supersedes = start.supersedes.clone();
                        message.started_at_ms = at;
                        mark(dirty_from, state.messages.len());
                        index_by_message.insert(start.message_id.clone(), state.messages.len());
                        state.messages.push(message);
                        if start.role == Role::Assistant {
                            if let Some(council) =
                                open_council.and_then(|index| state.councils.get_mut(index))
                            {
                                if council.reviewed {
                                    if council.synthesis.is_none() {
                                        council.synthesis = Some(start.message_id.clone());
                                    }
                                } else {
                                    council.opinions.push(CouncilColumn {
                                        server: start.server.clone().unwrap_or_default(),
                                        message_id: start.message_id.clone(),
                                    });
                                }
                            }
                        }
                    }
                    if start.role == Role::Assistant {
                        *turn_state = TurnState::Streaming;
                        state.turn_error = None;
                    }
                }

                SessionEvent::MessageDelta(delta) => {
                    if let Some(&index) = index_by_message.get(&delta.message_id) {
                        if state.messages[index].role == Role::Assistant {
                            state.pending_permission = None;
                        }
                    }
                    if delta.channel == Channel::Unknown {
                        continue;
                    }
                    if let Some(&index) = index_by_message.get(&delta.message_id) {
                        // The first token, and each change to the live token
                        // count, is metadata beyond a text append. A pure
                        // append keeps the old message and streams only the
                        // new bytes, which would drop that metadata, so mark
                        // the message dirty and re-send it in full.
                        let structural = {
                            let message = &state.messages[index];
                            (at.is_some() && message.first_delta_at_ms.is_none())
                                || (delta.output_tokens.is_some()
                                    && delta.output_tokens != message.output_tokens)
                        };
                        if structural {
                            mark(dirty_from, index);
                        } else {
                            note_append(dirty_from, appended, index, &state.messages[index]);
                        }
                        let message = &mut state.messages[index];
                        if message.first_delta_at_ms.is_none() {
                            message.first_delta_at_ms = at;
                        }
                        if let Some(tokens) = delta.output_tokens {
                            message.output_tokens = Some(tokens);
                        }
                        match message.segments.last_mut() {
                            Some(Segment::Text(existing)) if delta.channel == Channel::Text => {
                                existing.push_str(&delta.text);
                            }
                            Some(Segment::Reasoning(existing))
                                if delta.channel == Channel::Reasoning =>
                            {
                                existing.push_str(&delta.text);
                            }
                            _ => message.segments.push(match delta.channel {
                                Channel::Reasoning => Segment::Reasoning(delta.text.clone()),
                                Channel::Text | Channel::Unknown => {
                                    Segment::Text(delta.text.clone())
                                }
                            }),
                        }
                    }
                }

                SessionEvent::MessageEnd(end) => {
                    if let Some(&index) = index_by_message.get(&end.message_id) {
                        mark(dirty_from, index);
                        let message = &mut state.messages[index];
                        message.stop_reason = Some(end.stop_reason);
                        message.usage = end.usage.clone();
                        message.ended_at_ms = at;
                    }
                }

                SessionEvent::ToolCallStart(start) => {
                    state.pending_permission = None;
                    message_by_tool_call
                        .insert(start.tool_call_id.clone(), start.message_id.clone());
                    if let Some(&index) = index_by_message.get(&start.message_id) {
                        mark(dirty_from, index);
                        state.messages[index]
                            .segments
                            .push(Segment::ToolCall(ToolCallView {
                                id: start.tool_call_id.clone(),
                                name: start.name.clone(),
                                arguments: String::new(),
                                status: None,
                                result: None,
                                parts: Vec::new(),
                                model_view: None,
                                source: start.source.clone(),
                                live_output: String::new(),
                                children: Vec::new(),
                                revision: 0,
                            }));
                    }
                }

                SessionEvent::ToolCallUpdate(update) => {
                    if let Some(message_id) = message_by_tool_call.get(&update.tool_call_id) {
                        if let Some(&index) = index_by_message.get(message_id) {
                            mark(dirty_from, index);
                            mutate_tool_call(
                                &update.tool_call_id,
                                &mut state.messages[index],
                                |view| {
                                    view.arguments.push_str(&update.arguments_fragment);
                                },
                            );
                        }
                    }
                }

                SessionEvent::ToolCallOutput(output) => {
                    if let Some(message_id) = message_by_tool_call.get(&output.tool_call_id) {
                        if let Some(&index) = index_by_message.get(message_id) {
                            mark(dirty_from, index);
                            mutate_tool_call(
                                &output.tool_call_id,
                                &mut state.messages[index],
                                |view| {
                                    if view.status.is_none() {
                                        view.live_output.push_str(&output.text);
                                        keep_tail(&mut view.live_output, LIVE_OUTPUT_TAIL_BYTES);
                                    }
                                },
                            );
                        }
                    }
                    if state
                        .pending_permission
                        .as_ref()
                        .and_then(|p| p.tool_call_id.as_ref())
                        == Some(&output.tool_call_id)
                    {
                        state.pending_permission = None;
                    }
                }

                SessionEvent::ToolCallEnd(end) => {
                    if let Some(message_id) = message_by_tool_call.get(&end.tool_call_id) {
                        if let Some(&index) = index_by_message.get(message_id) {
                            mark(dirty_from, index);
                            mutate_tool_call(
                                &end.tool_call_id,
                                &mut state.messages[index],
                                |view| {
                                    view.status = Some(end.status);
                                    view.result = end.result.clone();
                                    view.parts = end.parts.clone().unwrap_or_default();
                                    view.model_view = end.model_view.clone();
                                    if view.result.is_some() || !view.parts.is_empty() {
                                        view.live_output.clear();
                                    }
                                },
                            );
                        }
                    }
                    if state
                        .pending_permission
                        .as_ref()
                        .and_then(|p| p.tool_call_id.as_ref())
                        == Some(&end.tool_call_id)
                    {
                        state.pending_permission = None;
                    }
                }

                SessionEvent::ChildSessionStart(start) => {
                    tool_call_by_child.insert(start.session_id.clone(), start.tool_call_id.clone());
                    with_tool_call(
                        state,
                        index_by_message,
                        message_by_tool_call,
                        &start.tool_call_id,
                        |view| {
                            if view
                                .children
                                .iter()
                                .all(|c| c.session_id != start.session_id)
                            {
                                view.children.push(ChildSessionView {
                                    session_id: start.session_id.clone(),
                                    prompt: start.prompt.clone(),
                                    tools: start.tools.clone(),
                                    status: None,
                                    answer: None,
                                    waiting: false,
                                });
                            }
                        },
                    );
                }

                SessionEvent::ChildSessionEnd(end) => {
                    if let Some(tool_call_id) = tool_call_by_child.get(&end.session_id) {
                        with_tool_call(
                            state,
                            index_by_message,
                            message_by_tool_call,
                            tool_call_id,
                            |view| {
                                if let Some(child) = view
                                    .children
                                    .iter_mut()
                                    .find(|c| c.session_id == end.session_id)
                                {
                                    child.status = Some(end.status);
                                    child.answer = end.answer.clone();
                                    child.waiting = false;
                                }
                            },
                        );
                    }
                }

                SessionEvent::ChildSessionWaiting(waiting) => {
                    if let Some(tool_call_id) = tool_call_by_child.get(&waiting.session_id) {
                        with_tool_call(
                            state,
                            index_by_message,
                            message_by_tool_call,
                            tool_call_id,
                            |view| {
                                if let Some(child) = view
                                    .children
                                    .iter_mut()
                                    .find(|c| c.session_id == waiting.session_id)
                                {
                                    child.waiting = waiting.waiting;
                                }
                            },
                        );
                    }
                }

                SessionEvent::PermissionRequest(request) => {
                    state.pending_permission = Some(request.clone());
                }

                SessionEvent::PermissionResolved(resolved) => {
                    if state
                        .pending_permission
                        .as_ref()
                        .is_some_and(|p| p.request_id == resolved.request_id)
                    {
                        state.pending_permission = None;
                    }
                }

                SessionEvent::Error(error) => {
                    if let Some(message_id) = &error.message_id {
                        if let Some(&index) = index_by_message.get(message_id) {
                            mark(dirty_from, index);
                            state.messages[index].error = Some(error.clone());
                        }
                    } else {
                        state.turn_error = Some(error.clone());
                    }
                }

                SessionEvent::Done => {
                    state.pending_permission = None;
                    *turn_state = TurnState::Idle;
                }

                SessionEvent::TurnAccepted(accepted) => {
                    if *turn_state == TurnState::Idle {
                        *turn_state = TurnState::Accepted {
                            model: accepted.model.clone(),
                        };
                    }
                }

                SessionEvent::AgentBoundary(boundary) => {
                    pending_boundaries.push((boundary.clone(), state.messages.len()));
                }

                SessionEvent::PromptQueued(queued) => {
                    state.queued_prompts.push(QueuedPrompt {
                        id: queued.queue_id.clone(),
                        text: queued.text.clone(),
                        reason: queued.reason,
                        not_before: queued.not_before,
                        state: crate::outbox::OutboxState::Queued,
                    });
                }

                SessionEvent::PromptDequeued(dequeued) => {
                    crate::outbox::settle(&mut state.queued_prompts, dequeued);
                }

                SessionEvent::ContextSnapshot(snapshot) => {
                    if let Some(&index) = index_by_message.get(&snapshot.message_id) {
                        mark(dirty_from, index);
                        state.messages[index].mentions.push(snapshot.clone());
                    }
                }

                SessionEvent::Verdict(_)
                | SessionEvent::CardEdit(_)
                | SessionEvent::HunkReverted(_) => {}

                SessionEvent::CouncilStart(start) => {
                    *open_council = Some(state.councils.len());
                    state.councils.push(CouncilView {
                        council_id: start.council_id.clone(),
                        seats: start.seats.clone(),
                        chairman: start.chairman.clone(),
                        opinions: Vec::new(),
                        rankings: Vec::new(),
                        synthesis: None,
                        reviewed: false,
                        done: false,
                    });
                }

                SessionEvent::CouncilReview(review) => {
                    if let Some(council) = state
                        .councils
                        .iter_mut()
                        .find(|council| council.council_id == review.council_id)
                    {
                        council.rankings = review.rankings.clone();
                        council.reviewed = true;
                    }
                }

                SessionEvent::CouncilEnd(end) => {
                    if let Some(council) = state
                        .councils
                        .iter_mut()
                        .find(|council| council.council_id == end.council_id)
                    {
                        council.done = true;
                    }
                    *open_council = None;
                }

                SessionEvent::Unrecognized(_) => {}
            }
        }
    }

    pub fn finish(&self) -> TranscriptState {
        let mut state = self.state.clone();
        if !self.superseded.is_empty() {
            state.messages.retain(|m| !self.superseded.contains(&m.id));
        }
        state.boundaries = self.finished_boundaries();
        let pending = self.effective_pending_permission();
        state.phase = self.finished_phase(pending.is_some());
        state.pending_permission = pending;
        state
    }

    fn finished_phase(&self, has_pending: bool) -> SessionPhase {
        if has_pending {
            return SessionPhase::AwaitingApproval;
        }
        let running = self.turn_state.is_running();
        if self.state.turn_error.is_some() && !running {
            return SessionPhase::Failed;
        }
        match &self.turn_state {
            TurnState::Idle => SessionPhase::Idle,
            TurnState::Accepted { model } => SessionPhase::Accepted {
                model: model.clone(),
            },
            TurnState::Streaming | TurnState::Parked => SessionPhase::Streaming,
        }
    }

    fn effective_pending_permission(&self) -> Option<PermissionRequest> {
        let pending = self.state.pending_permission.as_ref()?;
        let Some(tool_call_id) = pending.tool_call_id.as_ref() else {
            return Some(pending.clone());
        };
        let stale = self
            .message_by_tool_call
            .get(tool_call_id)
            .and_then(|message_id| self.index_by_message.get(message_id))
            .is_some_and(|&index| {
                let message = &self.state.messages[index];
                let turn_stopped = matches!(
                    message.stop_reason,
                    Some(StopReason::Cancelled) | Some(StopReason::Error)
                );
                let call_terminal = message.segments.iter().any(|segment| {
                    matches!(
                        segment,
                        Segment::ToolCall(view)
                            if &view.id == tool_call_id
                                && matches!(
                                    view.status,
                                    Some(ToolCallStatus::Cancelled) | Some(ToolCallStatus::Failed)
                                )
                    )
                });
                turn_stopped || call_terminal
            });
        (!stale).then(|| pending.clone())
    }

    pub fn take_patch(&mut self) -> TranscriptPatch {
        let dirty = self.dirty_from.take().unwrap_or(self.state.messages.len());
        let keep_messages = self.visible_before(dirty);
        let append = self
            .appended
            .take()
            .filter(|open| open.index < dirty)
            .filter(|open| {
                !self
                    .superseded
                    .contains(&self.state.messages[open.index].id)
            })
            .map(|open| self.segment_append(open));
        let messages = self.state.messages[dirty..]
            .iter()
            .filter(|m| !self.superseded.contains(&m.id))
            .cloned()
            .collect();
        let pending = self.effective_pending_permission();
        let phase = self.finished_phase(pending.is_some());
        TranscriptPatch {
            keep_messages,
            append,
            state: TranscriptState {
                messages,
                boundaries: self.finished_boundaries(),
                turn_error: self.state.turn_error.clone(),
                pending_permission: pending,
                queued_prompts: self.state.queued_prompts.clone(),
                phase,
                councils: self.state.councils.clone(),
            },
        }
    }

    fn visible_before(&self, index: usize) -> usize {
        let hidden = self
            .superseded
            .iter()
            .filter_map(|id| self.index_by_message.get(id))
            .filter(|&&at| at < index)
            .count();
        index - hidden
    }

    fn segment_append(&self, open: Appended) -> SegmentAppend {
        let segments = &self.state.messages[open.index].segments;
        let grown = open
            .segments
            .checked_sub(1)
            .and_then(|last| match &segments[last] {
                Segment::Text(text) | Segment::Reasoning(text) => {
                    Some(text[open.bytes..].to_string())
                }
                Segment::ToolCall(_) => None,
            });
        SegmentAppend {
            message: self.visible_before(open.index),
            extend: grown.unwrap_or_default(),
            segments: segments[open.segments..].to_vec(),
        }
    }

    fn finished_boundaries(&self) -> Vec<TranscriptBoundary> {
        self.pending_boundaries
            .iter()
            .map(|(b, raw_count)| TranscriptBoundary {
                armed: b.armed,
                harness: b.harness.clone(),
                host: b.host.clone(),
                workspace: b.workspace.clone(),
                session_id: b.session_id.clone(),
                seeded_from_transcript: b.seeded_from_transcript,
                after_message_count: self.visible_before(*raw_count) as u64,
            })
            .collect()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TranscriptPatch {
    pub keep_messages: usize,
    pub append: Option<SegmentAppend>,
    pub state: TranscriptState,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SegmentAppend {
    pub message: usize,
    pub extend: String,
    pub segments: Vec<Segment>,
}

impl SegmentAppend {
    pub fn apply_to(self, message: &mut TranscriptMessage) {
        if !self.extend.is_empty() {
            if let Some(Segment::Text(text) | Segment::Reasoning(text)) =
                message.segments.last_mut()
            {
                text.push_str(&self.extend);
            }
        }
        message.segments.extend(self.segments);
    }
}

impl TranscriptPatch {
    pub fn apply_to(self, target: &mut TranscriptState) {
        let mut next = self.state;
        let mut messages = std::mem::take(&mut target.messages);
        messages.truncate(self.keep_messages);
        if let Some(append) = self.append {
            if let Some(message) = messages.get_mut(append.message) {
                append.apply_to(message);
            }
        }
        messages.append(&mut next.messages);
        next.messages = messages;
        *target = next;
    }
}

pub fn reduce(events: &[SessionEvent]) -> TranscriptState {
    let mut folder = Folder::new();
    folder.apply(events);
    folder.finish()
}

fn with_tool_call(
    state: &mut TranscriptState,
    index_by_message: &HashMap<MessageId, usize>,
    message_by_tool_call: &HashMap<ToolCallId, MessageId>,
    id: &ToolCallId,
    mutate: impl FnOnce(&mut ToolCallView),
) {
    let Some(&index) = message_by_tool_call
        .get(id)
        .and_then(|message_id| index_by_message.get(message_id))
    else {
        return;
    };
    mutate_tool_call(id, &mut state.messages[index], mutate);
}

fn mutate_tool_call(
    id: &ToolCallId,
    message: &mut TranscriptMessage,
    mutate: impl FnOnce(&mut ToolCallView),
) {
    for segment in &mut message.segments {
        if let Segment::ToolCall(view) = segment {
            if &view.id == id {
                mutate(view);
                view.revision += 1;
                return;
            }
        }
    }
}

#[derive(Default, uniffi::Object)]
pub struct TranscriptFolder {
    inner: std::sync::Mutex<Folder>,
}

#[uniffi::export]
impl TranscriptFolder {
    #[uniffi::constructor]
    pub fn new() -> Self {
        Self {
            inner: std::sync::Mutex::new(Folder::new()),
        }
    }

    pub fn apply(&self, events: Vec<TimedEvent>) -> Option<FoldPatch> {
        let parsed = parse_timed(&events)?;
        let mut folder = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        folder.apply_timed(parsed.iter().map(|(at, event)| (*at, event)));
        let patch = folder.take_patch();
        let append_json = match &patch.append {
            Some(append) => Some(serde_json::to_string(append).ok()?),
            None => None,
        };
        Some(FoldPatch {
            keep_messages: patch.keep_messages as u64,
            append_json,
            state_json: serde_json::to_string(&patch.state).ok()?,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FoldPatch {
    pub keep_messages: u64,
    pub append_json: Option<String>,
    pub state_json: String,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct TimedEvent {
    pub timestamp_ms: Option<i64>,
    pub event_json: String,
}

fn parse_timed(events: &[TimedEvent]) -> Option<Vec<(Option<i64>, SessionEvent)>> {
    let mut parsed = Vec::with_capacity(events.len());
    for row in events {
        match serde_json::from_str(&row.event_json) {
            Ok(event) => parsed.push((row.timestamp_ms, event)),
            Err(_) => return None,
        }
    }
    Some(parsed)
}

#[uniffi::export]
pub fn fold_event_log(events: Vec<TimedEvent>) -> String {
    let Some(parsed) = parse_timed(&events) else {
        return String::new();
    };
    let mut folder = Folder::new();
    folder.apply_timed(parsed.iter().map(|(at, event)| (*at, event)));
    serde_json::to_string(&folder.finish()).unwrap_or_default()
}

pub fn fold_state(events: Vec<TimedEvent>) -> Option<TranscriptState> {
    let parsed = parse_timed(&events)?;
    let mut folder = Folder::new();
    folder.apply_timed(parsed.iter().map(|(at, event)| (*at, event)));
    Some(folder.finish())
}

#[cfg(test)]
mod mention_fold_tests {
    use super::*;
    use crate::event::{
        ContextSnapshot, MessageId, MessageStart, Role, SessionEvent, SnapshotFile, SnapshotLimit,
    };

    fn snapshot(message: &str, mention: &str) -> SessionEvent {
        SessionEvent::ContextSnapshot(ContextSnapshot {
            message_id: MessageId(message.to_string()),
            mention: mention.to_string(),
            root: None,
            text: format!("the text of {mention}"),
            files: vec![SnapshotFile {
                path: format!("{mention}/a.rs"),
                bytes: 10,
                truncated: false,
            }],
            limit: SnapshotLimit::None,
            access: None,
        })
    }

    fn user(id: &str) -> SessionEvent {
        SessionEvent::MessageStart(MessageStart {
            message_id: MessageId(id.to_string()),
            role: Role::User,
            model: None,
            server: None,
            supersedes: None,
            access: None,
        })
    }

    fn fold(events: Vec<SessionEvent>) -> TranscriptState {
        let mut folder = Folder::new();
        folder.apply(&events);
        folder.finish()
    }

    #[test]
    fn a_mention_lands_on_the_turn_it_was_injected_into() {
        let state = fold(vec![user("m1"), snapshot("m1", "docs")]);

        assert_eq!(
            state.messages.len(),
            1,
            "a mention is not a turn of its own"
        );
        assert_eq!(state.messages[0].mentions.len(), 1);
        assert_eq!(state.messages[0].mentions[0].mention, "docs");
    }

    #[test]
    fn several_mentions_on_one_turn_keep_the_order_they_were_injected_in() {
        let state = fold(vec![
            user("m1"),
            snapshot("m1", "docs"),
            snapshot("m1", "src"),
        ]);

        let mentioned: Vec<&str> = state.messages[0]
            .mentions
            .iter()
            .map(|m| m.mention.as_str())
            .collect();
        assert_eq!(mentioned, vec!["docs", "src"]);
    }

    #[test]
    fn a_re_mention_is_a_second_snapshot_and_never_a_replacement() {
        let first = snapshot("m1", "docs");
        let mut second = match snapshot("m1", "docs") {
            SessionEvent::ContextSnapshot(s) => s,
            _ => unreachable!(),
        };
        second.text = "the text after the edit".to_string();

        let state = fold(vec![
            user("m1"),
            first,
            SessionEvent::ContextSnapshot(second),
        ]);

        assert_eq!(state.messages[0].mentions.len(), 2);
        assert_eq!(state.messages[0].mentions[0].text, "the text of docs");
        assert_eq!(
            state.messages[0].mentions[1].text,
            "the text after the edit"
        );
    }

    #[test]
    fn a_mention_whose_turn_is_not_in_this_log_is_dropped_rather_than_rendered_loose() {
        let state = fold(vec![user("m1"), snapshot("m2", "docs")]);

        assert_eq!(state.messages.len(), 1);
        assert!(state.messages[0].mentions.is_empty());
    }

    #[test]
    fn a_turn_with_no_mention_carries_none_rather_than_an_absent_field() {
        let state = fold(vec![user("m1")]);

        assert!(state.messages[0].mentions.is_empty());
        let json = serde_json::to_string(&state).expect("encodes");
        assert!(
            !json.contains("mentions"),
            "an empty list is omitted, so a reader that does not know the field is unaffected"
        );
    }
}

#[cfg(test)]
mod tool_call_revision_tests {
    use super::*;
    use crate::event::{
        MessageId, MessageStart, Role, SessionEvent, ToolCallEnd, ToolCallId, ToolCallOutput,
        ToolCallStart, ToolCallStatus, ToolCallUpdate,
    };

    fn output(text: &str) -> SessionEvent {
        SessionEvent::ToolCallOutput(ToolCallOutput {
            tool_call_id: ToolCallId::from("t1"),
            text: text.to_string(),
        })
    }

    fn assistant(id: &str) -> SessionEvent {
        SessionEvent::MessageStart(MessageStart {
            message_id: MessageId(id.to_string()),
            role: Role::Assistant,
            model: None,
            server: None,
            supersedes: None,
            access: None,
        })
    }

    fn start() -> SessionEvent {
        SessionEvent::ToolCallStart(ToolCallStart {
            tool_call_id: ToolCallId::from("t1"),
            message_id: MessageId("m1".to_string()),
            name: "bash".to_string(),
            source: None,
            access: None,
        })
    }

    fn update(fragment: &str) -> SessionEvent {
        SessionEvent::ToolCallUpdate(ToolCallUpdate {
            tool_call_id: ToolCallId::from("t1"),
            arguments_fragment: fragment.to_string(),
        })
    }

    fn end() -> SessionEvent {
        SessionEvent::ToolCallEnd(ToolCallEnd {
            tool_call_id: ToolCallId::from("t1"),
            status: ToolCallStatus::Completed,
            result: Some("ok".to_string()),
            parts: None,
            model_view: None,
        })
    }

    fn only_call(state: &TranscriptState) -> ToolCallView {
        state
            .messages
            .iter()
            .flat_map(|m| &m.segments)
            .find_map(|s| match s {
                Segment::ToolCall(c) => Some(c.clone()),
                _ => None,
            })
            .expect("a tool call")
    }

    fn folded(events: &[SessionEvent]) -> TranscriptState {
        let mut folder = Folder::new();
        folder.apply(events);
        folder.finish()
    }

    #[test]
    fn the_revision_counts_content_mutations_and_is_deterministic() {
        let events = vec![
            assistant("m1"),
            start(),
            update("{\"cmd\":"),
            update("\"ls\"}"),
            end(),
        ];
        assert_eq!(only_call(&folded(&events)).revision, 3);
        assert_eq!(only_call(&folded(&events)).revision, 3);
    }

    #[test]
    fn a_later_update_bumps_the_revision() {
        let base = vec![assistant("m1"), start(), update("a")];
        let before = only_call(&folded(&base)).revision;
        let mut more = base.clone();
        more.push(update("b"));
        assert!(only_call(&folded(&more)).revision > before);
    }

    #[test]
    fn a_running_call_shows_its_output_as_it_arrives() {
        let events = vec![
            assistant("m1"),
            start(),
            output("Compiling whelk-core\n"),
            output("Finished\n"),
        ];
        let call = only_call(&folded(&events));
        assert_eq!(call.live_output, "Compiling whelk-core\nFinished\n");
        assert_eq!(call.status, None);
        assert_eq!(call.revision, 2);
    }

    #[test]
    fn the_result_replaces_the_live_output_when_the_call_ends() {
        let events = vec![assistant("m1"), start(), output("partial\n"), end()];
        let call = only_call(&folded(&events));
        assert!(call.live_output.is_empty());
        assert_eq!(call.result.as_deref(), Some("ok"));
        let json = serde_json::to_string(&folded(&events)).expect("json");
        assert!(!json.contains("live_output"), "an empty field is omitted");
    }

    #[test]
    fn an_end_with_no_result_keeps_the_output_it_streamed() {
        let bare_end = SessionEvent::ToolCallEnd(ToolCallEnd {
            tool_call_id: ToolCallId::from("t1"),
            status: ToolCallStatus::Completed,
            result: None,
            parts: None,
            model_view: None,
        });
        let events = vec![assistant("m1"), start(), output("only copy\n"), bare_end];
        assert_eq!(only_call(&folded(&events)).live_output, "only copy\n");
    }

    #[test]
    fn output_after_the_end_is_ignored() {
        let events = vec![assistant("m1"), start(), end(), output("late\n")];
        assert!(only_call(&folded(&events)).live_output.is_empty());
    }

    #[test]
    fn the_live_output_keeps_only_its_tail_from_a_line_start() {
        let line = format!("{}\n", "x".repeat(99));
        let mut events = vec![assistant("m1"), start()];
        for _ in 0..(LIVE_OUTPUT_TAIL_BYTES / line.len() + 50) {
            events.push(output(&line));
        }
        events.push(output("last line\n"));
        let live = only_call(&folded(&events)).live_output;
        assert!(live.len() <= LIVE_OUTPUT_TAIL_BYTES);
        assert!(live.ends_with("last line\n"));
        assert!(live.starts_with('x') && live.lines().all(|l| l.len() == 99 || l == "last line"));
    }

    #[test]
    fn a_client_shows_the_last_lines_of_the_live_output() {
        let output = (1..=20).map(|i| format!("line {i}\n")).collect::<String>();
        assert_eq!(live_output_tail(output, 3), "line 18\nline 19\nline 20");
        assert_eq!(live_output_tail("only\r\n".to_string(), 12), "only");
        assert_eq!(live_output_tail(String::new(), 12), "");
    }

    #[test]
    fn the_revision_stays_out_of_the_wire_json() {
        let events = vec![assistant("m1"), start(), end()];
        let json = serde_json::to_string(&folded(&events)).expect("json");
        assert!(!json.contains("revision"));
    }

    fn child_start(session_id: &str) -> SessionEvent {
        SessionEvent::ChildSessionStart(crate::event::ChildSessionStart {
            tool_call_id: ToolCallId::from("t1"),
            session_id: session_id.to_string(),
            prompt: format!("audit {session_id}"),
            tools: vec!["read_file".to_string()],
        })
    }

    fn child_end(session_id: &str, status: ToolCallStatus) -> SessionEvent {
        SessionEvent::ChildSessionEnd(crate::event::ChildSessionEnd {
            session_id: session_id.to_string(),
            status,
            answer: Some(format!("{session_id} found nothing")),
        })
    }

    #[test]
    fn child_sessions_nest_under_the_call_that_started_them_in_start_order() {
        let live = folded(&[assistant("m1"), start(), child_start("a"), child_start("b")]);
        let children = only_call(&live).children;
        assert_eq!(children.len(), 2);
        assert!(children.iter().all(|c| c.status.is_none()));

        let done = folded(&[
            assistant("m1"),
            start(),
            child_start("a"),
            child_start("b"),
            child_end("b", ToolCallStatus::Completed),
            child_end("a", ToolCallStatus::Cancelled),
            end(),
        ]);
        let children = only_call(&done).children;
        assert_eq!(
            children
                .iter()
                .map(|c| (c.session_id.as_str(), c.status))
                .collect::<Vec<_>>(),
            [
                ("a", Some(ToolCallStatus::Cancelled)),
                ("b", Some(ToolCallStatus::Completed))
            ]
        );
        assert_eq!(children[1].answer.as_deref(), Some("b found nothing"));
    }

    #[test]
    fn a_child_end_with_no_start_in_this_log_changes_nothing() {
        let events = [
            assistant("m1"),
            start(),
            child_end("x", ToolCallStatus::Failed),
        ];
        assert!(only_call(&folded(&events)).children.is_empty());
    }

    #[test]
    fn a_call_with_no_children_keeps_them_out_of_the_wire_json() {
        let json = serde_json::to_string(&folded(&[assistant("m1"), start(), end()])).unwrap();
        assert!(!json.contains("children"));
    }
}

#[cfg(test)]
mod phase_tests {
    use super::*;

    fn ev(json: &str) -> SessionEvent {
        serde_json::from_str(json).expect("event decodes")
    }

    fn assistant() -> SessionEvent {
        ev(r#"{"type":"message_start","message_id":"a1","role":"assistant"}"#)
    }

    fn phase(events: &[SessionEvent]) -> SessionPhase {
        reduce(events).phase
    }

    #[test]
    fn a_fresh_log_is_idle() {
        assert_eq!(phase(&[]), SessionPhase::Idle);
    }

    #[test]
    fn an_accepted_turn_names_its_model() {
        assert_eq!(
            phase(&[ev(r#"{"type":"turn_accepted","model":"qwen"}"#)]),
            SessionPhase::Accepted {
                model: Some("qwen".into())
            }
        );
    }

    #[test]
    fn an_open_assistant_message_is_streaming() {
        assert_eq!(phase(&[assistant()]), SessionPhase::Streaming);
    }

    #[test]
    fn a_pending_permission_awaits_approval() {
        let events = [
            assistant(),
            ev(r#"{"type":"tool_call_start","message_id":"a1","tool_call_id":"t1","name":"bash"}"#),
            ev(
                r#"{"type":"permission_request","request_id":"p1","tool_call_id":"t1","title":"Allow bash?","options":[{"id":"once","label":"Once","kind":"allow"}]}"#,
            ),
        ];
        assert_eq!(phase(&events), SessionPhase::AwaitingApproval);
        assert!(
            phase(&events).is_running(),
            "a parked turn is still running"
        );
    }

    #[test]
    fn done_returns_to_idle() {
        let events = [
            assistant(),
            ev(r#"{"type":"message_end","message_id":"a1","stop_reason":"natural"}"#),
            SessionEvent::Done,
        ];
        assert_eq!(phase(&events), SessionPhase::Idle);
    }

    #[test]
    fn a_turn_level_error_on_a_finished_turn_is_failed() {
        let events = [
            assistant(),
            SessionEvent::Done,
            ev(r#"{"type":"error","code":"network","message":"lost"}"#),
        ];
        assert_eq!(phase(&events), SessionPhase::Failed);
        assert!(!phase(&events).is_running());
    }

    #[test]
    fn idle_is_exactly_the_old_four_term_predicate() {
        let logs: [Vec<SessionEvent>; 5] = [
            vec![],
            vec![ev(r#"{"type":"turn_accepted","model":"q"}"#)],
            vec![assistant()],
            vec![assistant(), SessionEvent::Done],
            vec![
                assistant(),
                ev(
                    r#"{"type":"tool_call_start","message_id":"a1","tool_call_id":"t1","name":"bash"}"#,
                ),
                ev(
                    r#"{"type":"permission_request","request_id":"p1","tool_call_id":"t1","title":"Allow?","options":[{"id":"once","label":"Once","kind":"allow"}]}"#,
                ),
            ],
        ];
        for log in logs {
            let state = reduce(&log);
            let old_idle = !state.is_streaming()
                && !state.phase.is_running()
                && state.turn_error.is_none()
                && state.pending_permission.is_none();
            assert_eq!(
                state.phase.is_idle(),
                old_idle,
                "phase.is_idle must equal the old turnIdle predicate for {log:?}"
            );
        }
    }
}

#[cfg(test)]
mod patch_equivalence_tests {
    use super::*;

    fn event(json: &str) -> SessionEvent {
        serde_json::from_str(json).expect("event decodes")
    }

    fn start(id: &str, role: Role, supersedes: Option<&str>) -> SessionEvent {
        let role = if role == Role::User {
            "user"
        } else {
            "assistant"
        };
        let supersedes =
            supersedes.map_or(String::new(), |old| format!(r#","supersedes":"{old}""#));
        event(&format!(
            r#"{{"type":"message_start","message_id":"{id}","role":"{role}"{supersedes}}}"#
        ))
    }

    fn delta(id: &str, text: &str) -> SessionEvent {
        event(&format!(
            r#"{{"type":"message_delta","message_id":"{id}","channel":"text","text":"{text}"}}"#
        ))
    }

    fn thought(id: &str, text: &str) -> SessionEvent {
        event(&format!(
            r#"{{"type":"message_delta","message_id":"{id}","channel":"reasoning","text":"{text}"}}"#
        ))
    }

    fn end(id: &str) -> SessionEvent {
        event(&format!(
            r#"{{"type":"message_end","message_id":"{id}","stop_reason":"natural"}}"#
        ))
    }

    fn tool_start(message: &str, call: &str) -> SessionEvent {
        event(&format!(
            r#"{{"type":"tool_call_start","message_id":"{message}","tool_call_id":"{call}","name":"bash"}}"#
        ))
    }

    fn tool_end(call: &str) -> SessionEvent {
        event(&format!(
            r#"{{"type":"tool_call_end","tool_call_id":"{call}","status":"completed","result":"done"}}"#
        ))
    }

    fn tool_output(call: &str) -> SessionEvent {
        event(&format!(
            r#"{{"type":"tool_call_output","tool_call_id":"{call}","text":"line\n"}}"#
        ))
    }

    #[test]
    fn a_prompt_the_server_logs_again_shows_once() {
        let state = reduce(&[
            start("u1", Role::User, None),
            delta("u1", "fix the build"),
            end("u1"),
            start("u1", Role::User, None),
            delta("u1", "fix the build"),
            end("u1"),
            start("a1", Role::Assistant, None),
            delta("a1", "done"),
            end("a1"),
        ]);
        assert_eq!(state.messages.len(), 2);
        assert_eq!(state.messages[0].text(), "fix the build");
        assert_eq!(state.messages[1].text(), "done");
    }

    #[test]
    fn a_prompt_seen_only_from_the_server_shows() {
        let state = reduce(&[
            start("u1", Role::User, None),
            delta("u1", "fix the build"),
            end("u1"),
            start("a1", Role::Assistant, None),
            delta("a1", "done"),
            end("a1"),
        ]);
        assert_eq!(state.messages[0].role, Role::User);
        assert_eq!(state.messages[0].text(), "fix the build");
    }

    #[test]
    fn a_repeated_assistant_start_still_streams_its_deltas() {
        let state = reduce(&[
            start("a1", Role::Assistant, None),
            delta("a1", "one "),
            end("a1"),
            start("a1", Role::Assistant, None),
            delta("a1", "two"),
        ]);
        assert_eq!(state.messages.len(), 1);
        assert_eq!(state.messages[0].text(), "one two");
    }

    fn permission(call: &str) -> SessionEvent {
        event(&format!(
            r#"{{"type":"permission_request","request_id":"p-{call}","tool_call_id":"{call}","title":"Allow bash?","options":[{{"id":"once","label":"Allow once","kind":"allow"}}]}}"#
        ))
    }

    fn boundary() -> SessionEvent {
        event(
            r#"{"type":"agent_boundary","armed":true,"harness":"whelk","seeded_from_transcript":false}"#,
        )
    }

    fn message_error(id: &str) -> SessionEvent {
        event(&format!(
            r#"{{"type":"error","code":"network","message":"lost","message_id":"{id}"}}"#
        ))
    }

    fn long_log() -> Vec<SessionEvent> {
        let mut log = vec![boundary()];
        for turn in 0..6 {
            let user = format!("u{turn}");
            let reply = format!("a{turn}");
            log.extend([
                start(&user, Role::User, None),
                delta(&user, "ask"),
                end(&user),
            ]);
            log.extend([
                start(&reply, Role::Assistant, None),
                thought(&reply, "first "),
                thought(&reply, "think"),
                delta(&reply, "one "),
            ]);
            if turn % 2 == 1 {
                let call = format!("t{turn}");
                log.extend([
                    tool_start(&reply, &call),
                    permission(&call),
                    tool_output(&call),
                    tool_output(&call),
                    tool_end(&call),
                ]);
            }
            if turn == 2 {
                let retry = format!("r{turn}");
                log.extend([
                    start(&retry, Role::Assistant, Some(&reply)),
                    delta(&retry, "again"),
                    end(&retry),
                ]);
            }
            if turn == 4 {
                log.extend([start("early", Role::Assistant, Some("late")), boundary()]);
                log.extend([start("late", Role::Assistant, None), message_error(&reply)]);
            }
            log.extend([delta(&reply, "two"), end(&reply), SessionEvent::Done]);
        }
        log
    }

    #[test]
    fn every_patch_applied_in_order_equals_a_full_fold_at_every_prefix() {
        let log = long_log();
        let mut folder = Folder::new();
        let mut held = TranscriptState::default();
        for (i, event) in log.iter().enumerate() {
            folder.apply(std::slice::from_ref(event));
            folder.take_patch().apply_to(&mut held);
            assert_eq!(held, reduce(&log[..=i]), "prefix of {} events", i + 1);
        }
    }

    #[test]
    fn a_patch_over_any_batch_split_equals_a_full_fold() {
        let log = long_log();
        for size in 2..6 {
            let mut folder = Folder::new();
            let mut held = TranscriptState::default();
            for (n, batch) in log.chunks(size).enumerate() {
                folder.apply(batch);
                folder.take_patch().apply_to(&mut held);
                let through = ((n + 1) * size).min(log.len());
                assert_eq!(held, reduce(&log[..through]), "batch {n} of size {size}");
            }
        }
    }

    #[test]
    fn a_streamed_delta_patches_only_the_live_message() {
        let mut folder = Folder::new();
        folder.apply(&[
            start("u1", Role::User, None),
            end("u1"),
            start("a1", Role::Assistant, None),
        ]);
        folder.take_patch();
        folder.apply(&[delta("a1", "tok")]);
        let first = folder.take_patch();
        assert_eq!(first.keep_messages, 2);
        assert!(
            first.state.messages.is_empty(),
            "a delta resends no message"
        );
        assert_eq!(
            first.append,
            Some(SegmentAppend {
                message: 1,
                extend: String::new(),
                segments: vec![Segment::Text("tok".to_string())],
            })
        );

        folder.apply(&[delta("a1", "en"), delta("a1", "s")]);
        let second = folder.take_patch();
        assert!(second.state.messages.is_empty());
        assert_eq!(
            second.append,
            Some(SegmentAppend {
                message: 1,
                extend: "ens".to_string(),
                segments: Vec::new(),
            }),
            "a later patch carries only the text since the last one"
        );
    }

    #[test]
    fn a_structural_change_resends_the_whole_message() {
        let mut folder = Folder::new();
        folder.apply(&[start("a1", Role::Assistant, None), delta("a1", "tok")]);
        folder.take_patch();
        folder.apply(&[delta("a1", "en"), end("a1")]);
        let patch = folder.take_patch();
        assert_eq!(patch.append, None);
        assert_eq!(patch.keep_messages, 0);
        assert_eq!(patch.state.messages[0].text(), "token");
    }

    #[test]
    fn live_output_patches_the_message_that_runs_the_command() {
        let mut folder = Folder::new();
        folder.apply(&[
            start("u1", Role::User, None),
            end("u1"),
            start("a1", Role::Assistant, None),
            tool_start("a1", "t1"),
        ]);
        folder.take_patch();
        folder.apply(&[tool_output("t1")]);
        let patch = folder.take_patch();
        assert_eq!(patch.keep_messages, 1);
        assert_eq!(patch.state.messages.len(), 1);
    }

    #[test]
    fn live_output_on_the_asked_call_clears_the_answered_card() {
        let log = [
            start("a1", Role::Assistant, None),
            tool_start("a1", "t1"),
            permission("t1"),
        ];
        assert!(reduce(&log).pending_permission.is_some());
        let mut running = log.to_vec();
        running.push(tool_output("t1"));
        assert!(reduce(&running).pending_permission.is_none());
    }

    fn tool_cancelled(call: &str) -> SessionEvent {
        event(&format!(
            r#"{{"type":"tool_call_end","tool_call_id":"{call}","status":"cancelled"}}"#
        ))
    }

    fn message_cancelled(id: &str) -> SessionEvent {
        event(&format!(
            r#"{{"type":"message_end","message_id":"{id}","stop_reason":"cancelled"}}"#
        ))
    }

    #[test]
    fn a_cancelled_call_drops_its_pending_approval() {
        let log = [
            start("a1", Role::Assistant, None),
            tool_start("a1", "t1"),
            permission("t1"),
        ];
        assert!(reduce(&log).pending_permission.is_some());
        let mut cancelled = log.to_vec();
        cancelled.push(tool_cancelled("t1"));
        let state = reduce(&cancelled);
        assert!(
            state.pending_permission.is_none(),
            "a cancelled call must not stay approvable"
        );
        assert_ne!(
            state.phase,
            SessionPhase::AwaitingApproval,
            "a cancelled call must not park the turn on the approval"
        );
    }

    #[test]
    fn an_ended_turn_drops_an_approval_left_on_an_unfinished_call() {
        let mut log = vec![
            start("a1", Role::Assistant, None),
            tool_start("a1", "t1"),
            permission("t1"),
        ];
        log.push(message_cancelled("a1"));
        let state = reduce(&log);
        assert!(
            state.pending_permission.is_none(),
            "an ended turn clears a stale approval even when the call never ran"
        );
    }

    fn message_tool_use(id: &str) -> SessionEvent {
        event(&format!(
            r#"{{"type":"message_end","message_id":"{id}","stop_reason":"tool_use"}}"#
        ))
    }

    #[test]
    fn a_turn_parked_at_tool_use_keeps_its_pending_approval() {
        let mut log = vec![
            start("a1", Role::Assistant, None),
            tool_start("a1", "t1"),
            permission("t1"),
        ];
        log.push(message_tool_use("a1"));
        let state = reduce(&log);
        assert!(
            state.pending_permission.is_some(),
            "a turn that ended at tool_use is still waiting on the approval (WHK-1785)"
        );
    }

    #[test]
    fn a_still_running_turn_keeps_its_pending_approval() {
        let log = [
            start("a1", Role::Assistant, None),
            tool_start("a1", "t1"),
            permission("t1"),
        ];
        let state = reduce(&log);
        assert!(
            state.pending_permission.is_some(),
            "a genuinely pending approval on an open turn must stand (WHK-1785)"
        );
        assert_eq!(state.phase, SessionPhase::AwaitingApproval);
    }

    #[test]
    fn a_batch_that_touches_no_message_sends_no_message() {
        let mut folder = Folder::new();
        folder.apply(&[start("u1", Role::User, None), end("u1")]);
        folder.take_patch();
        folder.apply(&[SessionEvent::Done]);
        let patch = folder.take_patch();
        assert_eq!(patch.keep_messages, 1);
        assert!(patch.state.messages.is_empty());
    }

    #[test]
    fn the_ffi_patch_carries_the_same_tail() {
        let folder = TranscriptFolder::new();
        let row = |event: &SessionEvent| TimedEvent {
            timestamp_ms: None,
            event_json: serde_json::to_string(event).expect("event encodes"),
        };
        let first = folder
            .apply(vec![
                row(&start("a1", Role::Assistant, None)),
                row(&delta("a1", "hi")),
            ])
            .expect("readable");
        assert_eq!(first.keep_messages, 0);
        let tail: TranscriptState = serde_json::from_str(&first.state_json).expect("decodes");
        assert_eq!(tail.messages[0].text(), "hi");
        assert_eq!(
            folder.apply(vec![TimedEvent {
                timestamp_ms: None,
                event_json: "{".into()
            }]),
            None
        );
    }
}
