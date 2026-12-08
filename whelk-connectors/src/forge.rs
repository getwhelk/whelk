use std::path::Path;

use crate::{Connector, ConnectorError, ConnectorTool};

const PROTECTED: [&str; 2] = ["main", "production"];

/// A branch the forge never pushes to, and a Work session never commits on:
/// main, production, or any release branch.
pub fn is_protected(branch: &str) -> bool {
    PROTECTED.contains(&branch) || branch.starts_with("release/")
}
const PROXY_VARS: [&str; 6] = [
    "HTTPS_PROXY",
    "https_proxy",
    "HTTP_PROXY",
    "http_proxy",
    "ALL_PROXY",
    "all_proxy",
];

pub struct ForgeConnector {
    remote: Option<String>,
    key: Option<String>,
    known_hosts: Option<String>,
}

impl ForgeConnector {
    pub fn from_env() -> Self {
        let read = |name: &str| {
            std::env::var(name)
                .ok()
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty())
        };
        ForgeConnector {
            remote: read("WHELK_FORGE_REMOTE"),
            key: read("WHELK_FORGE_KEY"),
            known_hosts: read("WHELK_FORGE_KNOWN_HOSTS"),
        }
    }

    pub fn with(remote: Option<String>, key: Option<String>, known_hosts: Option<String>) -> Self {
        ForgeConnector {
            remote,
            key,
            known_hosts,
        }
    }

    fn ssh_command(&self) -> String {
        let mut command = String::from("ssh -o BatchMode=yes -o StrictHostKeyChecking=yes");
        if let Some(key) = &self.key {
            command.push_str(&format!(" -o IdentitiesOnly=yes -i {}", quoted(key)));
        }
        if let Some(known_hosts) = &self.known_hosts {
            command.push_str(&format!(" -o UserKnownHostsFile={}", quoted(known_hosts)));
        }
        command
    }

    fn push(&self, args: &serde_json::Value, workspace: &Path) -> Result<String, ConnectorError> {
        let remote = self.remote.as_deref().ok_or_else(|| {
            ConnectorError::Failed(
                "forge.push has no forge to push to. Set WHELK_FORGE_REMOTE on the server to the git remote, for example ssh://git@forge.example.net/srv/repo.git, and restart it."
                    .to_string(),
            )
        })?;
        let branch = branch_of(args)?;
        let mut command = crate::git_push::command(workspace)?;
        command
            .args([
                "push",
                crate::git_push::NO_VERIFY,
                "--porcelain",
                remote,
                &format!("refs/heads/{branch}:refs/heads/{branch}"),
            ])
            .env("GIT_SSH_COMMAND", self.ssh_command())
            .env("GIT_TERMINAL_PROMPT", "0");
        for var in PROXY_VARS {
            command.env_remove(var);
        }
        let output = command.output().map_err(|e| {
            ConnectorError::Failed(format!(
                "forge.push could not run git on the server ({e}). Install git there."
            ))
        })?;
        let said = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
        .trim()
        .to_string();
        if output.status.success() {
            Ok(format!("Pushed {branch} to the forge.\n{said}"))
        } else {
            Err(ConnectorError::Failed(format!(
                "The forge refused the push of {branch}: {said}"
            )))
        }
    }

    fn update(workspace: &Path) -> Result<String, ConnectorError> {
        let outcome =
            crate::git_update::update(workspace, |args| crate::git_update::run_in(workspace, args));
        let said = outcome.said();
        if outcome.is_ok() {
            Ok(said)
        } else {
            Err(ConnectorError::Failed(said))
        }
    }
}

fn quoted(value: &str) -> String {
    format!("'{}'", value.replace('\'', r"'\''"))
}

