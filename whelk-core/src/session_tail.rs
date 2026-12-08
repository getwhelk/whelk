use std::sync::Mutex;

use std::collections::BTreeMap;

use crate::event::{ErrorCode, ErrorReason, SessionError, SessionEvent};

pub const REPLAY_FROM_START: i64 = -1;

const RECONNECT_DELAY_MILLIS: u64 = 300;

pub const MAX_RECONNECT_DELAY_MILLIS: u64 = 30_000;

const FLUSH_AFTER_MILLIS: u64 = 32;

const MAX_PENDING_EVENTS: usize = 512;

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum TailStopReason {
    HubUnreachable,
    WritesFailing,
    UndecodableFrame,
}

impl TailStopReason {
    pub fn wire(self) -> &'static str {
        match self {
            TailStopReason::HubUnreachable => "hub_unreachable",
            TailStopReason::WritesFailing => "writes_failing",
            TailStopReason::UndecodableFrame => "undecodable_frame",
        }
    }

    pub fn from_wire(wire: &str) -> Option<Self> {
        match wire {
            "hub_unreachable" => Some(TailStopReason::HubUnreachable),
            "writes_failing" => Some(TailStopReason::WritesFailing),
            "undecodable_frame" => Some(TailStopReason::UndecodableFrame),
            _ => None,
        }
    }

    pub fn sentence(self) -> &'static str {
        match self {
            TailStopReason::HubUnreachable => {
                "The server stopped answering, so this session is no longer being followed. Open \
                 it again to reconnect."
            }
            TailStopReason::WritesFailing => {
                "This device could not record what the server sent, so following stopped rather than \
                 losing events. The record is unchanged."
            }
            TailStopReason::UndecodableFrame => {
                "The server sent something this version of Whelk cannot read, so following stopped \
                 rather than showing a transcript that may be wrong."
            }
        }
    }

    fn error_code(self) -> ErrorCode {
        match self {
            TailStopReason::HubUnreachable => ErrorCode::Network,
            TailStopReason::WritesFailing => ErrorCode::Unknown,
            TailStopReason::UndecodableFrame => ErrorCode::Decode,
        }
    }
}

#[uniffi::export]
pub fn tail_stopped_event_json(reason: TailStopReason) -> String {
    let mut args = BTreeMap::new();
    args.insert("reason".to_string(), reason.wire().to_string());
    let event = SessionEvent::Error(SessionError {
        code: reason.error_code(),
        message: reason.sentence().to_string(),
        underlying: None,
        message_id: None,
        retry_after: None,
        message_key: Some(ErrorReason::ArmedTailStopped),
        message_args: Some(args),
    });
    serde_json::to_string(&event).unwrap_or_default()
}

#[derive(Debug, Clone, PartialEq, uniffi::Enum)]
pub enum TailDecision {
    Idle,
    Flush {
        events_json: Vec<String>,
        cursor: Option<i64>,
    },
    Reconnect {
        since: i64,
        after_millis: u64,
    },
    Stop {
        reason: TailStopReason,
    },
}

struct TailState {
    pending: Vec<SessionEvent>,
    pending_cursor: Option<i64>,
    written_cursor: Option<i64>,
    initial_since: i64,
    failures: u32,
    flushed: Option<(usize, Option<i64>)>,
    last_flush_millis: u64,
    stopped: Option<TailStopReason>,
}

impl TailState {
    fn resume_from(&self) -> i64 {
        self.written_cursor.unwrap_or(self.initial_since)
    }

    fn flush(&mut self) -> TailDecision {
        let events_json: Vec<String> = self
            .pending
            .iter()
            .map(|event| serde_json::to_string(event).unwrap_or_default())
            .collect();
        self.flushed = Some((events_json.len(), self.pending_cursor));
        TailDecision::Flush {
            events_json,
            cursor: self.pending_cursor,
        }
    }

    fn fail(&mut self) -> TailDecision {
        self.failures = self.failures.saturating_add(1);
        TailDecision::Reconnect {
            since: self.resume_from(),
            after_millis: backoff_millis(self.failures),
        }
    }
}

#[derive(uniffi::Object)]
pub struct SessionTail {
    state: Mutex<TailState>,
}

#[uniffi::export]
impl SessionTail {
    #[uniffi::constructor]
    pub fn new(since: i64, now_millis: u64) -> Self {
        Self {
            state: Mutex::new(TailState {
                pending: Vec::new(),
                pending_cursor: None,
                written_cursor: None,
                flushed: None,
                initial_since: since,
                failures: 0,
                last_flush_millis: now_millis,
                stopped: None,
            }),
        }
    }

