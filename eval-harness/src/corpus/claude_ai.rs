use std::process::Command;

use regex::Regex;
use serde_json::Value;

use crate::corpus::types::{ChatCandidate, ChatTurn};

#[derive(Clone, Debug, Default)]
pub struct ChatCounts {
    pub conversations: usize,
    pub skipped_conversations: usize,
    pub skipped_messages: usize,
}

const MULTI_TURN_MIN: usize = 4;
const RESEARCH_MIN_CHARS: usize = 3000;

fn rules() -> Vec<(&'static str, Regex)> {
    let defs: [(&str, &str); 5] = [
        (
            "research",
            r"\b(summar(y|ize)|tl;?dr|key points|this (article|paper|report|document|transcript))\b",
        ),
        (
            "writing",
            r"\b(rewrite|rephrase|reword|draft|proofread|polish|cover letter|email|tweet|blog post|linkedin)\b",
        ),
        (
            "planning",
            r"\b(plan|itinerary|schedule|trip|packing|agenda|checklist|to-?do list|meal prep)\b",
        ),
        (
            "advice",
            r"\b(should i|which (one|is better)|recommend|worth it|pros and cons|advice|decide|better option)\b",
        ),
        (
            "explain",
            r"\b(explain|how does|how do|why does|why do|why is|difference between|teach me|help me understand|walk me through)\b",
        ),
    ];
    defs.iter()
        .map(|(k, p)| (*k, Regex::new(p).unwrap()))
        .collect()
}

fn message_text(message: &Value) -> String {
    let from_blocks = message
        .get("content")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter(|b| b.get("type").and_then(Value::as_str) == Some("text"))
                .filter_map(|b| b.get("text").and_then(Value::as_str))
                .collect::<Vec<_>>()
                .join("\n")
                .trim()
                .to_string()
        })
        .unwrap_or_default();
    let body = if !from_blocks.is_empty() {
        from_blocks
    } else {
        message
            .get("text")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string()
    };
    let sources: Vec<String> = message
        .get("attachments")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|a| a.get("extracted_content").and_then(Value::as_str))
                .filter(|s| !s.trim().is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let mut parts = vec![body];
    parts.extend(sources);
    parts
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n")
}

pub fn chat_kind(messages: &[ChatTurn], has_attachment: bool) -> String {
    let user_turns: Vec<&ChatTurn> = messages.iter().filter(|m| m.role == "user").collect();
    if user_turns.len() >= MULTI_TURN_MIN {
        return "multi-turn".to_string();
    }
    let first = user_turns
        .first()
        .map(|m| m.text.clone())
        .unwrap_or_default();
    if has_attachment || first.chars().count() >= RESEARCH_MIN_CHARS {
        return "research".to_string();
    }
    let lower = first.to_lowercase();
    for (kind, re) in rules() {
        if re.is_match(&lower) {
            return kind.to_string();
        }
    }
    if lower.trim().ends_with('?') && lower.chars().count() < 300 {
        return "fact".to_string();
    }
    "explain".to_string()
}

pub fn parse_conversations(json: &Value) -> (Vec<ChatCandidate>, ChatCounts) {
    let mut counts = ChatCounts::default();
    let mut candidates = Vec::new();
    let Some(array) = json.as_array() else {
        counts.skipped_conversations += 1;
        return (candidates, counts);
    };
    for raw in array {
        counts.conversations += 1;
        let uuid = raw.get("uuid").and_then(Value::as_str);
        let chat_messages = raw.get("chat_messages").and_then(Value::as_array);
        let (Some(uuid), Some(chat_messages)) = (uuid, chat_messages) else {
            counts.skipped_conversations += 1;
            continue;
        };
        let mut messages: Vec<ChatTurn> = Vec::new();
        let mut has_attachment = false;
        for m in chat_messages {
            let role = match m.get("sender").and_then(Value::as_str) {
                Some("human") => Some("user"),
                Some("assistant") => Some("assistant"),
                _ => None,
            };
            let text = message_text(m);
            let (Some(role), false) = (role, text.is_empty()) else {
                counts.skipped_messages += 1;
                continue;
            };
            if role == "user"
                && m.get("attachments")
                    .and_then(Value::as_array)
                    .map(|a| a.iter().any(|x| x.get("extracted_content").is_some()))
                    .unwrap_or(false)
            {
                has_attachment = true;
            }
            messages.push(ChatTurn {
                role: role.to_string(),
                text,
            });
        }
        let Some(first_user) = messages.iter().find(|m| m.role == "user").cloned() else {
            counts.skipped_conversations += 1;
            continue;
        };
        let name = raw
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let title_source = name
            .map(str::to_string)
            .unwrap_or_else(|| first_user.text.split('\n').next().unwrap_or("").to_string());
        let kept_answer = messages
            .last()
            .map(|m| m.role == "assistant")
            .unwrap_or(false);
        candidates.push(ChatCandidate {
            id: format!("ai-{uuid}"),
            kind: chat_kind(&messages, has_attachment),
            title: title_source.chars().take(80).collect(),
            prompt: first_user.text.clone(),
            when: raw
                .get("created_at")
                .and_then(Value::as_str)
                .map(str::to_string),
            chars: messages.iter().map(|m| m.text.chars().count()).sum(),
            turns: messages.iter().filter(|m| m.role == "user").count(),
            conversation_id: uuid.to_string(),
            messages,
            kept_answer,
        });
    }
    (candidates, counts)
}

pub fn read_export(path: &str) -> Result<Value, String> {
    if path.ends_with(".zip") {
        let out = Command::new("unzip")
            .args(["-p", path, "conversations.json"])
            .output()
            .map_err(|e| e.to_string())?;
        if !out.status.success() {
            return Err(format!(
                "couldn't read conversations.json from {path}: {}. Check that the file is the claude.ai data export, or unzip it and pass conversations.json.",
                String::from_utf8_lossy(&out.stderr).trim()
            ));
        }
        serde_json::from_slice(&out.stdout).map_err(|e| e.to_string())
    } else {
        let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
        serde_json::from_str(&text).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn turn(role: &str, text: &str) -> ChatTurn {
        ChatTurn {
            role: role.into(),
            text: text.into(),
        }
    }

    #[test]
    fn four_user_turns_is_multi_turn() {
        let m = vec![
            turn("user", "a"),
            turn("assistant", "b"),
            turn("user", "c"),
            turn("user", "d"),
            turn("user", "e"),
        ];
        assert_eq!(chat_kind(&m, false), "multi-turn");
    }

    #[test]
    fn a_short_question_is_a_fact() {
        let m = vec![turn("user", "What is the capital of Japan?")];
        assert_eq!(chat_kind(&m, false), "fact");
    }

    #[test]
    fn a_rewrite_is_writing() {
        let m = vec![turn("user", "Please rewrite this paragraph for me.")];
        assert_eq!(chat_kind(&m, false), "writing");
    }

    #[test]
    fn an_attachment_is_research() {
        let m = vec![turn("user", "look at this")];
        assert_eq!(chat_kind(&m, true), "research");
    }
}
