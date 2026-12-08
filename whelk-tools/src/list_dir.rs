use crate::{resolve_in_workspace, Tool, ToolError};
use serde::Deserialize;
use std::path::Path;

const MAX_ENTRIES: usize = 500;

#[derive(Deserialize)]
struct Args {
    #[serde(default = "dot")]
    path: String,
}

fn dot() -> String {
    ".".to_string()
}

pub struct ListDir;

impl ListDir {
    pub const NAME: &'static str = "list_dir";
}

impl Tool for ListDir {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn description(&self) -> &'static str {
        "List the entries of a directory in the workspace (directories end with `/`)."
    }

    fn parameters_schema(&self) -> serde_json::Value {
        serde_json::json!({
            "type": "object",
            "properties": {
                "path": {
                    "type": "string",
                    "description": "Workspace-relative directory (defaults to the workspace root)."
                }
            }
        })
    }

    fn execute(&self, args: &serde_json::Value, workspace: &Path) -> Result<String, ToolError> {
        let args: Args = serde_json::from_value(args.clone())
            .map_err(|e| ToolError::InvalidArguments(e.to_string()))?;
        let dir = resolve_in_workspace(workspace, &args.path)?;

        let meta = std::fs::metadata(&dir).map_err(|_| ToolError::NotFound(args.path.clone()))?;
        if !meta.is_dir() {
            return Err(ToolError::NotFound(format!(
                "{} is not a directory",
                args.path
            )));
        }

        let mut entries: Vec<String> = Vec::new();
        for entry in std::fs::read_dir(&dir).map_err(|e| ToolError::Io(e.to_string()))? {
            let entry = entry.map_err(|e| ToolError::Io(e.to_string()))?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let is_dir = entry.path().is_dir();
            entries.push(if is_dir { format!("{name}/") } else { name });
        }
        entries.sort();
        let truncated = entries.len() > MAX_ENTRIES;
        entries.truncate(MAX_ENTRIES);

        if entries.is_empty() {
            return Ok("(empty directory)".to_string());
        }
        let mut out = entries.join("\n");
        if truncated {
            out.push_str(&format!("\n… (truncated at {MAX_ENTRIES} entries)"));
        }
        Ok(out)
    }
}
