use crate::bash::{format_output, map_error};
use crate::{Tool, ToolError};
use serde::Deserialize;
use std::path::Path;
use std::time::Duration;
use whelk_sandbox::{default_sandbox, CommandSpec};

const DEFAULT_TIMEOUT_SECS: u64 = 30;
const MAX_TIMEOUT_SECS: u64 = 120;
const MAX_CODE_BYTES: usize = 256 * 1024;

#[derive(Deserialize)]
struct Args {
    language: String,
    code: String,
    #[serde(default)]
    timeout_secs: Option<u64>,
}

struct Kernel {
    binary: &'static str,
    ext: &'static str,
}

fn kernel_for(language: &str) -> Option<Kernel> {
    match language.trim().to_ascii_lowercase().as_str() {
        "python" | "python3" | "py" => Some(Kernel {
            binary: "python3",
            ext: "py",
        }),
        "node" | "javascript" | "js" => Some(Kernel {
            binary: "node",
            ext: "js",
        }),
        _ => None,
    }
}

pub struct RunCode;

/// Whether this host can run a snippet at all: python3 or node on the
/// sandbox's search path.
pub fn interpreter_available() -> bool {
    ["python3", "node"]
        .iter()
        .any(|binary| whelk_sandbox::which(binary).is_some())
}

impl RunCode {
    pub const NAME: &'static str = "run_code";
}

impl Tool for RunCode {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn description(&self) -> &'static str {
        "Run a Python or Node snippet in the workspace, inside an OS sandbox \
         (filesystem confined to the workspace, network denied). Files it writes \
         persist in the workspace. Returns the exit code, stdout, and stderr."
    }

    fn preview(&self, args: &serde_json::Value, workspace: &Path) -> Option<String> {
        const SHOWN: usize = 4096;
        let args: Args = serde_json::from_value(args.clone()).ok()?;
        let kernel = kernel_for(&args.language)?;
        let secs = args
            .timeout_secs
            .unwrap_or(DEFAULT_TIMEOUT_SECS)
            .clamp(1, MAX_TIMEOUT_SECS);
        let code = args.code.trim_end();
        let shown = if code.len() <= SHOWN {
            code.to_string()
        } else {
            let mut cut = SHOWN;
            while !code.is_char_boundary(cut) {
                cut -= 1;
            }
            format!("{}\n… ({} more bytes)", &code[..cut], code.len() - cut)
        };
        Some(format!(
            "{} in {}, {secs}s timeout:\n{shown}",
            kernel.binary,
            workspace.display()
        ))
    }

    fn parameters_schema(&self) -> serde_json::Value {
        serde_json::json!({
            "type": "object",
            "properties": {
                "language": {
                    "type": "string",
                    "enum": ["python", "node"],
                    "description": "the interpreter to use"
                },
                "code": { "type": "string", "description": "the source to run" },
                "timeout_secs": {
                    "type": "integer",
                    "description": "Optional wall-clock cap in seconds (default 30, max 120)."
                }
            },
            "required": ["language", "code"]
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
        _stream: Option<&crate::OutputSink>,
    ) -> Result<crate::ToolOutput, ToolError> {
        let egress = limits.egress;
        let args: Args = serde_json::from_value(args.clone())
            .map_err(|e| ToolError::InvalidArguments(e.to_string()))?;
        if args.code.len() > MAX_CODE_BYTES {
            return Err(ToolError::InvalidArguments(format!(
                "code is too large ({} bytes; max {MAX_CODE_BYTES}) — write it to a file and run \
                 that instead.",
                args.code.len()
            )));
        }
        let kernel = kernel_for(&args.language).ok_or_else(|| {
            ToolError::InvalidArguments(format!(
                "unsupported language `{}` — use \"python\" or \"node\".",
                args.language
            ))
        })?;
        let binary = whelk_sandbox::which(kernel.binary).ok_or_else(|| {
            ToolError::Io(format!(
                "{} is not installed on this host, so `run_code` can't use it.",
                kernel.binary
            ))
        })?;
        let secs = args
            .timeout_secs
            .unwrap_or(DEFAULT_TIMEOUT_SECS)
            .clamp(1, MAX_TIMEOUT_SECS);

        let script_name = format!(
            ".whelk-run-{}-{}.{}",
            std::process::id(),
            next_id(),
            kernel.ext
        );
        let staged = Staged::write(workspace.join(&script_name), &args.code)?;

        let spec = CommandSpec::new(binary, workspace)
            .arg(&script_name)
            .egress(egress)
            .work_user(true)
            .timeout(Duration::from_secs(secs));
        let result = sandbox.run(&spec).map_err(map_error);
        drop(staged);

        Ok(format_output(&result?, secs).into())
    }
}

/// The snippet on disk for as long as the run needs it: the file goes when
/// this does, on the early return and the panic as much as on the way out.
struct Staged(std::path::PathBuf);

impl Staged {
    fn write(path: std::path::PathBuf, code: &str) -> Result<Self, ToolError> {
        std::fs::write(&path, code)
            .map_err(|e| ToolError::Io(format!("couldn't stage the snippet: {e}")))?;
        Ok(Staged(path))
    }
}

impl Drop for Staged {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn next_id() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(0);
    N.fetch_add(1, Ordering::Relaxed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ws() -> std::path::PathBuf {
        use std::sync::atomic::{AtomicU32, Ordering};
        static N: AtomicU32 = AtomicU32::new(0);
        let n = N.fetch_add(1, Ordering::SeqCst);
        let p = std::env::temp_dir().join(format!("whelk-runcode-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn rejects_unknown_language() {
        let err = RunCode
            .execute(
                &serde_json::json!({ "language": "ruby", "code": "puts 1" }),
                &ws(),
            )
            .unwrap_err();
        assert!(matches!(err, ToolError::InvalidArguments(ref m) if m.contains("unsupported")));
    }

    #[test]
    fn rejects_oversized_code() {
        let big = "x".repeat(MAX_CODE_BYTES + 1);
        let err = RunCode
            .execute(
                &serde_json::json!({ "language": "python", "code": big }),
                &ws(),
            )
            .unwrap_err();
        assert!(matches!(err, ToolError::InvalidArguments(ref m) if m.contains("too large")));
    }

    #[test]
    fn kernel_mapping() {
        assert_eq!(kernel_for("python").unwrap().binary, "python3");
        assert_eq!(kernel_for("PY").unwrap().binary, "python3");
        assert_eq!(kernel_for("js").unwrap().ext, "js");
        assert!(kernel_for("cobol").is_none());
    }
}

#[cfg(test)]
mod preview_tests {
    use super::*;
    use crate::Tool;

    #[test]
    fn the_preview_names_the_interpreter_and_shows_the_code() {
        let preview = RunCode
            .preview(
                &serde_json::json!({ "language": "py", "code": "print(1)\n" }),
                Path::new("/tmp/ws"),
            )
            .expect("a preview");
        assert_eq!(preview, "python3 in /tmp/ws, 30s timeout:\nprint(1)");
    }

    #[test]
    fn a_long_snippet_is_cut_and_says_how_much_is_left() {
        let code = "x".repeat(5000);
        let preview = RunCode
            .preview(
                &serde_json::json!({ "language": "node", "code": code }),
                Path::new("/tmp/ws"),
            )
            .expect("a preview");
        assert!(preview.contains("… (904 more bytes)"), "{preview}");
    }
}
