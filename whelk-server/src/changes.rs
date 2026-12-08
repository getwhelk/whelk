use std::path::Path;
use std::sync::Arc;

use hyper::StatusCode;
use serde_json::{json, Value};
use whelk_connectors::{Connector, ConnectorError, ConnectorRegistry, ConnectorTool};
use whelk_core::change_set::{parse_porcelain, ChangeSet};

use crate::session::{Session, ToolCall};

const MAX_PATCH_BYTES: usize = 512 * 1024;
const SAFE: [&str; 8] = [
    "-c",
    "core.hooksPath=/dev/null",
    "-c",
    "core.fsmonitor=false",
    "-c",
    "commit.gpgSign=false",
    "--literal-pathspecs",
    "--no-pager",
];

fn run_git(workspace: &Path, args: &[&str]) -> Result<std::process::Output, String> {
    let mut git = whelk_connectors::child_env::command("git");
    git.args(SAFE).args(args).current_dir(workspace);
    git.env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .map_err(|e| format!("Whelk Server could not run git ({e}). Install git on the server."))
}

fn git(workspace: &Path, args: &[&str]) -> Result<String, String> {
    let ran = run_git(workspace, args)?;
    let stderr = String::from_utf8_lossy(&ran.stderr);
    if ran.status.success() {
        Ok(String::from_utf8_lossy(&ran.stdout).into_owned())
    } else if stderr.contains("Please tell me who you are") {
        Err("git has no author for this workspace. Set user.name and user.email in its git config, then commit again.".to_string())
    } else {
        Err(format!("git {} failed: {}", args[0], stderr.trim()))
    }
}

fn checked(path: &str) -> Result<String, String> {
    let path = path.trim().trim_end_matches('/');
    let refused = path.is_empty()
        || path.starts_with('/')
        || path.contains('\0')
        || path.split('/').any(|part| part == ".." || part == ".git");
    if refused {
        return Err(format!(
            "\"{path}\" is not a path in the workspace. Name a file or a folder relative to the workspace root."
        ));
    }
    Ok(path.to_string())
}

pub fn change_set(workspace: &Path) -> ChangeSet {
    let status = if crate::checkpoint::is_git_repo(workspace) {
        git(
            workspace,
            &["status", "--porcelain=v1", "-z", "--untracked-files=all"],
        )
    } else {
        Err("The workspace is not a git repository, so it has no changes to list.".to_string())
    };
    let status = match status {
        Ok(status) => status,
        Err(why) => {
            return ChangeSet {
                reason: Some(why),
                ..Default::default()
            }
        }
    };
    let branch = git(workspace, &["symbolic-ref", "--short", "-q", "HEAD"]).ok();
    let origin = git(workspace, &["remote", "get-url", "origin"]).ok();
    ChangeSet {
        branch: branch.map(|b| b.trim().to_string()),
        repo: origin.and_then(|url| github_repo(url.trim())),
        files: parse_porcelain(&status),
        reason: None,
    }
}

fn github_repo(url: &str) -> Option<String> {
    let host = std::env::var("GH_HOST")
        .ok()
        .map(|h| h.trim().to_string())
        .filter(|h| !h.is_empty())
        .unwrap_or_else(|| "github.com".to_string());
    let rest = [
        format!("https://{host}/"),
        format!("ssh://git@{host}/"),
        format!("git@{host}:"),
    ]
    .iter()
    .find_map(|prefix| url.strip_prefix(prefix.as_str()).map(str::to_string))?;
    let repo = rest.trim_end_matches('/').trim_end_matches(".git");
    let parts: Vec<&str> = repo.split('/').collect();
    (parts.len() == 2 && parts.iter().all(|p| !p.is_empty())).then(|| repo.to_string())
}

fn capped(mut patch: String) -> String {
    if patch.len() > MAX_PATCH_BYTES {
        let end = (0..=MAX_PATCH_BYTES)
            .rev()
            .find(|i| patch.is_char_boundary(*i));
        patch.truncate(end.unwrap_or(0));
        patch.push_str("\n\\ The diff stops here, at 512 KiB.");
    }
    patch
}

const EMPTY_TREE: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";

fn has_head(workspace: &Path) -> bool {
    git(workspace, &["rev-parse", "--verify", "-q", "HEAD"]).is_ok()
}

fn patch_for(workspace: &Path, path: &str) -> Result<String, String> {
    let base = if has_head(workspace) {
        "HEAD"
    } else {
        EMPTY_TREE
    };
    let diff = ["diff", "--no-color", "--no-ext-diff"];
    let mut patch = git(workspace, &[&diff[..], &[base, "--", path]].concat())?;
    if patch.is_empty() && workspace.join(path).is_file() {
        let added = [&diff[..], &["--no-index", "--", "/dev/null", path]].concat();
        patch = String::from_utf8_lossy(&run_git(workspace, &added)?.stdout).into_owned();
    }
    Ok(patch)
}

pub fn file_diff(workspace: &Path, path: &str) -> Result<Value, String> {
    let path = checked(path)?;
    let patch = patch_for(workspace, &path)?;
    Ok(json!({ "path": path, "patch": capped(patch) }))
}

fn hunk_at(workspace: &Path, path: &str, index: u32) -> Result<whelk_core::diff::DiffHunk, String> {
    let patch = patch_for(workspace, path)?;
    whelk_core::diff::split_hunks(patch)
        .into_iter()
        .nth(index as usize)
        .ok_or_else(|| {
            format!(
                "That change is no longer in {path}. Refresh the diff, then accept or reject the hunk again."
            )
        })
}

