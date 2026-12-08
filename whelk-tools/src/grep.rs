use crate::walk::{Filters, WorkspaceFiles};
use crate::{Tool, ToolError};
use regex::{Regex, RegexBuilder};
use serde::Deserialize;
use std::io::{BufRead, BufReader};
use std::path::Path;

const DEFAULT_MAX_RESULTS: usize = 100;
const MAX_RESULTS: usize = 500;
const MAX_LINE_CHARS: usize = 300;

#[derive(Deserialize)]
struct Args {
    query: String,
    #[serde(default = "dot")]
    path: String,
    glob: Option<String>,
    #[serde(rename = "type")]
    file_type: Option<String>,
    #[serde(default)]
    case_insensitive: bool,
    max_results: Option<usize>,
}

fn dot() -> String {
    ".".to_string()
}

pub struct Grep;

impl Grep {
    pub const NAME: &'static str = "grep";
}

impl Tool for Grep {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn description(&self) -> &'static str {
        "Grep the workspace files for a regular expression, returning matches as `path:line: text`. It skips hidden files, files that .gitignore names, and build caches such as target/, but it reads a file that path names. This searches the workspace on disk, not the internet."
    }

    fn parameters_schema(&self) -> serde_json::Value {
        serde_json::json!({
            "type": "object",
            "properties": {
                "query": { "type": "string", "description": "A Rust regular expression, matched against each line. Escape `.`, `(`, `[` and `{` to match them literally." },
                "path": { "type": "string", "description": "A workspace-relative directory or file to grep (defaults to the root)." },
                "glob": { "type": "string", "description": "Grep only files that match this gitignore-style glob, for example `*.rs` or `whelk-server/src/**/*.rs`. A glob with a `/` is relative to the workspace root." },
                "type": { "type": "string", "description": "Grep only files of this type, for example rust, swift, kotlin, py, ts or md." },
                "case_insensitive": { "type": "boolean", "description": "Ignore case (defaults to false)." },
                "max_results": { "type": "integer", "description": format!("Cap on matches returned (defaults to {DEFAULT_MAX_RESULTS}, at most {MAX_RESULTS}).") }
            },
            "required": ["query"]
        })
    }

    fn execute(&self, args: &serde_json::Value, workspace: &Path) -> Result<String, ToolError> {
        let args: Args = serde_json::from_value(args.clone())
            .map_err(|e| ToolError::InvalidArguments(e.to_string()))?;
        if args.query.is_empty() {
            return Err(ToolError::InvalidArguments(
                "query must not be empty".to_string(),
            ));
        }
        let pattern = RegexBuilder::new(&args.query)
            .case_insensitive(args.case_insensitive)
            .build()
            .map_err(|e| {
                ToolError::InvalidArguments(format!("query is not a valid regular expression: {e}"))
            })?;
        let cap = args
            .max_results
            .unwrap_or(DEFAULT_MAX_RESULTS)
            .clamp(1, MAX_RESULTS);
        let files = WorkspaceFiles::new(
            workspace,
            &Filters {
                path: &args.path,
                glob: args.glob.as_deref(),
                file_type: args.file_type.as_deref(),
            },
        )?;

        let mut shown: Vec<String> = Vec::new();
        let mut left_out = 0usize;
        for path in files.files() {
            let rel = files.relative(&path).to_string();
            grep_file(&path, &pattern, |number, line| {
                if shown.len() < cap {
                    shown.push(format!("{rel}:{number}: {}", clip(line.trim())));
                } else {
                    left_out += 1;
                }
            });
        }

        if shown.is_empty() {
            return Ok(format!("No matches for {:?}.", args.query));
        }
        let mut out = shown.join("\n");
        if left_out > 0 {
            let noun = if left_out == 1 { "match" } else { "matches" };
            out.push_str(&format!(
                "\n[{left_out} more {noun} not shown. Narrow the query, path, glob or type, or raise max_results.]"
            ));
        }
        Ok(out)
    }
}

fn grep_file(path: &Path, pattern: &Regex, mut on_match: impl FnMut(usize, &str)) {
    let Ok(file) = std::fs::File::open(path) else {
        return;
    };
    let mut reader = BufReader::new(file);
    if reader.fill_buf().map_or(true, |head| head.contains(&0)) {
        return;
    }
    let mut buf = Vec::new();
    let mut number = 0;
    loop {
        buf.clear();
        match reader.read_until(b'\n', &mut buf) {
            Ok(0) | Err(_) => return,
            Ok(_) => {}
        }
        if buf.contains(&0) {
            return;
        }
        number += 1;
        let line = String::from_utf8_lossy(&buf);
        let line = line.trim_end_matches(['\n', '\r']);
        if pattern.is_match(line) {
            on_match(number, line);
        }
    }
}

fn clip(line: &str) -> String {
    match line.char_indices().nth(MAX_LINE_CHARS) {
        None => line.to_string(),
        Some((cut, _)) => format!("{}…", &line[..cut]),
    }
}
