use crate::{resolve_in_workspace, Tool, ToolError};
use serde::Deserialize;
use std::io::{BufRead, BufReader};
use std::path::Path;

const DEFAULT_LINES: usize = 2000;
const MAX_WINDOW_BYTES: usize = 128 * 1024;
const MAX_LINE_CHARS: usize = 2000;

#[derive(Deserialize)]
struct Args {
    path: String,
    offset: Option<usize>,
    limit: Option<usize>,
}

pub struct ReadFile;

impl ReadFile {
    pub const NAME: &'static str = "read_file";
}

impl Tool for ReadFile {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn description(&self) -> &'static str {
        "Read a UTF-8 text file of any size from the workspace, one window of lines at a time. Each line starts with its line number and a tab, which are not part of the file. The last line gives the range shown, the total line count, and the offset of the next range."
    }

    fn parameters_schema(&self) -> serde_json::Value {
        serde_json::json!({
            "type": "object",
            "properties": {
                "path": { "type": "string", "description": "Workspace-relative path to the file." },
                "offset": { "type": "integer", "description": "The 1-based line number to start at (defaults to 1)." },
                "limit": {
                    "type": "integer",
                    "description": format!(
                        "The number of lines to read (defaults to {DEFAULT_LINES}, which is also the maximum). A window also stops at {} KB.",
                        MAX_WINDOW_BYTES / 1024
                    )
                }
            },
            "required": ["path"]
        })
    }

    fn execute(&self, args: &serde_json::Value, workspace: &Path) -> Result<String, ToolError> {
        let args: Args = serde_json::from_value(args.clone())
            .map_err(|e| ToolError::InvalidArguments(e.to_string()))?;
        let path = resolve_in_workspace(workspace, &args.path)?;
        let meta = std::fs::metadata(&path).map_err(|_| ToolError::NotFound(args.path.clone()))?;
        if !meta.is_file() {
            return Err(ToolError::NotFound(args.path.clone()));
        }
        let first = args.offset.unwrap_or(1).max(1);
        let limit = args.limit.unwrap_or(DEFAULT_LINES).clamp(1, DEFAULT_LINES);
        let file = std::fs::File::open(&path).map_err(|e| ToolError::Io(e.to_string()))?;
        let window = read_window(BufReader::new(file), first, limit)
            .map_err(|e| ToolError::Io(e.to_string()))?
            .ok_or_else(|| {
                ToolError::Io(format!(
                    "{} is not UTF-8 text and can't be read.",
                    args.path
                ))
            })?;
        render(&args.path, first, window)
    }
}

struct Window {
    lines: Vec<String>,
    total: usize,
}

fn read_window(
    mut reader: impl BufRead,
    first: usize,
    limit: usize,
) -> std::io::Result<Option<Window>> {
    let mut lines = Vec::new();
    let mut bytes = 0;
    let mut full = false;
    let mut total = 0;
    let mut buf = Vec::new();
    loop {
        buf.clear();
        if reader.read_until(b'\n', &mut buf)? == 0 {
            break;
        }
        total += 1;
        if total < first || full {
            continue;
        }
        let Ok(text) = std::str::from_utf8(&buf) else {
            return Ok(None);
        };
        let line = clip(text.trim_end_matches(['\n', '\r']));
        if !lines.is_empty() && bytes + line.len() > MAX_WINDOW_BYTES {
            full = true;
            continue;
        }
        bytes += line.len();
        lines.push(line);
        full = lines.len() == limit;
    }
    Ok(Some(Window { lines, total }))
}

fn clip(line: &str) -> String {
    match line.char_indices().nth(MAX_LINE_CHARS) {
        None => line.to_string(),
        Some((cut, _)) => format!(
            "{}… [line cut: {} more characters]",
            &line[..cut],
            line[cut..].chars().count()
        ),
    }
}

fn render(path: &str, first: usize, window: Window) -> Result<String, ToolError> {
    if window.total == 0 {
        return Ok(format!("[{path} is empty.]"));
    }
    if window.lines.is_empty() {
        return Err(ToolError::InvalidArguments(format!(
            "offset {first} is past the end of {path}, which has {} lines",
            window.total
        )));
    }
    let last = first + window.lines.len() - 1;
    let mut out = String::new();
    for (i, line) in window.lines.iter().enumerate() {
        out.push_str(&format!("{:>6}\t{line}\n", first + i));
    }
    let next = if last < window.total {
        format!("Read the next range with offset {}.", last + 1)
    } else {
        "This is the end of the file.".to_string()
    };
    out.push_str(&format!(
        "[Lines {first}-{last} of {} in {path}. {next}]",
        window.total
    ));
    Ok(out)
}
