use std::fmt;
use std::path::{Path, PathBuf};

mod bash;
pub mod diff;
mod edit_file;
mod glob;
mod grep;
pub mod jobs;

pub use whelk_sandbox::skip_when_nested as sandbox_skip_when_nested;
pub use whelk_sandbox::{revoke_work_user, sweep_work_user, work_user_report};
mod list_dir;
mod read_file;
mod run_code;
mod run_workspace;
mod screenshot;
mod walk;
mod write_file;

pub use bash::Bash;
pub use edit_file::EditFile;
pub use glob::Glob;
pub use grep::Grep;
pub use jobs::{JobOutput, JobStart, JobStop, JobWait};
pub use list_dir::ListDir;
pub use read_file::ReadFile;
pub use run_code::RunCode;
pub use run_workspace::{RunBuild, RunTests};
pub use screenshot::Screenshot;
pub use whelk_core::event::ToolResultPart;
pub use whelk_sandbox::{
    default_sandbox, loopback_supported, named_host_egress_supported, CommandSpec, Egress,
    OutputSink, Sandbox, SandboxError, SandboxOutput,
};
pub use write_file::WriteFile;

pub const DEFAULT_MAX_TIMEOUT_SECS: u64 = 900;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    pub egress: Egress,
    pub workspace_scripts: bool,
    pub local_network: bool,
    pub max_timeout_secs: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            egress: Egress::Denied,
            workspace_scripts: false,
            local_network: false,
            max_timeout_secs: DEFAULT_MAX_TIMEOUT_SECS,
        }
    }
}

