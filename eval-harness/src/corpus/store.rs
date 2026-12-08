use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;
use serde_json::{json, Value};

use crate::corpus::types::{Candidate, Exclusions};
use crate::util::regex_js;

pub fn default_root() -> PathBuf {
    let home = std::env::var("HOME").unwrap_or_default();
    Path::new(&home).join(".whelk").join("eval-corpus")
}

pub type InsideWorkTree<'a> = Box<dyn Fn(&Path) -> bool + 'a>;

pub fn git_inside_work_tree(dir: &Path) -> bool {
    let mut at = dir.to_path_buf();
    loop {
        if at.join(".git").exists() {
            return true;
        }
        match at.parent() {
            Some(up) if up != at => at = up.to_path_buf(),
            _ => return false,
        }
    }
}

pub fn nearest_existing(path: &Path) -> PathBuf {
    let mut at = path.to_path_buf();
    while !at.exists() {
        match at.parent() {
            Some(up) if up != at => at = up.to_path_buf(),
            _ => break,
        }
    }
    at
}

fn absolute(path: &str) -> PathBuf {
    let p = Path::new(path);
    if p.is_absolute() {
        p.to_path_buf()
    } else {
        std::env::current_dir().unwrap_or_default().join(p)
    }
}

pub fn corpus_root(inside_work_tree: &InsideWorkTree) -> Result<PathBuf, String> {
    let configured = std::env::var("WHELK_EVAL_CORPUS")
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty());
    let root = match configured {
        Some(path) => absolute(&path),
        None => default_root(),
    };
    if inside_work_tree(&nearest_existing(&root)) {
        return Err(format!(
            "The corpus root {} is inside a git work tree, so a commit could publish private data. Set WHELK_EVAL_CORPUS to a directory outside every repository, for example ~/.whelk/eval-corpus.",
            root.display()
        ));
    }
    Ok(root)
}

pub fn corpus_root_default() -> Result<PathBuf, String> {
    let inside: InsideWorkTree = Box::new(git_inside_work_tree);
    corpus_root(&inside)
}

pub struct Dirs {
    pub candidates: PathBuf,
    pub approved: PathBuf,
    pub rejected: PathBuf,
    pub reports: PathBuf,
    pub cache: PathBuf,
    pub exclude: PathBuf,
}

pub fn dirs(root: &Path) -> Dirs {
    Dirs {
        candidates: root.join("candidates"),
        approved: root.join("approved"),
        rejected: root.join("rejected"),
        reports: root.join("reports"),
        cache: root.join("cache"),
        exclude: root.join("exclude.json"),
    }
}

pub fn safe_name(id: &str) -> String {
    id.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '-'
            }
        })
        .collect()
}

pub fn read_json_dir<T: DeserializeOwned>(dir: &Path) -> Vec<T> {
    if !dir.exists() {
        return Vec::new();
    }
    let mut names: Vec<String> = match std::fs::read_dir(dir) {
        Ok(entries) => entries
            .filter_map(|e| e.ok())
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|n| n.ends_with(".json"))
            .collect(),
        Err(_) => return Vec::new(),
    };
    names.sort();
    let mut out = Vec::new();
    for name in names {
        if let Ok(text) = std::fs::read_to_string(dir.join(&name)) {
            if let Ok(value) = serde_json::from_str::<T>(&text) {
                out.push(value);
            }
        }
    }
    out
}

pub fn ids_in(dir: &Path) -> std::collections::HashSet<String> {
    read_json_dir::<Value>(dir)
        .into_iter()
        .filter_map(|v| v.get("id").and_then(Value::as_str).map(str::to_string))
        .collect()
}

fn set_mode(path: &Path, mode: u32) {
    if let Ok(meta) = std::fs::metadata(path) {
        let mut perms = meta.permissions();
        perms.set_mode(mode);
        let _ = std::fs::set_permissions(path, perms);
    }
}

