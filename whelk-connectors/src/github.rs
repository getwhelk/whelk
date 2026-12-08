use std::path::Path;

use crate::egress_proxy;
use crate::{Connector, ConnectorError, ConnectorTool};

pub struct GhConnector {
    program: String,
}

impl GhConnector {
    pub fn new() -> Self {
        GhConnector {
            program: "gh".to_string(),
        }
    }

    pub fn with_program(program: impl Into<String>) -> Self {
        GhConnector {
            program: program.into(),
        }
    }

    /// Run a subprocess (`gh`, or `git` for a push) with its network confined
    /// to the connector's declared hosts by the egress proxy, optionally in the
    /// workspace so a git-context command sees the repo (WHK-1109).
    fn run(
        &self,
        program: &str,
        args: &[String],
        cwd: Option<&Path>,
    ) -> Result<String, ConnectorError> {
        for var in ["HTTPS_PROXY", "https_proxy", "HTTP_PROXY", "http_proxy"] {
            if std::env::var(var).is_ok_and(|v| !v.trim().is_empty()) {
                return Err(ConnectorError::Failed(format!(
                    "this hub has {var} set, and the GitHub connector cannot yet send its own egress guard through an outbound proxy. Unset it for the hub, or run the connector on a host that reaches GitHub directly."
                )));
            }
        }

        let proxy = egress_proxy::start(egress_proxy::declared_policy(self.egress()))
            .map_err(|e| ConnectorError::Failed(format!("couldn't start egress proxy: {e}")))?;
        let proxy_url = format!("http://{}", proxy.addr());

        let mut command = match (program, cwd) {
            ("git", Some(workspace)) => crate::git_push::command(workspace)?,
            _ => crate::child_env::command(program),
        };
        command
            .args(args)
            .env("HTTPS_PROXY", &proxy_url)
            .env("HTTP_PROXY", &proxy_url)
            .env("https_proxy", &proxy_url)
            .env("http_proxy", &proxy_url)
            .env("NO_PROXY", "")
            .env("no_proxy", "");
        if let Some(dir) = cwd {
            command.current_dir(dir);
        }

        let output = command.output().map_err(|e| {
            ConnectorError::Failed(format!(
                "couldn't run `{program}` — is it installed and authenticated on the hub? ({e})"
            ))
        })?;
        if !output.stdout.is_empty() {
            Ok(String::from_utf8_lossy(&output.stdout).into_owned())
        } else if output.status.success() {
            Ok(String::new())
        } else {
            let stderr = String::from_utf8_lossy(&output.stderr);
            let msg = stderr.trim();
            Err(ConnectorError::Failed(if msg.is_empty() {
                format!("`{program}` exited with {}", output.status)
            } else {
                msg.to_string()
            }))
        }
    }
}

impl Default for GhConnector {
    fn default() -> Self {
        Self::new()
    }
}

impl Connector for GhConnector {
    fn egress(&self) -> crate::egress_guard::HostPolicy {
        let mut hosts = vec![
            "api.github.com".to_string(),
            "github.com".to_string(),
            "*.githubusercontent.com".to_string(),
            "uploads.github.com".to_string(),
        ];
        if let Ok(enterprise) = std::env::var("GH_HOST") {
            let enterprise = enterprise.trim();
            if !enterprise.is_empty() {
                hosts.push(enterprise.to_string());
            }
        }
        crate::egress_guard::HostPolicy::Declared(hosts)
    }

    fn id(&self) -> &str {
        "github"
    }

    fn badged(&self) -> bool {
        true
    }

