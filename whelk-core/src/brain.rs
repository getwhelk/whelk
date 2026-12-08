use serde::{Deserialize, Serialize};

use crate::projection::{Segment, TranscriptMessage};

pub const SOURCE: &str = "brain";
pub const RECALL: &str = "brain.recall";
pub const REMEMBER: &str = "brain.remember";
pub const RELATED: &str = "brain.related";

const CITE: &str = "These facts and entities come from the org brain on this server. When the answer uses one, cite it as [b:ID], where ID is the eight characters of its id field here. Never write a marker whose id is not in this result.";

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, uniffi::Record)]
pub struct BrainSource {
    pub source: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seat: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, uniffi::Record)]
pub struct BrainFact {
    pub id: String,
    pub text: String,
    pub label: String,
    /// The start of the range the value was true. `None` when the brain states
    /// no start.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub valid_at: Option<String>,
    /// The end of the range the value was true. `None` means the value is
    /// current; `Some` marks an earlier value the current one replaced.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub invalid_at: Option<String>,
    /// The brain's confidence in the fact, when it reports one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confidence: Option<f64>,
    #[serde(default)]
    pub sources: Vec<BrainSource>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct BrainEntity {
    #[serde(default)]
    pub id: String,
    pub name: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, uniffi::Record)]
pub struct BrainAnswer {
    #[serde(default)]
    pub facts: Vec<BrainFact>,
    #[serde(default)]
    pub entities: Vec<BrainEntity>,
    /// True when no fact cleared the confidence threshold, so the brain states
    /// it has no answer rather than returning weak facts.
    #[serde(default)]
    pub abstained: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct BrainCall {
    pub name: String,
    pub result: String,
}

#[derive(Serialize)]
struct Wire<'a> {
    org_brain: bool,
    cite: &'a str,
    facts: &'a [BrainFact],
    entities: &'a [BrainEntity],
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    abstained: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<&'a str>,
}

pub fn brain_result(answer: &BrainAnswer) -> String {
    serde_json::to_string(&Wire {
        org_brain: true,
        cite: CITE,
        facts: &answer.facts,
        entities: &answer.entities,
        abstained: answer.abstained,
        reason: answer.reason.as_deref(),
    })
    .unwrap_or_default()
}

pub fn fact_id(uuid: &str) -> String {
    uuid.chars()
        .filter(char::is_ascii_hexdigit)
        .take(8)
        .collect::<String>()
        .to_ascii_lowercase()
}