fn git_apply(workspace: &Path, patch: &str, extra: &[&str]) -> Result<(), String> {
    use std::io::Write;
    use std::process::Stdio;
    let mut command = whelk_connectors::child_env::command("git");
    command
        .args(SAFE)
        .arg("apply")
        .args(extra)
        .arg("-")
        .current_dir(workspace)
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command
        .spawn()
        .map_err(|e| format!("Whelk Server could not run git ({e}). Install git on the server."))?;
    child
        .stdin
        .take()
        .ok_or_else(|| "git apply did not open its input.".to_string())?
        .write_all(patch.as_bytes())
        .map_err(|e| format!("Whelk Server could not send the patch to git ({e})."))?;
    let output = child
        .wait_with_output()
        .map_err(|e| format!("git apply did not finish ({e})."))?;
    if output.status.success() {
        Ok(())
    } else {
        Err(format!(
            "git could not apply the hunk: {}. The file changed since the diff. Refresh the diff, then try again.",
            String::from_utf8_lossy(&output.stderr).trim()
        ))
    }
}

pub fn list_refs(workspace: &Path) -> Result<Value, String> {
    if !crate::checkpoint::is_git_repo(workspace) {
        return Err("The workspace is not a git repository, so it has no branches.".to_string());
    }
    let current = git(workspace, &["symbolic-ref", "--short", "-q", "HEAD"])
        .ok()
        .map(|name| name.trim().to_string())
        .filter(|name| !name.is_empty());
    let here = std::fs::canonicalize(workspace).unwrap_or_else(|_| workspace.to_path_buf());

    let mut refs: Vec<Value> = Vec::new();
    let branches = git(workspace, &["branch", "--format=%(refname:short)"]).unwrap_or_default();
    for name in branches
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
    {
        refs.push(json!({
            "name": name,
            "kind": "branch",
            "current": current.as_deref() == Some(name),
        }));
    }

    let listing = git(workspace, &["worktree", "list", "--porcelain"]).unwrap_or_default();
    let mut path: Option<String> = None;
    for line in listing.lines() {
        if let Some(rest) = line.strip_prefix("worktree ") {
            path = Some(rest.to_string());
        } else if let Some(rest) = line.strip_prefix("branch ") {
            let name = rest
                .trim()
                .strip_prefix("refs/heads/")
                .unwrap_or(rest.trim())
                .to_string();
            if let Some(dir) = path.take() {
                let is_here = std::fs::canonicalize(&dir)
                    .map(|resolved| resolved == here)
                    .unwrap_or(false);
                if !is_here {
                    refs.push(json!({
                        "name": name,
                        "kind": "worktree",
                        "path": dir,
                        "current": false,
                    }));
                }
            }
        } else if line.is_empty() {
            path = None;
        }
    }
    Ok(json!({ "refs": refs }))
}

fn checked_branch(workspace: &Path, name: &str) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("Name the branch to switch to or create.".to_string());
    }
    if git(workspace, &["check-ref-format", "--branch", name]).is_err() {
        return Err(format!(
            "\"{name}\" is not a valid branch name. Use letters, digits, dash, slash and dot, and no leading dash."
        ));
    }
    Ok(name.to_string())
}

fn worktree_dir(workspace: &Path, name: &str) -> Result<std::path::PathBuf, String> {
    let safe: String = name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '.' {
                c
            } else {
                '-'
            }
        })
        .collect();
    let safe = safe.trim_matches('-');
    if safe.is_empty() {
        return Err("The worktree name has no usable characters.".to_string());
    }
    let parent = workspace
        .parent()
        .ok_or_else(|| "The workspace has no parent directory for a worktree.".to_string())?;
    let base = workspace
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("workspace");
    Ok(parent.join(format!("{base}-worktrees")).join(safe))
}

/// When `base` is a git repository on a protected branch, make the session its
/// own worktree on `branch_name` and return the worktree path. The person's
/// checkout stays where it is, so no edit lands on main (WHK-1621). Returns
/// None when the base is not a repository or is already on a feature branch.
pub fn start_worktree_if_protected(base: &Path, branch_name: &str) -> Option<String> {
    let branch = change_set(base).branch?;
    if !whelk_connectors::forge::is_protected(&branch) {
        return None;
    }
    let dir = worktree_dir(base, branch_name).ok()?;
    let dir_text = dir.to_str()?.to_string();
    if dir.exists() {
        return Some(dir_text);
    }
    git(base, &["worktree", "add", &dir_text, "-b", branch_name]).ok()?;
    Some(dir_text)
}

/// Remove a session's worktree when it holds no work: no commit beyond the
/// branch point and a clean tree. A worktree that holds real work stays.
pub fn remove_worktree_if_unused(base: &Path, worktree: &Path) {
    let clean = git(worktree, &["status", "--porcelain"])
        .map(|out| out.trim().is_empty())
        .unwrap_or(false);
    let base_branch = change_set(base)
        .branch
        .unwrap_or_else(|| "main".to_string());
    let no_commits = git(
        worktree,
        &["rev-list", "--count", &format!("{base_branch}..HEAD")],
    )
    .map(|out| out.trim() == "0")
    .unwrap_or(false);
    if clean && no_commits {
        let _ = git(
            base,
            &["worktree", "remove", "--force", &worktree.to_string_lossy()],
        );
    }
}