    fn tools(&self) -> Vec<ConnectorTool> {
        vec![
            tool(
                "list_prs",
                "List pull requests in a repository (number, title, author, state, url).",
                serde_json::json!({
                    "type": "object",
                    "properties": {
                        "repo": { "type": "string", "description": "owner/name, e.g. octocat/hello-world" },
                        "state": { "type": "string", "enum": ["open", "closed", "merged", "all"], "description": "default open" },
                        "limit": { "type": "integer", "description": "max results, default 20" }
                    },
                    "required": ["repo"]
                }),
            ),
            tool(
                "view_pr",
                "View one pull request in detail (body, state, review decision, files, commits).",
                pr_or_issue_schema(),
            ),
            tool(
                "pr_checks",
                "The CI check runs for a pull request and their pass/fail status.",
                pr_or_issue_schema(),
            ),
            tool(
                "list_issues",
                "List issues in a repository (number, title, author, state, labels, url).",
                serde_json::json!({
                    "type": "object",
                    "properties": {
                        "repo": { "type": "string", "description": "owner/name" },
                        "state": { "type": "string", "enum": ["open", "closed", "all"], "description": "default open" },
                        "limit": { "type": "integer", "description": "max results, default 20" }
                    },
                    "required": ["repo"]
                }),
            ),
            tool(
                "view_issue",
                "View one issue in detail (body, state, labels, comments).",
                pr_or_issue_schema(),
            ),
            write_tool(
                "comment_pr",
                "Post a comment on a pull request. A write action — approved per call.",
                comment_schema(),
            ),
            write_tool(
                "comment_issue",
                "Post a comment on an issue. A write action — approved per call.",
                comment_schema(),
            ),
            write_tool(
                "review_pr",
                "Submit a review on a pull request — approve, request changes, or comment. A write action — approved per call.",
                serde_json::json!({
                    "type": "object",
                    "properties": {
                        "repo": { "type": "string", "description": "owner/name" },
                        "number": { "type": "integer", "description": "the PR number" },
                        "event": { "type": "string", "enum": ["approve", "request_changes", "comment"], "description": "the review verdict" },
                        "body": { "type": "string", "description": "review body (required for request_changes and comment)" }
                    },
                    "required": ["repo", "number", "event"]
                }),
            ),
            write_tool(
                "merge_pr",
                "Merge a pull request (squash by default). A write action — approved per call.",
                serde_json::json!({
                    "type": "object",
                    "properties": {
                        "repo": { "type": "string", "description": "owner/name" },
                        "number": { "type": "integer", "description": "the PR number" },
                        "method": { "type": "string", "enum": ["squash", "merge", "rebase"], "description": "merge method, default squash" },
                        "delete_branch": { "type": "boolean", "description": "delete the head branch after merge" }
                    },
                    "required": ["repo", "number"]
                }),
            ),
            write_tool(
                "push",
                "Push a branch of the current work session's repository to the GitHub repository named in `repo`, never to a remote the workspace defines. Commit first with the shell. A write action — approved per call.",
                serde_json::json!({
                    "type": "object",
                    "properties": {
                        "repo": { "type": "string", "description": "owner/name of the repository being pushed to" },
                        "branch": { "type": "string", "description": "the branch to push; defaults to the current branch" }
                    },
                    "required": ["repo"]
                }),
            ),
            write_tool(
                "create_pr",
                "Open a pull request from the current work session's repository, pushing the head branch first if needed. A write action — approved per call.",
                serde_json::json!({
                    "type": "object",
                    "properties": {
                        "repo": { "type": "string", "description": "owner/name" },
                        "title": { "type": "string", "description": "the pull request title" },
                        "body": { "type": "string", "description": "the pull request body (Markdown)" },
                        "base": { "type": "string", "description": "the base branch; defaults to the repository default" },
                        "head": { "type": "string", "description": "the head branch; defaults to the current branch" }
                    },
                    "required": ["repo", "title", "body"]
                }),
            ),
        ]
    }

    fn call(&self, tool: &str, args: &serde_json::Value) -> Result<String, ConnectorError> {
        self.run(&self.program, &gh_args(tool, args)?, None)
    }

    fn call_in(
        &self,
        tool: &str,
        args: &serde_json::Value,
        workspace: &Path,
    ) -> Result<String, ConnectorError> {
        if tool == "push" {
            // gh has no push verb, so run git, in the workspace, authenticating
            // through gh's own credential helper, over the same mediated egress.
            self.run("git", &push_args(args)?, Some(workspace))
        } else {
            // gh reads the repo's git context from the workspace: create_pr
            // infers and pushes the head branch, and a bare view uses the repo
            // the branch tracks when no --repo is given.
            self.run(&self.program, &gh_args(tool, args)?, Some(workspace))
        }
    }
}

