use std::path::{Path, PathBuf};

use serde_json::{json, Value};

pub const NAMESPACE: &str = "io.modelcontextprotocol/skills";
pub const EXTENSION_VERSION: &str = "0.1.0-draft";
pub const URI_SCHEME: &str = "skill://";
pub const SKILL_FILE: &str = "SKILL.md";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Skill {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillFile {
    pub uri: String,
    pub rel_path: String,
    pub mime: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResourceContents {
    pub uri: String,
    pub mime: &'static str,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SkillError {
    BadUri(String),
    NotFound(String),
    Unsafe(String),
    Read(String),
}

impl std::fmt::Display for SkillError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SkillError::BadUri(uri) => write!(
                f,
                "`{uri}` is not a skill resource. Use a `{URI_SCHEME}<skill>/<file>` uri from skills/list."
            ),
            SkillError::NotFound(what) => write!(
                f,
                "No skill resource at `{what}`. Call skills/list to see what the server serves."
            ),
            SkillError::Unsafe(what) => write!(
                f,
                "`{what}` leaves the skills directory. The server serves only its own skill files."
            ),
            SkillError::Read(why) => write!(f, "The server could not read the skill file: {why}"),
        }
    }
}

pub struct SkillStore {
    root: PathBuf,
}

impl SkillStore {
    pub fn open(root: impl Into<PathBuf>) -> Self {
        SkillStore { root: root.into() }
    }

    pub fn list(&self) -> Vec<Skill> {
        let mut skills: Vec<Skill> = Vec::new();
        let Ok(entries) = std::fs::read_dir(&self.root) else {
            return skills;
        };
        for entry in entries.flatten() {
            if !entry.path().is_dir() {
                continue;
            }
            let Some(id) = entry.file_name().to_str().map(str::to_string) else {
                continue;
            };
            if let Some(skill) = self.get(&id) {
                skills.push(skill);
            }
        }
        skills.sort_by(|a, b| a.id.cmp(&b.id));
        skills
    }

    pub fn get(&self, id: &str) -> Option<Skill> {
        if !safe_component(id) {
            return None;
        }
        let manifest = self.root.join(id).join(SKILL_FILE);
        let text = std::fs::read_to_string(&manifest).ok()?;
        Some(parse_skill(id, &text))
    }

    pub fn files(&self, id: &str) -> Vec<SkillFile> {
        if self.get(id).is_none() {
            return Vec::new();
        }
        let dir = self.root.join(id);
        let mut rel_paths: Vec<String> = Vec::new();
        collect_files(&dir, &dir, &mut rel_paths);
        rel_paths.sort_by_key(|rel| skill_file_first(rel));
        rel_paths
            .into_iter()
            .map(|rel_path| SkillFile {
                uri: format!("{URI_SCHEME}{id}/{rel_path}"),
                mime: mime_for(&rel_path),
                rel_path,
            })
            .collect()
    }

    pub fn read(&self, uri: &str) -> Result<ResourceContents, SkillError> {
        let (id, rel) = split_uri(uri)?;
        let path = self.safe_join(&id, &rel)?;
        let text = std::fs::read_to_string(&path).map_err(|e| SkillError::Read(e.to_string()))?;
        Ok(ResourceContents {
            mime: mime_for(&rel),
            uri: uri.to_string(),
            text,
        })
    }

    fn safe_join(&self, id: &str, rel: &str) -> Result<PathBuf, SkillError> {
        if !safe_component(id) {
            return Err(SkillError::Unsafe(format!("{id}/{rel}")));
        }
        let base = self.root.join(id);
        let mut path = base.clone();
        for part in rel.split('/') {
            if part.is_empty() || part == "." {
                continue;
            }
            if part == ".." || part.contains('\\') {
                return Err(SkillError::Unsafe(format!("{id}/{rel}")));
            }
            path.push(part);
        }
        let base = base
            .canonicalize()
            .map_err(|_| SkillError::NotFound(format!("{id}/{rel}")))?;
        let full = path
            .canonicalize()
            .map_err(|_| SkillError::NotFound(format!("{id}/{rel}")))?;
        if !full.starts_with(&base) {
            return Err(SkillError::Unsafe(format!("{id}/{rel}")));
        }
        Ok(full)
    }
}

