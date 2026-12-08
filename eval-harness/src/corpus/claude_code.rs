use std::collections::{BTreeMap, HashSet};

use regex::Regex;
use serde_json::Value;

use crate::corpus::types::{FlowCall, WorkCandidate};

#[derive(Clone, Debug, Default)]
pub struct ParseCounts {
    pub lines: usize,
    pub skipped_lines: usize,
    pub skipped_units: usize,
    pub other_types: BTreeMap<String, usize>,
}

const EDIT_TOOLS: [&str; 4] = ["Edit", "Write", "MultiEdit", "NotebookEdit"];
const FLOW_TOOLS: [&str; 4] = ["task_claim", "change_open", "task_update", "task_append"];

fn task_id_re() -> Regex {
    Regex::new(r"\b[A-Z][A-Z0-9]{1,5}-\d+\b").unwrap()
}

fn not_a_prompt(text: &str) -> bool {
    const PATTERNS: [&str; 5] = [
        r"^<command-(name|message|args)>",
        r"^<local-command-",
        r"^Caveat:",
        r"^\[Request interrupted",
        r"^<system-reminder>",
    ];
    PATTERNS
        .iter()
        .any(|p| Regex::new(p).unwrap().is_match(text))
}

#[derive(Default)]
struct Unit {
    prompt: String,
    turns: usize,
    when: Option<String>,
    cwd: Option<String>,
    git_branch: Option<String>,
    touched: Vec<String>,
    commits: Vec<String>,
    commit_calls: HashSet<String>,
    flow_calls: Vec<FlowCall>,
    task_ids: HashSet<String>,
}

fn type_label(value: &Value) -> String {
    match value.as_str() {
        Some(s) if Regex::new(r"^[a-z][a-z_-]{0,31}$").unwrap().is_match(s) => s.to_string(),
        _ => "unnamed".to_string(),
    }
}

fn blocks(content: &Value) -> Vec<Value> {
    if let Some(s) = content.as_str() {
        return vec![serde_json::json!({ "type": "text", "text": s })];
    }
    content
        .as_array()
        .map(|arr| arr.iter().filter(|b| b.is_object()).cloned().collect())
        .unwrap_or_default()
}

fn block_type(block: &Value) -> &str {
    block.get("type").and_then(Value::as_str).unwrap_or("")
}

fn prompt_text(line: &Value) -> Option<String> {
    if line.get("isMeta").and_then(Value::as_bool).unwrap_or(false) {
        return None;
    }
    let content = line
        .get("message")
        .and_then(|m| m.get("content"))
        .cloned()
        .unwrap_or(Value::Null);
    let parts = blocks(&content);
    if parts.iter().any(|b| block_type(b) == "tool_result") {
        return None;
    }
    let text = parts
        .iter()
        .filter(|b| block_type(b) == "text")
        .filter_map(|b| b.get("text").and_then(Value::as_str))
        .collect::<Vec<_>>()
        .join("\n");
    let text = text.trim().to_string();
    if text.is_empty() || not_a_prompt(&text) {
        return None;
    }
    Some(text)
}

