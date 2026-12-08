use crate::anti_stall::{CircuitBreakers, Cutoff, IterationSignature, LoopExit};
use crate::approval::PolicyExt;
use crate::hooks::{self, HookEvent, HookPayload, HookSet};
use crate::lock::LockRecover;
use crate::permission_scope::CallScope;
use crate::rules::{Call, RuleEngine, RuleVerdict, Ruleset};
use serde_json::Value;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, oneshot, Notify};
use whelk_connectors::{Connector, ConnectorRegistry};
use whelk_core::event::{
    PermissionOption, PermissionOptionKind, PermissionRequest, PermissionResolution,
    PermissionResolved, SessionEvent,
};

use crate::session_limits::{EgressAsk, EgressDecision, EgressHost};

pub type Seq = i64;

static NEXT_ACTIVITY: AtomicI64 = AtomicI64::new(0);

const SSE_CHANNEL_CAP: usize = 1024;

pub(crate) const REAP_GRACE: Duration = Duration::from_secs(20);

pub type Waker = Arc<dyn Fn(u64) + Send + Sync>;

#[derive(Clone)]
pub struct LoggedEvent {
    pub seq: Seq,
    pub at: i64,
    pub event: SessionEvent,
}

pub(crate) fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub arguments: String,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct TranscriptMsg {
    pub role: String,
    pub content: String,
    pub tool_calls: Vec<ToolCall>,
    pub tool_call_id: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<String>,
}

impl TranscriptMsg {
    fn simple(role: &str, content: String) -> Self {
        TranscriptMsg {
            role: role.to_string(),
            content,
            tool_calls: Vec::new(),
            tool_call_id: None,
            images: Vec::new(),
        }
    }

    fn content_parts(&self) -> serde_json::Value {
        let text = (!self.content.is_empty())
            .then(|| serde_json::json!({ "type": "text", "text": self.content }));
        let pictures = self
            .images
            .iter()
            .map(|url| serde_json::json!({ "type": "image_url", "image_url": { "url": url } }));
        serde_json::Value::Array(text.into_iter().chain(pictures).collect())
    }