fn safe_component(name: &str) -> bool {
    !name.is_empty() && name != "." && name != ".." && !name.contains('/') && !name.contains('\\')
}

fn skill_file_first(rel_path: &str) -> (u8, String) {
    let rank = if rel_path == SKILL_FILE { 0 } else { 1 };
    (rank, rel_path.to_string())
}

fn collect_files(base: &Path, dir: &Path, out: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_files(base, &path, out);
        } else if path.is_file() {
            if let Ok(rel) = path.strip_prefix(base) {
                let rel = rel.components().collect::<PathBuf>();
                out.push(rel.to_string_lossy().replace('\\', "/"));
            }
        }
    }
}

fn split_uri(uri: &str) -> Result<(String, String), SkillError> {
    let rest = uri
        .strip_prefix(URI_SCHEME)
        .ok_or_else(|| SkillError::BadUri(uri.to_string()))?;
    let (id, rel) = rest
        .split_once('/')
        .ok_or_else(|| SkillError::BadUri(uri.to_string()))?;
    if id.is_empty() || rel.is_empty() {
        return Err(SkillError::BadUri(uri.to_string()));
    }
    Ok((id.to_string(), rel.to_string()))
}

fn mime_for(rel_path: &str) -> &'static str {
    match rel_path.rsplit('.').next() {
        Some("md") => "text/markdown",
        Some("json") => "application/json",
        Some("sh") => "text/x-shellscript",
        Some("py") => "text/x-python",
        Some("toml") => "application/toml",
        _ => "text/plain",
    }
}

fn parse_skill(id: &str, text: &str) -> Skill {
    let mut name = id.to_string();
    let mut version = String::new();
    let mut description = String::new();
    for (key, value) in front_matter(text) {
        match key.as_str() {
            "name" => name = value,
            "version" => version = value,
            "description" => description = value,
            _ => {}
        }
    }
    Skill {
        id: id.to_string(),
        name,
        version,
        description,
    }
}

fn front_matter(text: &str) -> Vec<(String, String)> {
    let mut lines = text.lines();
    if lines.next().map(str::trim) != Some("---") {
        return Vec::new();
    }
    let mut pairs = Vec::new();
    for line in lines {
        if line.trim() == "---" {
            break;
        }
        if let Some((key, value)) = line.split_once(':') {
            pairs.push((
                key.trim().to_string(),
                value.trim().trim_matches(['"', '\'']).to_string(),
            ));
        }
    }
    pairs
}

pub fn skills_capability() -> Value {
    json!({ NAMESPACE: { "version": EXTENSION_VERSION } })
}

fn skill_json(store: &SkillStore, skill: &Skill) -> Value {
    let files: Vec<Value> = store
        .files(&skill.id)
        .into_iter()
        .map(|file| {
            json!({
                "uri": file.uri,
                "name": file.rel_path,
                "mimeType": file.mime,
            })
        })
        .collect();
    json!({
        "id": skill.id,
        "name": skill.name,
        "version": skill.version,
        "description": skill.description,
        "skill": format!("{URI_SCHEME}{}/{SKILL_FILE}", skill.id),
        "resources": files,
    })
}

pub fn list_result(store: &SkillStore) -> Value {
    let skills: Vec<Value> = store
        .list()
        .iter()
        .map(|skill| skill_json(store, skill))
        .collect();
    json!({ "skills": skills })
}

pub fn get_result(store: &SkillStore, id: &str) -> Option<Value> {
    let skill = store.get(id)?;
    let mut value = skill_json(store, &skill);
    if let Ok(contents) = store.read(&format!("{URI_SCHEME}{id}/{SKILL_FILE}")) {
        value["instructions"] = Value::String(contents.text);
    }
    Some(value)
}

