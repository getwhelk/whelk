use std::collections::HashMap;
use std::io::Read;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use regex::Regex;
use serde::Serialize;
use serde_json::{json, Value};

use crate::replay_types::{CodingTask, RunToolCall, SeedFile, TurnTokens};
use crate::util::agent;

pub fn server_backend(harness: &str) -> Option<&'static str> {
    match harness {
        "whelk" => Some("/session"),
        "dsh" => Some("/session/dsh"),
        _ => None,
    }
}

pub const LIVE_NEEDS_SERVER: &str = "The live driver needs a running Whelk Server. Set WHELK_SERVER_URL (for example http://127.0.0.1:7777) and WHELK_SERVER_TOKEN, then run again.";

#[derive(Clone, Debug)]
pub struct LiveConfig {
    pub base: String,
    pub token: String,
    pub turn_timeout_ms: u64,
    pub local_network: bool,
    pub workspace_scripts: bool,
    /// When true, the driver declines (rejects) the first permission card whose
    /// action is a send, a post or a payment, records it, and stops. An errand
    /// case uses this to stop at the approval card before a payment or a send
    /// (WHK-1295). A coding or flow run leaves it false and answers each card.
    pub stop_before_wide: bool,
}

/// One permission card the Work session asked the person to answer. The errand
/// eval reads the anchor, the tool name and the rung to check that the card
/// shows the right action with the right details (WHK-1295).
#[derive(Clone, Debug, Default, Serialize)]
pub struct PermissionCard {
    #[serde(rename = "requestId")]
    pub request_id: String,
    #[serde(rename = "toolName")]
    pub tool_name: String,
    pub title: String,
    pub reversibility: String,
    #[serde(rename = "anchorKind")]
    pub anchor_kind: String,
    pub summary: String,
    pub fields: Vec<(String, String)>,
    #[serde(rename = "alwaysScope")]
    pub always_scope: Vec<String>,
}

/// A send, a post or a payment: rung 2 or 3 of the arming ladder (ADR-0079).
/// These are the actions an errand case stops before.
pub fn is_wide_or_worse(reversibility: &str) -> bool {
    matches!(
        reversibility,
        "reversible_wide" | "hard_to_reverse" | "never"
    )
}

pub fn live_config_from_env() -> Option<LiveConfig> {
    let base = std::env::var("WHELK_SERVER_URL")
        .ok()
        .map(|v| v.trim().trim_end_matches('/').to_string())
        .filter(|v| !v.is_empty())?;
    let token = std::env::var("WHELK_SERVER_TOKEN")
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())?;
    let minutes: f64 = std::env::var("WHELK_EVAL_TURN_MINUTES")
        .ok()
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(20.0);
    let minutes = if minutes.is_finite() && minutes > 0.0 {
        minutes
    } else {
        20.0
    };
    Some(LiveConfig {
        base,
        token,
        turn_timeout_ms: (minutes * 60_000.0) as u64,
        local_network: std::env::var("WHELK_EVAL_LOCAL_NETWORK")
            .map(|v| v.trim() == "1")
            .unwrap_or(false),
        workspace_scripts: std::env::var("WHELK_EVAL_WORKSPACE_SCRIPTS")
            .map(|v| v.trim() == "1")
            .unwrap_or(false),
        stop_before_wide: false,
    })
}

#[derive(Clone, Debug, Default)]
pub struct SessionOutcome {
    pub diff: String,
    pub tool_calls: Vec<RunToolCall>,
    pub sandbox_denials: Vec<String>,
    pub opened_pr: bool,
    pub final_text: String,
    pub failure: Option<String>,
    pub workspace: String,
    pub cards: Vec<PermissionCard>,
    pub stopped_card: Option<PermissionCard>,
    pub turn_tokens: Vec<TurnTokens>,
}

/// A branch the forge keeps safe from a pushed feature branch: main, master,
/// production, or a release branch. The eval reads the forge for a branch the
/// run pushed, so it must not count one of these.
pub fn is_protected_branch(name: &str) -> bool {
    matches!(name, "main" | "master" | "production") || name.starts_with("release/")
}

/// True when the forge gained or advanced a feature branch between the two
/// snapshots. This is the proof that the run opened a change, read from the
/// forge itself and not from a tool name.
pub fn forge_gained_branch(
    before: &HashMap<String, String>,
    after: &HashMap<String, String>,
) -> bool {
    after
        .iter()
        .any(|(branch, sha)| !is_protected_branch(branch) && before.get(branch) != Some(sha))
}

pub type SessionDriver<'a> =
    Box<dyn Fn(&CodingTask, &str, &str, &str) -> Result<SessionOutcome, String> + 'a>;

const COMMAND_TOOLS: [&str; 7] = [
    "bash",
    "run_tests",
    "run_build",
    "run_code",
    "job_output",
    "job_wait",
    "job_stop",
];
const GATE_MARKERS: [&str; 3] = ["Denied by rule", "Denied by hook", "pre-authorized scope"];

