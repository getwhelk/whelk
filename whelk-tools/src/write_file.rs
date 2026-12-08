use crate::{resolve_in_workspace, Tool, ToolError};
use serde::Deserialize;
use std::path::Path;

const MAX_WRITE_BYTES: usize = 1024 * 1024;

#[derive(Deserialize)]
struct Args {
    path: String,
    content: String,
    #[serde(default)]
    append: bool,
}

pub struct WriteFile;

impl WriteFile {
    pub const NAME: &'static str = "write_file";
}

impl Tool for WriteFile {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn description(&self) -> &'static str {
        "Create or overwrite a UTF-8 text file in the workspace with the given content. For a \
         large file, write it in sections: set append to add each section to the end. Each \
         append is saved on its own, so a stopped turn keeps what you already wrote."
    }

    fn parameters_schema(&self) -> serde_json::Value {
        serde_json::json!({
            "type": "object",
            "properties": {
                "path": { "type": "string", "description": "Workspace-relative path to write." },
                "content": { "type": "string", "description": "The file content, or the next section when append is true." },
                "append": { "type": "boolean", "description": "Add content to the end of the file instead of overwriting it. Use it to write a large file in checkpointed sections. Default false." }
            },
            "required": ["path", "content"]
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
        let args: Args = serde_json::from_value(args.clone())
            .map_err(|e| ToolError::InvalidArguments(e.to_string()))?;
        if args.content.len() > MAX_WRITE_BYTES {
            return Err(ToolError::TooLarge {
                path: args.path.clone(),
                limit: MAX_WRITE_BYTES,
            });
        }
        let path = resolve_in_workspace(workspace, &args.path)?;

        if path.is_dir() {
            return Err(ToolError::InvalidArguments(format!(
                "{} is a directory",
                args.path
            )));
        }
        let before = previous_content(&path);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| ToolError::Io(e.to_string()))?;
        }
        if args.append {
            use std::io::Write;
            let mut file = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&path)
                .map_err(|e| ToolError::Io(e.to_string()))?;
            file.write_all(args.content.as_bytes())
                .map_err(|e| ToolError::Io(e.to_string()))?;
        } else {
            std::fs::write(&path, &args.content).map_err(|e| ToolError::Io(e.to_string()))?;
        }
        let after = if args.append {
            format!("{}{}", before.clone().unwrap_or_default(), args.content)
        } else {
            args.content.clone()
        };
        let part = match before {
            Some(old) => crate::diff::diff_part(&args.path, &old, &after),
            None => crate::ToolResultPart::Diff {
                path: args.path.clone(),
                diff: crate::diff::NO_PATCH_NOTE.to_string(),
            },
        };
        let verb = if args.append { "Appended" } else { "Wrote" };
        Ok(crate::ToolOutput {
            text: format!("{verb} {} bytes to {}.", args.content.len(), args.path),
            parts: vec![part],
        })
    }

    fn preview(&self, args: &serde_json::Value, workspace: &Path) -> Option<String> {
        let args: Args = serde_json::from_value(args.clone()).ok()?;
        let path = resolve_in_workspace(workspace, &args.path).ok()?;
        let verb = if path.is_file() { "Edit" } else { "Create" };
        if crate::diff::file_too_large_to_diff(&path) {
            return Some(format!(
                "{verb} {}: too large to diff ({} bytes to write)",
                args.path,
                args.content.len()
            ));
        }
        let current = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(_) => return None,
        };
        if crate::diff::too_large_to_diff(&current, &args.content) {
            return Some(format!(
                "{verb} {}: too large to diff ({} bytes to write)",
                args.path,
                args.content.len()
            ));
        }
        let diff = crate::diff::unified_diff(&current, &args.content);
        Some(if diff.is_empty() {
            format!("{verb} {} (no change)", args.path)
        } else {
            format!("{verb} {}\n{diff}", args.path)
        })
    }
}

