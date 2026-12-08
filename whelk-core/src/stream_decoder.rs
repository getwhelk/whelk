use crate::anthropic_chat::anthropic_failure_error;
use crate::anthropic_mapper::AnthropicStreamMapper;
use crate::chat_mapper::{ChatStreamMapper, Outcome};
use crate::event::{sentence_for, ErrorCode, ErrorReason, MessageId, SessionError, SessionEvent};
use crate::openai_chat::{chat_failure_error, ChatFailure};
use crate::sse::{ServerSentEvent, SseParser};
use std::sync::{Mutex, MutexGuard};

fn outcome_from(wire: &str) -> Outcome {
    match wire {
        "completed" => Outcome::Completed,
        "cancelled" => Outcome::Cancelled,
        _ => Outcome::Failed,
    }
}

fn json_line(event: &SessionEvent) -> String {
    serde_json::to_string(event).unwrap_or_default()
}

fn events_to_json(events: Vec<SessionEvent>) -> Vec<String> {
    events.iter().map(json_line).collect()
}

fn overflow_event(message_id: Option<MessageId>) -> SessionEvent {
    SessionEvent::Error(SessionError {
        code: ErrorCode::Decode,
        message: format!(
            "The server sent one reply frame larger than {} MB without ending it, \
             so Whelk stopped reading rather than run out of memory. Check the \
             server is sending a chat stream and not something else.",
            crate::sse::MAX_FRAME_BYTES / (1024 * 1024)
        ),
        underlying: Some(format!(
            "SSE frame exceeded {} bytes with no terminating newline",
            crate::sse::MAX_FRAME_BYTES
        )),
        message_id,
        retry_after: None,
        message_key: Some(crate::event::ErrorReason::FrameTooLarge),
        message_args: Some(
            [(
                "megabytes".to_string(),
                (crate::sse::MAX_FRAME_BYTES / (1024 * 1024)).to_string(),
            )]
            .into_iter()
            .collect(),
        ),
    })
}

trait TurnMapper {
    const DROPPED: &'static str;
    fn map(&mut self, sse: &ServerSentEvent) -> Vec<SessionEvent>;
    fn finish(&mut self, outcome: Outcome) -> Vec<SessionEvent>;
    fn decoded_chunks(&self) -> u32;
    fn saw_done(&self) -> bool;
    fn saw_finish_reason(&self) -> bool;
    fn error_message_id(&self) -> Option<MessageId>;
    fn failure(&self, failure: &ChatFailure, attempts: u32) -> SessionError;
}

macro_rules! turn_mapper {
    ($mapper:ident, $dropped:expr, $classify:ident) => {
        impl TurnMapper for $mapper {
            const DROPPED: &'static str = $dropped;
            fn map(&mut self, sse: &ServerSentEvent) -> Vec<SessionEvent> {
                $mapper::map(self, sse)
            }
            fn finish(&mut self, outcome: Outcome) -> Vec<SessionEvent> {
                $mapper::finish(self, outcome)
            }
            fn decoded_chunks(&self) -> u32 {
                $mapper::decoded_chunks(self)
            }
            fn saw_done(&self) -> bool {
                $mapper::saw_done(self)
            }
            fn saw_finish_reason(&self) -> bool {
                $mapper::saw_finish_reason(self)
            }
            fn error_message_id(&self) -> Option<MessageId> {
                $mapper::error_message_id(self)
            }
            fn failure(&self, failure: &ChatFailure, attempts: u32) -> SessionError {
                $classify(
                    failure,
                    $mapper::error_message_id(self).map(|id| id.0),
                    attempts,
                )
            }
        }
    };
}

turn_mapper!(
    ChatStreamMapper,
    "stream ended before completion (no finish_reason, no [DONE])",
    chat_failure_error
);
turn_mapper!(
    AnthropicStreamMapper,
    "stream ended before completion (no stop_reason, no message_stop)",
    anthropic_failure_error
);

struct MappedTurn<M> {
    inner: Mutex<(SseParser, M)>,
}

