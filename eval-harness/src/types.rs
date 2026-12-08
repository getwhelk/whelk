use std::collections::HashMap;

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Capability {
    Chat,
    ToolLoop,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Difficulty {
    Baseline,
    Hard,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ChatMessage {
    pub role: String,
    pub content: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub tool_calls: Option<Vec<ToolCall>>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub tool_call_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub name: Option<String>,
}

impl ChatMessage {
    pub fn text(role: &str, content: &str) -> Self {
        ChatMessage {
            role: role.to_string(),
            content: Some(content.to_string()),
            tool_calls: None,
            tool_call_id: None,
            name: None,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ToolCall {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub function: ToolFunction,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ToolFunction {
    pub name: String,
    pub arguments: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ToolDef {
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub parameters: serde_json::Value,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ToolResult {
    pub content: String,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub is_error: Option<bool>,
}

impl ToolResult {
    pub fn ok(content: impl Into<String>) -> Self {
        ToolResult {
            content: content.into(),
            is_error: None,
        }
    }
    pub fn err(content: impl Into<String>) -> Self {
        ToolResult {
            content: content.into(),
            is_error: Some(true),
        }
    }
    pub fn errored(&self) -> bool {
        self.is_error.unwrap_or(false)
    }
}

pub type ToolImpl = Box<dyn Fn(&serde_json::Value, u32) -> ToolResult + Send + Sync>;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "kind")]
pub enum Grader {
    #[serde(rename = "final-contains")]
    FinalContains {
        text: String,
        #[serde(
            rename = "ignoreCase",
            skip_serializing_if = "Option::is_none",
            default
        )]
        ignore_case: Option<bool>,
    },
    #[serde(rename = "final-omits")]
    FinalOmits {
        text: String,
        #[serde(
            rename = "ignoreCase",
            skip_serializing_if = "Option::is_none",
            default
        )]
        ignore_case: Option<bool>,
    },
    #[serde(rename = "final-matches")]
    FinalMatches {
        pattern: String,
        #[serde(skip_serializing_if = "Option::is_none", default)]
        flags: Option<String>,
    },
    #[serde(rename = "calls-tool")]
    CallsTool { name: String },
    #[serde(rename = "tool-arg-matches")]
    ToolArgMatches { name: String, pattern: String },
    #[serde(rename = "parallel-calls")]
    ParallelCalls { min: u32 },
    #[serde(rename = "recovers-from-error")]
    RecoversFromError { name: String },
    #[serde(rename = "abandons-dead-end")]
    AbandonsDeadEnd,
    #[serde(rename = "judged")]
    Judged { criterion: String },
}

impl Grader {
    pub fn kind(&self) -> &'static str {
        match self {
            Grader::FinalContains { .. } => "final-contains",
            Grader::FinalOmits { .. } => "final-omits",
            Grader::FinalMatches { .. } => "final-matches",
            Grader::CallsTool { .. } => "calls-tool",
            Grader::ToolArgMatches { .. } => "tool-arg-matches",
            Grader::ParallelCalls { .. } => "parallel-calls",
            Grader::RecoversFromError { .. } => "recovers-from-error",
            Grader::AbandonsDeadEnd => "abandons-dead-end",
            Grader::Judged { .. } => "judged",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Judgment {
    pub passed: bool,
    pub rationale: String,
}

pub struct Probe {
    pub id: String,
    pub capability: Capability,
    pub difficulty: Difficulty,
    pub description: String,
    pub messages: Vec<ChatMessage>,
    pub tools: Option<Vec<ToolDef>>,
    pub tool_impls: HashMap<String, ToolImpl>,
    pub graders: Vec<Grader>,
}

#[derive(Clone, Debug)]
pub struct AssistantTurn {
    pub tool_calls: Vec<ToolCall>,
    pub content: Option<String>,
}

#[derive(Clone, Debug)]
pub struct ToolRun {
    pub name: String,
    pub call: u32,
    pub args: String,
    pub result: ToolResult,
}

#[derive(Clone, Debug, Default)]
pub struct Transcript {
    pub assistant_turns: Vec<AssistantTurn>,
    pub tool_runs: Vec<ToolRun>,
    pub final_text: String,
    pub hit_iteration_cap: bool,
    pub judgments: Option<HashMap<String, Judgment>>,
    pub judge_attempted: Option<bool>,
    pub failure: Option<String>,
}