fn branch_of(args: &serde_json::Value) -> Result<String, ConnectorError> {
    let branch = args["branch"].as_str().unwrap_or("").trim();
    let refusal = |why: &str| {
        Err(ConnectorError::Failed(format!(
            "forge.push does not push \"{branch}\": {why}"
        )))
    };
    if branch.is_empty() {
        return refusal("name the branch to push.");
    }
    if is_protected(branch) {
        return refusal(
            "that branch is protected. Push a feature branch and open a change for it.",
        );
    }
    let well_formed = branch
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '/' | '-'))
        && !branch.starts_with(['-', '/', '.'])
        && !branch.ends_with(['/', '.'])
        && !branch.ends_with(".lock")
        && !branch.contains("..")
        && !branch.contains("//");
    if !well_formed {
        return refusal("that is not a branch name. Use letters, digits, '.', '_', '-' and '/'.");
    }
    Ok(branch.to_string())
}

impl Connector for ForgeConnector {
    fn id(&self) -> &str {
        "forge"
    }

    fn badged(&self) -> bool {
        false
    }

    fn tools(&self) -> Vec<ConnectorTool> {
        vec![
            ConnectorTool {
                name: "push".to_string(),
                description: "Push a branch of the workspace to the forge this server is configured for, so a change can be opened for it. Never force-pushes, and never pushes main, production or a release branch. A write action, approved per call.".to_string(),
                parameters_schema: serde_json::json!({
                    "type": "object",
                    "properties": {
                        "branch": { "type": "string", "description": "the local branch to push, for example feature/short-name" }
                    },
                    "required": ["branch"]
                }),
                requires_permission: true,
                reaches_third_party: false,
                cost_micros: None,
            },
            ConnectorTool {
                name: "update".to_string(),
                description: "Update the workspace from its upstream on the server, outside the sandbox: fetch, then fast-forward or rebase the branch. The sandbox has no network, so you cannot fetch yourself. Reports updated to a commit, already current, or a conflict a person must resolve. A write action, approved per call.".to_string(),
                parameters_schema: serde_json::json!({ "type": "object", "properties": {} }),
                requires_permission: true,
                reaches_third_party: false,
                cost_micros: None,
            },
        ]
    }

    fn call(&self, tool: &str, _args: &serde_json::Value) -> Result<String, ConnectorError> {
        Err(ConnectorError::Failed(format!(
            "forge.{tool} runs in a session's workspace, and this call had none."
        )))
    }

    fn call_in(
        &self,
        tool: &str,
        args: &serde_json::Value,
        workspace: &Path,
    ) -> Result<String, ConnectorError> {
        match tool {
            "push" => self.push(args, workspace),
            "update" => Self::update(workspace),
            other => Err(ConnectorError::UnknownTool(format!("forge.{other}"))),
        }
    }

    fn egress(&self) -> crate::egress_guard::HostPolicy {
        crate::egress_guard::HostPolicy::Configured
    }

