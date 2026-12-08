use std::sync::Mutex;

use crate::event::{ErrorCode, ErrorReason, SessionEvent};

pub const TURN_HEADER: &str = "X-Whelk-Turn";

pub const RESUMABLE_HEADER: &str = "X-Whelk-Resumable";

const BACKOFF_MILLIS: [u64; 8] = [500, 1_000, 2_000, 4_000, 8_000, 15_000, 15_000, 15_000];

const QUEUED_RAMP_MILLIS: [u64; 4] = [1_000, 2_000, 4_000, 8_000];

const QUEUED_STEADY_MILLIS: u64 = 15_000;

const QUEUED_FOR_MILLIS: u64 = 5 * 60 * 1_000;

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum ResumeDecision {
    Reconnect {
        path: String,
        attempt: u32,
        after_millis: u64,
    },
    GiveUp,
}

struct ResumeState {
    turn: String,
    cursor: u64,
    attempts: u32,
    resumed_empty: bool,
}

#[derive(uniffi::Object)]
pub struct ChatResume {
    state: Mutex<ResumeState>,
}

#[uniffi::export]
impl ChatResume {
    #[uniffi::constructor]
    pub fn new(turn: String) -> Self {
        Self {
            state: Mutex::new(ResumeState {
                turn,
                cursor: 0,
                attempts: 0,
                resumed_empty: false,
            }),
        }
    }

    pub fn received(&self, bytes: u64) {
        let mut state = self.lock();
        state.cursor += bytes;
        if bytes > 0 {
            state.attempts = 0;
            state.resumed_empty = false;
        }
    }

    pub fn dropped(&self, ended_cleanly: bool) -> ResumeDecision {
        let mut state = self.lock();
        if ended_cleanly && state.resumed_empty {
            return ResumeDecision::GiveUp;
        }
        let Some(&after_millis) = BACKOFF_MILLIS.get(state.attempts as usize) else {
            return ResumeDecision::GiveUp;
        };
        state.attempts += 1;
        state.resumed_empty = true;
        ResumeDecision::Reconnect {
            path: resume_path(&state.turn, state.cursor),
            attempt: state.attempts,
            after_millis,
        }
    }

    pub fn cursor(&self) -> u64 {
        self.lock().cursor
    }
}

impl ChatResume {
    fn lock(&self) -> std::sync::MutexGuard<'_, ResumeState> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

pub fn resume_path(turn: &str, since: u64) -> String {
    format!("chat/turns/{turn}?since={since}")
}

pub fn valid_turn_id(turn: &str) -> bool {
    !turn.is_empty()
        && turn.len() <= 128
        && turn
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

#[uniffi::export]
pub fn queued_send_wait_millis(attempt: u32) -> Option<u64> {
    let ramp: u64 = QUEUED_RAMP_MILLIS.iter().sum();
    let index = attempt as usize;
    if let Some(&wait) = QUEUED_RAMP_MILLIS.get(index) {
        return Some(wait);
    }
    let steady = (index - QUEUED_RAMP_MILLIS.len()) as u64;
    (ramp + (steady + 1) * QUEUED_STEADY_MILLIS <= QUEUED_FOR_MILLIS)
        .then_some(QUEUED_STEADY_MILLIS)
}

#[uniffi::export]
pub fn chat_turn_header() -> String {
    TURN_HEADER.to_string()
}

#[uniffi::export]
pub fn chat_resumable_header() -> String {
    RESUMABLE_HEADER.to_string()
}

#[uniffi::export]
pub fn chat_turn_is_resumable(turn: String) -> bool {
    valid_turn_id(&turn)
}

pub fn answer_gone_event(message_id: Option<String>) -> SessionEvent {
    crate::event::error_event(
        ErrorReason::AnswerGone,
        ErrorCode::Network,
        crate::event::sentence_for(ErrorReason::AnswerGone)
            .unwrap_or_default()
            .to_string(),
        None,
        message_id,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drop_reconnects_from_the_bytes_already_read() {
        let resume = ChatResume::new("t-1".to_string());
        resume.received(120);
        resume.received(30);
        assert_eq!(
            resume.dropped(false),
            ResumeDecision::Reconnect {
                path: "chat/turns/t-1?since=150".to_string(),
                attempt: 1,
                after_millis: 500,
            }
        );
    }

    #[test]
    fn the_wait_grows_and_then_the_turn_gives_up() {
        let resume = ChatResume::new("t-1".to_string());
        let waits: Vec<u64> = (0..BACKOFF_MILLIS.len())
            .map(|_| match resume.dropped(false) {
                ResumeDecision::Reconnect { after_millis, .. } => after_millis,
                ResumeDecision::GiveUp => panic!("gave up too early"),
            })
            .collect();
        assert!(waits.windows(2).all(|pair| pair[0] <= pair[1]), "{waits:?}");
        assert_eq!(resume.dropped(false), ResumeDecision::GiveUp);
    }

    #[test]
    fn bytes_after_a_reconnect_reset_the_count() {
        let resume = ChatResume::new("t-1".to_string());
        for _ in 0..BACKOFF_MILLIS.len() - 1 {
            resume.dropped(false);
        }
        resume.received(1);
        assert!(matches!(
            resume.dropped(false),
            ResumeDecision::Reconnect { attempt: 1, .. }
        ));
    }

    #[test]
    fn a_resume_that_ends_with_nothing_new_means_the_answer_is_over() {
        let resume = ChatResume::new("t-1".to_string());
        resume.received(10);
        assert!(matches!(
            resume.dropped(true),
            ResumeDecision::Reconnect { .. }
        ));
        assert_eq!(resume.dropped(true), ResumeDecision::GiveUp);
    }

    #[test]
    fn a_resume_that_ends_after_new_bytes_tries_again() {
        let resume = ChatResume::new("t-1".to_string());
        resume.dropped(false);
        resume.received(5);
        assert!(matches!(
            resume.dropped(true),
            ResumeDecision::Reconnect { attempt: 1, .. }
        ));
    }

    #[test]
    fn a_queued_turn_waits_about_five_minutes_and_then_stops() {
        let waits: Vec<u64> = (0..).map_while(queued_send_wait_millis).collect();
        let total: u64 = waits.iter().sum();
        assert!(total <= QUEUED_FOR_MILLIS && total > QUEUED_FOR_MILLIS - QUEUED_STEADY_MILLIS);
        assert!(waits.windows(2).all(|pair| pair[0] <= pair[1]), "{waits:?}");
    }

    #[test]
    fn a_turn_id_is_a_path_segment_and_nothing_more() {
        assert!(valid_turn_id("3F2504E0-4F89-11D3-9A0C-0305E82C3301"));
        assert!(valid_turn_id("m-1"));
        assert!(!valid_turn_id(""));
        assert!(!valid_turn_id(".."));
        assert!(!valid_turn_id("../admin"));
        assert!(!valid_turn_id("a?since=0"));
        assert!(!valid_turn_id(&"a".repeat(129)));
    }

    #[test]
    fn the_gone_answer_is_a_recorded_reason() {
        let json = serde_json::to_string(&answer_gone_event(Some("m-1".to_string()))).unwrap();
        assert!(json.contains("\"message_key\":\"answer_gone\""), "{json}");
        assert!(json.contains("\"message_id\":\"m-1\""), "{json}");
    }
}
