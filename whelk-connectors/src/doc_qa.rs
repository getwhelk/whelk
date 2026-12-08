use std::io::Write;
use std::path::PathBuf;
use std::process::Stdio;

use serde::{Deserialize, Serialize};

use crate::{Connector, ConnectorError, ConnectorTool};

const CHUNK_CHARS: usize = 800;
const DEFAULT_LIMIT: usize = 4;
const MAX_LIMIT: usize = 20;
const MAX_FILE_BYTES: u64 = 5 * 1024 * 1024;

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

pub struct DocQaConnector {
    workspace_root: PathBuf,
    embed: Option<EmbedConfig>,
    embed_off_perimeter: bool,
    curl: String,
}

impl DocQaConnector {
    pub fn from_env(workspace_root: impl Into<PathBuf>) -> Self {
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
        DocQaConnector {
            workspace_root: workspace_root.into(),
            embed,
            embed_off_perimeter,
            curl: "curl".to_string(),
        }
    }

    #[cfg(test)]
    fn with(
        workspace_root: impl Into<PathBuf>,
        embed: Option<EmbedConfig>,
        curl: impl Into<String>,
    ) -> Self {
        let embed_off_perimeter = embed
            .as_ref()
            .is_some_and(|c| crate::egress_guard::url_is_off_perimeter(&c.url));
        DocQaConnector {
            workspace_root: workspace_root.into(),
            embed,
            embed_off_perimeter,
            curl: curl.into(),
        }
    }

    fn index_path(&self) -> PathBuf {
        self.workspace_root.join(".whelk").join("docqa.jsonl")
    }

    fn resolve_in_workspace(&self, rel: &str) -> Result<PathBuf, ConnectorError> {
        let root = self
            .workspace_root
            .canonicalize()
            .map_err(|e| ConnectorError::Failed(format!("workspace unavailable: {e}")))?;
        let joined = root.join(rel);
        let canon = joined
            .canonicalize()
            .map_err(|_| ConnectorError::Failed(format!("no such file: {rel}")))?;
        if !canon.starts_with(&root) {
            return Err(ConnectorError::Failed(format!(
                "`{rel}` is outside the workspace"
            )));
        }
        Ok(canon)
    }

    fn load_index(&self) -> Result<Vec<Chunk>, ConnectorError> {
        let path = self.index_path();
        let text = match std::fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(ConnectorError::Failed(format!("open doc index: {e}"))),
        };
        let mut chunks = Vec::new();
        for line in text.lines() {
            if line.trim().is_empty() {
                continue;
            }
            if let Ok(c) = serde_json::from_str::<Chunk>(line) {
                chunks.push(c);
            }
        }
        Ok(chunks)
    }

    fn save_index(&self, chunks: &[Chunk]) -> Result<(), ConnectorError> {
        let path = self.index_path();
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)
                .map_err(|e| ConnectorError::Failed(format!("create index dir: {e}")))?;
        }
        let mut body = String::new();
        for c in chunks {
            body.push_str(
                &serde_json::to_string(c).map_err(|e| ConnectorError::Failed(e.to_string()))?,
            );
            body.push('\n');
        }
        let tmp = path.with_extension("jsonl.tmp");
        std::fs::write(&tmp, body)
            .map_err(|e| ConnectorError::Failed(format!("write index: {e}")))?;
        std::fs::rename(&tmp, &path)
            .map_err(|e| ConnectorError::Failed(format!("commit index: {e}")))?;
        Ok(())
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
            .ok_or_else(|| {
                ConnectorError::Failed("embeddings response had no embedding vector".into())
            })?;
        Ok(Some(embedding))
    }

    fn index_file(&self, args: &serde_json::Value) -> Result<String, ConnectorError> {
        let rel = args
            .get("path")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim();
        if rel.is_empty() {
            return Err(ConnectorError::Failed("`path` is required.".into()));
        }
        let abs = self.resolve_in_workspace(rel)?;
        let meta = std::fs::metadata(&abs)
            .map_err(|e| ConnectorError::Failed(format!("stat {rel}: {e}")))?;
        if meta.len() > MAX_FILE_BYTES {
            return Err(ConnectorError::Failed(format!(
                "`{rel}` is too large to index ({} bytes; max {MAX_FILE_BYTES}).",
                meta.len()
            )));
        }
        let content = std::fs::read_to_string(&abs)
            .map_err(|e| ConnectorError::Failed(format!("read {rel}: {e}")))?;

        let mut index = self.load_index()?;
        index.retain(|c| c.source != rel);
        let mut added = 0usize;
        for (ordinal, piece) in chunk_text(&content).into_iter().enumerate() {
            let embedding = self.embed(&piece)?;
            index.push(Chunk {
                source: rel.to_string(),
                ordinal,
                text: piece,
                embedding,
            });
            added += 1;
        }
        self.save_index(&index)?;
        Ok(format!("Indexed `{rel}` as {added} chunk(s)."))
    }

    fn ask(&self, args: &serde_json::Value) -> Result<String, ConnectorError> {
        let question = args
            .get("question")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        if question.is_empty() {
            return Err(ConnectorError::Failed("`question` is required.".into()));
        }
        let limit = args
            .get("limit")
            .and_then(|v| v.as_u64())
            .map(|n| (n as usize).clamp(1, MAX_LIMIT))
            .unwrap_or(DEFAULT_LIMIT);
        let q_embed = self.embed(&question).unwrap_or(None);
        let index = self.load_index()?;
        if index.is_empty() {
            return Ok("No documents indexed yet — index a file with `index_file` first.".into());
        }
        let mut scored: Vec<(f32, &Chunk)> = index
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
            return Ok("No relevant passages found in the indexed documents.".into());
        }
        let out = scored
            .iter()
            .take(limit)
            .map(|(_, c)| format!("[{}#{}]\n{}", c.source, c.ordinal, c.text.trim()))
            .collect::<Vec<_>>()
            .join("\n\n");
        Ok(out)
    }
}

