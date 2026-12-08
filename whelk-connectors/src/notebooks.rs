use std::io::Write;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

use serde::{Deserialize, Serialize};

use crate::{Connector, ConnectorError, ConnectorTool};

fn store_lock() -> &'static Mutex<()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
}

static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

const CHUNK_CHARS: usize = 800;
const DEFAULT_LIMIT: usize = 5;
const MAX_LIMIT: usize = 20;
const MAX_FILE_BYTES: u64 = 5 * 1024 * 1024;
const OVERVIEW_CHUNKS: usize = 12;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Chunk {
    source: String,
    ordinal: usize,
    text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    embedding: Option<Vec<f32>>,
}

#[derive(Debug, Clone)]
struct EmbedConfig {
    url: String,
    model: String,
}

pub struct NotebooksConnector {
    root: PathBuf,
    workspace_root: PathBuf,
    embed: Option<EmbedConfig>,
    embed_off_perimeter: bool,
    curl: String,
}

impl NotebooksConnector {
    pub fn from_env(workspace_root: impl Into<PathBuf>) -> Self {
        let root = std::env::var("WHELK_NOTEBOOKS_PATH")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(default_notebooks_root);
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
        NotebooksConnector {
            root,
            workspace_root: workspace_root.into(),
            embed,
            embed_off_perimeter,
            curl: "curl".to_string(),
        }
    }

    #[cfg(test)]
    fn with(
        root: impl Into<PathBuf>,
        workspace_root: impl Into<PathBuf>,
        embed: Option<EmbedConfig>,
        curl: impl Into<String>,
    ) -> Self {
        let embed_off_perimeter = embed
            .as_ref()
            .is_some_and(|c| crate::egress_guard::url_is_off_perimeter(&c.url));
        NotebooksConnector {
            root: root.into(),
            workspace_root: workspace_root.into(),
            embed,
            embed_off_perimeter,
            curl: curl.into(),
        }
    }

    fn notebook_path(&self, name: &str) -> Result<PathBuf, ConnectorError> {
        let stem = sanitize(name);
        if stem.is_empty() {
            return Err(ConnectorError::Failed(
                "notebook name must have letters or digits.".into(),
            ));
        }
        Ok(self.root.join(format!("{stem}.jsonl")))
    }

