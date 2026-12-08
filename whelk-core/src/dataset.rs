use crate::event::{Channel, MessageId, Role, SessionEvent, Verdict, VerdictKind};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

pub const DATASET_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DatasetRow {
    pub version: u32,
    pub message_id: MessageId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt: Option<String>,
    pub response: String,
    pub verdict: VerdictKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub correction: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub route: Option<String>,
    #[serde(default)]
    pub sources: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approver: Option<String>,
    pub judged_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PreferencePair {
    pub version: u32,
    pub message_id: MessageId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt: Option<String>,
    pub chosen: String,
    pub rejected: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approver: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Dataset {
    pub rows: Vec<DatasetRow>,
    pub pairs: Vec<PreferencePair>,
}

impl Dataset {
    pub fn to_jsonl(&self) -> String {
        let mut out = String::new();
        for row in &self.rows {
            if let Ok(mut value) = serde_json::to_value(row) {
                if let Some(map) = value.as_object_mut() {
                    map.insert("kind".into(), serde_json::Value::String("row".into()));
                }
                out.push_str(&value.to_string());
                out.push('\n');
            }
        }
        for pair in &self.pairs {
            if let Ok(mut value) = serde_json::to_value(pair) {
                if let Some(map) = value.as_object_mut() {
                    map.insert("kind".into(), serde_json::Value::String("pair".into()));
                }
                out.push_str(&value.to_string());
                out.push('\n');
            }
        }
        out
    }
}

#[derive(Default)]
struct Answer {
    text: String,
    model: Option<String>,
    prompt_before: Option<String>,
    tool_results: HashMap<String, String>,
}

pub fn fold_dataset<'a>(events: impl IntoIterator<Item = (i64, &'a SessionEvent)>) -> Dataset {
    let mut answers: HashMap<MessageId, Answer> = HashMap::new();
    let mut last_user_text: Option<String> = None;
    let mut current_user: Option<MessageId> = None;
    let mut verdicts: Vec<(i64, Verdict)> = Vec::new();
    let mut tool_owner: HashMap<String, MessageId> = HashMap::new();

    for (at, event) in events {
        match event {
            SessionEvent::MessageStart(start) => match start.role {
                Role::User => {
                    current_user = Some(start.message_id.clone());
                    last_user_text = Some(String::new());
                }
                Role::Assistant => {
                    current_user = None;
                    answers.insert(
                        start.message_id.clone(),
                        Answer {
                            model: start.model.clone(),
                            prompt_before: last_user_text.clone(),
                            ..Answer::default()
                        },
                    );
                }
                _ => {}
            },
            SessionEvent::MessageDelta(delta) => {
                if delta.channel != Channel::Text {
                    continue;
                }
                if current_user.as_ref() == Some(&delta.message_id) {
                    if let Some(text) = last_user_text.as_mut() {
                        text.push_str(&delta.text);
                    }
                } else if let Some(answer) = answers.get_mut(&delta.message_id) {
                    answer.text.push_str(&delta.text);
                }
            }
            SessionEvent::ToolCallStart(start) => {
                tool_owner.insert(start.tool_call_id.0.clone(), start.message_id.clone());
            }
            SessionEvent::ToolCallEnd(end) => {
                if let Some(owner) = tool_owner.get(&end.tool_call_id.0.clone()) {
                    if let Some(answer) = answers.get_mut(owner) {
                        answer.tool_results.insert(
                            end.tool_call_id.0.clone(),
                            end.result.clone().unwrap_or_default(),
                        );
                    }
                }
            }
            SessionEvent::Verdict(verdict) => verdicts.push((at, verdict.clone())),
            _ => {}
        }
    }

    let mut dataset = Dataset::default();
    for (at, verdict) in verdicts {
        let answer = answers.get(&verdict.message_id);
        let response = match (&verdict.tool_call_id, answer) {
            (Some(tool), Some(answer)) => {
                answer.tool_results.get(tool).cloned().unwrap_or_default()
            }
            (None, Some(answer)) => answer.text.clone(),
            _ => String::new(),
        };
        let prompt = verdict
            .prompt
            .clone()
            .or_else(|| answer.and_then(|a| a.prompt_before.clone()))
            .filter(|p| !p.is_empty());
        let model = verdict
            .model
            .clone()
            .or_else(|| answer.and_then(|a| a.model.clone()));
        dataset.rows.push(DatasetRow {
            version: DATASET_VERSION,
            message_id: verdict.message_id.clone(),
            tool_call_id: verdict.tool_call_id.clone(),
            prompt: prompt.clone(),
            response: response.clone(),
            verdict: verdict.verdict,
            correction: verdict.correction.clone(),
            model: model.clone(),
            route: verdict.route.clone(),
            sources: verdict.sources.clone(),
            approver: verdict.approver.clone(),
            judged_at_ms: at,
        });
        if let Some(correction) = verdict.correction.as_ref().filter(|c| !c.trim().is_empty()) {
            dataset.pairs.push(PreferencePair {
                version: DATASET_VERSION,
                message_id: verdict.message_id.clone(),
                prompt,
                chosen: correction.clone(),
                rejected: response,
                model,
                approver: verdict.approver.clone(),
            });
        }
    }
    dataset
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::{MessageDelta, MessageEnd, MessageStart, StopReason};

    fn user(id: &str, text: &str) -> Vec<SessionEvent> {
        vec![
            SessionEvent::MessageStart(MessageStart {
                message_id: id.into(),
                role: Role::User,
                model: None,
                server: None,
                supersedes: None,
                access: None,
            }),
            SessionEvent::MessageDelta(MessageDelta {
                message_id: id.into(),
                channel: Channel::Text,
                text: text.into(),
                output_tokens: None,
            }),
            SessionEvent::MessageEnd(MessageEnd {
                message_id: id.into(),
                stop_reason: StopReason::Natural,
                usage: None,
            }),
        ]
    }

    fn assistant(id: &str, model: &str, text: &str) -> Vec<SessionEvent> {
        vec![
            SessionEvent::MessageStart(MessageStart {
                message_id: id.into(),
                role: Role::Assistant,
                model: Some(model.into()),
                server: None,
                supersedes: None,
                access: None,
            }),
            SessionEvent::MessageDelta(MessageDelta {
                message_id: id.into(),
                channel: Channel::Text,
                text: text.into(),
                output_tokens: None,
            }),
            SessionEvent::MessageEnd(MessageEnd {
                message_id: id.into(),
                stop_reason: StopReason::Natural,
                usage: None,
            }),
            SessionEvent::Done,
        ]
    }

    #[test]
    fn a_judged_answer_is_a_row_and_a_correction_is_a_pair() {
        let mut log: Vec<SessionEvent> = Vec::new();
        log.extend(user("u1", "what is a whelk"));
        log.extend(assistant("a1", "box/qwen3", "a fish"));
        log.push(SessionEvent::Verdict(Verdict {
            message_id: "a1".into(),
            tool_call_id: None,
            verdict: VerdictKind::Corrected,
            correction: Some("a sea snail".into()),
            prompt: None,
            approver: Some("seat:dg".into()),
            model: None,
            route: Some("whelk/general".into()),
            sources: vec!["notion".into()],
        }));
        log.extend(user("u2", "and a limpet"));
        log.extend(assistant("a2", "box/qwen3", "also a snail"));
        log.push(SessionEvent::Verdict(Verdict {
            message_id: "a2".into(),
            tool_call_id: None,
            verdict: VerdictKind::Accept,
            correction: None,
            prompt: None,
            approver: None,
            model: None,
            route: None,
            sources: Vec::new(),
        }));

        let dataset = fold_dataset(log.iter().enumerate().map(|(i, e)| (i as i64, e)));
        assert_eq!(dataset.rows.len(), 2);
        let first = &dataset.rows[0];
        assert_eq!(first.prompt.as_deref(), Some("what is a whelk"));
        assert_eq!(first.response, "a fish");
        assert_eq!(
            first.model.as_deref(),
            Some("box/qwen3"),
            "the model comes from the log when the verdict names none"
        );
        assert_eq!(first.route.as_deref(), Some("whelk/general"));
        assert_eq!(first.approver.as_deref(), Some("seat:dg"));
        assert_eq!(
            dataset.pairs.len(),
            1,
            "a correction is a preference pair; an accept is not"
        );
        assert_eq!(dataset.pairs[0].chosen, "a sea snail");
        assert_eq!(dataset.pairs[0].rejected, "a fish");
        assert_eq!(dataset.rows[1].verdict, VerdictKind::Accept);

        let jsonl = dataset.to_jsonl();
        assert_eq!(jsonl.lines().count(), 3);
        assert!(jsonl.lines().next().unwrap().contains("\"kind\":\"row\""));
        assert!(jsonl.lines().last().unwrap().contains("\"kind\":\"pair\""));
    }

    #[test]
    fn a_verdict_on_an_answer_the_log_lacks_is_kept_with_an_empty_response() {
        let log = [SessionEvent::Verdict(Verdict {
            message_id: "gone".into(),
            tool_call_id: None,
            verdict: VerdictKind::Reject,
            correction: None,
            prompt: Some("typed by the client".into()),
            approver: None,
            model: None,
            route: None,
            sources: Vec::new(),
        })];
        let dataset = fold_dataset(log.iter().map(|e| (5, e)));
        assert_eq!(dataset.rows.len(), 1);
        assert_eq!(dataset.rows[0].response, "");
        assert_eq!(
            dataset.rows[0].prompt.as_deref(),
            Some("typed by the client")
        );
        assert_eq!(dataset.rows[0].judged_at_ms, 5);
    }
}