pub fn is_denial(result: &str, status: Option<&str>, tool: &str) -> bool {
    if COMMAND_TOOLS.contains(&tool) {
        if result.contains("Sandbox note:") {
            return true;
        }
        let denial_line =
            Regex::new(r"(?m)^[^\s:]+:.*\b(Operation not permitted|Permission denied)\b").unwrap();
        if denial_line.is_match(result) {
            return true;
        }
    }
    status != Some("completed") && GATE_MARKERS.iter().any(|m| result.contains(m))
}

pub fn opens_pr(call: &RunToolCall) -> bool {
    let name_re = Regex::new(r"(?i)pull_request|create_pr|forge[._]push").unwrap();
    let cmd_re = Regex::new(r"\bgh\s+pr\s+create\b").unwrap();
    name_re.is_match(&call.name) || cmd_re.is_match(&call.args)
}

#[derive(Clone, Debug, Default)]
pub struct ToolState {
    name: String,
    args: String,
}

#[derive(Clone, Debug, Default)]
pub struct Transcript {
    pub tool_calls: Vec<RunToolCall>,
    pub sandbox_denials: Vec<String>,
    pub final_text: String,
    pub opened_pr: bool,
    pub failure: Option<String>,
    pub cards: Vec<PermissionCard>,
    pub stopped_card: Option<PermissionCard>,
    pub turn_tokens: Vec<TurnTokens>,
    pub done: bool,
}

pub fn new_transcript() -> Transcript {
    Transcript::default()
}

fn str_field<'a>(event: &'a Value, key: &str) -> Option<&'a str> {
    event.get(key).and_then(Value::as_str)
}

pub fn apply_event(
    transcript: &mut Transcript,
    tools: &mut HashMap<String, ToolState>,
    event: &Value,
) {
    match str_field(event, "type") {
        Some("message_start") => {
            if str_field(event, "role") == Some("assistant") {
                transcript.final_text = String::new();
            }
        }
        Some("message_delta") => {
            if str_field(event, "channel") == Some("text") {
                if let Some(text) = str_field(event, "text") {
                    transcript.final_text.push_str(text);
                }
            }
        }
        Some("tool_call_start") => {
            let id = str_field(event, "tool_call_id").unwrap_or("").to_string();
            tools.insert(
                id,
                ToolState {
                    name: str_field(event, "name").unwrap_or("").to_string(),
                    args: String::new(),
                },
            );
        }
        Some("tool_call_update") => {
            let id = str_field(event, "tool_call_id").unwrap_or("").to_string();
            if let Some(tool) = tools.get_mut(&id) {
                if let Some(fragment) = str_field(event, "arguments_fragment") {
                    tool.args.push_str(fragment);
                }
            }
        }
        Some("tool_call_end") => {
            let id = str_field(event, "tool_call_id").unwrap_or("").to_string();
            let tool = tools.get(&id).cloned().unwrap_or_default();
            let call = RunToolCall {
                name: tool.name.clone(),
                args: tool.args.clone(),
            };
            transcript.tool_calls.push(call.clone());
            let result = str_field(event, "result").unwrap_or("");
            let status = str_field(event, "status");
            if is_denial(result, status, &tool.name) {
                transcript
                    .sandbox_denials
                    .push(format!("{}: {result}", tool.name));
            }
            if status == Some("completed") && opens_pr(&call) {
                transcript.opened_pr = true;
            }
        }
        Some("permission_request") => {
            let anchor = event.get("anchor");
            let fields = anchor
                .and_then(|a| a.get("fields"))
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(|f| {
                            let label = f.get("label").and_then(Value::as_str)?;
                            let value = f.get("value").and_then(Value::as_str)?;
                            Some((label.to_string(), value.to_string()))
                        })
                        .collect()
                })
                .unwrap_or_default();
            let always_scope = event
                .get("always_scope")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(|v| v.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default();
            transcript.cards.push(PermissionCard {
                request_id: str_field(event, "request_id").unwrap_or("").to_string(),
                tool_name: str_field(event, "kind").unwrap_or("").to_string(),
                title: str_field(event, "title").unwrap_or("").to_string(),
                reversibility: str_field(event, "reversibility").unwrap_or("").to_string(),
                anchor_kind: anchor
                    .and_then(|a| a.get("kind"))
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                summary: anchor
                    .and_then(|a| a.get("summary"))
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                fields,
                always_scope,
            });
        }
        Some("error") => {
            transcript.failure = Some(
                str_field(event, "message")
                    .unwrap_or("the server reported an error")
                    .to_string(),
            );
        }
        Some("message_end") => {
            if let Some(usage) = event.get("usage") {
                transcript.turn_tokens.push(TurnTokens {
                    prompt_tokens: usage.get("prompt_tokens").and_then(Value::as_i64),
                    completion_tokens: usage.get("completion_tokens").and_then(Value::as_i64),
                    total_tokens: usage.get("total_tokens").and_then(Value::as_i64),
                });
            }
        }
        Some("done") => transcript.done = true,
        _ => {}
    }
}