fn previous_content(path: &Path) -> Option<String> {
    if crate::diff::file_too_large_to_diff(path) {
        return None;
    }
    match std::fs::read_to_string(path) {
        Ok(text) => Some(text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(String::new()),
        Err(_) => None,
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
        let p = std::env::temp_dir().join(format!("whelk-wf-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn preview_of_a_new_file_is_all_additions() {
        let w = ws();
        let p = WriteFile
            .preview(
                &serde_json::json!({ "path": "new.txt", "content": "line1\nline2" }),
                &w,
            )
            .unwrap();
        assert!(p.contains("Create new.txt"));
        assert!(p.contains("+ line1") && p.contains("+ line2"));
    }

    #[test]
    fn a_file_too_large_to_diff_is_refused_before_it_is_read() {
        let w = ws();
        std::fs::write(w.join("big.bin"), vec![0xFFu8; 300 * 1024]).unwrap();
        let preview = WriteFile
            .preview(
                &serde_json::json!({ "path": "big.bin", "content": "small" }),
                &w,
            )
            .expect("a card still says what it would write");
        assert!(
            preview.contains("too large to diff") && preview.contains("5 bytes"),
            "a 300 KiB file should not be diffed, and must not be read to find that out"
        );
    }

    #[test]
    fn preview_of_a_small_unreadable_file_is_refused() {
        let w = ws();
        std::fs::write(w.join("logo.png"), vec![0xFFu8; 64]).unwrap();
        assert!(
            WriteFile
                .preview(
                    &serde_json::json!({ "path": "logo.png", "content": "small" }),
                    &w,
                )
                .is_none(),
            "a file that exists and cannot be read must not be previewed as a create"
        );
    }

    #[test]
    fn preview_of_a_directory_is_refused() {
        let w = ws();
        std::fs::create_dir_all(w.join("somedir")).unwrap();
        assert!(
            WriteFile
                .preview(
                    &serde_json::json!({ "path": "somedir", "content": "small" }),
                    &w,
                )
                .is_none(),
            "a directory must not be previewed as a create"
        );
    }

    fn write(w: &Path, content: &str) -> crate::ToolOutput {
        WriteFile
            .run(
                &serde_json::json!({ "path": "f.txt", "content": content }),
                w,
                crate::Limits::default(),
                &*whelk_sandbox::default_sandbox(),
                None,
            )
            .unwrap()
    }

    #[test]
    fn a_write_returns_its_diff_as_a_part() {
        let w = ws();
        let created = write(&w, "one\ntwo\n");
        assert_eq!(created.text, "Wrote 8 bytes to f.txt.");
        assert_eq!(
            created.parts,
            vec![crate::ToolResultPart::Diff {
                path: "f.txt".to_string(),
                diff: "@@ -0,0 +1,2 @@\n+one\n+two".to_string(),
            }]
        );
        let changed = write(&w, "one\nTWO\n");
        assert_eq!(
            changed.parts,
            vec![crate::ToolResultPart::Diff {
                path: "f.txt".to_string(),
                diff: "@@ -1,2 +1,2 @@\n one\n-two\n+TWO".to_string(),
            }]
        );
    }

    #[test]
    fn append_writes_a_large_file_in_checkpointed_sections() {
        let w = ws();
        let first = WriteFile
            .run(
                &serde_json::json!({ "path": "doc.md", "content": "# Title\n" }),
                &w,
                crate::Limits::default(),
                &*whelk_sandbox::default_sandbox(),
                None,
            )
            .unwrap();
        assert_eq!(first.text, "Wrote 8 bytes to doc.md.");
        let second = WriteFile
            .run(
                &serde_json::json!({ "path": "doc.md", "content": "section two\n", "append": true }),
                &w,
                crate::Limits::default(),
                &*whelk_sandbox::default_sandbox(),
                None,
            )
            .unwrap();
        assert_eq!(second.text, "Appended 12 bytes to doc.md.");
        assert_eq!(
            std::fs::read_to_string(w.join("doc.md")).unwrap(),
            "# Title\nsection two\n",
            "each section is saved on its own, so a stop keeps the earlier one"
        );
        match &second.parts[..] {
            [crate::ToolResultPart::Diff { diff, .. }] => {
                assert!(
                    diff.contains("section two"),
                    "the append diff shows the new section: {diff}"
                )
            }
            other => panic!("expected one diff part, got {other:?}"),
        }
    }

    #[test]
    fn a_write_over_a_file_too_large_to_compare_says_so_in_its_part() {
        let w = ws();
        std::fs::write(w.join("f.txt"), "x".repeat(300 * 1024)).unwrap();
        let output = write(&w, "small");
        match &output.parts[..] {
            [crate::ToolResultPart::Diff { diff, .. }] => {
                assert_eq!(diff, crate::diff::NO_PATCH_NOTE)
            }
            other => panic!("expected one diff part, got {other:?}"),
        }
    }

    #[test]
    fn preview_of_an_overwrite_shows_the_diff() {
        let w = ws();
        std::fs::write(w.join("f.txt"), "old line\nkeep").unwrap();
        let p = WriteFile
            .preview(
                &serde_json::json!({ "path": "f.txt", "content": "new line\nkeep" }),
                &w,
            )
            .unwrap();
        assert!(p.contains("Edit f.txt"));
        assert!(p.contains("- old line") && p.contains("+ new line"));
    }
}