impl<M: TurnMapper> MappedTurn<M> {
    fn new(mapper: M) -> Self {
        MappedTurn {
            inner: Mutex::new((SseParser::new(), mapper)),
        }
    }

    fn lock(&self) -> MutexGuard<'_, (SseParser, M)> {
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn mapper<T>(&self, read: impl FnOnce(&M) -> T) -> T {
        read(&self.lock().1)
    }

    fn push(&self, bytes: &[u8]) -> Vec<String> {
        let mut guard = self.lock();
        let (parser, mapper) = &mut *guard;
        let overflowed_before = parser.overflowed();
        let mut events: Vec<SessionEvent> = parser
            .feed(bytes)
            .iter()
            .flat_map(|sse| mapper.map(sse))
            .collect();
        if parser.overflowed() && !overflowed_before {
            events.push(overflow_event(mapper.error_message_id()));
        }
        events_to_json(events)
    }

    fn finish_input(&self) -> Vec<String> {
        let mut guard = self.lock();
        let (parser, mapper) = &mut *guard;
        events_to_json(
            parser
                .finish()
                .iter()
                .flat_map(|sse| mapper.map(sse))
                .collect(),
        )
    }

    fn finish(&self, outcome: &str) -> Vec<String> {
        events_to_json(self.lock().1.finish(outcome_from(outcome)))
    }

    fn end_of_stream(&self) -> Vec<String> {
        let mut lines = self.finish_input();
        let (outcome, message_id) = self.mapper(|it| {
            (
                turn_outcome(it.decoded_chunks(), it.saw_done(), it.saw_finish_reason()),
                it.error_message_id(),
            )
        });
        let ended = match outcome {
            TurnOutcome::NotAChatStream => Some((
                ErrorReason::NotAChatStream,
                ErrorCode::Decode,
                "stream ended with zero decodable chat-completion chunks",
            )),
            TurnOutcome::Dropped => Some((
                ErrorReason::ConnectionDropped,
                ErrorCode::Network,
                M::DROPPED,
            )),
            TurnOutcome::Completed => None,
        };
        if let Some((reason, code, underlying)) = ended {
            lines.push(json_line(&crate::event::error_event(
                reason,
                code,
                sentence_for(reason).unwrap_or_default().to_string(),
                Some(underlying.to_string()),
                message_id.map(|id| id.0),
            )));
        }
        lines.extend(self.finish(outcome.as_finish()));
        lines
    }

    fn answer_gone(&self) -> Vec<String> {
        let mut lines = self.finish_input();
        let message_id = self.mapper(|it| it.error_message_id());
        lines.push(json_line(&crate::chat_resume::answer_gone_event(
            message_id.map(|id| id.0),
        )));
        lines.extend(self.finish("failed"));
        lines
    }

    fn fail(&self, failure: &ChatFailure, attempts: u32) -> Vec<String> {
        let error = self.mapper(|it| it.failure(failure, attempts));
        let mut lines = vec![json_line(&SessionEvent::Error(error))];
        lines.extend(self.finish("failed"));
        lines
    }
}

macro_rules! turn_decoder {
    ($name:ident, $mapper:ident) => {
        #[derive(uniffi::Object)]
        pub struct $name {
            turn: MappedTurn<$mapper>,
        }

        #[uniffi::export]
        impl $name {
            #[uniffi::constructor]
            pub fn new(assistant_message_id: String, requested_model: String) -> Self {
                $name {
                    turn: MappedTurn::new($mapper::new(
                        assistant_message_id.into(),
                        requested_model,
                    )),
                }
            }

            pub fn push(&self, bytes: Vec<u8>) -> Vec<String> {
                self.turn.push(&bytes)
            }

            pub fn finish_input(&self) -> Vec<String> {
                self.turn.finish_input()
            }

            pub fn finish(&self, outcome: String) -> Vec<String> {
                self.turn.finish(&outcome)
            }

            pub fn decoded_chunks(&self) -> u32 {
                self.turn.mapper(|it| it.decoded_chunks())
            }

            pub fn saw_done(&self) -> bool {
                self.turn.mapper(|it| it.saw_done())
            }

            pub fn saw_finish_reason(&self) -> bool {
                self.turn.mapper(|it| it.saw_finish_reason())
            }

            pub fn error_message_id(&self) -> Option<String> {
                self.turn.mapper(|it| it.error_message_id()).map(|id| id.0)
            }

            pub fn end_of_stream(&self) -> Vec<String> {
                self.turn.end_of_stream()
            }

            pub fn answer_gone(&self) -> Vec<String> {
                self.turn.answer_gone()
            }

            pub fn fail(&self, failure: ChatFailure, attempts: u32) -> Vec<String> {
                self.turn.fail(&failure, attempts)
            }
        }
    };
}

