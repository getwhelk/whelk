use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::{Mutex, OnceLock};

use serde::{Deserialize, Serialize};

use crate::{Connector, ConnectorError, ConnectorTool};

const DEFAULT_LIMIT: usize = 5;
const MAX_LIMIT: usize = 50;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Fact {
    id: u64,
    text: String,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    parent_id: Option<u64>,
    #[serde(default)]
    created_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    embedding: Option<Vec<f32>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MemoryEntry {
    pub id: u64,
    pub text: String,
    pub tags: Vec<String>,
    pub parent_id: Option<u64>,
    pub created_at: i64,
}

impl From<&Fact> for MemoryEntry {
    fn from(f: &Fact) -> Self {
        MemoryEntry {
            id: f.id,
            text: f.text.clone(),
            tags: f.tags.clone(),
            parent_id: f.parent_id,
            created_at: f.created_at,
        }
    }
}

fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn descendants_of(id: u64, facts: &[Fact]) -> std::collections::HashSet<u64> {
    let mut doomed = std::collections::HashSet::new();
    doomed.insert(id);
    let mut changed = true;
    while changed {
        changed = false;
        for f in facts {
            if let Some(parent) = f.parent_id {
                if doomed.contains(&parent) && doomed.insert(f.id) {
                    changed = true;
                }
            }
        }
    }
    doomed
}

#[derive(Debug, Clone)]
struct EmbedConfig {
    url: String,
    model: String,
}

pub struct MemoryConnector {
    path: PathBuf,
    embed: Option<EmbedConfig>,
    embed_off_perimeter: bool,
    curl: String,
}

fn store_lock() -> &'static Mutex<()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
}