pub struct ChangesConnector;

impl ChangesConnector {
    fn stage(workspace: &Path, args: &Value) -> Result<String, String> {
        let path = checked(args["path"].as_str().unwrap_or(""))?;
        git(workspace, &["add", "-A", "--", &path])?;
        Ok(format!("Staged {path}."))
    }

    fn unstage(workspace: &Path, args: &Value) -> Result<String, String> {
        let path = checked(args["path"].as_str().unwrap_or(""))?;
        if has_head(workspace) {
            git(workspace, &["restore", "--staged", "--", &path])?;
        } else {
            git(workspace, &["rm", "-r", "-q", "--cached", "--", &path])?;
        }
        Ok(format!("Unstaged {path}."))
    }

    fn accept_hunk(workspace: &Path, args: &Value) -> Result<String, String> {
        let path = checked(args["path"].as_str().unwrap_or(""))?;
        let index = args["hunk"].as_u64().unwrap_or(0) as u32;
        let hunk = hunk_at(workspace, &path, index)?;
        git_apply(workspace, &hunk.patch, &["--cached"])?;
        Ok(format!("Accepted a hunk in {path} ({}).", hunk.header))
    }

    fn reject_hunk(workspace: &Path, args: &Value) -> Result<String, String> {
        let path = checked(args["path"].as_str().unwrap_or(""))?;
        let index = args["hunk"].as_u64().unwrap_or(0) as u32;
        let hunk = hunk_at(workspace, &path, index)?;
        git_apply(workspace, &hunk.patch, &["--reverse"])?;
        Ok(format!("Reverted a hunk in {path} ({}).", hunk.header))
    }

    fn switch_ref(workspace: &Path, args: &Value) -> Result<String, String> {
        let name = checked_branch(workspace, args["ref"].as_str().unwrap_or(""))?;
        git(workspace, &["switch", &name])?;
        Ok(format!("Switched to {name}."))
    }

    fn create_ref(workspace: &Path, args: &Value) -> Result<String, String> {
        let name = checked_branch(workspace, args["name"].as_str().unwrap_or(""))?;
        if args["worktree"].as_bool().unwrap_or(false) {
            let dir = worktree_dir(workspace, &name)?;
            let dir = dir
                .to_str()
                .ok_or_else(|| "The worktree path is not valid text.".to_string())?;
            git(workspace, &["worktree", "add", dir, "-b", &name])?;
            Ok(format!("Created a worktree at {dir} on branch {name}."))
        } else {
            git(workspace, &["switch", "-c", &name])?;
            Ok(format!("Created and switched to branch {name}."))
        }
    }

    fn init(workspace: &Path) -> Result<String, String> {
        if crate::checkpoint::is_git_repo(workspace) {
            return Ok("This workspace is already a git repository.".to_string());
        }
        git(workspace, &["init", "-b", "main"])?;
        Ok("Started a git repository on the branch main.".to_string())
    }

    fn commit(workspace: &Path, args: &Value) -> Result<String, String> {
        let message = args["message"].as_str().unwrap_or("").trim();
        if message.is_empty() {
            return Err("The commit has no message. Write one, then commit.".to_string());
        }
        if git(workspace, &["diff", "--cached", "--quiet"]).is_ok() {
            return Err("Nothing is staged. Stage a file or a folder, then commit.".to_string());
        }
        git(workspace, &["commit", "--no-verify", "-q", "-m", message])?;
        Ok(git(workspace, &["log", "-1", "--format=Committed %h: %s"])?
            .trim()
            .to_string())
    }
}

impl Connector for ChangesConnector {
    fn id(&self) -> &str {
        "changes"
    }

    fn badged(&self) -> bool {
        false
    }

    fn tools(&self) -> Vec<ConnectorTool> {
        let single = |name: &str, description: &str, key: &str| ConnectorTool {
            name: name.to_string(),
            description: description.to_string(),
            parameters_schema: json!({ "type": "object", "properties": { key: { "type": "string" } }, "required": [key] }),
            requires_permission: true,
            reaches_third_party: false,
            cost_micros: None,
        };
        let hunk = |name: &str, description: &str| ConnectorTool {
            name: name.to_string(),
            description: description.to_string(),
            parameters_schema: json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "hunk": { "type": "integer" }
                },
                "required": ["path", "hunk"]
            }),
            requires_permission: true,
            reaches_third_party: false,
            cost_micros: None,
        };
        vec![
            single(
                "stage",
                "Stage a file or a folder of the workspace.",
                "path",
            ),
            single(
                "unstage",
                "Unstage a file or a folder of the workspace.",
                "path",
            ),
            single(
                "commit",
                "Commit what is staged, with a message.",
                "message",
            ),
            hunk(
                "accept_hunk",
                "Stage one hunk of a file by its position in the file diff.",
            ),
            hunk(
                "reject_hunk",
                "Revert one hunk of a file in the workspace by its position in the file diff.",
            ),
            single(
                "switch_ref",
                "Switch the workspace checkout to an existing branch.",
                "ref",
            ),
            ConnectorTool {
                name: "create_ref".to_string(),
                description: "Create a branch from a name, or a worktree on a new branch."
                    .to_string(),
                parameters_schema: json!({
                    "type": "object",
                    "properties": {
                        "name": { "type": "string" },
                        "worktree": { "type": "boolean" }
                    },
                    "required": ["name"]
                }),
                requires_permission: true,
                reaches_third_party: false,
                cost_micros: None,
            },
        ]
    }

    fn call(&self, tool: &str, _args: &Value) -> Result<String, ConnectorError> {
        Err(ConnectorError::Failed(format!(
            "changes.{tool} runs in a session's workspace, and this call had none."
        )))
    }

    fn call_in(
        &self,
        tool: &str,
        args: &Value,
        workspace: &Path,
    ) -> Result<String, ConnectorError> {
        let result = match tool {
            "stage" => Self::stage(workspace, args),
            "unstage" => Self::unstage(workspace, args),
            "commit" => Self::commit(workspace, args),
            "accept_hunk" => Self::accept_hunk(workspace, args),
            "reject_hunk" => Self::reject_hunk(workspace, args),
            "switch_ref" => Self::switch_ref(workspace, args),
            "create_ref" => Self::create_ref(workspace, args),
            "init" => Self::init(workspace),
            other => return Err(ConnectorError::UnknownTool(format!("changes.{other}"))),
        };
        result.map_err(ConnectorError::Failed)
    }

    fn egress(&self) -> whelk_connectors::egress_guard::HostPolicy {
        whelk_connectors::egress_guard::HostPolicy::NoHost
    }
}

