use std::collections::{HashMap, HashSet};

use crate::event::{MessageId, SessionEvent, StopReason};
use crate::projection::TimedEvent;

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct ModelMetrics {
    pub server: Option<String>,
    pub model: Option<String>,
    pub turns: u32,
    pub errored_turns: u32,
    pub prompt_tokens: i64,
    pub completion_tokens: i64,
    pub total_tokens: i64,
    pub latency_sample_count: u32,
    pub total_latency_ms: i64,
    pub ttft_sample_count: u32,
    pub total_ttft_ms: i64,
}

impl ModelMetrics {
    fn new(server: Option<String>, model: Option<String>) -> Self {
        Self {
            server,
            model,
            turns: 0,
            errored_turns: 0,
            prompt_tokens: 0,
            completion_tokens: 0,
            total_tokens: 0,
            latency_sample_count: 0,
            total_latency_ms: 0,
            ttft_sample_count: 0,
            total_ttft_ms: 0,
        }
    }
}

#[derive(Default)]
struct Turn {
    server: Option<String>,
    model: Option<String>,
    start_ms: Option<i64>,
    first_byte_ms: Option<i64>,
    end_ms: Option<i64>,
    errored: bool,
    prompt_tokens: i64,
    completion_tokens: i64,
    total_tokens: i64,
}

fn adding(a: i64, b: i64) -> i64 {
    a.saturating_add(b)
}