#[uniffi::export]
pub fn brain_marker(id: String) -> String {
    format!("[b:{id}]")
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FactValidity {
    /// True when the value is the current one: `invalid_at` is `None`.
    pub current: bool,
    /// The validity line to show under a fact: `Current`, `Current since
    /// 2024-01-05`, `2024-01-05 to 2025-03-01` or `Until 2025-03-01`.
    pub label: String,
}

fn day(stamp: &str) -> String {
    stamp.get(..10).unwrap_or(stamp).to_string()
}

#[uniffi::export]
pub fn fact_validity(valid_at: Option<String>, invalid_at: Option<String>) -> FactValidity {
    let start = valid_at
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    match invalid_at
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
    {
        None => {
            let label = match start {
                Some(start) => format!("Current since {}", day(start)),
                None => "Current".to_string(),
            };
            FactValidity {
                current: true,
                label,
            }
        }
        Some(end) => {
            let label = match start {
                Some(start) => format!("{} to {}", day(start), day(end)),
                None => format!("Until {}", day(end)),
            };
            FactValidity {
                current: false,
                label,
            }
        }
    }
}

#[uniffi::export]
pub fn brain_abstain_line(reason: Option<String>) -> String {
    match reason {
        Some(reason) if !reason.trim().is_empty() => reason,
        _ => "The org brain has no answer.".to_string(),
    }
}

#[uniffi::export]
pub fn brain_answer(name: String, result: String) -> Option<BrainAnswer> {
    if name != RECALL && name != RELATED {
        return None;
    }
    let value: serde_json::Value = serde_json::from_str(&result).ok()?;
    if value.get("org_brain") != Some(&serde_json::Value::Bool(true)) {
        return None;
    }
    serde_json::from_value(value).ok()
}

#[uniffi::export]
pub fn brain_citations(text: String, calls: Vec<BrainCall>) -> Vec<BrainFact> {
    let facts: Vec<BrainFact> = calls
        .into_iter()
        .filter_map(|call| brain_answer(call.name, call.result))
        .flat_map(|answer| {
            let entities = answer
                .entities
                .into_iter()
                .filter(|entity| !entity.id.is_empty())
                .map(|entity| BrainFact {
                    id: entity.id,
                    text: entity.summary.unwrap_or(entity.name),
                    label: entity.label,
                    valid_at: None,
                    invalid_at: None,
                    confidence: None,
                    sources: Vec::new(),
                });
            answer.facts.into_iter().chain(entities).collect::<Vec<_>>()
        })
        .collect();
    let mut cited: Vec<BrainFact> = Vec::new();
    for id in markers(&text) {
        if cited.iter().any(|fact| fact.id == id) {
            continue;
        }
        if let Some(fact) = facts.iter().find(|fact| fact.id == id) {
            cited.push(fact.clone());
        }
    }
    cited
}

#[uniffi::export]
pub fn brain_source_line(source: BrainSource) -> String {
    let day = source
        .at
        .as_deref()
        .map(|at| at.get(..10).unwrap_or(at).to_string());
    [
        Some(source.source),
        day,
        source.seat.or(source.agent),
        source.url,
    ]
    .into_iter()
    .flatten()
    .filter(|part| !part.trim().is_empty())
    .collect::<Vec<_>>()
    .join(" · ")
}

pub fn calls_in(messages: &[TranscriptMessage]) -> Vec<BrainCall> {
    messages
        .iter()
        .flat_map(|message| &message.segments)
        .filter_map(|segment| match segment {
            Segment::ToolCall(call) if call.name == RECALL || call.name == RELATED => {
                Some(BrainCall {
                    name: call.name.clone(),
                    result: call.result.clone()?,
                })
            }
            _ => None,
        })
        .collect()
}

fn markers(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find("[b:") {
        let tail = &rest[start + 3..];
        if let Some(end) = tail.find(']') {
            let id = &tail[..end];
            if id.len() == 8 && id.chars().all(|c| c.is_ascii_hexdigit()) {
                found.push(id.to_ascii_lowercase());
            }
        }
        rest = tail;
    }
    found
}

pub fn rfc3339_utc(seconds: i64) -> String {
    let days = seconds.div_euclid(86_400);
    let secs = seconds.rem_euclid(86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        secs / 3_600,
        secs % 3_600 / 60,
        secs % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_current_value_with_no_dates_reads_as_current() {
        let validity = fact_validity(None, None);
        assert!(validity.current);
        assert_eq!(validity.label, "Current");
    }

    #[test]
    fn a_current_value_shows_the_day_it_began() {
        let validity = fact_validity(Some("2024-01-05T09:00:00Z".to_string()), None);
        assert!(validity.current);
        assert_eq!(validity.label, "Current since 2024-01-05");
    }

    #[test]
    fn an_earlier_value_shows_its_day_range() {
        let validity = fact_validity(
            Some("2024-01-05T09:00:00Z".to_string()),
            Some("2025-03-01T00:00:00Z".to_string()),
        );
        assert!(!validity.current);
        assert_eq!(validity.label, "2024-01-05 to 2025-03-01");
    }

    #[test]
    fn an_earlier_value_with_no_start_shows_only_its_end() {
        let validity = fact_validity(None, Some("2025-03-01T00:00:00Z".to_string()));
        assert!(!validity.current);
        assert_eq!(validity.label, "Until 2025-03-01");
    }

    #[test]
    fn an_abstain_line_falls_back_when_the_brain_gives_no_reason() {
        assert_eq!(brain_abstain_line(None), "The org brain has no answer.");
        assert_eq!(
            brain_abstain_line(Some("  ".to_string())),
            "The org brain has no answer."
        );
    }

    #[test]
    fn an_abstain_line_keeps_the_brain_s_own_reason() {
        assert_eq!(
            brain_abstain_line(Some("No fact cleared the bar.".to_string())),
            "No fact cleared the bar."
        );
    }
}