    fn load(&self, name: &str) -> Result<Vec<Chunk>, ConnectorError> {
        let path = self.notebook_path(name)?;
        let text = match std::fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(ConnectorError::Failed(format!("open notebook: {e}"))),
        };
        Ok(text
            .lines()
            .filter(|l| !l.trim().is_empty())
            .filter_map(|l| serde_json::from_str::<Chunk>(l).ok())
            .collect())
    }

    fn save(&self, name: &str, chunks: &[Chunk]) -> Result<(), ConnectorError> {
        let path = self.notebook_path(name)?;
        std::fs::create_dir_all(&self.root)
            .map_err(|e| ConnectorError::Failed(format!("create notebooks dir: {e}")))?;
        let mut body = String::new();
        for c in chunks {
            body.push_str(
                &serde_json::to_string(c).map_err(|e| ConnectorError::Failed(e.to_string()))?,
            );
            body.push('\n');
        }
        let tmp = path.with_extension(format!(
            "jsonl.tmp.{}.{}",
            std::process::id(),
            TMP_SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::write(&tmp, body).map_err(|e| ConnectorError::Failed(format!("write: {e}")))?;
        std::fs::rename(&tmp, &path).map_err(|e| ConnectorError::Failed(format!("commit: {e}")))?;
        Ok(())
    }

    fn resolve_source(&self, rel: &str) -> Result<PathBuf, ConnectorError> {
        let root = self
            .workspace_root
            .canonicalize()
            .map_err(|e| ConnectorError::Failed(format!("workspace unavailable: {e}")))?;
        let canon = root
            .join(rel)
            .canonicalize()
            .map_err(|_| ConnectorError::Failed(format!("no such file: {rel}")))?;
        if !canon.starts_with(&root) {
            return Err(ConnectorError::Failed(format!(
                "`{rel}` is outside the workspace"
            )));
        }
        Ok(canon)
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
                "the embeddings endpoint (WHELK_EMBED_URL) returned an error.".into(),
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
            .ok_or_else(|| ConnectorError::Failed("embeddings response had no vector".into()))?;
        Ok(Some(embedding))
    }

    fn create_notebook(&self, args: &serde_json::Value) -> Result<String, ConnectorError> {
        let name = arg_str(args, "name")?;
        let path = self.notebook_path(&name)?;
        if path.exists() {
            return Ok(format!("Notebook `{name}` already exists."));
        }
        self.save(&name, &[])?;
        Ok(format!("Created notebook `{name}`."))
    }

    fn add_source(&self, args: &serde_json::Value) -> Result<String, ConnectorError> {
        let notebook = arg_str(args, "notebook")?;
        let rel = arg_str(args, "path")?;
        let abs = self.resolve_source(&rel)?;
        let meta = std::fs::metadata(&abs)
            .map_err(|e| ConnectorError::Failed(format!("stat {rel}: {e}")))?;
        if meta.len() > MAX_FILE_BYTES {
            return Err(ConnectorError::Failed(format!(
                "`{rel}` is too large ({} bytes; max {MAX_FILE_BYTES}).",
                meta.len()
            )));
        }
        let content = std::fs::read_to_string(&abs)
            .map_err(|e| ConnectorError::Failed(format!("read {rel}: {e}")))?;
        let _guard = store_lock().lock().unwrap_or_else(|e| e.into_inner());
        let mut chunks = self.load(&notebook)?;
        chunks.retain(|c| c.source != rel);
        let mut added = 0usize;
        for (ordinal, piece) in chunk_text(&content).into_iter().enumerate() {
            let embedding = self.embed(&piece)?;
            chunks.push(Chunk {
                source: rel.clone(),
                ordinal,
                text: piece,
                embedding,
            });
            added += 1;
        }
        self.save(&notebook, &chunks)?;
        Ok(format!("Added `{rel}` to `{notebook}` ({added} chunk(s))."))
    }

    fn list_notebooks(&self, _args: &serde_json::Value) -> Result<String, ConnectorError> {
        let entries = match std::fs::read_dir(&self.root) {
            Ok(e) => e,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Ok("No notebooks yet.".into())
            }
            Err(e) => return Err(ConnectorError::Failed(format!("list notebooks: {e}"))),
        };
        let mut names: Vec<String> = Vec::new();
        for e in entries.flatten() {
            let p = e.path();
            if p.extension().and_then(|x| x.to_str()) == Some("jsonl") {
                if let Some(stem) = p.file_stem().and_then(|s| s.to_str()) {
                    let chunks = self.load(stem).unwrap_or_default();
                    let sources: std::collections::BTreeSet<_> =
                        chunks.iter().map(|c| &c.source).collect();
                    names.push(format!(
                        "- {stem} ({} source(s), {} chunk(s))",
                        sources.len(),
                        chunks.len()
                    ));
                }
            }
        }
        if names.is_empty() {
            return Ok("No notebooks yet.".into());
        }
        names.sort();
        Ok(names.join("\n"))
    }

    fn ask(&self, args: &serde_json::Value) -> Result<String, ConnectorError> {
        let notebook = arg_str(args, "notebook")?;
        let question = arg_str(args, "question")?;
        let limit = args
            .get("limit")
            .and_then(|v| v.as_u64())
            .map(|n| (n as usize).clamp(1, MAX_LIMIT))
            .unwrap_or(DEFAULT_LIMIT);
        let chunks = self.load(&notebook)?;
        if chunks.is_empty() {
            return Ok(format!("Notebook `{notebook}` has no sources yet."));
        }
        let q_embed = if chunks.iter().all(|c| c.embedding.is_some()) {
            self.embed(&question).unwrap_or(None)
        } else {
            None
        };
        let mut scored: Vec<(f32, &Chunk)> = chunks
            .iter()
            .map(|c| {
                let score = match (&q_embed, &c.embedding) {
                    (Some(q), Some(e)) if q.len() == e.len() => cosine(q, e),
                    _ => keyword_score(&question, &c.text),
                };
                (score, c)
            })
            .filter(|(s, _)| *s > 0.0)
            .collect();
        scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
        if scored.is_empty() {
            return Ok("No relevant passages in this notebook.".into());
        }
        Ok(scored
            .iter()
            .take(limit)
            .map(|(_, c)| format!("[{}#{}]\n{}", c.source, c.ordinal, c.text.trim()))
            .collect::<Vec<_>>()
            .join("\n\n"))
    }

    fn overview(&self, args: &serde_json::Value) -> Result<String, ConnectorError> {
        let notebook = arg_str(args, "notebook")?;
        let chunks = self.load(&notebook)?;
        if chunks.is_empty() {
            return Ok(format!("Notebook `{notebook}` has no sources yet."));
        }
        let sources: std::collections::BTreeSet<_> =
            chunks.iter().map(|c| c.source.clone()).collect();
        let step = (chunks.len() / OVERVIEW_CHUNKS).max(1);
        let sample: Vec<&Chunk> = chunks.iter().step_by(step).take(OVERVIEW_CHUNKS).collect();
        let mut out = format!(
            "Overview material for `{notebook}` — {} source(s): {}\n",
            sources.len(),
            sources.into_iter().collect::<Vec<_>>().join(", ")
        );
        for c in sample {
            out.push_str(&format!("\n[{}#{}] {}", c.source, c.ordinal, c.text.trim()));
        }
        out.push_str(
            "\n\nWrite a concise overview of this notebook from the material above, citing \
             [source#n].",
        );
        Ok(out)
    }
}