/// The skills block for a session's system prompt.
///
/// With an explicit, non-empty allowlist, it injects the full `SKILL.md` of
/// each named skill that the store holds, so the agent has those skills. With
/// no allowlist (or an empty one), it injects a short name and description
/// listing of every skill, so the agent knows what the server offers without
/// the cost of every full skill.
pub fn session_block(store: &SkillStore, allowlist: Option<&[String]>) -> Option<String> {
    let all = store.list();
    if all.is_empty() {
        return None;
    }
    match allowlist {
        Some(ids) if !ids.is_empty() => {
            let mut bodies: Vec<String> = Vec::new();
            for id in ids {
                let Some(skill) = store.get(id) else {
                    continue;
                };
                let Ok(contents) = store.read(&format!("{URI_SCHEME}{id}/{SKILL_FILE}")) else {
                    continue;
                };
                bodies.push(format!(
                    "## {} ({})\n\n{}",
                    skill.name,
                    skill.id,
                    contents.text.trim()
                ));
            }
            if bodies.is_empty() {
                return None;
            }
            Some(format!(
                "These skills are on for this session. Follow each skill when it fits the task.\n\n{}",
                bodies.join("\n\n")
            ))
        }
        _ => {
            let lines: Vec<String> = all
                .iter()
                .map(|skill| format!("- {}: {}", skill.name, skill.description))
                .collect();
            Some(format!(
                "This server offers these skills. A person turns one on for a session.\n\n{}",
                lines.join("\n")
            ))
        }
    }
}

pub fn resources_list_result(store: &SkillStore) -> Value {
    let mut resources: Vec<Value> = Vec::new();
    for skill in store.list() {
        for file in store.files(&skill.id) {
            resources.push(json!({
                "uri": file.uri,
                "name": file.rel_path,
                "description": format!("{} ({})", skill.name, skill.id),
                "mimeType": file.mime,
            }));
        }
    }
    json!({ "resources": resources })
}

