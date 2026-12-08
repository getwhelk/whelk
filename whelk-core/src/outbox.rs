use crate::event::{
    Channel, ContextSnapshot, MessageDelta, MessageEnd, MessageId, MessageStart, PromptDequeued,
    QueueId, QueueOutcome, QueueReason, Role, SessionEvent, StopReason,
};
use crate::projection::QueuedPrompt;

#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize, uniffi::Enum,
)]
#[serde(rename_all = "snake_case")]
pub enum OutboxState {
    #[default]
    Queued,
    Delivered,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum FollowUpRoute {
    Send,
    Queue,
    Steer,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct OutboxEntry {
    pub id: String,
    pub follow_up: bool,
    pub state: OutboxState,
}

pub fn settle(queue: &mut Vec<QueuedPrompt>, dequeued: &PromptDequeued) {
    let Some(index) = queue.iter().position(|p| p.id == dequeued.queue_id) else {
        return;
    };
    let follow_up = queue[index].reason == QueueReason::FollowUp;
    match dequeued.outcome {
        QueueOutcome::Delivered if follow_up => queue[index].state = OutboxState::Delivered,
        QueueOutcome::Failed if follow_up => queue[index].state = OutboxState::Failed,
        _ => {
            queue.remove(index);
        }
    }
}

pub fn outbox_entries(queue: &[QueuedPrompt]) -> Vec<OutboxEntry> {
    queue
        .iter()
        .map(|prompt| OutboxEntry {
            id: prompt.id.0.clone(),
            follow_up: prompt.reason == QueueReason::FollowUp,
            state: prompt.state,
        })
        .collect()
}

#[uniffi::export]
pub fn follow_up_route(
    turn_running: bool,
    follow_ups_waiting: bool,
    steers: bool,
) -> FollowUpRoute {
    match (turn_running, steers) {
        (true, true) => FollowUpRoute::Steer,
        (true, false) => FollowUpRoute::Queue,
        (false, _) if follow_ups_waiting => FollowUpRoute::Queue,
        (false, _) => FollowUpRoute::Send,
    }
}

#[uniffi::export]
pub fn next_follow_up(
    entries: Vec<OutboxEntry>,
    armed: bool,
    turn_idle: bool,
    sending: bool,
) -> Option<String> {
    if sending {
        return None;
    }
    let head = entries
        .iter()
        .find(|entry| entry.follow_up && entry.state != OutboxState::Delivered)?;
    (head.state == OutboxState::Queued && (armed || turn_idle)).then(|| head.id.clone())
}

#[uniffi::export]
pub fn deliver_follow_ups(recorded: Vec<String>, incoming: Vec<String>) -> Vec<String> {
    let parsed: Vec<SessionEvent> = recorded
        .iter()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect();
    let mut waiting = waiting_texts(parsed.iter());
    let mut out = Vec::with_capacity(incoming.len());
    for line in incoming {
        let message = serde_json::from_str(&line)
            .map(|event| delivered_message(&mut waiting, &event))
            .unwrap_or_default();
        out.push(line);
        out.extend(
            message
                .iter()
                .filter_map(|event| serde_json::to_string(event).ok()),
        );
    }
    out
}

pub fn follow_up_sent(queue_id: &str) -> SessionEvent {
    SessionEvent::PromptDequeued(PromptDequeued {
        queue_id: QueueId::from(queue_id),
        outcome: QueueOutcome::Sent,
    })
}

struct Waiting {
    id: QueueId,
    text: String,
    snapshots: Vec<ContextSnapshot>,
}

fn waiting_texts<'a>(events: impl Iterator<Item = &'a SessionEvent>) -> Vec<Waiting> {
    let mut waiting: Vec<Waiting> = Vec::new();
    for event in events {
        match event {
            SessionEvent::PromptQueued(queued) if queued.reason == QueueReason::FollowUp => {
                waiting.push(Waiting {
                    id: queued.queue_id.clone(),
                    text: queued.text.clone(),
                    snapshots: Vec::new(),
                });
            }
            SessionEvent::PromptDequeued(dequeued)
                if !matches!(
                    dequeued.outcome,
                    QueueOutcome::Delivered | QueueOutcome::Failed
                ) =>
            {
                waiting.retain(|it| it.id != dequeued.queue_id);
            }
            SessionEvent::ContextSnapshot(snapshot) => {
                if let Some(it) = waiting
                    .iter_mut()
                    .find(|it| it.id.0 == snapshot.message_id.0)
                {
                    it.snapshots.retain(|kept| kept.mention != snapshot.mention);
                    it.snapshots.push(snapshot.clone());
                }
            }
            _ => {}
        }
    }
    waiting
}

fn delivered_message(waiting: &mut Vec<Waiting>, event: &SessionEvent) -> Vec<SessionEvent> {
    let SessionEvent::PromptDequeued(dequeued) = event else {
        return Vec::new();
    };
    if dequeued.outcome != QueueOutcome::Sent {
        return Vec::new();
    }
    let Some(index) = waiting.iter().position(|it| it.id == dequeued.queue_id) else {
        return Vec::new();
    };
    let Waiting {
        id,
        text,
        snapshots,
    } = waiting.remove(index);
    let message_id = MessageId(id.0);
    let mut events = vec![
        SessionEvent::MessageStart(MessageStart {
            message_id: message_id.clone(),
            role: Role::User,
            model: None,
            server: None,
            supersedes: None,
            access: None,
        }),
        SessionEvent::MessageDelta(MessageDelta {
            message_id: message_id.clone(),
            channel: Channel::Text,
            text,
            output_tokens: None,
        }),
        SessionEvent::MessageEnd(MessageEnd {
            message_id,
            stop_reason: StopReason::Natural,
            usage: None,
        }),
    ];
    events.extend(snapshots.into_iter().map(SessionEvent::ContextSnapshot));
    events
}