impl Connector for NotebooksConnector {
    fn egress(&self) -> crate::egress_guard::HostPolicy {
        crate::egress_guard::HostPolicy::Configured
    }

    fn id(&self) -> &str {
        "notebooks"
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
        let notebook_prop = serde_json::json!({ "notebook": { "type": "string" } });
        vec![
            s(
                "create_notebook",
                "Create a new named notebook (a source-grounded research collection).",
                serde_json::json!({ "type": "object", "properties": { "name": { "type": "string" } }, "required": ["name"] }),
            ),
            s(
                "add_source",
                "Add a workspace file to a notebook as a source (chunked + indexed for grounded Q&A).",
                serde_json::json!({ "type": "object", "properties": { "notebook": { "type": "string" }, "path": { "type": "string", "description": "workspace-relative file" } }, "required": ["notebook", "path"] }),
            ),
            s(
                "list_notebooks",
                "List all notebooks with their source and chunk counts.",
                serde_json::json!({ "type": "object", "properties": {} }),
            ),
            s(
                "ask",
                "Answer a question grounded in a notebook's sources — returns the most relevant passages, cited.",
                serde_json::json!({ "type": "object", "properties": { "notebook": { "type": "string" }, "question": { "type": "string" }, "limit": { "type": "integer" } }, "required": ["notebook", "question"] }),
            ),
            s(
                "overview",
                "Get material for a synthesized text overview of a notebook (sources + representative passages).",
                serde_json::json!({ "type": "object", "properties": notebook_prop, "required": ["notebook"] }),
            ),
        ]
    }

    fn call(&self, tool: &str, args: &serde_json::Value) -> Result<String, ConnectorError> {
        match tool {
            "create_notebook" => self.create_notebook(args),
            "add_source" => self.add_source(args),
            "list_notebooks" => self.list_notebooks(args),
            "ask" => self.ask(args),
            "overview" => self.overview(args),
            other => Err(ConnectorError::UnknownTool(other.to_string())),
        }
    }
}

fn default_notebooks_root() -> PathBuf {
    let base = std::env::var("HOME")
        .ok()
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    base.join(".whelk").join("notebooks")
}

fn sanitize(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect::<String>()
        .trim_matches('-')
        .to_string()
}

fn arg_str(args: &serde_json::Value, key: &str) -> Result<String, ConnectorError> {
    let v = args
        .get(key)
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    if v.is_empty() {
        return Err(ConnectorError::Failed(format!("`{key}` is required.")));
    }
    Ok(v)
}