pub fn resource_read_result(store: &SkillStore, uri: &str) -> Result<Value, SkillError> {
    let contents = store.read(uri)?;
    Ok(json!({
        "contents": [{
            "uri": contents.uri,
            "mimeType": contents.mime,
            "text": contents.text,
        }],
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new() -> Self {
            static COUNTER: AtomicU32 = AtomicU32::new(0);
            let n = COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "whelk-skills-test-{}-{}",
                std::process::id(),
                n
            ));
            std::fs::create_dir_all(&path).expect("make temp root");
            TempDir { path }
        }

        fn write(&self, rel: &str, text: &str) {
            let full = self.path.join(rel);
            std::fs::create_dir_all(full.parent().unwrap()).expect("make parents");
            std::fs::write(full, text).expect("write file");
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }

    fn sample(tmp: &TempDir) {
        tmp.write(
            "pr-review/SKILL.md",
            "---\nname: PR review\nversion: 1.2.0\ndescription: Review a diff.\n---\n\n# PR review\n\nRead the diff.\n",
        );
        tmp.write("pr-review/references/checklist.md", "- read tests\n");
        tmp.write("pr-review/scripts/run.sh", "echo hi\n");
    }

    #[test]
    fn parse_front_matter_reads_name_version_and_description() {
        let tmp = TempDir::new();
        sample(&tmp);
        let store = SkillStore::open(&tmp.path);
        let skill = store.get("pr-review").expect("the skill is there");
        assert_eq!(skill.name, "PR review");
        assert_eq!(skill.version, "1.2.0");
        assert_eq!(skill.description, "Review a diff.");
    }

    fn two_skills(tmp: &TempDir) {
        sample(tmp);
        tmp.write(
            "release/SKILL.md",
            "---\nname: Release\nversion: 0.3.0\ndescription: Cut a release.\n---\n\n# Release\n\nTag the build.\n",
        );
    }

    #[test]
    fn session_block_for_an_allowlist_injects_only_those_skill_bodies() {
        let tmp = TempDir::new();
        two_skills(&tmp);
        let store = SkillStore::open(&tmp.path);
        let block = session_block(&store, Some(&["pr-review".to_string()]))
            .expect("the allowlisted skill makes a block");
        assert!(block.contains("Read the diff."), "{block}");
        assert!(block.contains("pr-review"), "{block}");
        assert!(
            !block.contains("Tag the build."),
            "an unlisted skill stays out: {block}"
        );
    }

    #[test]
    fn session_block_with_no_allowlist_lists_every_skill_without_bodies() {
        let tmp = TempDir::new();
        two_skills(&tmp);
        let store = SkillStore::open(&tmp.path);
        let block = session_block(&store, None).expect("a non-empty library makes a listing");
        assert!(block.contains("Review a diff."), "{block}");
        assert!(block.contains("Cut a release."), "{block}");
        assert!(
            !block.contains("Read the diff."),
            "the listing omits the full body: {block}"
        );
    }

    #[test]
    fn session_block_for_an_unknown_id_makes_no_block() {
        let tmp = TempDir::new();
        two_skills(&tmp);
        let store = SkillStore::open(&tmp.path);
        assert!(session_block(&store, Some(&["nope".to_string()])).is_none());
    }

    #[test]
    fn session_block_on_an_empty_library_makes_no_block() {
        let store = SkillStore::open(std::env::temp_dir().join("whelk-skills-empty-session"));
        assert!(session_block(&store, None).is_none());
        assert!(session_block(&store, Some(&["pdf".to_string()])).is_none());
    }

    #[test]
    fn a_folder_with_no_skill_file_is_not_a_skill() {
        let tmp = TempDir::new();
        sample(&tmp);
        tmp.write("notes/README.md", "not a skill\n");
        let store = SkillStore::open(&tmp.path);
        let ids: Vec<String> = store.list().into_iter().map(|s| s.id).collect();
        assert_eq!(ids, vec!["pr-review".to_string()]);
    }

    #[test]
    fn files_lists_the_skill_file_first_then_its_assets() {
        let tmp = TempDir::new();
        sample(&tmp);
        let store = SkillStore::open(&tmp.path);
        let files: Vec<String> = store
            .files("pr-review")
            .into_iter()
            .map(|f| f.rel_path)
            .collect();
        assert_eq!(files.first().map(String::as_str), Some("SKILL.md"));
        assert!(files.contains(&"references/checklist.md".to_string()));
        assert!(files.contains(&"scripts/run.sh".to_string()));
    }

    #[test]
    fn read_returns_the_skill_file_with_a_markdown_mime() {
        let tmp = TempDir::new();
        sample(&tmp);
        let store = SkillStore::open(&tmp.path);
        let contents = store
            .read("skill://pr-review/SKILL.md")
            .expect("the file reads");
        assert_eq!(contents.mime, "text/markdown");
        assert!(contents.text.contains("Read the diff."));
    }

    #[test]
    fn read_refuses_a_path_that_climbs_out_of_the_skills_directory() {
        let tmp = TempDir::new();
        sample(&tmp);
        tmp.write("secret.txt", "do not serve me\n");
        let store = SkillStore::open(&tmp.path);
        let err = store
            .read("skill://pr-review/../../secret.txt")
            .expect_err("a climb is refused");
        assert!(matches!(err, SkillError::Unsafe(_)), "{err}");
    }

    #[test]
    fn read_refuses_a_uri_without_the_skill_scheme() {
        let tmp = TempDir::new();
        sample(&tmp);
        let store = SkillStore::open(&tmp.path);
        let err = store
            .read("file:///etc/passwd")
            .expect_err("a non-skill uri is refused");
        assert!(matches!(err, SkillError::BadUri(_)), "{err}");
    }

    #[test]
    fn a_missing_skills_directory_lists_nothing() {
        let store = SkillStore::open(std::env::temp_dir().join("whelk-skills-does-not-exist"));
        assert!(store.list().is_empty());
    }

    #[test]
    fn the_shipped_skill_library_parses_and_serves_its_skill_file() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("skills");
        let store = SkillStore::open(&root);
        let skills = store.list();
        assert!(
            skills.iter().any(|s| s.id == "whelk-server-admin"),
            "the shipped skill library must include whelk-server-admin: {skills:?}"
        );
        let admin = store.get("whelk-server-admin").expect("the shipped skill");
        assert!(!admin.version.is_empty());
        assert!(!admin.description.is_empty());
        let contents = store
            .read("skill://whelk-server-admin/SKILL.md")
            .expect("the shipped SKILL.md reads");
        assert!(contents.text.contains("Whelk Server admin"));
    }
}
