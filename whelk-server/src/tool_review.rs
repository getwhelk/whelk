use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use whelk_connectors::openapi::{Credential, OpenApiConnector, Operation};
use whelk_connectors::{Connector, ConnectorError, ConnectorTool};

use crate::lock::LockRecover;

pub const KIND_MCP: &str = "mcp";
pub const KIND_OPENAPI: &str = "openapi";
pub const CATALOG_ID: &str = "apis";
const MAX_DESCRIPTION: usize = 4096;
const CREDENTIAL_PREFIX: &str = "openapi.";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ApiSource {
    pub document: String,
    pub base_url: String,
    #[serde(default)]
    pub auth_header: Option<String>,
    #[serde(default)]
    pub credential: bool,
    pub title: String,
    #[serde(default)]
    pub skipped: Vec<String>,
    pub operations: Vec<Operation>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Version {
    version: u32,
    kind: String,
    text: String,
    at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    from: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Reviewed {
    source: String,
    kind: String,
    enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reads: Option<bool>,
    versions: Vec<Version>,
}

impl Reviewed {
    fn current(&self) -> &str {
        self.versions.last().map(|v| v.text.as_str()).unwrap_or("")
    }

    fn append(&mut self, kind: &str, text: String, from: Option<u32>, at: i64) {
        let version = self.versions.last().map_or(1, |v| v.version + 1);
        self.versions.push(Version {
            version,
            kind: kind.to_string(),
            text,
            at,
            from,
        });
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Book {
    #[serde(default)]
    baseline: BTreeSet<String>,
    #[serde(default)]
    sources: BTreeMap<String, ApiSource>,
    #[serde(default)]
    tools: BTreeMap<String, Reviewed>,
    #[serde(default)]
    drafting: BTreeSet<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Refusal {
    NotFound(String),
    BadRequest(String),
}

#[derive(Default)]
pub struct ToolReview {
    path: Option<PathBuf>,
    book: Mutex<Book>,
}

impl ToolReview {
    pub fn path_from_env() -> PathBuf {
        if let Some(explicit) =
            crate::config::setting("TOOLS_PATH").filter(|p| !p.trim().is_empty())
        {
            return PathBuf::from(explicit);
        }
        std::env::var("HOME")
            .map(|home| PathBuf::from(home).join(".config/whelk/tools.json"))
            .unwrap_or_else(|_| PathBuf::from("tools.json"))
    }

    pub fn in_memory(configured_mcp: &[String]) -> ToolReview {
        ToolReview {
            path: None,
            book: Mutex::new(Book {
                baseline: configured_mcp.iter().cloned().collect(),
                ..Book::default()
            }),
        }
    }

    pub fn open(path: PathBuf, configured_mcp: &[String]) -> ToolReview {
        let book = match std::fs::read_to_string(&path) {
            Ok(text) => serde_json::from_str(&text).unwrap_or_else(|e| {
                crate::log_error!(
                    "the tool review at {} is unreadable ({e}), so every brought tool starts off. Fix or remove the file, then restart the server.",
                    path.display()
                );
                Book::default()
            }),
            Err(_) => Book {
                baseline: configured_mcp.iter().cloned().collect(),
                ..Book::default()
            },
        };
        let mut book = book;
        book.drafting.clear();
        let review = ToolReview {
            path: Some(path),
            book: Mutex::new(book),
        };
        review.save(&review.book.lock_recover());
        review
    }

    fn save(&self, book: &Book) {
        let Some(path) = &self.path else {
            return;
        };
        let text = match serde_json::to_string_pretty(book) {
            Ok(text) => text,
            Err(e) => return crate::log_error!("the tool review was not encoded: {e}"),
        };
        if let Err(e) = crate::licensing::write_private(path, &text) {
            crate::log_error!(
                "the tool review was not saved to {}: {e}. Check that this server's user can write there.",
                path.display()
            );
        }
    }

    fn observe(&self, source: &str, kind: &str, tools: &[ConnectorTool]) {
        let mut book = self.book.lock_recover();
        let grandfathered = kind == KIND_MCP && book.baseline.contains(source);
        let mut changed = false;
        for tool in tools {
            let name = format!("{source}.{}", tool.name);
            if book.tools.contains_key(&name) {
                continue;
            }
            let mut reviewed = Reviewed {
                source: source.to_string(),
                kind: kind.to_string(),
                enabled: grandfathered,
                reads: None,
                versions: Vec::new(),
            };
            reviewed.append("origin", tool.description.clone(), None, now());
            book.tools.insert(name, reviewed);
            changed = true;
        }
        if grandfathered && !tools.is_empty() {
            book.baseline.remove(source);
            changed = true;
        }
        if changed {
            self.save(&book);
        }
    }

    fn view(&self, source: &str, kind: &str, tools: Vec<ConnectorTool>) -> Vec<ConnectorTool> {
        self.observe(source, kind, &tools);
        let book = self.book.lock_recover();
        tools
            .into_iter()
            .filter_map(|mut tool| {
                let reviewed = book.tools.get(&format!("{source}.{}", tool.name))?;
                reviewed.enabled.then(|| {
                    tool.description = reviewed.current().to_string();
                    tool
                })
            })
            .collect()
    }

    pub fn admits(&self, name: &str) -> bool {
        self.book
            .lock_recover()
            .tools
            .get(name)
            .is_some_and(|t| t.enabled)
    }

    pub fn wrap(self: &Arc<Self>, kind: &str, inner: Arc<dyn Connector>) -> Arc<dyn Connector> {
        Arc::new(ReviewedConnector {
            inner,
            review: Arc::clone(self),
            kind: kind.to_string(),
        })
    }

    pub fn api_connectors(self: &Arc<Self>) -> Vec<Arc<dyn Connector>> {
        let sources: Vec<(String, ApiSource)> = self
            .book
            .lock_recover()
            .sources
            .iter()
            .map(|(id, source)| (id.clone(), source.clone()))
            .collect();
        sources
            .into_iter()
            .map(|(id, source)| {
                let credential = if source.credential {
                    keychain_credential(&id)
                } else {
                    Arc::new(|| None) as Credential
                };
                let connector = OpenApiConnector::new(
                    id,
                    source.base_url,
                    source.auth_header,
                    credential,
                    source.operations,
                );
                self.wrap(KIND_OPENAPI, Arc::new(connector))
            })
            .collect()
    }

    pub fn has_source(&self, id: &str) -> bool {
        let book = self.book.lock_recover();
        book.sources.contains_key(id) || book.tools.values().any(|t| t.source == id)
    }

    pub fn add_source(
        &self,
        id: &str,
        source: ApiSource,
    ) -> Result<Vec<(String, Operation)>, String> {
        let mut book = self.book.lock_recover();
        if book.sources.contains_key(id) || book.tools.values().any(|t| t.source == id) {
            return Err(format!(
                "the name `{id}` is already in use on this server. Choose a different name, or remove the old source first."
            ));
        }
        let at = now();
        let mut queued = Vec::new();
        for op in &source.operations {
            let name = format!("{id}.{}", op.name);
            let mut reviewed = Reviewed {
                source: id.to_string(),
                kind: KIND_OPENAPI.to_string(),
                enabled: false,
                reads: Some(op.reads()),
                versions: Vec::new(),
            };
            reviewed.append("origin", op.summary.clone(), None, at);
            book.tools.insert(name.clone(), reviewed);
            queued.push((name, op.clone()));
        }
        book.sources.insert(id.to_string(), source);
        book.drafting.insert(id.to_string());
        self.save(&book);
        Ok(queued)
    }

    pub fn take_draft(&self, name: &str, text: &str) {
        let mut book = self.book.lock_recover();
        let Some(tool) = book.tools.get_mut(name) else {
            return;
        };
        let text = clip(text.trim());
        if tool.versions.len() != 1 || text.is_empty() || text == tool.current() {
            return;
        }
        tool.append("draft", text, None, now());
        self.save(&book);
    }

    pub fn finish_drafting(&self, id: &str) {
        let mut book = self.book.lock_recover();
        if book.drafting.remove(id) {
            self.save(&book);
        }
    }

    pub fn remove_source(&self, id: &str) -> Result<(), Refusal> {
        let mut book = self.book.lock_recover();
        if book.sources.remove(id).is_none() {
            return Err(Refusal::NotFound(format!(
                "this server has no OpenAPI source `{id}`. Read GET /tools for the sources it has."
            )));
        }
        book.tools.retain(|_, tool| tool.source != id);
        book.drafting.remove(id);
        self.save(&book);
        Ok(())
    }

    pub fn set_enabled(&self, name: &str, enabled: bool) -> Result<Value, Refusal> {
        self.change(name, |tool| {
            tool.enabled = enabled;
            Ok(())
        })
    }

    pub fn describe(&self, name: &str, text: &str) -> Result<Value, Refusal> {
        let text = text.trim().to_string();
        if text.is_empty() {
            return Err(Refusal::BadRequest(
                "the description is empty. Write what the tool does, so the model knows when to call it.".to_string(),
            ));
        }
        if text.chars().count() > MAX_DESCRIPTION {
            return Err(Refusal::BadRequest(format!(
                "the description is longer than {MAX_DESCRIPTION} characters. Make it shorter."
            )));
        }
        self.change(name, |tool| {
            if tool.current() == text {
                return Err(Refusal::BadRequest(
                    "the description is the same as the current version, so no new version was made.".to_string(),
                ));
            }
            tool.append("edit", text.clone(), None, now());
            Ok(())
        })
    }

    pub fn rollback(&self, name: &str, version: u32) -> Result<Value, Refusal> {
        self.change(name, |tool| {
            let text = tool
                .versions
                .iter()
                .find(|v| v.version == version)
                .map(|v| v.text.clone())
                .ok_or_else(|| {
                    Refusal::BadRequest(format!(
                        "this tool has no version {version}. Read its versions in GET /tools."
                    ))
                })?;
            if tool.current() == text {
                return Err(Refusal::BadRequest(format!(
                    "version {version} is the same text as the current version, so there is nothing to roll back."
                )));
            }
            tool.append("rollback", text, Some(version), now());
            Ok(())
        })
    }

    fn change(
        &self,
        name: &str,
        edit: impl FnOnce(&mut Reviewed) -> Result<(), Refusal>,
    ) -> Result<Value, Refusal> {
        let mut book = self.book.lock_recover();
        let tool = book.tools.get_mut(name).ok_or_else(|| {
            Refusal::NotFound(format!(
                "this server has not seen a tool named `{name}`. Read GET /tools for the tools it has."
            ))
        })?;
        edit(tool)?;
        let row = tool_row(name, tool);
        self.save(&book);
        Ok(row)
    }

    pub fn listing(&self) -> Value {
        let book = self.book.lock_recover();
        let tools: Vec<Value> = book
            .tools
            .iter()
            .map(|(name, tool)| tool_row(name, tool))
            .collect();
        let sources: Vec<Value> = book
            .sources
            .iter()
            .map(|(id, source)| {
                json!({
                    "id": id,
                    "title": source.title,
                    "document": source.document,
                    "base_url": source.base_url,
                    "credential": source.credential,
                    "skipped": source.skipped,
                    "drafting": book.drafting.contains(id),
                })
            })
            .collect();
        json!({ "tools": tools, "sources": sources })
    }
}

fn tool_row(name: &str, tool: &Reviewed) -> Value {
    let mut previous = "";
    let versions: Vec<Value> = tool
        .versions
        .iter()
        .map(|v| {
            let row = json!({
                "version": v.version,
                "kind": v.kind,
                "text": v.text,
                "at": v.at,
                "from": v.from,
                "diff": line_diff(previous, &v.text),
            });
            previous = &v.text;
            row
        })
        .collect();
    json!({
        "name": name,
        "source": tool.source,
        "kind": tool.kind,
        "enabled": tool.enabled,
        "reads": tool.reads,
        "description": tool.current(),
        "version": tool.versions.last().map_or(0, |v| v.version),
        "versions": versions,
    })
}

pub fn line_diff(old: &str, new: &str) -> Vec<Value> {
    let a: Vec<&str> = if old.is_empty() {
        Vec::new()
    } else {
        old.lines().collect()
    };
    let b: Vec<&str> = if new.is_empty() {
        Vec::new()
    } else {
        new.lines().collect()
    };
    let mut table = vec![vec![0usize; b.len() + 1]; a.len() + 1];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            table[i][j] = if a[i] == b[j] {
                table[i + 1][j + 1] + 1
            } else {
                table[i + 1][j].max(table[i][j + 1])
            };
        }
    }
    let (mut i, mut j) = (0, 0);
    let mut out = Vec::new();
    while i < a.len() || j < b.len() {
        if i < a.len() && j < b.len() && a[i] == b[j] {
            out.push(json!({ "op": "same", "text": a[i] }));
            i += 1;
            j += 1;
        } else if i < a.len() && (j == b.len() || table[i + 1][j] >= table[i][j + 1]) {
            out.push(json!({ "op": "remove", "text": a[i] }));
            i += 1;
        } else {
            out.push(json!({ "op": "add", "text": b[j] }));
            j += 1;
        }
    }
    out
}

fn clip(text: &str) -> String {
    text.chars().take(MAX_DESCRIPTION).collect()
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

pub fn credential_account(id: &str) -> String {
    format!("{CREDENTIAL_PREFIX}{id}")
}

fn keychain_credential(id: &str) -> Credential {
    let account = credential_account(id);
    Arc::new(move || {
        crate::oauth::store::TokenStore::new()
            .get(&account)
            .ok()
            .flatten()
            .map(|token| token.access_token)
    })
}

pub fn read_document_file(path: &Path) -> Result<String, String> {
    let meta = std::fs::metadata(path).map_err(|e| {
        format!(
            "could not read {}: {e}. Name a file this server's user can read, or an http or https URL.",
            path.display()
        )
    })?;
    if meta.len() > whelk_connectors::openapi::MAX_DOCUMENT_BYTES as u64 {
        return Err(format!(
            "{} is {} bytes, and Whelk reads a document of {} bytes or fewer.",
            path.display(),
            meta.len(),
            whelk_connectors::openapi::MAX_DOCUMENT_BYTES
        ));
    }
    std::fs::read_to_string(path).map_err(|e| {
        format!(
            "could not read {}: {e}. Save the document as UTF-8 JSON.",
            path.display()
        )
    })
}

struct ReviewedConnector {
    inner: Arc<dyn Connector>,
    review: Arc<ToolReview>,
    kind: String,
}

impl Connector for ReviewedConnector {
    fn id(&self) -> &str {
        self.inner.id()
    }

    fn badged(&self) -> bool {
        self.inner.badged()
    }

    fn tools(&self) -> Vec<ConnectorTool> {
        self.review
            .view(self.inner.id(), &self.kind, self.inner.tools())
    }

    fn call(&self, tool: &str, args: &Value) -> Result<String, ConnectorError> {
        self.refuse_unless_enabled(tool)?;
        self.inner.call(tool, args)
    }

    fn call_in(
        &self,
        tool: &str,
        args: &Value,
        workspace: &Path,
    ) -> Result<String, ConnectorError> {
        self.refuse_unless_enabled(tool)?;
        self.inner.call_in(tool, args, workspace)
    }

    fn egress(&self) -> whelk_connectors::egress_guard::HostPolicy {
        self.inner.egress()
    }

    fn healthy(&self) -> bool {
        self.inner.healthy()
    }
}

impl ReviewedConnector {
    fn refuse_unless_enabled(&self, tool: &str) -> Result<(), ConnectorError> {
        let name = format!("{}.{tool}", self.inner.id());
        if self.review.admits(&name) {
            return Ok(());
        }
        Err(ConnectorError::Failed(format!(
            "`{name}` is off on this server. The operator reviews and turns on each brought tool in Tools, on the admin page or in a Whelk client."
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Brought(Vec<&'static str>);

    impl Connector for Brought {
        fn id(&self) -> &str {
            "scr"
        }
        fn badged(&self) -> bool {
            true
        }
        fn tools(&self) -> Vec<ConnectorTool> {
            self.0
                .iter()
                .map(|name| ConnectorTool {
                    name: name.to_string(),
                    description: format!("{name} as the server says it"),
                    parameters_schema: json!({ "type": "object" }),
                    requires_permission: true,
                    reaches_third_party: true,
                    cost_micros: None,
                })
                .collect()
        }
        fn call(&self, tool: &str, _args: &Value) -> Result<String, ConnectorError> {
            Ok(format!("ran {tool}"))
        }
        fn egress(&self) -> whelk_connectors::egress_guard::HostPolicy {
            whelk_connectors::egress_guard::HostPolicy::Configured
        }
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("whelk-tools-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir.join("tools.json")
    }

    fn home_source(credential: bool) -> ApiSource {
        ApiSource {
            document: "http://10.0.0.2/openapi.json".into(),
            base_url: "http://10.0.0.2".into(),
            auth_header: None,
            credential,
            title: "Home".into(),
            skipped: vec![
                "PUT /upload: its request body is not JSON, and Whelk sends JSON only".into(),
            ],
            operations: vec![Operation {
                name: "get_states".into(),
                method: "get".into(),
                path: "/api/states".into(),
                path_params: vec![],
                query_params: vec![],
                body: false,
                summary: "States.".into(),
                parameters_schema: json!({ "type": "object" }),
            }],
        }
    }

    #[test]
    fn a_server_configured_at_the_upgrade_keeps_its_tools_and_a_new_tool_starts_off() {
        let path = scratch("upgrade");
        let review = Arc::new(ToolReview::open(path.clone(), &["scr".to_string()]));
        let first = review.wrap(KIND_MCP, Arc::new(Brought(vec!["read", "write"])));
        assert_eq!(first.tools().len(), 2, "the tools at the upgrade stay on");

        let later = review.wrap(KIND_MCP, Arc::new(Brought(vec!["read", "write", "shred"])));
        let names: Vec<String> = later.tools().into_iter().map(|t| t.name).collect();
        assert_eq!(names, ["read", "write"]);
        assert!(later
            .call("shred", &json!({}))
            .unwrap_err()
            .to_string()
            .contains("is off"));

        let reopened = Arc::new(ToolReview::open(path, &["scr".to_string()]));
        assert!(reopened.admits("scr.read") && !reopened.admits("scr.shred"));
    }

    #[test]
    fn a_server_added_after_the_upgrade_starts_with_every_tool_off() {
        let path = scratch("added");
        drop(ToolReview::open(path.clone(), &[]));
        let review = Arc::new(ToolReview::open(path, &["scr".to_string()]));
        let wrapped = review.wrap(KIND_MCP, Arc::new(Brought(vec!["read"])));
        assert!(wrapped.tools().is_empty());
        review.set_enabled("scr.read", true).unwrap();
        assert_eq!(wrapped.call("read", &json!({})).unwrap(), "ran read");
    }

    #[test]
    fn each_edit_is_a_version_with_a_diff_and_a_rollback_appends() {
        let review = Arc::new(ToolReview::default());
        let wrapped = review.wrap(KIND_MCP, Arc::new(Brought(vec!["read"])));
        wrapped.tools();
        review.set_enabled("scr.read", true).unwrap();
        let edited = review
            .describe("scr.read", "Read one task.\nIt returns JSON.")
            .unwrap();
        assert_eq!(edited["version"], 2);
        assert_eq!(
            wrapped.tools()[0].description,
            "Read one task.\nIt returns JSON."
        );
        let diff = &edited["versions"][1]["diff"];
        assert_eq!(
            diff[0],
            json!({ "op": "remove", "text": "read as the server says it" })
        );
        assert_eq!(diff[1], json!({ "op": "add", "text": "Read one task." }));
        assert_eq!(edited["versions"][1]["diff"].as_array().unwrap().len(), 3);

        let rolled = review.rollback("scr.read", 1).unwrap();
        assert_eq!(rolled["version"], 3);
        assert_eq!(rolled["versions"][2]["from"], 1);
        assert_eq!(rolled["description"], "read as the server says it");
        assert!(
            review.rollback("scr.read", 1).is_err(),
            "no change to roll back"
        );
        assert!(review.describe("scr.read", "  ").is_err());
        assert!(matches!(
            review.rollback("scr.read", 9),
            Err(Refusal::BadRequest(_))
        ));
        assert!(matches!(
            review.set_enabled("scr.nope", true),
            Err(Refusal::NotFound(_))
        ));
    }

    #[test]
    fn an_openapi_source_derives_every_tool_off_and_a_draft_applies_only_before_an_edit() {
        let review = Arc::new(ToolReview::default());
        let source = home_source(false);
        let queued = review.add_source("home", source.clone()).unwrap();
        assert_eq!(queued[0].0, "home.get_states");
        assert!(review.add_source("home", source).is_err());
        assert!(review.api_connectors()[0].tools().is_empty());
        assert_eq!(review.listing()["sources"][0]["drafting"], true);

        review.take_draft("home.get_states", "Read every entity state.");
        review.take_draft("home.get_states", "A second draft.");
        review.finish_drafting("home");
        let listing = review.listing();
        assert_eq!(
            listing["tools"][0]["description"],
            "Read every entity state."
        );
        assert_eq!(listing["tools"][0]["versions"][1]["kind"], "draft");
        assert_eq!(listing["tools"][0]["reads"], true);
        assert_eq!(listing["sources"][0]["drafting"], false);

        review.remove_source("home").unwrap();
        assert!(review.listing()["tools"].as_array().unwrap().is_empty());
        assert!(matches!(
            review.remove_source("home"),
            Err(Refusal::NotFound(_))
        ));
    }

    #[test]
    fn the_listing_is_the_shared_fixture() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../WhelkKit/Tests/WhelkKitTests/Fixtures/wire/tools.json");
        let fixture: Value =
            serde_json::from_str(&std::fs::read_to_string(&path).expect("fixture")).expect("JSON");
        let review = Arc::new(ToolReview::default());
        review
            .wrap(KIND_MCP, Arc::new(Brought(vec!["read"])))
            .tools();
        review.describe("scr.read", "Read one task.").unwrap();
        review.set_enabled("scr.read", true).unwrap();
        review.add_source("home", home_source(true)).unwrap();
        review.finish_drafting("home");
        let mut listing = review.listing();
        for tool in listing["tools"].as_array_mut().unwrap() {
            for version in tool["versions"].as_array_mut().unwrap() {
                version["at"] = json!(1760000000);
            }
        }
        assert_eq!(listing, fixture);
    }
}