fn result_text(content: &Value) -> String {
    if let Some(s) = content.as_str() {
        return s.to_string();
    }
    blocks(content)
        .iter()
        .map(|b| {
            b.get("text")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn ids(value: &Value) -> Vec<String> {
    if let Some(s) = value.as_str() {
        return vec![s.to_string()];
    }
    value
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

fn flow_tool(name: &str) -> Option<String> {
    FLOW_TOOLS
        .iter()
        .find(|t| name == **t || name.ends_with(&format!("__{t}")))
        .map(|t| t.to_string())
}

fn is_absolute(path: &str) -> bool {
    path.starts_with('/')
}

fn relative_path(path: &str, cwd: &Option<String>) -> String {
    match cwd {
        Some(cwd) if is_absolute(path) => {
            let prefix = format!("{}/", cwd.trim_end_matches('/'));
            if let Some(rest) = path.strip_prefix(&prefix) {
                rest.to_string()
            } else {
                path.to_string()
            }
        }
        _ => path.to_string(),
    }
}

fn task_ids_in(text: &str) -> Vec<String> {
    task_id_re()
        .find_iter(text)
        .map(|m| m.as_str().to_string())
        .collect()
}

fn new_unit(prompt: &str, line: &Value) -> Unit {
    Unit {
        prompt: prompt.to_string(),
        turns: 1,
        when: line
            .get("timestamp")
            .and_then(Value::as_str)
            .map(str::to_string),
        cwd: line.get("cwd").and_then(Value::as_str).map(str::to_string),
        git_branch: line
            .get("gitBranch")
            .and_then(Value::as_str)
            .map(str::to_string),
        task_ids: task_ids_in(prompt).into_iter().collect(),
        ..Default::default()
    }
}

fn starts_new_unit(unit: &Unit, prompt: &str) -> bool {
    if !unit.commits.is_empty() || !unit.commit_calls.is_empty() {
        return true;
    }
    if unit.flow_calls.iter().any(|c| c.tool == "change_open") {
        return true;
    }
    let named = task_ids_in(prompt);
    !named.is_empty() && named.iter().all(|id| !unit.task_ids.contains(id))
}

fn add_touched(unit: &mut Unit, path: String) {
    if !unit.touched.contains(&path) {
        unit.touched.push(path);
    }
}

fn read_tool(unit: &mut Unit, block: &Value) {
    let name = block.get("name").and_then(Value::as_str).unwrap_or("");
    let input = block.get("input").cloned().unwrap_or(Value::Null);
    if EDIT_TOOLS.contains(&name) {
        let path = input
            .get("file_path")
            .or_else(|| input.get("notebook_path"))
            .and_then(Value::as_str);
        if let Some(path) = path {
            let rel = relative_path(path, &unit.cwd);
            add_touched(unit, rel);
        }
        return;
    }
    if name == "Bash" {
        if let Some(command) = input.get("command").and_then(Value::as_str) {
            let commit = Regex::new(r"\bgit\s+commit\b").unwrap();
            if commit.is_match(command) {
                if let Some(id) = block.get("id").and_then(Value::as_str) {
                    unit.commit_calls.insert(id.to_string());
                }
            }
        }
        return;
    }
    let Some(tool) = flow_tool(name) else {
        return;
    };
    let mut task_ids = ids(input.get("id").unwrap_or(&Value::Null));
    task_ids.extend(ids(input.get("task_id").unwrap_or(&Value::Null)));
    for id in &task_ids {
        unit.task_ids.insert(id.clone());
    }
    unit.flow_calls.push(FlowCall {
        tool,
        task_ids,
        relates: ids(input.get("relates").unwrap_or(&Value::Null)),
        closes: ids(input.get("closes").unwrap_or(&Value::Null)),
    });
}

fn read_result(unit: &mut Unit, block: &Value) {
    let tool_use_id = block.get("tool_use_id").and_then(Value::as_str);
    let Some(id) = tool_use_id else { return };
    if !unit.commit_calls.contains(id) {
        return;
    }
    let content = block.get("content").cloned().unwrap_or(Value::Null);
    let commit_sha = Regex::new(r"\[[^\]\n]*?\s([0-9a-f]{7,40})\]").unwrap();
    if let Some(caps) = commit_sha.captures(&result_text(&content)) {
        unit.commits.push(caps[1].to_string());
    }
}

fn kind_of(unit: &Unit) -> Option<&'static str> {
    if !unit.touched.is_empty() {
        Some("coding")
    } else if !unit.flow_calls.is_empty() {
        Some("flow")
    } else {
        None
    }
}

fn to_candidate(unit: &Unit, session_id: &str, index: usize) -> Option<WorkCandidate> {
    let kind = kind_of(unit)?;
    let mut touched = unit.touched.clone();
    touched.sort();
    Some(WorkCandidate {
        id: format!("cc-{session_id}-{index}"),
        kind: kind.to_string(),
        title: unit
            .prompt
            .split('\n')
            .next()
            .unwrap_or("")
            .chars()
            .take(80)
            .collect(),
        prompt: unit.prompt.clone(),
        when: unit.when.clone(),
        chars: unit.prompt.chars().count(),
        turns: unit.turns,
        session_id: session_id.to_string(),
        cwd: unit.cwd.clone(),
        git_branch: unit.git_branch.clone(),
        touched,
        commits: unit.commits.clone(),
        flow_calls: unit.flow_calls.clone(),
    })
}

pub fn parse_session(text: &str, fallback_session_id: &str) -> (Vec<WorkCandidate>, ParseCounts) {
    let mut counts = ParseCounts::default();
    let mut units: Vec<Unit> = Vec::new();
    let mut session_id = fallback_session_id.to_string();
    let mut cur: Option<usize> = None;

    for raw in text.split('\n') {
        if raw.trim().is_empty() {
            continue;
        }
        counts.lines += 1;
        let line: Value = match serde_json::from_str(raw) {
            Ok(v) => v,
            Err(_) => {
                counts.skipped_lines += 1;
                continue;
            }
        };
        if !line.is_object() {
            counts.skipped_lines += 1;
            continue;
        }
        if line
            .get("isSidechain")
            .and_then(Value::as_bool)
            .unwrap_or(false)
        {
            continue;
        }
        if let Some(sid) = line.get("sessionId").and_then(Value::as_str) {
            session_id = sid.to_string();
        }
        let line_type = line.get("type").and_then(Value::as_str).unwrap_or("");
        if line_type == "user" {
            if let Some(prompt) = prompt_text(&line) {
                let start_new = match cur {
                    Some(idx) => starts_new_unit(&units[idx], &prompt),
                    None => true,
                };
                if start_new {
                    units.push(new_unit(&prompt, &line));
                    cur = Some(units.len() - 1);
                } else if let Some(idx) = cur {
                    units[idx].turns += 1;
                    for id in task_ids_in(&prompt) {
                        units[idx].task_ids.insert(id);
                    }
                }
            }
            if let Some(idx) = cur {
                let content = line
                    .get("message")
                    .and_then(|m| m.get("content"))
                    .cloned()
                    .unwrap_or(Value::Null);
                for b in blocks(&content) {
                    if block_type(&b) == "tool_result" {
                        read_result(&mut units[idx], &b);
                    }
                }
            }
        } else if line_type == "assistant" {
            if let Some(idx) = cur {
                let content = line
                    .get("message")
                    .and_then(|m| m.get("content"))
                    .cloned()
                    .unwrap_or(Value::Null);
                for b in blocks(&content) {
                    if block_type(&b) == "tool_use" {
                        read_tool(&mut units[idx], &b);
                    }
                }
            }
        } else {
            let label = type_label(line.get("type").unwrap_or(&Value::Null));
            *counts.other_types.entry(label).or_insert(0) += 1;
        }
    }

    let mut candidates = Vec::new();
    for (i, unit) in units.iter().enumerate() {
        match to_candidate(unit, &session_id, i) {
            Some(candidate) => candidates.push(candidate),
            None => counts.skipped_units += 1,
        }
    }
    (candidates, counts)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_edit_makes_a_coding_candidate() {
        let line1 = r#"{"type":"user","sessionId":"s1","cwd":"/repo","message":{"role":"user","content":"Fix the bug"}}"#;
        let line2 = r#"{"type":"assistant","message":{"role":"assistant","content":[{"type":"tool_use","name":"Edit","input":{"file_path":"/repo/src/main.rs"}}]}}"#;
        let text = format!("{line1}\n{line2}");
        let (candidates, _counts) = parse_session(&text, "fallback");
        assert_eq!(candidates.len(), 1);
        assert_eq!(candidates[0].kind, "coding");
        assert_eq!(candidates[0].touched, vec!["src/main.rs"]);
        assert_eq!(candidates[0].session_id, "s1");
    }

    #[test]
    fn a_board_only_unit_is_flow() {
        let line1 =
            r#"{"type":"user","sessionId":"s2","message":{"role":"user","content":"Claim WHK-1"}}"#;
        let line2 = r#"{"type":"assistant","message":{"role":"assistant","content":[{"type":"tool_use","name":"task_claim","input":{"id":"WHK-1"}}]}}"#;
        let (candidates, _) = parse_session(&format!("{line1}\n{line2}"), "fb");
        assert_eq!(candidates.len(), 1);
        assert_eq!(candidates[0].kind, "flow");
        assert_eq!(candidates[0].flow_calls[0].tool, "task_claim");
    }
}