    fn to_wire(&self, images: bool) -> serde_json::Value {
        let mut map = serde_json::Map::new();
        map.insert("role".into(), serde_json::json!(self.role));
        if self.content.is_empty() && !self.tool_calls.is_empty() {
            map.insert("content".into(), serde_json::Value::Null);
        } else if images && !self.images.is_empty() {
            map.insert("content".into(), self.content_parts());
        } else {
            map.insert("content".into(), serde_json::json!(self.content));
        }
        if let Some(id) = &self.tool_call_id {
            map.insert("tool_call_id".into(), serde_json::json!(id));
        }
        if !self.tool_calls.is_empty() {
            let calls: Vec<_> = self
                .tool_calls
                .iter()
                .map(|tc| {
                    serde_json::json!({
                        "id": tc.id,
                        "type": "function",
                        "function": { "name": tc.name, "arguments": tc.arguments }
                    })
                })
                .collect();
            map.insert("tool_calls".into(), serde_json::json!(calls));
        }
        serde_json::Value::Object(map)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PermissionReply {
    Once,
    Always,
    AlwaysKind,
    Reject,
}

pub use crate::inbox_log::Prompt;

pub enum InboxMsg {
    User(Prompt),
    FollowUp { prompt: Prompt, queue_id: String },
    StartLoop,
}

impl InboxMsg {
    pub fn into_turn(self, session: &Session) -> Option<Prompt> {
        match self {
            InboxMsg::User(prompt) => Some(prompt),
            InboxMsg::FollowUp { prompt, queue_id } => {
                session.announce_follow_up(&queue_id);
                Some(prompt)
            }
            InboxMsg::StartLoop => None,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum RunPlatform {
    #[default]
    Linux,
    Macos,
}

impl RunPlatform {
    pub fn wire(self) -> &'static str {
        match self {
            RunPlatform::Linux => "linux",
            RunPlatform::Macos => "macos",
        }
    }
}

pub struct Session {
    pub id: String,
    pub created_by: Option<String>,
    agent_id: std::sync::OnceLock<String>,
    harness: std::sync::OnceLock<String>,
    pub parent_id: Option<String>,
    child_host: std::sync::OnceLock<std::sync::Weak<crate::http::AppState>>,
    pub wake: Option<Waker>,
    pub workspace: String,
    pub model_endpoint: String,
    pub model_token: Option<String>,
    model: Mutex<String>,
    pub system_prompt: Option<String>,
    timezone: Mutex<Option<(String, i64)>>,
    unit_system: Mutex<Option<whelk_core::unit_system::UnitSystem>>,
    pub aborted: AtomicBool,
    captured: AtomicBool,
    turn_errored: AtomicBool,
    checkpointed_this_turn: AtomicBool,
    branched_this_session: AtomicBool,
    turn_active: AtomicBool,
    loop_driving: AtomicBool,
    scope_changed: AtomicBool,
    playbook_run: AtomicBool,
    inbox: mpsc::Sender<InboxMsg>,
    turn_counter: AtomicI64,
    shutdown: Notify,
    last_active: AtomicI64,
    connect_lock: tokio::sync::Mutex<()>,
    warm_up: Arc<tokio::sync::Mutex<()>>,
    context_window: Mutex<Option<usize>>,
    image_input: Mutex<HashMap<String, Option<bool>>>,
    schedule: Mutex<Option<ScheduleHandle>>,
    inner: Mutex<SessionInner>,
    pub created_at: i64,
    on_disk: AtomicBool,
    personal: AtomicBool,
    acked: AtomicI64,
    log_dir: Option<Arc<crate::session_log::SessionLogDir>>,
    replay: Mutex<Option<ReplayState>>,
    access: Arc<Mutex<whelk_core::access::AccessTracker>>,
    viewer: Vec<String>,
    brain: Option<Arc<crate::brain::BrainHost>>,
    grants: crate::connector_grants::GrantStore,
    tools: Arc<crate::tool_review::ToolReview>,
    child_batch: Mutex<crate::sessions_tool::ChildBatch>,
    child_turns_pending: AtomicI64,
    child_waiting: AtomicBool,
    child_draft: Mutex<Option<String>>,
    macos_vm: Mutex<Option<Arc<crate::vm_sandbox::VmRun>>>,
}

#[derive(Debug, Default)]
pub struct ReplayState {
    pub recorded: HashMap<String, VecDeque<String>>,
    pub no_tools: bool,
}

/// Reconciles a restored transcript with resume. A turn is complete when the
/// transcript ends with an assistant message that made no tool call. When the
/// last turn is unfinished (a restart interrupted it), this returns how far to
/// keep the transcript — dropping that turn, which the durable inbox re-drives
/// from its un-acked user message — and the results of the tools it did finish,
/// so replay hands them back rather than running a side effect twice.
fn resume_prep(transcript: &[TranscriptMsg]) -> (usize, HashMap<String, VecDeque<String>>) {
    let Some(last_user) = transcript.iter().rposition(|m| m.role == "user") else {
        return (transcript.len(), HashMap::new());
    };
    let complete = transcript
        .last()
        .is_some_and(|m| m.role == "assistant" && m.tool_calls.is_empty());
    if complete {
        return (transcript.len(), HashMap::new());
    }
    let mut names: HashMap<String, String> = HashMap::new();
    let mut recorded: HashMap<String, VecDeque<String>> = HashMap::new();
    for msg in &transcript[last_user..] {
        for call in &msg.tool_calls {
            names.insert(call.id.clone(), call.name.clone());
        }
        if msg.role == "tool" {
            if let Some(name) = msg.tool_call_id.as_ref().and_then(|id| names.get(id)) {
                recorded
                    .entry(name.clone())
                    .or_default()
                    .push_back(msg.content.clone());
            }
        }
    }
    (last_user, recorded)
}

/// How many turns may wait in a session's inbox before a new one is refused.
pub const INBOX_CAP: usize = 256;

pub const RECALL_SUFFIX: &str = "-recall";

const JOB_STILL_RUNNING: &str =
    "This background job has not finished. Its result arrives when the job finishes.";

const SHARE_PREFIX: &str = "shr_";
const SHARE_BYTES: usize = 24;

fn mint_share_token() -> Option<String> {
    use ring::rand::SecureRandom;
    let mut bytes = [0u8; SHARE_BYTES];
    ring::rand::SystemRandom::new().fill(&mut bytes).ok()?;
    Some(format!(
        "{SHARE_PREFIX}{}",
        whelk_core::signature::encode_base64_url(&bytes)
    ))
}

fn shares_match(held: Option<&str>, presented: &str) -> bool {
    held.is_some_and(|held| {
        !presented.is_empty()
            && crate::http::constant_time_eq(held.as_bytes(), presented.as_bytes())
    })
}

fn replay_since(inner: &SessionInner, since: Option<Seq>) -> Vec<LoggedEvent> {
    let mut replay: Vec<LoggedEvent> = match since {
        Some(since) => inner
            .log
            .iter()
            .filter(|e| e.seq > since)
            .cloned()
            .collect(),
        None => Vec::new(),
    };
    if !inner.pending_permissions.is_empty() {
        let shown: HashSet<Seq> = replay.iter().map(|e| e.seq).collect();
        let mut pending: Vec<LoggedEvent> = inner
            .log
            .iter()
            .filter(|e| !shown.contains(&e.seq))
            .filter(|e| match &e.event {
                SessionEvent::PermissionRequest(pr) => {
                    inner.pending_permissions.contains_key(&pr.request_id.0)
                }
                _ => false,
            })
            .cloned()
            .collect();
        if !pending.is_empty() {
            replay.append(&mut pending);
            replay.sort_by_key(|e| e.seq);
        }
    }
    replay
}

struct SessionInner {
    next_seq: Seq,
    log: Vec<LoggedEvent>,
    follow_ups: HashSet<String>,
    listeners: Vec<mpsc::Sender<LoggedEvent>>,
    watchers: Vec<mpsc::Sender<LoggedEvent>>,
    share: Option<String>,
    transcript: Vec<TranscriptMsg>,
    pending_permissions: HashMap<String, oneshot::Sender<PermissionReply>>,
    approved_always: HashMap<String, HashSet<String>>,
    approved_kinds: HashSet<String>,
    /// The session's own worktree, made on the first edit when the base
    /// workspace is on a protected branch (WHK-1621). While set, it replaces
    /// the base workspace, so no edit lands on the person's checkout or main.
    active_worktree: Option<String>,
    /// The person's approval ladder for this session (RD-914), read by the
    /// permission gate before a scoped "always" answer and the rules.
    policy: crate::approval::ApprovalPolicy,
    tool_rounds: usize,
    workspace_scripts: bool,
    local_network: bool,
    platform: RunPlatform,
    owned_workspace: Option<PathBuf>,
    enabled_connectors: HashSet<String>,
    live_connectors: HashMap<String, Arc<dyn Connector>>,
    live_tiers: HashMap<String, String>,
    plugin_proxies: HashMap<String, whelk_connectors::egress_proxy::ProxyHandle>,
    egress: Option<crate::session_limits::SessionEgress>,
    loop_state: Option<LoopState>,
    spent_micros: u64,
    stuck_for: u32,
    tripped_tools: Vec<String>,
    last_loop_exit: Option<String>,
    iterations_run: u32,
    breakers: CircuitBreakers,
    rules: RuleEngine,
    audit: crate::decision_audit::DecisionAudit,
    rule_flags: VecDeque<String>,
    hooks_run: VecDeque<String>,
    hooks: HookSet,
    checkpoints: Vec<crate::checkpoint::Checkpoint>,
    child_tools: Option<HashSet<String>>,
    child_connectors: Option<HashSet<String>>,
    work_tools: Option<HashSet<String>>,
    work_connectors: Option<HashSet<String>>,
    skills_block: Option<String>,
    scope_derived: bool,
    token_budget: Option<u64>,
    tokens_used: u64,
    prompt_tokens_used: u64,
    completion_tokens_used: u64,
}

#[derive(Debug, Clone)]
struct LoopState {
    prompt: String,
    spend_cap_micros: u64,
    spent_micros: u64,
    remaining: u32,
    total: u32,
    done_marker: Option<String>,
    allowed_tools: Option<HashSet<String>>,
    allowed_connectors: Option<HashSet<String>>,
}

pub(crate) fn expand_workspace(raw: &str) -> PathBuf {
    let trimmed = raw.trim();
    if trimmed == "~" {
        if let Ok(home) = std::env::var("HOME") {
            return PathBuf::from(home);
        }
    } else if let Some(rest) = trimmed.strip_prefix("~/") {
        if let Ok(home) = std::env::var("HOME") {
            return PathBuf::from(home).join(rest);
        }
    }
    PathBuf::from(trimmed)
}

const CONVENTIONS_FILES: [&str; 2] = ["CLAUDE.md", "AGENTS.md"];

fn load_conventions(root: &Path, max_bytes: usize) -> Option<String> {
    for name in CONVENTIONS_FILES {
        let Ok(content) = std::fs::read_to_string(root.join(name)) else {
            continue;
        };
        if content.trim().is_empty() {
            continue;
        }
        let (name, content) = match imports_only(&content) {
            Some(imports) => match first_imported(root, &imports) {
                Some(found) => found,
                None => continue,
            },
            None => (name.to_string(), content),
        };
        return Some(crate::context::fit_conventions(&name, &content, max_bytes));
    }
    None
}

fn imports_only(content: &str) -> Option<Vec<&str>> {
    let lines: Vec<&str> = content
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    lines
        .iter()
        .all(|line| line.starts_with('@') && line.len() > 1 && !line.contains(char::is_whitespace))
        .then(|| lines.iter().map(|line| &line[1..]).collect())
}

fn first_imported(root: &Path, imports: &[&str]) -> Option<(String, String)> {
    let canonical_root = root.canonicalize().ok()?;
    imports.iter().find_map(|import| {
        let path = root.join(import).canonicalize().ok()?;
        if !path.starts_with(&canonical_root) {
            return None;
        }
        let content = std::fs::read_to_string(&path).ok()?;
        (!content.trim().is_empty()).then(|| (import.to_string(), content))
    })
}

/// Why a directory may not be a workspace, or `None` when it may.
///
/// The sandbox denies the hub user's home and then allows the workspace, and
/// the later rule wins, so a workspace of `~` or above it hands `bash` the
/// server's own keys and config. A workspace inside Whelk's own state dirs
/// does the same for that state. There is no safe default to fall back to,
/// so the answer is a refusal that names the reason.
pub(crate) fn workspace_refusal(resolved: &Path) -> Option<String> {
    let home = std::env::var("HOME").ok().map(PathBuf::from);
    workspace_refusal_with_home(resolved, home.as_deref())
}

pub(crate) fn workspace_refusal_with_home(resolved: &Path, home: Option<&Path>) -> Option<String> {
    let canonical = resolved.canonicalize().ok()?;
    if canonical.parent().is_none() {
        return Some(format!(
            "workspace \"{}\" is the filesystem root, which is every file on this machine. Name one directory for the agent to act in.",
            resolved.display()
        ));
    }
    let home = home.and_then(|h| h.canonicalize().ok())?;
    if home.starts_with(&canonical) {
        return Some(format!(
            "workspace \"{}\" is your home directory, or above it, which holds this server's own keys and configuration. Name a directory under it for the agent to act in.",
            resolved.display()
        ));
    }
    for state in [home.join(".whelk"), home.join(".config").join("whelk")] {
        if canonical.starts_with(&state) {
            return Some(format!(
                "workspace \"{}\" holds Whelk's own state. Name a different directory.",
                resolved.display()
            ));
        }
    }
    None
}

fn narrowed(
    scope: Option<HashSet<String>>,
    fixed: Option<HashSet<String>>,
) -> Option<HashSet<String>> {
    match (scope, fixed) {
        (None, fixed) => fixed,
        (scope, None) => scope,
        (Some(scope), Some(fixed)) => Some(scope.intersection(&fixed).cloned().collect()),
    }
}

fn sorted_vec(set: &HashSet<String>) -> Vec<String> {
    let mut v: Vec<String> = set.iter().cloned().collect();
    v.sort();
    v
}

const MAX_RULE_FLAGS: usize = 32;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoopStatus {
    pub active: bool,
    pub remaining: u32,
    pub total: u32,
    pub stuck_for: u32,
    pub tripped_tools: Vec<String>,
    pub last_exit: Option<String>,
    pub allowed_tools: Option<Vec<String>>,
    pub allowed_connectors: Option<Vec<String>>,
    pub spent_micros: u64,
    pub spend_cap_micros: Option<u64>,
    pub loop_spent_micros: Option<u64>,
    pub rule_flags: Vec<String>,
    pub hooks_run: Vec<String>,
    pub tokens_used: u64,
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    pub iterations: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PlaybookSchedule {
    pub id: String,
    pub workspace: String,
    pub model: String,
    #[serde(default)]
    pub inputs: HashMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ScheduleSpec {
    pub interval: Duration,
    pub prompt: String,
    pub max_iterations: u32,
    pub done_marker: Option<String>,
    pub allowed_tools: Option<HashSet<String>>,
    pub allowed_connectors: Option<HashSet<String>>,
    pub spend_cap_micros: u64,
    #[serde(default)]
    pub playbook: Option<PlaybookSchedule>,
}

struct ScheduleHandle {
    spec: ScheduleSpec,
    cancel: Arc<Notify>,
}

pub(crate) fn changes_the_workspace(tool: &str) -> bool {
    matches!(tool, "edit_file" | "write_file")
}

impl Session {
    #[allow(clippy::too_many_arguments)]
    fn new(
        id: String,
        created_by: Option<String>,
        workspace: String,
        model_endpoint: String,
        model_token: Option<String>,
        model: String,
        system_prompt: Option<String>,
        inbox: mpsc::Sender<InboxMsg>,
    ) -> Self {
        Session {
            id,
            created_by,
            agent_id: std::sync::OnceLock::new(),
            harness: std::sync::OnceLock::new(),
            parent_id: None,
            child_host: std::sync::OnceLock::new(),
            wake: None,
            workspace,
            model_endpoint,
            model_token,
            model: Mutex::new(model),
            system_prompt,
            timezone: Mutex::new(None),
            unit_system: Mutex::new(None),
            aborted: AtomicBool::new(false),
            captured: AtomicBool::new(false),
            turn_errored: AtomicBool::new(false),
            checkpointed_this_turn: AtomicBool::new(false),
            branched_this_session: AtomicBool::new(false),
            turn_active: AtomicBool::new(false),
            loop_driving: AtomicBool::new(false),
            scope_changed: AtomicBool::new(false),
            playbook_run: AtomicBool::new(false),
            inbox,
            turn_counter: AtomicI64::new(0),
            shutdown: Notify::new(),
            last_active: AtomicI64::new(0),
            connect_lock: tokio::sync::Mutex::new(()),
            warm_up: Arc::default(),
            context_window: Mutex::new(None),
            image_input: Mutex::default(),
            schedule: Mutex::new(None),
            created_at: now_ms(),
            on_disk: AtomicBool::new(false),
            personal: AtomicBool::new(false),
            acked: AtomicI64::new(-1),
            log_dir: None,
            replay: Mutex::new(None),
            inner: Mutex::new(SessionInner {
                next_seq: 0,
                spent_micros: 0,
                log: Vec::new(),
                follow_ups: HashSet::new(),
                listeners: Vec::new(),
                watchers: Vec::new(),
                share: None,
                transcript: Vec::new(),
                pending_permissions: HashMap::new(),
                policy: crate::approval::ApprovalPolicy::standing(),
                tool_rounds: crate::session_limits::DEFAULT_TOOL_ROUNDS,
                workspace_scripts: false,
                local_network: false,
                platform: RunPlatform::Linux,
                owned_workspace: None,
                approved_always: HashMap::new(),
                approved_kinds: HashSet::new(),
                active_worktree: None,
                enabled_connectors: HashSet::new(),
                live_connectors: HashMap::new(),
                live_tiers: HashMap::new(),
                plugin_proxies: HashMap::new(),
                egress: None,
                loop_state: None,
                stuck_for: 0,
                tripped_tools: Vec::new(),
                last_loop_exit: None,
                iterations_run: 0,
                breakers: CircuitBreakers::new(),
                rules: RuleEngine::default(),
                audit: crate::decision_audit::DecisionAudit::default(),
                rule_flags: VecDeque::new(),
                hooks_run: VecDeque::new(),
                hooks: HookSet::default(),
                checkpoints: Vec::new(),
                child_tools: None,
                child_connectors: None,
                work_tools: None,
                work_connectors: None,
                skills_block: None,
                scope_derived: false,
                token_budget: None,
                tokens_used: 0,
                prompt_tokens_used: 0,
                completion_tokens_used: 0,
            }),
            access: Arc::default(),
            viewer: Vec::new(),
            brain: None,
            grants: crate::connector_grants::GrantStore::default(),
            tools: Arc::default(),
            child_batch: Mutex::new(crate::sessions_tool::ChildBatch::default()),
            child_turns_pending: AtomicI64::new(0),
            child_waiting: AtomicBool::new(false),
            child_draft: Mutex::new(None),
            macos_vm: Mutex::new(None),
        }
    }

    pub fn set_macos_vm(&self, vm: Arc<crate::vm_sandbox::VmRun>) {
        *self.macos_vm.lock_recover() = Some(vm);
    }

    pub fn macos_vm(&self) -> Option<Arc<crate::vm_sandbox::VmRun>> {
        self.macos_vm.lock_recover().clone()
    }

    pub async fn teardown_macos_vm(&self) {
        let vm = self.macos_vm.lock_recover().take();
        if let Some(vm) = vm {
            vm.teardown().await;
        }
    }

    pub fn has_workspace(&self) -> bool {
        !self.workspace.trim().is_empty()
    }

    pub fn workspace_root(&self) -> PathBuf {
        if let Some(dir) = self.inner.lock_recover().active_worktree.clone() {
            return expand_workspace(&dir);
        }
        expand_workspace(&self.workspace)
    }

    pub fn active_worktree(&self) -> Option<String> {
        self.inner.lock_recover().active_worktree.clone()
    }

    fn set_active_worktree(&self, dir: String) {
        self.inner.lock_recover().active_worktree = Some(dir);
    }

    /// Before the first edit, move a session off a protected branch onto its
    /// own worktree, so no edit lands on the person's checkout or main
    /// (WHK-1621). It runs once, and does nothing when the base is already on a
    /// feature branch or is not a git repository.
    pub fn ensure_working_branch(&self) {
        if self.branched_this_session.swap(true, Ordering::SeqCst) {
            return;
        }
        if self.active_worktree().is_some() {
            return;
        }
        let base = expand_workspace(&self.workspace);
        if let Some(dir) =
            crate::changes::start_worktree_if_protected(&base, &format!("work/{}", self.id))
        {
            self.set_active_worktree(dir);
        }
    }

    pub fn set_turn_active(&self, active: bool) {
        self.turn_active.store(active, Ordering::SeqCst);
    }

    pub fn turn_active(&self) -> bool {
        self.turn_active.load(Ordering::SeqCst)
    }

    pub fn checkpoint_before_write(&self) {
        if self.checkpointed_this_turn.swap(true, Ordering::SeqCst) {
            return;
        }
        let root = self.workspace_root();
        if !crate::checkpoint::is_git_repo(&root) {
            return;
        }
        let index = self.inner.lock_recover().checkpoints.len();
        let reference = crate::checkpoint::reference_for(&self.id, index);
        let label = format!("{} turn {}", self.id, index);
        match crate::checkpoint::take_checkpoint(&root, &reference, &label) {
            Ok(commit) => {
                self.inner
                    .lock_recover()
                    .checkpoints
                    .push(crate::checkpoint::Checkpoint {
                        reference,
                        commit,
                        turn: index as i64,
                        label,
                        created_at: now_ms(),
                    });
            }
            Err(_) => {
                self.checkpointed_this_turn.store(false, Ordering::SeqCst);
            }
        }
    }

    pub fn reset_checkpoint_flag(&self) {
        self.checkpointed_this_turn.store(false, Ordering::SeqCst);
    }

    pub fn checkpoints(&self) -> Vec<crate::checkpoint::Checkpoint> {
        self.inner.lock_recover().checkpoints.clone()
    }

    pub fn rewind_to_checkpoint(&self, index: usize) -> Result<(), String> {
        if self.turn_active() {
            return Err("a turn is running. Wait for it to finish, then rewind.".to_string());
        }
        let reference = {
            let inner = self.inner.lock_recover();
            let checkpoint = inner
                .checkpoints
                .get(index)
                .ok_or_else(|| format!("no checkpoint {index} in this session"))?;
            checkpoint.reference.clone()
        };
        crate::checkpoint::rewind(&self.workspace_root(), &reference)
    }

    /// Queues a turn. False when the session is shutting down, or when the
    /// inbox already holds `INBOX_CAP` turns nobody has drained: a client can
    /// not grow a session's memory without bound by posting into a long loop.
    fn inbox_log(&self) -> Option<crate::inbox_log::InboxLog> {
        self.log_dir
            .as_ref()
            .map(|dir| crate::inbox_log::InboxLog::at(dir.root(), &self.id))
    }

    fn persist_enqueue(&self, kind: crate::inbox_log::InboxKind) {
        if !self.on_disk() {
            return;
        }
        if let Some(log) = self.inbox_log() {
            if let Err(why) = log.enqueue(&kind) {
                crate::log_warn!(
                    "session {}: a queued turn did not reach the durable inbox ({why}); it stays in memory only",
                    self.id
                );
            }
        }
    }

    pub fn enqueue(&self, text: String) -> bool {
        self.enqueue_prompt(Prompt::text(text))
    }

    pub fn enqueue_prompt(&self, prompt: Prompt) -> bool {
        if self.inbox.try_send(InboxMsg::User(prompt.clone())).is_err() {
            return false;
        }
        self.persist_enqueue(crate::inbox_log::InboxKind::User(prompt));
        true
    }

    pub fn claim_follow_up(&self, queue_id: &str) -> bool {
        let mut inner = self.inner.lock_recover();
        let dequeued = inner.log.iter().any(|logged| {
            matches!(&logged.event, SessionEvent::PromptDequeued(d) if d.queue_id.0 == queue_id)
        });
        !dequeued && inner.follow_ups.insert(queue_id.to_string())
    }

    fn release_follow_up(&self, queue_id: &str) {
        self.inner.lock_recover().follow_ups.remove(queue_id);
    }

    pub fn enqueue_follow_up(&self, prompt: Prompt, queue_id: String) -> bool {
        let msg = InboxMsg::FollowUp {
            prompt: prompt.clone(),
            queue_id: queue_id.clone(),
        };
        if self.inbox.try_send(msg).is_err() {
            self.release_follow_up(&queue_id);
            return false;
        }
        self.persist_enqueue(crate::inbox_log::InboxKind::FollowUp {
            text: prompt.text,
            queue_id,
            images: prompt.images,
            message_id: prompt.message_id,
        });
        true
    }

    pub fn announce_follow_up(&self, queue_id: &str) {
        self.emit(whelk_core::outbox::follow_up_sent(queue_id));
    }

    pub fn enqueue_loop_start(&self) -> bool {
        if self.inbox.try_send(InboxMsg::StartLoop).is_err() {
            return false;
        }
        self.persist_enqueue(crate::inbox_log::InboxKind::StartLoop);
        true
    }

    pub fn ack_inbox_one(&self) {
        if !self.on_disk() {
            return;
        }
        if let Some(log) = self.inbox_log() {
            if let Err(why) = log.consume_one() {
                crate::log_warn!(
                    "session {}: the durable inbox did not record a consumed turn ({why}); it may replay after a restart",
                    self.id
                );
            }
        }
    }

    pub fn shutdown(&self) {
        self.aborted.store(true, Ordering::SeqCst);
        self.reject_pending_permissions();
        self.clear_schedule();
        self.drop_grants();
        self.shutdown.notify_one();
    }

    fn drop_grants(&self) {
        let (connectors, proxies, egress) = {
            let mut inner = self.inner.lock_recover();
            inner.live_tiers.clear();
            (
                std::mem::take(&mut inner.live_connectors),
                std::mem::take(&mut inner.plugin_proxies),
                inner.egress.take(),
            )
        };
        drop(connectors);
        drop(proxies);
        drop(egress);
    }

    pub fn set_egress(&self, egress: crate::session_limits::SessionEgress) {
        self.inner.lock_recover().egress = Some(egress);
    }

    pub fn sandbox_egress(&self) -> whelk_connectors::mcp::Egress {
        self.inner
            .lock_recover()
            .egress
            .as_ref()
            .map_or(whelk_connectors::mcp::Egress::Denied, |egress| {
                egress.sandbox_egress()
            })
    }

    pub fn egress_hosts(&self) -> Vec<crate::session_limits::EgressHost> {
        self.inner
            .lock_recover()
            .egress
            .as_ref()
            .map(|egress| egress.hosts_snapshot())
            .unwrap_or_default()
    }

    pub async fn shutdown_notified(&self) {
        self.shutdown.notified().await;
    }

    pub fn touch(&self) {
        self.last_active.store(
            NEXT_ACTIVITY.fetch_add(1, Ordering::SeqCst),
            Ordering::SeqCst,
        );
    }

    pub fn last_active(&self) -> i64 {
        self.last_active.load(Ordering::SeqCst)
    }

    pub fn emit(&self, event: SessionEvent) {
        if matches!(event, SessionEvent::Error(_)) {
            self.turn_errored.store(true, Ordering::SeqCst);
        }
        self.append(event);
    }

    pub fn emit_notice(&self, notice: whelk_core::event::SessionError) {
        self.append(SessionEvent::Error(notice));
    }

    fn append(&self, event: SessionEvent) {
        self.touch();
        if matches!(event, SessionEvent::PermissionRequest(_)) {
            let unattended = self.inner.lock_recover().listeners.is_empty();
            if unattended {
                if let Some(wake) = self.wake.as_ref() {
                    wake(REAP_GRACE.as_secs());
                }
            }
        }
        let mut inner = self.inner.lock_recover();
        if let SessionEvent::MessageEnd(whelk_core::event::MessageEnd {
            usage: Some(usage), ..
        }) = &event
        {
            let prompt = usage.prompt_tokens.unwrap_or(0).max(0) as u64;
            let completion = usage.completion_tokens.unwrap_or(0).max(0) as u64;
            inner.prompt_tokens_used = inner.prompt_tokens_used.saturating_add(prompt);
            inner.completion_tokens_used = inner.completion_tokens_used.saturating_add(completion);
            inner.tokens_used = inner.tokens_used.saturating_add(prompt + completion);
        }
        let event = self.access.lock_recover().stamp(event);
        let seq = inner.next_seq;
        inner.next_seq += 1;
        let logged = LoggedEvent {
            seq,
            at: now_ms(),
            event,
        };
        inner.log.push(logged.clone());
        inner
            .listeners
            .retain(|tx| tx.try_send(logged.clone()).is_ok());
        inner
            .watchers
            .retain(|tx| tx.try_send(logged.clone()).is_ok());
        if self.on_disk() {
            if let Some(dir) = &self.log_dir {
                if let Err(why) = dir.append(&self.id, &logged) {
                    crate::log_warn!(
                        "session {}: its log on disk did not take position {seq} ({why}); the in-memory log still holds it",
                        self.id
                    );
                }
            }
        }
        drop(inner);
    }

    pub fn is_hosted(&self) -> bool {
        self.on_disk() && !self.is_personal()
    }

    pub fn is_personal(&self) -> bool {
        self.personal.load(Ordering::SeqCst)
    }

    pub fn on_disk(&self) -> bool {
        self.on_disk.load(Ordering::SeqCst)
    }

    pub(crate) fn transcript_snapshot(&self) -> Vec<TranscriptMsg> {
        self.inner.lock_recover().transcript.clone()
    }

    pub(crate) fn replace_transcript(&self, read: usize, compacted: Vec<TranscriptMsg>) -> bool {
        {
            let mut inner = self.inner.lock_recover();
            if inner.transcript.len() != read {
                return false;
            }
            inner.transcript = compacted;
        }
        self.persist_transcript();
        true
    }

    pub fn acked_seq(&self) -> Seq {
        self.acked.load(Ordering::SeqCst)
    }

    pub fn mark_hosted(&self) {
        self.personal.store(false, Ordering::SeqCst);
        self.write_to_disk();
    }

    pub fn keep_personal(&self) {
        if self.is_hosted() {
            return;
        }
        self.personal.store(true, Ordering::SeqCst);
        self.write_to_disk();
    }

    fn write_to_disk(&self) {
        let Some(dir) = &self.log_dir else {
            return;
        };
        if let Err(why) = dir.write_record(&self.hosted_record()) {
            crate::log_warn!("session {}: its record did not reach disk ({why})", self.id);
        }
        let inner = self.inner.lock_recover();
        let first = !self.on_disk.swap(true, Ordering::SeqCst);
        if first {
            if let Err(why) = dir.rewrite(&self.id, &inner.log) {
                crate::log_warn!("session {}: its log did not reach disk ({why})", self.id);
            }
        }
        drop(inner);
        self.persist_transcript();
    }

    pub fn stamp_snapshot(
        &self,
        snapshot: whelk_core::event::ContextSnapshot,
    ) -> whelk_core::event::ContextSnapshot {
        self.access.lock_recover().stamp_snapshot(snapshot)
    }

    pub fn ack(&self, seq: Seq) {
        self.acked.fetch_max(seq, Ordering::SeqCst);
        if self.on_disk() {
            self.write_to_disk();
        }
    }

    pub fn judge(
        &self,
        approver: Option<String>,
        message_id: whelk_core::event::MessageId,
        tool_call_id: Option<String>,
        verdict: whelk_core::event::VerdictKind,
        correction: Option<String>,
        prompt: Option<String>,
    ) -> bool {
        let (model, sources, known) = {
            let inner = self.inner.lock_recover();
            let mut model = None;
            let mut sources: Vec<String> = Vec::new();
            let mut known = false;
            let mut tools_of_message: HashSet<String> = HashSet::new();
            for logged in &inner.log {
                match &logged.event {
                    SessionEvent::MessageStart(start) if start.message_id == message_id => {
                        known = true;
                        model = start.model.clone();
                    }
                    SessionEvent::ContextSnapshot(snapshot)
                        if snapshot.message_id == message_id =>
                    {
                        sources.push(snapshot.mention.clone());
                    }
                    SessionEvent::ToolCallStart(start) if start.message_id == message_id => {
                        tools_of_message.insert(start.tool_call_id.0.clone());
                        if let Some(source) = &start.source {
                            sources.push(source.connector_id.clone());
                        }
                    }
                    _ => {}
                }
            }
            if let Some(tool) = &tool_call_id {
                known = known && tools_of_message.contains(tool);
            }
            sources.sort();
            sources.dedup();
            (model, sources, known)
        };
        if !known {
            return false;
        }
        self.emit(SessionEvent::Verdict(whelk_core::event::Verdict {
            message_id,
            tool_call_id,
            verdict,
            correction: correction.filter(|c| !c.trim().is_empty()),
            prompt: prompt.filter(|p| !p.trim().is_empty()),
            approver,
            model,
            route: Some(self.model()),
            sources,
        }));
        true
    }

    pub fn log_since(&self, since: Seq) -> Vec<LoggedEvent> {
        self.inner
            .lock_recover()
            .log
            .iter()
            .filter(|logged| logged.seq >= since)
            .cloned()
            .collect()
    }

    pub fn next_seq(&self) -> Seq {
        self.inner.lock_recover().next_seq
    }

    pub fn dataset(&self) -> whelk_core::dataset::Dataset {
        let inner = self.inner.lock_recover();
        whelk_core::dataset::fold_dataset(inner.log.iter().map(|logged| (logged.at, &logged.event)))
    }

    pub fn archive(
        &self,
        exported_from: Option<String>,
        redact: &[String],
    ) -> whelk_core::session_archive::SessionArchive {
        let events: Vec<whelk_core::session_archive::ArchivedSessionEvent> = self
            .inner
            .lock_recover()
            .log
            .iter()
            .map(|logged| whelk_core::session_archive::ArchivedSessionEvent {
                seq: logged.seq,
                at: logged.at,
                event: serde_json::to_value(&logged.event).unwrap_or(serde_json::Value::Null),
            })
            .collect();
        let prompts: Vec<String> = self
            .inner
            .lock_recover()
            .transcript
            .iter()
            .filter(|message| message.role == "user")
            .map(|message| message.content.clone())
            .collect();
        let archive = whelk_core::session_archive::SessionArchive {
            version: whelk_core::session_archive::SESSION_ARCHIVE_VERSION,
            exported_at_ms: now_ms(),
            exported_from,
            prompts,
            session: whelk_core::session_archive::ArchivedSession {
                id: self.id.clone(),
                created_by: self.created_by.clone(),
                workspace: self.workspace.clone(),
                model: self.model(),
                system_prompt: self.system_prompt.clone(),
                policy: self.policy().wire().to_string(),
                created_at_ms: self.created_at,
            },
            events,
            seals: Vec::new(),
            redacted_fields: Vec::new(),
        };
        whelk_core::session_archive::redact(archive, redact)
    }

    pub fn adopt_archive(&self, archive: &whelk_core::session_archive::SessionArchive) -> bool {
        let mut inner = self.inner.lock_recover();
        if !inner.log.is_empty() {
            return false;
        }
        for turn in whelk_core::replay::script_from_archive(archive) {
            inner
                .transcript
                .push(TranscriptMsg::simple("user", turn.prompt));
            inner
                .transcript
                .push(TranscriptMsg::simple("assistant", turn.reference));
        }
        let mut seq: Seq = 0;
        for row in &archive.events {
            let Ok(event) = serde_json::from_value::<SessionEvent>(row.event.clone()) else {
                continue;
            };
            inner.log.push(LoggedEvent {
                seq,
                at: row.at,
                event,
            });
            seq += 1;
        }
        inner.next_seq = seq;
        drop(inner);
        self.mark_hosted();
        true
    }

    fn hosted_record(&self) -> crate::session_log::HostedRecord {
        let (child_tools, child_connectors) = {
            let inner = self.inner.lock_recover();
            (
                inner.child_tools.as_ref().map(sorted_vec),
                inner.child_connectors.as_ref().map(sorted_vec),
            )
        };
        crate::session_log::HostedRecord {
            id: self.id.clone(),
            created_by: self.created_by.clone(),
            parent_id: self.parent_id.clone(),
            child_tools,
            child_connectors,
            workspace: self.workspace.clone(),
            model_endpoint: self.model_endpoint.clone(),
            proxied: self.model_token.is_some(),
            model: self.model(),
            system_prompt: self.system_prompt.clone(),
            policy: self.policy().wire().to_string(),
            created_at_ms: self.created_at,
            hosted_at_ms: now_ms(),
            acked_seq: self.acked_seq(),
            schedule: self.schedule_spec(),
            personal: self.is_personal(),
            agent: self.agent_id(),
            harness: self.harness(),
            share: self.share_token(),
        }
    }

    pub fn subscribe(&self, since: Option<Seq>) -> (Vec<LoggedEvent>, mpsc::Receiver<LoggedEvent>) {
        let (tx, rx) = mpsc::channel(SSE_CHANNEL_CAP);
        let mut inner = self.inner.lock_recover();
        let replay = replay_since(&inner, since);
        inner.listeners.push(tx);
        (replay, rx)
    }

    pub fn watch(
        &self,
        share: &str,
        since: Option<Seq>,
    ) -> Option<(Vec<LoggedEvent>, mpsc::Receiver<LoggedEvent>)> {
        let (tx, rx) = mpsc::channel(SSE_CHANNEL_CAP);
        let mut inner = self.inner.lock_recover();
        if !shares_match(inner.share.as_deref(), share) {
            return None;
        }
        let replay = replay_since(&inner, since);
        inner.watchers.push(tx);
        Some((replay, rx))
    }

    pub fn share_token(&self) -> Option<String> {
        self.inner.lock_recover().share.clone()
    }

    pub fn share(&self) -> Option<String> {
        let token = {
            let mut inner = self.inner.lock_recover();
            if let Some(token) = &inner.share {
                return Some(token.clone());
            }
            let token = mint_share_token()?;
            inner.share = Some(token.clone());
            token
        };
        self.refresh_record();
        Some(token)
    }

    pub fn unshare(&self) -> bool {
        let had = {
            let mut inner = self.inner.lock_recover();
            inner.watchers.clear();
            inner.share.take().is_some()
        };
        if had {
            self.refresh_record();
        }
        had
    }

    fn refresh_record(&self) {
        if !self.on_disk() {
            return;
        }
        let Some(dir) = &self.log_dir else {
            return;
        };
        if let Err(why) = dir.write_record(&self.hosted_record()) {
            crate::log_warn!("session {}: its record did not reach disk ({why})", self.id);
        }
    }

    pub fn reap_if_orphaned_and_parked(&self) -> bool {
        let mut inner = self.inner.lock_recover();
        inner.listeners.retain(|tx| !tx.is_closed());
        if !inner.listeners.is_empty() || inner.pending_permissions.is_empty() {
            return false;
        }
        let pending: Vec<_> = inner.pending_permissions.drain().collect();
        drop(inner);
        self.aborted.store(true, Ordering::SeqCst);
        self.withdraw(pending);
        true
    }

    pub fn push_user(&self, text: String) {
        self.push_prompt(Prompt::text(text));
    }

    pub fn log_prompt(&self, prompt: &Prompt) {
        let Some(id) = prompt.message_id.clone() else {
            return;
        };
        let message_id: whelk_core::event::MessageId = id.into();
        self.emit(SessionEvent::MessageStart(
            whelk_core::event::MessageStart {
                message_id: message_id.clone(),
                role: whelk_core::event::Role::User,
                model: None,
                server: None,
                supersedes: None,
                access: None,
            },
        ));
        self.emit(SessionEvent::MessageDelta(
            whelk_core::event::MessageDelta {
                message_id: message_id.clone(),
                channel: whelk_core::event::Channel::Text,
                text: prompt.text.clone(),
                output_tokens: None,
            },
        ));
        self.emit(SessionEvent::MessageEnd(whelk_core::event::MessageEnd {
            message_id,
            stop_reason: whelk_core::event::StopReason::Natural,
            usage: None,
        }));
    }

    pub fn push_prompt(&self, prompt: Prompt) {
        self.inner.lock_recover().transcript.push(TranscriptMsg {
            images: prompt.images,
            ..TranscriptMsg::simple("user", prompt.text)
        });
        self.persist_transcript();
    }

    fn persist_transcript(&self) {
        if !self.on_disk() {
            return;
        }
        let Some(dir) = &self.log_dir else {
            return;
        };
        let snapshot = self.inner.lock_recover().transcript.clone();
        if let Err(why) = dir.write_transcript(&self.id, &snapshot) {
            crate::log_warn!(
                "session {}: its transcript did not reach disk ({why}); a restart will lose its context",
                self.id
            );
        }
    }

    pub fn push_assistant(&self, text: String) {
        self.inner
            .lock_recover()
            .transcript
            .push(TranscriptMsg::simple("assistant", text));
        self.persist_transcript();
    }

    pub fn push_assistant_tool_calls(&self, text: String, tool_calls: Vec<ToolCall>) {
        self.inner.lock_recover().transcript.push(TranscriptMsg {
            role: "assistant".to_string(),
            content: text,
            tool_calls,
            tool_call_id: None,
            images: Vec::new(),
        });
        self.persist_transcript();
    }

    pub fn push_tool_result(&self, tool_call_id: String, result: String) {
        self.inner.lock_recover().transcript.push(TranscriptMsg {
            role: "tool".to_string(),
            content: crate::redact::apply(&result).0,
            tool_calls: Vec::new(),
            tool_call_id: Some(tool_call_id),
            images: Vec::new(),
        });
        self.persist_transcript();
    }

    pub fn brain(&self) -> Option<Arc<crate::brain::Brain>> {
        self.brain.as_ref()?.current()
    }

    pub fn viewer(&self) -> Vec<String> {
        self.viewer.clone()
    }

    pub fn last_user_text(&self) -> Option<String> {
        let inner = self.inner.lock_recover();
        let last = inner.transcript.last()?;
        (last.role == "user").then(|| last.content.clone())
    }

    pub fn pop_trailing_user(&self) {
        {
            let mut inner = self.inner.lock_recover();
            let recalled = inner.transcript.len() >= 2 && {
                let call = &inner.transcript[inner.transcript.len() - 2];
                call.tool_calls.len() == 1 && call.tool_calls[0].id.ends_with(RECALL_SUFFIX)
            };
            if recalled {
                let keep = inner.transcript.len() - 2;
                inner.transcript.truncate(keep);
            }
            if inner.transcript.last().map(|m| m.role.as_str()) == Some("user") {
                inner.transcript.pop();
            }
        }
        self.persist_transcript();
    }

    pub fn request_messages(
        &self,
        tools: &HashSet<String>,
        has_any_tools: bool,
    ) -> Vec<serde_json::Value> {
        self.messages_with(self.system_prompt_for(tools, has_any_tools, usize::MAX))
    }

    pub fn system_prompt_for(
        &self,
        tools: &HashSet<String>,
        has_any_tools: bool,
        conventions_bytes: usize,
    ) -> String {
        let conventions = load_conventions(&self.workspace_root(), conventions_bytes);
        let mut prompt = crate::prompt::effective_system_prompt(
            self.system_prompt.as_deref(),
            conventions.as_deref(),
            tools,
            has_any_tools,
        );
        if let Some((zone, offset)) = self.timezone.lock_recover().clone() {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0);
            prompt.push_str("\n\n");
            prompt.push_str(&crate::prompt::now_line(now, offset, &zone));
        }
        if let Some(system) = *self.unit_system.lock_recover() {
            prompt.push_str("\n\n");
            prompt.push_str(&crate::prompt::units_line(system.label()));
        }
        prompt
    }

    pub fn set_timezone(&self, zone: String, offset_minutes: i64) {
        if zone.trim().is_empty() {
            return;
        }
        *self.timezone.lock_recover() = Some((zone, offset_minutes));
    }

    pub fn set_unit_system(&self, system: whelk_core::unit_system::UnitSystem) {
        *self.unit_system.lock_recover() = Some(system);
    }

    /// Whether the person uses imperial units, for a connector's output.
    pub fn imperial(&self) -> bool {
        self.unit_system
            .lock_recover()
            .map(whelk_core::unit_system::UnitSystem::is_imperial)
            .unwrap_or(false)
    }

    pub fn timezone_offset(&self) -> i64 {
        self.timezone
            .lock_recover()
            .as_ref()
            .map(|(_, offset)| *offset)
            .unwrap_or(0)
    }

    pub fn messages_with(&self, system: String) -> Vec<serde_json::Value> {
        self.messages_for(system, true)
    }

    pub fn messages_for(&self, system: String, images: bool) -> Vec<serde_json::Value> {
        let inner = self.inner.lock_recover();
        let mut results: HashMap<&str, &TranscriptMsg> = HashMap::new();
        for message in &inner.transcript {
            if message.role == "tool" {
                if let Some(id) = &message.tool_call_id {
                    results.insert(id.as_str(), message);
                }
            }
        }
        let mut messages = Vec::with_capacity(inner.transcript.len() + 1);
        messages.push(TranscriptMsg::simple("system", system).to_wire(images));
        let mut summaries: Vec<&str> = Vec::new();
        for message in &inner.transcript {
            if message.role == "tool" {
                continue;
            }
            if crate::context::is_summary(message) {
                summaries.push(&message.content);
                continue;
            }
            let asks = message.role == "user";
            if !summaries.is_empty() {
                if asks {
                    summaries.push(&message.content);
                }
                let merged = TranscriptMsg {
                    images: if asks {
                        message.images.clone()
                    } else {
                        Vec::new()
                    },
                    ..TranscriptMsg::simple("user", summaries.join("\n\n"))
                };
                messages.push(merged.to_wire(images));
                summaries.clear();
                if asks {
                    continue;
                }
            }
            messages.push(message.to_wire(images));
            for call in &message.tool_calls {
                match results.get(call.id.as_str()) {
                    Some(result) => messages.push(result.to_wire(images)),
                    None => messages.push(
                        TranscriptMsg {
                            tool_call_id: Some(call.id.clone()),
                            ..TranscriptMsg::simple("tool", JOB_STILL_RUNNING.to_string())
                        }
                        .to_wire(images),
                    ),
                }
            }
        }
        if !summaries.is_empty() {
            messages.push(TranscriptMsg::simple("user", summaries.join("\n\n")).to_wire(images));
        }
        messages
    }

    pub fn model(&self) -> String {
        self.model.lock_recover().clone()
    }

    pub fn set_model(&self, model: String) {
        *self.model.lock_recover() = model;
        *self.context_window.lock_recover() = None;
        if self.on_disk() {
            self.write_to_disk();
        }
    }

    pub(crate) fn holds_images(&self) -> bool {
        self.inner
            .lock_recover()
            .transcript
            .iter()
            .any(|message| !message.images.is_empty())
    }

    pub(crate) fn known_image_input(&self, model: &str) -> Option<Option<bool>> {
        self.image_input.lock_recover().get(model).copied()
    }

    pub(crate) fn keep_image_input(&self, model: String, accepts: Option<bool>) {
        self.image_input.lock_recover().insert(model, accepts);
    }

    pub(crate) fn known_context_window(&self) -> Option<usize> {
        *self.context_window.lock_recover()
    }

    pub(crate) fn keep_context_window(&self, window: usize) -> usize {
        *self.context_window.lock_recover().get_or_insert(window)
    }

    pub(crate) fn begin_warm_up(&self) -> Option<tokio::sync::OwnedMutexGuard<()>> {
        self.warm_up.clone().try_lock_owned().ok()
    }

    pub(crate) async fn warm_up_finished(&self) {
        let _done = self.warm_up.lock().await;
    }

    pub fn register_permission(&self, request_id: String) -> oneshot::Receiver<PermissionReply> {
        let (tx, rx) = oneshot::channel();
        self.inner
            .lock_recover()
            .pending_permissions
            .insert(request_id, tx);
        rx
    }

    pub fn resolve_permission(&self, request_id: &str, reply: PermissionReply) -> bool {
        let sender = self
            .inner
            .lock_recover()
            .pending_permissions
            .remove(request_id);
        if let Some(tx) = sender {
            let _ = tx.send(reply);
            true
        } else {
            false
        }
    }

    pub fn reject_pending_permissions(&self) {
        let pending: Vec<_> = self
            .inner
            .lock_recover()
            .pending_permissions
            .drain()
            .collect();
        self.withdraw(pending);
    }

    fn withdraw(&self, pending: Vec<(String, oneshot::Sender<PermissionReply>)>) {
        for (request_id, tx) in pending {
            let _ = tx.send(PermissionReply::Reject);
            self.emit(SessionEvent::PermissionResolved(PermissionResolved {
                request_id: request_id.as_str().into(),
                resolution: PermissionResolution::TurnEnded,
            }));
        }
    }

    pub fn has_pending_permission(&self) -> bool {
        !self.inner.lock_recover().pending_permissions.is_empty()
    }

    pub fn policy(&self) -> crate::approval::ApprovalPolicy {
        self.inner.lock_recover().policy
    }

    pub fn gated_policy(&self) -> crate::approval::ApprovalPolicy {
        crate::managed_policy::gated_rung(self.policy())
    }

    pub fn set_policy(&self, policy: crate::approval::ApprovalPolicy) {
        self.inner.lock_recover().policy = policy;
    }

    pub fn tool_rounds(&self) -> usize {
        self.inner.lock_recover().tool_rounds
    }

    pub fn set_tool_rounds(&self, rounds: usize) {
        self.inner.lock_recover().tool_rounds = rounds;
    }

    pub fn set_workspace_scripts(&self, allowed: bool) {
        self.inner.lock_recover().workspace_scripts = allowed;
    }

    pub fn set_local_network(&self, allowed: bool) {
        self.inner.lock_recover().local_network = allowed;
    }

    pub fn set_platform(&self, platform: RunPlatform) {
        self.inner.lock_recover().platform = platform;
    }

    pub fn platform(&self) -> RunPlatform {
        self.inner.lock_recover().platform
    }

    pub fn set_owned_workspace(&self, dir: PathBuf) {
        self.inner.lock_recover().owned_workspace = Some(dir);
    }

    pub fn owned_workspace(&self) -> Option<PathBuf> {
        self.inner.lock_recover().owned_workspace.clone()
    }

    pub fn tool_limits(&self) -> whelk_tools::Limits {
        let egress = self.sandbox_egress();
        let inner = self.inner.lock_recover();
        whelk_tools::Limits {
            egress,
            workspace_scripts: inner.workspace_scripts,
            local_network: inner.local_network,
            max_timeout_secs: crate::session_limits::tool_timeout_ceiling(),
        }
    }

    pub fn is_always_approved(&self, scope: &CallScope) -> bool {
        let inner = self.inner.lock_recover();
        if inner.approved_kinds.contains(&scope.tool) {
            return true;
        }
        let Some(approved) = inner.approved_always.get(&scope.tool) else {
            return false;
        };
        scope.atoms.iter().all(|atom| approved.contains(atom))
    }

    pub fn approve_always(&self, scope: &CallScope) {
        let mut inner = self.inner.lock_recover();
        let approved = inner.approved_always.entry(scope.tool.clone()).or_default();
        for atom in &scope.atoms {
            approved.insert(atom.clone());
        }
    }

    pub fn approve_kind(&self, tool: &str) {
        self.inner
            .lock_recover()
            .approved_kinds
            .insert(tool.to_string());
    }

    pub fn forget_always_approvals(&self) {
        let mut inner = self.inner.lock_recover();
        inner.approved_always.clear();
        inner.approved_kinds.clear();
    }

    pub fn enabled_connectors(&self) -> Vec<String> {
        let mut ids: Vec<String> = self
            .inner
            .lock_recover()
            .enabled_connectors
            .iter()
            .cloned()
            .collect();
        ids.sort();
        ids
    }

    pub fn set_connector_enabled(&self, id: &str, enabled: bool) {
        let mut inner = self.inner.lock_recover();
        if enabled {
            inner.enabled_connectors.insert(id.to_string());
        } else {
            inner.enabled_connectors.remove(id);
        }
    }

    pub fn connector_registry(&self) -> ConnectorRegistry {
        let memory_path = self.agent_id().map(|id| crate::agents::memory_path(&id));
        let mut registry = crate::connectors::registry_for_agent(
            &self.enabled_connectors(),
            self.workspace_root(),
            memory_path,
        );
        self.reap_dead_connectors();
        if self
            .enabled_connectors()
            .iter()
            .any(|id| id == crate::tool_review::CATALOG_ID)
        {
            for connector in self.tools.api_connectors() {
                if let Err(why) = registry.register(connector) {
                    crate::log_error!("an OpenAPI source was not advertised: {why}");
                }
            }
        }
        if let Some(brain) = self.brain() {
            let access = Arc::clone(&self.access);
            let connector = crate::brain::BrainConnector {
                brain,
                viewer: self.viewer(),
                seat: self.created_by.clone(),
                agent: self.model(),
                mark: Arc::new(move || access.lock_recover().mark()),
                reads_only: false,
            };
            if let Err(why) = registry.register(Arc::new(connector)) {
                crate::log_error!("the org brain was not advertised: {why}");
            }
        }
        let mut browser: Option<(crate::vault::BrowserKind, Arc<dyn Connector>)> = None;
        for (id, connector) in self.live_connectors() {
            if let Some(kind) = crate::vault::BrowserKind::from_id(&id) {
                browser = Some((kind, Arc::clone(&connector)));
            }
            let tier = self.live_tier(&id);
            if let Err(why) = registry.register_tiered(connector, tier) {
                // A live connector that shares a first-party id is not
                // advertised beside it; the ids were checked at install, so
                // this is the sentence for the case the check did not see.
                crate::log_error!("live connector `{id}` was not advertised: {why}");
            }
        }
        if let Some((kind, driver)) = browser {
            let vault = crate::vault::VaultConnector::new(driver, kind);
            if let Err(why) = registry.register(Arc::new(vault)) {
                crate::log_error!("the credential vault was not advertised: {why}");
            }
        }
        self.grants.restrict(&mut registry);
        registry
    }

    pub fn set_live_tier(&self, id: &str, tier: Option<String>) {
        let mut inner = self.inner.lock_recover();
        match tier {
            Some(tier) => {
                inner.live_tiers.insert(id.to_string(), tier);
            }
            None => {
                inner.live_tiers.remove(id);
            }
        }
    }

    fn live_tier(&self, id: &str) -> Option<String> {
        self.inner.lock_recover().live_tiers.get(id).cloned()
    }

    pub fn reap_dead_connectors(&self) -> Vec<String> {
        let mut inner = self.inner.lock_recover();
        let dead: Vec<String> = inner
            .live_connectors
            .iter()
            .filter(|(_, connector)| !connector.healthy())
            .map(|(id, _)| id.clone())
            .collect();
        for id in &dead {
            inner.live_connectors.remove(id);
            inner.live_tiers.remove(id);
        }
        dead
    }

    pub fn set_live_connector(&self, id: &str, connector: Arc<dyn Connector>) {
        self.inner
            .lock_recover()
            .live_connectors
            .insert(id.to_string(), connector);
    }

    pub fn set_plugin_proxy(&self, id: &str, proxy: whelk_connectors::egress_proxy::ProxyHandle) {
        self.inner
            .lock_recover()
            .plugin_proxies
            .insert(id.to_string(), proxy);
    }

    pub fn remove_live_connector(&self, id: &str) -> Option<Arc<dyn Connector>> {
        self.inner.lock_recover().live_connectors.remove(id)
    }

    pub fn has_live_connector(&self, id: &str) -> bool {
        self.inner.lock_recover().live_connectors.contains_key(id)
    }

    pub fn connect_lock(&self) -> &tokio::sync::Mutex<()> {
        &self.connect_lock
    }

    pub fn reset_turn_error(&self) {
        self.turn_errored.store(false, Ordering::SeqCst);
    }

    pub fn turn_errored(&self) -> bool {
        self.turn_errored.load(Ordering::SeqCst)
    }

    pub fn set_loop_driving(&self, driving: bool) {
        self.loop_driving.store(driving, Ordering::SeqCst);
    }

    pub fn loop_driving(&self) -> bool {
        self.loop_driving.load(Ordering::SeqCst)
    }

    pub fn mark_playbook_run(&self) {
        self.playbook_run.store(true, Ordering::SeqCst);
    }

    pub fn is_playbook_run(&self) -> bool {
        self.playbook_run.load(Ordering::SeqCst)
    }

    pub fn set_loop_scope(
        &self,
        allowed_tools: Option<HashSet<String>>,
        allowed_connectors: Option<HashSet<String>>,
    ) {
        let mut inner = self.inner.lock_recover();
        if let Some(state) = inner.loop_state.as_mut() {
            state.allowed_tools = allowed_tools;
            state.allowed_connectors = allowed_connectors;
        }
    }

    #[must_use]
    pub fn start_loop(
        &self,
        prompt: String,
        max_iterations: u32,
        done_marker: Option<String>,
        allowed_tools: Option<HashSet<String>>,
        allowed_connectors: Option<HashSet<String>>,
        spend_cap_micros: u64,
    ) -> bool {
        let total = max_iterations.max(1);
        let mut inner = self.inner.lock_recover();
        if inner.loop_state.is_some() {
            return false;
        }
        inner.iterations_run = 0;
        inner.last_loop_exit = None;
        inner.loop_state = Some(LoopState {
            prompt,
            spend_cap_micros,
            spent_micros: 0,
            remaining: total,
            total,
            done_marker,
            allowed_tools,
            allowed_connectors,
        });
        true
    }

    pub fn spent_micros(&self) -> u64 {
        self.inner.lock_recover().spent_micros
    }

    pub fn loop_spend_cap(&self) -> Option<u64> {
        self.inner
            .lock_recover()
            .loop_state
            .as_ref()
            .map(|s| s.spend_cap_micros)
    }

    pub fn charge(&self, micros: u64) {
        let mut inner = self.inner.lock_recover();
        inner.spent_micros = inner.spent_micros.saturating_add(micros);
        if let Some(state) = inner.loop_state.as_mut() {
            state.spent_micros = state.spent_micros.saturating_add(micros);
        }
    }

    pub fn may_spend(&self, micros: u64) -> bool {
        let inner = self.inner.lock_recover();
        match inner.loop_state.as_ref() {
            None => true,
            Some(state) => state.spent_micros.saturating_add(micros) <= state.spend_cap_micros,
        }
    }

    pub fn loop_spent_micros(&self) -> Option<u64> {
        self.inner
            .lock_recover()
            .loop_state
            .as_ref()
            .map(|s| s.spent_micros)
    }

    pub fn replay_result(&self, name: &str) -> Option<String> {
        let mut replay = self.replay.lock_recover();
        let state = replay.as_mut()?;
        Some(
            state
                .recorded
                .get_mut(name)
                .and_then(|queue| queue.pop_front())
                .unwrap_or_default(),
        )
    }

    pub fn set_replay(&self, state: Option<ReplayState>) {
        *self.replay.lock_recover() = state;
    }

    /// Pin a Work session to a tool scope that holds across its message turns,
    /// not only inside a loop. A client that knows a task needs a few tools
    /// sets this at arm time. The server then sends only those schemas and names
    /// only those tools in the prompt, so the base context is smaller
    /// (WHK-1674). It narrows the loop scope and the child scope, so it never
    /// widens either.
    pub fn set_work_scope(
        &self,
        tools: Option<HashSet<String>>,
        connectors: Option<HashSet<String>>,
    ) {
        let mut inner = self.inner.lock_recover();
        inner.work_tools = tools;
        inner.work_connectors = connectors;
    }

    /// The skills block for the system prompt, resolved once at arm from the
    /// session's skills allowlist. `None` means no skill library is served.
    pub fn set_skills_block(&self, block: Option<String>) {
        self.inner.lock_recover().skills_block = block;
    }

    pub fn skills_block(&self) -> Option<String> {
        self.inner.lock_recover().skills_block.clone()
    }

    pub fn active_tool_scope(&self) -> Option<HashSet<String>> {
        let inner = self.inner.lock_recover();
        let fixed = narrowed(inner.work_tools.clone(), inner.child_tools.clone());
        drop(inner);
        narrowed(self.loop_tool_scope(), fixed)
    }

    pub fn active_connector_scope(&self) -> Option<HashSet<String>> {
        let inner = self.inner.lock_recover();
        let fixed = narrowed(
            inner.work_connectors.clone(),
            inner.child_connectors.clone(),
        );
        drop(inner);
        narrowed(self.loop_connector_scope(), fixed)
    }

    /// Whether the server must derive a tool scope for this session from the
    /// first prompt (WHK-1784). It derives once, and only for a session that
    /// nothing else scopes. A loop scope, a child scope or an explicit
    /// `allowed_tools` from the caller already names the scope, so the server
    /// honors that and does not derive.
    pub fn needs_scope_derivation(&self) -> bool {
        !self.inner.lock_recover().scope_derived && self.active_tool_scope().is_none()
    }

    /// Mark the scope derivation done, so the server derives one time even when
    /// the derivation finds no scope and leaves the session on the full list.
    pub fn mark_scope_derived(&self) {
        self.inner.lock_recover().scope_derived = true;
    }

    /// Add a tool to the Work scope so a later turn may call it. The widen card
    /// (WHK-1784) calls this after the person approves an out-of-scope tool. It
    /// never touches the loop scope or the child scope, so a locked loop or a
    /// locked child stays locked.
    pub fn widen_work_tool(&self, name: &str) {
        let mut inner = self.inner.lock_recover();
        if let Some(tools) = inner.work_tools.as_mut() {
            tools.insert(name.to_string());
            self.scope_changed.store(true, Ordering::SeqCst);
        }
    }

    /// Whether the tool scope changed since the last read, and clear the flag.
    /// The turn loop reads this each round. A widen mid-turn makes the loop
    /// build the tool list again, so the model gets the schema of a tool it
    /// just added (WHK-1784).
    pub fn take_scope_changed(&self) -> bool {
        self.scope_changed.swap(false, Ordering::SeqCst)
    }

    /// Whether the session offers the request_tools meta-tool (WHK-1784). It
    /// offers it only for a widenable Work scope: a session scoped by its work
    /// tools, with no loop scope and no child scope. A locked loop, a locked
    /// child or a fail-closed empty loop never offers it, so those scopes stay
    /// locked.
    pub fn offers_tool_requests(&self) -> bool {
        let inner = self.inner.lock_recover();
        let has_work = inner.work_tools.as_ref().is_some_and(|set| !set.is_empty());
        let child_locked = inner.child_tools.is_some();
        drop(inner);
        has_work && !child_locked && self.loop_tool_scope().is_none()
    }

    /// Whether only the Work scope keeps a tool out of reach. The widen card
    /// appears only when this is true. A loop scope or a child scope that
    /// excludes the tool keeps it locked, so the card never offers to widen a
    /// deliberately locked loop or child.
    pub fn work_scope_excludes(&self, name: &str) -> bool {
        let inner = self.inner.lock_recover();
        let work_excludes = inner
            .work_tools
            .as_ref()
            .is_some_and(|set| !set.contains(name));
        let child_ok = inner
            .child_tools
            .as_ref()
            .is_none_or(|set| set.contains(name));
        drop(inner);
        let loop_ok = self.loop_tool_scope().is_none_or(|set| set.contains(name));
        work_excludes && child_ok && loop_ok
    }

    fn loop_tool_scope(&self) -> Option<HashSet<String>> {
        if self
            .replay
            .lock_recover()
            .as_ref()
            .is_some_and(|state| state.no_tools)
        {
            return Some(HashSet::new());
        }
        if !self.loop_driving.load(Ordering::SeqCst) {
            return None;
        }
        self.inner
            .lock_recover()
            .loop_state
            .as_ref()
            .and_then(|s| s.allowed_tools.clone())
    }

    fn loop_connector_scope(&self) -> Option<HashSet<String>> {
        if !self.loop_driving.load(Ordering::SeqCst) {
            return None;
        }
        self.inner
            .lock_recover()
            .loop_state
            .as_ref()
            .and_then(|s| s.allowed_connectors.clone())
    }

    pub fn take_loop_iteration(&self) -> Option<String> {
        let mut inner = self.inner.lock_recover();
        let step = match inner.loop_state.as_mut() {
            Some(state) if state.remaining > 0 => {
                let first = state.remaining == state.total;
                state.remaining -= 1;
                if first {
                    Some(state.prompt.clone())
                } else {
                    Some(Self::next_step_directive(
                        &state.prompt,
                        state.done_marker.as_deref(),
                    ))
                }
            }
            _ => {
                inner.loop_state = None;
                None
            }
        };
        if step.is_some() {
            inner.iterations_run = inner.iterations_run.saturating_add(1);
        }
        step
    }

    fn next_step_directive(goal: &str, done_marker: Option<&str>) -> String {
        let stop = match done_marker {
            Some(marker) => format!("When the goal is met, reply with {marker} and stop."),
            None => "When the goal is met, say so and stop.".to_string(),
        };
        format!(
            "Keep working toward this goal:\n\n{goal}\n\nRead what you have already done in \
             this session, decide the single next step that moves the goal forward, and take \
             it. Do not repeat a step that is already done. {stop}"
        )
    }

    pub fn loop_is_done(&self) -> bool {
        let inner = self.inner.lock_recover();
        let Some(marker) = inner
            .loop_state
            .as_ref()
            .and_then(|s| s.done_marker.as_ref())
        else {
            return false;
        };
        inner
            .transcript
            .iter()
            .rev()
            .find(|m| m.role == "assistant" && !m.content.is_empty())
            .is_some_and(|m| m.content.contains(marker.as_str()))
    }

    pub fn stop_loop(&self) -> bool {
        self.inner.lock_recover().loop_state.take().is_some()
    }

    pub fn last_assistant_text(&self) -> Option<String> {
        self.inner
            .lock_recover()
            .transcript
            .iter()
            .rev()
            .find(|m| m.role == "assistant" && !m.content.is_empty())
            .map(|m| m.content.clone())
    }

    pub fn digest(&self) -> crate::digest::SessionDigest {
        const BATCH: usize = 512;
        let mut folded = crate::digest::DigestFold::new();
        let mut from = 0;
        loop {
            let batch: Vec<SessionEvent> = {
                let inner = self.inner.lock_recover();
                inner
                    .log
                    .iter()
                    .skip(from)
                    .take(BATCH)
                    .map(|logged| logged.event.clone())
                    .collect()
            };
            if batch.is_empty() {
                break;
            }
            from += batch.len();
            folded.push_all(&batch);
        }
        let mut digest = folded.finish(&self.id, &self.workspace);
        digest.parent_id = self.parent_id.clone();
        digest
    }

    pub fn last_turn_signature(&self) -> IterationSignature {
        let inner = self.inner.lock_recover();
        let start = inner
            .transcript
            .iter()
            .rposition(|m| m.role == "user")
            .map_or(0, |i| i + 1);
        let turn = &inner.transcript[start..];
        let text: String = turn
            .iter()
            .filter(|m| m.role == "assistant")
            .map(|m| m.content.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        let calls: Vec<(&str, &str)> = turn
            .iter()
            .flat_map(|m| m.tool_calls.iter())
            .map(|c| (c.name.as_str(), c.arguments.as_str()))
            .collect();
        let outputs: Vec<&str> = turn
            .iter()
            .filter(|m| m.role == "tool")
            .map(|m| m.content.as_str())
            .collect();
        IterationSignature::of(&text, calls, outputs)
    }

    pub fn record_tool_outcome(
        &self,
        tool: &str,
        args: &str,
        output: &str,
        error: Option<&str>,
    ) -> Option<Cutoff> {
        let mut inner = self.inner.lock_recover();
        if error.is_none() && changes_the_workspace(tool) {
            inner.breakers = CircuitBreakers::new();
            inner.tripped_tools.clear();
            return None;
        }
        let cutoff = if error.is_some() {
            inner
                .breakers
                .record(tool, error)
                .then(|| Cutoff::Failing(tool.to_string()))
        } else {
            inner.breakers.record(tool, None);
            inner
                .breakers
                .record_no_progress(tool, args, output)
                .then(|| Cutoff::NoProgress(tool.to_string()))
        };
        inner.tripped_tools = inner.breakers.tripped().to_vec();
        cutoff
    }

    pub fn tool_is_cut_off(&self, tool: &str) -> bool {
        self.inner.lock_recover().breakers.is_open(tool)
    }

    pub fn judge_call(
        &self,
        tool: &str,
        args: &Value,
        reaches_third_party: bool,
        price_micros: Option<u64>,
    ) -> RuleVerdict {
        let mut inner = self.inner.lock_recover();
        let verdict = inner.rules.judge(Call {
            tool,
            args,
            reaches_third_party,
            price_micros,
        });
        if let RuleVerdict::Flag { rule, why } = &verdict {
            inner.rule_flags.push_back(format!("{rule}: {why}"));
            while inner.rule_flags.len() > MAX_RULE_FLAGS {
                inner.rule_flags.pop_front();
            }
        }
        verdict
    }

    pub fn pre_tool_hooks(&self) -> HookSet {
        self.inner.lock_recover().hooks.clone()
    }

    pub async fn run_post_tool_hooks(&self, tool: &str, args: &Value, result: &str) -> Vec<String> {
        let hooks = {
            let inner = self.inner.lock_recover();
            inner.hooks.clone()
        };
        if hooks.is_empty() {
            return Vec::new();
        }
        let payload = HookPayload {
            event: HookEvent::PostToolCall.wire(),
            session_id: &self.id,
            workspace: &self.workspace,
            tool: Some(tool),
            arguments: Some(args),
            result: Some(result),
        };
        let (_, ran) = hooks::judge(&hooks, HookEvent::PostToolCall, tool, &payload).await;
        ran
    }

    pub fn record_hooks_run(&self, ran: &[String]) {
        if ran.is_empty() {
            return;
        }
        let mut inner = self.inner.lock_recover();
        for id in ran {
            inner.hooks_run.push_back(id.clone());
            while inner.hooks_run.len() > MAX_RULE_FLAGS {
                inner.hooks_run.pop_front();
            }
        }
    }

    pub fn record_tool_dispatched(
        &self,
        tool: &str,
        args: &Value,
        reaches_third_party: bool,
        price_micros: Option<u64>,
    ) {
        let mut inner = self.inner.lock_recover();
        inner.rules.record_dispatched(Call {
            tool,
            args,
            reaches_third_party,
            price_micros,
        });
    }

    pub fn decision_audit(&self) -> crate::decision_audit::DecisionAudit {
        self.inner.lock_recover().audit.clone()
    }

    pub fn reset_breakers(&self) {
        let mut inner = self.inner.lock_recover();
        inner.breakers = CircuitBreakers::new();
        inner.tripped_tools.clear();
        inner.rule_flags.clear();
        inner.hooks_run.clear();
    }

    pub fn reset_tool_breakers(&self) {
        let mut inner = self.inner.lock_recover();
        inner.breakers = CircuitBreakers::new();
        inner.tripped_tools.clear();
    }

    pub fn reset_breakers_before_turn(&self) {
        if !self.loop_driving() {
            self.reset_tool_breakers();
        }
    }

    pub fn record_loop_progress(&self, stuck_for: u32, tripped: &[String]) {
        let mut inner = self.inner.lock_recover();
        inner.stuck_for = stuck_for;
        inner.tripped_tools = tripped.to_vec();
    }

    pub fn record_loop_exit(&self, exit: &LoopExit) {
        let mut inner = self.inner.lock_recover();
        inner.last_loop_exit = Some(exit.reason().to_string());
        inner.stuck_for = 0;
    }

    pub fn inject_loop_turn(&self, prompt: String) {
        self.push_user(prompt);
    }

    pub fn loop_status(&self) -> LoopStatus {
        let inner = self.inner.lock_recover();
        match inner.loop_state.as_ref() {
            Some(s) => LoopStatus {
                stuck_for: inner.stuck_for,
                tripped_tools: inner.tripped_tools.clone(),
                last_exit: inner.last_loop_exit.clone(),
                active: true,
                remaining: s.remaining,
                total: s.total,
                allowed_tools: s.allowed_tools.as_ref().map(sorted_vec),
                allowed_connectors: s.allowed_connectors.as_ref().map(sorted_vec),
                spent_micros: inner.spent_micros,
                spend_cap_micros: Some(s.spend_cap_micros),
                loop_spent_micros: Some(s.spent_micros),
                rule_flags: inner.rule_flags.iter().cloned().collect(),
                hooks_run: inner.hooks_run.iter().cloned().collect(),
                tokens_used: inner.tokens_used,
                prompt_tokens: inner.prompt_tokens_used,
                completion_tokens: inner.completion_tokens_used,
                iterations: inner.iterations_run,
            },
            None => LoopStatus {
                stuck_for: 0,
                tripped_tools: inner.tripped_tools.clone(),
                last_exit: inner.last_loop_exit.clone(),
                active: false,
                remaining: 0,
                total: 0,
                allowed_tools: None,
                allowed_connectors: None,
                spent_micros: inner.spent_micros,
                spend_cap_micros: None,
                loop_spent_micros: None,
                rule_flags: inner.rule_flags.iter().cloned().collect(),
                hooks_run: inner.hooks_run.iter().cloned().collect(),
                tokens_used: inner.tokens_used,
                prompt_tokens: inner.prompt_tokens_used,
                completion_tokens: inner.completion_tokens_used,
                iterations: inner.iterations_run,
            },
        }
    }

    #[must_use]
    pub fn set_schedule(&self, spec: ScheduleSpec) -> Option<Arc<Notify>> {
        let mut slot = self.schedule.lock_recover();
        if slot.is_some() {
            return None;
        }
        let cancel = Arc::new(Notify::new());
        *slot = Some(ScheduleHandle {
            spec,
            cancel: cancel.clone(),
        });
        Some(cancel)
    }

    pub fn clear_schedule(&self) -> bool {
        let taken = self.schedule.lock_recover().take();
        if let Some(handle) = &taken {
            handle.cancel.notify_one();
        }
        taken.is_some()
    }

    pub fn schedule_spec(&self) -> Option<ScheduleSpec> {
        self.schedule
            .lock_recover()
            .as_ref()
            .map(|h| h.spec.clone())
    }

    pub fn has_schedule(&self) -> bool {
        self.schedule.lock_recover().is_some()
    }

    pub fn is_looping(&self) -> bool {
        self.inner.lock_recover().loop_state.is_some()
    }

    pub fn discard_schedule(&self, cancel: &Arc<Notify>) {
        let mut slot = self.schedule.lock_recover();
        if slot
            .as_ref()
            .is_some_and(|h| Arc::ptr_eq(&h.cancel, cancel))
        {
            *slot = None;
        }
    }

    fn live_connectors(&self) -> Vec<(String, Arc<dyn Connector>)> {
        self.inner
            .lock_recover()
            .live_connectors
            .iter()
            .map(|(id, c)| (id.clone(), c.clone()))
            .collect()
    }

    pub fn set_child_host(&self, state: &Arc<crate::http::AppState>) {
        let _ = self.child_host.set(Arc::downgrade(state));
    }

    pub(crate) fn child_host(&self) -> Option<Arc<crate::http::AppState>> {
        self.child_host.get().and_then(std::sync::Weak::upgrade)
    }

    pub fn can_start_children(&self) -> bool {
        self.parent_id.is_none() && self.child_host().is_some()
    }

    pub(crate) fn child_batch_begin(&self, child_id: &str) {
        self.child_batch.lock_recover().begin(child_id);
    }

    pub(crate) fn child_batch_holds(&self, child_id: &str) -> bool {
        self.child_batch.lock_recover().holds(child_id)
    }

    pub(crate) fn child_batch_finish(
        &self,
        outcome: crate::sessions_tool::ChildOutcome,
    ) -> Option<Vec<crate::sessions_tool::ChildOutcome>> {
        self.child_batch.lock_recover().finish(outcome)
    }

    pub(crate) fn note_child_turn_queued(&self) {
        self.child_turns_pending.fetch_add(1, Ordering::SeqCst);
    }

    pub(crate) fn note_child_turn_done(&self) -> bool {
        self.child_turns_pending
            .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |v| {
                (v > 0).then_some(v - 1)
            })
            == Ok(1)
    }

    pub(crate) fn child_waiting_swap(&self, waiting: bool) -> bool {
        self.child_waiting.swap(waiting, Ordering::SeqCst)
    }

    pub(crate) fn is_child_waiting(&self) -> bool {
        self.child_waiting.load(Ordering::SeqCst)
    }

    pub fn child_draft(&self) -> Option<String> {
        self.child_draft.lock_recover().clone()
    }

    pub fn set_child_draft(&self, draft: Option<String>) {
        *self.child_draft.lock_recover() = draft;
    }

    pub fn child_prompt(&self) -> Option<String> {
        self.inner
            .lock_recover()
            .transcript
            .iter()
            .find(|m| m.role == "user" && !m.content.trim().is_empty())
            .map(|m| m.content.clone())
    }

    pub fn recent_exchanges(&self, max: usize) -> Vec<(String, String)> {
        let inner = self.inner.lock_recover();
        let mut rows: Vec<(String, String)> = inner
            .transcript
            .iter()
            .filter(|m| (m.role == "user" || m.role == "assistant") && !m.content.trim().is_empty())
            .map(|m| (m.role.clone(), m.content.clone()))
            .collect();
        if rows.len() > max {
            rows = rows.split_off(rows.len() - max);
        }
        rows
    }

    pub(crate) fn limit_as_child(
        &self,
        parent: &Session,
        tools: HashSet<String>,
        connectors: Option<HashSet<String>>,
        rounds: usize,
        token_budget: Option<u64>,
    ) {
        let (policy, scripts, network, platform, enabled, live) = {
            let from = parent.inner.lock_recover();
            (
                from.policy,
                from.workspace_scripts,
                from.local_network,
                from.platform,
                from.enabled_connectors.clone(),
                from.live_connectors.clone(),
            )
        };
        let mut inner = self.inner.lock_recover();
        inner.policy = policy;
        inner.workspace_scripts = scripts;
        inner.local_network = network;
        inner.platform = platform;
        inner.enabled_connectors = enabled;
        inner.live_connectors = live;
        inner.child_tools = Some(tools);
        inner.child_connectors = connectors;
        inner.tool_rounds = rounds;
        inner.token_budget = token_budget;
    }

    pub fn set_token_budget(&self, budget: Option<u64>) {
        self.inner.lock_recover().token_budget = budget;
    }

    pub fn spent_token_budget(&self) -> Option<(u64, u64)> {
        let inner = self.inner.lock_recover();
        let budget = inner.token_budget?;
        (inner.tokens_used >= budget).then_some((inner.tokens_used, budget))
    }

    pub fn final_answer(&self) -> Option<String> {
        let inner = self.inner.lock_recover();
        let last = inner.transcript.last()?;
        (last.role == "assistant" && last.tool_calls.is_empty() && !last.content.trim().is_empty())
            .then(|| last.content.clone())
    }

    pub fn last_error(&self) -> Option<String> {
        self.inner
            .lock_recover()
            .log
            .iter()
            .rev()
            .find_map(|logged| match &logged.event {
                SessionEvent::Error(error) => Some(error.message.clone()),
                _ => None,
            })
    }

    pub fn next_assistant_id(&self) -> String {
        let n = self.turn_counter.fetch_add(1, Ordering::SeqCst);
        format!("{}-msg-{}", self.id, n)
    }
}

/// Holds the session that an egress proxy belongs to. The proxy starts before
/// the session exists, so the slot binds the two after the session is made. The
/// proxy keeps a `Weak`, so the proxy never keeps the session alive.
pub type EgressSessionSlot = Arc<OnceLock<Weak<Session>>>;

const EGRESS_ASK_TIMEOUT: Duration = Duration::from_secs(300);
const EGRESS_ASK_POLL: Duration = Duration::from_millis(500);

/// Builds the callback that the egress proxy runs when a command asks to reach
/// a third-party host that no one approved yet (WHK-1689). It emits a
/// `PermissionRequest` and blocks the proxy thread for the person's answer, the
/// same approval the person gives a tool call. The metadata and unroutable
/// addresses never reach this callback: the proxy policy refuses them first.
pub fn egress_ask(slot: EgressSessionSlot, hosts: Arc<Mutex<Vec<EgressHost>>>) -> EgressAsk {
    let handle = tokio::runtime::Handle::current();
    Arc::new(move |host: &str, port: u16| -> EgressDecision {
        let Some(session) = slot.get().and_then(Weak::upgrade) else {
            return EgressDecision::Deny;
        };
        let request_id = format!("egress-{}", session.next_assistant_id());
        let mut receiver = session.register_permission(request_id.clone());
        session.emit(egress_permission_event(&request_id, host, port));
        let deadline = Instant::now() + EGRESS_ASK_TIMEOUT;
        let reply = handle.block_on(async {
            loop {
                if session.aborted.load(Ordering::SeqCst) {
                    return PermissionReply::Reject;
                }
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    return PermissionReply::Reject;
                }
                match tokio::time::timeout(EGRESS_ASK_POLL.min(remaining), &mut receiver).await {
                    Ok(Ok(reply)) => return reply,
                    Ok(Err(_)) => return PermissionReply::Reject,
                    Err(_) => continue,
                }
            }
        });
        match reply {
            PermissionReply::Reject => EgressDecision::Deny,
            PermissionReply::Once => EgressDecision::Allow,
            PermissionReply::Always | PermissionReply::AlwaysKind => {
                let entry = EgressHost {
                    host: host
                        .trim_matches(['[', ']'])
                        .trim_end_matches('.')
                        .to_ascii_lowercase(),
                    port,
                };
                let mut guard = hosts.lock_recover();
                if !guard.contains(&entry) {
                    guard.push(entry);
                }
                EgressDecision::Allow
            }
        }
    })
}

fn egress_permission_event(request_id: &str, host: &str, port: u16) -> SessionEvent {
    SessionEvent::PermissionRequest(PermissionRequest {
        request_id: request_id.to_string().into(),
        tool_call_id: None,
        title: format!("Allow the agent to reach {host}?"),
        detail: Some(format!("The agent asked to connect to {host}:{port}.")),
        options: vec![
            PermissionOption {
                id: "once".to_string().into(),
                label: "Allow once".to_string(),
                kind: PermissionOptionKind::Allow,
            },
            PermissionOption {
                id: "always".to_string().into(),
                label: "Allow for this session".to_string(),
                kind: PermissionOptionKind::AllowAlways,
            },
            PermissionOption {
                id: "reject".to_string().into(),
                label: "Reject".to_string(),
                kind: PermissionOptionKind::Deny,
            },
        ],
        kind: Some("egress".to_string()),
        patterns: None,
        always_scope: Some(vec![format!("{host}:{port}")]),
        working_directory: None,
        agent: None,
        reversibility: None,
        anchor: None,
    })
}

const MAX_SESSIONS: usize = 512;

pub const MAX_CONCURRENT_LOOPS: usize = 64;

pub struct SessionStore {
    sessions: Mutex<HashMap<String, Arc<Session>>>,
    id_counter: AtomicI64,
    boot: String,
    wake: Option<Waker>,
    rules: Arc<Ruleset>,
    audit: crate::decision_audit::DecisionAudit,
    hooks: HookSet,
    log_dir: Option<Arc<crate::session_log::SessionLogDir>>,
    persist_personal: bool,
    access: Arc<whelk_core::access::AccessPolicy>,
    brain: Option<Arc<crate::brain::BrainHost>>,
    grants: crate::connector_grants::GrantStore,
    tools: Arc<crate::tool_review::ToolReview>,
}

fn boot_token() -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    format!("{now:x}")
}

impl SessionStore {
    pub fn new() -> Self {
        SessionStore {
            sessions: Mutex::new(HashMap::new()),
            id_counter: AtomicI64::new(0),
            boot: boot_token(),
            wake: None,
            rules: Arc::new(Ruleset::default()),
            audit: crate::decision_audit::DecisionAudit::default(),
            hooks: HookSet::default(),
            log_dir: None,
            persist_personal: false,
            access: Arc::default(),
            brain: None,
            grants: crate::connector_grants::GrantStore::default(),
            tools: Arc::default(),
        }
    }

    pub fn with_grants(mut self, grants: crate::connector_grants::GrantStore) -> Self {
        self.grants = grants;
        self
    }

    pub fn grants(&self) -> crate::connector_grants::GrantStore {
        self.grants.clone()
    }

    pub fn with_tools(mut self, tools: Arc<crate::tool_review::ToolReview>) -> Self {
        self.tools = tools;
        self
    }

    pub fn tools(&self) -> Arc<crate::tool_review::ToolReview> {
        Arc::clone(&self.tools)
    }

    pub fn with_brain(mut self, brain: Option<Arc<crate::brain::BrainHost>>) -> Self {
        self.brain = brain;
        self
    }

    pub fn access_policy(&self) -> Arc<whelk_core::access::AccessPolicy> {
        Arc::clone(&self.access)
    }

    fn attach(&self, session: &mut Session, log: &[LoggedEvent]) {
        let seat = session.created_by.as_deref();
        let mut tracker = whelk_core::access::AccessTracker::new(Arc::clone(&self.access));
        tracker.resume(log.iter().map(|logged| &logged.event));
        tracker.bind_source(whelk_core::brain::SOURCE, self.access.clearance(seat));
        session.access = Arc::new(Mutex::new(tracker));
        session.viewer = self.access.access_for(seat);
        session.brain = self.brain.clone();
        session.grants = self.grants.clone();
        session.tools = Arc::clone(&self.tools);
    }

    pub fn with_access(mut self, policy: whelk_core::access::AccessPolicy) -> Self {
        self.access = Arc::new(policy);
        self
    }

    pub fn with_log_dir(mut self, dir: crate::session_log::SessionLogDir) -> Self {
        self.log_dir = Some(Arc::new(dir));
        self
    }

    pub fn with_personal_persistence(mut self, on: bool) -> Self {
        self.persist_personal = on;
        self
    }

    pub fn keep_if_persisting(&self, session: &Session) {
        if self.persist_personal {
            session.keep_personal();
        }
    }

    pub fn log_dir(&self) -> Option<&crate::session_log::SessionLogDir> {
        self.log_dir.as_deref()
    }

    pub fn restore_hosted(
        &self,
        proxy_token: Option<String>,
    ) -> Vec<(Arc<Session>, mpsc::Receiver<InboxMsg>, Option<ScheduleSpec>)> {
        let Some(dir) = &self.log_dir else {
            return Vec::new();
        };
        let mut restored = Vec::new();
        let mut highest: i64 = -1;
        for record in dir.records() {
            if let Some(n) = record
                .id
                .rsplit('_')
                .next()
                .and_then(|n| n.parse::<i64>().ok())
            {
                highest = highest.max(n);
            }
            let (tx, rx) = mpsc::channel(INBOX_CAP);
            let replay_tx = tx.clone();
            let mut session = Session::new(
                record.id.clone(),
                record.created_by.clone(),
                record.workspace.clone(),
                record.model_endpoint.clone(),
                if record.proxied {
                    proxy_token.clone()
                } else {
                    None
                },
                record.model.clone(),
                record.system_prompt.clone(),
                tx,
            );
            session.wake = self.wake.clone();
            session.parent_id = record.parent_id.clone();
            if let Some(agent) = &record.agent {
                let _ = session.agent_id.set(agent.clone());
            }
            if let Some(harness) = &record.harness {
                let _ = session.harness.set(harness.clone());
            }
            session.inner.lock_recover().share = record.share.clone();
            session.created_at = record.created_at_ms;
            session.on_disk = AtomicBool::new(true);
            session.personal = AtomicBool::new(record.personal);
            session.acked = AtomicI64::new(record.acked_seq);
            session.log_dir = Some(Arc::clone(dir));
            let log = dir.read_log(&record.id);
            self.attach(&mut session, &log);
            let resume_recorded;
            {
                let mut inner = session.inner.lock_recover();
                inner.rules = RuleEngine::new(Arc::clone(&self.rules));
                inner.audit = self.audit.clone();
                inner.hooks = self.hooks.clone();
                if let Some(policy) = crate::approval::ApprovalPolicy::parse(&record.policy) {
                    inner.policy = policy;
                }
                inner.child_tools = record
                    .child_tools
                    .clone()
                    .map(|tools| tools.into_iter().collect())
                    .or_else(|| record.parent_id.as_ref().map(|_| HashSet::new()));
                inner.child_connectors = record
                    .child_connectors
                    .clone()
                    .map(|ids| ids.into_iter().collect());
                inner.next_seq = log.last().map(|last| last.seq + 1).unwrap_or(0);
                inner.log = log;
                inner.transcript = dir.read_transcript(&record.id);
                let (keep, recorded) = resume_prep(&inner.transcript);
                inner.transcript.truncate(keep);
                resume_recorded = recorded;
            }
            let session = Arc::new(session);
            if !resume_recorded.is_empty() {
                session.set_replay(Some(ReplayState {
                    recorded: resume_recorded,
                    no_tools: false,
                }));
            }
            if let Some(inbox) = session.inbox_log() {
                match inbox.recover() {
                    Ok(recovered) => {
                        if !recovered.dead_lettered.is_empty() {
                            crate::log_warn!(
                                "session {}: {} queued turn(s) failed on {} restarts and moved to the dead-letter file, not replayed",
                                record.id,
                                recovered.dead_lettered.len(),
                                crate::inbox_log::MAX_ATTEMPTS
                            );
                        }
                        for kind in recovered.pending {
                            let msg = match kind {
                                crate::inbox_log::InboxKind::User(prompt) => InboxMsg::User(prompt),
                                crate::inbox_log::InboxKind::FollowUp {
                                    text,
                                    queue_id,
                                    images,
                                    message_id,
                                } => {
                                    session.claim_follow_up(&queue_id);
                                    InboxMsg::FollowUp {
                                        prompt: Prompt {
                                            text,
                                            images,
                                            message_id,
                                        },
                                        queue_id,
                                    }
                                }
                                crate::inbox_log::InboxKind::StartLoop => InboxMsg::StartLoop,
                            };
                            let _ = replay_tx.try_send(msg);
                        }
                    }
                    Err(why) => crate::log_warn!(
                        "session {}: its durable inbox could not be recovered ({why}); queued turns may be lost",
                        record.id
                    ),
                }
            }
            drop(replay_tx);
            session.touch();
            self.sessions
                .lock_recover()
                .insert(record.id.clone(), session.clone());
            if crate::git_workspace::owner_of(&session.workspace_root()).as_deref()
                == Some(session.id.as_str())
            {
                session.set_owned_workspace(session.workspace_root());
            }
            restored.push((session, rx, record.schedule.clone()));
        }
        if highest >= 0 {
            self.id_counter.fetch_max(highest + 1, Ordering::SeqCst);
        }
        restored
    }

    pub fn sweep_retention(
        &self,
        retention: crate::session_log::Retention,
        now_ms: i64,
    ) -> Vec<String> {
        let Some(dir) = &self.log_dir else {
            return Vec::new();
        };
        let live: Vec<Arc<Session>> = self.sessions.lock_recover().values().cloned().collect();
        let protected: HashSet<String> = live
            .iter()
            .filter(|s| s.is_looping() || s.has_schedule() || s.has_pending_permission())
            .map(|s| s.id.clone())
            .collect();
        let removed = dir.sweep(retention, now_ms, &protected);
        for session in live {
            if removed.contains(&session.id) {
                session.on_disk.store(false, Ordering::SeqCst);
            }
        }
        removed
    }

    pub fn prune_past_window(&self, cutoff_ms: i64) -> Vec<String> {
        let Some(dir) = &self.log_dir else {
            return Vec::new();
        };
        let protected: HashSet<String> = self
            .sessions
            .lock_recover()
            .values()
            .filter(|s| s.is_looping() || s.has_schedule() || s.has_pending_permission())
            .map(|s| s.id.clone())
            .collect();
        let pruned = dir.idle_before(cutoff_ms, &protected);
        for id in &pruned {
            if !self.remove(id) {
                dir.remove(id);
            }
        }
        pruned
    }

    pub fn with_waker(mut self, wake: Option<Waker>) -> Self {
        self.wake = wake;
        self
    }

    /// The declared rules every session judges its calls by; the MCP gateway
    /// judges its calls by the same set.
    pub fn rules(&self) -> Arc<Ruleset> {
        self.rules.clone()
    }

    pub fn with_rules(mut self, rules: Ruleset) -> Self {
        self.rules = Arc::new(rules);
        self
    }

    pub fn with_audit(mut self, audit: crate::decision_audit::DecisionAudit) -> Self {
        self.audit = audit;
        self
    }

    pub fn hooks(&self) -> HookSet {
        self.hooks.clone()
    }

    pub fn with_hooks(mut self, hooks: HookSet) -> Self {
        self.hooks = hooks;
        self
    }

    pub fn counts(&self) -> (usize, usize) {
        let sessions = self.sessions.lock_recover();
        let looping = sessions.values().filter(|s| s.loop_driving()).count();
        (sessions.len(), looping)
    }

    pub fn digests(&self) -> Vec<crate::digest::SessionDigest> {
        self.session_handles()
            .iter()
            .map(|session| session.digest())
            .collect()
    }

    pub fn session_handles(&self) -> Vec<Arc<Session>> {
        self.sessions.lock_recover().values().cloned().collect()
    }

    pub fn create(
        &self,
        workspace: String,
        model_endpoint: String,
        model_token: Option<String>,
        model: String,
        system_prompt: Option<String>,
    ) -> (Arc<Session>, mpsc::Receiver<InboxMsg>) {
        self.create_owned(
            None,
            workspace,
            model_endpoint,
            model_token,
            model,
            system_prompt,
        )
    }

    pub fn create_owned(
        &self,
        created_by: Option<String>,
        workspace: String,
        model_endpoint: String,
        model_token: Option<String>,
        model: String,
        system_prompt: Option<String>,
    ) -> (Arc<Session>, mpsc::Receiver<InboxMsg>) {
        self.create_with(
            created_by,
            None,
            workspace,
            model_endpoint,
            model_token,
            model,
            system_prompt,
        )
    }

    pub fn create_child(&self, parent: &Session) -> (Arc<Session>, mpsc::Receiver<InboxMsg>) {
        let (child, rx) = self.create_with(
            parent.created_by.clone(),
            Some(parent.id.clone()),
            parent.workspace.clone(),
            parent.model_endpoint.clone(),
            parent.model_token.clone(),
            parent.model(),
            parent.system_prompt.clone(),
        );
        if let Some(agent) = parent.agent_id() {
            child.set_agent(&agent);
        }
        (child, rx)
    }

    #[allow(clippy::too_many_arguments)]
    fn create_with(
        &self,
        created_by: Option<String>,
        parent_id: Option<String>,
        workspace: String,
        model_endpoint: String,
        model_token: Option<String>,
        model: String,
        system_prompt: Option<String>,
    ) -> (Arc<Session>, mpsc::Receiver<InboxMsg>) {
        let n = self.id_counter.fetch_add(1, Ordering::SeqCst);
        let id = format!("ses_{}_{n}", self.boot);
        let (tx, rx) = mpsc::channel(INBOX_CAP);
        let mut session = Session::new(
            id.clone(),
            created_by,
            workspace,
            model_endpoint,
            model_token,
            model,
            system_prompt,
            tx,
        );
        session.wake = self.wake.clone();
        session.parent_id = parent_id;
        session.log_dir = self.log_dir.clone();
        {
            let mut inner = session.inner.lock_recover();
            inner.rules = RuleEngine::new(Arc::clone(&self.rules));
            inner.audit = self.audit.clone();
            inner.hooks = self.hooks.clone();
        }
        self.attach(&mut session, &[]);
        let session = Arc::new(session);
        session.touch();

        let mut evicted = Vec::new();
        {
            let mut sessions = self.sessions.lock_recover();
            while sessions.len() >= MAX_SESSIONS {
                let victim = sessions
                    .values()
                    .filter(|s| !s.has_pending_permission() && !s.is_looping() && !s.has_schedule())
                    .min_by_key(|s| s.last_active())
                    .or_else(|| sessions.values().min_by_key(|s| s.last_active()))
                    .map(|s| s.id.clone());
                let Some(victim) = victim else { break };
                if let Some(session) = sessions.remove(&victim) {
                    evicted.push(session);
                }
            }
            sessions.insert(id, session.clone());
        }
        for session in evicted {
            let restorable = session.is_hosted();
            self.retire(&session, !restorable);
            if session.is_personal() {
                self.forget_on_disk(&session);
            }
        }
        (session, rx)
    }

    pub fn remove(&self, id: &str) -> bool {
        let children: Vec<String> = self
            .sessions
            .lock_recover()
            .values()
            .filter(|s| s.parent_id.as_deref() == Some(id))
            .map(|s| s.id.clone())
            .collect();
        for child in children {
            self.remove(&child);
        }
        let removed = self.sessions.lock_recover().remove(id);
        match removed {
            Some(session) => {
                self.retire(&session, true);
                self.forget_on_disk(&session);
                true
            }
            None => false,
        }
    }

    fn forget_on_disk(&self, session: &Session) {
        if !session.on_disk.swap(false, Ordering::SeqCst) {
            return;
        }
        if let Some(dir) = &self.log_dir {
            dir.remove(&session.id);
        }
    }

    fn retire(&self, session: &Session, permanent: bool) {
        session.shutdown();
        let workspace = session.workspace_root();
        let heir = self
            .sessions
            .lock_recover()
            .values()
            .find(|other| other.workspace_root() == workspace)
            .cloned();
        match heir {
            Some(heir) => {
                if let Some(owned) = session.owned_workspace() {
                    crate::git_workspace::mark(&owned, &heir.id);
                    heir.set_owned_workspace(owned);
                }
            }
            None => {
                whelk_tools::jobs::stop_all(&workspace);
                whelk_tools::revoke_work_user(&workspace);
                if let (true, Some(owned)) = (permanent, session.owned_workspace()) {
                    let _ = std::fs::remove_dir_all(owned);
                }
                if let (true, Some(worktree)) = (permanent, session.active_worktree()) {
                    crate::changes::remove_worktree_if_unused(
                        &expand_workspace(&session.workspace),
                        &expand_workspace(&worktree),
                    );
                }
            }
        }
    }

    pub fn by_share(&self, share: &str) -> Option<Arc<Session>> {
        let handles: Vec<Arc<Session>> = self.sessions.lock_recover().values().cloned().collect();
        handles
            .into_iter()
            .find(|session| shares_match(session.share_token().as_deref(), share))
    }

    pub fn get(&self, id: &str) -> Option<Arc<Session>> {
        let session = self.sessions.lock_recover().get(id).cloned();
        if let Some(session) = &session {
            session.touch();
        }
        session
    }

    pub fn find_by_owner(&self, created_by: &str) -> Option<Arc<Session>> {
        let session = self
            .sessions
            .lock_recover()
            .values()
            .find(|s| s.created_by.as_deref() == Some(created_by))
            .cloned();
        if let Some(session) = &session {
            session.touch();
        }
        session
    }

    pub fn children_of(&self, parent_id: &str) -> Vec<Arc<Session>> {
        self.sessions
            .lock_recover()
            .values()
            .filter(|s| s.parent_id.as_deref() == Some(parent_id))
            .cloned()
            .collect()
    }

    pub fn active_loop_count(&self) -> usize {
        self.sessions
            .lock_recover()
            .values()
            .filter(|s| s.is_looping() || s.has_schedule())
            .count()
    }

    pub fn len(&self) -> usize {
        self.sessions.lock_recover().len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl Default for SessionStore {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn a_new_session_id_does_not_repeat_across_a_restart() {
        let before = SessionStore::new();
        let (a, _ia) =
            before.create_owned(None, "/w".into(), "http://x".into(), None, "m".into(), None);
        std::thread::sleep(std::time::Duration::from_millis(2));
        let after = SessionStore::new();
        let (b, _ib) =
            after.create_owned(None, "/w".into(), "http://x".into(), None, "m".into(), None);
        assert_ne!(
            a.id, b.id,
            "a fresh store must not reissue a live id: {} vs {}",
            a.id, b.id
        );
        assert!(a.id.starts_with("ses_") && b.id.starts_with("ses_"));
    }
    use super::*;

    #[test]
    fn a_workspace_at_or_above_home_or_inside_whelks_state_is_refused() {
        // No tempfile crate here: a unique directory under the system temp
        // dir, removed at the end.
        let root = std::env::temp_dir().join(format!(
            "whelk-workspace-refusal-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or_default()
        ));
        struct Cleanup(PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let _cleanup = Cleanup(root.clone());
        let home = root.join("home").join("dg");
        let project = home.join("src").join("thing");
        let state = home.join(".config").join("whelk");
        for dir in [&home, &project, &state, &home.join(".whelk")] {
            std::fs::create_dir_all(dir).expect("mkdir");
        }
        let refuse = |p: &Path| workspace_refusal_with_home(p, Some(&home));
        assert!(
            refuse(&project).is_none(),
            "a project under home is the normal case"
        );
        assert!(refuse(&home).is_some(), "home holds the server's own keys");
        assert!(
            refuse(&root).is_some(),
            "an ancestor of home is home and more"
        );
        assert!(
            refuse(&state).is_some(),
            "Whelk's own config is not a workspace"
        );
        assert!(refuse(&home.join(".whelk")).is_some());
        assert!(refuse(Path::new("/"))
            .expect("root is refused")
            .contains("filesystem root"));
        assert!(
            refuse(&home)
                .expect("home is refused")
                .contains("home directory"),
            "the refusal names the reason"
        );
    }

    #[test]
    fn expand_workspace_never_yields_a_usable_relative_path() {
        assert_eq!(expand_workspace("/tmp/ws"), PathBuf::from("/tmp/ws"));
        assert_eq!(expand_workspace("  /tmp/ws  "), PathBuf::from("/tmp/ws"));
        assert!(
            !expand_workspace("relative/dir").is_absolute(),
            "a relative path stays relative, so create_session's is_absolute check rejects it"
        );
        let tilde = expand_workspace("~");
        assert!(
            tilde.is_absolute() || tilde == std::path::Path::new("~"),
            "a bare ~ is expanded to an absolute HOME or left a non-absolute literal, never a relative dir: {tilde:?}"
        );
    }

    fn make_store_session(store: &SessionStore) -> String {
        let (session, _rx) = store.create(
            "~/w".to_string(),
            "http://x".to_string(),
            None,
            "m".to_string(),
            None,
        );
        session.id.clone()
    }

    #[test]
    fn a_loop_sends_the_goal_first_then_a_decide_next_step_directive() {
        let store = SessionStore::new();
        let (session, _rx) = store.create(
            "~/w".to_string(),
            "http://x".to_string(),
            None,
            "m".to_string(),
            None,
        );
        assert!(session.start_loop(
            "Ship the release notes.".to_string(),
            3,
            Some("DONE".to_string()),
            None,
            None,
            0,
        ));

        let first = session.take_loop_iteration().expect("a first iteration");
        assert_eq!(
            first, "Ship the release notes.",
            "the first cycle sends the goal itself"
        );

        let second = session.take_loop_iteration().expect("a second iteration");
        assert_ne!(
            second, first,
            "a later cycle is not the fixed prompt resent"
        );
        assert!(second.contains("Ship the release notes."), "{second}");
        assert!(second.contains("decide the single next step"), "{second}");
        assert!(second.contains("DONE"), "{second}");

        assert!(
            session.take_loop_iteration().is_some(),
            "the third cycle runs"
        );
        assert!(
            session.take_loop_iteration().is_none(),
            "the loop stops at its bound rather than running without end"
        );
    }

    #[test]
    fn a_clone_is_removed_with_the_last_session_that_owns_it() {
        let dir = std::env::temp_dir().join(format!("whelk-owned-{}", std::process::id()));
        std::fs::create_dir_all(dir.join(".git")).unwrap();
        let store = SessionStore::new();
        let workspace = dir.display().to_string();
        let (owner, _rx) =
            store.create(workspace.clone(), "http://x".into(), None, "m".into(), None);
        owner.set_owned_workspace(dir.clone());
        let (sharer, _rx2) = store.create(workspace, "http://x".into(), None, "m".into(), None);

        assert!(store.remove(&owner.id));
        assert!(
            dir.exists(),
            "the clone went while another session still used it"
        );
        assert_eq!(sharer.owned_workspace(), Some(dir.clone()));
        assert_eq!(
            crate::git_workspace::owner_of(&dir).as_deref(),
            Some(sharer.id.as_str())
        );

        assert!(store.remove(&sharer.id));
        assert!(!dir.exists(), "the clone outlived its last session");
    }

    #[test]
    fn every_request_opens_with_the_hub_preamble() {
        let store = SessionStore::new();
        let (session, _rx) = store.create(
            "~/w".to_string(),
            "http://x".to_string(),
            None,
            "m".to_string(),
            None,
        );
        session.push_user("hello".to_string());

        let tools: HashSet<String> = [whelk_tools::Bash::NAME.to_string()].into_iter().collect();
        let messages = session.request_messages(&tools, true);
        assert_eq!(messages[0]["role"], "system");
        let system = messages[0]["content"].as_str().unwrap();
        assert!(
            system.contains(crate::prompt::COMMIT_TRAILER),
            "the commit trailer rule must reach the model: {system}"
        );
        assert_eq!(messages[1]["role"], "user");
    }

    #[test]
    fn a_compaction_leaves_the_system_message_as_it_was() {
        let store = SessionStore::new();
        let (session, _rx) = store.create(
            "~/w".to_string(),
            "http://x".to_string(),
            None,
            "m".to_string(),
            None,
        );
        session.push_user("set up the repo".to_string());
        session.push_assistant("Set up.".to_string());
        session.push_user("fix the build".to_string());
        session.push_assistant("Fixed.".to_string());
        let system = "preamble and tools".to_string();
        let before = session.messages_with(system.clone());

        let transcript = session.transcript_snapshot();
        let plan = crate::context::Compaction {
            head: 0,
            anchor: Some(2),
            keep_from: 3,
        };
        let compacted = crate::context::apply_compaction(&transcript, &plan, "Set up the repo.");
        assert!(session.replace_transcript(transcript.len(), compacted));
        let after = session.messages_with(system);

        assert_eq!(before[0].to_string(), after[0].to_string());
        assert_eq!(after[1]["role"], "user");
        let asked = after[1]["content"].as_str().unwrap();
        assert!(asked.contains("Set up the repo."));
        assert!(asked.ends_with("fix the build"));
        assert_eq!(after[2]["content"], "Fixed.");
        assert_eq!(after.len(), 3);
    }

    fn read_round(session: &Session, round: usize) {
        let id = format!("call_{round}");
        session.push_assistant_tool_calls(
            String::new(),
            vec![ToolCall {
                id: id.clone(),
                name: "read_file".to_string(),
                arguments: format!("{{\"path\":\"src/file{round}.rs\"}}"),
            }],
        );
        session.push_tool_result(id, format!("line {round}\n{}", "x".repeat(9_000)));
    }

    fn fit_mechanically(session: &Session, budget: &crate::context::Budget) -> bool {
        let mut transcript = session.transcript_snapshot();
        let read = transcript.len();
        if budget.fits(&transcript) {
            return false;
        }
        let head = crate::context::kept_head(&transcript, budget);
        let plan = crate::context::prepare(&mut transcript, &budget.target(), head);
        if let Some(plan) = &plan {
            let summary = crate::context::mechanical_summary(&plan.summarized(&transcript));
            transcript = crate::context::apply_compaction(&transcript, plan, &summary);
        }
        crate::context::finish(&mut transcript, budget, head);
        session.replace_transcript(read, transcript);
        plan.is_some()
    }

    #[test]
    fn a_compaction_sends_the_messages_before_its_cut_byte_for_byte_as_before() {
        let store = SessionStore::new();
        let (session, _rx) = store.create(
            "~/w".to_string(),
            "http://x".to_string(),
            None,
            "m".to_string(),
            None,
        );
        let system = "preamble and tools".to_string();
        let budget = crate::context::Budget::new(32_768, &system, &serde_json::json!([]));
        session.push_user("find why the stream stalls".to_string());
        let mut previous = session.messages_with(system.clone());
        let mut kept: Option<Vec<String>> = None;
        let mut compactions = 0;
        for round in 0..30 {
            read_round(&session, round);
            if !fit_mechanically(&session, &budget) {
                previous = session.messages_with(system.clone());
                continue;
            }
            compactions += 1;
            let sent = session.messages_with(system.clone());
            let cut = sent
                .iter()
                .position(|message| {
                    message["content"]
                        .as_str()
                        .is_some_and(|text| text.starts_with("Summary of earlier work"))
                })
                .expect("the summary follows the kept messages");
            assert!(cut >= 4, "the task and a full round stay ahead of the cut");
            let before: Vec<String> = previous[..cut].iter().map(|m| m.to_string()).collect();
            let after: Vec<String> = sent[..cut].iter().map(|m| m.to_string()).collect();
            assert_eq!(
                before, after,
                "compaction {compactions} rewrote a message before its cut"
            );
            if let Some(kept) = &kept {
                assert_eq!(&after, kept, "each compaction keeps the same messages");
            }
            kept = Some(after);
            assert!(budget.fits(&session.transcript_snapshot()));
            previous = sent;
        }
        assert!(
            compactions >= 2,
            "the session compacted {compactions} times"
        );
    }

    #[test]
    fn a_pending_tool_use_serializes_with_a_result_before_the_next_user_turn() {
        let store = SessionStore::new();
        let (session, _rx) = store.create(
            "~/w".to_string(),
            "http://x".to_string(),
            None,
            "m".to_string(),
            None,
        );
        session.push_user("build it".to_string());
        session.push_assistant_tool_calls(
            String::new(),
            vec![ToolCall {
                id: "job1".to_string(),
                name: whelk_tools::JobWait::NAME.to_string(),
                arguments: "{}".to_string(),
            }],
        );
        session.push_user("are you there?".to_string());

        let waiting = session.messages_with("system".to_string());
        assert_eq!(waiting[2]["role"], "assistant");
        assert_eq!(waiting[2]["tool_calls"][0]["id"], "job1");
        assert_eq!(waiting[3]["role"], "tool");
        assert_eq!(waiting[3]["tool_call_id"], "job1");
        assert!(waiting[3]["content"]
            .as_str()
            .unwrap()
            .contains("has not finished"));
        assert_eq!(waiting[4]["role"], "user");
        assert_eq!(waiting[4]["content"], "are you there?");
        assert_eq!(waiting.len(), 5);

        session.push_tool_result(
            "job1".to_string(),
            "Exited 0. The build passed.".to_string(),
        );
        let settled = session.messages_with("system".to_string());
        assert_eq!(settled[2]["tool_calls"][0]["id"], "job1");
        assert_eq!(settled[3]["role"], "tool");
        assert_eq!(settled[3]["tool_call_id"], "job1");
        assert_eq!(settled[3]["content"], "Exited 0. The build passed.");
        assert_eq!(settled[4]["role"], "user");
        assert_eq!(settled[4]["content"], "are you there?");
        assert_eq!(settled.len(), 5);
    }

    struct WorkspaceGuard(PathBuf);
    impl Drop for WorkspaceGuard {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn workspace_with(label: &str, files: &[(&str, &str)]) -> WorkspaceGuard {
        let root = scratch_dir(label);
        std::fs::create_dir_all(&root).expect("mkdir workspace");
        for (name, content) in files {
            std::fs::write(root.join(name), content).expect("write conventions file");
        }
        WorkspaceGuard(root)
    }

    fn system_of(workspace: &Path) -> String {
        let store = SessionStore::new();
        let (session, _rx) = store.create(
            workspace.to_string_lossy().into_owned(),
            "http://x".to_string(),
            None,
            "m".to_string(),
            None,
        );
        session.push_user("hello".to_string());
        let tools: HashSet<String> = [whelk_tools::Bash::NAME.to_string()].into_iter().collect();
        let messages = session.request_messages(&tools, true);
        messages[0]["content"].as_str().unwrap().to_string()
    }

    #[test]
    fn a_request_carries_the_workspace_claude_md() {
        let guard = workspace_with(
            "conventions-claude",
            &[("CLAUDE.md", "Build with cargo test. Never write comments.")],
        );
        let system = system_of(&guard.0);
        assert!(
            system.contains("<file name=\"CLAUDE.md\">"),
            "the conventions file is wrapped and named: {system}"
        );
        assert!(
            system.contains("Build with cargo test."),
            "the conventions content reaches the model: {system}"
        );
    }

    #[test]
    fn a_session_checkpoints_a_git_workspace_once_per_turn_and_rewinds() {
        let guard = workspace_with("checkpoint", &[("a.txt", "original\n")]);
        let ws = &guard.0;
        let git = |args: &[&str]| {
            assert!(std::process::Command::new("git")
                .current_dir(ws)
                .args(args)
                .status()
                .unwrap()
                .success());
        };
        git(&["init", "-q"]);
        git(&["config", "user.email", "t@t"]);
        git(&["config", "user.name", "t"]);
        git(&["add", "-A"]);
        git(&["commit", "-qm", "init"]);

        let store = SessionStore::new();
        let (session, _rx) = store.create(
            ws.to_string_lossy().into_owned(),
            "http://x".to_string(),
            None,
            "m".to_string(),
            None,
        );

        session.checkpoint_before_write();
        session.checkpoint_before_write();
        assert_eq!(session.checkpoints().len(), 1, "one checkpoint per turn");

        std::fs::write(ws.join("a.txt"), "CLOBBERED\n").unwrap();
        session.rewind_to_checkpoint(0).unwrap();
        assert_eq!(
            std::fs::read_to_string(ws.join("a.txt")).unwrap(),
            "original\n",
            "a rewind restores the workspace"
        );

        session.reset_checkpoint_flag();
        session.checkpoint_before_write();
        assert_eq!(
            session.checkpoints().len(),
            2,
            "a new turn checkpoints again"
        );
    }

    #[test]
    fn a_first_edit_never_lands_on_main() {
        let guard = workspace_with("worktree-branch", &[("README.md", "hi\n")]);
        let ws = &guard.0;
        let git = |dir: &std::path::Path, args: &[&str]| -> String {
            let out = std::process::Command::new("git")
                .current_dir(dir)
                .args(args)
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "git {args:?} failed: {}",
                String::from_utf8_lossy(&out.stderr)
            );
            String::from_utf8(out.stdout).unwrap().trim().to_string()
        };
        git(ws, &["init", "-q", "-b", "main"]);
        git(ws, &["config", "user.email", "t@t"]);
        git(ws, &["config", "user.name", "t"]);
        git(ws, &["add", "-A"]);
        git(ws, &["commit", "-qm", "init"]);

        let store = SessionStore::new();
        let (session, _rx) = store.create(
            ws.to_string_lossy().into_owned(),
            "http://x".to_string(),
            None,
            "m".to_string(),
            None,
        );

        assert!(session.active_worktree().is_none());

        session.ensure_working_branch();

        let worktree = session
            .active_worktree()
            .expect("a session on a protected branch gets its own worktree");
        let worktree_path = std::path::PathBuf::from(&worktree);
        assert_eq!(
            session.workspace_root().canonicalize().unwrap(),
            worktree_path.canonicalize().unwrap(),
            "edits go to the worktree, not the person's checkout"
        );

        let on_worktree = git(&worktree_path, &["rev-parse", "--abbrev-ref", "HEAD"]);
        assert!(
            on_worktree.starts_with("work/") && on_worktree != "main",
            "the worktree is on a feature branch, not main: {on_worktree}"
        );
        assert_eq!(
            git(ws, &["rev-parse", "--abbrev-ref", "HEAD"]),
            "main",
            "the person's checkout stays on main, untouched"
        );

        session.ensure_working_branch();
        assert_eq!(
            session.active_worktree().as_deref(),
            Some(worktree.as_str()),
            "the worktree is made once"
        );
    }

    #[test]
    fn a_non_git_workspace_records_no_checkpoint() {
        let guard = workspace_with("checkpoint-nogit", &[("a.txt", "x")]);
        let store = SessionStore::new();
        let (session, _rx) = store.create(
            guard.0.to_string_lossy().into_owned(),
            "http://x".to_string(),
            None,
            "m".to_string(),
            None,
        );
        session.checkpoint_before_write();
        assert!(
            session.checkpoints().is_empty(),
            "no checkpoint without a git repo, and no error"
        );
    }

    #[test]
    fn a_rewind_is_refused_while_a_turn_is_active() {
        let guard = workspace_with("checkpoint-active", &[("a.txt", "x")]);
        let store = SessionStore::new();
        let (session, _rx) = store.create(
            guard.0.to_string_lossy().into_owned(),
            "http://x".to_string(),
            None,
            "m".to_string(),
            None,
        );
        session.set_turn_active(true);
        let err = session.rewind_to_checkpoint(0).unwrap_err();
        assert!(err.contains("a turn is running"), "{err}");
    }

    #[test]
    fn a_request_falls_back_to_agents_md() {
        let guard = workspace_with(
            "conventions-agents",
            &[("AGENTS.md", "Run the linter before you push.")],
        );
        let system = system_of(&guard.0);
        assert!(
            system.contains("<file name=\"AGENTS.md\">"),
            "AGENTS.md is read when CLAUDE.md is absent: {system}"
        );
        assert!(
            system.contains("Run the linter before you push."),
            "{system}"
        );
    }

    #[test]
    fn claude_md_wins_over_agents_md() {
        let guard = workspace_with(
            "conventions-both",
            &[
                ("CLAUDE.md", "Claude rules here."),
                ("AGENTS.md", "Agents rules here."),
            ],
        );
        let system = system_of(&guard.0);
        assert!(system.contains("Claude rules here."), "{system}");
        assert!(
            !system.contains("Agents rules here."),
            "only the first match is loaded: {system}"
        );
    }

    #[test]
    fn a_claude_md_of_imports_loads_the_file_it_imports() {
        let guard = workspace_with(
            "conventions-import",
            &[
                ("CLAUDE.md", "@AGENTS.md\n"),
                ("AGENTS.md", "Use the shared core."),
            ],
        );
        let system = system_of(&guard.0);
        assert!(system.contains("<file name=\"AGENTS.md\">"), "{system}");
        assert!(system.contains("Use the shared core."), "{system}");
        assert!(!system.contains("@AGENTS.md"), "{system}");
    }

    #[test]
    fn an_import_outside_the_workspace_is_not_read() {
        let guard = workspace_with(
            "conventions-import-escape",
            &[("CLAUDE.md", "@../outside.md\n")],
        );
        std::fs::write(guard.0.join("../outside.md"), "Secret rules.").expect("write");
        let system = system_of(&guard.0);
        assert!(!system.contains("Secret rules."), "{system}");
        let _ = std::fs::remove_file(guard.0.join("../outside.md"));
    }

    #[test]
    fn a_workspace_with_no_conventions_carries_none() {
        let guard = workspace_with("conventions-none", &[]);
        let system = system_of(&guard.0);
        assert!(
            !system.contains("<file name="),
            "no conventions block is added when the workspace has none: {system}"
        );
    }

    #[test]
    fn a_blank_claude_md_falls_through_to_agents_md() {
        let guard = workspace_with(
            "conventions-blank-claude",
            &[
                ("CLAUDE.md", "   \n"),
                ("AGENTS.md", "Use the shared core."),
            ],
        );
        let system = system_of(&guard.0);
        assert!(system.contains("<file name=\"AGENTS.md\">"), "{system}");
        assert!(system.contains("Use the shared core."), "{system}");
        assert!(!system.contains("<file name=\"CLAUDE.md\">"), "{system}");
    }

    #[test]
    fn a_conventions_file_written_mid_session_reaches_the_next_turn() {
        let guard = workspace_with("conventions-live", &[]);
        let store = SessionStore::new();
        let (session, _rx) = store.create(
            guard.0.to_string_lossy().into_owned(),
            "http://x".to_string(),
            None,
            "m".to_string(),
            None,
        );
        session.push_user("hello".to_string());
        let tools: HashSet<String> = [whelk_tools::Bash::NAME.to_string()].into_iter().collect();
        let before = session.request_messages(&tools, true);
        assert!(
            !before[0]["content"]
                .as_str()
                .unwrap()
                .contains("<file name="),
            "no conventions block before the file exists"
        );
        std::fs::write(guard.0.join("CLAUDE.md"), "Rebase, never merge.").expect("write");
        let after = session.request_messages(&tools, true);
        assert!(
            after[0]["content"]
                .as_str()
                .unwrap()
                .contains("Rebase, never merge."),
            "a conventions file written mid-session reaches the next turn"
        );
    }

    fn labeled_store(root: Option<&PathBuf>) -> SessionStore {
        let (policy, warnings) = whelk_core::access::AccessPolicy::parse(
            Some("open,team,finance"),
            Some("github:team,workspace:open"),
            None,
        );
        assert!(warnings.is_empty());
        let store = SessionStore::new().with_access(policy);
        match root {
            Some(root) => store.with_log_dir(crate::session_log::SessionLogDir::at(root)),
            None => store,
        }
    }

    fn assistant(id: &str) -> SessionEvent {
        SessionEvent::MessageStart(whelk_core::event::MessageStart {
            message_id: id.into(),
            role: whelk_core::event::Role::Assistant,
            model: None,
            server: None,
            supersedes: None,
            access: None,
        })
    }

    fn sourced_tool(id: &str, connector: Option<&str>) -> SessionEvent {
        SessionEvent::ToolCallStart(whelk_core::event::ToolCallStart {
            tool_call_id: id.into(),
            message_id: "a1".into(),
            name: "read".into(),
            source: connector.map(|connector_id| whelk_core::event::ToolSource {
                connector_id: connector_id.into(),
                badged: true,
                tier: None,
            }),
            access: None,
        })
    }

    fn logged_labels(session: &Session) -> Vec<Option<String>> {
        session
            .log_since(0)
            .iter()
            .map(|logged| whelk_core::access::access_of(&logged.event).map(|a| a.label.clone()))
            .collect()
    }

    #[test]
    fn emit_stamps_each_derived_event_with_the_session_mark() {
        let store = labeled_store(None);
        let (session, _rx) = store.create(
            "~/w".to_string(),
            "http://x".to_string(),
            None,
            "m".to_string(),
            None,
        );
        session.emit(assistant("a1"));
        session.emit(sourced_tool("t1", None));
        session.emit(sourced_tool("t2", Some("github")));
        session.emit(assistant("a2"));
        session.emit(sourced_tool("t3", Some("notion")));
        session.emit(assistant("a3"));
        session.emit(SessionEvent::Done);
        let label = |s: &str| Some(s.to_string());
        assert_eq!(
            logged_labels(&session),
            vec![
                label("open"),
                label("open"),
                label("team"),
                label("team"),
                label("finance"),
                label("finance"),
                None
            ]
        );
    }

    #[test]
    fn a_snapshot_from_mentions_carries_the_workspace_label_and_taints_the_session() {
        let (policy, _) = whelk_core::access::AccessPolicy::parse(
            Some("open,team"),
            Some("workspace:team"),
            None,
        );
        let (session, _rx) = SessionStore::new().with_access(policy).create(
            "~/w".to_string(),
            "http://x".to_string(),
            None,
            "m".to_string(),
            None,
        );
        let snapshot = session.stamp_snapshot(whelk_core::event::ContextSnapshot {
            message_id: "u1".into(),
            mention: "docs/".into(),
            root: None,
            text: "notes".into(),
            files: vec![],
            limit: whelk_core::event::SnapshotLimit::None,
            access: None,
        });
        assert_eq!(snapshot.access.map(|a| a.label), Some("team".to_string()));
        session.emit(assistant("a1"));
        assert_eq!(logged_labels(&session), vec![Some("team".to_string())]);
    }

    #[test]
    fn a_restored_session_keeps_its_mark() {
        let root = scratch_dir("access-mark-reopen");
        let first = labeled_store(Some(&root));
        let (session, _rx) = first.create(
            "~/w".to_string(),
            "http://x".to_string(),
            None,
            "m".to_string(),
            None,
        );
        session.mark_hosted();
        session.emit(sourced_tool("t1", Some("notion")));
        let id = session.id.clone();
        drop(session);
        drop(first);

        let second = labeled_store(Some(&root));
        let restored = second.restore_hosted(None);
        let (back, _rx, _) = restored
            .iter()
            .find(|(s, _, _)| s.id == id)
            .expect("the session comes back after a reopen");
        back.emit(assistant("a2"));
        assert_eq!(
            logged_labels(back).last().cloned().flatten(),
            Some("finance".to_string()),
            "an unlabeled source observed before the restart still holds the mark at the top"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    fn scratch_dir(label: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "whelk-hosted-{label}-{}-{}",
            std::process::id(),
            now_ms()
        ))
    }

    #[test]
    fn a_playbook_schedule_survives_a_reopen() {
        let root = scratch_dir("playbook-schedule-reopen");
        let first = SessionStore::new().with_log_dir(crate::session_log::SessionLogDir::at(&root));
        let (session, _rx) = first.create(
            "~/w".to_string(),
            "http://x".to_string(),
            Some("tok".to_string()),
            "m".to_string(),
            None,
        );
        let spec = ScheduleSpec {
            interval: std::time::Duration::from_secs(30),
            prompt: String::new(),
            max_iterations: 3,
            done_marker: None,
            allowed_tools: None,
            allowed_connectors: None,
            spend_cap_micros: 0,
            playbook: Some(PlaybookSchedule {
                id: "acme.nightly".to_string(),
                workspace: "~/w".to_string(),
                model: "m".to_string(),
                inputs: HashMap::new(),
            }),
        };
        assert!(session.set_schedule(spec).is_some());
        session.mark_hosted();
        session.emit(SessionEvent::Done);
        session.ack(0);
        let id = session.id.clone();
        drop(session);
        drop(first);

        let second = SessionStore::new().with_log_dir(crate::session_log::SessionLogDir::at(&root));
        let restored = second.restore_hosted(Some("tok".to_string()));
        let (_back, _rx, schedule) = restored
            .iter()
            .find(|(s, _, _)| s.id == id)
            .expect("the holder comes back after a reopen");
        let schedule = schedule
            .as_ref()
            .expect("mark_hosted ran after set_schedule, so the schedule reached the record");
        let playbook = schedule
            .playbook
            .as_ref()
            .expect("the playbook schedule persisted, so it re-arms on restore");
        assert_eq!(playbook.id, "acme.nightly");
    }

    #[test]
    fn a_hosted_child_keeps_its_parent_and_its_allowlist_across_a_reopen() {
        let root = scratch_dir("child-reopen");
        let first = SessionStore::new().with_log_dir(crate::session_log::SessionLogDir::at(&root));
        let (parent, _rx) = first.create(
            "~/w".to_string(),
            "http://x".to_string(),
            None,
            "m".to_string(),
            None,
        );
        let (child, _inbox) = first.create_child(&parent);
        child.limit_as_child(
            &parent,
            HashSet::from(["read_file".to_string()]),
            None,
            4,
            Some(1000),
        );
        child.mark_hosted();
        let (parent_id, child_id) = (parent.id.clone(), child.id.clone());
        drop((parent, child, first));

        let second = SessionStore::new().with_log_dir(crate::session_log::SessionLogDir::at(&root));
        let restored = second.restore_hosted(None);
        let (back, _rx, _) = restored
            .iter()
            .find(|(s, _, _)| s.id == child_id)
            .expect("the child comes back after a reopen");
        assert_eq!(back.parent_id.as_deref(), Some(parent_id.as_str()));
        assert_eq!(
            back.active_tool_scope(),
            Some(HashSet::from(["read_file".to_string()]))
        );
        assert!(!back.can_start_children());
    }

    #[test]
    fn a_child_scope_narrows_a_loop_scope_and_never_widens_it() {
        assert_eq!(
            narrowed(
                Some(HashSet::from(["grep".to_string(), "bash".to_string()])),
                Some(HashSet::from(["grep".to_string(), "read_file".to_string()]))
            ),
            Some(HashSet::from(["grep".to_string()]))
        );
        assert_eq!(narrowed(None, None), None);
        assert_eq!(narrowed(None, Some(HashSet::new())), Some(HashSet::new()));
    }

    #[test]
    fn a_hosted_sessions_log_survives_the_store_being_reopened() {
        let root = scratch_dir("reopen");
        let first = SessionStore::new().with_log_dir(crate::session_log::SessionLogDir::at(&root));
        let (session, _rx) = first.create(
            "~/w".to_string(),
            "http://x".to_string(),
            Some("tok".to_string()),
            "m".to_string(),
            Some("be terse".to_string()),
        );
        session.emit(SessionEvent::Done);
        assert!(
            !root.join(format!("{}.jsonl", session.id)).exists(),
            "a session that nobody keeps never touches the disk"
        );
        assert!(session.start_loop("go".into(), 2, None, None, None, 0));
        session.mark_hosted();
        session.emit(SessionEvent::Done);
        session.ack(0);
        let id = session.id.clone();
        drop(session);
        drop(first);

        let second = SessionStore::new().with_log_dir(crate::session_log::SessionLogDir::at(&root));
        let restored = second.restore_hosted(Some("tok".to_string()));
        assert_eq!(restored.len(), 1, "the hosted session comes back");
        let (back, _rx, schedule) = &restored[0];
        assert_eq!(back.id, id);
        assert!(schedule.is_none());
        assert!(back.is_hosted());
        assert_eq!(back.acked_seq(), 0);
        assert_eq!(
            back.model_token.as_deref(),
            Some("tok"),
            "a proxied session gets the server's own token back"
        );
        assert_eq!(back.system_prompt.as_deref(), Some("be terse"));
        let (replay, _live) = back.subscribe(Some(-1));
        assert_eq!(
            replay.iter().map(|e| e.seq).collect::<Vec<_>>(),
            vec![0, 1],
            "a client that attaches after a restart replays from position 0"
        );
        back.emit(SessionEvent::Done);
        assert_eq!(
            back.subscribe(Some(1)).0.len(),
            1,
            "the positions carry on from where the disk ended"
        );
        let (fresh, _rx) = second.create(
            "~/w".to_string(),
            "http://x".to_string(),
            None,
            "m".to_string(),
            None,
        );
        assert_ne!(fresh.id, id, "a new session never reuses a restored id");
        assert!(second.remove(&id));
        assert!(
            !root.join(format!("{id}.jsonl")).exists(),
            "tearing a hosted session down removes its log"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_hosted_sessions_transcript_survives_the_store_being_reopened() {
        let root = scratch_dir("transcript-reopen");
        let first = SessionStore::new().with_log_dir(crate::session_log::SessionLogDir::at(&root));
        let (session, _rx) = first.create(
            "~/w".to_string(),
            "http://x".to_string(),
            None,
            "m".to_string(),
            None,
        );
        assert!(session.start_loop("go".into(), 2, None, None, None, 0));
        session.mark_hosted();
        session.push_user("remember: the code word is orchid".to_string());
        session.push_assistant("noted".to_string());
        let id = session.id.clone();
        drop(session);
        drop(first);

        let second = SessionStore::new().with_log_dir(crate::session_log::SessionLogDir::at(&root));
        let restored = second.restore_hosted(None);
        assert_eq!(restored.len(), 1, "the hosted session comes back");
        let (back, _rx, _schedule) = &restored[0];
        assert_eq!(back.id, id);
        let transcript = back.transcript_snapshot();
        assert_eq!(transcript.len(), 2, "the transcript survived the restart");
        assert_eq!(transcript[0].role, "user");
        assert!(
            transcript[0].content.contains("orchid"),
            "the user's words come back so the model keeps its context"
        );
        assert_eq!(transcript[1].role, "assistant");
        let _ = std::fs::remove_dir_all(&root);
    }

    fn files_of(root: &std::path::Path, id: &str) -> Vec<String> {
        std::fs::read_dir(root)
            .map(|entries| {
                entries
                    .filter_map(|entry| entry.ok())
                    .map(|entry| entry.file_name().to_string_lossy().to_string())
                    .filter(|name| name.starts_with(id))
                    .collect()
            })
            .unwrap_or_default()
    }

    #[test]
    fn a_kept_personal_session_comes_back_personal_and_a_loop_makes_it_hosted() {
        let root = scratch_dir("personal-reopen");
        let first = SessionStore::new().with_log_dir(crate::session_log::SessionLogDir::at(&root));
        let (session, _rx) = first.create(
            "~/w".to_string(),
            "http://x".to_string(),
            None,
            "m".to_string(),
            None,
        );
        session.keep_personal();
        assert!(session.on_disk());
        assert!(!session.is_hosted(), "the device record stays canonical");
        session.push_user("the code word is orchid".to_string());
        session.push_assistant("noted".to_string());
        session.ack(0);
        let id = session.id.clone();
        drop(session);
        drop(first);

        let second = SessionStore::new().with_log_dir(crate::session_log::SessionLogDir::at(&root));
        let restored = second.restore_hosted(None);
        let (back, _rx, _) = restored
            .iter()
            .find(|(s, _, _)| s.id == id)
            .expect("the personal session comes back after a reopen");
        assert!(
            back.is_personal(),
            "an ack does not turn a personal session into a hosted one"
        );
        assert_eq!(back.transcript_snapshot().len(), 2);
        assert!(back.start_loop("go".into(), 2, None, None, None, 0));
        back.mark_hosted();
        assert!(back.is_hosted());
        assert!(!back.is_personal());
        back.keep_personal();
        assert!(
            back.is_hosted(),
            "a hosted session never steps back to personal"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn an_evicted_personal_session_leaves_nothing_on_the_disk() {
        let root = scratch_dir("personal-evict");
        let store = SessionStore::new().with_log_dir(crate::session_log::SessionLogDir::at(&root));
        let (session, _rx) = store.create(
            "~/w".to_string(),
            "http://x".to_string(),
            None,
            "m".to_string(),
            None,
        );
        session.keep_personal();
        assert!(session.enqueue("the code word is orchid".to_string()));
        session.push_user("the code word is orchid".to_string());
        session.emit(SessionEvent::Done);
        let id = session.id.clone();
        drop(session);
        assert_eq!(
            files_of(&root, &id).len(),
            4,
            "the record, the log, the transcript and the inbox: {:?}",
            files_of(&root, &id)
        );

        for _ in 0..MAX_SESSIONS {
            make_store_session(&store);
        }
        assert!(store.get(&id).is_none(), "the oldest session was evicted");
        assert!(
            files_of(&root, &id).is_empty(),
            "the server copy of a personal session lasts no longer than the session: {:?}",
            files_of(&root, &id)
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn resume_prep_keeps_a_finished_turn_and_records_an_unfinished_one() {
        let complete = vec![
            TranscriptMsg::simple("user", "q".to_string()),
            TranscriptMsg::simple("assistant", "a".to_string()),
        ];
        assert_eq!(resume_prep(&complete).0, 2, "a finished turn is kept whole");
        assert!(resume_prep(&complete).1.is_empty());

        let unfinished = vec![
            TranscriptMsg::simple("user", "q1".to_string()),
            TranscriptMsg::simple("assistant", "a1".to_string()),
            TranscriptMsg::simple("user", "q2".to_string()),
            TranscriptMsg {
                role: "assistant".to_string(),
                content: String::new(),
                tool_calls: vec![ToolCall {
                    id: "t1".to_string(),
                    name: "search".to_string(),
                    arguments: "{}".to_string(),
                }],
                tool_call_id: None,
                images: Vec::new(),
            },
            TranscriptMsg {
                role: "tool".to_string(),
                content: "the result".to_string(),
                tool_calls: Vec::new(),
                tool_call_id: Some("t1".to_string()),
                images: Vec::new(),
            },
        ];
        let (keep, recorded) = resume_prep(&unfinished);
        assert_eq!(
            keep, 2,
            "the unfinished turn is dropped, the finished one kept"
        );
        assert_eq!(
            recorded
                .get("search")
                .and_then(|q| q.front())
                .map(String::as_str),
            Some("the result"),
            "the finished tool's result is recorded for replay"
        );
    }

    #[test]
    fn a_restart_drops_an_unfinished_turn_and_replays_its_finished_tools() {
        let root = scratch_dir("resume");
        let first = SessionStore::new().with_log_dir(crate::session_log::SessionLogDir::at(&root));
        let (session, _rx) = first.create(
            "~/w".to_string(),
            "http://x".to_string(),
            None,
            "m".to_string(),
            None,
        );
        assert!(session.start_loop("go".into(), 2, None, None, None, 0));
        session.mark_hosted();
        session.push_user("first question".to_string());
        session.push_assistant("first answer".to_string());
        session.push_user("second question".to_string());
        session.push_assistant_tool_calls(
            String::new(),
            vec![ToolCall {
                id: "t1".to_string(),
                name: "search".to_string(),
                arguments: "{}".to_string(),
            }],
        );
        session.push_tool_result("t1".to_string(), "the result".to_string());
        let id = session.id.clone();
        drop(session);
        drop(first);

        let second = SessionStore::new().with_log_dir(crate::session_log::SessionLogDir::at(&root));
        let restored = second.restore_hosted(None);
        let (back, _rx, _schedule) = &restored[0];
        assert_eq!(back.id, id);
        let transcript = back.transcript_snapshot();
        assert_eq!(
            transcript.len(),
            2,
            "the unfinished turn is dropped; the finished turn stays as context"
        );
        assert_eq!(transcript[0].content, "first question");
        assert_eq!(transcript[1].content, "first answer");
        assert_eq!(
            back.replay_result("search").as_deref(),
            Some("the result"),
            "the finished tool replays rather than running its side effect again"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn evicts_the_least_recently_used_past_the_cap() {
        let store = SessionStore::new();
        let mut ids = Vec::new();
        for _ in 0..MAX_SESSIONS {
            ids.push(make_store_session(&store));
        }
        assert_eq!(store.len(), MAX_SESSIONS);

        for id in &ids[1..] {
            assert!(store.get(id).is_some());
        }

        let _newest = make_store_session(&store);
        assert_eq!(store.len(), MAX_SESSIONS);
        assert!(
            store.get(&ids[0]).is_none(),
            "the least-recently-used session should have been evicted"
        );
        assert!(
            store.get(&ids[1]).is_some(),
            "a touched session must survive"
        );
    }

    #[test]
    fn a_stored_timezone_adds_the_dated_line_to_the_prompt() {
        let store = SessionStore::new();
        let (session, _rx) = store.create(
            "~/w".to_string(),
            "http://x".to_string(),
            None,
            "m".to_string(),
            None,
        );
        let tools = HashSet::new();
        let without = session.system_prompt_for(&tools, false, 0);
        assert!(
            !without.contains("The current date and time is"),
            "no stored zone means no dated line: {without}"
        );
        session.set_timezone("Asia/Tokyo".to_string(), 9 * 60);
        let with = session.system_prompt_for(&tools, false, 0);
        assert!(
            with.contains("The current date and time is") && with.contains("(Asia/Tokyo)"),
            "a stored zone adds the dated line: {with}"
        );
    }

    #[test]
    fn a_stored_unit_system_adds_the_units_line_to_the_prompt() {
        let store = SessionStore::new();
        let (session, _rx) = store.create(
            "~/w".to_string(),
            "http://x".to_string(),
            None,
            "m".to_string(),
            None,
        );
        let tools = HashSet::new();
        let without = session.system_prompt_for(&tools, false, 0);
        assert!(
            !without.contains("The person uses"),
            "no stored system means no units line: {without}"
        );
        session.set_unit_system(whelk_core::unit_system::UnitSystem::Imperial);
        let with = session.system_prompt_for(&tools, false, 0);
        assert!(
            with.contains("The person uses imperial units"),
            "a stored system adds the units line: {with}"
        );
        assert!(session.imperial(), "the session reports imperial");
    }

    #[test]
    fn active_loop_count_tracks_looping_and_scheduled_sessions() {
        let store = SessionStore::new();
        let mk = || {
            store.create(
                "~/w".to_string(),
                "http://x".to_string(),
                None,
                "m".to_string(),
                None,
            )
        };
        let (a, _ra) = mk();
        let (b, _rb) = mk();
        let (c, _rc) = mk();
        assert_eq!(store.active_loop_count(), 0);

        assert!(a.start_loop("go".into(), 5, None, None, None, 0));
        assert_eq!(store.active_loop_count(), 1);

        let _cancel = b.set_schedule(ScheduleSpec {
            spend_cap_micros: 0,
            interval: Duration::from_secs(60),
            prompt: "go".into(),
            max_iterations: 1,
            done_marker: None,
            allowed_tools: None,
            allowed_connectors: None,
            playbook: None,
        });
        assert_eq!(store.active_loop_count(), 2);

        assert!(!c.loop_status().active);
        assert!(a.stop_loop());
        assert_eq!(store.active_loop_count(), 1);
    }

    #[test]
    fn a_session_parked_on_a_permission_is_not_evicted() {
        let store = SessionStore::new();
        let mut sessions = Vec::new();
        for _ in 0..MAX_SESSIONS {
            let (s, _rx) = store.create(
                "~/w".to_string(),
                "http://x".to_string(),
                None,
                "m".to_string(),
                None,
            );
            sessions.push(s);
        }
        let _rx = sessions[0].register_permission("req-1".to_string());
        let parked = sessions[0].id.clone();
        let next_oldest = sessions[1].id.clone();

        let _newest = make_store_session(&store);

        assert!(
            store.get(&next_oldest).is_none(),
            "the oldest UNPARKED session is evicted instead"
        );
        assert!(
            store.get(&parked).is_some(),
            "a session parked on a permission must not be evicted"
        );
    }

    #[test]
    fn a_session_with_an_armed_loop_or_schedule_is_not_evicted() {
        let store = SessionStore::new();
        let mut sessions = Vec::new();
        for _ in 0..MAX_SESSIONS {
            let (s, _rx) = store.create(
                "~/w".to_string(),
                "http://x".to_string(),
                None,
                "m".to_string(),
                None,
            );
            sessions.push(s);
        }
        assert!(sessions[0].start_loop("go".into(), 5, None, None, None, 0));
        let _cancel = sessions[1].set_schedule(ScheduleSpec {
            spend_cap_micros: 0,
            interval: Duration::from_secs(3600),
            prompt: "go".into(),
            max_iterations: 1,
            done_marker: None,
            allowed_tools: None,
            allowed_connectors: None,
            playbook: None,
        });
        let looping = sessions[0].id.clone();
        let scheduled = sessions[1].id.clone();
        let next_oldest = sessions[2].id.clone();

        let _newest = make_store_session(&store);

        assert!(
            store.get(&next_oldest).is_none(),
            "the oldest session without loop/schedule is evicted instead"
        );
        assert!(
            store.get(&looping).is_some(),
            "a session with an armed continuous loop must not be evicted"
        );
        assert!(
            store.get(&scheduled).is_some(),
            "a session with an armed recurring schedule must not be evicted"
        );
    }

    fn bare_session() -> Session {
        let (tx, _rx) = mpsc::channel(INBOX_CAP);
        Session::new(
            "ses_perm".to_string(),
            None,
            "~/w".to_string(),
            "http://x".to_string(),
            None,
            "m".to_string(),
            None,
            tx,
        )
    }

    fn scope(tool: &str, atoms: &[&str]) -> CallScope {
        CallScope {
            tool: tool.to_string(),
            atoms: atoms.iter().map(|a| a.to_string()).collect(),
        }
    }

    #[test]
    fn an_unapproved_tool_is_never_always_approved() {
        let session = bare_session();
        assert!(!session.is_always_approved(&scope("bash", &["git"])));
        assert!(!session.is_always_approved(&scope("bash", &[])));
    }

    fn set(names: &[&str]) -> HashSet<String> {
        names.iter().map(|n| n.to_string()).collect()
    }

    #[test]
    fn an_unscoped_session_needs_scope_derivation() {
        let session = bare_session();
        assert!(session.needs_scope_derivation());
    }

    #[test]
    fn a_session_with_an_explicit_scope_does_not_derive() {
        let session = bare_session();
        session.set_work_scope(Some(set(&["read_file"])), None);
        assert!(
            !session.needs_scope_derivation(),
            "an explicit allowed_tools from the caller wins over derivation"
        );
    }

    #[test]
    fn the_server_derives_a_scope_one_time() {
        let session = bare_session();
        session.mark_scope_derived();
        assert!(
            !session.needs_scope_derivation(),
            "a derivation that finds no scope still runs only once"
        );
    }

    #[test]
    fn the_work_scope_excludes_a_tool_it_does_not_hold() {
        let session = bare_session();
        session.set_work_scope(Some(set(&["read_file"])), None);
        assert!(session.work_scope_excludes("bash"));
        assert!(!session.work_scope_excludes("read_file"));
    }

    #[test]
    fn a_session_with_no_work_scope_offers_no_widen() {
        let session = bare_session();
        assert!(
            !session.work_scope_excludes("bash"),
            "a session the server never scoped excludes nothing, so no widen card"
        );
    }

    #[test]
    fn a_widen_adds_a_tool_to_the_work_scope() {
        let session = bare_session();
        session.set_work_scope(Some(set(&["read_file"])), None);
        session.widen_work_tool("bash");
        assert!(session
            .active_tool_scope()
            .is_some_and(|s| s.contains("bash")));
    }

    #[test]
    fn an_always_answer_covers_only_the_atoms_it_was_given_for() {
        let session = bare_session();
        session.approve_always(&scope("bash", &["git"]));

        assert!(session.is_always_approved(&scope("bash", &["git"])));
        assert!(!session.is_always_approved(&scope("bash", &["rm"])));
        assert!(
            !session.is_always_approved(&scope("bash", &["git", "rm"])),
            "every atom must be approved, not merely one of them"
        );
    }

    #[test]
    fn an_answer_for_one_tool_does_not_cover_another() {
        let session = bare_session();
        session.approve_always(&scope("bash", &["git"]));
        assert!(!session.is_always_approved(&scope("write_file", &["git"])));
    }

    #[test]
    fn a_call_with_no_atoms_is_covered_by_a_tool_level_answer() {
        let session = bare_session();
        session.approve_always(&scope("some_tool", &[]));
        assert!(session.is_always_approved(&scope("some_tool", &[])));
    }

    #[test]
    fn a_tool_level_answer_does_not_cover_a_call_that_carries_atoms() {
        let session = bare_session();
        session.approve_always(&scope("bash", &[]));
        assert!(
            !session.is_always_approved(&scope("bash", &["rm"])),
            "an answer given for no atoms must not cover a call that carries one"
        );
    }

    #[test]
    fn forgetting_drops_every_always_answer() {
        let session = bare_session();
        session.approve_always(&scope("bash", &["git"]));
        session.approve_always(&scope("write_file", &[]));
        assert!(session.is_always_approved(&scope("bash", &["git"])));

        session.forget_always_approvals();

        assert!(!session.is_always_approved(&scope("bash", &["git"])));
        assert!(
            !session.is_always_approved(&scope("write_file", &[])),
            "a tool-level answer must not survive it either"
        );
    }

    #[test]
    fn a_slow_sse_subscriber_is_dropped_when_it_falls_behind() {
        let session = bare_session();
        let (_replay, mut live_rx) = session.subscribe(Some(-1));
        for _ in 0..(SSE_CHANNEL_CAP + 5) {
            session.emit(SessionEvent::Done);
        }
        let mut received = 0;
        while live_rx.try_recv().is_ok() {
            received += 1;
        }
        assert!(
            received <= SSE_CHANNEL_CAP,
            "backlog must be bounded: {received}"
        );
        assert!(
            matches!(
                live_rx.try_recv(),
                Err(mpsc::error::TryRecvError::Disconnected)
            ),
            "the slow subscriber's sender should have been dropped by emit"
        );
    }

    #[tokio::test]
    async fn shutdown_wakes_the_worker_wait_and_aborts() {
        let session = Arc::new(bare_session());
        let parked = session.clone();
        let waiter = tokio::spawn(async move { parked.shutdown_notified().await });

        session.shutdown();

        tokio::time::timeout(std::time::Duration::from_secs(2), waiter)
            .await
            .expect("shutdown must wake the parked worker")
            .unwrap();
        assert!(
            session.aborted.load(Ordering::SeqCst),
            "shutdown aborts the turn"
        );
    }

    fn emitted_egress_request(session: &Session) -> Option<String> {
        session
            .log_since(0)
            .into_iter()
            .find_map(|logged| match logged.event {
                SessionEvent::PermissionRequest(req) if req.kind.as_deref() == Some("egress") => {
                    Some(req.request_id.0)
                }
                _ => None,
            })
    }

    async fn wait_for_egress_request(session: &Arc<Session>) -> String {
        tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                if let Some(id) = emitted_egress_request(session) {
                    return id;
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("the egress proxy must raise an approval")
    }

    fn egress_fixture() -> (Arc<Session>, Arc<Mutex<Vec<EgressHost>>>, EgressAsk) {
        let store = SessionStore::new();
        let (session, _rx) = store.create(
            "~/w".to_string(),
            "http://x".to_string(),
            None,
            "m".to_string(),
            None,
        );
        let slot: EgressSessionSlot = Arc::new(OnceLock::new());
        let _ = slot.set(Arc::downgrade(&session));
        let hosts = Arc::new(Mutex::new(Vec::<EgressHost>::new()));
        let ask = egress_ask(slot, hosts.clone());
        (session, hosts, ask)
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn egress_ask_allows_and_remembers_the_host_on_approve_for_session() {
        let (session, hosts, ask) = egress_fixture();
        let caller = std::thread::spawn(move || ask("crates.io", 443));
        let request_id = wait_for_egress_request(&session).await;
        assert!(session.resolve_permission(&request_id, PermissionReply::Always));
        let decision = tokio::task::spawn_blocking(move || caller.join().unwrap())
            .await
            .unwrap();
        assert_eq!(decision, EgressDecision::Allow);
        assert!(
            hosts
                .lock_recover()
                .iter()
                .any(|h| h.host == "crates.io" && h.port == 443),
            "approve-for-session adds the host so the next connect does not ask again"
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn egress_ask_allows_once_without_remembering_the_host() {
        let (session, hosts, ask) = egress_fixture();
        let caller = std::thread::spawn(move || ask("crates.io", 443));
        let request_id = wait_for_egress_request(&session).await;
        assert!(session.resolve_permission(&request_id, PermissionReply::Once));
        let decision = tokio::task::spawn_blocking(move || caller.join().unwrap())
            .await
            .unwrap();
        assert_eq!(decision, EgressDecision::Allow);
        assert!(
            hosts.lock_recover().is_empty(),
            "allow once must not add the host to the session"
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn egress_ask_denies_on_reject() {
        let (session, _hosts, ask) = egress_fixture();
        let caller = std::thread::spawn(move || ask("crates.io", 443));
        let request_id = wait_for_egress_request(&session).await;
        assert!(session.resolve_permission(&request_id, PermissionReply::Reject));
        let decision = tokio::task::spawn_blocking(move || caller.join().unwrap())
            .await
            .unwrap();
        assert_eq!(decision, EgressDecision::Deny);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn egress_ask_denies_when_the_session_cancels_the_request() {
        let (session, _hosts, ask) = egress_fixture();
        let caller = std::thread::spawn(move || ask("crates.io", 443));
        let _request_id = wait_for_egress_request(&session).await;
        session.reject_pending_permissions();
        let decision = tokio::task::spawn_blocking(move || caller.join().unwrap())
            .await
            .unwrap();
        assert_eq!(decision, EgressDecision::Deny);
    }

    #[tokio::test]
    async fn reaps_a_parked_session_whose_subscribers_are_gone() {
        let store = SessionStore::new();
        let (s, _rx) = store.create(
            "~/w".to_string(),
            "http://x".to_string(),
            None,
            "m".to_string(),
            None,
        );
        let _perm = s.register_permission("r1".to_string());
        assert!(s.reap_if_orphaned_and_parked());
        assert!(
            s.aborted.load(Ordering::SeqCst),
            "the parked turn is aborted"
        );
        assert!(
            !s.has_pending_permission(),
            "the pending permission is rejected"
        );
    }

    #[tokio::test]
    async fn a_reconnect_without_a_cursor_resees_the_pending_approval() {
        let store = SessionStore::new();
        let (s, _rx) = store.create(
            "~/w".to_string(),
            "http://x".to_string(),
            None,
            "m".to_string(),
            None,
        );
        // A turn parks on an approval: register it and log its card.
        let _perm = s.register_permission("r1".to_string());
        s.emit(egress_permission_event("r1", "api.open-meteo.com", 443));

        // A client reconnects with no cursor (its Last-Event-ID is lost). It
        // still must see the outstanding card, or the turn waits for an answer
        // no one can give.
        let (replay, _live) = s.subscribe(None);
        assert!(
            replay.iter().any(|e| matches!(
                &e.event,
                SessionEvent::PermissionRequest(pr) if pr.request_id.0 == "r1"
            )),
            "a cursorless reconnect must re-see the pending approval"
        );

        // Once answered, it is not re-surfaced.
        assert!(s.resolve_permission("r1", PermissionReply::Once));
        let (replay, _live) = s.subscribe(None);
        assert!(
            !replay
                .iter()
                .any(|e| matches!(&e.event, SessionEvent::PermissionRequest(_))),
            "an answered approval is not re-surfaced"
        );
    }

    #[tokio::test]
    async fn approve_kind_covers_every_call_of_that_tool() {
        let store = SessionStore::new();
        let (s, _rx) = store.create(
            "~/w".to_string(),
            "http://x".to_string(),
            None,
            "m".to_string(),
            None,
        );
        let date = CallScope {
            tool: "bash".to_string(),
            atoms: vec!["date".to_string()],
        };
        let ls = CallScope {
            tool: "bash".to_string(),
            atoms: vec!["ls".to_string()],
        };

        assert!(!s.is_always_approved(&date));

        s.approve_always(&date);
        assert!(s.is_always_approved(&date));
        assert!(!s.is_always_approved(&ls), "a different command still asks");

        s.approve_kind("bash");
        assert!(
            s.is_always_approved(&ls),
            "allowing the whole kind covers every call of that tool"
        );

        s.forget_always_approvals();
        assert!(!s.is_always_approved(&ls), "a scheduled run starts clean");
    }

    #[tokio::test]
    async fn does_not_reap_while_a_subscriber_is_live() {
        let store = SessionStore::new();
        let (s, _rx) = store.create(
            "~/w".to_string(),
            "http://x".to_string(),
            None,
            "m".to_string(),
            None,
        );
        let _perm = s.register_permission("r1".to_string());
        let (_replay, _live) = s.subscribe(None);
        assert!(!s.reap_if_orphaned_and_parked());
        assert!(!s.aborted.load(Ordering::SeqCst));
        assert!(s.has_pending_permission());
    }

    fn shared_store_session() -> (SessionStore, Arc<Session>) {
        let store = SessionStore::new();
        let (s, _rx) = store.create(
            "~/w".to_string(),
            "http://x".to_string(),
            None,
            "m".to_string(),
            None,
        );
        (store, s)
    }

    #[tokio::test]
    async fn a_share_token_is_stable_until_it_is_revoked() {
        let (store, s) = shared_store_session();
        assert_eq!(s.share_token(), None, "a session is not shared by default");
        let first = s.share().expect("a token");
        assert!(first.starts_with(SHARE_PREFIX));
        assert_eq!(
            s.share(),
            Some(first.clone()),
            "a second share keeps the link"
        );
        assert!(s.summary().shared);
        assert!(
            store.by_share(&first).is_some_and(|found| found.id == s.id),
            "the token finds its session"
        );
        assert!(store.by_share("shr_wrong").is_none());
        assert!(store.by_share("").is_none());

        assert!(s.unshare());
        assert!(!s.unshare(), "a second revoke has nothing to revoke");
        assert!(
            store.by_share(&first).is_none(),
            "a revoked token finds nothing"
        );
        assert!(!s.summary().shared);
        let next = s.share().expect("a token");
        assert_ne!(
            next, first,
            "a new share is a new link, so the old link stays dead"
        );
    }

    #[tokio::test]
    async fn a_watcher_replays_and_follows_the_log() {
        let (_store, s) = shared_store_session();
        let share = s.share().expect("a token");
        s.emit(egress_permission_event("r1", "api.open-meteo.com", 443));
        assert!(s.watch("shr_wrong", Some(-1)).is_none());
        let (replay, mut live) = s.watch(&share, Some(-1)).expect("the token admits");
        assert_eq!(
            replay.len(),
            1,
            "the watcher replays the log from its cursor"
        );
        s.emit(egress_permission_event("r2", "api.open-meteo.com", 443));
        let next = live.recv().await.expect("a live event");
        assert!(matches!(
            &next.event,
            SessionEvent::PermissionRequest(pr) if pr.request_id.0 == "r2"
        ));
    }

    #[tokio::test]
    async fn a_revoke_ends_every_open_watch() {
        let (_store, s) = shared_store_session();
        let share = s.share().expect("a token");
        let (_replay, mut live) = s.watch(&share, None).expect("the token admits");
        assert!(s.unshare());
        assert!(
            live.recv().await.is_none(),
            "the revoke closes the stream, so a viewer stops at once"
        );
        assert!(s.watch(&share, None).is_none());
    }

    #[tokio::test]
    async fn a_watcher_does_not_keep_a_parked_session_alive() {
        let (_store, s) = shared_store_session();
        let share = s.share().expect("a token");
        let _perm = s.register_permission("r1".to_string());
        let (_replay, _live) = s.watch(&share, None).expect("the token admits");
        assert!(
            s.reap_if_orphaned_and_parked(),
            "a viewer cannot answer an approval, so it does not hold the turn open"
        );
    }

    #[tokio::test]
    async fn the_hosted_record_keeps_the_share() {
        let (_store, s) = shared_store_session();
        assert_eq!(s.hosted_record().share, None);
        let share = s.share().expect("a token");
        assert_eq!(s.hosted_record().share, Some(share));
    }

    #[tokio::test]
    async fn does_not_reap_when_no_turn_is_parked() {
        let store = SessionStore::new();
        let (s, _rx) = store.create(
            "~/w".to_string(),
            "http://x".to_string(),
            None,
            "m".to_string(),
            None,
        );
        let (_replay, live) = s.subscribe(None);
        drop(live);
        assert!(!s.reap_if_orphaned_and_parked());
        assert!(!s.aborted.load(Ordering::SeqCst));
    }

    struct StubConnector;
    impl Connector for StubConnector {
        fn egress(&self) -> whelk_connectors::egress_guard::HostPolicy {
            whelk_connectors::egress_guard::HostPolicy::NoHost
        }

        fn id(&self) -> &str {
            "stub"
        }
        fn badged(&self) -> bool {
            true
        }
        fn tools(&self) -> Vec<whelk_connectors::ConnectorTool> {
            Vec::new()
        }
        fn call(
            &self,
            _tool: &str,
            _args: &serde_json::Value,
        ) -> Result<String, whelk_connectors::ConnectorError> {
            Ok(String::new())
        }
    }

    #[test]
    fn a_live_connector_is_held_and_included_in_the_registry() {
        let store = SessionStore::new();
        let (s, _rx) = store.create(
            "~/w".to_string(),
            "http://x".to_string(),
            None,
            "m".to_string(),
            None,
        );
        s.set_connector_enabled("stub", true);
        assert!(!s.has_live_connector("stub"));

        s.set_live_connector("stub", Arc::new(StubConnector));
        assert!(s.has_live_connector("stub"));
        assert!(s.connector_registry().owns("stub.anything"));

        assert!(s.remove_live_connector("stub").is_some());
        assert!(!s.has_live_connector("stub"));
        assert!(!s.connector_registry().owns("stub.anything"));
    }

    struct MortalConnector {
        alive: std::sync::atomic::AtomicBool,
    }
    impl Connector for MortalConnector {
        fn egress(&self) -> whelk_connectors::egress_guard::HostPolicy {
            whelk_connectors::egress_guard::HostPolicy::NoHost
        }

        fn id(&self) -> &str {
            "mortal"
        }
        fn badged(&self) -> bool {
            true
        }
        fn tools(&self) -> Vec<whelk_connectors::ConnectorTool> {
            Vec::new()
        }
        fn call(
            &self,
            _tool: &str,
            _args: &serde_json::Value,
        ) -> Result<String, whelk_connectors::ConnectorError> {
            Ok(String::new())
        }
        fn healthy(&self) -> bool {
            self.alive.load(Ordering::SeqCst)
        }
    }

    #[test]
    fn a_connector_whose_server_died_is_dropped_instead_of_advertised() {
        let store = SessionStore::new();
        let (s, _rx) = store.create(
            "~/w".to_string(),
            "http://x".to_string(),
            None,
            "m".to_string(),
            None,
        );
        s.set_connector_enabled("mortal", true);
        let connector = Arc::new(MortalConnector {
            alive: std::sync::atomic::AtomicBool::new(true),
        });
        s.set_live_connector("mortal", connector.clone());
        assert!(s.connector_registry().owns("mortal.anything"));

        connector.alive.store(false, Ordering::SeqCst);
        assert!(!s.connector_registry().owns("mortal.anything"));

        assert!(!s.has_live_connector("mortal"));
    }

    #[test]
    fn reaping_clears_the_way_for_a_re_enable_before_any_turn_runs() {
        let store = SessionStore::new();
        let (s, _rx) = store.create(
            "~/w".to_string(),
            "http://x".to_string(),
            None,
            "m".to_string(),
            None,
        );
        s.set_live_connector(
            "mortal",
            Arc::new(MortalConnector {
                alive: std::sync::atomic::AtomicBool::new(false),
            }),
        );
        assert!(s.has_live_connector("mortal"));
        s.reap_dead_connectors();
        assert!(
            !s.has_live_connector("mortal"),
            "a re-enable must see no live connector, so it spawns a fresh server"
        );
    }

    #[test]
    fn reaping_reports_what_it_dropped_and_leaves_healthy_connectors_alone() {
        let store = SessionStore::new();
        let (s, _rx) = store.create(
            "~/w".to_string(),
            "http://x".to_string(),
            None,
            "m".to_string(),
            None,
        );
        s.set_live_connector("stub", Arc::new(StubConnector));
        s.set_live_connector(
            "mortal",
            Arc::new(MortalConnector {
                alive: std::sync::atomic::AtomicBool::new(false),
            }),
        );

        assert_eq!(s.reap_dead_connectors(), vec!["mortal".to_string()]);
        assert!(s.has_live_connector("stub"));
        assert!(!s.has_live_connector("mortal"));
        assert!(s.reap_dead_connectors().is_empty());
    }
}

#[cfg(test)]
mod spend_tests {
    use super::*;

    fn session() -> Arc<Session> {
        let store = SessionStore::new();
        let (s, _rx) = store.create(
            "~/w".to_string(),
            "http://x".to_string(),
            None,
            "m".to_string(),
            None,
        );
        s
    }

    #[test]
    fn the_summary_status_is_idle_then_working_and_sorts_working_first() {
        let store = SessionStore::new();
        let (idle, _r1) = store.create(
            "~/w".to_string(),
            "http://x".to_string(),
            None,
            "m".to_string(),
            None,
        );
        let (busy, _r2) = store.create(
            "~/w".to_string(),
            "http://x".to_string(),
            None,
            "m".to_string(),
            None,
        );
        assert_eq!(idle.summary().status, "idle", "a fresh session is idle");
        busy.set_turn_active(true);
        assert_eq!(
            busy.summary().status,
            "working",
            "an active turn is working"
        );
        let order: Vec<String> = store.summaries().into_iter().map(|it| it.status).collect();
        assert_eq!(
            order.first().map(String::as_str),
            Some("working"),
            "working sorts above idle: {order:?}"
        );
    }

    #[test]
    fn a_regular_turn_resets_the_breaker_but_a_loop_iteration_keeps_it() {
        let s = session();
        let err = Some("nope");

        assert!(!s.loop_driving());
        for _ in 0..3 {
            let _ = s.record_tool_outcome("bash", "{}", "", err);
        }
        assert!(s.tool_is_cut_off("bash"));
        s.reset_breakers_before_turn();
        assert!(
            !s.tool_is_cut_off("bash"),
            "a regular turn starts with a clean breaker"
        );

        s.set_loop_driving(true);
        for _ in 0..3 {
            let _ = s.record_tool_outcome("bash", "{}", "", err);
        }
        assert!(s.tool_is_cut_off("bash"));
        s.reset_breakers_before_turn();
        assert!(
            s.tool_is_cut_off("bash"),
            "a loop iteration keeps the breaker so a cut-off holds across iterations"
        );
    }

    #[test]
    fn a_test_that_fails_the_same_way_between_edits_is_not_cut_off() {
        let s = session();
        let failed = Some("test result: FAILED. 1 passed; 1 failed");
        for _ in 0..5 {
            assert!(s
                .record_tool_outcome("run_tests", "{}", "", failed)
                .is_none());
            assert!(s
                .record_tool_outcome(
                    "edit_file",
                    "{\"path\":\"src/lib.rs\"}",
                    "Edited src/lib.rs.",
                    None
                )
                .is_none());
        }
        assert!(!s.tool_is_cut_off("run_tests"));
        for _ in 0..2 {
            let _ = s.record_tool_outcome("run_tests", "{}", "", failed);
        }
        assert_eq!(
            s.record_tool_outcome("run_tests", "{}", "", failed),
            Some(Cutoff::Failing("run_tests".to_string())),
            "three identical failures with no edit between them still cut the tool off"
        );
        let _ = s.record_tool_outcome("write_file", "{}", "Wrote a.rs.", None);
        assert!(
            !s.tool_is_cut_off("run_tests"),
            "an edit reopens a tool the agent can now try again"
        );
    }

    #[test]
    fn a_session_takes_the_coding_default_for_tool_rounds() {
        let s = session();
        assert_eq!(s.tool_rounds(), crate::session_limits::DEFAULT_TOOL_ROUNDS);
        s.set_tool_rounds(60);
        assert_eq!(s.tool_rounds(), 60);
    }

    #[test]
    fn reset_tool_breakers_clears_the_breaker_and_the_tripped_list() {
        let s = session();
        assert!(!s.loop_driving());
        let err = Some("Operation not permitted");
        assert!(s.record_tool_outcome("bash", "{}", "", err).is_none());
        assert!(s.record_tool_outcome("bash", "{}", "", err).is_none());
        assert_eq!(
            s.record_tool_outcome("bash", "{}", "", err),
            Some(Cutoff::Failing("bash".to_string()))
        );
        assert!(s.tool_is_cut_off("bash"));
        assert_eq!(s.loop_status().tripped_tools, vec!["bash".to_string()]);
        s.reset_tool_breakers();
        assert!(!s.tool_is_cut_off("bash"));
        assert!(s.loop_status().tripped_tools.is_empty());
    }

    #[test]
    fn a_loop_armed_without_a_cap_allows_no_paid_call_at_all() {
        let s = session();
        assert!(s.start_loop("go".into(), 5, None, None, None, 0));
        assert!(
            !s.may_spend(1),
            "a cap of zero must refuse the first paid call, not the second iteration"
        );
        assert!(s.may_spend(0), "a priced-but-free call is still allowed");
    }

    #[test]
    fn a_cap_spent_exactly_is_still_inside_it() {
        let s = session();
        assert!(s.start_loop("go".into(), 5, None, None, None, 1_000));
        assert!(s.may_spend(1_000));
        s.charge(1_000);
        assert_eq!(s.loop_spent_micros(), Some(1_000));
        assert!(!s.may_spend(1), "the cap is spent");
    }

    #[test]
    fn an_absurd_price_cannot_wrap_a_total_back_under_a_cap() {
        let s = session();
        assert!(s.start_loop("go".into(), 5, None, None, None, 1_000));
        assert!(
            !s.may_spend(u64::MAX),
            "an absurd price is refused, not wrapped"
        );
        s.charge(u64::MAX);
        s.charge(u64::MAX);
        assert_eq!(s.loop_spent_micros(), Some(u64::MAX));
        assert!(!s.may_spend(1));
    }

    #[test]
    fn arming_resets_the_loop_budget_and_keeps_the_session_total() {
        let s = session();
        s.charge(4);
        assert_eq!(s.spent_micros(), 4);
        assert_eq!(s.loop_spent_micros(), None);

        assert!(s.start_loop("go".into(), 5, None, None, None, 10));
        assert_eq!(s.spent_micros(), 4, "the session total is not wiped");
        assert_eq!(s.loop_spent_micros(), Some(0), "the loop starts at zero");

        s.charge(9);
        assert_eq!(s.spent_micros(), 13);
        assert_eq!(s.loop_spent_micros(), Some(9));

        assert!(s.stop_loop());
        assert!(s.start_loop("again".into(), 5, None, None, None, 10));
        assert_eq!(
            s.loop_spent_micros(),
            Some(0),
            "a second loop does not inherit the first one's spend"
        );
        assert_eq!(
            s.spent_micros(),
            13,
            "and the session still knows the total"
        );
    }

    #[test]
    fn an_interactive_turn_is_not_capped() {
        let s = session();
        assert!(s.may_spend(u64::MAX), "no loop armed, so no cap");
    }

    #[test]
    fn the_status_separates_no_cap_from_a_zero_cap() {
        let s = session();
        let idle = s.loop_status();
        assert_eq!(idle.spend_cap_micros, None, "no loop armed");
        assert_eq!(idle.loop_spent_micros, None);
        assert_eq!(idle.spent_micros, 0);

        assert!(s.start_loop("go".into(), 5, None, None, None, 0));
        assert_eq!(s.loop_status().spend_cap_micros, Some(0), "a real zero cap");

        s.charge(7);
        assert!(s.stop_loop());
        let after = s.loop_status();
        assert_eq!(after.spent_micros, 7, "spend survives the loop ending");
        assert_eq!(after.loop_spent_micros, None, "no loop, so no loop spend");
    }
}

/// The one status a Work session or subagent shows in the sessions list. The
/// list puts the sessions that wait for the user at the top (WHK-1862).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionStatus {
    WaitingForYou,
    Working,
    Done,
    Idle,
}

impl SessionStatus {
    pub fn wire(self) -> &'static str {
        match self {
            SessionStatus::WaitingForYou => "waiting_for_you",
            SessionStatus::Working => "working",
            SessionStatus::Done => "done",
            SessionStatus::Idle => "idle",
        }
    }
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
pub struct SessionSummary {
    pub session_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub created_by: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_id: Option<String>,
    pub workspace: String,
    pub model: String,
    pub looping: bool,
    pub loop_remaining: u32,
    pub loop_total: u32,
    pub scheduled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub interval_secs: Option<u64>,
    pub awaiting_you: bool,
    pub turns: u32,
    /// Working, waiting_for_you, done or idle. The list sorts by this, waiting
    /// first. Waiting means the session waits for an approval, a plan or an
    /// answer. Done is a concluded run (a finished subagent or bounded loop).
    /// Idle is a top-level session the user can still prompt.
    pub status: String,
    /// The approval ladder the session runs under, by its wire name, so a
    /// second device on the same server can see the first one's choice.
    pub policy: String,
    #[serde(default)]
    pub hosted: bool,
    #[serde(default)]
    pub created_at_ms: i64,
    #[serde(default)]
    pub shared: bool,
}

impl Session {
    pub fn set_agent(&self, id: &str) {
        let _ = self.agent_id.set(id.to_string());
    }

    pub fn agent_id(&self) -> Option<String> {
        self.agent_id.get().cloned()
    }

    pub fn set_harness(&self, name: &str) {
        let _ = self.harness.set(name.to_string());
    }

    pub fn harness(&self) -> Option<String> {
        self.harness.get().cloned()
    }

    pub fn log_snapshot(&self) -> Vec<LoggedEvent> {
        self.inner.lock_recover().log.clone()
    }

    pub fn access_mark(&self) -> whelk_core::access::AccessLabel {
        self.access.lock_recover().mark()
    }

    pub fn claim_capture(&self) -> bool {
        !self.captured.swap(true, Ordering::SeqCst)
    }

    pub fn summary(&self) -> SessionSummary {
        let counted = self.digest();
        let running = self.loop_status();
        let schedule = self.schedule_spec();
        let status = if self.has_pending_permission() || counted.awaiting_you {
            SessionStatus::WaitingForYou
        } else if self.turn_active() || running.active {
            SessionStatus::Working
        } else if self.loop_is_done()
            || (self.parent_id.is_some()
                && (self.final_answer().is_some() || self.aborted.load(Ordering::SeqCst)))
        {
            SessionStatus::Done
        } else {
            SessionStatus::Idle
        };
        SessionSummary {
            session_id: self.id.clone(),
            created_by: self.created_by.clone(),
            parent_id: self.parent_id.clone(),
            workspace: self.workspace.clone(),
            model: self.model(),
            looping: running.active,
            loop_remaining: running.remaining,
            loop_total: running.total,
            scheduled: schedule.is_some(),
            interval_secs: schedule.as_ref().map(|spec| spec.interval.as_secs()),
            awaiting_you: counted.awaiting_you,
            turns: counted.turns,
            status: status.wire().to_string(),
            policy: self.policy().wire().to_string(),
            hosted: self.is_hosted(),
            created_at_ms: self.created_at,
            shared: self.share_token().is_some(),
        }
    }
}

impl SessionStore {
    pub fn summaries(&self) -> Vec<SessionSummary> {
        let handles: Vec<Arc<Session>> = {
            let sessions = self.sessions.lock_recover();
            sessions.values().cloned().collect()
        };
        let mut out: Vec<SessionSummary> = handles.iter().map(|it| it.summary()).collect();
        out.sort_by(|a, b| {
            whelk_core::hub_wire::status_rank(&a.status)
                .cmp(&whelk_core::hub_wire::status_rank(&b.status))
                .then(b.turns.cmp(&a.turns))
                .then(a.session_id.cmp(&b.session_id))
        });
        out
    }
}