impl Connector for DocQaConnector {
    fn egress(&self) -> crate::egress_guard::HostPolicy {
        crate::egress_guard::HostPolicy::Configured
    }

    fn id(&self) -> &str {
        "doc_qa"
    }

    fn badged(&self) -> bool {
        self.embed_off_perimeter
    }

    fn tools(&self) -> Vec<ConnectorTool> {
        vec![
            ConnectorTool {
                name: "index_file".to_string(),
                description: "Add a document (a file under the workspace) to this conversation's \
                              searchable index. Call before `ask` for a new doc."
                    .to_string(),
                parameters_schema: serde_json::json!({
                    "type": "object",
                    "properties": {
                        "path": { "type": "string", "description": "workspace-relative file path" }
                    },
                    "required": ["path"]
                }),
                requires_permission: false,
                reaches_third_party: self.embed_off_perimeter,
                cost_micros: None,
            },
            ConnectorTool {
                name: "ask".to_string(),
                description: "Answer a question from the indexed documents — returns the most \
                              relevant passages (with source citations) to ground your answer."
                    .to_string(),
                parameters_schema: serde_json::json!({
                    "type": "object",
                    "properties": {
                        "question": { "type": "string" },
                        "limit": { "type": "integer", "description": "max passages (default 4)" }
                    },
                    "required": ["question"]
                }),
                requires_permission: false,
                reaches_third_party: self.embed_off_perimeter,
                cost_micros: None,
            },
        ]
    }

    fn call(&self, tool: &str, args: &serde_json::Value) -> Result<String, ConnectorError> {
        match tool {
            "index_file" => self.index_file(args),
            "ask" => self.ask(args),
            other => Err(ConnectorError::UnknownTool(other.to_string())),
        }
    }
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

    struct TempWs(PathBuf);
    impl TempWs {
        fn new() -> Self {
            use std::sync::atomic::{AtomicU32, Ordering};
            static N: AtomicU32 = AtomicU32::new(0);
            let n = N.fetch_add(1, Ordering::SeqCst);
            let p = std::env::temp_dir().join(format!("whelk-docqa-{}-{n}", std::process::id()));
            std::fs::create_dir_all(&p).unwrap();
            TempWs(p)
        }
        fn write(&self, rel: &str, content: &str) {
            std::fs::write(self.0.join(rel), content).unwrap();
        }
    }
    impl Drop for TempWs {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn index_then_ask_keyword() {
        let ws = TempWs::new();
        ws.write(
            "notes.md",
            "The Whelk Hub binds loopback and the VPN interface.\n\n\
             Pre-authorized loops declare a tool scope at creation.",
        );
        let c = DocQaConnector::with(ws.0.clone(), None, "curl");
        let msg = c
            .call("index_file", &serde_json::json!({ "path": "notes.md" }))
            .unwrap();
        assert!(msg.contains("Indexed"), "{msg}");

        let out = c
            .call(
                "ask",
                &serde_json::json!({ "question": "what scope do loops declare?" }),
            )
            .unwrap();
        assert!(out.contains("tool scope"), "{out}");
        assert!(out.contains("notes.md#"), "cited source: {out}");
    }

    #[test]
    fn ask_before_indexing_is_actionable() {
        let ws = TempWs::new();
        let c = DocQaConnector::with(ws.0.clone(), None, "curl");
        let out = c
            .call("ask", &serde_json::json!({ "question": "anything?" }))
            .unwrap();
        assert!(out.contains("No documents indexed"), "{out}");
    }

    #[test]
    fn refuses_paths_outside_the_workspace() {
        let ws = TempWs::new();
        let c = DocQaConnector::with(ws.0.clone(), None, "curl");
        assert!(c
            .call(
                "index_file",
                &serde_json::json!({ "path": "../../etc/passwd" })
            )
            .is_err());
    }

    #[test]
    fn reindexing_replaces_old_chunks() {
        let ws = TempWs::new();
        ws.write("d.txt", "alpha content here");
        let c = DocQaConnector::with(ws.0.clone(), None, "curl");
        c.call("index_file", &serde_json::json!({ "path": "d.txt" }))
            .unwrap();
        ws.write("d.txt", "beta content here");
        c.call("index_file", &serde_json::json!({ "path": "d.txt" }))
            .unwrap();
        let out = c
            .call("ask", &serde_json::json!({ "question": "beta" }))
            .unwrap();
        assert!(out.contains("beta"), "{out}");
        let out = c
            .call("ask", &serde_json::json!({ "question": "alpha" }))
            .unwrap();
        assert!(!out.contains("alpha content"), "old chunk gone: {out}");
    }

    #[test]
    fn chunking_splits_long_text() {
        let long = "para. ".repeat(400);
        let chunks = chunk_text(&long);
        assert!(chunks.len() > 1);
        assert!(chunks.iter().all(|c| c.chars().count() <= CHUNK_CHARS));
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

    #[test]
    fn unknown_tool() {
        let ws = TempWs::new();
        let c = DocQaConnector::with(ws.0.clone(), None, "curl");
        assert!(matches!(
            c.call("summarize", &serde_json::json!({})),
            Err(ConnectorError::UnknownTool(_))
        ));
    }
}
