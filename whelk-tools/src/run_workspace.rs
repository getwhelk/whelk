//! Run the workspace's own build or test, inside the OS sandbox, for a detected
//! toolchain (WHK-1108). A dedicated affordance, distinct from raw shell exec,
//! so a denial is legible: "this workspace has no toolchain" rather than an
//! opaque permission error (RD-1103).
//!
//! The sandbox opens read and exec on only the detected toolchain's install
//! roots (see `whelk_sandbox::toolchain`), never the whole home, and the
//! workspace stays the only writable area. Network is denied, so a build that
//! must fetch will fail; an incremental build or test on an already-fetched
//! repo runs offline.

use crate::bash::{format_output, map_error};
use crate::{Tool, ToolError};
use serde::Deserialize;
use std::path::{Path, PathBuf};
use std::time::Duration;
use whelk_sandbox::toolchain::{self, Toolchain};
use whelk_sandbox::{default_sandbox, Allowlist, CommandSpec};

const DEFAULT_TIMEOUT_SECS: u64 = 300;

#[derive(Deserialize, Default)]
struct Args {
    #[serde(default)]
    toolchain: Option<String>,
    #[serde(default)]
    timeout_secs: Option<u64>,
    #[serde(default)]
    dir: Option<String>,
    #[serde(default)]
    args: Vec<String>,
}

fn dir_of(workspace: &Path, args: &Args) -> Result<PathBuf, ToolError> {
    let Some(dir) = args.dir.as_deref().filter(|dir| !dir.trim().is_empty()) else {
        return Ok(workspace.to_path_buf());
    };
    let resolved = crate::resolve_in_workspace(workspace, dir)?;
    if resolved.is_dir() {
        Ok(resolved)
    } else {
        Err(ToolError::NotFound(dir.to_string()))
    }
}

fn parse_args(args: &serde_json::Value) -> Result<Args, ToolError> {
    if args.is_null() {
        return Ok(Args::default());
    }
    serde_json::from_value(args.clone()).map_err(|e| ToolError::InvalidArguments(e.to_string()))
}

fn toolchain_by_name(name: &str) -> Option<Toolchain> {
    match name.trim().to_ascii_lowercase().as_str() {
        "rust" | "cargo" => Some(Toolchain::Rust),
        "node" | "npm" | "javascript" | "js" => Some(Toolchain::Node),
        "swift" | "xcode" => Some(Toolchain::Swift),
        "gradle" | "android" => Some(Toolchain::Gradle),
        "python" | "python3" => Some(Toolchain::Python),
        _ => None,
    }
}

fn toolchain_label(t: Toolchain) -> &'static str {
    match t {
        Toolchain::Rust => "rust",
        Toolchain::Node => "node",
        Toolchain::Swift => "swift",
        Toolchain::Gradle => "gradle",
        Toolchain::Python => "python",
    }
}

/// The toolchain a call targets: the named one when it is given and declared,
/// else the first one the workspace declares.
fn chosen(workspace: &Path, requested: Option<&str>) -> Result<Toolchain, ToolError> {
    let detected = toolchain::detect(workspace);
    if detected.is_empty() {
        return Err(ToolError::InvalidArguments(
            "no build toolchain here: the workspace has none of Cargo.toml, package.json, \
             Package.swift, build.gradle or a Python project."
                .into(),
        ));
    }
    match requested {
        None => Ok(detected[0]),
        Some(name) => {
            let want = toolchain_by_name(name).ok_or_else(|| {
                ToolError::InvalidArguments(format!(
                    "unknown toolchain `{name}` — use rust, node, swift, gradle or python."
                ))
            })?;
            if detected.contains(&want) {
                Ok(want)
            } else {
                let have: Vec<&str> = detected.iter().copied().map(toolchain_label).collect();
                Err(ToolError::InvalidArguments(format!(
                    "this workspace does not declare {name}; it declares {}.",
                    have.join(", ")
                )))
            }
        }
    }
}

