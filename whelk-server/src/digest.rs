use serde::Serialize;
use whelk_core::event::{SessionEvent, StopReason};

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct SessionDigest {
    pub session_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_id: Option<String>,
    pub workspace: String,
    pub turns: u32,
    pub tools_run: u32,
    pub tools_failed: u32,
    pub awaiting_you: bool,
    pub errors: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_word: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Digest {
    pub sessions: Vec<SessionDigest>,
    pub quiet: usize,
    pub awaiting_you: usize,
}

const LAST_WORD_LIMIT: usize = 240;

#[derive(Debug, Default)]
pub struct DigestFold {
    turns: u32,
    tools_run: u32,
    tools_failed: u32,
    errors: u32,
    outstanding: std::collections::HashSet<String>,
    current: String,
    last_complete: Option<String>,
}

impl DigestFold {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push_all(&mut self, events: &[SessionEvent]) {
        for event in events {
            self.push(event);
        }
    }

    pub fn push(&mut self, event: &SessionEvent) {
        match event {
            SessionEvent::MessageStart(start)
                if start.role == whelk_core::event::Role::Assistant =>
            {
                self.outstanding.clear();
                self.current.clear();
            }
            SessionEvent::MessageDelta(delta)
                if delta.channel == whelk_core::event::Channel::Text =>
            {
                self.current.push_str(&delta.text);
            }
            SessionEvent::MessageEnd(end) => {
                if end.stop_reason != StopReason::ToolUse {
                    self.turns += 1;
                }
                if end.stop_reason != StopReason::Cancelled && !self.current.trim().is_empty() {
                    self.last_complete = Some(self.current.trim().to_string());
                }
                self.current.clear();
            }
            SessionEvent::ToolCallEnd(end) => match end.status {
                whelk_core::event::ToolCallStatus::Failed => self.tools_failed += 1,
                whelk_core::event::ToolCallStatus::Completed => self.tools_run += 1,
                _ => {}
            },
            SessionEvent::PermissionRequest(request) => {
                self.outstanding.insert(request.request_id.0.clone());
            }
            SessionEvent::PermissionResolved(resolved) => {
                self.outstanding.remove(&resolved.request_id.0);
            }
            SessionEvent::Error(_) => self.errors += 1,
            SessionEvent::Done => self.outstanding.clear(),
            _ => {}
        }
    }

    pub fn finish(self, session_id: &str, workspace: &str) -> SessionDigest {
        SessionDigest {
            session_id: session_id.to_string(),
            parent_id: None,
            workspace: workspace.to_string(),
            turns: self.turns,
            tools_run: self.tools_run,
            tools_failed: self.tools_failed,
            awaiting_you: !self.outstanding.is_empty(),
            errors: self.errors,
            last_word: self.last_complete.map(|text| {
                let flattened = text.split_whitespace().collect::<Vec<_>>().join(" ");
                if flattened.chars().count() <= LAST_WORD_LIMIT {
                    flattened
                } else {
                    let cut: String = flattened.chars().take(LAST_WORD_LIMIT).collect();
                    format!("{}\u{2026}", cut.trim_end())
                }
            }),
        }
    }
}

pub fn session_digest<'a>(
    session_id: &str,
    workspace: &str,
    events: impl IntoIterator<Item = &'a SessionEvent>,
) -> SessionDigest {
    let mut fold = DigestFold::new();
    for event in events {
        fold.push(event);
    }
    fold.finish(session_id, workspace)
}