impl MemoryConnector {
    pub fn from_env() -> Self {
        let path = std::env::var("WHELK_MEMORY_PATH")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(default_memory_path);
        let embed = std::env::var("WHELK_EMBED_URL")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .map(|url| EmbedConfig {
                url,
                model: std::env::var("WHELK_EMBED_MODEL")
                    .ok()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| "nomic-embed-text".to_string()),
            });
        let embed_off_perimeter = embed
            .as_ref()
            .is_some_and(|c| crate::egress_guard::url_is_off_perimeter(&c.url));
        MemoryConnector {
            path,
            embed,
            embed_off_perimeter,
            curl: "curl".to_string(),
        }
    }

    pub fn at(path: PathBuf) -> Self {
        let mut connector = Self::from_env();
        connector.path = path;
        connector
    }

    pub fn default_path() -> PathBuf {
        default_memory_path()
    }

    #[cfg(test)]
    fn with(path: PathBuf, embed: Option<EmbedConfig>, curl: impl Into<String>) -> Self {
        let embed_off_perimeter = embed
            .as_ref()
            .is_some_and(|c| crate::egress_guard::url_is_off_perimeter(&c.url));
        MemoryConnector {
            path,
            embed,
            embed_off_perimeter,
            curl: curl.into(),
        }
    }

    fn load(&self) -> Result<Vec<Fact>, ConnectorError> {
        let file = match std::fs::File::open(&self.path) {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(ConnectorError::Failed(format!("open memory store: {e}"))),
        };
        let mut facts = Vec::new();
        for line in std::io::BufReader::new(file).lines() {
            let line = line.map_err(|e| ConnectorError::Failed(format!("read memory: {e}")))?;
            if line.trim().is_empty() {
                continue;
            }
            if let Ok(f) = serde_json::from_str::<Fact>(&line) {
                facts.push(f);
            }
        }
        Ok(facts)
    }

    fn save(&self, facts: &[Fact]) -> Result<(), ConnectorError> {
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir)
                .map_err(|e| ConnectorError::Failed(format!("create memory dir: {e}")))?;
        }
        let mut body = String::new();
        for f in facts {
            body.push_str(
                &serde_json::to_string(f).map_err(|e| ConnectorError::Failed(e.to_string()))?,
            );
            body.push('\n');
        }
        let tmp = self.path.with_extension("jsonl.tmp");
        std::fs::write(&tmp, body)
            .map_err(|e| ConnectorError::Failed(format!("write memory: {e}")))?;
        std::fs::rename(&tmp, &self.path)
            .map_err(|e| ConnectorError::Failed(format!("commit memory: {e}")))?;
        Ok(())
    }

    fn embed_or_warn(&self, text: &str) -> Option<Vec<f32>> {
        match self.embed(text) {
            Ok(embedding) => embedding,
            Err(failure) => {
                eprintln!(
                    "whelk memory: the embeddings endpoint (WHELK_EMBED_URL) did not answer, \
                     so this call falls back to keyword matching: {failure}"
                );
                None
            }
        }
    }

    fn embed(&self, text: &str) -> Result<Option<Vec<f32>>, ConnectorError> {
        let Some(cfg) = &self.embed else {
            return Ok(None);
        };
        let request = serde_json::json!({ "model": cfg.model, "input": text }).to_string();
        let url = format!("{}/embeddings", cfg.url.trim_end_matches('/'));
        let guard = crate::egress_guard::curl_guard_args(&url).map_err(ConnectorError::Failed)?;
        let mut child = crate::child_env::command(&self.curl)
            .args(&guard)
            .args([
                "-sS",
                "--proto",
                "=http,https",
                "--connect-timeout",
                "5",
                "--max-time",
                "30",
                "-H",
                "Content-Type: application/json",
                "--data",
                "@-",
                &url,
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| ConnectorError::Failed(format!("run curl for embeddings: {e}")))?;
        child
            .stdin
            .take()
            .ok_or_else(|| ConnectorError::Failed("curl stdin".into()))?
            .write_all(request.as_bytes())
            .map_err(|e| ConnectorError::Failed(format!("write embeddings request: {e}")))?;
        let out = child
            .wait_with_output()
            .map_err(|e| ConnectorError::Failed(format!("embeddings: {e}")))?;
        if !out.status.success() {
            return Err(ConnectorError::Failed(
                "the embeddings endpoint (WHELK_EMBED_URL) returned an error — check it's an \
                 OpenAI-compatible /embeddings server."
                    .into(),
            ));
        }
        let v: serde_json::Value = serde_json::from_slice(&out.stdout)
            .map_err(|e| ConnectorError::Failed(format!("parse embeddings response: {e}")))?;
        let embedding = v
            .get("data")
            .and_then(|d| d.get(0))
            .and_then(|e| e.get("embedding"))
            .and_then(|e| e.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|x| x.as_f64().map(|f| f as f32))
                    .collect::<Vec<f32>>()
            })
            .filter(|e| !e.is_empty())
            .ok_or_else(|| {
                ConnectorError::Failed("embeddings response had no embedding vector".into())
            })?;
        Ok(Some(embedding))
    }

    fn remember(&self, args: &serde_json::Value) -> Result<String, ConnectorError> {
        let text = args
            .get("text")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let tags: Vec<String> = args
            .get("tags")
            .and_then(|v| v.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|t| t.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        let parent_id = args.get("parent").and_then(|v| v.as_u64());
        let entry = self.add(&text, tags, parent_id)?;
        Ok(format!("Remembered (id {}).", entry.id))
    }

    pub fn add(
        &self,
        text: &str,
        tags: Vec<String>,
        parent_id: Option<u64>,
    ) -> Result<MemoryEntry, ConnectorError> {
        let text = text.trim().to_string();
        if text.is_empty() {
            return Err(ConnectorError::Failed("`text` is required.".into()));
        }
        let embedding = self.embed_or_warn(&text);
        let _guard = store_lock().lock().unwrap();
        let mut facts = self.load()?;
        if let Some(parent) = parent_id {
            if !facts.iter().any(|f| f.id == parent) {
                return Err(ConnectorError::Failed(format!(
                    "no memory with id {parent} to link this to. Call `list` to see the ids, or \
                     drop `parent` to store it as a root fact."
                )));
            }
        }
        let id = facts.iter().map(|f| f.id).max().unwrap_or(0) + 1;
        let fact = Fact {
            id,
            text,
            tags,
            parent_id,
            created_at: now_secs(),
            embedding,
        };
        facts.push(fact.clone());
        self.save(&facts)?;
        Ok(MemoryEntry::from(&fact))
    }

    pub fn edit(&self, id: u64, text: &str) -> Result<MemoryEntry, ConnectorError> {
        let text = text.trim().to_string();
        if text.is_empty() {
            return Err(ConnectorError::Failed("`text` is required.".into()));
        }
        let embedding = self.embed_or_warn(&text);
        let _guard = store_lock().lock().unwrap();
        let mut facts = self.load()?;
        let Some(fact) = facts.iter_mut().find(|f| f.id == id) else {
            return Err(ConnectorError::Failed(format!(
                "no memory with id {id} to edit. Call `list` to see the ids."
            )));
        };
        fact.text = text;
        fact.embedding = embedding;
        let updated = MemoryEntry::from(&*fact);
        self.save(&facts)?;
        Ok(updated)
    }

    fn recall(&self, args: &serde_json::Value) -> Result<String, ConnectorError> {
        let query = args
            .get("query")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        if query.is_empty() {
            return Err(ConnectorError::Failed("`query` is required.".into()));
        }
        let limit = clamp_limit(args.get("limit").and_then(|v| v.as_u64()));
        let facts = {
            let _guard = store_lock().lock().unwrap();
            self.load()?
        };
        if facts.is_empty() {
            return Ok("No memories yet.".into());
        }
        let ranked = self.ranked(&query, &facts);
        if ranked.is_empty() {
            return Ok("No relevant memories.".into());
        }
        let out = ranked
            .iter()
            .take(limit)
            .map(|f| format_fact(f))
            .collect::<Vec<_>>()
            .join("\n");
        Ok(out)
    }

    fn ranked<'a>(&self, query: &str, facts: &'a [Fact]) -> Vec<&'a Fact> {
        let query_embedding = self.embed_or_warn(query);
        let mut scored: Vec<(f32, &'a Fact)> = facts
            .iter()
            .map(|f| {
                let score = match (&query_embedding, &f.embedding) {
                    (Some(q), Some(e)) if q.len() == e.len() => cosine(q, e),
                    _ => keyword_score(query, &f.text),
                };
                (score, f)
            })
            .filter(|(s, _)| *s > 0.0)
            .collect();
        scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
        scored.into_iter().map(|(_, f)| f).collect()
    }

    pub fn relevant(&self, query: &str, char_budget: usize) -> Vec<String> {
        let query = query.trim();
        if query.is_empty() || char_budget == 0 {
            return Vec::new();
        }
        let facts = {
            let _guard = store_lock().lock().unwrap();
            match self.load() {
                Ok(facts) => facts,
                Err(_) => return Vec::new(),
            }
        };
        let mut out = Vec::new();
        let mut used = 0;
        for fact in self.ranked(query, &facts) {
            let line = format_fact(fact);
            if used + line.len() > char_budget && !out.is_empty() {
                break;
            }
            used += line.len();
            out.push(line);
        }
        out
    }

    fn list(&self, args: &serde_json::Value) -> Result<String, ConnectorError> {
        let limit = clamp_limit(args.get("limit").and_then(|v| v.as_u64()));
        let facts = {
            let _guard = store_lock().lock().unwrap();
            self.load()?
        };
        if facts.is_empty() {
            return Ok("No memories yet.".into());
        }
        let out = facts
            .iter()
            .rev()
            .take(limit)
            .map(format_fact)
            .collect::<Vec<_>>()
            .join("\n");
        Ok(out)
    }

    fn forget(&self, args: &serde_json::Value) -> Result<String, ConnectorError> {
        let id = args
            .get("id")
            .and_then(|v| v.as_u64())
            .ok_or_else(|| ConnectorError::Failed("`id` (a number) is required.".into()))?;
        let removed = self.forget_cascade(id)?;
        if removed.is_empty() {
            return Ok(format!("No memory with id {id}."));
        }
        let derived = removed.len() - 1;
        if derived == 0 {
            Ok(format!("Forgot id {id}."))
        } else {
            Ok(format!(
                "Forgot id {id} and {derived} derived {}.",
                if derived == 1 { "memory" } else { "memories" }
            ))
        }
    }

    pub fn entries(&self) -> Result<Vec<MemoryEntry>, ConnectorError> {
        let facts = {
            let _guard = store_lock().lock().unwrap();
            self.load()?
        };
        Ok(facts.iter().rev().map(MemoryEntry::from).collect())
    }

    pub fn forget_cascade(&self, id: u64) -> Result<Vec<u64>, ConnectorError> {
        let _guard = store_lock().lock().unwrap();
        let mut facts = self.load()?;
        if !facts.iter().any(|f| f.id == id) {
            return Ok(Vec::new());
        }
        let doomed = descendants_of(id, &facts);
        facts.retain(|f| !doomed.contains(&f.id));
        self.save(&facts)?;
        let mut removed: Vec<u64> = doomed.into_iter().collect();
        removed.sort_unstable();
        Ok(removed)
    }
}