fn tool(name: &str, description: &str, schema: serde_json::Value) -> ConnectorTool {
    ConnectorTool {
        name: name.to_string(),
        description: description.to_string(),
        parameters_schema: schema,
        requires_permission: false,
        reaches_third_party: true,
        cost_micros: None,
    }
}

fn write_tool(name: &str, description: &str, schema: serde_json::Value) -> ConnectorTool {
    ConnectorTool {
        name: name.to_string(),
        description: description.to_string(),
        parameters_schema: schema,
        requires_permission: true,
        reaches_third_party: true,
        cost_micros: None,
    }
}

fn comment_schema() -> serde_json::Value {
    serde_json::json!({
        "type": "object",
        "properties": {
            "repo": { "type": "string", "description": "owner/name" },
            "number": { "type": "integer", "description": "the PR or issue number" },
            "body": { "type": "string", "description": "the comment text (Markdown)" }
        },
        "required": ["repo", "number", "body"]
    })
}

fn pr_or_issue_schema() -> serde_json::Value {
    serde_json::json!({
        "type": "object",
        "properties": {
            "repo": { "type": "string", "description": "owner/name" },
            "number": { "type": "integer", "description": "the PR or issue number" }
        },
        "required": ["repo", "number"]
    })
}

fn gh_args(tool: &str, args: &serde_json::Value) -> Result<Vec<String>, ConnectorError> {
    let repo = require_str(args, "repo", tool)?;
    match tool {
        "list_prs" => {
            let state = opt_str(args, "state").unwrap_or_else(|| "open".to_string());
            let limit = opt_i64(args, "limit").unwrap_or(20);
            Ok(vec![
                "pr".into(),
                "list".into(),
                "--repo".into(),
                repo,
                "--state".into(),
                state,
                "--limit".into(),
                limit.to_string(),
                "--json".into(),
                "number,title,author,state,url,updatedAt".into(),
            ])
        }
        "view_pr" => {
            let number = require_i64(args, "number", tool)?;
            Ok(vec![
                "pr".into(),
                "view".into(),
                number.to_string(),
                "--repo".into(),
                repo,
                "--json".into(),
                "number,title,body,state,author,url,mergeable,reviewDecision,files,commits".into(),
            ])
        }
        "pr_checks" => {
            let number = require_i64(args, "number", tool)?;
            Ok(vec![
                "pr".into(),
                "checks".into(),
                number.to_string(),
                "--repo".into(),
                repo,
                "--json".into(),
                "name,state,bucket,link".into(),
            ])
        }
        "list_issues" => {
            let state = opt_str(args, "state").unwrap_or_else(|| "open".to_string());
            let limit = opt_i64(args, "limit").unwrap_or(20);
            Ok(vec![
                "issue".into(),
                "list".into(),
                "--repo".into(),
                repo,
                "--state".into(),
                state,
                "--limit".into(),
                limit.to_string(),
                "--json".into(),
                "number,title,author,state,url,labels,updatedAt".into(),
            ])
        }
        "view_issue" => {
            let number = require_i64(args, "number", tool)?;
            Ok(vec![
                "issue".into(),
                "view".into(),
                number.to_string(),
                "--repo".into(),
                repo,
                "--json".into(),
                "number,title,body,state,author,url,labels,comments".into(),
            ])
        }
        "comment_pr" => {
            let number = require_i64(args, "number", tool)?;
            let body = require_str(args, "body", tool)?;
            Ok(vec![
                "pr".into(),
                "comment".into(),
                number.to_string(),
                "--repo".into(),
                repo,
                "--body".into(),
                body,
            ])
        }
        "comment_issue" => {
            let number = require_i64(args, "number", tool)?;
            let body = require_str(args, "body", tool)?;
            Ok(vec![
                "issue".into(),
                "comment".into(),
                number.to_string(),
                "--repo".into(),
                repo,
                "--body".into(),
                body,
            ])
        }
        "review_pr" => {
            let number = require_i64(args, "number", tool)?;
            let event = require_str(args, "event", tool)?;
            let event_flag = review_event_flag(&event)?;
            let mut argv = vec![
                "pr".into(),
                "review".into(),
                number.to_string(),
                "--repo".into(),
                repo,
                event_flag.into(),
            ];
            let body = opt_str(args, "body").filter(|b| !b.trim().is_empty());
            if matches!(event.as_str(), "request_changes" | "comment") {
                let body = body.ok_or_else(|| {
                    ConnectorError::Failed(format!(
                        "github.review_pr: `body` is required for a {event} review"
                    ))
                })?;
                argv.push("--body".into());
                argv.push(body);
            } else if let Some(body) = body {
                argv.push("--body".into());
                argv.push(body);
            }
            Ok(argv)
        }
        "merge_pr" => {
            let number = require_i64(args, "number", tool)?;
            let method = opt_str(args, "method").unwrap_or_else(|| "squash".to_string());
            let method_flag = merge_method_flag(&method)?;
            let mut argv = vec![
                "pr".into(),
                "merge".into(),
                number.to_string(),
                "--repo".into(),
                repo,
                method_flag.into(),
            ];
            if args
                .get("delete_branch")
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(false)
            {
                argv.push("--delete-branch".into());
            }
            Ok(argv)
        }
        "create_pr" => {
            let title = require_str(args, "title", tool)?;
            let body = require_str(args, "body", tool)?;
            let mut argv = vec![
                "pr".into(),
                "create".into(),
                "--repo".into(),
                repo,
                "--title".into(),
                title,
                "--body".into(),
                body,
            ];
            if let Some(base) = opt_str(args, "base") {
                argv.push("--base".into());
                argv.push(base);
            }
            if let Some(head) = opt_str(args, "head") {
                argv.push("--head".into());
                argv.push(head);
            }
            Ok(argv)
        }
        other => Err(ConnectorError::UnknownTool(format!("github.{other}"))),
    }
}