impl Limits {
    pub fn timeout_secs(&self, requested: Option<u64>, default: u64) -> u64 {
        requested
            .unwrap_or(default)
            .clamp(1, self.max_timeout_secs.max(1))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolOutput {
    pub text: String,
    pub parts: Vec<ToolResultPart>,
}

impl From<String> for ToolOutput {
    fn from(text: String) -> Self {
        ToolOutput {
            text,
            parts: Vec::new(),
        }
    }
}

pub trait Tool: Send + Sync {
    fn name(&self) -> &'static str;
    fn description(&self) -> &'static str;
    fn parameters_schema(&self) -> serde_json::Value;
    fn requires_permission(&self) -> bool {
        false
    }
    fn requires_workspace(&self) -> bool {
        true
    }
    fn execute(&self, args: &serde_json::Value, workspace: &Path) -> Result<String, ToolError>;

    fn execute_with(
        &self,
        args: &serde_json::Value,
        workspace: &Path,
        _limits: Limits,
    ) -> Result<String, ToolError> {
        self.execute(args, workspace)
    }

    fn run(
        &self,
        args: &serde_json::Value,
        workspace: &Path,
        limits: Limits,
        sandbox: &dyn Sandbox,
        _stream: Option<&OutputSink>,
    ) -> Result<ToolOutput, ToolError> {
        let _ = sandbox;
        self.execute_with(args, workspace, limits)
            .map(ToolOutput::from)
    }

    fn preview(&self, _args: &serde_json::Value, _workspace: &Path) -> Option<String> {
        None
    }
}

pub fn read_tools() -> Vec<Box<dyn Tool>> {
    vec![
        Box::new(ReadFile),
        Box::new(ListDir),
        Box::new(Grep),
        Box::new(Glob),
        Box::new(JobOutput),
        Box::new(JobWait),
        Box::new(JobStop),
        Box::new(ListCapabilities),
    ]
}

pub struct ListCapabilities;

impl ListCapabilities {
    pub const NAME: &'static str = "list_capabilities";
}

pub fn capability_line(name: &str, asks: bool, description: &str) -> String {
    let marker = if asks { "asks each time" } else { "free read" };
    format!("- {name} ({marker}): {description}")
}

impl Tool for ListCapabilities {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn description(&self) -> &'static str {
        "List the tools that this session gives you now. Each line marks a free read or a tool that asks each time. Read this before you say what you can do. Do not read the source."
    }

    fn requires_workspace(&self) -> bool {
        false
    }

    fn parameters_schema(&self) -> serde_json::Value {
        serde_json::json!({ "type": "object", "properties": {} })
    }

    fn execute(&self, _args: &serde_json::Value, _workspace: &Path) -> Result<String, ToolError> {
        let mut lines = vec!["These tools are active now:".to_string()];
        for tool in available_tools() {
            if tool.name() == Self::NAME {
                continue;
            }
            lines.push(capability_line(
                tool.name(),
                tool.requires_permission(),
                tool.description(),
            ));
        }
        Ok(lines.join("\n"))
    }
}

pub fn write_tools() -> Vec<Box<dyn Tool>> {
    vec![
        Box::new(WriteFile),
        Box::new(EditFile),
        Box::new(Bash),
        Box::new(JobStart),
        Box::new(RunCode),
        Box::new(RunTests),
        Box::new(RunBuild),
    ]
}

/// The workspace's uncommitted `git diff`, run under the sandbox like any
/// other command. `Err` is the sentence for why there is no diff to read
/// (no git, not a repository, git refused), as distinct from an empty one.
pub fn working_tree_diff(workspace: &Path) -> Result<String, String> {
    use whelk_sandbox::{default_sandbox, CommandSpec};
    let Some(git) = whelk_sandbox::which("git") else {
        return Err("git is not installed on the server, so there is no diff to read.".to_string());
    };
    if !workspace.join(".git").exists() {
        return Err(
            "the workspace is not a git repository, so there is no diff to read.".to_string(),
        );
    }
    let spec = CommandSpec::new(git, workspace)
        .args(["diff", "--no-color", "--no-ext-diff"])
        .timeout(std::time::Duration::from_secs(20));
    let output = default_sandbox()
        .run(&spec)
        .map_err(|e| format!("the diff could not be read: {e}"))?;
    if output.timed_out {
        return Err("git diff did not finish within 20 seconds.".to_string());
    }
    if !output.success() {
        return Err(format!(
            "git diff exited {}: {}",
            output
                .exit_code
                .map(|c| c.to_string())
                .unwrap_or_else(|| "without a code".to_string()),
            output.stderr.trim()
        ));
    }
    Ok(output.stdout)
}

pub fn all_tools() -> Vec<Box<dyn Tool>> {
    let mut tools = read_tools();
    tools.extend(write_tools());
    tools
}

/// The tools that only a macOS run offers. The screenshot tool runs its capture
/// inside the run's VM, where the simulator lives, so it is absent on a Linux
/// run (WHK-1782).
pub fn macos_run_tools() -> Vec<Box<dyn Tool>> {
    vec![Box::new(Screenshot)]
}

/// `available_tools`, plus the macOS-only tools when the run's platform is macOS.
pub fn available_tools_on(macos: bool) -> Vec<Box<dyn Tool>> {
    let mut tools = available_tools();
    if macos {
        tools.extend(macos_run_tools());
    }
    tools
}

/// The tools a model may be offered on this host: `all_tools` less `run_code`
/// when neither interpreter resolves, because advertising a tool that answers
/// "not installed" on every call teaches the model to stop trusting the list.
pub fn available_tools() -> Vec<Box<dyn Tool>> {
    all_tools()
        .into_iter()
        .filter(|t| t.name() != RunCode::NAME || run_code::interpreter_available())
        // Where no kernel sandbox exists, the two command tools would refuse
        // every call; the file tools, bounded by the path jail, still run.
        .filter(|t| whelk_sandbox::supported() || !needs_sandbox(t.name()))
        .collect()
}

fn needs_sandbox(name: &str) -> bool {
    name == Bash::NAME || name == RunCode::NAME || name == RunTests::NAME || name == RunBuild::NAME
}

pub fn preview(
    name: &str,
    args: &serde_json::Value,
    workspace: &std::path::Path,
) -> Option<String> {
    all_tools()
        .iter()
        .find(|t| t.name() == name)?
        .preview(args, workspace)
}

pub fn requires_permission(name: &str) -> bool {
    all_tools()
        .iter()
        .find(|t| t.name() == name)
        .map(|t| t.requires_permission())
        .unwrap_or(false)
}

pub fn execute(
    name: &str,
    args: &serde_json::Value,
    workspace: &Path,
) -> Result<String, ToolError> {
    execute_with(name, args, workspace, Limits::default())
}

pub fn execute_with(
    name: &str,
    args: &serde_json::Value,
    workspace: &Path,
    limits: Limits,
) -> Result<String, ToolError> {
    run(name, args, workspace, limits, &*default_sandbox(), None).map(|output| output.text)
}

pub fn run(
    name: &str,
    args: &serde_json::Value,
    workspace: &Path,
    limits: Limits,
    sandbox: &dyn Sandbox,
    stream: Option<&OutputSink>,
) -> Result<ToolOutput, ToolError> {
    all_tools()
        .into_iter()
        .chain(macos_run_tools())
        .find(|t| t.name() == name)
        .ok_or_else(|| ToolError::InvalidArguments(format!("unknown tool `{name}`")))?
        .run(args, workspace, limits, sandbox, stream)
}

#[derive(Debug, PartialEq, Eq)]
pub enum ToolError {
    NotFound(String),
    OutsideWorkspace(String),
    TooLarge { path: String, limit: usize },
    InvalidArguments(String),
    Io(String),
}

impl fmt::Display for ToolError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ToolError::NotFound(p) => write!(f, "No such file or directory in the workspace: {p}"),
            ToolError::OutsideWorkspace(p) => {
                write!(f, "Path is outside the workspace and was blocked: {p}")
            }
            ToolError::TooLarge { path, limit } => {
                write!(f, "{path} is larger than the {limit}-byte limit.")
            }
            ToolError::InvalidArguments(why) => write!(f, "Invalid tool arguments: {why}"),
            ToolError::Io(why) => write!(f, "Filesystem error: {why}"),
        }
    }
}

impl std::error::Error for ToolError {}

pub fn resolve_in_workspace(workspace: &Path, relative: &str) -> Result<PathBuf, ToolError> {
    whelk_core::mention::resolve_within(workspace, relative).map_err(|error| match error {
        whelk_core::mention::JailError::Outside(path) => ToolError::OutsideWorkspace(path),
        whelk_core::mention::JailError::Io(why) => ToolError::Io(why),
    })
}

#[cfg(test)]
mod capability_tests {
    use super::*;

    #[test]
    fn the_inventory_marks_a_read_and_a_write_and_skips_itself() {
        let report = ListCapabilities
            .execute(&serde_json::json!({}), Path::new("."))
            .expect("the inventory runs");
        assert!(report.contains("These tools are active now:"));
        assert!(!report.contains(ListCapabilities::NAME));
        assert!(report
            .lines()
            .any(|line| line.contains(ReadFile::NAME) && line.contains("free read")));
        assert!(report
            .lines()
            .any(|line| line.contains(EditFile::NAME) && line.contains("asks each time")));
    }
}