fn refusal(status: StatusCode, why: impl Into<String>) -> (StatusCode, Value) {
    (status, json!({ "error": why.into() }))
}

fn registry_for(session: &Session, with_github: bool) -> Result<Arc<ConnectorRegistry>, String> {
    let mut registry = session.connector_registry();
    registry
        .register(Arc::new(ChangesConnector))
        .map_err(|e| e.to_string())?;
    if with_github && !registry.owns("github.create_pr") {
        registry
            .register(Arc::new(whelk_connectors::GhConnector::new()))
            .map_err(|e| e.to_string())?;
    }
    Ok(Arc::new(registry))
}

async fn write(
    session: &Arc<Session>,
    tool: &str,
    args: Value,
) -> Result<String, (StatusCode, Value)> {
    if session.turn_active() {
        return Err(refusal(
            StatusCode::CONFLICT,
            "The agent is working in this workspace. Wait for its turn to end, then try again.",
        ));
    }
    let registry = registry_for(session, tool.starts_with("github."))
        .map_err(|why| refusal(StatusCode::INTERNAL_SERVER_ERROR, why))?;
    let call = ToolCall {
        id: format!("{}-changes-{}", session.id, session.next_assistant_id()),
        name: tool.to_string(),
        arguments: args.to_string(),
    };
    let session = session.clone();
    tokio::spawn(async move {
        crate::model::run_outside_turn(&session, &call, None, &registry, None, None).await
    })
    .await
    .unwrap_or_else(|join| Err(format!("the {tool} call stopped: {join}")))
    .map_err(|why| refusal(StatusCode::UNPROCESSABLE_ENTITY, why))
}

fn answer(session: &Session) -> (StatusCode, Value) {
    (
        StatusCode::OK,
        serde_json::to_value(change_set(&session.workspace_root())).unwrap_or_default(),
    )
}

pub async fn stage(session: &Arc<Session>, body: &Value, staged: bool) -> (StatusCode, Value) {
    let Some(path) = body.get("path").and_then(Value::as_str) else {
        return refusal(
            StatusCode::BAD_REQUEST,
            "`path` is required: the file or folder to stage or unstage.",
        );
    };
    let tool = format!("changes.{}", if staged { "stage" } else { "unstage" });
    match write(session, &tool, json!({ "path": path })).await {
        Ok(_) => answer(session),
        Err(refused) => refused,
    }
}

pub async fn commit(session: &Arc<Session>, body: &Value) -> (StatusCode, Value) {
    let message = body.get("message").and_then(Value::as_str).unwrap_or("");
    match write(session, "changes.commit", json!({ "message": message })).await {
        Ok(_) => answer(session),
        Err(refused) => refused,
    }
}

pub async fn init(session: &Arc<Session>, _body: &Value) -> (StatusCode, Value) {
    match write(session, "changes.init", json!({})).await {
        Ok(_) => answer(session),
        Err(refused) => refused,
    }
}

fn hunk_request(body: &Value) -> Result<(String, u32), (StatusCode, Value)> {
    let path = body.get("path").and_then(Value::as_str).ok_or_else(|| {
        refusal(
            StatusCode::BAD_REQUEST,
            "`path` is required: the file whose hunk to accept or reject.",
        )
    })?;
    let hunk = body
        .get("hunk")
        .and_then(|value| {
            value
                .as_u64()
                .or_else(|| value.as_str().and_then(|text| text.parse().ok()))
        })
        .ok_or_else(|| {
            refusal(
                StatusCode::BAD_REQUEST,
                "`hunk` is required: the position of the hunk in the file diff.",
            )
        })?;
    Ok((path.to_string(), hunk as u32))
}

pub async fn accept_hunk(session: &Arc<Session>, body: &Value) -> (StatusCode, Value) {
    let (path, hunk) = match hunk_request(body) {
        Ok(parts) => parts,
        Err(refused) => return refused,
    };
    match write(
        session,
        "changes.accept_hunk",
        json!({ "path": path, "hunk": hunk }),
    )
    .await
    {
        Ok(_) => answer(session),
        Err(refused) => refused,
    }
}