    fn healthy(&self) -> bool {
        self.remote.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::process::Command;

    struct Repos {
        root: PathBuf,
    }

    impl Repos {
        fn new(name: &str) -> Self {
            let root = std::env::temp_dir().join(format!(
                "whelk-forge-{name}-{}-{:?}",
                std::process::id(),
                std::time::SystemTime::now()
            ));
            std::fs::create_dir_all(root.join("work")).unwrap();
            git(&root, &["init", "-q", "--bare", "forge.git"]);
            let work = root.join("work");
            git(&work, &["init", "-q", "-b", "main"]);
            std::fs::write(work.join("a.txt"), "a\n").unwrap();
            git(&work, &["add", "a.txt"]);
            git(
                &work,
                &[
                    "-c",
                    "user.name=t",
                    "-c",
                    "user.email=t@t",
                    "commit",
                    "-q",
                    "-m",
                    "a",
                ],
            );
            git(&work, &["checkout", "-q", "-b", "feature/x"]);
            Repos { root }
        }

        fn work(&self) -> PathBuf {
            self.root.join("work")
        }

        fn forge(&self) -> String {
            self.root.join("forge.git").display().to_string()
        }

        fn forge_branches(&self) -> String {
            let output = Command::new("git")
                .args(["--git-dir", &self.forge(), "branch", "--list"])
                .output()
                .unwrap();
            String::from_utf8_lossy(&output.stdout).to_string()
        }
    }

    impl Drop for Repos {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    fn git(dir: &Path, args: &[&str]) {
        let status = Command::new("git")
            .args(args)
            .current_dir(dir)
            .status()
            .unwrap();
        assert!(status.success(), "git {args:?}");
    }

    #[test]
    fn a_branch_is_pushed_to_the_configured_forge() {
        let repos = Repos::new("push");
        let forge = ForgeConnector::with(Some(repos.forge()), None, None);

        let said = forge
            .call_in(
                "push",
                &serde_json::json!({ "branch": "feature/x" }),
                &repos.work(),
            )
            .expect("pushed");

        assert!(said.starts_with("Pushed feature/x to the forge."), "{said}");
        assert!(repos.forge_branches().contains("feature/x"));
        assert!(!repos.forge_branches().contains("main"));
    }

    #[test]
    fn a_protected_branch_is_refused_before_git_runs() {
        let repos = Repos::new("protected");
        let forge = ForgeConnector::with(Some(repos.forge()), None, None);

        for branch in ["main", "production", "release/2026.10"] {
            let refused = forge
                .call_in(
                    "push",
                    &serde_json::json!({ "branch": branch }),
                    &repos.work(),
                )
                .expect_err("refused");
            assert!(
                refused.to_string().contains("protected"),
                "{branch}: {refused}"
            );
        }
        assert!(repos.forge_branches().is_empty());
    }

    #[test]
    fn a_name_that_could_be_an_option_or_a_refspec_is_refused() {
        for branch in [
            "--force",
            "-f",
            "a..b",
            "x:refs/heads/main",
            "+main",
            "a b",
            "",
            "a/",
            "a.lock",
        ] {
            assert!(
                branch_of(&serde_json::json!({ "branch": branch })).is_err(),
                "{branch:?} was accepted"
            );
        }
        assert_eq!(
            branch_of(&serde_json::json!({ "branch": "feature/whk-1264_v2.1" })).unwrap(),
            "feature/whk-1264_v2.1"
        );
    }

    #[test]
    fn a_server_with_no_forge_says_what_to_set() {
        let forge = ForgeConnector::with(None, None, None);

        let refused = forge
            .call_in(
                "push",
                &serde_json::json!({ "branch": "feature/x" }),
                Path::new("."),
            )
            .expect_err("no forge");

        assert!(refused.to_string().contains("WHELK_FORGE_REMOTE"));
        assert!(!forge.healthy());
    }

    #[test]
    fn the_update_tool_is_advertised_and_reaches_the_update_logic() {
        let forge = ForgeConnector::with(None, None, None);
        assert!(
            forge
                .tools()
                .iter()
                .any(|tool| tool.name == "update" && tool.requires_permission),
            "update is an advertised, permission-gated tool"
        );
        let dir = std::env::temp_dir().join(format!(
            "whelk-forge-update-{}-{:?}",
            std::process::id(),
            std::time::SystemTime::now()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(Command::new("git")
            .args(["init", "-q"])
            .current_dir(&dir)
            .status()
            .unwrap()
            .success());
        let refused = forge
            .call_in("update", &serde_json::json!({}), &dir)
            .expect_err("a repo with no commit cannot update");
        assert!(refused.to_string().contains("no commit"), "{refused}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_agent_key_and_known_hosts_pin_the_ssh_command() {
        let forge = ForgeConnector::with(
            Some("ssh://git@forge/repo.git".to_string()),
            Some("/keys/agent's key".to_string()),
            Some("/keys/known_hosts".to_string()),
        );

        let command = forge.ssh_command();

        assert!(command.contains("BatchMode=yes"));
        assert!(command.contains("StrictHostKeyChecking=yes"));
        assert!(command.contains(r"-i '/keys/agent'\''s key'"), "{command}");
        assert!(command.contains("UserKnownHostsFile='/keys/known_hosts'"));
    }
}