    pub fn received(&self, event_json: String, seq: Option<i64>, now_millis: u64) -> TailDecision {
        let mut state = self.lock();
        if let Some(reason) = state.stopped {
            return TailDecision::Stop { reason };
        }

        let event: SessionEvent = match serde_json::from_str(&event_json) {
            Ok(event) => event,
            Err(_) => {
                state.stopped = Some(TailStopReason::UndecodableFrame);
                return TailDecision::Stop {
                    reason: TailStopReason::UndecodableFrame,
                };
            }
        };

        state.failures = 0;

        let settles = matches!(
            event,
            SessionEvent::Done | SessionEvent::MessageEnd(_) | SessionEvent::PermissionRequest(_)
        );
        state.pending.push(event);
        if let Some(seq) = seq {
            state.pending_cursor = Some(seq);
        }

        let due =
            settles || now_millis.saturating_sub(state.last_flush_millis) >= FLUSH_AFTER_MILLIS;
        if !due {
            return TailDecision::Idle;
        }
        state.flush()
    }

    pub fn write_succeeded(&self, now_millis: u64) -> TailDecision {
        let mut state = self.lock();
        if let Some(reason) = state.stopped {
            return TailDecision::Stop { reason };
        }
        let (written_count, written_to) = state.flushed.take().unwrap_or((0, None));
        let drained = written_count.min(state.pending.len());
        state.pending.drain(..drained);
        if written_to.is_some() {
            state.written_cursor = written_to;
        }
        if state.pending.is_empty() {
            state.pending_cursor = None;
        }
        state.last_flush_millis = now_millis;
        state.failures = 0;
        TailDecision::Idle
    }

    pub fn write_failed(&self, _now_millis: u64) -> TailDecision {
        let mut state = self.lock();
        if let Some(reason) = state.stopped {
            return TailDecision::Stop { reason };
        }
        if state.pending.len() > MAX_PENDING_EVENTS {
            state.stopped = Some(TailStopReason::WritesFailing);
            return TailDecision::Stop {
                reason: TailStopReason::WritesFailing,
            };
        }
        state.flushed = None;
        TailDecision::Idle
    }

    pub fn stream_ended(&self, _now_millis: u64) -> TailDecision {
        let mut state = self.lock();
        if let Some(reason) = state.stopped {
            return TailDecision::Stop { reason };
        }
        state.pending.clear();
        state.pending_cursor = None;
        state.flushed = None;
        state.fail()
    }

    pub fn transport_failed(&self, _now_millis: u64) -> TailDecision {
        let mut state = self.lock();
        if let Some(reason) = state.stopped {
            return TailDecision::Stop { reason };
        }
        state.pending.clear();
        state.pending_cursor = None;
        state.flushed = None;
        state.fail()
    }

    pub fn cursor(&self) -> i64 {
        self.lock().resume_from()
    }

    pub fn pending_count(&self) -> u32 {
        self.lock().pending.len() as u32
    }

    pub fn failures(&self) -> u32 {
        self.lock().failures
    }
}

#[uniffi::export]
pub fn tail_ends_on_refusal(status: u16, body: Option<String>) -> bool {
    match status {
        401 | 404 => true,
        403 => server_said(body.as_deref())
            .is_none_or(|said| said.to_ascii_lowercase().contains("seat")),
        _ => false,
    }
}

fn server_said(body: Option<&str>) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(body?).ok()?;
    let said = value.get("error")?.as_str()?.trim();
    (!said.is_empty()).then(|| said.to_string())
}

pub fn backoff_millis(failures: u32) -> u64 {
    let doubled = RECONNECT_DELAY_MILLIS.saturating_mul(1u64 << failures.saturating_sub(1).min(16));
    doubled.min(MAX_RECONNECT_DELAY_MILLIS)
}

impl SessionTail {
    fn lock(&self) -> std::sync::MutexGuard<'_, TailState> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DONE: &str = r#"{"type":"done"}"#;

    #[test]
    fn a_blip_reconnects_and_replays_from_the_last_written_seq() {
        let tail = SessionTail::new(10, 0);
        match tail.received(DONE.to_string(), Some(11), 1) {
            TailDecision::Flush {
                events_json,
                cursor,
            } => {
                assert_eq!(cursor, Some(11));
                assert_eq!(events_json.len(), 1);
            }
            other => panic!("a settling event must flush, got {other:?}"),
        }
        assert_eq!(tail.write_succeeded(2), TailDecision::Idle);
        assert_eq!(tail.cursor(), 11);

        match tail.transport_failed(3) {
            TailDecision::Reconnect {
                since,
                after_millis,
            } => {
                assert_eq!(since, 11);
                assert!(after_millis > 0);
            }
            other => panic!("a blip must reconnect from the last written seq, got {other:?}"),
        }
        assert_eq!(tail.failures(), 1);

        let _ = tail.received(DONE.to_string(), Some(12), 4);
        assert_eq!(tail.failures(), 0);
    }

    #[test]
    fn with_nothing_written_a_blip_resumes_from_the_initial_since() {
        let tail = SessionTail::new(7, 0);
        assert_eq!(
            tail.transport_failed(1),
            TailDecision::Reconnect {
                since: 7,
                after_millis: backoff_millis(1),
            }
        );
    }

    #[test]
    fn an_undecodable_frame_stops_the_tail() {
        let tail = SessionTail::new(0, 0);
        assert_eq!(
            tail.received("not json".to_string(), Some(1), 1),
            TailDecision::Stop {
                reason: TailStopReason::UndecodableFrame,
            }
        );
    }
}