#[uniffi::export]
pub fn fold_metrics(events: Vec<TimedEvent>) -> Option<Vec<ModelMetrics>> {
    let mut turns: HashMap<MessageId, Turn> = HashMap::new();
    let mut order: Vec<MessageId> = Vec::new();
    let mut superseded: HashSet<MessageId> = HashSet::new();

    for row in &events {
        let Ok(event) = serde_json::from_str::<SessionEvent>(&row.event_json) else {
            return None;
        };
        match event {
            SessionEvent::MessageStart(start) => {
                if let Some(old) = start.supersedes {
                    superseded.insert(old);
                }
                if !matches!(start.role, crate::event::Role::Assistant) {
                    continue;
                }
                if let Some(turn) = turns.get_mut(&start.message_id) {
                    turn.server = start.server;
                    turn.model = start.model;
                } else {
                    order.push(start.message_id.clone());
                    turns.insert(
                        start.message_id,
                        Turn {
                            server: start.server,
                            model: start.model,
                            start_ms: row.timestamp_ms,
                            ..Turn::default()
                        },
                    );
                }
            }
            SessionEvent::MessageDelta(delta) => {
                if let Some(turn) = turns.get_mut(&delta.message_id) {
                    if turn.first_byte_ms.is_none() {
                        turn.first_byte_ms = row.timestamp_ms;
                    }
                }
            }
            SessionEvent::MessageEnd(end) => {
                if let Some(turn) = turns.get_mut(&end.message_id) {
                    turn.end_ms = row.timestamp_ms;
                    if matches!(end.stop_reason, StopReason::Error) {
                        turn.errored = true;
                    }
                    if let Some(usage) = end.usage {
                        let prompt = usage.prompt_tokens.unwrap_or(0);
                        let completion = usage.completion_tokens.unwrap_or(0);
                        turn.prompt_tokens = adding(turn.prompt_tokens, prompt);
                        turn.completion_tokens = adding(turn.completion_tokens, completion);
                        turn.total_tokens = adding(
                            turn.total_tokens,
                            usage
                                .total_tokens
                                .unwrap_or_else(|| adding(prompt, completion)),
                        );
                    }
                }
            }
            SessionEvent::Error(error) => {
                if let Some(id) = error.message_id {
                    if let Some(turn) = turns.get_mut(&id) {
                        turn.errored = true;
                    }
                }
            }
            _ => {}
        }
    }

    let mut buckets: HashMap<(Option<String>, Option<String>), ModelMetrics> = HashMap::new();
    for message_id in &order {
        if superseded.contains(message_id) {
            continue;
        }
        let Some(turn) = turns.get(message_id) else {
            continue;
        };
        let key = (turn.server.clone(), turn.model.clone());
        let metrics = buckets
            .entry(key)
            .or_insert_with(|| ModelMetrics::new(turn.server.clone(), turn.model.clone()));
        metrics.turns += 1;
        if turn.errored {
            metrics.errored_turns += 1;
        }
        metrics.prompt_tokens = adding(metrics.prompt_tokens, turn.prompt_tokens);
        metrics.completion_tokens = adding(metrics.completion_tokens, turn.completion_tokens);
        metrics.total_tokens = adding(metrics.total_tokens, turn.total_tokens);
        if let (Some(start), Some(end)) = (turn.start_ms, turn.end_ms) {
            metrics.total_latency_ms = adding(metrics.total_latency_ms, end - start);
            metrics.latency_sample_count += 1;
        }
        if let (Some(start), Some(first)) = (turn.start_ms, turn.first_byte_ms) {
            metrics.total_ttft_ms = adding(metrics.total_ttft_ms, first - start);
            metrics.ttft_sample_count += 1;
        }
    }

    let mut out: Vec<ModelMetrics> = buckets.into_values().collect();
    out.sort_by(|a, b| {
        let model = a.model.clone().unwrap_or_default();
        let other = b.model.clone().unwrap_or_default();
        model.cmp(&other).then_with(|| {
            a.server
                .clone()
                .unwrap_or_default()
                .cmp(&b.server.clone().unwrap_or_default())
        })
    });
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(at: Option<i64>, json: &str) -> TimedEvent {
        TimedEvent {
            timestamp_ms: at,
            event_json: json.to_string(),
        }
    }

    fn start(id: &str, model: &str, at: i64) -> TimedEvent {
        row(
            Some(at),
            &format!(
                r#"{{"type":"message_start","message_id":"{id}","role":"assistant","model":"{model}"}}"#
            ),
        )
    }

    fn delta(id: &str, at: i64) -> TimedEvent {
        row(
            Some(at),
            &format!(
                r#"{{"type":"message_delta","message_id":"{id}","channel":"text","text":"x"}}"#
            ),
        )
    }

    fn end(id: &str, at: i64, prompt: i64, completion: i64) -> TimedEvent {
        row(
            Some(at),
            &format!(
                r#"{{"type":"message_end","message_id":"{id}","stop_reason":"natural","usage":{{"prompt_tokens":{prompt},"completion_tokens":{completion}}}}}"#
            ),
        )
    }

    #[test]
    fn a_turn_becomes_one_bucket_with_its_tokens_and_samples() {
        let metrics = fold_metrics(vec![
            start("m1", "gpt-4o", 1_000),
            delta("m1", 1_200),
            end("m1", 1_900, 30, 70),
        ])
        .unwrap();
        assert_eq!(metrics.len(), 1);
        let one = &metrics[0];
        assert_eq!(one.turns, 1);
        assert_eq!(one.prompt_tokens, 30);
        assert_eq!(one.completion_tokens, 70);
        assert_eq!(one.total_tokens, 100);
        assert_eq!(one.total_latency_ms, 900);
        assert_eq!(one.latency_sample_count, 1);
        assert_eq!(one.total_ttft_ms, 200);
        assert_eq!(one.ttft_sample_count, 1);
        assert_eq!(one.errored_turns, 0);
    }

    #[test]
    fn a_superseded_turn_is_not_counted() {
        let metrics = fold_metrics(vec![
            start("m1", "gpt-4o", 1_000),
            end("m1", 1_500, 10, 10),
            row(
                Some(1_600),
                r#"{"type":"message_start","message_id":"u2","role":"user","supersedes":"m1"}"#,
            ),
            start("m2", "gpt-4o", 1_700),
            end("m2", 2_000, 20, 20),
        ])
        .unwrap();
        assert_eq!(metrics.len(), 1);
        assert_eq!(
            metrics[0].turns, 1,
            "the retried turn is the only one counted"
        );
        assert_eq!(metrics[0].prompt_tokens, 20);
    }

    #[test]
    fn an_error_marks_the_turn_and_leaves_ttft_unsampled() {
        let metrics = fold_metrics(vec![
            start("m1", "gpt-4o", 1_000),
            row(
                Some(1_100),
                r#"{"type":"error","code":"network","message":"gone","message_id":"m1"}"#,
            ),
            end("m1", 1_200, 5, 0),
        ])
        .unwrap();
        assert_eq!(metrics[0].errored_turns, 1);
        assert_eq!(metrics[0].ttft_sample_count, 0);
        assert_eq!(metrics[0].latency_sample_count, 1);
    }

    #[test]
    fn a_turn_that_ends_in_error_is_errored_without_an_error_event() {
        let metrics = fold_metrics(vec![
            start("m1", "gpt-4o", 1_000),
            delta("m1", 1_100),
            row(
                Some(1_500),
                r#"{"type":"message_end","message_id":"m1","stop_reason":"error"}"#,
            ),
        ])
        .unwrap();
        assert_eq!(metrics[0].turns, 1);
        assert_eq!(metrics[0].errored_turns, 1);
        assert_eq!(metrics[0].latency_sample_count, 1);
    }

    #[test]
    fn a_row_without_a_time_contributes_no_sample() {
        let metrics = fold_metrics(vec![
            row(
                None,
                r#"{"type":"message_start","message_id":"m1","role":"assistant","model":"gpt-4o"}"#,
            ),
            delta("m1", 1_200),
            end("m1", 1_900, 1, 1),
        ])
        .unwrap();
        assert_eq!(metrics[0].turns, 1);
        assert_eq!(metrics[0].latency_sample_count, 0);
        assert_eq!(metrics[0].ttft_sample_count, 0);
    }

    #[test]
    fn buckets_sort_by_model_then_server() {
        let metrics = fold_metrics(vec![
            start("m1", "zeta", 1),
            end("m1", 2, 1, 1),
            start("m2", "alpha", 3),
            end("m2", 4, 1, 1),
        ])
        .unwrap();
        assert_eq!(metrics[0].model.as_deref(), Some("alpha"));
        assert_eq!(metrics[1].model.as_deref(), Some("zeta"));
    }

    #[test]
    fn an_unreadable_line_refuses_the_batch() {
        assert_eq!(
            fold_metrics(vec![
                start("m1", "gpt-4o", 1),
                row(Some(2), "{not json"),
                end("m1", 3, 1, 1),
            ]),
            None
        );

        assert_eq!(fold_metrics(vec![]), Some(Vec::new()));
    }

    #[test]
    fn turns_on_one_model_accumulate() {
        let metrics = fold_metrics(vec![
            start("m1", "gpt-4o", 1_000),
            end("m1", 1_500, 10, 10),
            start("m2", "gpt-4o", 2_000),
            end("m2", 2_800, 20, 30),
        ])
        .unwrap();
        assert_eq!(metrics.len(), 1);
        assert_eq!(metrics[0].turns, 2);
        assert_eq!(metrics[0].prompt_tokens, 30);
        assert_eq!(metrics[0].completion_tokens, 40);
        assert_eq!(metrics[0].total_latency_ms, 1_300);
        assert_eq!(metrics[0].latency_sample_count, 2);
    }
}
