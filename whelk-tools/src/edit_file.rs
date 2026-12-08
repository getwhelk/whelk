use crate::{resolve_in_workspace, Tool, ToolError};
use serde::Deserialize;
use std::path::Path;

#[derive(Deserialize)]
struct Args {
    path: String,
    old_string: Option<String>,
    new_string: Option<String>,
    #[serde(default)]
    replace_all: bool,
    edits: Option<Vec<Edit>>,
}

#[derive(Deserialize)]
struct Edit {
    old_string: String,
    new_string: String,
    #[serde(default)]
    replace_all: bool,
}

impl Args {
    fn parse(args: &serde_json::Value) -> Result<Self, ToolError> {
        serde_json::from_value(args.clone()).map_err(|e| ToolError::InvalidArguments(e.to_string()))
    }

    fn into_edits(self) -> Result<(String, Vec<Edit>), ToolError> {
        let edits = match (self.edits, self.old_string, self.new_string) {
            (Some(edits), None, None) if !edits.is_empty() => edits,
            (None, Some(old_string), Some(new_string)) => vec![Edit {
                old_string,
                new_string,
                replace_all: self.replace_all,
            }],
            _ => return Err(ToolError::InvalidArguments(
                "give either old_string and new_string, or a non-empty edits list, but not both"
                    .to_string(),
            )),
        };
        if edits.iter().any(|edit| edit.old_string.is_empty()) {
            return Err(ToolError::InvalidArguments(
                "old_string must not be empty".to_string(),
            ));
        }
        Ok((self.path, edits))
    }
}

fn apply(content: &str, edits: &[Edit], path: &str) -> Result<String, String> {
    let mut updated = content.to_string();
    for (index, edit) in edits.iter().enumerate() {
        let which = if edits.len() == 1 {
            "old_string".to_string()
        } else {
            format!("edit {} old_string", index + 1)
        };
        updated = match (updated.matches(&edit.old_string).count(), edit.replace_all) {
            (0, _) => return Err(format!("{which} was not found in {path}")),
            (1, _) | (_, true) => updated.replace(&edit.old_string, &edit.new_string),
            (n, false) => {
                return Err(format!(
                    "{which} is not unique in {path} ({n} occurrences). Include more context, or set replace_all"
                ))
            }
        };
    }
    Ok(updated)
}

pub struct EditFile;

impl EditFile {
    pub const NAME: &'static str = "edit_file";
}