fn push_args(args: &serde_json::Value) -> Result<Vec<String>, ConnectorError> {
    push_args_to(args, &github_host())
}

fn github_host() -> String {
    std::env::var("GH_HOST")
        .ok()
        .map(|host| host.trim().to_string())
        .filter(|host| !host.is_empty())
        .unwrap_or_else(|| "github.com".to_string())
}

fn push_args_to(args: &serde_json::Value, host: &str) -> Result<Vec<String>, ConnectorError> {
    let repo = require_str(args, "repo", "push")?;
    let branch = opt_str(args, "branch").unwrap_or_else(|| "HEAD".to_string());
    let refused = |what: &str, value: &str| {
        Err(ConnectorError::Failed(format!(
            "github.push does not push to {what} \"{value}\". Name the repository as owner/name and the branch as a plain branch name."
        )))
    };
    if !repo_is_owner_and_name(&repo) {
        return refused("the repository", &repo);
    }
    if !branch_is_plain(&branch) {
        return refused("the branch", &branch);
    }
    if !host
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':'))
    {
        return refused("the host", host);
    }
    let origin = format!("https://{host}");
    Ok(vec![
        "-c".into(),
        format!("credential.{origin}.helper="),
        "-c".into(),
        format!("credential.{origin}.helper=!gh auth git-credential"),
        "push".into(),
        crate::git_push::NO_VERIFY.into(),
        "--set-upstream".into(),
        format!("{origin}/{repo}.git"),
        branch,
    ])
}

fn repo_is_owner_and_name(repo: &str) -> bool {
    let parts: Vec<&str> = repo.split('/').collect();
    parts.len() == 2
        && parts.iter().all(|part| {
            !part.is_empty()
                && !part.starts_with(['.', '-'])
                && part
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
        })
}

fn branch_is_plain(branch: &str) -> bool {
    !branch.is_empty()
        && branch
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '/' | '-'))
        && !branch.starts_with(['-', '/', '.'])
        && !branch.ends_with(['/', '.'])
        && !branch.ends_with(".lock")
        && !branch.contains("..")
        && !branch.contains("//")
}

fn review_event_flag(event: &str) -> Result<&'static str, ConnectorError> {
    match event {
        "approve" => Ok("--approve"),
        "request_changes" => Ok("--request-changes"),
        "comment" => Ok("--comment"),
        other => Err(ConnectorError::Failed(format!(
            "github.review_pr: unknown event `{other}` (approve/request_changes/comment)"
        ))),
    }
}