pub async fn reject_hunk(session: &Arc<Session>, body: &Value) -> (StatusCode, Value) {
    let (path, hunk) = match hunk_request(body) {
        Ok(parts) => parts,
        Err(refused) => return refused,
    };
    let header = hunk_at(&session.workspace_root(), &path, hunk)
        .map(|hunk| hunk.header)
        .unwrap_or_default();
    match write(
        session,
        "changes.reject_hunk",
        json!({ "path": path, "hunk": hunk }),
    )
    .await
    {
        Ok(_) => {
            session.emit(whelk_core::event::SessionEvent::HunkReverted(
                whelk_core::event::HunkReverted {
                    path: path.clone(),
                    header: header.clone(),
                },
            ));
            session.push_user(format!(
                "The person reviewed the changes and reverted a hunk in {path} ({header}). That edit is no longer in the workspace. Do not restore it unless the person asks."
            ));
            answer(session)
        }
        Err(refused) => refused,
    }
}

pub async fn switch_ref(session: &Arc<Session>, body: &Value) -> (StatusCode, Value) {
    let Some(name) = body.get("ref").and_then(Value::as_str) else {
        return refusal(
            StatusCode::BAD_REQUEST,
            "`ref` is required: the branch to switch to.",
        );
    };
    match write(session, "changes.switch_ref", json!({ "ref": name })).await {
        Ok(_) => answer(session),
        Err(refused) => refused,
    }
}

pub async fn create_ref(session: &Arc<Session>, body: &Value) -> (StatusCode, Value) {
    let Some(name) = body.get("name").and_then(Value::as_str) else {
        return refusal(
            StatusCode::BAD_REQUEST,
            "`name` is required: the branch or worktree to create.",
        );
    };
    let worktree = body
        .get("worktree")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    match write(
        session,
        "changes.create_ref",
        json!({ "name": name, "worktree": worktree }),
    )
    .await
    {
        Ok(_) => answer(session),
        Err(refused) => refused,
    }
}

pub async fn update(session: &Arc<Session>, _body: &Value) -> (StatusCode, Value) {
    let workspace = session.workspace_root();
    tokio::task::spawn_blocking(move || update_workspace(&workspace))
        .await
        .unwrap_or_else(|_| {
            refusal(
                StatusCode::INTERNAL_SERVER_ERROR,
                "The update stopped before it finished. Try it again.",
            )
        })
}

/// Fetch from the upstream and bring the branch current, on the server, outside
/// the sandbox (tenet 3). The upstream is the branch's tracking branch, or the
/// remote's default branch for a fresh feature branch. A rebase conflict is
/// reported, not resolved (the person clears it).
fn update_workspace(workspace: &Path) -> (StatusCode, Value) {
    use whelk_connectors::git_update::UpdateOutcome;
    let outcome = whelk_connectors::git_update::update(workspace, |args| git(workspace, args));
    let said = outcome.said();
    match outcome {
        UpdateOutcome::Updated { .. } => (StatusCode::OK, json!({ "updated": true, "said": said })),
        UpdateOutcome::AlreadyCurrent { .. } => {
            (StatusCode::OK, json!({ "updated": false, "said": said }))
        }
        UpdateOutcome::Conflict { .. } => refusal(StatusCode::CONFLICT, said),
        UpdateOutcome::NoCommit
        | UpdateOutcome::Rewritten(_)
        | UpdateOutcome::FetchFailed(_)
        | UpdateOutcome::NoUpstream => refusal(StatusCode::UNPROCESSABLE_ENTITY, said),
    }
}