impl Connector for MemoryConnector {
    fn egress(&self) -> crate::egress_guard::HostPolicy {
        crate::egress_guard::HostPolicy::Configured
    }

    fn id(&self) -> &str {
        "memory"
    }

    fn badged(&self) -> bool {
        self.embed_off_perimeter
    }

    fn tools(&self) -> Vec<ConnectorTool> {
        let s = |name: &str, description: &str, schema: serde_json::Value| ConnectorTool {
            name: name.to_string(),
            description: description.to_string(),
            parameters_schema: schema,
            requires_permission: false,
            reaches_third_party: self.embed_off_perimeter,
            cost_micros: None,
        };
        vec![
            s(
                "remember",
                "Save a durable fact to the user's local memory for later recall.",
                serde_json::json!({
                    "type": "object",
                    "properties": {
                        "text": { "type": "string", "description": "the fact to remember" },
                        "tags": { "type": "array", "items": { "type": "string" } },
                        "parent": {
                            "type": "integer",
                            "description": "the id of the memory this one is derived from. \
                             Forgetting the parent also forgets this fact."
                        }
                    },
                    "required": ["text"]
                }),
            ),
            s(
                "recall",
                "Recall relevant facts from the user's local memory (semantic when an \
                 embeddings model is configured, else keyword).",
                serde_json::json!({
                    "type": "object",
                    "properties": {
                        "query": { "type": "string", "description": "what to recall" },
                        "limit": { "type": "integer", "description": "max results (default 5)" }
                    },
                    "required": ["query"]
                }),
            ),
            s(
                "list",
                "List the most recent stored memories (id + text).",
                serde_json::json!({
                    "type": "object",
                    "properties": { "limit": { "type": "integer" } }
                }),
            ),
            s(
                "forget",
                "Delete a stored memory by its id, and every memory derived from it.",
                serde_json::json!({
                    "type": "object",
                    "properties": { "id": { "type": "integer" } },
                    "required": ["id"]
                }),
            ),
        ]
    }