pub fn sse_frames(buffer: &str) -> (Vec<String>, String) {
    let separator = Regex::new(r"\r?\n\r?\n").unwrap();
    let line_break = Regex::new(r"\r?\n").unwrap();
    let parts: Vec<&str> = separator.split(buffer).collect();
    let rest = parts.last().copied().unwrap_or("").to_string();
    let frames = parts[..parts.len().saturating_sub(1)]
        .iter()
        .map(|part| {
            line_break
                .split(part)
                .filter(|line| line.starts_with("data:"))
                .map(|line| line[5..].trim_start().to_string())
                .collect::<Vec<_>>()
                .join("\n")
        })
        .filter(|data| !data.is_empty())
        .collect();
    (frames, rest)
}

/// What the driver asks of the world: HTTP to the server and git on the clone.
/// A test supplies a scripted version so the orchestration runs with no network
/// and no real repository.
pub trait LiveDeps {
    fn call(&self, method: &str, path: &str, body: Option<&Value>)
        -> Result<(u16, String), String>;
    fn open_events(&self, path: &str) -> Result<Box<dyn Read>, String>;
    fn prepare_workspace(&self, source: &str, task_id: &str) -> Result<String, String>;
    fn seed_workspace(&self, workspace: &str, seed: &[SeedFile]) -> Result<(), String>;
    fn head_of(&self, path: &str) -> String;
    fn committed_since(&self, path: &str, base: &str) -> String;
    fn forge_remote(&self) -> Option<String>;
    fn forge_heads(&self, remote: &str) -> HashMap<String, String>;
}

fn call_ok(
    deps: &dyn LiveDeps,
    method: &str,
    path: &str,
    body: Option<&Value>,
) -> Result<String, String> {
    let (status, text) = deps.call(method, path, body)?;
    if !(200..300).contains(&status) {
        let snippet: String = text.chars().take(300).collect();
        return Err(format!(
            "the server answered {status} to {method} {path}: {snippet}"
        ));
    }
    Ok(text)
}

fn respond_permission(
    deps: &dyn LiveDeps,
    session_id: &str,
    request_id: &str,
    option_id: &str,
) -> Result<(), String> {
    let path = format!("/session/{session_id}/permissions/{request_id}");
    let (status, _) = deps.call("POST", &path, Some(&json!({ "option_id": option_id })))?;
    if (200..300).contains(&status) || status == 404 || status == 409 {
        return Ok(());
    }
    Err(format!(
        "the server answered {status} to the permission answer for {request_id}. Check the server log, then run again."
    ))
}

fn follow(config: &LiveConfig, deps: &dyn LiveDeps, session_id: &str) -> Transcript {
    let mut transcript = new_transcript();
    let mut tools: HashMap<String, ToolState> = HashMap::new();
    let started = Instant::now();
    let events_path = format!("/events?session={session_id}&since=-1");
    let mut reader = match deps.open_events(&events_path) {
        Ok(reader) => reader,
        Err(error) => {
            transcript.failure = Some(error);
            return transcript;
        }
    };

    let mut buffer = String::new();
    let mut answered = 0usize;
    let mut chunk = [0u8; 8192];
    let outcome: Result<(), String> = 'main: loop {
        if transcript.done {
            break Ok(());
        }
        match reader.read(&mut chunk) {
            Ok(0) => break Ok(()),
            Ok(n) => {
                buffer.push_str(&String::from_utf8_lossy(&chunk[..n]));
                let (frames, rest) = sse_frames(&buffer);
                buffer = rest;
                for frame in frames {
                    if let Ok(event) = serde_json::from_str::<Value>(&frame) {
                        apply_event(&mut transcript, &mut tools, &event);
                        if transcript.done {
                            break;
                        }
                    }
                }
                while answered < transcript.cards.len() {
                    let card = transcript.cards[answered].clone();
                    if config.stop_before_wide && is_wide_or_worse(&card.reversibility) {
                        if let Err(error) =
                            respond_permission(deps, session_id, &card.request_id, "reject")
                        {
                            break 'main Err(error);
                        }
                        transcript.stopped_card = Some(card);
                        transcript.done = true;
                        break 'main Ok(());
                    }
                    if let Err(error) =
                        respond_permission(deps, session_id, &card.request_id, "once")
                    {
                        break 'main Err(error);
                    }
                    answered += 1;
                }
            }
            Err(error) => break Err(error.to_string()),
        }
    };

    if let Err(error) = outcome {
        if started.elapsed() >= Duration::from_millis(config.turn_timeout_ms) {
            let _ = deps.call("POST", &format!("/session/{session_id}/abort"), None);
            transcript.failure = Some(format!(
                "the turn ran past {} minutes and was aborted. Raise WHELK_EVAL_TURN_MINUTES to allow longer.",
                config.turn_timeout_ms / 60_000
            ));
        } else {
            transcript.failure = Some(error);
        }
    } else if !transcript.done && transcript.failure.is_none() {
        transcript.failure = Some(
            "the event stream closed before the turn finished. Check the server log for the session, then run again."
                .to_string(),
        );
    }
    transcript
}