pub async fn open_pr(session: &Arc<Session>, body: &Value) -> (StatusCode, Value) {
    let workspace = session.workspace_root();
    let set = change_set(&workspace);
    let Some(branch) = set.branch else {
        return refusal(
            StatusCode::UNPROCESSABLE_ENTITY,
            "The workspace is on no branch. Check out a branch, then open the change.",
        );
    };
    if whelk_connectors::forge::is_protected(&branch) {
        return refusal(
            StatusCode::UNPROCESSABLE_ENTITY,
            "That branch is protected. A Work session pushes a feature branch, not main.",
        );
    }
    // The operator's own forge wins when it is set (WHELK_FORGE_REMOTE): push
    // the feature branch to it through the server, outside the sandbox, then
    // the person opens a change for it. GitHub is the fallback.
    if std::env::var("WHELK_FORGE_REMOTE")
        .map(|value| !value.trim().is_empty())
        .unwrap_or(false)
    {
        return match write(session, "forge.push", json!({ "branch": branch })).await {
            Ok(_) => (
                StatusCode::OK,
                json!({
                    "pr": format!("Pushed {branch} to the forge. Open a change for it."),
                    "pushed": branch,
                    "remote": "forge",
                }),
            ),
            Err(refused) => refused,
        };
    }
    let named = body.get("repo").and_then(Value::as_str).map(str::to_string);
    let Some(repo) = named.or(set.repo) else {
        return refusal(
            StatusCode::UNPROCESSABLE_ENTITY,
            "The workspace's origin is not on GitHub. Send `repo` as owner/name.",
        );
    };
    let Ok(log) = git(&workspace, &["log", "-1", "--format=%s%x00%b"]) else {
        return refusal(
            StatusCode::UNPROCESSABLE_ENTITY,
            "The branch has no commit. Commit, then open the pull request.",
        );
    };
    let (title, text) = log.split_once('\0').unwrap_or((log.as_str(), ""));
    let text = Some(text.trim()).filter(|t| !t.is_empty()).unwrap_or(title);
    let push = json!({ "repo": repo, "branch": branch });
    if let Err(refused) = write(session, "github.push", push).await {
        return refused;
    }
    let mut args = json!({ "repo": repo, "title": title.trim(), "body": text, "head": branch });
    if let Some(base) = body.get("base").and_then(Value::as_str) {
        args["base"] = json!(base);
    }
    match write(session, "github.create_pr", args).await {
        Ok(said) => (StatusCode::OK, json!({ "pr": said.trim() })),
        Err(refused) => refused,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::{PermissionReply, SessionStore};
    use whelk_core::event::SessionEvent;

    fn repo(name: &str) -> std::path::PathBuf {
        let root = std::env::temp_dir().join(format!(
            "whelk-changes-{name}-{}-{:?}",
            std::process::id(),
            std::time::SystemTime::now()
        ));
        std::fs::create_dir_all(&root).unwrap();
        for args in [
            &["init", "-q", "-b", "feature/changes"][..],
            &["config", "user.name", "Whelk Test"],
            &["config", "user.email", "test@example.invalid"],
            &["remote", "add", "origin", "git@github.com:owner/name.git"],
        ] {
            git(&root, args).unwrap();
        }
        root
    }

    fn session(dir: &Path) -> Arc<Session> {
        let (session, _rx) = SessionStore::new().create(
            dir.display().to_string(),
            "http://127.0.0.1:1".to_string(),
            None,
            "m".to_string(),
            None,
        );
        session
    }

    fn file(set: &Value, path: &str) -> Value {
        let files = set["files"].as_array().unwrap();
        files
            .iter()
            .find(|f| f["path"] == path)
            .cloned()
            .unwrap_or_default()
    }

    #[test]
    fn update_brings_a_stale_branch_current_and_reports_already_current() {
        let root = std::env::temp_dir().join(format!(
            "whelk-update-{}-{:?}",
            std::process::id(),
            std::time::SystemTime::now()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let bare = root.join("remote.git");
        let a = root.join("a");
        let b = root.join("b");
        let setup = |dir: &Path| {
            git(dir, &["config", "user.email", "t@t"]).unwrap();
            git(dir, &["config", "user.name", "t"]).unwrap();
        };

        git(&root, &["init", "-q", "--bare", bare.to_str().unwrap()]).unwrap();
        git(&bare, &["symbolic-ref", "HEAD", "refs/heads/main"]).unwrap();

        git(
            &root,
            &["clone", "-q", bare.to_str().unwrap(), a.to_str().unwrap()],
        )
        .unwrap();
        setup(&a);
        git(&a, &["symbolic-ref", "HEAD", "refs/heads/main"]).unwrap();
        std::fs::write(a.join("x.txt"), "one\n").unwrap();
        git(&a, &["add", "-A"]).unwrap();
        git(&a, &["commit", "-qm", "one"]).unwrap();
        git(&a, &["push", "-q", "-u", "origin", "main"]).unwrap();

        git(
            &root,
            &["clone", "-q", bare.to_str().unwrap(), b.to_str().unwrap()],
        )
        .unwrap();
        setup(&b);

        std::fs::write(a.join("x.txt"), "two\n").unwrap();
        git(&a, &["commit", "-aqm", "two"]).unwrap();
        git(&a, &["push", "-q", "origin", "main"]).unwrap();

        let (status, body) = update_workspace(&b);
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(
            body["updated"], true,
            "a stale branch is brought current: {body}"
        );
        assert_eq!(
            std::fs::read_to_string(b.join("x.txt")).unwrap(),
            "two\n",
            "the workspace has the upstream commit"
        );

        let (status, body) = update_workspace(&b);
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["updated"], false, "a current branch says so: {body}");

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn init_turns_a_plain_folder_into_a_repository() {
        let root = std::env::temp_dir().join(format!(
            "whelk-init-{}-{:?}",
            std::process::id(),
            std::time::SystemTime::now()
        ));
        std::fs::create_dir_all(&root).unwrap();

        let before = change_set(&root);
        assert!(
            before.branch.is_none() && before.reason.is_some(),
            "a plain folder is not a repo: {before:?}"
        );

        ChangesConnector::init(&root).expect("init makes a repo");
        let after = change_set(&root);
        assert_eq!(after.reason, None, "it is a repo now: {after:?}");
        assert_eq!(after.branch.as_deref(), Some("main"));

        assert!(
            ChangesConnector::init(&root).unwrap().contains("already"),
            "a second init is a no-op with a clear word"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn remove_worktree_if_unused_keeps_a_worktree_that_holds_work() {
        let root = std::env::temp_dir().join(format!(
            "whelk-wt-{}-{:?}",
            std::process::id(),
            std::time::SystemTime::now()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let base = root.join("base");
        std::fs::create_dir_all(&base).unwrap();
        for args in [
            &["init", "-q", "-b", "main"][..],
            &["config", "user.name", "t"],
            &["config", "user.email", "t@t"],
        ] {
            git(&base, args).unwrap();
        }
        std::fs::write(base.join("x.txt"), "one\n").unwrap();
        git(&base, &["add", "-A"]).unwrap();
        git(&base, &["commit", "-qm", "one"]).unwrap();

        let add_wt = |name: &str| -> std::path::PathBuf {
            let dir = root.join(name);
            git(
                &base,
                &["worktree", "add", "-q", dir.to_str().unwrap(), "-b", name],
            )
            .unwrap();
            dir
        };

        let dirty = add_wt("dirty");
        std::fs::write(dirty.join("new.txt"), "edit\n").unwrap();
        remove_worktree_if_unused(&base, &dirty);
        assert!(
            dirty.exists(),
            "a worktree with an uncommitted change holds work and stays"
        );

        let committed = add_wt("committed");
        std::fs::write(committed.join("y.txt"), "two\n").unwrap();
        git(&committed, &["add", "-A"]).unwrap();
        git(&committed, &["commit", "-qm", "two"]).unwrap();
        remove_worktree_if_unused(&base, &committed);
        assert!(
            committed.exists(),
            "a worktree with a commit beyond the branch point stays"
        );

        let empty = add_wt("empty");
        remove_worktree_if_unused(&base, &empty);
        assert!(
            !empty.exists(),
            "a clean worktree with no commit beyond the branch point is removed"
        );

        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn open_pr_refuses_a_protected_branch() {
        let dir = repo("protected");
        git(&dir, &["symbolic-ref", "HEAD", "refs/heads/main"]).unwrap();
        let session = session(&dir);

        let (status, refused) = open_pr(&session, &json!({})).await;
        assert_eq!(
            status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "a Work session never pushes main: {refused}"
        );
        assert!(
            refused["error"]
                .as_str()
                .unwrap_or_default()
                .contains("protected"),
            "the refusal names the protected branch: {refused}"
        );
    }

    #[tokio::test]
    async fn a_pathspec_with_glob_characters_stages_only_the_file_it_names() {
        let dir = repo("literal");
        std::fs::write(dir.join("we*rd [1].txt"), "one\n").unwrap();
        std::fs::write(dir.join("weXrd 1.txt"), "two\n").unwrap();
        let session = session(&dir);

        let (status, set) = stage(&session, &json!({ "path": "we*rd [1].txt" }), true).await;
        assert_eq!(status, StatusCode::OK, "{set}");
        assert_eq!(set["branch"], "feature/changes");
        assert_eq!(set["repo"], "owner/name");
        assert_eq!(file(&set, "we*rd [1].txt")["staged"], true);
        assert_eq!(file(&set, "weXrd 1.txt")["staged"], false);

        let diff = file_diff(&dir, "weXrd 1.txt").unwrap();
        assert!(diff["patch"].as_str().unwrap().contains("+two"), "{diff}");
        let diff = file_diff(&dir, "we*rd [1].txt").unwrap();
        assert!(diff["patch"].as_str().unwrap().contains("+one"), "{diff}");

        let (status, set) = stage(&session, &json!({ "path": "we*rd [1].txt" }), false).await;
        assert_eq!(status, StatusCode::OK, "{set}");
        assert_eq!(file(&set, "we*rd [1].txt")["staged"], false);
        for path in ["../etc", "/etc/passwd", ".git/config", ""] {
            let (status, refused) = stage(&session, &json!({ "path": path }), true).await;
            assert_eq!(
                status,
                StatusCode::UNPROCESSABLE_ENTITY,
                "{path}: {refused}"
            );
        }
    }

    #[tokio::test]
    async fn a_folder_stages_and_commits_and_the_record_holds_each_write() {
        let dir = repo("folder");
        std::fs::create_dir_all(dir.join("src/ui")).unwrap();
        std::fs::write(dir.join("src/ui/a.rs"), "a\n").unwrap();
        std::fs::write(dir.join("src/b.rs"), "b\n").unwrap();
        std::fs::write(dir.join("top.txt"), "t\n").unwrap();
        let session = session(&dir);
        let (_, refused) = commit(&session, &json!({ "message": "Nothing" })).await;
        assert!(
            refused["error"]
                .as_str()
                .unwrap()
                .contains("Nothing is staged"),
            "{refused}"
        );

        let (status, _) = stage(&session, &json!({ "path": "src" }), true).await;
        assert_eq!(status, StatusCode::OK);
        let (status, set) = commit(&session, &json!({ "message": "Add the sources" })).await;
        assert_eq!(status, StatusCode::OK, "{set}");
        let files = set["files"].as_array().unwrap();
        assert_eq!(files.len(), 1, "{set}");
        assert_eq!(files[0]["path"], "top.txt");
        assert_eq!(
            git(&dir, &["log", "-1", "--format=%s"]).unwrap().trim(),
            "Add the sources"
        );

        let names: Vec<String> = session
            .log_since(0)
            .into_iter()
            .filter_map(|logged| match logged.event {
                SessionEvent::ToolCallStart(start) => Some(start.name),
                _ => None,
            })
            .collect();
        assert_eq!(names, ["changes.commit", "changes.stage", "changes.commit"]);
    }

    #[tokio::test]
    async fn accept_stages_one_hunk_and_reject_reverts_another_and_notes_it_for_the_agent() {
        let dir = repo("hunks");
        let lines: Vec<String> = (1..=20).map(|n| format!("line {n}")).collect();
        std::fs::write(dir.join("f.txt"), lines.join("\n") + "\n").unwrap();
        git(&dir, &["add", "f.txt"]).unwrap();
        git(&dir, &["commit", "-q", "-m", "base"]).unwrap();
        let mut edited = lines.clone();
        edited[0] = "line ONE".to_string();
        edited[19] = "line TWENTY".to_string();
        std::fs::write(dir.join("f.txt"), edited.join("\n") + "\n").unwrap();
        let session = session(&dir);

        let two = file_diff(&dir, "f.txt").unwrap();
        let hunks = whelk_core::diff::split_hunks(two["patch"].as_str().unwrap().to_string());
        assert_eq!(hunks.len(), 2, "the two edits are far apart, so two hunks");

        let (status, set) = accept_hunk(&session, &json!({ "path": "f.txt", "hunk": 0 })).await;
        assert_eq!(status, StatusCode::OK, "{set}");
        assert_eq!(file(&set, "f.txt")["staged"], true);
        let staged = git(&dir, &["diff", "--cached", "--", "f.txt"]).unwrap();
        assert!(
            staged.contains("+line ONE"),
            "the first hunk is staged: {staged}"
        );
        assert!(!staged.contains("TWENTY"), "only the first hunk is staged");

        let (status, set) = reject_hunk(&session, &json!({ "path": "f.txt", "hunk": 1 })).await;
        assert_eq!(status, StatusCode::OK, "{set}");
        let worktree = std::fs::read_to_string(dir.join("f.txt")).unwrap();
        assert!(
            worktree.contains("line 20") && !worktree.contains("TWENTY"),
            "the second hunk is reverted in the workspace: {worktree}"
        );
        assert!(worktree.contains("line ONE"), "the first edit still stands");

        let reverts: Vec<_> = session
            .log_since(0)
            .into_iter()
            .filter_map(|logged| match logged.event {
                SessionEvent::HunkReverted(reverted) => Some(reverted),
                _ => None,
            })
            .collect();
        assert_eq!(reverts.len(), 1, "the reject emits one hunk_reverted event");
        assert_eq!(reverts[0].path, "f.txt");
        assert!(
            reverts[0].header.starts_with("@@"),
            "the event names the hunk"
        );

        let note = session
            .messages_for("system".to_string(), false)
            .into_iter()
            .any(|message| {
                message["role"] == "user"
                    && message["content"]
                        .as_str()
                        .unwrap_or_default()
                        .contains("reverted a hunk in f.txt")
            });
        assert!(note, "the agent reads the revert on its next turn");

        let gone = reject_hunk(&session, &json!({ "path": "f.txt", "hunk": 9 })).await;
        assert_eq!(gone.0, StatusCode::UNPROCESSABLE_ENTITY, "{:?}", gone.1);
    }

    #[tokio::test]
    async fn refs_list_and_switch_and_create_a_branch_and_a_worktree() {
        let dir = repo("refs");
        std::fs::write(dir.join("a.txt"), "a\n").unwrap();
        git(&dir, &["add", "a.txt"]).unwrap();
        git(&dir, &["commit", "-q", "-m", "base"]).unwrap();
        let session = session(&dir);

        let refs = list_refs(&dir).unwrap();
        let names: Vec<&str> = refs["refs"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["name"].as_str().unwrap())
            .collect();
        assert!(names.contains(&"feature/changes"), "{refs}");
        let current = refs["refs"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["current"] == true)
            .unwrap();
        assert_eq!(current["name"], "feature/changes");

        let (status, set) = create_ref(&session, &json!({ "name": "feature/two" })).await;
        assert_eq!(status, StatusCode::OK, "{set}");
        assert_eq!(
            set["branch"], "feature/two",
            "the create switched the branch"
        );

        let (status, set) = switch_ref(&session, &json!({ "ref": "feature/changes" })).await;
        assert_eq!(status, StatusCode::OK, "{set}");
        assert_eq!(set["branch"], "feature/changes");

        let (status, set) =
            create_ref(&session, &json!({ "name": "side", "worktree": true })).await;
        assert_eq!(status, StatusCode::OK, "{set}");
        assert_eq!(
            set["branch"], "feature/changes",
            "a worktree does not move HEAD"
        );
        let refs = list_refs(&dir).unwrap();
        let worktree = refs["refs"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["kind"] == "worktree")
            .expect("the new worktree is listed");
        assert_eq!(worktree["name"], "side");
        assert!(worktree["path"].as_str().unwrap().contains("side"));

        let (status, refused) = switch_ref(&session, &json!({ "ref": "no such branch" })).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{refused}");

        std::fs::remove_dir_all(dir.parent().unwrap().join(format!(
            "{}-worktrees",
            dir.file_name().unwrap().to_str().unwrap()
        )))
        .ok();
    }

    #[tokio::test]
    async fn a_write_the_person_declines_on_the_ladder_changes_nothing() {
        let dir = repo("declined");
        std::fs::write(dir.join("a.txt"), "a\n").unwrap();
        let session = session(&dir);
        session.set_policy(crate::approval::ApprovalPolicy::EveryAction);
        let (_, mut events) = session.subscribe(None);
        let answering = tokio::spawn({
            let session = session.clone();
            async move {
                while let Some(logged) = events.recv().await {
                    if let SessionEvent::PermissionRequest(request) = logged.event {
                        session.resolve_permission(&request.request_id.0, PermissionReply::Reject);
                        return true;
                    }
                }
                false
            }
        });

        let (status, refused) = stage(&session, &json!({ "path": "a.txt" }), true).await;
        assert!(answering.await.unwrap(), "the ladder parked the write");
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{refused}");
        assert!(
            refused["error"].as_str().unwrap().contains("declined"),
            "{refused}"
        );
        assert_eq!(
            file(&serde_json::to_value(change_set(&dir)).unwrap(), "a.txt")["staged"],
            false
        );
    }
}