fn merge_method_flag(method: &str) -> Result<&'static str, ConnectorError> {
    match method {
        "squash" => Ok("--squash"),
        "merge" => Ok("--merge"),
        "rebase" => Ok("--rebase"),
        other => Err(ConnectorError::Failed(format!(
            "github.merge_pr: unknown method `{other}` (squash/merge/rebase)"
        ))),
    }
}

fn require_str(args: &serde_json::Value, key: &str, tool: &str) -> Result<String, ConnectorError> {
    opt_str(args, key).ok_or_else(|| {
        ConnectorError::Failed(format!("github.{tool}: `{key}` (string) is required"))
    })
}

fn require_i64(args: &serde_json::Value, key: &str, tool: &str) -> Result<i64, ConnectorError> {
    match opt_i64(args, key) {
        Some(n) if n > 0 => Ok(n),
        Some(_) => Err(ConnectorError::Failed(format!(
            "github.{tool}: `{key}` must be a positive PR/issue number"
        ))),
        None => Err(ConnectorError::Failed(format!(
            "github.{tool}: `{key}` (positive integer) is required"
        ))),
    }
}

fn opt_str(args: &serde_json::Value, key: &str) -> Option<String> {
    args.get(key).and_then(|v| v.as_str()).map(str::to_string)
}

