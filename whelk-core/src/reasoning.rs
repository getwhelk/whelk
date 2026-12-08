use serde_json::{json, Value};

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum ReasoningEffort {
    Low,
    Medium,
    High,
}

pub const REASONING_BUDGET_LOW: i64 = 4096;
pub const REASONING_BUDGET_MEDIUM: i64 = 16384;
pub const REASONING_BUDGET_HIGH: i64 = 32768;

#[uniffi::export]
pub fn reasoning_effort_openai(effort: ReasoningEffort) -> String {
    match effort {
        ReasoningEffort::Low => "low",
        ReasoningEffort::Medium => "medium",
        ReasoningEffort::High => "high",
    }
    .to_string()
}

#[uniffi::export]
pub fn reasoning_effort_budget(effort: ReasoningEffort) -> i64 {
    match effort {
        ReasoningEffort::Low => REASONING_BUDGET_LOW,
        ReasoningEffort::Medium => REASONING_BUDGET_MEDIUM,
        ReasoningEffort::High => REASONING_BUDGET_HIGH,
    }
}

pub const REASONING_MODEL_SUBSTRINGS: &[&str] = &[
    "gpt-5",
    "gpt-oss",
    "claude-3-7",
    "claude-3.7",
    "claude-sonnet-4",
    "claude-opus-4",
    "claude-haiku-4",
    "claude-4",
    "claude-sonnet-5",
    "claude-opus-5",
    "claude-haiku-5",
    "claude-5",
    "deepseek-r1",
    "deepseek-reasoner",
    "qwq",
    "qwen3-thinking",
];

pub const NON_REASONING_MODEL_SUBSTRINGS: &[&str] = &["gpt-5-chat"];

#[uniffi::export]
pub fn is_reasoning_model(model_id: String) -> bool {
    let id = model_id
        .rsplit('/')
        .next()
        .unwrap_or(&model_id)
        .to_ascii_lowercase();
    if NON_REASONING_MODEL_SUBSTRINGS
        .iter()
        .any(|pattern| id.contains(pattern))
    {
        return false;
    }
    let head = id.split(['-', '_', ':', '.']).next().unwrap_or(&id);
    if matches!(head, "o1" | "o3" | "o4") {
        return true;
    }
    REASONING_MODEL_SUBSTRINGS
        .iter()
        .any(|pattern| id.contains(pattern))
}

pub fn reasoning_effort_from_str(raw: &str) -> Option<ReasoningEffort> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "low" => Some(ReasoningEffort::Low),
        "medium" => Some(ReasoningEffort::Medium),
        "high" => Some(ReasoningEffort::High),
        _ => None,
    }
}

#[uniffi::export]
pub fn reasoning_effort_from_wire(raw: String) -> Option<ReasoningEffort> {
    reasoning_effort_from_str(&raw)
}

#[uniffi::export]
pub fn resolve_reasoning_effort(
    is_reasoning_model: bool,
    effort: Option<ReasoningEffort>,
) -> Option<ReasoningEffort> {
    if is_reasoning_model {
        effort
    } else {
        None
    }
}

#[uniffi::export]
pub fn effective_reasoning_effort(
    model_id: String,
    stored: Option<String>,
) -> Option<ReasoningEffort> {
    if !is_reasoning_model(model_id) {
        return None;
    }
    Some(
        stored
            .as_deref()
            .and_then(reasoning_effort_from_str)
            .unwrap_or(ReasoningEffort::Medium),
    )
}

pub fn anthropic_thinking(effort: ReasoningEffort) -> Value {
    json!({ "type": "enabled", "budget_tokens": reasoning_effort_budget(effort) })
}

pub fn anthropic_max_tokens(requested: i64, effort: ReasoningEffort) -> i64 {
    requested + reasoning_effort_budget(effort)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_level_maps_to_its_openai_value() {
        assert_eq!(reasoning_effort_openai(ReasoningEffort::Low), "low");
        assert_eq!(reasoning_effort_openai(ReasoningEffort::Medium), "medium");
        assert_eq!(reasoning_effort_openai(ReasoningEffort::High), "high");
    }

    #[test]
    fn each_level_maps_to_its_anthropic_budget() {
        assert_eq!(reasoning_effort_budget(ReasoningEffort::Low), 4096);
        assert_eq!(reasoning_effort_budget(ReasoningEffort::Medium), 16384);
        assert_eq!(reasoning_effort_budget(ReasoningEffort::High), 32768);
    }

    #[test]
    fn a_wire_value_parses_back_to_its_level() {
        assert_eq!(reasoning_effort_from_str("low"), Some(ReasoningEffort::Low));
        assert_eq!(
            reasoning_effort_from_str("MEDIUM"),
            Some(ReasoningEffort::Medium)
        );
        assert_eq!(
            reasoning_effort_from_str(" high "),
            Some(ReasoningEffort::High)
        );
        assert_eq!(reasoning_effort_from_str("none"), None);
        assert_eq!(reasoning_effort_from_str(""), None);
    }

    #[test]
    fn a_non_reasoning_model_resolves_to_no_effort() {
        assert_eq!(
            resolve_reasoning_effort(false, Some(ReasoningEffort::High)),
            None
        );
        assert_eq!(
            resolve_reasoning_effort(true, Some(ReasoningEffort::High)),
            Some(ReasoningEffort::High)
        );
        assert_eq!(resolve_reasoning_effort(true, None), None);
    }

    #[test]
    fn the_effective_effort_defaults_to_medium_for_a_reasoning_model() {
        assert_eq!(
            effective_reasoning_effort("o3-mini".to_string(), None),
            Some(ReasoningEffort::Medium)
        );
        assert_eq!(
            effective_reasoning_effort("o3-mini".to_string(), Some("high".to_string())),
            Some(ReasoningEffort::High)
        );
        assert_eq!(
            effective_reasoning_effort("gpt-4o".to_string(), Some("high".to_string())),
            None
        );
    }

    #[test]
    fn the_anthropic_thinking_block_carries_the_budget() {
        assert_eq!(
            anthropic_thinking(ReasoningEffort::Medium),
            json!({ "type": "enabled", "budget_tokens": 16384 })
        );
    }

    #[test]
    fn a_known_reasoning_id_is_detected_and_an_unknown_id_is_not() {
        for id in [
            "o1",
            "o3-mini",
            "o4-mini",
            "openai/o3",
            "gpt-5",
            "gpt-oss-20b",
            "claude-3-7-sonnet",
            "claude-sonnet-4-20250514",
            "deepseek-r1",
            "qwq-32b",
            "qwen3-thinking",
        ] {
            assert!(is_reasoning_model(id.to_string()), "expected {id} true");
        }
        for id in [
            "gpt-4o",
            "chatgpt-4o-latest",
            "claude-3-5-sonnet",
            "llama-3.1-8b",
            "qwen2.5-coder",
            "mistral-large",
            "gpt-5-chat",
            "gpt-5-chat-latest",
        ] {
            assert!(!is_reasoning_model(id.to_string()), "expected {id} false");
        }
        assert!(is_reasoning_model("gpt-5".to_string()));
        assert!(is_reasoning_model("gpt-5-mini".to_string()));
    }

    #[test]
    fn the_anthropic_max_tokens_exceeds_the_budget() {
        let budget = reasoning_effort_budget(ReasoningEffort::High);
        let max = anthropic_max_tokens(4096, ReasoningEffort::High);
        assert!(max > budget);
        assert_eq!(max, 4096 + 32768);
    }
}
