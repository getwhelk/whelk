use crate::{Tool, ToolError};
use serde::Deserialize;
use std::path::Path;
use std::time::Duration;
use whelk_sandbox::toolchain;
use whelk_sandbox::{default_sandbox, Allowlist, CommandSpec, SandboxError, SandboxOutput};

const MAX_OUTPUT_BYTES: usize = 64 * 1024;
const DEFAULT_TIMEOUT_SECS: u64 = 30;

#[derive(Deserialize)]
struct Args {
    command: String,
    #[serde(default)]
    timeout_secs: Option<u64>,
}

pub struct Bash;

impl Bash {
    pub const NAME: &'static str = "bash";
}

impl Tool for Bash {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn description(&self) -> &'static str {
        "Run a bash command in the workspace, inside an OS sandbox (writes \
         confined to the workspace, reads outside your home only, network denied, \
         only allowlisted binaries). The workspace's toolchains (cargo, node, bun, \
         swift, gradle) are on PATH, and a commit carries the server operator's git \
         identity. Returns the exit code, stdout, and stderr."
    }

    fn parameters_schema(&self) -> serde_json::Value {
        serde_json::json!({
            "type": "object",
            "properties": {
                "command": {
                    "type": "string",
                    "description": "The command line to run (executed with `bash -c`)."
                },
                "timeout_secs": {
                    "type": "integer",
                    "description": "Optional wall-clock cap in seconds (default 30). The server sets the most it allows; a longer value is cut to it."
                }
            },
            "required": ["command"]
        })
    }

    fn requires_permission(&self) -> bool {
        true
    }

    fn execute(&self, args: &serde_json::Value, workspace: &Path) -> Result<String, ToolError> {
        self.execute_with(args, workspace, crate::Limits::default())
    }

    fn execute_with(
        &self,
        args: &serde_json::Value,
        workspace: &Path,
        limits: crate::Limits,
    ) -> Result<String, ToolError> {
        self.run(args, workspace, limits, &*default_sandbox(), None)
            .map(|output| output.text)
    }

    fn run(
        &self,
        args: &serde_json::Value,
        workspace: &Path,
        limits: crate::Limits,
        sandbox: &dyn whelk_sandbox::Sandbox,
        stream: Option<&crate::OutputSink>,
    ) -> Result<crate::ToolOutput, ToolError> {
        let args: Args = serde_json::from_value(args.clone())
            .map_err(|e| ToolError::InvalidArguments(e.to_string()))?;
        let secs = limits.timeout_secs(args.timeout_secs, DEFAULT_TIMEOUT_SECS);
        let mut spec = shell_spec(&args.command, workspace, limits, secs)?;
        spec.on_output = stream.cloned();
        let output = sandbox.run(&spec).map_err(map_error)?;
        Ok(format_output(&output, secs).into())
    }

    fn preview(&self, args: &serde_json::Value, workspace: &Path) -> Option<String> {
        let args: Args = serde_json::from_value(args.clone()).ok()?;
        let secs = args.timeout_secs.unwrap_or(DEFAULT_TIMEOUT_SECS);
        Some(format!(
            "$ {}\nin {}, {secs}s timeout",
            args.command.trim(),
            workspace.display()
        ))
    }
}

pub(crate) fn shell_spec(
    command: &str,
    workspace: &Path,
    limits: crate::Limits,
    secs: u64,
) -> Result<CommandSpec, ToolError> {
    let bash = whelk_sandbox::which("bash")
        .ok_or_else(|| ToolError::Io("bash is not installed on this host".to_string()))?;
    let toolchains = toolchain::detect_within(workspace);
    let mut env = toolchain::toolchain_env_for(&toolchains, workspace);
    env.extend(whelk_sandbox::operator_git_identity());
    Ok(CommandSpec::new(bash, workspace)
        .arg("-c")
        .arg(command)
        .allowlist(Allowlist::coding_defaults().allow_toolchains(&toolchains))
        .read_exec_roots(toolchain::read_exec_roots_for(&toolchains))
        .cache_dirs(toolchain::cache_dirs_for(&toolchains, workspace))
        .path_dirs(toolchain::bin_dirs_for(&toolchains))
        .env(env)
        .allow_workspace_exec(limits.workspace_scripts)
        .work_user(true)
        .loopback(limits.local_network)
        .egress(limits.egress)
        .timeout(Duration::from_secs(secs)))
}

pub(crate) fn map_error(e: SandboxError) -> ToolError {
    match e {
        SandboxError::NotAllowed(_) => ToolError::InvalidArguments(e.to_string()),
        _ => ToolError::Io(e.to_string()),
    }
}