turn_decoder!(ChatStreamDecoder, ChatStreamMapper);
turn_decoder!(AnthropicStreamDecoder, AnthropicStreamMapper);

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SseFrame {
    pub data: String,
    pub id: Option<String>,
}

#[derive(uniffi::Object)]
pub struct SseFrameDecoder {
    inner: Mutex<SseParser>,
}

impl Default for SseFrameDecoder {
    fn default() -> Self {
        SseFrameDecoder {
            inner: Mutex::new(SseParser::new()),
        }
    }
}

#[uniffi::export]
impl SseFrameDecoder {
    #[uniffi::constructor]
    pub fn new() -> Self {
        SseFrameDecoder {
            inner: Mutex::new(SseParser::new()),
        }
    }

    pub fn push(&self, bytes: Vec<u8>) -> Vec<SseFrame> {
        let mut parser = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        parser.feed(&bytes).into_iter().map(frame).collect()
    }

    pub fn finish(&self) -> Vec<SseFrame> {
        let mut parser = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        parser.finish().into_iter().map(frame).collect()
    }

    pub fn overflowed(&self) -> bool {
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .overflowed()
    }
}

fn frame(sse: ServerSentEvent) -> SseFrame {
    SseFrame {
        data: sse.data,
        id: sse.last_event_id,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TurnOutcome {
    NotAChatStream,
    Dropped,
    Completed,
}

impl TurnOutcome {
    pub fn as_finish(self) -> &'static str {
        match self {
            Self::Completed => "completed",
            Self::NotAChatStream | Self::Dropped => "failed",
        }
    }
}

pub fn turn_outcome(decoded_chunks: u32, saw_done: bool, saw_finish_reason: bool) -> TurnOutcome {
    if decoded_chunks == 0 && !saw_done {
        return TurnOutcome::NotAChatStream;
    }
    if !saw_done && !saw_finish_reason {
        return TurnOutcome::Dropped;
    }
    TurnOutcome::Completed
}

#[cfg(test)]
mod turn_outcome_tests {
    use super::*;

    #[test]
    fn every_combination_has_the_answer_both_clients_expect() {
        let cases = [
            (0, false, false, TurnOutcome::NotAChatStream),
            (0, false, true, TurnOutcome::NotAChatStream),
            (0, true, false, TurnOutcome::Completed),
            (0, true, true, TurnOutcome::Completed),
            (5, false, false, TurnOutcome::Dropped),
            (5, false, true, TurnOutcome::Completed),
            (5, true, false, TurnOutcome::Completed),
            (5, true, true, TurnOutcome::Completed),
        ];
        for (chunks, done, finish, expected) in cases {
            assert_eq!(
                turn_outcome(chunks, done, finish),
                expected,
                "chunks={chunks} done={done} finish_reason={finish}"
            );
        }
    }

    #[test]
    fn a_stream_that_stops_mid_answer_is_not_a_finished_one() {
        assert_eq!(turn_outcome(12, false, false), TurnOutcome::Dropped);
        assert_eq!(TurnOutcome::Dropped.as_finish(), "failed");
    }

    #[test]
    fn an_empty_stream_that_said_done_is_completed() {
        assert_eq!(turn_outcome(0, true, false), TurnOutcome::Completed);
    }
}
