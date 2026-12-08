use crate::walk::{Filters, WorkspaceFiles};
use crate::{Tool, ToolError};
use serde::Deserialize;
use std::path::Path;

const MAX_PATHS: usize = 500;

#[derive(Deserialize)]
struct Args {
    pattern: String,
    #[serde(default = "dot")]
    path: String,
}

fn dot() -> String {
    ".".to_string()
}

pub struct Glob;

impl Glob {
    pub const NAME: &'static str = "glob";
}

impl Tool for Glob {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn description(&self) -> &'static str {
        "Find workspace files whose path matches a gitignore-style glob, one workspace-relative path per line. It skips hidden files, files that .gitignore names, and build caches such as target/."
    }

    fn parameters_schema(&self) -> serde_json::Value {
        serde_json::json!({
            "type": "object",
            "properties": {
                "pattern": { "type": "string", "description": "A glob such as `*.rs`, `**/Cargo.toml` or `whelk-server/src/*.rs`. A glob with a `/` is relative to the workspace root." },
                "path": { "type": "string", "description": "A workspace-relative directory to search under (defaults to the root)." }
            },
            "required": ["pattern"]
        })
    }

    fn execute(&self, args: &serde_json::Value, workspace: &Path) -> Result<String, ToolError> {
        let args: Args = serde_json::from_value(args.clone())
            .map_err(|e| ToolError::InvalidArguments(e.to_string()))?;
        if args.pattern.trim().is_empty() {
            return Err(ToolError::InvalidArguments(
                "pattern must not be empty".to_string(),
            ));
        }
        let files = WorkspaceFiles::new(
            workspace,
            &Filters {
                path: &args.path,
                glob: Some(&args.pattern),
                file_type: None,
            },
        )?;
        let mut shown: Vec<String> = Vec::new();
        let mut left_out = 0usize;
        for path in files.files() {
            if shown.len() < MAX_PATHS {
                shown.push(files.relative(&path).to_string());
            } else {
                left_out += 1;
            }
        }
        if shown.is_empty() {
            return Ok(format!("No files match {:?}.", args.pattern));
        }
        let mut out = shown.join("\n");
        if left_out > 0 {
            out.push_str(&format!(
                "\n[{left_out} more paths not shown. Narrow the pattern or the path.]"
            ));
        }
        Ok(out)
    }
}
