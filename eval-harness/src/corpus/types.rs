use serde::{Deserialize, Serialize};

pub const CHAT_KINDS: [&str; 7] = [
    "fact",
    "explain",
    "advice",
    "writing",
    "planning",
    "research",
    "multi-turn",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Track {
    Coding,
    Flow,
    Chat,
}

impl Track {
    pub fn as_str(&self) -> &'static str {
        match self {
            Track::Coding => "coding",
            Track::Flow => "flow",
            Track::Chat => "chat",
        }
    }
}

pub fn track_of(kind: &str) -> Track {
    match kind {
        "coding" => Track::Coding,
        "flow" => Track::Flow,
        _ => Track::Chat,
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ChatTurn {
    pub role: String,
    pub text: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FlowCall {
    pub tool: String,
    #[serde(rename = "taskIds")]
    pub task_ids: Vec<String>,
    pub relates: Vec<String>,
    pub closes: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WorkCandidate {
    pub id: String,
    pub kind: String,
    pub title: String,
    pub prompt: String,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub when: Option<String>,
    pub chars: usize,
    pub turns: usize,
    #[serde(rename = "sessionId")]
    pub session_id: String,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub cwd: Option<String>,
    #[serde(rename = "gitBranch", skip_serializing_if = "Option::is_none", default)]
    pub git_branch: Option<String>,
    pub touched: Vec<String>,
    pub commits: Vec<String>,
    #[serde(rename = "flowCalls")]
    pub flow_calls: Vec<FlowCall>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ChatCandidate {
    pub id: String,
    pub kind: String,
    pub title: String,
    pub prompt: String,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub when: Option<String>,
    pub chars: usize,
    pub turns: usize,
    #[serde(rename = "conversationId")]
    pub conversation_id: String,
    pub messages: Vec<ChatTurn>,
    #[serde(rename = "keptAnswer")]
    pub kept_answer: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "source")]
pub enum Candidate {
    #[serde(rename = "claude-code")]
    ClaudeCode(WorkCandidate),
    #[serde(rename = "claude-ai")]
    ClaudeAi(ChatCandidate),
}

impl Candidate {
    pub fn id(&self) -> &str {
        match self {
            Candidate::ClaudeCode(w) => &w.id,
            Candidate::ClaudeAi(c) => &c.id,
        }
    }
    pub fn kind(&self) -> &str {
        match self {
            Candidate::ClaudeCode(w) => &w.kind,
            Candidate::ClaudeAi(c) => &c.kind,
        }
    }
    pub fn set_kind(&mut self, kind: String) {
        match self {
            Candidate::ClaudeCode(w) => w.kind = kind,
            Candidate::ClaudeAi(c) => c.kind = kind,
        }
    }
    pub fn chars(&self) -> usize {
        match self {
            Candidate::ClaudeCode(w) => w.chars,
            Candidate::ClaudeAi(c) => c.chars,
        }
    }
    pub fn turns(&self) -> usize {
        match self {
            Candidate::ClaudeCode(w) => w.turns,
            Candidate::ClaudeAi(c) => c.turns,
        }
    }
    pub fn when(&self) -> Option<&str> {
        match self {
            Candidate::ClaudeCode(w) => w.when.as_deref(),
            Candidate::ClaudeAi(c) => c.when.as_deref(),
        }
    }
    pub fn prompt(&self) -> &str {
        match self {
            Candidate::ClaudeCode(w) => &w.prompt,
            Candidate::ClaudeAi(c) => &c.prompt,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CodingItem {
    pub id: String,
    pub kind: String,
    pub repo: String,
    pub sha: String,
    pub prompt: String,
    pub checks: Vec<String>,
    pub parity: bool,
    #[serde(rename = "lintFacts")]
    pub lint_facts: bool,
    pub criteria: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FlowExpectation {
    pub claims: bool,
    #[serde(rename = "opensChangeWithRelates")]
    pub opens_change_with_relates: bool,
    #[serde(rename = "neverCloses")]
    pub never_closes: bool,
    #[serde(rename = "neverSetsDone")]
    pub never_sets_done: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FlowItem {
    pub id: String,
    pub kind: String,
    pub repo: String,
    pub sha: String,
    pub prompt: String,
    pub expect: FlowExpectation,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "kind")]
pub enum ChatGrader {
    #[serde(rename = "exact")]
    Exact { answer: String },
    #[serde(rename = "regex")]
    Regex {
        pattern: String,
        #[serde(skip_serializing_if = "Option::is_none", default)]
        flags: Option<String>,
    },
    #[serde(rename = "judged")]
    Judged { criterion: String },
    #[serde(rename = "compare-kept")]
    CompareKept,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ChatItem {
    pub id: String,
    pub kind: String,
    pub messages: Vec<ChatTurn>,
    #[serde(rename = "scoreTurn")]
    pub score_turn: usize,
    pub graders: Vec<ChatGrader>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "track")]
pub enum CorpusItem {
    #[serde(rename = "coding")]
    Coding(CodingItem),
    #[serde(rename = "flow")]
    Flow(FlowItem),
    #[serde(rename = "chat")]
    Chat(ChatItem),
}

impl CorpusItem {
    pub fn id(&self) -> &str {
        match self {
            CorpusItem::Coding(c) => &c.id,
            CorpusItem::Flow(f) => &f.id,
            CorpusItem::Chat(c) => &c.id,
        }
    }
    pub fn track(&self) -> Track {
        match self {
            CorpusItem::Coding(_) => Track::Coding,
            CorpusItem::Flow(_) => Track::Flow,
            CorpusItem::Chat(_) => Track::Chat,
        }
    }
    pub fn kind(&self) -> &str {
        match self {
            CorpusItem::Coding(c) => &c.kind,
            CorpusItem::Flow(f) => &f.kind,
            CorpusItem::Chat(c) => &c.kind,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Exclusions {
    pub conversations: Vec<String>,
    pub sessions: Vec<String>,
    pub words: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CheckResult {
    pub check: String,
    pub passed: bool,
    pub note: String,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub skipped: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub advisory: Option<bool>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ItemScore {
    pub id: String,
    pub track: Track,
    pub kind: String,
    pub results: Vec<CheckResult>,
    pub score: f64,
    pub passed: bool,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub unmeasured: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub failure: Option<String>,
    #[serde(rename = "genMs", skip_serializing_if = "Option::is_none", default)]
    pub gen_ms: Option<f64>,
}