/// Run a canonical toolchain command in the sandbox. `command[0]` is either a
/// program name resolved against the caller's PATH, or a workspace-relative
/// script (`./gradlew`) run under `sh`.
#[allow(clippy::too_many_arguments)]
fn run_command(
    workspace: &Path,
    dir: &Path,
    command: &[&str],
    extra: &[String],
    secs: u64,
    limits: crate::Limits,
    sandbox: &dyn whelk_sandbox::Sandbox,
    stream: Option<&crate::OutputSink>,
) -> Result<String, ToolError> {
    let (program, args): (PathBuf, Vec<String>) = if command[0].starts_with("./") {
        let sh = whelk_sandbox::which("sh")
            .ok_or_else(|| ToolError::Io("sh is not on the sandbox path.".into()))?;
        (sh, command.iter().map(|s| s.to_string()).collect())
    } else {
        let prog = toolchain::detect(dir)
            .into_iter()
            .find_map(|t| toolchain::locate(t, command[0]))
            .or_else(|| whelk_sandbox::which_on_env_path(command[0]))
            .ok_or_else(|| {
                ToolError::Io(format!(
                    "{} is not installed on this host, so its build/test can't run here.",
                    command[0]
                ))
            })?;
        (prog, command[1..].iter().map(|s| s.to_string()).collect())
    };
    let toolchains = toolchain::detect(dir);
    let mut env = toolchain::toolchain_env_for(&toolchains, workspace);
    env.extend(whelk_sandbox::operator_git_identity());

    let mut spec = CommandSpec::new(program, workspace)
        .cwd(dir)
        .args(args)
        .args(extra.iter().cloned())
        .allowlist(Allowlist::coding_defaults().allow_toolchains(&toolchains))
        .read_exec_roots(toolchain::read_exec_roots_for(&toolchains))
        .cache_dirs(toolchain::cache_dirs_for(&toolchains, workspace))
        .path_dirs(toolchain::bin_dirs_for(&toolchains))
        .env(env)
        .allow_workspace_exec(true)
        .work_user(true)
        .loopback(limits.local_network)
        .egress(limits.egress)
        .timeout(Duration::from_secs(secs));
    spec.on_output = stream.cloned();
    let result = sandbox.run(&spec).map_err(map_error)?;
    Ok(format_output(&result, secs))
}

fn schema() -> serde_json::Value {
    serde_json::json!({
        "type": "object",
        "properties": {
            "toolchain": {
                "type": "string",
                "enum": ["rust", "node", "swift", "gradle", "python"],
                "description": "Optional. Which toolchain to use when the workspace declares more than one. Defaults to the first one detected."
            },
            "timeout_secs": {
                "type": "integer",
                "description": "Optional wall-clock cap in seconds (default 300). The server sets the most it allows; a longer value is cut to it."
            },
            "dir": {
                "type": "string",
                "description": "Optional. The folder inside the workspace to run in, for a project below the root, such as android or eval. Defaults to the workspace root."
            },
            "args": {
                "type": "array",
                "items": { "type": "string" },
                "description": "Optional. Extra arguments for the command, such as [\"-p\", \"whelk-server\"] for one cargo package or a test name filter."
            }
        }
    })
}

fn command_line(command: &[&str], extra: &[String]) -> String {
    command
        .iter()
        .map(|part| part.to_string())
        .chain(extra.iter().cloned())
        .collect::<Vec<_>>()
        .join(" ")
}

fn timeout_of(args: &Args, limits: &crate::Limits) -> u64 {
    limits.timeout_secs(args.timeout_secs, DEFAULT_TIMEOUT_SECS)
}

pub struct RunTests;

impl RunTests {
    pub const NAME: &'static str = "run_tests";
}