pub fn digest(sessions: Vec<SessionDigest>) -> Digest {
    let mut sessions = sessions;
    fn trouble(s: &SessionDigest) -> u32 {
        s.errors + s.tools_failed
    }
    sessions.sort_by(|a, b| {
        b.awaiting_you
            .cmp(&a.awaiting_you)
            .then(trouble(b).cmp(&trouble(a)))
            .then(b.turns.cmp(&a.turns))
    });
    let awaiting_you = sessions.iter().filter(|s| s.awaiting_you).count();
    let quiet = sessions
        .iter()
        .filter(|s| !s.awaiting_you && s.errors == 0 && s.tools_failed == 0)
        .count();
    Digest {
        sessions,
        quiet,
        awaiting_you,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use whelk_core::event::*;

    fn assistant(text: &str, stop: StopReason) -> Vec<SessionEvent> {
        vec![
            SessionEvent::MessageStart(MessageStart {
                message_id: "m1".into(),
                role: Role::Assistant,
                model: None,
                server: None,
                supersedes: None,
                access: None,
            }),
            SessionEvent::MessageDelta(MessageDelta {
                message_id: "m1".into(),
                channel: Channel::Text,
                text: text.to_string(),
                output_tokens: None,
            }),
            SessionEvent::MessageEnd(MessageEnd {
                message_id: "m1".into(),
                stop_reason: stop,
                usage: None,
            }),
        ]
    }

    #[test]
    fn an_empty_session_reports_nothing_rather_than_failing() {
        let d = session_digest("ses_1", "~/w", &[]);
        assert_eq!(d.turns, 0);
        assert_eq!(d.last_word, None);
        assert!(!d.awaiting_you);
    }

    #[test]
    fn the_last_word_is_accumulated_across_deltas() {
        let mut events = assistant("", StopReason::Natural);
        events.insert(
            2,
            SessionEvent::MessageDelta(MessageDelta {
                message_id: "m1".into(),
                channel: Channel::Text,
                text: "and the tests pass".to_string(),
                output_tokens: None,
            }),
        );
        if let SessionEvent::MessageDelta(d) = &mut events[1] {
            d.text = "Fixed the parser ".to_string();
        }
        let d = session_digest("ses_1", "~/w", &events);
        assert_eq!(
            d.last_word.as_deref(),
            Some("Fixed the parser and the tests pass")
        );
    }

    #[test]
    fn reasoning_is_not_the_last_word() {
        let mut events = assistant("the answer", StopReason::Natural);
        events.insert(
            1,
            SessionEvent::MessageDelta(MessageDelta {
                message_id: "m1".into(),
                channel: Channel::Reasoning,
                text: "let me think about this".to_string(),
                output_tokens: None,
            }),
        );
        let d = session_digest("ses_1", "~/w", &events);
        assert_eq!(d.last_word.as_deref(), Some("the answer"));
    }

    #[test]
    fn a_cancelled_turn_counts_but_does_not_speak() {
        let d = session_digest(
            "ses_1",
            "~/w",
            &assistant("half a th", StopReason::Cancelled),
        );
        assert_eq!(d.turns, 1);
        assert_eq!(d.last_word, None);
    }

    #[test]
    fn a_failing_night_is_not_under_reported() {
        let mut events = assistant("tried", StopReason::Error);
        events.push(SessionEvent::Error(SessionError {
            code: ErrorCode::Server,
            message: "boom".into(),
            underlying: None,
            message_id: None,
            retry_after: None,
            message_key: None,
            message_args: None,
        }));
        let d = session_digest("ses_1", "~/w", &events);
        assert_eq!(d.turns, 1);
        assert_eq!(d.errors, 1);
    }

    #[test]
    fn tool_outcomes_are_reported_apart() {
        let events = vec![
            SessionEvent::ToolCallEnd(ToolCallEnd {
                tool_call_id: "t1".into(),
                status: ToolCallStatus::Completed,
                result: None,
                parts: None,
                model_view: None,
            }),
            SessionEvent::ToolCallEnd(ToolCallEnd {
                tool_call_id: "t2".into(),
                status: ToolCallStatus::Failed,
                result: None,
                parts: None,
                model_view: None,
            }),
        ];
        let d = session_digest("ses_1", "~/w", &events);
        assert_eq!(d.tools_run, 1);
        assert_eq!(d.tools_failed, 1);
    }

    #[test]
    fn a_question_answered_overnight_is_no_longer_waiting() {
        let events = vec![
            SessionEvent::PermissionRequest(PermissionRequest {
                request_id: "p1".into(),
                tool_call_id: None,
                title: "Run make?".into(),
                detail: None,
                options: vec![],
                kind: None,
                patterns: None,
                always_scope: None,
                working_directory: None,
                agent: None,
                reversibility: None,
                anchor: None,
            }),
            SessionEvent::PermissionResolved(PermissionResolved {
                request_id: "p1".into(),
                resolution: PermissionResolution::AnsweredElsewhere,
            }),
        ];
        assert!(!session_digest("ses_1", "~/w", &events).awaiting_you);
    }

    #[test]
    fn a_long_reply_is_a_headline_not_a_transcript() {
        let long = "word ".repeat(200);
        let d = session_digest("ses_1", "~/w", &assistant(&long, StopReason::Natural));
        let word = d.last_word.unwrap();
        assert!(
            word.chars().count() <= LAST_WORD_LIMIT + 1,
            "{}",
            word.len()
        );
        assert!(word.ends_with('…'));
    }

    #[test]
    fn a_tool_using_turn_is_one_turn() {
        let mut events = assistant("done", StopReason::Natural);
        for _ in 0..3 {
            events.insert(
                0,
                SessionEvent::MessageEnd(MessageEnd {
                    message_id: "m1".into(),
                    stop_reason: StopReason::ToolUse,
                    usage: None,
                }),
            );
        }
        assert_eq!(session_digest("ses_1", "~/w", &events).turns, 1);
    }

    #[test]
    fn the_turn_resuming_is_the_answer() {
        let mut events = vec![SessionEvent::PermissionRequest(PermissionRequest {
            request_id: "p1".into(),
            tool_call_id: None,
            title: "Run make?".into(),
            detail: None,
            options: vec![],
            kind: None,
            patterns: None,
            always_scope: None,
            working_directory: None,
            agent: None,
            reversibility: None,
            anchor: None,
        })];
        assert!(session_digest("ses_1", "~/w", &events).awaiting_you);
        events.extend(assistant("carrying on", StopReason::Natural));
        assert!(!session_digest("ses_1", "~/w", &events).awaiting_you);
    }

    #[test]
    fn a_turn_that_ends_on_its_last_tool_is_not_still_waiting() {
        let events = vec![
            SessionEvent::PermissionRequest(PermissionRequest {
                request_id: "p1".into(),
                tool_call_id: None,
                title: "Run make?".into(),
                detail: None,
                options: vec![],
                kind: None,
                patterns: None,
                always_scope: None,
                working_directory: None,
                agent: None,
                reversibility: None,
                anchor: None,
            }),
            SessionEvent::ToolCallEnd(ToolCallEnd {
                tool_call_id: "t1".into(),
                status: ToolCallStatus::Completed,
                result: None,
                parts: None,
                model_view: None,
            }),
            SessionEvent::Done,
        ];
        assert!(!session_digest("ses_1", "~/w", &events).awaiting_you);
    }

    #[test]
    fn two_questions_need_two_answers() {
        let ask = |id: &str| {
            SessionEvent::PermissionRequest(PermissionRequest {
                request_id: id.into(),
                tool_call_id: None,
                title: "Run make?".into(),
                detail: None,
                options: vec![],
                kind: None,
                patterns: None,
                always_scope: None,
                working_directory: None,
                agent: None,
                reversibility: None,
                anchor: None,
            })
        };
        let answer = |id: &str| {
            SessionEvent::PermissionResolved(PermissionResolved {
                request_id: id.into(),
                resolution: PermissionResolution::AnsweredElsewhere,
            })
        };
        let one_answered = vec![ask("p1"), ask("p2"), answer("p1")];
        assert!(session_digest("ses_1", "~/w", &one_answered).awaiting_you);
        let both_answered = vec![ask("p1"), ask("p2"), answer("p1"), answer("p2")];
        assert!(!session_digest("ses_1", "~/w", &both_answered).awaiting_you);
    }

    #[test]
    fn a_cancelled_tool_call_is_neither_run_nor_failed() {
        let events = vec![SessionEvent::ToolCallEnd(ToolCallEnd {
            tool_call_id: "t1".into(),
            status: ToolCallStatus::Cancelled,
            result: None,
            parts: None,
            model_view: None,
        })];
        let d = session_digest("ses_1", "~/w", &events);
        assert_eq!(d.tools_run, 0);
        assert_eq!(d.tools_failed, 0);
    }

    #[test]
    fn whatever_is_waiting_comes_first() {
        let busy = SessionDigest {
            session_id: "busy".into(),
            turns: 50,
            ..Default::default()
        };
        let waiting = SessionDigest {
            session_id: "waiting".into(),
            awaiting_you: true,
            ..Default::default()
        };
        let d = digest(vec![busy, waiting]);
        assert_eq!(d.sessions[0].session_id, "waiting");
        assert_eq!(d.awaiting_you, 1);
    }

    #[test]
    fn a_session_that_failed_is_not_counted_quiet() {
        let failed = SessionDigest {
            session_id: "a".into(),
            tools_failed: 1,
            ..Default::default()
        };
        let clean = SessionDigest {
            session_id: "b".into(),
            turns: 3,
            ..Default::default()
        };
        let d = digest(vec![failed, clean]);
        assert_eq!(d.quiet, 1);
        assert_eq!(d.sessions[0].session_id, "a");
    }
}

#[cfg(test)]
mod chunked {
    use super::*;
    use whelk_core::event::*;

    #[test]
    fn batching_gives_the_same_answer_as_one_pass() {
        let mut events = vec![SessionEvent::PermissionRequest(PermissionRequest {
            request_id: "p1".into(),
            tool_call_id: None,
            title: "Run make?".into(),
            detail: None,
            options: vec![],
            kind: None,
            patterns: None,
            always_scope: None,
            working_directory: None,
            agent: None,
            reversibility: None,
            anchor: None,
        })];
        events.push(SessionEvent::MessageStart(MessageStart {
            message_id: "m1".into(),
            role: Role::Assistant,
            model: None,
            server: None,
            supersedes: None,
            access: None,
        }));
        for word in ["one ", "two ", "three ", "four"] {
            events.push(SessionEvent::MessageDelta(MessageDelta {
                message_id: "m1".into(),
                channel: Channel::Text,
                text: word.to_string(),
                output_tokens: None,
            }));
        }
        events.push(SessionEvent::MessageEnd(MessageEnd {
            message_id: "m1".into(),
            stop_reason: StopReason::Natural,
            usage: None,
        }));

        let one_pass = session_digest("ses_1", "~/w", &events);
        for size in 1..=events.len() {
            let mut fold = DigestFold::new();
            for chunk in events.chunks(size) {
                fold.push_all(chunk);
            }
            let batched = fold.finish("ses_1", "~/w");
            assert_eq!(batched, one_pass, "batch size {size}");
        }
    }
}
