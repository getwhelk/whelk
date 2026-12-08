#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ParsedFileDiff {
    pub file: String,
    pub patch: String,
    pub additions: u32,
    pub deletions: u32,
    pub status: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum PatchLineKind {
    Header,
    Addition,
    Deletion,
    Meta,
    Context,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PatchLine {
    pub text: String,
    pub kind: PatchLineKind,
}

#[uniffi::export]
pub fn parse_unified_diff(raw: String) -> Vec<ParsedFileDiff> {
    let mut sections: Vec<Vec<&str>> = Vec::new();
    for line in raw.split('\n') {
        if line.starts_with("diff --git ") {
            sections.push(vec![line]);
        } else if let Some(current) = sections.last_mut() {
            current.push(line);
        }
    }
    sections.iter().filter_map(|s| file_diff(s)).collect()
}

fn file_diff(section: &[&str]) -> Option<ParsedFileDiff> {
    let header = *section.first()?;

    let mut status = "modified";
    let mut new_path: Option<String> = None;
    let mut old_path: Option<String> = None;
    let mut additions: u32 = 0;
    let mut deletions: u32 = 0;

    let mut in_hunks = false;
    for line in section.iter().skip(1) {
        if line.starts_with("@@ ") {
            in_hunks = true;
        } else if !in_hunks && line.starts_with("new file") {
            status = "added";
        } else if !in_hunks && line.starts_with("deleted file") {
            status = "deleted";
        } else if !in_hunks && line.starts_with("+++ ") {
            new_path = path_from_marker(line, "+++ ");
        } else if !in_hunks && line.starts_with("--- ") {
            old_path = path_from_marker(line, "--- ");
        } else if line.starts_with('+') {
            additions += 1;
        } else if line.starts_with('-') {
            deletions += 1;
        }
    }

    let file = new_path
        .or(old_path)
        .or_else(|| path_from_git_header(header))?;
    if file.is_empty() {
        return None;
    }

    Some(ParsedFileDiff {
        file,
        patch: section.join("\n"),
        additions,
        deletions,
        status: status.to_string(),
    })
}

fn path_from_marker(line: &str, prefix: &str) -> Option<String> {
    let mut value = &line[prefix.len()..];
    if let Some(tab) = value.find('\t') {
        value = &value[..tab];
    }
    if value == "/dev/null" {
        return None;
    }
    let value = value
        .strip_prefix("a/")
        .or_else(|| value.strip_prefix("b/"))
        .unwrap_or(value);
    if value.is_empty() {
        None
    } else {
        Some(value.to_string())
    }
}

fn path_from_git_header(header: &str) -> Option<String> {
    let index = header.find(" b/")?;
    let value = &header[index + 3..];
    if value.is_empty() {
        None
    } else {
        Some(value.to_string())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct DiffHunk {
    pub index: u32,
    pub header: String,
    pub patch: String,
    pub additions: u32,
    pub deletions: u32,
}

#[uniffi::export]
pub fn split_hunks(patch: String) -> Vec<DiffHunk> {
    let mut lines: Vec<&str> = patch.split('\n').collect();
    if lines.last() == Some(&"") {
        lines.pop();
    }
    let Some(first) = lines.iter().position(|line| line.starts_with("@@ ")) else {
        return Vec::new();
    };
    let preamble = &lines[..first];
    let mut hunks: Vec<DiffHunk> = Vec::new();
    let mut body: Vec<&str> = Vec::new();
    for line in &lines[first..] {
        if line.starts_with("@@ ") && !body.is_empty() {
            hunks.push(build_hunk(hunks.len() as u32, preamble, &body));
            body.clear();
        }
        body.push(line);
    }
    if !body.is_empty() {
        hunks.push(build_hunk(hunks.len() as u32, preamble, &body));
    }
    hunks
}

fn build_hunk(index: u32, preamble: &[&str], body: &[&str]) -> DiffHunk {
    let mut additions = 0;
    let mut deletions = 0;
    for line in body.iter().skip(1) {
        if line.starts_with('+') {
            additions += 1;
        } else if line.starts_with('-') {
            deletions += 1;
        }
    }
    let mut patch: String = preamble
        .iter()
        .chain(body.iter())
        .map(|line| format!("{line}\n"))
        .collect();
    patch.truncate(patch.trim_end_matches('\n').len());
    patch.push('\n');
    DiffHunk {
        index,
        header: body[0].to_string(),
        patch,
        additions,
        deletions,
    }
}

#[uniffi::export]
pub fn classify_patch(patch: String) -> Vec<PatchLine> {
    let lines: Vec<&str> = patch.split('\n').collect();
    let git_style = lines.iter().any(|l| l.starts_with("@@"));
    let mut seen_hunk = false;
    lines
        .into_iter()
        .map(|line| {
            let kind = if line.starts_with("@@") {
                seen_hunk = true;
                PatchLineKind::Header
            } else if git_style && !seen_hunk {
                PatchLineKind::Header
            } else if line.starts_with('\\') {
                PatchLineKind::Meta
            } else if line.starts_with('+') {
                PatchLineKind::Addition
            } else if line.starts_with('-') {
                PatchLineKind::Deletion
            } else {
                PatchLineKind::Context
            };
            PatchLine {
                text: line.to_string(),
                kind,
            }
        })
        .collect()
}

#[uniffi::export]
pub fn looks_like_diff(text: String) -> bool {
    text.split('\n')
        .any(|l| l.starts_with("+ ") || l.starts_with("- ") || l.starts_with("@@"))
}
