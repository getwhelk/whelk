use crate::event::{PermissionRequest, SessionEvent};
use crate::projection::{Folder, TimedEvent};

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum WaitLabel {
    Send,
    Post,
    Push,
    OpenPr,
    Merge,
    Fetch,
    Answer,
    Approve,
}

const NAVIGATIONS: [&str; 6] = [
    "fetch",
    "browse",
    "navigate_page",
    "new_page",
    "navigate_to_url",
    "create_tab",
];

impl WaitLabel {
    pub fn of(request: &PermissionRequest) -> Self {
        let kind = request.kind.as_deref().unwrap_or_default();
        if request.tool_call_id.is_none() || kind == "switch_mode" {
            return Self::Answer;
        }
        let tool = kind.rsplit('.').next().unwrap_or(kind);
        if NAVIGATIONS.contains(&tool) {
            return Self::Fetch;
        }
        let mut words = tool.split('_');
        let verb = words.next().unwrap_or_default();
        let rest: Vec<&str> = words.collect();
        let names_a_pr = rest.contains(&"pr") || rest.windows(2).any(|w| w == ["pull", "request"]);
        match verb {
            "send" | "reply" | "forward" => Self::Send,
            "post" | "publish" | "comment" | "review" => Self::Post,
            "push" => Self::Push,
            "create" | "open" if names_a_pr => Self::OpenPr,
            "merge" => Self::Merge,
            _ => Self::Approve,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Waiting {
    pub conversation_id: String,
    pub session_title: String,
    pub request: PermissionRequest,
    pub label: WaitLabel,
    pub asked_at_ms: Option<i64>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WaitingFold {
    pub items: Vec<Waiting>,
    pub unreadable: Vec<String>,
}

pub struct SessionLog {
    pub conversation_id: String,
    pub title: String,
    pub events: Option<Vec<(Option<i64>, SessionEvent)>>,
}

fn waiting_in_session(
    events: &[(Option<i64>, SessionEvent)],
) -> Option<(PermissionRequest, Option<i64>)> {
    let mut folder = Folder::new();
    folder.apply_timed(events.iter().map(|(at, event)| (*at, event)));
    let request = folder.finish().pending_permission?;
    let asked = events.iter().rposition(|(_, event)| {
        matches!(event, SessionEvent::PermissionRequest(r) if r.request_id == request.request_id)
    })?;
    let disarmed_after = events[asked..]
        .iter()
        .any(|(_, event)| matches!(event, SessionEvent::AgentBoundary(b) if !b.armed));
    (!disarmed_after).then(|| (request, events[asked].0))
}

fn order_newest_first(items: &mut [Waiting]) {
    items.sort_by(|a, b| {
        b.asked_at_ms
            .is_some()
            .cmp(&a.asked_at_ms.is_some())
            .then(b.asked_at_ms.cmp(&a.asked_at_ms))
            .then(a.conversation_id.cmp(&b.conversation_id))
    });
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct WaitingSession {
    pub conversation_id: String,
    pub title: String,
    pub events: Vec<TimedEvent>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct WaitingItem {
    pub conversation_id: String,
    pub session_title: String,
    pub request_id: String,
    pub waits_on: String,
    pub label: WaitLabel,
    pub request_json: String,
    pub asked_at_ms: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct WaitingList {
    pub items: Vec<WaitingItem>,
    pub unreadable: Vec<String>,
}

pub fn fold_waiting(sessions: Vec<SessionLog>) -> WaitingFold {
    let mut fold = WaitingFold::default();
    for session in sessions {
        let Some(events) = session.events else {
            fold.unreadable.push(session.conversation_id);
            continue;
        };
        if let Some((request, asked_at_ms)) = waiting_in_session(&events) {
            fold.items.push(Waiting {
                conversation_id: session.conversation_id,
                session_title: session.title,
                label: WaitLabel::of(&request),
                request,
                asked_at_ms,
            });
        }
    }
    order_newest_first(&mut fold.items);
    fold
}

fn parse(events: &[TimedEvent]) -> Option<Vec<(Option<i64>, SessionEvent)>> {
    events
        .iter()
        .map(|row| {
            serde_json::from_str(&row.event_json)
                .ok()
                .map(|event| (row.timestamp_ms, event))
        })
        .collect()
}

#[uniffi::export]
pub fn waiting_for_you(sessions: Vec<WaitingSession>) -> WaitingList {
    let fold = fold_waiting(
        sessions
            .into_iter()
            .map(|s| SessionLog {
                events: parse(&s.events),
                conversation_id: s.conversation_id,
                title: s.title,
            })
            .collect(),
    );
    WaitingList {
        items: fold
            .items
            .into_iter()
            .map(|item| WaitingItem {
                request_id: item.request.request_id.0.clone(),
                waits_on: item.request.title.clone(),
                label: item.label,
                request_json: serde_json::to_string(&item.request).unwrap_or_default(),
                conversation_id: item.conversation_id,
                session_title: item.session_title,
                asked_at_ms: item.asked_at_ms,
            })
            .collect(),
        unreadable: fold.unreadable,
    }
}
