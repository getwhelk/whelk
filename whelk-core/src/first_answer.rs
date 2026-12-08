use serde::Deserialize;

use crate::event::{Role, StopReason};
use crate::projection::{Segment, TranscriptMessage};

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, uniffi::Record)]
pub struct FirstAnswerCandidate {
    pub message_id: String,
    pub role: String,
    pub stop_reason: Option<String>,
    pub failed: bool,
    pub text: String,
}

#[uniffi::export]
pub fn first_answer_to_record(
    recorded: Option<String>,
    cloud: bool,
    answer: Option<FirstAnswerCandidate>,
) -> Option<String> {
    let nothing_recorded = recorded.is_none_or(|id| id.trim().is_empty());
    let answer = answer.filter(|_| nothing_recorded && !cloud)?;
    let finished = answer.role == "assistant"
        && answer.stop_reason.as_deref() == Some("natural")
        && !answer.failed
        && !answer.text.trim().is_empty();
    finished.then_some(answer.message_id)
}

pub fn first_answer(
    recorded: Option<&str>,
    cloud: bool,
    message: Option<&TranscriptMessage>,
) -> Option<String> {
    first_answer_to_record(recorded.map(str::to_string), cloud, message.map(candidate))
}

fn wire<T: serde::Serialize>(value: &T) -> String {
    serde_json::to_value(value)
        .ok()
        .and_then(|value| value.as_str().map(str::to_string))
        .unwrap_or_default()
}

fn candidate(message: &TranscriptMessage) -> FirstAnswerCandidate {
    let text = message
        .segments
        .iter()
        .filter_map(|segment| match segment {
            Segment::Text(text) => Some(text.as_str()),
            _ => None,
        })
        .collect::<String>();
    FirstAnswerCandidate {
        message_id: message.id.0.clone(),
        role: wire::<Role>(&message.role),
        stop_reason: message.stop_reason.as_ref().map(wire::<StopReason>),
        failed: message.error.is_some(),
        text,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::MessageId;

    #[derive(Deserialize)]
    struct Case {
        name: String,
        recorded: Option<String>,
        cloud: bool,
        answer: Option<FirstAnswerCandidate>,
        expect: Option<String>,
    }

    fn cases() -> Vec<Case> {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/first_answer.json"
        );
        serde_json::from_str(&std::fs::read_to_string(path).expect("the shared cases"))
            .expect("the cases parse")
    }

    #[test]
    fn every_shared_case_gets_its_answer() {
        for case in cases() {
            assert_eq!(
                first_answer_to_record(case.recorded, case.cloud, case.answer),
                case.expect,
                "{}",
                case.name
            );
        }
    }

    #[test]
    fn a_transcript_message_is_read_in_its_wire_spellings() {
        let message = TranscriptMessage {
            id: MessageId("a1".to_string()),
            role: Role::Assistant,
            model: None,
            server: None,
            supersedes: None,
            segments: vec![
                Segment::Text("Hel".to_string()),
                Segment::Text("lo.".to_string()),
            ],
            stop_reason: Some(StopReason::Natural),
            usage: None,
            error: None,
            started_at_ms: None,
            mentions: Vec::new(),
            first_delta_at_ms: None,
            ended_at_ms: None,
            output_tokens: None,
        };
        assert_eq!(
            first_answer(None, false, Some(&message)),
            Some("a1".to_string())
        );
        let cancelled = TranscriptMessage {
            stop_reason: Some(StopReason::Cancelled),
            ..message
        };
        assert_eq!(first_answer(None, false, Some(&cancelled)), None);
    }
}