pub fn write_json(dir: &Path, id: &str, value: &Value) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    set_mode(dir, 0o700);
    let path = dir.join(format!("{}.json", safe_name(id)));
    let json = serde_json::to_string_pretty(value).unwrap_or_default();
    std::fs::write(&path, format!("{json}\n"))?;
    set_mode(&path, 0o600);
    Ok(path)
}

pub fn remove_json(dir: &Path, id: &str) {
    let _ = std::fs::remove_file(dir.join(format!("{}.json", safe_name(id))));
}

pub fn load_exclusions(path: &Path) -> Exclusions {
    if !path.exists() {
        return Exclusions::default();
    }
    let value: Value = std::fs::read_to_string(path)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or(Value::Null);
    let list = |key: &str| {
        value
            .get(key)
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default()
    };
    Exclusions {
        conversations: list("conversations"),
        sessions: list("sessions"),
        words: list("words"),
    }
}

pub fn save_exclusions(path: &Path, exclusions: &Exclusions) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
        set_mode(parent, 0o700);
    }
    let value = json!({
        "conversations": exclusions.conversations,
        "sessions": exclusions.sessions,
        "words": exclusions.words,
    });
    let json = serde_json::to_string_pretty(&value).unwrap_or_default();
    std::fs::write(path, format!("{json}\n"))?;
    set_mode(path, 0o600);
    Ok(())
}

pub fn candidate_text(candidate: &Candidate) -> String {
    match candidate {
        Candidate::ClaudeAi(c) => {
            let mut parts = vec![c.title.clone()];
            parts.extend(c.messages.iter().map(|m| m.text.clone()));
            parts.join("\n")
        }
        Candidate::ClaudeCode(w) => [w.title.clone(), w.prompt.clone()].join("\n"),
    }
}

fn word_matches(word: &str, text: &str) -> bool {
    let escaped = regex::escape(word.trim());
    let pattern = format!("(^|[^\\p{{L}}\\p{{N}}]){escaped}($|[^\\p{{L}}\\p{{N}}])");
    regex_js(&pattern, Some("iu"))
        .map(|re| re.is_match(text))
        .unwrap_or(false)
}

pub fn excluded_by(candidate: &Candidate, exclusions: &Exclusions) -> Option<&'static str> {
    if let Candidate::ClaudeCode(w) = candidate {
        if exclusions.sessions.contains(&w.session_id) {
            return Some("session");
        }
    }
    if let Candidate::ClaudeAi(c) = candidate {
        if exclusions.conversations.contains(&c.conversation_id) {
            return Some("conversation");
        }
    }
    let text = candidate_text(candidate);
    if exclusions
        .words
        .iter()
        .any(|w| !w.trim().is_empty() && word_matches(w, &text))
    {
        return Some("word");
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::corpus::types::{ChatCandidate, ChatTurn};

    fn chat(id: &str, title: &str, text: &str) -> Candidate {
        Candidate::ClaudeAi(ChatCandidate {
            id: id.into(),
            kind: "fact".into(),
            title: title.into(),
            prompt: text.into(),
            when: None,
            chars: text.len(),
            turns: 1,
            conversation_id: id.into(),
            messages: vec![ChatTurn {
                role: "user".into(),
                text: text.into(),
            }],
            kept_answer: false,
        })
    }

    #[test]
    fn word_exclusion_matches_on_a_whole_word() {
        let c = chat("ai-1", "secret plans", "about the secret project");
        let excl = Exclusions {
            words: vec!["secret".into()],
            ..Default::default()
        };
        assert_eq!(excluded_by(&c, &excl), Some("word"));
        let excl2 = Exclusions {
            words: vec!["cret".into()],
            ..Default::default()
        };
        assert_eq!(excluded_by(&c, &excl2), None);
    }

    #[test]
    fn conversation_id_exclusion() {
        let c = chat("ai-9", "t", "hello");
        let excl = Exclusions {
            conversations: vec!["ai-9".into()],
            ..Default::default()
        };
        assert_eq!(excluded_by(&c, &excl), Some("conversation"));
    }

    #[test]
    fn safe_name_keeps_only_safe_characters() {
        assert_eq!(safe_name("cc/sess:1"), "cc-sess-1");
    }
}