pub(crate) fn format_output(o: &SandboxOutput, secs: u64) -> String {
    let mut parts = Vec::new();
    if o.timed_out {
        parts.push(format!("Command timed out after {secs}s and was killed."));
    } else {
        let code = match o.exit_code {
            Some(c) => c.to_string(),
            None if o.stdout.len() >= whelk_sandbox::OUTPUT_CAP_BYTES
                || o.stderr.len() >= whelk_sandbox::OUTPUT_CAP_BYTES =>
            {
                format!(
                    "killed after its output passed {} bytes, this tool's cap. Print less, or write to a file in the workspace and read it back.",
                    whelk_sandbox::OUTPUT_CAP_BYTES
                )
            }
            None => "killed by signal".to_string(),
        };
        parts.push(format!("Exit code: {code}"));
    }
    let stdout = cap(&o.stdout);
    let stderr = cap(&o.stderr);
    if !stdout.is_empty() {
        parts.push(format!("stdout:\n{stdout}"));
    }
    if !stderr.is_empty() {
        parts.push(format!("stderr:\n{stderr}"));
    }
    if stdout.is_empty() && stderr.is_empty() {
        parts.push("(no output)".to_string());
    }
    if !matches!(o.exit_code, Some(0)) {
        if let Some(note) = sandbox_note(&stderr) {
            parts.push(note.to_string());
        }
    }
    parts.join("\n")
}

pub(crate) fn sandbox_note(stderr: &str) -> Option<&'static str> {
    if stderr.contains("unable to locate xcodebuild")
        || stderr.contains("xcode-select --switch")
        || stderr.contains("xcode-select -switch")
    {
        return Some(
            "Sandbox note: git here runs through Apple's xcrun shim, and the sandbox blocks the xcodebuild it looks for. If git failed this way, that is the sandbox, not a broken Xcode setup. Do not run xcode-select; report the limit.",
        );
    }
    None
}

fn cap(s: &str) -> String {
    let trimmed = s.trim_end();
    if trimmed.len() <= MAX_OUTPUT_BYTES {
        return trimmed.to_string();
    }
    let mut cut = MAX_OUTPUT_BYTES;
    while !trimmed.is_char_boundary(cut) {
        cut -= 1;
    }
    format!(
        "{}\n… (output truncated at {MAX_OUTPUT_BYTES} bytes)",
        &trimmed[..cut]
    )
}

#[cfg(test)]
mod preview_tests {
    use super::*;
    use crate::Tool;

    #[test]
    fn the_preview_is_the_command_and_where_it_runs() {
        let preview = Bash
            .preview(
                &serde_json::json!({ "command": "ls -la ", "timeout_secs": 5 }),
                Path::new("/tmp/ws"),
            )
            .expect("a preview");
        assert_eq!(preview, "$ ls -la\nin /tmp/ws, 5s timeout");
    }

    #[test]
    fn only_the_xcrun_shim_denial_gets_a_note() {
        let git = SandboxOutput {
            exit_code: Some(71),
            stdout: String::new(),
            stderr: "git: error: unable to locate xcodebuild, please make sure the path is set"
                .to_string(),
            timed_out: false,
        };
        assert!(
            format_output(&git, 30).contains("not a broken Xcode setup"),
            "the xcrun-shim failure is explained"
        );

        let eperm = SandboxOutput {
            exit_code: Some(1),
            stdout: String::new(),
            stderr: "chmod: /etc/hosts: Operation not permitted".to_string(),
            timed_out: false,
        };
        assert!(
            !format_output(&eperm, 30).contains("Sandbox note"),
            "a plain EPERM must not be attributed to the sandbox"
        );

        let clean = SandboxOutput {
            exit_code: Some(0),
            stdout: "hi".to_string(),
            stderr: String::new(),
            timed_out: false,
        };
        assert!(!format_output(&clean, 30).contains("Sandbox note"));
    }

    #[test]
    fn an_output_flood_names_the_cap_instead_of_a_signal() {
        let flood = SandboxOutput {
            exit_code: None,
            stdout: "x".repeat(whelk_sandbox::OUTPUT_CAP_BYTES),
            stderr: String::new(),
            timed_out: false,
        };
        let text = format_output(&flood, 30);
        assert!(text.contains("passed"), "{text}");
        assert!(text.contains("cap"), "{text}");
        let plain = SandboxOutput {
            exit_code: None,
            stdout: String::new(),
            stderr: String::new(),
            timed_out: false,
        };
        assert!(format_output(&plain, 30).contains("killed by signal"));
    }
}
