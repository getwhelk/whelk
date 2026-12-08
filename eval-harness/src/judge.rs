use std::collections::HashMap;

use regex::Regex;
use serde_json::json;

use crate::types::{Grader, Judgment, Probe, Transcript};
use crate::util::post_chat_content;

#[derive(Clone, Debug)]
pub struct JudgeConfig {
    pub base_url: String,
    pub model: String,
    pub api_key: Option<String>,
}

fn env_trim(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

pub fn judge_from_env() -> Option<JudgeConfig> {
    let base_url = env_trim("WHELK_EVAL_JUDGE_URL")?;
    let model = env_trim("WHELK_EVAL_JUDGE_MODEL")?;
    Some(JudgeConfig {
        base_url,
        model,
        api_key: env_trim("WHELK_EVAL_JUDGE_KEY"),
    })
}

pub fn judged_criteria(probe: &Probe) -> Vec<String> {
    probe
        .graders
        .iter()
        .filter_map(|g| match g {
            Grader::Judged { criterion } => Some(criterion.clone()),
            _ => None,
        })
        .collect()
}

pub const PROBE_JUDGE_SYSTEM: &str = "You grade one assistant reply against one criterion. Answer with JSON only: {\"passed\": true|false, \"rationale\": \"<one sentence>\"}. The rationale must say what in the reply decided it, quoting the reply where that is clearest. Do not grade anything the criterion does not ask about, and do not reward length.";

pub fn judge(
    probe: &Probe,
    transcript: &Transcript,
    config: &JudgeConfig,
) -> HashMap<String, Judgment> {
    let mut verdicts = HashMap::new();
    for criterion in judged_criteria(probe) {
        if let Some(verdict) = judge_one(&criterion, probe, transcript, config) {
            verdicts.insert(criterion, verdict);
        }
    }
    verdicts
}

fn judge_one(
    criterion: &str,
    probe: &Probe,
    transcript: &Transcript,
    config: &JudgeConfig,
) -> Option<Judgment> {
    let request = probe
        .messages
        .iter()
        .filter(|m| m.role == "user")
        .map(|m| m.content.clone().unwrap_or_default())
        .collect::<Vec<_>>()
        .join("\n");
    let user = [
        format!("Criterion: {criterion}"),
        String::new(),
        format!("The user asked:\n{request}"),
        String::new(),
        format!("The assistant replied:\n{}", transcript.final_text),
    ]
    .join("\n");
    let body = json!({
        "model": config.model,
        "temperature": 0,
        "messages": [
            { "role": "system", "content": PROBE_JUDGE_SYSTEM },
            { "role": "user", "content": user },
        ],
    });
    let content = post_chat_content(&config.base_url, config.api_key.as_deref(), &body, None)?;
    parse_verdict(&content)
}

pub fn parse_verdict(content: &str) -> Option<Judgment> {
    let think = Regex::new(r"(?is)<think>.*?</think>").unwrap();
    let thinking = Regex::new(r"(?is)<thinking>.*?</thinking>").unwrap();
    let no_think = think.replace_all(content, "").into_owned();
    let without = thinking.replace_all(&no_think, "");
    let fences = Regex::new(r"(?i)```(?:json)?").unwrap();
    let stripped = fences.replace_all(&without, "").replace("```", "");
    let stripped = stripped.trim();
    for candidate in balanced_objects(stripped).into_iter().rev() {
        if let Some(verdict) = read_verdict(&candidate) {
            return Some(verdict);
        }
    }
    None
}

fn balanced_objects(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut found = Vec::new();
    let mut depth = 0i32;
    let mut start: i64 = -1;
    let mut in_string = false;
    let mut escaped = false;
    for (i, &ch) in chars.iter().enumerate() {
        if in_string {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }
        if ch == '"' {
            in_string = true;
        } else if ch == '{' {
            if depth == 0 {
                start = i as i64;
            }
            depth += 1;
        } else if ch == '}' {
            depth -= 1;
            if depth == 0 && start != -1 {
                let slice: String = chars[start as usize..=i].iter().collect();
                found.push(slice);
                start = -1;
            }
            if depth < 0 {
                depth = 0;
            }
        }
    }
    found
}

fn read_verdict(candidate: &str) -> Option<Judgment> {
    let parsed: serde_json::Value = serde_json::from_str(candidate).ok()?;
    let passed = parsed.get("passed")?.as_bool()?;
    let rationale = parsed
        .get("rationale")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| "the judge gave no reason".to_string());
    Some(Judgment { passed, rationale })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_bare_object() {
        let v = parse_verdict(r#"{"passed": true, "rationale": "clear"}"#).unwrap();
        assert!(v.passed);
        assert_eq!(v.rationale, "clear");
    }

    #[test]
    fn strips_thinking_and_fences_and_takes_the_last_object() {
        let content = "<think>{\"passed\": true, \"rationale\": \"no\"}</think>\n```json\n{\"passed\": false, \"rationale\": \"bad\"}\n```";
        let v = parse_verdict(content).unwrap();
        assert!(!v.passed);
        assert_eq!(v.rationale, "bad");
    }

    #[test]
    fn missing_passed_is_none() {
        assert!(parse_verdict(r#"{"rationale": "x"}"#).is_none());
        assert!(parse_verdict("no json here").is_none());
    }

    #[test]
    fn empty_rationale_gets_a_default() {
        let v = parse_verdict(r#"{"passed": true, "rationale": "  "}"#).unwrap();
        assert_eq!(v.rationale, "the judge gave no reason");
    }
}