fn chunk_text(text: &str) -> Vec<String> {
    let mut chunks = Vec::new();
    let mut current = String::new();
    let mut current_chars = 0usize;
    for para in text.split("\n\n") {
        let para = para.trim();
        if para.is_empty() {
            continue;
        }
        let para_chars = para.chars().count();
        if current_chars + para_chars + 2 > CHUNK_CHARS && !current.is_empty() {
            chunks.push(std::mem::take(&mut current));
            current_chars = 0;
        }
        if para_chars > CHUNK_CHARS {
            let mut piece = String::new();
            let mut piece_chars = 0usize;
            for ch in para.chars() {
                if piece_chars >= CHUNK_CHARS {
                    chunks.push(std::mem::take(&mut piece));
                    piece_chars = 0;
                }
                piece.push(ch);
                piece_chars += 1;
            }
            if !piece.is_empty() {
                chunks.push(piece);
            }
        } else {
            if !current.is_empty() {
                current.push_str("\n\n");
                current_chars += 2;
            }
            current.push_str(para);
            current_chars += para_chars;
        }
    }
    if !current.trim().is_empty() {
        chunks.push(current);
    }
    chunks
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

    #[test]
    fn an_embeddings_endpoint_at_the_metadata_address_is_refused() {
        let d = Dirs::new();
        let c = NotebooksConnector::with(
            &d.nb,
            &d.ws,
            Some(EmbedConfig {
                url: "http://169.254.169.254".into(),
                model: "m".into(),
            }),
            "curl",
        );
        let err = c.embed("x").unwrap_err();
        assert!(
            matches!(err, ConnectorError::Failed(ref m) if m.contains("cloud-metadata")),
            "{err:?}"
        );
    }

    #[test]
    fn chunk_text_splits_long_non_ascii_on_char_boundaries() {
        let para = "あ".repeat(CHUNK_CHARS + 50);
        let chunks = chunk_text(&para);
        assert!(chunks.len() >= 2);
        assert!(!chunks.iter().any(|c| c.contains('\u{FFFD}')));
        assert_eq!(chunks.concat(), para);
        assert!(chunks.iter().all(|c| c.chars().count() <= CHUNK_CHARS));
    }

    struct Dirs {
        nb: PathBuf,
        ws: PathBuf,
    }
    impl Dirs {
        fn new() -> Self {
            use std::sync::atomic::{AtomicU32, Ordering};
            static N: AtomicU32 = AtomicU32::new(0);
            let n = N.fetch_add(1, Ordering::SeqCst);
            let base = std::env::temp_dir().join(format!("whelk-nb-{}-{n}", std::process::id()));
            let nb = base.join("notebooks");
            let ws = base.join("ws");
            std::fs::create_dir_all(&nb).unwrap();
            std::fs::create_dir_all(&ws).unwrap();
            Dirs { nb, ws }
        }
        fn write(&self, rel: &str, content: &str) {
            std::fs::write(self.ws.join(rel), content).unwrap();
        }
    }
    impl Drop for Dirs {
        fn drop(&mut self) {
            if let Some(p) = self.nb.parent() {
                let _ = std::fs::remove_dir_all(p);
            }
        }
    }

    fn conn(d: &Dirs) -> NotebooksConnector {
        NotebooksConnector::with(d.nb.clone(), d.ws.clone(), None, "curl")
    }

    #[test]
    fn create_add_list_ask_keyword() {
        let d = Dirs::new();
        d.write(
            "a.md",
            "The Whelk Hub binds loopback.\n\nLoops declare a tool scope.",
        );
        let c = conn(&d);
        assert!(c
            .call(
                "create_notebook",
                &serde_json::json!({ "name": "research" })
            )
            .unwrap()
            .contains("Created"));
        assert!(c
            .call(
                "add_source",
                &serde_json::json!({ "notebook": "research", "path": "a.md" })
            )
            .unwrap()
            .contains("Added"));

        let list = c.call("list_notebooks", &serde_json::json!({})).unwrap();
        assert!(list.contains("research") && list.contains("source"));

        let ans = c
            .call("ask", &serde_json::json!({ "notebook": "research", "question": "what do loops declare?" }))
            .unwrap();
        assert!(ans.contains("tool scope") && ans.contains("a.md#"));
    }

    #[test]
    fn overview_returns_material_and_sources() {
        let d = Dirs::new();
        d.write(
            "doc.md",
            "Alpha section.\n\nBeta section.\n\nGamma section.",
        );
        let c = conn(&d);
        c.call(
            "add_source",
            &serde_json::json!({ "notebook": "nb", "path": "doc.md" }),
        )
        .unwrap();
        let ov = c
            .call("overview", &serde_json::json!({ "notebook": "nb" }))
            .unwrap();
        assert!(ov.contains("Overview material for `nb`"));
        assert!(ov.contains("doc.md"));
        assert!(
            !ov.contains("TTS engine") && !ov.contains("follow-on"),
            "a roadmap note is not part of what the model reads: {ov}"
        );
    }

    #[test]
    fn name_is_sanitized_no_traversal() {
        let d = Dirs::new();
        let c = conn(&d);
        c.call("create_notebook", &serde_json::json!({ "name": "../evil" }))
            .unwrap();
        let outside = d.nb.parent().unwrap().join("evil.jsonl");
        assert!(!outside.exists(), "must not write outside notebooks dir");
    }

    #[test]
    fn ask_empty_notebook_is_actionable() {
        let d = Dirs::new();
        let c = conn(&d);
        let out = c
            .call(
                "ask",
                &serde_json::json!({ "notebook": "empty", "question": "?" }),
            )
            .unwrap();
        assert!(out.contains("no sources"));
    }

    #[test]
    fn add_source_refuses_traversal() {
        let d = Dirs::new();
        let c = conn(&d);
        assert!(c
            .call(
                "add_source",
                &serde_json::json!({ "notebook": "n", "path": "../../etc/passwd" })
            )
            .is_err());
    }

    #[test]
    fn unknown_tool() {
        let d = Dirs::new();
        assert!(matches!(
            conn(&d).call("publish", &serde_json::json!({})),
            Err(ConnectorError::UnknownTool(_))
        ));
    }
}