impl Tool for RunTests {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn description(&self) -> &'static str {
        "Run the workspace's own test suite (cargo test, npm test, swift test, or ./gradlew \
         test), inside an OS sandbox: the filesystem is confined to the workspace plus the \
         toolchain's own install roots, and the network is denied. Returns the exit code, \
         stdout, and stderr, so you can verify a change rather than guess."
    }

    fn parameters_schema(&self) -> serde_json::Value {
        schema()
    }

    fn requires_permission(&self) -> bool {
        true
    }

    fn preview(&self, args: &serde_json::Value, workspace: &Path) -> Option<String> {
        let parsed = parse_args(args).ok()?;
        let dir = dir_of(workspace, &parsed).ok()?;
        let t = chosen(&dir, parsed.toolchain.as_deref()).ok()?;
        Some(format!(
            "{} in {}",
            command_line(t.test_command(), &parsed.args),
            dir.display()
        ))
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
        let parsed = parse_args(args)?;
        let dir = dir_of(workspace, &parsed)?;
        let t = chosen(&dir, parsed.toolchain.as_deref())?;
        run_command(
            workspace,
            &dir,
            t.test_command(),
            &parsed.args,
            timeout_of(&parsed, &limits),
            limits,
            sandbox,
            stream,
        )
        .map(crate::ToolOutput::from)
    }
}

pub struct RunBuild;

impl RunBuild {
    pub const NAME: &'static str = "run_build";
}

impl Tool for RunBuild {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn description(&self) -> &'static str {
        "Build the workspace (cargo build, npm run build, swift build, or ./gradlew build), \
         inside an OS sandbox: the filesystem is confined to the workspace plus the toolchain's \
         own install roots, and the network is denied. Returns the exit code, stdout, and \
         stderr."
    }

    fn parameters_schema(&self) -> serde_json::Value {
        schema()
    }

    fn requires_permission(&self) -> bool {
        true
    }

    fn preview(&self, args: &serde_json::Value, workspace: &Path) -> Option<String> {
        let parsed = parse_args(args).ok()?;
        let dir = dir_of(workspace, &parsed).ok()?;
        let t = chosen(&dir, parsed.toolchain.as_deref()).ok()?;
        Some(format!(
            "{} in {}",
            command_line(t.build_command(), &parsed.args),
            dir.display()
        ))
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
        let parsed = parse_args(args)?;
        let dir = dir_of(workspace, &parsed)?;
        let t = chosen(&dir, parsed.toolchain.as_deref())?;
        run_command(
            workspace,
            &dir,
            t.build_command(),
            &parsed.args,
            timeout_of(&parsed, &limits),
            limits,
            sandbox,
            stream,
        )
        .map(crate::ToolOutput::from)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TempWorkspace {
        path: PathBuf,
    }

    impl TempWorkspace {
        fn with(files: &[&str]) -> Self {
            use std::sync::atomic::{AtomicU64, Ordering};
            static COUNTER: AtomicU64 = AtomicU64::new(0);
            let path = std::env::temp_dir().join(format!(
                "whelk-run-workspace-test-{}-{}",
                std::process::id(),
                COUNTER.fetch_add(1, Ordering::Relaxed),
            ));
            std::fs::create_dir_all(&path).unwrap();
            for f in files {
                std::fs::write(path.join(f), "").unwrap();
            }
            TempWorkspace { path }
        }
    }

    impl Drop for TempWorkspace {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }

    #[test]
    fn no_toolchain_is_a_legible_denial() {
        let ws = TempWorkspace::with(&[]);
        let err = RunTests
            .execute(&serde_json::json!({}), &ws.path)
            .unwrap_err();
        match err {
            ToolError::InvalidArguments(m) => assert!(m.contains("no build toolchain")),
            other => panic!("expected InvalidArguments, got {other:?}"),
        }
    }

    #[test]
    fn a_requested_toolchain_the_workspace_lacks_is_refused() {
        let ws = TempWorkspace::with(&["Cargo.toml"]);
        let err = RunTests
            .execute(&serde_json::json!({ "toolchain": "gradle" }), &ws.path)
            .unwrap_err();
        match err {
            ToolError::InvalidArguments(m) => assert!(m.contains("does not declare gradle")),
            other => panic!("expected InvalidArguments, got {other:?}"),
        }
    }

    #[test]
    fn the_default_toolchain_is_the_first_detected() {
        let ws = TempWorkspace::with(&["Cargo.toml"]);
        assert_eq!(chosen(&ws.path, None).unwrap(), Toolchain::Rust);
    }

    #[test]
    fn the_preview_names_the_canonical_command() {
        let ws = TempWorkspace::with(&["package.json"]);
        let preview = RunTests.preview(&serde_json::json!({}), &ws.path).unwrap();
        assert!(preview.contains("npm test"));
    }
}