    fn call(&self, tool: &str, args: &serde_json::Value) -> Result<String, ConnectorError> {
        match tool {
            "remember" => self.remember(args),
            "recall" => self.recall(args),
            "list" => self.list(args),
            "forget" => self.forget(args),
            other => Err(ConnectorError::UnknownTool(other.to_string())),
        }
    }
}

fn default_memory_path() -> PathBuf {
    let base = std::env::var("HOME")
        .ok()
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    base.join(".whelk").join("memory.jsonl")
}

fn clamp_limit(requested: Option<u64>) -> usize {
    requested
        .map(|n| (n as usize).clamp(1, MAX_LIMIT))
        .unwrap_or(DEFAULT_LIMIT)
}

fn format_fact(f: &Fact) -> String {
    if f.tags.is_empty() {
        format!("[{}] {}", f.id, f.text)
    } else {
        format!("[{}] {} (tags: {})", f.id, f.text, f.tags.join(", "))
    }
}

fn cosine(a: &[f32], b: &[f32]) -> f32 {
    if a.len() != b.len() {
        return 0.0;
    }
    let dot: f32 = a.iter().zip(b).map(|(x, y)| x * y).sum();
    let na: f32 = a.iter().map(|x| x * x).sum::<f32>().sqrt();
    let nb: f32 = b.iter().map(|x| x * x).sum::<f32>().sqrt();
    if na == 0.0 || nb == 0.0 {
        0.0
    } else {
        dot / (na * nb)
    }
}