impl Tool for EditFile {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn description(&self) -> &'static str {
        "Replace exact text in a workspace file. Give `old_string` and `new_string` for one edit, or `edits` for several edits applied in order. Each `old_string` must occur exactly once unless its `replace_all` is true. If one edit fails, the file is not changed."
    }

    fn parameters_schema(&self) -> serde_json::Value {
        serde_json::json!({
            "type": "object",
            "properties": {
                "path": { "type": "string", "description": "Workspace-relative path to edit." },
                "old_string": { "type": "string", "description": "The exact text to replace. It must occur exactly once unless replace_all is true." },
                "new_string": { "type": "string", "description": "The replacement text." },
                "replace_all": { "type": "boolean", "description": "Replace every occurrence of old_string (defaults to false)." },
                "edits": {
                    "type": "array",
                    "description": "Several edits to apply in order, in place of old_string and new_string.",
                    "items": {
                        "type": "object",
                        "properties": {
                            "old_string": { "type": "string" },
                            "new_string": { "type": "string" },
                            "replace_all": { "type": "boolean" }
                        },
                        "required": ["old_string", "new_string"]
                    }
                }
            },
            "required": ["path"]
        })
    }

    fn requires_permission(&self) -> bool {
        true
    }

    fn execute(&self, args: &serde_json::Value, workspace: &Path) -> Result<String, ToolError> {
        self.run(
            args,
            workspace,
            crate::Limits::default(),
            &*whelk_sandbox::default_sandbox(),
            None,
        )
        .map(|output| output.text)
    }

    fn run(
        &self,
        args: &serde_json::Value,
        workspace: &Path,
        _limits: crate::Limits,
        _sandbox: &dyn whelk_sandbox::Sandbox,
        _stream: Option<&crate::OutputSink>,
    ) -> Result<crate::ToolOutput, ToolError> {
        let (relative, edits) = Args::parse(args)?.into_edits()?;
        let path = resolve_in_workspace(workspace, &relative)?;
        if !path.is_file() {
            return Err(ToolError::NotFound(relative));
        }
        let content = std::fs::read_to_string(&path).map_err(|e| ToolError::Io(e.to_string()))?;
        let updated = apply(&content, &edits, &relative).map_err(ToolError::InvalidArguments)?;
        std::fs::write(&path, &updated).map_err(|e| ToolError::Io(e.to_string()))?;
        Ok(crate::ToolOutput {
            text: format!("Edited {relative}."),
            parts: vec![crate::diff::diff_part(&relative, &content, &updated)],
        })
    }

    fn preview(&self, args: &serde_json::Value, workspace: &Path) -> Option<String> {
        let (relative, edits) = Args::parse(args).ok()?.into_edits().ok()?;
        let path = resolve_in_workspace(workspace, &relative).ok()?;
        if crate::diff::file_too_large_to_diff(&path) {
            return None;
        }
        let current = std::fs::read_to_string(&path).ok()?;
        match apply(&current, &edits, &relative) {
            Ok(updated) => {
                if crate::diff::too_large_to_diff(&current, &updated) {
                    return None;
                }
                let diff = crate::diff::unified_diff(&current, &updated);
                Some(format!("Edit {relative}\n{diff}"))
            }
            Err(why) => Some(format!("Edit {relative}: {why}, so the edit would fail.")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Tool;

    fn ws() -> std::path::PathBuf {
        use std::sync::atomic::{AtomicU32, Ordering};
        static N: AtomicU32 = AtomicU32::new(0);
        let n = N.fetch_add(1, Ordering::SeqCst);
        let p = std::env::temp_dir().join(format!("whelk-ef-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn preview_shows_the_replacement_diff() {
        let w = ws();
        std::fs::write(w.join("f.txt"), "alpha\nbeta\ngamma").unwrap();
        let p = EditFile
            .preview(
                &serde_json::json!({ "path": "f.txt", "old_string": "beta", "new_string": "BETA" }),
                &w,
            )
            .unwrap();
        assert!(p.contains("- beta") && p.contains("+ BETA"), "{p}");
    }

    #[test]
    fn an_edit_returns_its_unified_diff_as_a_part() {
        let w = ws();
        std::fs::write(w.join("f.txt"), "alpha\nbeta\ngamma\n").unwrap();
        let output = EditFile
            .run(
                &serde_json::json!({ "path": "f.txt", "old_string": "beta", "new_string": "BETA" }),
                &w,
                crate::Limits::default(),
                &*whelk_sandbox::default_sandbox(),
                None,
            )
            .unwrap();
        assert_eq!(output.text, "Edited f.txt.");
        assert_eq!(
            output.parts,
            vec![crate::ToolResultPart::Diff {
                path: "f.txt".to_string(),
                diff: "@@ -1,3 +1,3 @@\n alpha\n-beta\n+BETA\n gamma".to_string(),
            }]
        );
        assert_eq!(
            std::fs::read_to_string(w.join("f.txt")).unwrap(),
            "alpha\nBETA\ngamma\n"
        );
    }

    #[test]
    fn preview_flags_a_non_matching_edit() {
        let w = ws();
        std::fs::write(w.join("f.txt"), "hello").unwrap();
        let p = EditFile
            .preview(
                &serde_json::json!({ "path": "f.txt", "old_string": "absent", "new_string": "x" }),
                &w,
            )
            .unwrap();
        assert!(p.contains("not found"), "{p}");
    }
}
