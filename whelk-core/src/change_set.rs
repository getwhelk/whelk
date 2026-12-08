use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct ChangedFile {
    pub path: String,
    pub status: String,
    pub staged: bool,
    pub unstaged: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct ChangeSet {
    #[serde(default)]
    pub branch: Option<String>,
    #[serde(default)]
    pub repo: Option<String>,
    #[serde(default)]
    pub files: Vec<ChangedFile>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum StageState {
    Staged,
    Unstaged,
    Partial,
}

impl StageState {
    pub fn wire(self) -> &'static str {
        match self {
            StageState::Staged => "staged",
            StageState::Unstaged => "unstaged",
            StageState::Partial => "partial",
        }
    }

    fn of(files: &[&ChangedFile]) -> Self {
        if files.iter().all(|f| f.staged && !f.unstaged) {
            StageState::Staged
        } else if files.iter().all(|f| !f.staged) {
            StageState::Unstaged
        } else {
            StageState::Partial
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ChangeRow {
    pub path: String,
    pub name: String,
    pub depth: u32,
    pub folder: bool,
    pub status: String,
    pub stage: StageState,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct GitRef {
    pub name: String,
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    pub current: bool,
}

#[uniffi::export]
pub fn decode_change_set(body: String) -> Option<ChangeSet> {
    serde_json::from_str(&body).ok()
}

#[uniffi::export]
pub fn decode_refs(body: String) -> Option<Vec<GitRef>> {
    #[derive(Deserialize)]
    struct Wrap {
        #[serde(default)]
        refs: Vec<GitRef>,
    }
    serde_json::from_str::<Wrap>(&body)
        .ok()
        .map(|wrap| wrap.refs)
}

#[uniffi::export]
pub fn filter_refs(refs: Vec<GitRef>, query: String) -> Vec<GitRef> {
    let needle = query.trim().to_lowercase();
    if needle.is_empty() {
        return refs;
    }
    refs.into_iter()
        .filter(|git_ref| {
            git_ref.name.to_lowercase().contains(&needle)
                || git_ref
                    .path
                    .as_deref()
                    .is_some_and(|path| path.to_lowercase().contains(&needle))
        })
        .collect()
}

#[uniffi::export]
pub fn change_rows(files: Vec<ChangedFile>) -> Vec<ChangeRow> {
    let mut sorted: Vec<&ChangedFile> = files.iter().collect();
    sorted.sort_by_key(|file| sort_key(&file.path));
    let mut rows = Vec::new();
    let mut open: Vec<&str> = Vec::new();
    for file in &sorted {
        let parts: Vec<&str> = file.path.split('/').collect();
        let folders = &parts[..parts.len() - 1];
        let shared = open.iter().zip(folders).take_while(|(a, b)| a == b).count();
        open.truncate(shared);
        for (depth, name) in folders.iter().enumerate().skip(shared) {
            open.push(name);
            let prefix = folders[..=depth].join("/");
            let under: Vec<&ChangedFile> = sorted
                .iter()
                .copied()
                .filter(|f| f.path.starts_with(&format!("{prefix}/")))
                .collect();
            rows.push(ChangeRow {
                path: prefix,
                name: name.to_string(),
                depth: depth as u32,
                folder: true,
                status: String::new(),
                stage: StageState::of(&under),
            });
        }
        rows.push(ChangeRow {
            path: file.path.clone(),
            name: parts[parts.len() - 1].to_string(),
            depth: folders.len() as u32,
            folder: false,
            status: file.status.clone(),
            stage: StageState::of(&[file]),
        });
    }
    rows
}

fn sort_key(path: &str) -> Vec<(bool, String)> {
    let parts: Vec<&str> = path.split('/').collect();
    let last = parts.len() - 1;
    parts
        .iter()
        .enumerate()
        .map(|(i, part)| (i == last, part.to_string()))
        .collect()
}

pub fn parse_porcelain(raw: &str) -> Vec<ChangedFile> {
    let mut fields = raw.split('\0').filter(|field| !field.is_empty());
    let mut files = Vec::new();
    while let Some(entry) = fields.next() {
        if entry.len() < 4 {
            continue;
        }
        let (index, tree) = (entry.as_bytes()[0], entry.as_bytes()[1]);
        if index == b'R' || index == b'C' {
            fields.next();
        }
        let untracked = index == b'?';
        if index == b'!' {
            continue;
        }
        files.push(ChangedFile {
            path: entry[3..].to_string(),
            status: status_of(index, tree).to_string(),
            staged: !untracked && index != b' ',
            unstaged: untracked || tree != b' ',
        });
    }
    files
}

fn status_of(index: u8, tree: u8) -> &'static str {
    match (index, tree) {
        (b'?', _) => "untracked",
        (b'A', _) => "added",
        (b'R', _) => "renamed",
        (b'D', _) | (_, b'D') => "deleted",
        _ => "modified",
    }
}