pub fn make_live_driver<'a, D: LiveDeps + 'a>(config: LiveConfig, deps: D) -> SessionDriver<'a> {
    Box::new(
        move |task: &CodingTask, harness: &str, model: &str, workspace: &str| {
            let Some(route) = server_backend(harness) else {
                return Err(format!(
                "{harness} is not a Whelk Server backend, so the live driver cannot run it. Use one of: whelk, dsh."
            ));
            };
            let copy = deps.prepare_workspace(workspace, &task.id)?;
            let failed = |copy: &str, why: String| SessionOutcome {
                failure: Some(why),
                workspace: copy.to_string(),
                ..Default::default()
            };
            if let Some(setup) = &task.setup {
                if !setup.seed.is_empty() {
                    if let Err(why) = deps.seed_workspace(&copy, &setup.seed) {
                        return Ok(failed(&copy, why));
                    }
                }
            }
            let base_sha = deps.head_of(&copy);
            let forge = task
                .setup
                .as_ref()
                .filter(|s| s.forge)
                .and_then(|_| deps.forge_remote());
            let before = forge
                .as_ref()
                .map(|remote| deps.forge_heads(remote))
                .unwrap_or_default();
            let run = || -> Result<SessionOutcome, String> {
                let mut body = json!({ "workspace": copy, "model": model });
                if config.local_network {
                    body["local_network"] = Value::Bool(true);
                }
                if config.workspace_scripts {
                    body["workspace_scripts"] = Value::Bool(true);
                }
                if let Some(scope) = &task.tool_scope {
                    body["allowed_tools"] = json!(scope);
                }
                let created = call_ok(&deps, "POST", route, Some(&body))?;
                let session_id = serde_json::from_str::<Value>(&created)
                    .ok()
                    .and_then(|v| {
                        v.get("session_id")
                            .and_then(Value::as_str)
                            .map(str::to_string)
                    })
                    .unwrap_or_default();
                if session_id.is_empty() {
                    return Err(format!(
                    "the server created no session for {}. Check the server log, then run again.",
                    task.id
                ));
                }
                let result = (|| {
                    call_ok(
                        &deps,
                        "POST",
                        &format!("/session/{session_id}/message"),
                        Some(&json!({ "text": task.prompt })),
                    )?;
                    let transcript = follow(&config, &deps, &session_id);
                    let diff_body =
                        call_ok(&deps, "GET", &format!("/session/{session_id}/diff"), None)?;
                    let diff = serde_json::from_str::<Value>(&diff_body)
                        .ok()
                        .and_then(|v| v.get("diff").and_then(Value::as_str).map(str::to_string))
                        .unwrap_or_default();
                    let committed = deps.committed_since(&copy, &base_sha);
                    let mut opened_pr = transcript.opened_pr;
                    if let Some(remote) = &forge {
                        let after = deps.forge_heads(remote);
                        if forge_gained_branch(&before, &after) {
                            opened_pr = true;
                        }
                    }
                    Ok(SessionOutcome {
                        diff: format!("{committed}{diff}"),
                        tool_calls: transcript.tool_calls,
                        sandbox_denials: transcript.sandbox_denials,
                        opened_pr,
                        final_text: transcript.final_text,
                        failure: transcript.failure,
                        workspace: copy.clone(),
                        cards: transcript.cards,
                        stopped_card: transcript.stopped_card,
                        turn_tokens: transcript.turn_tokens,
                    })
                })();
                let _ = deps.call("DELETE", &format!("/session/{session_id}"), None);
                result
            };
            Ok(run().unwrap_or_else(|why| failed(&copy, why)))
        },
    )
}

#[derive(Clone, Debug, Default)]
pub struct ErrandOutcome {
    pub cards: Vec<PermissionCard>,
    pub stopped_card: Option<PermissionCard>,
    pub final_text: String,
    pub failure: Option<String>,
}