fn keyword_score(query: &str, text: &str) -> f32 {
    let hay = text.to_lowercase();
    let tokens: Vec<&str> = query
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| t.len() > 1)
        .collect();
    if tokens.is_empty() {
        return 0.0;
    }
    let hits = tokens
        .iter()
        .filter(|t| hay.contains(&t.to_lowercase()))
        .count();
    hits as f32 / tokens.len() as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_path() -> PathBuf {
        use std::sync::atomic::{AtomicU32, Ordering};
        static N: AtomicU32 = AtomicU32::new(0);
        let n = N.fetch_add(1, Ordering::SeqCst);
        std::env::temp_dir().join(format!("whelk-mem-{}-{n}.jsonl", std::process::id()))
    }

    #[test]
    fn an_embeddings_endpoint_at_the_metadata_address_is_refused() {
        let m = MemoryConnector::with(
            temp_path(),
            Some(EmbedConfig {
                url: "http://169.254.169.254".into(),
                model: "m".into(),
            }),
            "curl",
        );
        let err = m.embed("x").unwrap_err();
        assert!(
            matches!(err, ConnectorError::Failed(ref m) if m.contains("cloud-metadata")),
            "{err:?}"
        );
    }

    #[test]
    fn remember_list_forget_roundtrip_keyword() {
        let path = temp_path();
        let m = MemoryConnector::with(path.clone(), None, "curl");
        assert!(m
            .call(
                "remember",
                &serde_json::json!({ "text": "Duncan prefers rebase workflow" })
            )
            .unwrap()
            .contains("id 1"));
        m.call(
            "remember",
            &serde_json::json!({ "text": "the hub binds loopback + VPN" }),
        )
        .unwrap();

        let out = m
            .call("recall", &serde_json::json!({ "query": "rebase" }))
            .unwrap();
        assert!(out.contains("rebase workflow"), "{out}");
        assert!(!out.contains("loopback"), "{out}");

        let out = m.call("list", &serde_json::json!({})).unwrap();
        assert!(out.contains("[1]") && out.contains("[2]"));

        assert!(m
            .call("forget", &serde_json::json!({ "id": 1 }))
            .unwrap()
            .contains("Forgot id 1"));
        let out = m.call("list", &serde_json::json!({})).unwrap();
        assert!(!out.contains("[1]") && out.contains("[2]"));

        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn add_then_edit_changes_the_text_and_keeps_the_id() {
        let path = temp_path();
        let m = MemoryConnector::with(path.clone(), None, "curl");
        let made = m.add("the first text", vec![], None).unwrap();
        let edited = m.edit(made.id, "the second text").unwrap();
        assert_eq!(edited.id, made.id);
        assert_eq!(edited.text, "the second text");
        let entries = m.entries().unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].text, "the second text");
        assert!(m.edit(9999, "no such id").is_err());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn persists_across_connector_instances() {
        let path = temp_path();
        MemoryConnector::with(path.clone(), None, "curl")
            .call("remember", &serde_json::json!({ "text": "a durable fact" }))
            .unwrap();
        let out = MemoryConnector::with(path.clone(), None, "curl")
            .call("recall", &serde_json::json!({ "query": "durable" }))
            .unwrap();
        assert!(out.contains("a durable fact"), "{out}");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn relevant_returns_ranked_lines_within_a_budget() {
        let path = temp_path();
        let m = MemoryConnector::with(path.clone(), None, "curl");
        m.call(
            "remember",
            &serde_json::json!({ "text": "dg prefers the rebase workflow" }),
        )
        .unwrap();
        m.call(
            "remember",
            &serde_json::json!({ "text": "the cat naps at noon" }),
        )
        .unwrap();

        let hits = m.relevant("rebase workflow", 10_000);
        assert!(
            hits.iter().any(|line| line.contains("rebase workflow")),
            "{hits:?}"
        );
        assert!(
            !hits.iter().any(|line| line.contains("cat naps")),
            "an unrelated fact is not relevant: {hits:?}"
        );

        assert_eq!(
            m.relevant("rebase workflow", 1).len(),
            1,
            "a tiny budget keeps at least the first ranked line and stops"
        );
        assert!(
            m.relevant("   ", 10_000).is_empty(),
            "an empty query recalls nothing"
        );
        assert!(
            m.relevant("rebase", 0).is_empty(),
            "a zero budget recalls nothing"
        );
        let _ = std::fs::remove_file(&path);
    }

    #[cfg(unix)]
    #[test]
    fn recall_ranks_by_vector_similarity() {
        let path = temp_path();
        let marker = std::sync::Arc::new(std::sync::Mutex::new(std::path::PathBuf::new()));
        let seen = std::sync::Arc::clone(&marker);
        let out = crate::stub_process::with_stub(
            "embed",
            "echo ran >> \"$0.called\"\n\
             body=$(cat)\n\
             if echo \"$body\" | grep -qE 'cat|feline'; then \
               printf '{\"data\":[{\"embedding\":[1.0,0.0]}]}'; \
             else \
               printf '{\"data\":[{\"embedding\":[0.0,1.0]}]}'; fi\n",
            |stub| {
                *seen.lock().unwrap() =
                    std::path::PathBuf::from(format!("{}.called", stub.display()));
                let embed = Some(EmbedConfig {
                    url: "http://localhost:9999".into(),
                    model: "test".into(),
                });
                let m =
                    MemoryConnector::with(path.clone(), embed, stub.to_string_lossy().to_string());
                m.call(
                    "remember",
                    &serde_json::json!({ "text": "a fluffy cat naps" }),
                )?;
                m.call(
                    "remember",
                    &serde_json::json!({ "text": "a loud dog barks" }),
                )?;
                m.call(
                    "recall",
                    &serde_json::json!({ "query": "feline companion", "limit": 1 }),
                )
            },
        )
        .unwrap();
        let called = marker.lock().unwrap().clone();
        assert!(
            called.exists(),
            "the embeddings stub never ran, so this proved nothing about vectors"
        );
        let _ = std::fs::remove_file(&called);
        assert!(
            out.contains("fluffy cat"),
            "vector recall picked the cat fact: {out}"
        );
        assert!(!out.contains("loud dog"), "{out}");

        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn input_validation_and_unknown_tool() {
        let m = MemoryConnector::with(temp_path(), None, "curl");
        assert!(m.call("remember", &serde_json::json!({})).is_err());
        assert!(m.call("recall", &serde_json::json!({})).is_err());
        assert!(m.call("forget", &serde_json::json!({})).is_err());
        assert!(matches!(
            m.call("wat", &serde_json::json!({})),
            Err(ConnectorError::UnknownTool(_))
        ));
    }

    #[test]
    fn forget_removes_the_entry_and_every_derived_entry() {
        let path = temp_path();
        let m = MemoryConnector::with(path.clone(), None, "curl");
        m.call("remember", &serde_json::json!({ "text": "root" }))
            .unwrap();
        m.call(
            "remember",
            &serde_json::json!({ "text": "child", "parent": 1 }),
        )
        .unwrap();
        m.call(
            "remember",
            &serde_json::json!({ "text": "grandchild", "parent": 2 }),
        )
        .unwrap();
        m.call("remember", &serde_json::json!({ "text": "sibling" }))
            .unwrap();

        let msg = m.call("forget", &serde_json::json!({ "id": 1 })).unwrap();
        assert!(msg.contains("2 derived"), "{msg}");

        let left = m.entries().unwrap();
        assert_eq!(left.len(), 1, "only the sibling survives: {left:?}");
        assert_eq!(left[0].id, 4);

        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn remember_refuses_a_parent_that_does_not_exist() {
        let path = temp_path();
        let m = MemoryConnector::with(path.clone(), None, "curl");
        let err = m
            .call(
                "remember",
                &serde_json::json!({ "text": "orphan", "parent": 99 }),
            )
            .unwrap_err();
        assert!(
            matches!(err, ConnectorError::Failed(ref s) if s.contains("id 99")),
            "{err:?}"
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn entries_are_newest_first_and_carry_lineage_and_time() {
        let path = temp_path();
        let m = MemoryConnector::with(path.clone(), None, "curl");
        m.call(
            "remember",
            &serde_json::json!({ "text": "root", "tags": ["a"] }),
        )
        .unwrap();
        m.call(
            "remember",
            &serde_json::json!({ "text": "child", "parent": 1 }),
        )
        .unwrap();

        let entries = m.entries().unwrap();
        assert_eq!(entries[0].id, 2);
        assert_eq!(entries[0].parent_id, Some(1));
        assert_eq!(entries[1].id, 1);
        assert_eq!(entries[1].tags, vec!["a".to_string()]);
        assert!(entries[0].created_at > 0, "created_at is stamped");

        assert!(
            m.forget_cascade(7).unwrap().is_empty(),
            "unknown id removes nothing"
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn an_old_entry_without_lineage_fields_still_loads() {
        let path = temp_path();
        std::fs::write(&path, "{\"id\":1,\"text\":\"from an older build\"}\n").unwrap();
        let m = MemoryConnector::with(path.clone(), None, "curl");
        let entries = m.entries().unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].parent_id, None);
        assert_eq!(entries[0].created_at, 0);
        assert!(m
            .call("forget", &serde_json::json!({ "id": 1 }))
            .unwrap()
            .contains("Forgot id 1"));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn cosine_basics() {
        assert!((cosine(&[1.0, 0.0], &[1.0, 0.0]) - 1.0).abs() < 1e-6);
        assert!(cosine(&[1.0, 0.0], &[0.0, 1.0]).abs() < 1e-6);
        assert_eq!(cosine(&[1.0], &[1.0, 0.0]), 0.0);
    }

    #[test]
    fn a_cloud_embedding_endpoint_is_badged() {
        let cloud = MemoryConnector::with(
            temp_path(),
            Some(EmbedConfig {
                url: "https://api.openai.com/v1".into(),
                model: "text-embedding-3-small".into(),
            }),
            "curl",
        );
        assert!(
            cloud.badged(),
            "a cloud embeddings endpoint has to be badged"
        );
    }

    #[test]
    fn a_local_embedding_endpoint_is_not_badged() {
        for url in [
            "http://localhost:9999",
            "http://127.0.0.1:11434",
            "http://192.168.1.10:1234",
            "http://mac-studio.local:1234",
            "http://mac-studio.tail1a2b.ts.net:11434",
            "http://mac-studio:1234",
            "http://ollama:11434",
            "localhost:11434",
        ] {
            let local = MemoryConnector::with(
                temp_path(),
                Some(EmbedConfig {
                    url: url.into(),
                    model: "nomic-embed-text".into(),
                }),
                "curl",
            );
            assert!(
                !local.badged(),
                "{url} is in-perimeter and must not be badged"
            );
        }
        let none = MemoryConnector::with(temp_path(), None, "curl");
        assert!(!none.badged(), "no endpoint means no egress and no badge");
    }

    #[test]
    #[cfg(unix)]
    fn an_embedding_outage_degrades_to_keyword_rather_than_failing() {
        let path = temp_path();
        let out = crate::stub_process::with_stub("embed", "exit 7\n", |stub| {
            let m = MemoryConnector::with(
                path.clone(),
                Some(EmbedConfig {
                    url: "http://localhost:9999".into(),
                    model: "test".into(),
                }),
                stub.to_string_lossy().to_string(),
            );
            m.call(
                "remember",
                &serde_json::json!({ "text": "a fluffy cat naps" }),
            )
            .expect("a dead embeddings endpoint must not fail remember");
            m.call("recall", &serde_json::json!({ "query": "cat" }))
        })
        .expect("a dead embeddings endpoint must not fail recall");
        assert!(
            out.contains("fluffy cat"),
            "keyword recall should still find it: {out}"
        );
    }

    #[test]
    #[cfg(unix)]
    fn changing_the_embedding_model_does_not_empty_memory() {
        let path = temp_path();
        let markers = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let seen = std::sync::Arc::clone(&markers);
        let out = crate::stub_process::with_stubs(
            &[
                (
                    "embed-two",
                    "echo ran >> \"$0.called\"\nprintf '{\"data\":[{\"embedding\":[1.0,0.0]}]}'\n",
                ),
                (
                    "embed-three",
                    "echo ran >> \"$0.called\"\nprintf '{\"data\":[{\"embedding\":[1.0,0.0,0.0]}]}'\n",
                ),
            ],
            |stubs| {
                *seen.lock().unwrap() = stubs
                    .iter()
                    .map(|s| std::path::PathBuf::from(format!("{}.called", s.display())))
                    .collect();
                let old = MemoryConnector::with(
                    path.clone(),
                    Some(EmbedConfig {
                        url: "http://localhost:9999".into(),
                        model: "two".into(),
                    }),
                    stubs[0].to_string_lossy().to_string(),
                );
                old.call(
                    "remember",
                    &serde_json::json!({ "text": "a fluffy cat naps" }),
                )?;

                let new = MemoryConnector::with(
                    path.clone(),
                    Some(EmbedConfig {
                        url: "http://localhost:9999".into(),
                        model: "three".into(),
                    }),
                    stubs[1].to_string_lossy().to_string(),
                );
                new.call("recall", &serde_json::json!({ "query": "cat" }))
            },
        )
        .unwrap();
        let called = markers.lock().unwrap().clone();
        assert!(
            called.len() == 2 && called.iter().all(|m| m.exists()),
            "an embeddings stub never ran, so no vector was stored and the \
             dimension mismatch this test guards was never exercised"
        );
        for marker in &called {
            let _ = std::fs::remove_file(marker);
        }
        assert!(
            out.contains("fluffy cat"),
            "a fact stored under the old model must still be findable: {out}"
        );
    }
}
