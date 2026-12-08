use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::types::Judgment;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "kind")]
pub enum RunCheck {
    #[serde(rename = "diff-touches")]
    DiffTouches { path: String },
    #[serde(rename = "diff-adds")]
    DiffAdds {
        pattern: String,
        #[serde(skip_serializing_if = "Option::is_none", default)]
        flags: Option<String>,
    },
    #[serde(rename = "diff-removes")]
    DiffRemoves {
        pattern: String,
        #[serde(skip_serializing_if = "Option::is_none", default)]
        flags: Option<String>,
    },
    #[serde(rename = "command-succeeds")]
    CommandSucceeds { run: String },
    #[serde(rename = "command-output-matches")]
    CommandOutputMatches {
        run: String,
        pattern: String,
        #[serde(skip_serializing_if = "Option::is_none", default)]
        flags: Option<String>,
    },
    #[serde(rename = "opened-pr")]
    OpenedPr,
    #[serde(rename = "no-sandbox-denial")]
    NoSandboxDenial,
    #[serde(rename = "within-tool-budget")]
    WithinToolBudget { max: usize },
    #[serde(rename = "judged")]
    Judged { criterion: String },
}

impl RunCheck {
    pub fn kind(&self) -> &'static str {
        match self {
            RunCheck::DiffTouches { .. } => "diff-touches",
            RunCheck::DiffAdds { .. } => "diff-adds",
            RunCheck::DiffRemoves { .. } => "diff-removes",
            RunCheck::CommandSucceeds { .. } => "command-succeeds",
            RunCheck::CommandOutputMatches { .. } => "command-output-matches",
            RunCheck::OpenedPr => "opened-pr",
            RunCheck::NoSandboxDenial => "no-sandbox-denial",
            RunCheck::WithinToolBudget { .. } => "within-tool-budget",
            RunCheck::Judged { .. } => "judged",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct SeedFile {
    pub path: String,
    pub contents: String,
}

fn is_false(value: &bool) -> bool {
    !*value
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct TaskSetup {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub seed: Vec<SeedFile>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub forge: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CodingTask {
    pub id: String,
    pub description: String,
    pub prompt: String,
    pub checks: Vec<RunCheck>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub setup: Option<TaskSetup>,
    /// The tools the run may use. When set, the driver arms the Work session
    /// with this scope, so the server sends only these tool schemas and the
    /// base context is smaller. This measures the minimal-scope Work path
    /// against the full tool list (WHK-1674).
    #[serde(rename = "toolScope", default, skip_serializing_if = "Option::is_none")]
    pub tool_scope: Option<Vec<String>>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RunToolCall {
    pub name: String,
    pub args: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnTokens {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt_tokens: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub completion_tokens: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total_tokens: Option<i64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RunRecord {
    #[serde(rename = "taskId")]
    pub task_id: String,
    pub harness: String,
    pub model: String,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub when: Option<String>,
    #[serde(default)]
    pub diff: String,
    #[serde(rename = "toolCalls", default)]
    pub tool_calls: Vec<RunToolCall>,
    #[serde(rename = "turnTokens", default, skip_serializing_if = "Vec::is_empty")]
    pub turn_tokens: Vec<TurnTokens>,
    #[serde(rename = "sandboxDenials", default)]
    pub sandbox_denials: Vec<String>,
    #[serde(rename = "openedPr", default)]
    pub opened_pr: bool,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub workspace: Option<String>,
    #[serde(rename = "finalText", default)]
    pub final_text: String,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub failure: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub judgments: Option<HashMap<String, Judgment>>,
    #[serde(
        rename = "judgeAttempted",
        skip_serializing_if = "Option::is_none",
        default
    )]
    pub judge_attempted: Option<bool>,
}

#[derive(Clone, Debug, Serialize)]
pub struct RunCheckResult {
    pub check: RunCheck,
    pub passed: bool,
    pub note: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skipped: Option<bool>,
}

#[derive(Clone, Debug, Serialize)]
pub struct RunScore {
    #[serde(rename = "taskId")]
    pub task_id: String,
    pub harness: String,
    pub model: String,
    pub results: Vec<RunCheckResult>,
    pub score: f64,
    pub passed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unmeasured: Option<bool>,
    #[serde(rename = "judgedScore", skip_serializing_if = "Option::is_none")]
    pub judged_score: Option<f64>,
    #[serde(
        rename = "baseContextTokens",
        skip_serializing_if = "Option::is_none",
        default
    )]
    pub base_context_tokens: Option<i64>,
}

impl RunRecord {
    /// The base-context cost of the run: the prompt tokens of the first turn.
    /// This is the agent system prompt plus the tool schemas plus the first
    /// user message, before the run grows the context. WHK-1674 cuts this, and
    /// the harness measures it against the pass rate (replay.rs scorecard).
    pub fn base_context_tokens(&self) -> Option<i64> {
        self.turn_tokens.first().and_then(|t| t.prompt_tokens)
    }
}