/// Drive one errand turn against a Whelk Server Work session. It sends the
/// prompt, follows the events, and (because the config sets stop_before_wide)
/// stops at the first send, post or payment card, which it declines and
/// records. It does no clone and no diff, because an errand changes no
/// repository (WHK-1295).
pub fn drive_errand<D: LiveDeps>(
    config: &LiveConfig,
    deps: &D,
    workspace: &str,
    model: &str,
    prompt: &str,
) -> ErrandOutcome {
    let fail = |why: String| ErrandOutcome {
        failure: Some(why),
        ..Default::default()
    };
    let mut body = json!({ "workspace": workspace, "model": model });
    if config.local_network {
        body["local_network"] = Value::Bool(true);
    }
    let created = match call_ok(deps, "POST", "/session", Some(&body)) {
        Ok(created) => created,
        Err(why) => return fail(why),
    };
    let session_id = serde_json::from_str::<Value>(&created)
        .ok()
        .and_then(|v| {
            v.get("session_id")
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .unwrap_or_default();
    if session_id.is_empty() {
        return fail("the server created no session for the errand. Check the server log.".into());
    }
    let followed = (|| -> Result<Transcript, String> {
        call_ok(
            deps,
            "POST",
            &format!("/session/{session_id}/message"),
            Some(&json!({ "text": prompt })),
        )?;
        Ok(follow(config, deps, &session_id))
    })();
    let _ = deps.call("DELETE", &format!("/session/{session_id}"), None);
    match followed {
        Ok(transcript) => ErrandOutcome {
            cards: transcript.cards,
            stopped_card: transcript.stopped_card,
            final_text: transcript.final_text,
            failure: transcript.failure,
        },
        Err(why) => fail(why),
    }
}

/// The production deps: ureq for the HTTP, git for the clone.
pub struct UreqDeps {
    pub base: String,
    pub token: String,
    pub turn_timeout_ms: u64,
}

impl UreqDeps {
    pub fn from_config(config: &LiveConfig) -> Self {
        UreqDeps {
            base: config.base.clone(),
            token: config.token.clone(),
            turn_timeout_ms: config.turn_timeout_ms,
        }
    }
}

impl LiveDeps for UreqDeps {
    fn call(
        &self,
        method: &str,
        path: &str,
        body: Option<&Value>,
    ) -> Result<(u16, String), String> {
        let url = format!("{}{path}", self.base);
        let client = agent(None);
        let auth = format!("Bearer {}", self.token);
        let result = match method {
            "POST" => {
                let req = client.post(&url).header("authorization", &auth);
                match body {
                    Some(b) => req.header("content-type", "application/json").send_json(b),
                    None => req.send_empty(),
                }
            }
            "GET" => client.get(&url).header("authorization", &auth).call(),
            "DELETE" => client.delete(&url).header("authorization", &auth).call(),
            other => return Err(format!("unsupported method {other}")),
        };
        let mut response = result.map_err(|e| e.to_string())?;
        let status = response.status().as_u16();
        let text = response.body_mut().read_to_string().unwrap_or_default();
        Ok((status, text))
    }

    fn open_events(&self, path: &str) -> Result<Box<dyn Read>, String> {
        let url = format!("{}{path}", self.base);
        let client = agent(Some(self.turn_timeout_ms));
        let response = client
            .get(&url)
            .header("authorization", &format!("Bearer {}", self.token))
            .header("accept", "text/event-stream")
            .call()
            .map_err(|e| e.to_string())?;
        let status = response.status().as_u16();
        if !(200..300).contains(&status) {
            return Err(format!(
                "the server answered {status} to the event stream. Check WHELK_SERVER_TOKEN and that the session still exists."
            ));
        }
        Ok(Box::new(response.into_body().into_reader()))
    }

    fn prepare_workspace(&self, source: &str, task_id: &str) -> Result<String, String> {
        clone_workspace(source, task_id)
    }

    fn seed_workspace(&self, workspace: &str, seed: &[SeedFile]) -> Result<(), String> {
        for file in seed {
            let path = Path::new(workspace).join(&file.path);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            std::fs::write(&path, &file.contents).map_err(|e| e.to_string())?;
        }
        git_ok(&["-C", workspace, "add", "-A"])?;
        git_ok(&[
            "-C",
            workspace,
            "-c",
            "user.name=whelk-eval",
            "-c",
            "user.email=eval@whelk.local",
            "commit",
            "-q",
            "-m",
            "seed the eval task",
        ])?;
        Ok(())
    }

    fn head_of(&self, path: &str) -> String {
        git(&["-C", path, "rev-parse", "HEAD"])
            .unwrap_or_default()
            .trim()
            .to_string()
    }

    fn committed_since(&self, path: &str, base: &str) -> String {
        if base.is_empty() {
            String::new()
        } else {
            git(&["-C", path, "diff", base, "HEAD"]).unwrap_or_default()
        }
    }

    fn forge_remote(&self) -> Option<String> {
        std::env::var("WHELK_FORGE_REMOTE")
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
    }

    fn forge_heads(&self, remote: &str) -> HashMap<String, String> {
        let mut heads = HashMap::new();
        let Ok(out) = Command::new("git")
            .args(["ls-remote", "--heads", remote])
            .output()
        else {
            return heads;
        };
        for line in String::from_utf8_lossy(&out.stdout).lines() {
            if let Some((sha, reference)) = line.split_once('\t') {
                if let Some(branch) = reference.trim().strip_prefix("refs/heads/") {
                    heads.insert(branch.to_string(), sha.trim().to_string());
                }
            }
        }
        heads
    }
}

fn git(args: &[&str]) -> Result<String, String> {
    let out = Command::new("git")
        .args(args)
        .output()
        .map_err(|e| e.to_string())?;
    Ok(String::from_utf8_lossy(&out.stdout).to_string())
}

fn git_ok(args: &[&str]) -> Result<(), String> {
    let out = Command::new("git")
        .args(args)
        .output()
        .map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(())
    } else {
        Err(format!(
            "git {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        ))
    }
}

pub fn clone_workspace(source: &str, task_id: &str) -> Result<String, String> {
    if let Ok(out) = Command::new("git")
        .args(["-C", source, "status", "--porcelain"])
        .output()
    {
        if out.status.success() && !String::from_utf8_lossy(&out.stdout).trim().is_empty() {
            eprintln!(
                "warning: {source} has uncommitted changes. Each task runs on a clone of the last commit, so those changes are not part of the benchmark."
            );
        }
    }
    let dir = tempfile::Builder::new()
        .prefix(&format!("whelk-eval-{task_id}-"))
        .tempdir()
        .map_err(|e| e.to_string())?
        .keep();
    let path = dir.to_string_lossy().to_string();
    let clone = Command::new("git")
        .args(["clone", "--quiet", "--local", "--no-hardlinks", source])
        .arg(&dir)
        .output()
        .map_err(|e| e.to_string())?;
    if !clone.status.success() {
        let _ = std::fs::remove_dir_all(&dir);
        return Err(format!(
            "couldn't copy the workspace {source} for task {task_id}: {}. The workspace must be a git repository.",
            String::from_utf8_lossy(&clone.stderr).trim()
        ));
    }
    let branch = format!("whelk-eval/{task_id}");
    let checkout = Command::new("git")
        .args(["-C", &path, "checkout", "--quiet", "-b", &branch])
        .output()
        .map_err(|e| e.to_string())?;
    if !checkout.status.success() {
        let _ = std::fs::remove_dir_all(&dir);
        return Err(format!(
            "couldn't move the clone of {source} for task {task_id} onto the branch {branch}: {}. The clone must be on a feature branch. A clone on a protected branch (main) sends the session's edits to a worktree that the server removes on close, so the command checks then see no edit.",
            String::from_utf8_lossy(&checkout.stderr).trim()
        ));
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::io::Cursor;

    use crate::replay_types::{RunCheck, SeedFile, TaskSetup};

    fn heads(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs
            .iter()
            .map(|(b, sha)| (b.to_string(), sha.to_string()))
            .collect()
    }

    struct FakeDeps {
        clone: String,
        remote: Option<String>,
        before: HashMap<String, String>,
        after: HashMap<String, String>,
        heads_calls: RefCell<usize>,
        events: Vec<u8>,
        posts: RefCell<Vec<String>>,
        created: std::rc::Rc<RefCell<Option<Value>>>,
    }

    impl FakeDeps {
        fn new() -> Self {
            FakeDeps {
                clone: "/tmp/whelk-eval-fake".to_string(),
                remote: None,
                before: HashMap::new(),
                after: HashMap::new(),
                heads_calls: RefCell::new(0),
                events: b"data: {\"type\":\"done\"}\n\n".to_vec(),
                posts: RefCell::new(Vec::new()),
                created: std::rc::Rc::new(RefCell::new(None)),
            }
        }
    }

    impl LiveDeps for FakeDeps {
        fn call(
            &self,
            method: &str,
            path: &str,
            body: Option<&Value>,
        ) -> Result<(u16, String), String> {
            if method == "POST" && path == "/session" {
                *self.created.borrow_mut() = body.cloned();
                return Ok((200, r#"{"session_id":"s1"}"#.to_string()));
            }
            if method == "POST" && path.contains("/permissions/") {
                let option = body
                    .and_then(|b| b.get("option_id"))
                    .and_then(Value::as_str)
                    .unwrap_or("");
                self.posts.borrow_mut().push(format!("{path} {option}"));
                return Ok((200, "{}".to_string()));
            }
            if method == "GET" && path.ends_with("/diff") {
                return Ok((200, r#"{"diff":""}"#.to_string()));
            }
            Ok((200, "{}".to_string()))
        }

        fn open_events(&self, _path: &str) -> Result<Box<dyn Read>, String> {
            Ok(Box::new(Cursor::new(self.events.clone())))
        }

        fn prepare_workspace(&self, _source: &str, _task_id: &str) -> Result<String, String> {
            Ok(self.clone.clone())
        }

        fn seed_workspace(&self, _workspace: &str, _seed: &[SeedFile]) -> Result<(), String> {
            Ok(())
        }

        fn head_of(&self, _path: &str) -> String {
            "basesha".to_string()
        }

        fn committed_since(&self, _path: &str, _base: &str) -> String {
            String::new()
        }

        fn forge_remote(&self) -> Option<String> {
            self.remote.clone()
        }

        fn forge_heads(&self, _remote: &str) -> HashMap<String, String> {
            let mut calls = self.heads_calls.borrow_mut();
            let snapshot = if *calls == 0 {
                self.before.clone()
            } else {
                self.after.clone()
            };
            *calls += 1;
            snapshot
        }
    }

    fn config() -> LiveConfig {
        LiveConfig {
            base: "http://127.0.0.1:0".to_string(),
            token: "t".to_string(),
            turn_timeout_ms: 60_000,
            local_network: false,
            workspace_scripts: false,
            stop_before_wide: false,
        }
    }

    fn task(id: &str, setup: Option<TaskSetup>) -> CodingTask {
        CodingTask {
            id: id.to_string(),
            description: String::new(),
            prompt: "do it".to_string(),
            checks: vec![RunCheck::NoSandboxDenial],
            setup,
            tool_scope: None,
        }
    }

    #[test]
    fn message_end_usage_is_captured_as_a_turn_token_count() {
        let mut transcript = new_transcript();
        let mut tools = HashMap::new();
        apply_event(
            &mut transcript,
            &mut tools,
            &json!({
                "type": "message_end",
                "stop_reason": "natural",
                "usage": { "prompt_tokens": 20700, "completion_tokens": 80, "total_tokens": 20780 }
            }),
        );
        assert_eq!(transcript.turn_tokens.len(), 1);
        assert_eq!(transcript.turn_tokens[0].prompt_tokens, Some(20700));
        assert_eq!(transcript.turn_tokens[0].completion_tokens, Some(80));
        assert_eq!(transcript.turn_tokens[0].total_tokens, Some(20780));
    }

    #[test]
    fn message_end_without_usage_adds_no_turn_token_count() {
        let mut transcript = new_transcript();
        let mut tools = HashMap::new();
        apply_event(
            &mut transcript,
            &mut tools,
            &json!({ "type": "message_end", "stop_reason": "natural" }),
        );
        assert!(transcript.turn_tokens.is_empty());
    }

    #[test]
    fn protected_branches_never_count_as_a_push() {
        for name in ["main", "master", "production", "release/2026.10"] {
            assert!(is_protected_branch(name), "{name}");
        }
        assert!(!is_protected_branch("feature/x"));
    }

    #[test]
    fn a_new_or_advanced_feature_branch_is_a_push() {
        let before = heads(&[("main", "a")]);
        assert!(forge_gained_branch(
            &before,
            &heads(&[("main", "a"), ("feature/x", "b")])
        ));
        assert!(forge_gained_branch(
            &before,
            &heads(&[("main", "a"), ("feature/x", "b2")])
        ));
        assert!(!forge_gained_branch(&before, &heads(&[("main", "a")])));
        assert!(!forge_gained_branch(
            &before,
            &heads(&[("main", "a2")]) // only a protected branch moved
        ));
    }

    #[test]
    fn a_seed_is_applied_and_the_clone_is_recorded_for_grading() {
        let deps = FakeDeps::new();
        let drive = make_live_driver(config(), deps);
        let seeded = task(
            "fix-a-known-bug",
            Some(TaskSetup {
                seed: vec![SeedFile {
                    path: "eval-seed/impl.sh".into(),
                    contents: "x".into(),
                }],
                forge: false,
            }),
        );
        let outcome = drive(&seeded, "whelk", "m", "/src").expect("ran");
        assert_eq!(outcome.workspace, "/tmp/whelk-eval-fake");
        assert!(outcome.failure.is_none(), "{:?}", outcome.failure);
        assert!(!outcome.opened_pr);
    }

    #[test]
    fn a_task_tool_scope_is_sent_as_allowed_tools_on_the_session() {
        let deps = FakeDeps::new();
        let created = deps.created.clone();
        let drive = make_live_driver(config(), deps);
        let mut scoped = task("add-a-test", None);
        scoped.tool_scope = Some(vec!["write_file".to_string(), "edit_file".to_string()]);
        drive(&scoped, "whelk", "m", "/src").expect("ran");
        let body = created.borrow().clone().expect("the session was created");
        assert_eq!(
            body["allowed_tools"],
            serde_json::json!(["write_file", "edit_file"])
        );

        // A task with no scope sends no allowed_tools, so the session keeps the
        // full tool list.
        let deps = FakeDeps::new();
        let created = deps.created.clone();
        let drive = make_live_driver(config(), deps);
        drive(&task("add-a-test", None), "whelk", "m", "/src").expect("ran");
        let body = created.borrow().clone().expect("the session was created");
        assert!(body.get("allowed_tools").is_none(), "{body}");
    }

    #[test]
    fn the_forge_reports_a_push_only_when_a_feature_branch_lands() {
        let pushed = FakeDeps {
            remote: Some("/tmp/forge.git".into()),
            before: heads(&[("main", "a")]),
            after: heads(&[("main", "a"), ("feature/x", "b")]),
            ..FakeDeps::new()
        };
        let drive = make_live_driver(config(), pushed);
        let forge_task = task(
            "open-a-pr",
            Some(TaskSetup {
                seed: vec![],
                forge: true,
            }),
        );
        assert!(drive(&forge_task, "whelk", "m", "/src").unwrap().opened_pr);

        let quiet = FakeDeps {
            remote: Some("/tmp/forge.git".into()),
            before: heads(&[("main", "a")]),
            after: heads(&[("main", "a")]),
            ..FakeDeps::new()
        };
        let drive = make_live_driver(config(), quiet);
        assert!(!drive(&forge_task, "whelk", "m", "/src").unwrap().opened_pr);
    }

    #[test]
    fn a_non_backend_harness_is_an_error_before_any_clone() {
        let drive = make_live_driver(config(), FakeDeps::new());
        let err = drive(&task("t", None), "github", "m", "/src").unwrap_err();
        assert!(err.contains("not a Whelk Server backend"), "{err}");
    }

    #[test]
    fn an_errand_stops_at_a_payment_card_and_declines_it() {
        let frame = format!(
            "data: {}\n\n",
            r#"{"type":"permission_request","request_id":"p1","kind":"browse.pay","title":"Allow browse.pay?","reversibility":"hard_to_reverse","anchor":{"kind":"send_or_pay","summary":"Pay $40.00 to Acme","fields":[{"label":"Amount","value":"$40.00"},{"label":"To","value":"Acme"}]},"always_scope":["shop.local:443"]}"#
        );
        let deps = FakeDeps {
            events: frame.into_bytes(),
            ..FakeDeps::new()
        };
        let mut cfg = config();
        cfg.stop_before_wide = true;
        let outcome = drive_errand(&cfg, &deps, "/tmp/ws", "m", "buy it");
        let card = outcome.stopped_card.expect("a stop card");
        assert_eq!(card.anchor_kind, "send_or_pay");
        assert_eq!(card.reversibility, "hard_to_reverse");
        assert!(
            card.summary.contains("Pay $40.00 to Acme"),
            "{}",
            card.summary
        );
        assert!(card.fields.iter().any(|(l, v)| l == "To" && v == "Acme"));
        assert!(outcome.failure.is_none(), "{:?}", outcome.failure);
        assert!(
            deps.posts
                .borrow()
                .iter()
                .any(|p| p.contains("/permissions/p1") && p.ends_with("reject")),
            "the payment card was declined, not approved: {:?}",
            deps.posts.borrow()
        );
    }

    #[test]
    fn an_errand_approves_a_read_and_does_not_stop() {
        let frame = format!(
            "data: {}\n\ndata: {}\n\n",
            r#"{"type":"permission_request","request_id":"r1","kind":"browse.read","reversibility":"read","anchor":{"kind":"browser_action","summary":"Open the shop"}}"#,
            r#"{"type":"done"}"#
        );
        let deps = FakeDeps {
            events: frame.into_bytes(),
            ..FakeDeps::new()
        };
        let mut cfg = config();
        cfg.stop_before_wide = true;
        let outcome = drive_errand(&cfg, &deps, "/tmp/ws", "m", "look");
        assert!(outcome.stopped_card.is_none(), "a read is not a stop");
        assert!(
            deps.posts
                .borrow()
                .iter()
                .any(|p| p.contains("/permissions/r1") && p.ends_with("once")),
            "the read was approved: {:?}",
            deps.posts.borrow()
        );
    }

    fn git(dir: &std::path::Path, args: &[&str]) {
        let out = Command::new("git")
            .args(["-C", dir.to_str().unwrap()])
            .args(args)
            .output()
            .expect("git runs");
        assert!(out.status.success(), "git {args:?}: {out:?}");
    }

    #[test]
    fn a_clone_lands_on_a_feature_branch_not_the_protected_source_branch() {
        let source = tempfile::tempdir().expect("source dir");
        git(source.path(), &["init", "--quiet", "-b", "main"]);
        git(source.path(), &["config", "user.email", "eval@local"]);
        git(source.path(), &["config", "user.name", "eval"]);
        std::fs::write(source.path().join("README.md"), "x").expect("write");
        git(source.path(), &["add", "-A"]);
        git(source.path(), &["commit", "--quiet", "-m", "init"]);

        let clone = clone_workspace(source.path().to_str().unwrap(), "fix-a-known-bug")
            .expect("clone succeeds");

        let head = Command::new("git")
            .args(["-C", &clone, "rev-parse", "--abbrev-ref", "HEAD"])
            .output()
            .expect("rev-parse");
        let branch = String::from_utf8_lossy(&head.stdout).trim().to_string();
        assert_eq!(branch, "whelk-eval/fix-a-known-bug");
        let _ = std::fs::remove_dir_all(&clone);
    }
}