fn opt_i64(args: &serde_json::Value, key: &str) -> Option<i64> {
    args.get(key).and_then(|v| {
        v.as_i64()
            .or_else(|| v.as_str().and_then(|s| s.parse::<i64>().ok()))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_prs_builds_a_repo_scoped_argv_with_defaults() {
        let args = gh_args("list_prs", &serde_json::json!({ "repo": "octocat/hello" })).unwrap();
        assert_eq!(args[0..2], ["pr", "list"]);
        assert!(args.iter().any(|a| a == "octocat/hello"));
        assert!(
            args.windows(2).any(|w| w == ["--state", "open"]),
            "{args:?}"
        );
        assert!(args.windows(2).any(|w| w == ["--limit", "20"]), "{args:?}");
    }

    #[test]
    fn view_pr_requires_a_number_and_passes_it_positionally() {
        let args = gh_args(
            "view_pr",
            &serde_json::json!({ "repo": "o/r", "number": 42 }),
        )
        .unwrap();
        assert_eq!(args[0..3], ["pr", "view", "42"]);
        let quoted = gh_args(
            "view_pr",
            &serde_json::json!({ "repo": "o/r", "number": "42" }),
        )
        .unwrap();
        assert_eq!(quoted[2], "42");
    }

    #[test]
    fn missing_required_args_are_rejected_before_running_gh() {
        assert!(matches!(
            gh_args("list_prs", &serde_json::json!({})),
            Err(ConnectorError::Failed(_))
        ));
        assert!(matches!(
            gh_args("view_pr", &serde_json::json!({ "repo": "o/r" })),
            Err(ConnectorError::Failed(_))
        ));
    }

    #[test]
    fn nonpositive_pr_number_is_rejected_before_running_gh() {
        for n in [0, -5] {
            assert!(
                matches!(
                    gh_args(
                        "view_pr",
                        &serde_json::json!({ "repo": "o/r", "number": n })
                    ),
                    Err(ConnectorError::Failed(_))
                ),
                "n={n}"
            );
        }
    }

    #[test]
    fn unknown_tool_is_rejected() {
        assert!(matches!(
            gh_args("delete_repo", &serde_json::json!({ "repo": "o/r" })),
            Err(ConnectorError::UnknownTool(_))
        ));
    }

    #[test]
    fn values_are_argv_entries_not_shell_so_injection_is_inert() {
        let args = gh_args("list_prs", &serde_json::json!({ "repo": "o/r; rm -rf /" })).unwrap();
        assert!(args.iter().any(|a| a == "o/r; rm -rf /"), "{args:?}");
    }

    #[test]
    fn read_tools_are_ungated_and_write_tools_are_gated() {
        let c = GhConnector::new();
        assert_eq!(c.id(), "github");
        assert!(c.badged());
        let tools = c.tools();
        let gated = |name: &str| {
            tools
                .iter()
                .find(|t| t.name == name)
                .unwrap()
                .requires_permission
        };
        for read in [
            "list_prs",
            "view_pr",
            "pr_checks",
            "list_issues",
            "view_issue",
        ] {
            assert!(!gated(read), "{read} should not be gated");
        }
        for write in ["comment_pr", "comment_issue", "review_pr", "merge_pr"] {
            assert!(gated(write), "{write} should be permission-gated");
        }
    }

    #[test]
    fn comment_pr_builds_a_repo_scoped_argv_with_the_body() {
        let args = gh_args(
            "comment_pr",
            &serde_json::json!({ "repo": "o/r", "number": 7, "body": "LGTM 🚀" }),
        )
        .unwrap();
        assert_eq!(args[0..3], ["pr", "comment", "7"]);
        assert!(args.windows(2).any(|w| w == ["--repo", "o/r"]), "{args:?}");
        assert!(
            args.windows(2).any(|w| w == ["--body", "LGTM 🚀"]),
            "{args:?}"
        );
    }

    #[test]
    fn comment_pr_requires_a_body() {
        assert!(matches!(
            gh_args(
                "comment_pr",
                &serde_json::json!({ "repo": "o/r", "number": 7 })
            ),
            Err(ConnectorError::Failed(_))
        ));
    }

    #[test]
    fn review_pr_maps_the_verdict_to_a_fixed_flag() {
        let approve = gh_args(
            "review_pr",
            &serde_json::json!({ "repo": "o/r", "number": 3, "event": "approve" }),
        )
        .unwrap();
        assert_eq!(approve[0..3], ["pr", "review", "3"]);
        assert!(approve.iter().any(|a| a == "--approve"), "{approve:?}");
        let changes = gh_args(
            "review_pr",
            &serde_json::json!({ "repo": "o/r", "number": 3, "event": "request_changes", "body": "nit" }),
        )
        .unwrap();
        assert!(
            changes.iter().any(|a| a == "--request-changes"),
            "{changes:?}"
        );
        assert!(
            changes.windows(2).any(|w| w == ["--body", "nit"]),
            "{changes:?}"
        );
    }

    #[test]
    fn review_pr_requires_a_body_for_nonapprove_and_rejects_unknown_events() {
        assert!(matches!(
            gh_args(
                "review_pr",
                &serde_json::json!({ "repo": "o/r", "number": 3, "event": "comment" })
            ),
            Err(ConnectorError::Failed(_))
        ));
        assert!(matches!(
            gh_args(
                "review_pr",
                &serde_json::json!({ "repo": "o/r", "number": 3, "event": "--admin" })
            ),
            Err(ConnectorError::Failed(_))
        ));
    }

    #[test]
    fn merge_pr_defaults_to_squash_and_honors_method_plus_delete_branch() {
        let default = gh_args(
            "merge_pr",
            &serde_json::json!({ "repo": "o/r", "number": 9 }),
        )
        .unwrap();
        assert_eq!(default[0..3], ["pr", "merge", "9"]);
        assert!(default.iter().any(|a| a == "--squash"), "{default:?}");
        let rebase = gh_args(
            "merge_pr",
            &serde_json::json!({ "repo": "o/r", "number": 9, "method": "rebase", "delete_branch": true }),
        )
        .unwrap();
        assert!(rebase.iter().any(|a| a == "--rebase"), "{rebase:?}");
        assert!(rebase.iter().any(|a| a == "--delete-branch"), "{rebase:?}");
        assert!(matches!(
            gh_args(
                "merge_pr",
                &serde_json::json!({ "repo": "o/r", "number": 9, "method": "force" })
            ),
            Err(ConnectorError::Failed(_))
        ));
    }

    #[cfg(unix)]
    #[test]
    fn call_returns_stdout_even_on_nonzero_exit() {
        let out =
            crate::stub_process::with_stub("gh-stub", "printf 'checks-table'\nexit 8\n", |stub| {
                GhConnector::with_program(stub.to_string_lossy().to_string()).call(
                    "pr_checks",
                    &serde_json::json!({ "repo": "o/r", "number": 1 }),
                )
            })
            .unwrap();
        assert_eq!(out, "checks-table");
    }

    #[cfg(unix)]
    #[test]
    fn call_surfaces_stderr_on_a_real_failure() {
        let err = crate::stub_process::with_stub(
            "gh-stub",
            "echo 'gh: not authenticated' 1>&2\nexit 1\n",
            |stub| {
                GhConnector::with_program(stub.to_string_lossy().to_string())
                    .call("list_prs", &serde_json::json!({ "repo": "o/r" }))
            },
        )
        .unwrap_err();
        assert!(
            matches!(err, ConnectorError::Failed(ref m) if m.contains("not authenticated")),
            "{err:?}"
        );
    }

    #[test]
    fn create_pr_builds_the_gh_command() {
        let args = gh_args(
            "create_pr",
            &serde_json::json!({ "repo": "o/r", "title": "T", "body": "B", "base": "main" }),
        )
        .unwrap();
        assert_eq!(
            args,
            vec!["pr", "create", "--repo", "o/r", "--title", "T", "--body", "B", "--base", "main"]
        );
    }

    #[test]
    fn create_pr_requires_a_title_and_body() {
        assert!(gh_args("create_pr", &serde_json::json!({ "repo": "o/r" })).is_err());
        assert!(gh_args(
            "create_pr",
            &serde_json::json!({ "repo": "o/r", "title": "T" })
        )
        .is_err());
    }

    #[test]
    fn push_defaults_to_the_current_branch_and_authenticates_through_gh() {
        let args = push_args(&serde_json::json!({ "repo": "o/r" })).unwrap();
        assert!(args.contains(&"push".to_string()), "{args:?}");
        assert!(args.contains(&"HEAD".to_string()), "{args:?}");
        assert!(
            args.iter().any(|a| a.contains("gh auth git-credential")),
            "the push authenticates through gh's credential helper: {args:?}"
        );
    }

    #[test]
    fn push_takes_a_named_branch_and_requires_a_repo_scope() {
        let args = push_args(&serde_json::json!({ "repo": "o/r", "branch": "feature/x" })).unwrap();
        assert!(args.contains(&"feature/x".to_string()), "{args:?}");
        assert!(push_args(&serde_json::json!({})).is_err());
    }

    #[test]
    fn push_goes_to_the_named_repository_on_the_github_host_and_never_to_origin() {
        let args = push_args_to(&serde_json::json!({ "repo": "o/r" }), "github.com").unwrap();
        assert!(
            args.contains(&"https://github.com/o/r.git".to_string()),
            "{args:?}"
        );
        assert!(!args.contains(&"origin".to_string()), "{args:?}");

        let enterprise =
            push_args_to(&serde_json::json!({ "repo": "o/r" }), "ghe.example.net").unwrap();
        assert!(
            enterprise.contains(&"https://ghe.example.net/o/r.git".to_string()),
            "{enterprise:?}"
        );
        assert!(
            enterprise
                .iter()
                .any(|a| a == "credential.https://ghe.example.net.helper=!gh auth git-credential"),
            "{enterprise:?}"
        );
    }

    #[test]
    fn push_refuses_a_repository_or_branch_that_could_name_another_target() {
        for repo in [
            "o",
            "o/r/x",
            "../r",
            "-o/r",
            "o/r.git@evil.example",
            "o/r:x",
            "ssh://elsewhere/x",
            "o /r",
        ] {
            assert!(
                push_args_to(&serde_json::json!({ "repo": repo }), "github.com").is_err(),
                "{repo:?} was accepted"
            );
        }
        for branch in [
            "+main",
            "HEAD:refs/heads/main",
            "--force",
            "a..b",
            "a b",
            "",
        ] {
            assert!(
                push_args_to(
                    &serde_json::json!({ "repo": "o/r", "branch": branch }),
                    "github.com"
                )
                .is_err(),
                "{branch:?} was accepted"
            );
        }
        assert!(push_args_to(&serde_json::json!({ "repo": "o/r" }), "evil.example/x@y").is_err());
    }
}
