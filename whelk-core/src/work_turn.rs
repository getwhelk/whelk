use crate::event::{Role, StopReason, ToolCallStatus};
use crate::projection::{Segment, TranscriptMessage, TranscriptState};

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum StepShape {
    Text,
    Reasoning,
    Tool { finished: bool, failed: bool },
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct MessageShape {
    pub assistant: bool,
    pub streaming: bool,
    pub stopped: bool,
    pub steps: Vec<StepShape>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum TurnPhase {
    Working,
    RunningTool,
    AwaitingApproval,
    Done,
    Stopped,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct StepRef {
    pub message: u32,
    pub step: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct WorkTurn {
    pub first_message: u32,
    pub last_message: u32,
    pub tools: u32,
    pub failed: u32,
    pub phase: TurnPhase,
    pub live_tool: Option<StepRef>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct MessageFold {
    pub turn: Option<WorkTurn>,
    pub folded: bool,
    pub ends_turn: bool,
    pub answer_steps: Vec<u32>,
}

#[uniffi::export]
pub fn fold_work_turns(
    messages: Vec<MessageShape>,
    turn_running: bool,
    approval_pending: bool,
) -> Vec<MessageFold> {
    let mut folds = vec![MessageFold::default(); messages.len()];
    let mut start = 0;
    while start < messages.len() {
        if !messages[start].assistant {
            start += 1;
            continue;
        }
        let end = (start..messages.len())
            .find(|&index| !messages[index].assistant)
            .unwrap_or(messages.len());
        let live = end == messages.len()
            && (turn_running || messages[end - 1].streaming || approval_pending);
        fold_turn(&messages, start..end, live, approval_pending, &mut folds);
        start = end;
    }
    folds
}

fn fold_turn(
    messages: &[MessageShape],
    range: std::ops::Range<usize>,
    live: bool,
    approval_pending: bool,
    folds: &mut [MessageFold],
) {
    let tools: Vec<(StepRef, bool, bool)> = range
        .clone()
        .flat_map(|message| {
            messages[message]
                .steps
                .iter()
                .enumerate()
                .filter_map(move |(step, shape)| match *shape {
                    StepShape::Tool { finished, failed } => Some((
                        StepRef {
                            message: message as u32,
                            step: step as u32,
                        },
                        finished,
                        failed,
                    )),
                    _ => None,
                })
        })
        .collect();
    let Some(&(last_tool, last_finished, _)) = tools.last() else {
        return;
    };
    let phase = match () {
        _ if live && approval_pending => TurnPhase::AwaitingApproval,
        _ if live && !last_finished => TurnPhase::RunningTool,
        _ if live => TurnPhase::Working,
        _ if range.clone().any(|message| messages[message].stopped) => TurnPhase::Stopped,
        _ => TurnPhase::Done,
    };
    folds[range.start].turn = Some(WorkTurn {
        first_message: range.start as u32,
        last_message: (range.end - 1) as u32,
        tools: tools.len() as u32,
        failed: tools.iter().filter(|(_, _, failed)| *failed).count() as u32,
        phase,
        live_tool: (phase == TurnPhase::RunningTool).then_some(last_tool),
    });
    for message in range.clone() {
        let fold = &mut folds[message];
        fold.folded = true;
        fold.ends_turn = message == range.end - 1;
        fold.answer_steps = messages[message]
            .steps
            .iter()
            .enumerate()
            .filter(|(step, shape)| {
                **shape == StepShape::Text
                    && (message as u32, *step as u32) > (last_tool.message, last_tool.step)
            })
            .map(|(step, _)| step as u32)
            .collect();
    }
}

pub fn message_shape(message: &TranscriptMessage) -> MessageShape {
    MessageShape {
        assistant: message.role == Role::Assistant,
        streaming: message.is_streaming(),
        stopped: message.error.is_some() || message.stop_reason == Some(StopReason::Cancelled),
        steps: message
            .segments
            .iter()
            .map(|segment| match segment {
                Segment::Text(_) => StepShape::Text,
                Segment::Reasoning(_) => StepShape::Reasoning,
                Segment::ToolCall(call) => StepShape::Tool {
                    finished: call.status.is_some(),
                    failed: call.status == Some(ToolCallStatus::Failed),
                },
            })
            .collect(),
    }
}

pub fn work_turns(state: &TranscriptState) -> Vec<MessageFold> {
    fold_work_turns(
        state.messages.iter().map(message_shape).collect(),
        state.turn_running(),
        state.pending_permission.is_some(),
    )
}

pub fn answer_text(state: &TranscriptState, folds: &[MessageFold], turn: &WorkTurn) -> String {
    (turn.first_message..=turn.last_message)
        .flat_map(|index| {
            let message = &state.messages[index as usize];
            folds[index as usize]
                .answer_steps
                .iter()
                .filter_map(|&step| match message.segments.get(step as usize) {
                    Some(Segment::Text(text)) => Some(text.as_str()),
                    _ => None,
                })
        })
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TurnProgress {
    pub elapsed_ms: i64,
    pub time_to_first_token_ms: Option<i64>,
    pub output_tokens: Option<u32>,
    pub tokens_per_second: Option<f64>,
    pub finished: bool,
}

pub fn turn_progress(message: &TranscriptMessage, now_ms: i64) -> Option<TurnProgress> {
    if message.role != Role::Assistant {
        return None;
    }
    let started = message.started_at_ms?;
    let finished = !message.is_streaming();
    let end = message.ended_at_ms.unwrap_or(now_ms);
    let elapsed_ms = (end - started).max(0);
    let time_to_first_token_ms = message
        .first_delta_at_ms
        .map(|first| (first - started).max(0));
    let final_tokens = message
        .usage
        .as_ref()
        .and_then(|usage| usage.completion_tokens)
        .filter(|&tokens| tokens > 0)
        .map(|tokens| tokens as u32);
    let output_tokens = if finished {
        final_tokens.or(message.output_tokens)
    } else {
        message.output_tokens
    };
    let tokens_per_second = match (message.first_delta_at_ms, output_tokens) {
        (Some(first), Some(tokens)) if tokens > 0 => {
            let seconds = (end - first).max(0) as f64 / 1000.0;
            (seconds > 0.0).then_some(tokens as f64 / seconds)
        }
        _ => None,
    };
    Some(TurnProgress {
        elapsed_ms,
        time_to_first_token_ms,
        output_tokens,
        tokens_per_second,
        finished,
    })
}

pub fn progress_label(message: &TranscriptMessage, now_ms: i64) -> Option<String> {
    let progress = turn_progress(message, now_ms)?;
    if progress.finished {
        let stopped = message.error.is_some()
            || matches!(
                message.stop_reason,
                Some(StopReason::Error) | Some(StopReason::Cancelled)
            );
        if stopped {
            return Some("Stopped".to_string());
        }
    }
    let rate = |tokens: u32| match progress.tokens_per_second {
        Some(rate) if rate > 0.0 => format!("{tokens} tok · {rate:.0} tok/s"),
        _ => format!("{tokens} tok"),
    };
    match (
        progress.finished,
        progress.time_to_first_token_ms,
        progress.output_tokens,
    ) {
        (false, None, _) => Some(format!("{:.1}s", progress.elapsed_ms as f64 / 1000.0)),
        (_, _, Some(tokens)) => Some(rate(tokens)),
        (false, Some(_), None) => Some(format!("{:.1}s", progress.elapsed_ms as f64 / 1000.0)),
        (true, _, None) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn user() -> MessageShape {
        MessageShape {
            assistant: false,
            streaming: false,
            stopped: false,
            steps: vec![StepShape::Text],
        }
    }

    fn assistant(steps: Vec<StepShape>) -> MessageShape {
        MessageShape {
            assistant: true,
            streaming: false,
            stopped: false,
            steps,
        }
    }

    const DONE: StepShape = StepShape::Tool {
        finished: true,
        failed: false,
    };
    const FAILED: StepShape = StepShape::Tool {
        finished: true,
        failed: true,
    };
    const RUNNING: StepShape = StepShape::Tool {
        finished: false,
        failed: false,
    };

    fn assistant_message(
        started: Option<i64>,
        first_delta: Option<i64>,
        ended: Option<i64>,
        output_tokens: Option<u32>,
        completion_tokens: Option<i64>,
        stop_reason: Option<StopReason>,
    ) -> TranscriptMessage {
        TranscriptMessage {
            id: crate::event::MessageId("a1".into()),
            role: Role::Assistant,
            model: None,
            server: None,
            supersedes: None,
            segments: Vec::new(),
            stop_reason,
            usage: completion_tokens.map(|tokens| crate::event::TokenUsage {
                prompt_tokens: None,
                completion_tokens: Some(tokens),
                total_tokens: None,
            }),
            error: None,
            started_at_ms: started,
            first_delta_at_ms: first_delta,
            ended_at_ms: ended,
            output_tokens,
            mentions: Vec::new(),
        }
    }

    #[test]
    fn progress_before_the_first_token_is_a_processing_state() {
        let message = assistant_message(Some(1_000), None, None, None, None, None);
        let progress = turn_progress(&message, 3_000).expect("an assistant turn");
        assert_eq!(progress.elapsed_ms, 2_000);
        assert_eq!(progress.time_to_first_token_ms, None);
        assert_eq!(progress.output_tokens, None);
        assert_eq!(progress.tokens_per_second, None);
        assert!(!progress.finished);
    }

    #[test]
    fn progress_while_generating_reads_the_live_token_rate() {
        let message = assistant_message(Some(1_000), Some(1_200), None, Some(10), None, None);
        let progress = turn_progress(&message, 3_200).expect("an assistant turn");
        assert_eq!(progress.time_to_first_token_ms, Some(200));
        assert_eq!(progress.output_tokens, Some(10));
        assert_eq!(progress.tokens_per_second, Some(5.0));
        assert!(!progress.finished);
    }

    #[test]
    fn progress_on_completion_uses_the_final_usage_and_the_generation_window() {
        let message = assistant_message(
            Some(1_000),
            Some(1_200),
            Some(2_200),
            Some(10),
            Some(20),
            Some(StopReason::Natural),
        );
        let progress = turn_progress(&message, 9_999).expect("an assistant turn");
        assert!(progress.finished);
        assert_eq!(progress.elapsed_ms, 1_200);
        assert_eq!(
            progress.output_tokens,
            Some(20),
            "the final usage wins over the last live delta count"
        );
        assert_eq!(progress.tokens_per_second, Some(20.0));
    }

    #[test]
    fn a_user_message_has_no_progress() {
        let mut message = assistant_message(Some(1), None, None, None, None, None);
        message.role = Role::User;
        assert!(turn_progress(&message, 2).is_none());
    }

    #[test]
    fn the_progress_label_follows_the_turn_from_processing_to_done_to_stopped() {
        let processing = assistant_message(Some(1_000), None, None, None, None, None);
        assert_eq!(progress_label(&processing, 3_000).as_deref(), Some("2.0s"));

        let generating = assistant_message(Some(1_000), Some(1_200), None, Some(10), None, None);
        assert_eq!(
            progress_label(&generating, 3_200).as_deref(),
            Some("10 tok · 5 tok/s")
        );

        let done = assistant_message(
            Some(1_000),
            Some(1_200),
            Some(2_200),
            Some(10),
            Some(20),
            Some(StopReason::Natural),
        );
        assert_eq!(
            progress_label(&done, 9_999).as_deref(),
            Some("20 tok · 20 tok/s")
        );

        let stopped = assistant_message(
            Some(1_000),
            Some(1_200),
            Some(2_200),
            Some(10),
            None,
            Some(StopReason::Cancelled),
        );
        assert_eq!(progress_label(&stopped, 9_999).as_deref(), Some("Stopped"));
    }

    #[test]
    fn a_turn_without_tools_is_not_folded() {
        let folds = fold_work_turns(vec![user(), assistant(vec![StepShape::Text])], false, false);
        assert!(folds.iter().all(|fold| !fold.folded && fold.turn.is_none()));
    }

    #[test]
    fn the_text_after_the_last_tool_is_the_answer_across_rounds() {
        let folds = fold_work_turns(
            vec![
                user(),
                assistant(vec![StepShape::Text, DONE]),
                assistant(vec![StepShape::Reasoning, FAILED, StepShape::Text]),
                assistant(vec![StepShape::Reasoning, StepShape::Text]),
            ],
            false,
            false,
        );
        let turn = folds[1]
            .turn
            .expect("the first assistant message holds the summary");
        assert_eq!((turn.first_message, turn.last_message), (1, 3));
        assert_eq!((turn.tools, turn.failed), (2, 1));
        assert_eq!(turn.phase, TurnPhase::Done);
        assert!(
            folds[1].answer_steps.is_empty(),
            "narration before a tool is activity"
        );
        assert_eq!(folds[2].answer_steps, vec![2]);
        assert_eq!(
            folds[3].answer_steps,
            vec![1],
            "reasoning after the last tool stays in the timeline"
        );
        assert!(folds[3].ends_turn && !folds[2].ends_turn);
        assert!(folds[2].turn.is_none());
    }

    #[test]
    fn a_user_message_starts_a_new_turn() {
        let folds = fold_work_turns(
            vec![
                user(),
                assistant(vec![DONE, StepShape::Text]),
                user(),
                assistant(vec![StepShape::Text]),
            ],
            false,
            false,
        );
        assert!(folds[1].turn.is_some());
        assert!(
            !folds[3].folded,
            "a later turn with no tool reads as plain chat"
        );
    }

    #[test]
    fn the_live_turn_names_the_tool_that_runs() {
        let mut last = assistant(vec![StepShape::Text, RUNNING]);
        last.streaming = true;
        let folds = fold_work_turns(vec![user(), last], true, false);
        let turn = folds[1].turn.expect("a summary");
        assert_eq!(turn.phase, TurnPhase::RunningTool);
        assert_eq!(
            turn.live_tool,
            Some(StepRef {
                message: 1,
                step: 1
            })
        );
    }

    #[test]
    fn a_pending_approval_belongs_to_the_live_turn_only() {
        let folds = fold_work_turns(
            vec![
                user(),
                assistant(vec![DONE, StepShape::Text]),
                user(),
                assistant(vec![RUNNING]),
            ],
            true,
            true,
        );
        assert_eq!(folds[1].turn.expect("first").phase, TurnPhase::Done);
        assert_eq!(
            folds[3].turn.expect("live").phase,
            TurnPhase::AwaitingApproval
        );
    }

    #[test]
    fn a_stopped_turn_says_so_and_a_turn_between_rounds_still_works() {
        let mut stopped = assistant(vec![DONE]);
        stopped.stopped = true;
        let folds = fold_work_turns(vec![user(), stopped], false, false);
        assert_eq!(folds[1].turn.expect("a summary").phase, TurnPhase::Stopped);
        let between = fold_work_turns(vec![user(), assistant(vec![DONE])], true, false);
        assert_eq!(
            between[1].turn.expect("a summary").phase,
            TurnPhase::Working
        );
    }
}
