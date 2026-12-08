use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use whelk_connectors::remote_mcp::RemoteMcpConnector;
use whelk_connectors::{Connector, ConnectorError, ConnectorTool};
use whelk_core::access::{access_view, AccessLabel, AccessPolicy, AccessView, DerivedOutput};
use whelk_core::brain::{self, BrainAnswer, BrainEntity, BrainFact, BrainSource};

use crate::lock::LockRecover;

pub const AUTO_RECALL_FACTS: u32 = 8;
pub const INGEST_AGENT: &str = "whelk-server ingest";
/// The most items the connector-digest pass reads from one connector per run.
const CONNECTOR_READ_MAX: u64 = 25;
/// The token budget for one connector digest.
const DIGEST_TOKENS: u32 = 1024;
const DIGEST_INSTRUCTIONS: &str = "Summarize the items below as a short list of the changes and the decisions they record. Write each as one line. Omit greetings, signatures and routine noise. If there is nothing of substance, reply with nothing.";
/// The most recent sent messages the writing-style profile reads. gmail_read
/// clamps the count to 50, so the sample never exceeds that.
const STYLE_SAMPLE_MAX: u64 = 40;
/// The token budget for the writing-style profile the operator model writes.
const STYLE_TOKENS: u32 = 1024;
const STYLE_INSTRUCTIONS: &str = "Read the sent messages below and describe how this person writes, as reusable guidance for drafting on their behalf. Cover tone, the greeting and the sign-off, sentence length, formality, and any signature. Write a short profile a drafter can follow. Do not quote any message, and do not name any recipient or subject.";
/// The byte budget for the writing-style profile block in a session prompt.
const STYLE_PROFILE_BUDGET: usize = 1_200;
const MAX_FACTS: u32 = 20;
const MAX_RECALL_NODES: u32 = 5;
const MAX_EPISODES: u32 = 200;
const MAX_ITEM_CHARS: usize = 16_000;
const MAX_FILE_BYTES: u64 = 256 * 1024;
const MAX_FILES: usize = 500;
const MAX_GITHUB_ITEMS: usize = 50;
const FILE_KINDS: [&str; 6] = ["md", "markdown", "txt", "rst", "adoc", "org"];

pub trait BrainStore: Send + Sync {
    fn call(&self, tool: &str, args: Value) -> Result<String, String>;
}

pub struct McpStore {
    endpoint: String,
    token: Option<String>,
    handle: tokio::runtime::Handle,
    live: Mutex<Option<Arc<RemoteMcpConnector>>>,
}

impl McpStore {
    pub fn new(endpoint: String, token: Option<String>) -> McpStore {
        McpStore {
            endpoint,
            token,
            handle: tokio::runtime::Handle::current(),
            live: Mutex::new(None),
        }
    }

    fn connection(&self) -> Result<Arc<RemoteMcpConnector>, String> {
        let mut live = self.live.lock_recover();
        if let Some(connection) = live.as_ref().filter(|c| c.healthy()) {
            return Ok(Arc::clone(connection));
        }
        let connection = self
            .handle
            .block_on(RemoteMcpConnector::connect_with_bearer(
                brain::SOURCE,
                &self.endpoint,
                self.token.as_deref(),
            ))
            .map_err(|e| {
                format!(
                    "The org brain at {} is not reachable ({e}). Check that the brain product runs with `whelk server product`, or correct WHELK_SERVER_BRAIN_URL.",
                    self.endpoint
                )
            })?;
        let connection = Arc::new(connection);
        *live = Some(Arc::clone(&connection));
        Ok(connection)
    }
}

impl BrainStore for McpStore {
    fn call(&self, tool: &str, args: Value) -> Result<String, String> {
        self.connection()?
            .call(tool, &args)
            .map_err(|e| e.to_string())
    }
}

pub fn group(label: &str) -> String {
    let plain = !label.is_empty()
        && label
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_');
    if plain {
        format!("whelk-{label}")
    } else {
        let hex: String = label.bytes().map(|b| format!("{b:02x}")).collect();
        format!("whelkx-{hex}")
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct BrainEpisode {
    pub uuid: String,
    pub text: String,
    pub label: String,
    /// When the brain recorded the episode (RFC3339), when the store reports it.
    pub at: Option<String>,
}

pub struct Brain {
    store: Arc<dyn BrainStore>,
    policy: Arc<AccessPolicy>,
    scores: Option<Arc<OutcomeScores>>,
}

impl Brain {
    pub fn new(store: Arc<dyn BrainStore>, policy: Arc<AccessPolicy>) -> Brain {
        Brain {
            store,
            policy,
            scores: None,
        }
    }

    /// Give recall an outcome-score store, so it ranks a fact with good Work
    /// outcomes higher. Absent, recall keeps the brain's own order.
    pub fn with_scores(mut self, scores: Arc<OutcomeScores>) -> Brain {
        self.scores = Some(scores);
        self
    }

    pub fn policy(&self) -> &AccessPolicy {
        &self.policy
    }

    fn label_of(&self, group_id: &str) -> Option<AccessLabel> {
        self.policy
            .labels()
            .iter()
            .find(|name| group(name) == group_id)
            .and_then(|name| self.policy.label(name))
    }

    fn shown(&self, group_id: &str, text: &str, viewer: &[String]) -> Option<AccessLabel> {
        let access = self.label_of(group_id);
        let output = DerivedOutput {
            text: text.to_string(),
            access: access.clone(),
        };
        match access_view(output, viewer.to_vec()) {
            AccessView::Shown { .. } => access,
            AccessView::Redacted { .. } => None,
        }
    }

    pub fn remember(
        &self,
        text: &str,
        name: &str,
        label: &AccessLabel,
        source: &BrainSource,
    ) -> Result<String, String> {
        let description = serde_json::to_string(source).unwrap_or_default();
        let mut body = json!({
            "name": name,
            "episode_body": text,
            "group_id": group(&label.label),
            "source": "text",
            "source_description": description,
        });
        // Stamp the episode with the time the thing happened, from the
        // provenance, not the time the brain read it (WHK-1872). The brain
        // derives each edge's validity from this.
        if let Some(at) = source.at.as_deref().filter(|at| !at.is_empty()) {
            body["reference_time"] = json!(at);
        }
        self.store.call("add_memory", body)?;
        Ok(format!(
            "Saved to the org brain at the {} label. Every seat cleared for {} can read it.",
            label.label, label.label
        ))
    }

    pub fn episodes(&self, viewer: &[String], max: u32) -> Result<Vec<BrainEpisode>, String> {
        let groups: Vec<String> = viewer.iter().map(|name| group(name)).collect();
        if groups.is_empty() {
            return Ok(Vec::new());
        }
        let raw = self.store.call(
            "get_episodes",
            json!({ "group_ids": groups, "max_episodes": max.clamp(1, MAX_EPISODES) }),
        )?;
        let value = parse(&raw)?;
        Ok(list(&value, "episodes")
            .iter()
            .filter_map(|episode| {
                let uuid = episode["uuid"].as_str()?;
                let group_id = episode["group_id"].as_str()?;
                let text = episode["content"]
                    .as_str()
                    .filter(|content| !content.trim().is_empty())
                    .or_else(|| episode["name"].as_str())
                    .unwrap_or_default();
                let label = self.shown(group_id, text, viewer)?;
                Some(BrainEpisode {
                    uuid: uuid.to_string(),
                    text: text.to_string(),
                    label: label.label,
                    at: episode["created_at"].as_str().map(str::to_string),
                })
            })
            .collect())
    }

    pub fn forget(&self, uuid: &str, viewer: &[String]) -> Result<String, String> {
        let uuid = uuid.trim();
        if uuid.is_empty() {
            return Err("There is no memory id to forget.".to_string());
        }
        let visible = self
            .episodes(viewer, MAX_EPISODES)?
            .into_iter()
            .any(|episode| episode.uuid == uuid);
        if !visible {
            return Err(format!(
                "No memory with id {uuid} is on this server, or you are not cleared to see it."
            ));
        }
        self.store.call("delete_episode", json!({ "uuid": uuid }))?;
        Ok(format!(
            "Forgot memory {uuid} from the org brain. It is gone for everyone on this server."
        ))
    }

    pub fn recall(&self, query: &str, viewer: &[String], max: u32) -> Result<BrainAnswer, String> {
        let groups: Vec<String> = viewer.iter().map(|name| group(name)).collect();
        if groups.is_empty() || query.trim().is_empty() {
            return Ok(BrainAnswer::default());
        }
        let raw = self.store.call(
            "search_memory_facts",
            json!({ "query": query, "group_ids": groups, "max_facts": max.clamp(1, MAX_FACTS) }),
        )?;
        let facts = self.facts(&raw, viewer)?;
        let threshold = recall_threshold();
        let mut kept: Vec<BrainFact> = facts
            .into_iter()
            .filter(|fact| fact.confidence.is_none_or(|score| score >= threshold))
            .collect();
        if let Some(scores) = &self.scores {
            let table = scores.read();
            let net = |fact: &BrainFact| -> i64 {
                table
                    .get(&fact.label)
                    .and_then(|facts| facts.get(&fact.id))
                    .map_or(0, Tally::net)
            };
            kept.sort_by_key(|fact| std::cmp::Reverse(net(fact)));
        }
        let raw = self.store.call(
            "search_nodes",
            json!({ "query": query, "group_ids": groups, "max_nodes": MAX_RECALL_NODES }),
        )?;
        let entities = self.entities(&raw, viewer)?;
        if kept.is_empty() {
            return Ok(BrainAnswer {
                entities,
                abstained: true,
                reason: Some(
                    "No fact in the org brain cleared the confidence threshold.".to_string(),
                ),
                ..BrainAnswer::default()
            });
        }
        Ok(BrainAnswer {
            facts: kept,
            entities,
            ..BrainAnswer::default()
        })
    }

    fn entities(&self, raw: &str, viewer: &[String]) -> Result<Vec<BrainEntity>, String> {
        let nodes = parse(raw)?;
        Ok(list(&nodes, "nodes")
            .iter()
            .filter_map(|node| {
                let text = node["summary"].as_str().or(node["name"].as_str())?;
                let label = self.shown(node["group_id"].as_str()?, text, viewer)?;
                Some(BrainEntity {
                    id: brain::fact_id(node["uuid"].as_str().unwrap_or_default()),
                    name: node["name"].as_str().unwrap_or_default().to_string(),
                    label: label.label,
                    summary: node["summary"].as_str().map(str::to_string),
                })
            })
            .collect())
    }

    pub fn related(
        &self,
        entity: &str,
        viewer: &[String],
        max: u32,
    ) -> Result<BrainAnswer, String> {
        let groups: Vec<String> = viewer.iter().map(|name| group(name)).collect();
        if groups.is_empty() || entity.trim().is_empty() {
            return Ok(BrainAnswer::default());
        }
        let raw = self.store.call(
            "search_nodes",
            json!({ "query": entity, "group_ids": groups, "max_nodes": 5 }),
        )?;
        let nodes = parse(&raw)?;
        let Some((node, label)) = list(&nodes, "nodes").iter().find_map(|node| {
            let text = node["summary"].as_str().or(node["name"].as_str())?;
            Some((node, self.shown(node["group_id"].as_str()?, text, viewer)?))
        }) else {
            return Ok(BrainAnswer::default());
        };
        let raw = self.store.call(
            "search_memory_facts",
            json!({
                "query": entity,
                "group_ids": groups,
                "max_facts": max.clamp(1, MAX_FACTS),
                "center_node_uuid": node["uuid"],
            }),
        )?;
        Ok(BrainAnswer {
            facts: self.facts(&raw, viewer)?,
            entities: vec![BrainEntity {
                id: brain::fact_id(node["uuid"].as_str().unwrap_or_default()),
                name: node["name"].as_str().unwrap_or_default().to_string(),
                label: label.label,
                summary: node["summary"].as_str().map(str::to_string),
            }],
            ..BrainAnswer::default()
        })
    }

    fn facts(&self, raw: &str, viewer: &[String]) -> Result<Vec<BrainFact>, String> {
        let value = parse(raw)?;
        let shown: Vec<(&Value, AccessLabel)> = list(&value, "facts")
            .iter()
            .filter_map(|fact| {
                let label =
                    self.shown(fact["group_id"].as_str()?, fact["fact"].as_str()?, viewer)?;
                Some((fact, label))
            })
            .collect();
        let uuids: Vec<String> = shown
            .iter()
            .flat_map(|(fact, _)| strings(&fact["episodes"]))
            .collect();
        let sources = self.sources(&uuids, viewer)?;
        Ok(shown
            .into_iter()
            .map(|(fact, label)| BrainFact {
                id: brain::fact_id(fact["uuid"].as_str().unwrap_or_default()),
                text: fact["fact"].as_str().unwrap_or_default().to_string(),
                label: label.label,
                valid_at: fact["valid_at"].as_str().map(str::to_string),
                invalid_at: fact["invalid_at"].as_str().map(str::to_string),
                confidence: fact["score"].as_f64(),
                sources: strings(&fact["episodes"])
                    .iter()
                    .filter_map(|uuid| sources.get(uuid).cloned())
                    .collect(),
            })
            .collect())
    }

    fn sources(
        &self,
        uuids: &[String],
        viewer: &[String],
    ) -> Result<HashMap<String, BrainSource>, String> {
        if uuids.is_empty() {
            return Ok(HashMap::new());
        }
        let groups: Vec<String> = viewer.iter().map(|name| group(name)).collect();
        let raw = self.store.call(
            "get_episodes",
            json!({ "uuids": uuids, "group_ids": groups, "max_episodes": uuids.len() }),
        )?;
        let value = parse(&raw)?;
        Ok(list(&value, "episodes")
            .iter()
            .filter_map(|episode| {
                let uuid = episode["uuid"].as_str()?;
                let description = episode["source_description"].as_str().unwrap_or_default();
                if !uuids.iter().any(|wanted| wanted == uuid) {
                    return None;
                }
                self.shown(episode["group_id"].as_str()?, description, viewer)?;
                let source =
                    serde_json::from_str::<BrainSource>(description).unwrap_or_else(|_| {
                        BrainSource {
                            source: "unrecorded".to_string(),
                            at: episode["created_at"].as_str().map(str::to_string),
                            ..BrainSource::default()
                        }
                    });
                Some((uuid.to_string(), source))
            })
            .collect())
    }

    pub fn ingest(&self, source: &str, items: &[IngestItem]) -> Result<usize, String> {
        let label = self.policy.source_label(source);
        for item in items {
            let provenance = BrainSource {
                source: source.to_string(),
                at: Some(item.at.clone()),
                seat: None,
                agent: Some(INGEST_AGENT.to_string()),
                url: item.url.clone(),
            };
            self.remember(&item.text, &item.name, &label, &provenance)?;
        }
        Ok(items.len())
    }

    /// Write one summarized digest for a source, under that source's label. The
    /// connector-digest path uses this, so the brain stores the changes and
    /// decisions, not the raw items.
    pub fn ingest_summary(
        &self,
        source: &str,
        digest: &str,
        provenance: &BrainSource,
    ) -> Result<String, String> {
        let label = self.policy.source_label(source);
        let name = format!("{source} digest");
        self.remember(digest, &name, &label, provenance)
    }

    /// Delete every memory that came from one source (its provenance `source`),
    /// among those the seat can see. Returns how many were removed. A re-ingest
    /// after this starts clean, because the caller also clears the source's
    /// cursor.
    pub fn forget_source(&self, source: &str, viewer: &[String]) -> Result<usize, String> {
        let uuids: Vec<String> = self
            .episodes(viewer, MAX_EPISODES)?
            .into_iter()
            .map(|episode| episode.uuid)
            .collect();
        let provenance = self.sources(&uuids, viewer)?;
        let mut removed = 0;
        for uuid in &uuids {
            if provenance.get(uuid).map(|src| src.source.as_str()) == Some(source) {
                self.store.call("delete_episode", json!({ "uuid": uuid }))?;
                removed += 1;
            }
        }
        Ok(removed)
    }
}

/// The lowest confidence a recalled fact must clear. The default of 0.0 keeps
/// every fact the brain returns, because a brain that reports no score leaves
/// the confidence unset. An operator raises it to make recall abstain on weak
/// evidence.
fn recall_threshold() -> f64 {
    std::env::var("WHELK_SERVER_BRAIN_RECALL_THRESHOLD")
        .ok()
        .and_then(|value| value.trim().parse::<f64>().ok())
        .filter(|threshold| threshold.is_finite())
        .unwrap_or(0.0)
}

fn parse(raw: &str) -> Result<Value, String> {
    let value: Value = serde_json::from_str(raw).map_err(|_| {
        let head: String = raw.chars().take(200).collect();
        format!("The org brain sent an answer that is not JSON: {head}")
    })?;
    if let Some(error) = value.get("error").and_then(Value::as_str) {
        return Err(format!("The org brain refused the call: {error}"));
    }
    Ok(value)
}

fn list<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    value[key].as_array().map(Vec::as_slice).unwrap_or_default()
}

fn strings(value: &Value) -> Vec<String> {
    value
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

pub type Mark = Arc<dyn Fn() -> AccessLabel + Send + Sync>;

pub struct BrainConnector {
    pub brain: Arc<Brain>,
    pub viewer: Vec<String>,
    pub seat: Option<String>,
    pub agent: String,
    pub mark: Mark,
    pub reads_only: bool,
}

impl Connector for BrainConnector {
    fn id(&self) -> &str {
        brain::SOURCE
    }

    fn badged(&self) -> bool {
        false
    }

    fn egress(&self) -> whelk_connectors::egress_guard::HostPolicy {
        whelk_connectors::egress_guard::HostPolicy::Configured
    }

    fn tools(&self) -> Vec<ConnectorTool> {
        let max =
            json!({ "type": "integer", "description": "the most facts to return, default 8" });
        let mut tools = vec![
            tool(
                "recall",
                "Search the org brain on this server for facts about a question. Each fact has its sources and a marker to cite.",
                json!({ "type": "object", "properties": { "query": { "type": "string" }, "max": max }, "required": ["query"] }),
                false,
            ),
            tool(
                "related",
                "Find an entity in the org brain and the facts that join it to other entities, with sources.",
                json!({ "type": "object", "properties": { "entity": { "type": "string" }, "max": max }, "required": ["entity"] }),
                false,
            ),
        ];
        if self.reads_only {
            return tools;
        }
        tools.push(tool(
            "remember",
            "Write one fact to the org brain on this server. Every seat cleared for this conversation's label can read it.",
            json!({ "type": "object", "properties": { "text": { "type": "string" }, "name": { "type": "string", "description": "a short title" } }, "required": ["text"] }),
            true,
        ));
        tools.push(tool(
            "forget",
            "Remove memories from the org brain on this server. Give `id` to remove one memory, or `source` to remove every memory from one source (for example github or google_workspace). It is gone for everyone on this server.",
            json!({ "type": "object", "properties": { "id": { "type": "string", "description": "the memory id shown in the management view" }, "source": { "type": "string", "description": "a source name; removes every memory ingested from it" } } }),
            true,
        ));
        tools
    }

    fn call(&self, tool: &str, args: &Value) -> Result<String, ConnectorError> {
        if self.reads_only && matches!(tool, "remember" | "forget") {
            return Err(ConnectorError::Failed(format!(
                "brain.{tool} is off on the MCP gateway. The gateway serves brain.recall and \
                 brain.related only. Write to the org brain from a Whelk session, where a person \
                 approves the write on the arming ladder."
            )));
        }
        let text = |key: &str| args[key].as_str().unwrap_or_default().to_string();
        let max = args["max"]
            .as_u64()
            .map_or(AUTO_RECALL_FACTS, |n| n.min(u64::from(MAX_FACTS)) as u32);
        let answer = match tool {
            "recall" => self
                .brain
                .recall(&text("query"), &self.viewer, max)
                .map(|answer| brain::brain_result(&answer)),
            "related" => self
                .brain
                .related(&text("entity"), &self.viewer, max)
                .map(|answer| brain::brain_result(&answer)),
            "remember" => {
                let body = text("text");
                if body.trim().is_empty() {
                    return Err(ConnectorError::Failed(
                        "brain.remember needs the fact in `text`. Send the call again with the fact."
                            .to_string(),
                    ));
                }
                let name = Some(text("name"))
                    .filter(|name| !name.trim().is_empty())
                    .unwrap_or_else(|| body.chars().take(60).collect());
                let source = BrainSource {
                    source: "session".to_string(),
                    at: Some(brain::rfc3339_utc(crate::session::now_ms() / 1000)),
                    seat: self.seat.clone(),
                    agent: Some(self.agent.clone()),
                    url: None,
                };
                self.brain.remember(&body, &name, &(self.mark)(), &source)
            }
            "forget" => {
                let id = text("id");
                let source = text("source");
                if !source.trim().is_empty() {
                    let source = source.trim();
                    self.brain.forget_source(source, &self.viewer).map(|count| {
                        format!(
                            "Forgot {count} memories from {source} on the org brain. They are gone for everyone on this server."
                        )
                    })
                } else if !id.trim().is_empty() {
                    self.brain.forget(&id, &self.viewer)
                } else {
                    return Err(ConnectorError::Failed(
                        "brain.forget needs a memory `id` or a `source` to remove.".to_string(),
                    ));
                }
            }
            other => return Err(ConnectorError::UnknownTool(format!("brain.{other}"))),
        };
        answer.map_err(ConnectorError::Failed)
    }
}

fn tool(name: &str, description: &str, schema: Value, writes: bool) -> ConnectorTool {
    ConnectorTool {
        name: name.to_string(),
        description: description.to_string(),
        parameters_schema: schema,
        requires_permission: writes,
        reaches_third_party: false,
        cost_micros: None,
    }
}

pub enum BrainHost {
    Fixed(Arc<Brain>),
    Resolved {
        configured: Option<(String, Option<String>)>,
        products: crate::products::Products,
        policy: Arc<AccessPolicy>,
        cache: Mutex<Option<(String, Arc<Brain>)>>,
    },
}

pub fn configured() -> Option<(String, Option<String>)> {
    let url = crate::config::setting("BRAIN_URL").filter(|url| !url.trim().is_empty())?;
    let token = crate::config::setting("BRAIN_TOKEN").filter(|t| !t.trim().is_empty());
    Some((url.trim().to_string(), token))
}

impl BrainHost {
    pub fn resolved(
        configured: Option<(String, Option<String>)>,
        products: crate::products::Products,
        policy: Arc<AccessPolicy>,
    ) -> BrainHost {
        BrainHost::Resolved {
            configured,
            products,
            policy,
            cache: Mutex::new(None),
        }
    }

    pub fn current(&self) -> Option<Arc<Brain>> {
        let (configured, products, policy, cache) = match self {
            BrainHost::Fixed(brain) => return Some(Arc::clone(brain)),
            BrainHost::Resolved {
                configured,
                products,
                policy,
                cache,
            } => (configured, products, policy, cache),
        };
        let (url, token) = configured.clone().or_else(|| {
            products
                .endpoint(brain::SOURCE, "mcp")
                .map(|(port, token)| (format!("http://127.0.0.1:{port}/mcp/"), token))
        })?;
        let mut cache = cache.lock_recover();
        if let Some((cached, brain)) = cache.as_ref() {
            if *cached == url {
                return Some(Arc::clone(brain));
            }
        }
        let store = Arc::new(McpStore::new(url.clone(), token));
        let scores = Arc::new(OutcomeScores::at(OutcomeScores::default_path()));
        let brain = Arc::new(Brain::new(store, Arc::clone(policy)).with_scores(scores));
        *cache = Some((url, Arc::clone(&brain)));
        Some(brain)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IngestItem {
    pub name: String,
    pub text: String,
    pub at: String,
    pub url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Feed {
    Github(String),
    Files(PathBuf),
    /// A connector the operator turned on (today, the Google Workspace
    /// connector). `unit` names what to read (gmail, calendar); `every` is the
    /// seconds between reads, or `None` to use the global interval. A connector
    /// feed is summarized, not ingested raw, so it is read on the async path,
    /// not in `fetch`/`ingest_once`.
    Connector {
        connector: String,
        unit: String,
        every: Option<u64>,
    },
}

/// Split a `unit[@seconds]` source suffix into the unit and an optional
/// interval. An interval below the 60-second floor, or one that does not parse,
/// is dropped, so the feed uses the global interval.
fn split_every(unit: &str) -> (&str, Option<u64>) {
    match unit.split_once('@') {
        Some((name, secs)) => (
            name.trim(),
            secs.trim().parse::<u64>().ok().filter(|secs| *secs >= 60),
        ),
        None => (unit.trim(), None),
    }
}

impl Feed {
    pub fn parse(value: Option<&str>) -> (Vec<Feed>, Vec<String>) {
        let mut feeds = Vec::new();
        let mut warnings = Vec::new();
        for entry in value.unwrap_or_default().split(',').map(str::trim) {
            match entry.split_once(':') {
                _ if entry.is_empty() => {}
                Some(("github", repo)) if repo.trim().contains('/') => {
                    feeds.push(Feed::Github(repo.trim().to_string()))
                }
                Some(("files", dir)) if Path::new(dir.trim()).is_absolute() => {
                    feeds.push(Feed::Files(PathBuf::from(dir.trim())))
                }
                Some(("google", rest)) => {
                    let (unit, every) = split_every(rest);
                    match unit {
                        "gmail" | "calendar" => feeds.push(Feed::Connector {
                            connector: "google_workspace".to_string(),
                            unit: unit.to_string(),
                            every,
                        }),
                        _ => warnings.push(format!(
                            "WHELK_SERVER_BRAIN_SOURCES entry \"{entry}\" names google:{unit}, which the brain does not read. Use google:gmail or google:calendar, each with an optional @<seconds>."
                        )),
                    }
                }
                _ => warnings.push(format!(
                    "WHELK_SERVER_BRAIN_SOURCES entry \"{entry}\" is not github:owner/name, files:/absolute/path or google:gmail|calendar, so the brain does not ingest it. Correct the entry."
                )),
            }
        }
        (feeds, warnings)
    }

    pub fn source(&self) -> &str {
        match self {
            Feed::Github(_) => "github",
            Feed::Files(_) => whelk_core::access::WORKSPACE,
            Feed::Connector { connector, .. } => connector,
        }
    }

    pub fn key(&self) -> String {
        match self {
            Feed::Github(repo) => format!("github:{repo}"),
            Feed::Files(dir) => format!("files:{}", dir.display()),
            Feed::Connector {
                connector, unit, ..
            } => format!("{connector}:{unit}"),
        }
    }

    /// The seconds between reads of this feed, when the operator set one.
    pub fn every(&self) -> Option<u64> {
        match self {
            Feed::Connector { every, .. } => *every,
            _ => None,
        }
    }

    pub fn fetch(
        &self,
        cursor: Option<&str>,
        github: &dyn Connector,
    ) -> Result<(Vec<IngestItem>, Option<String>), String> {
        match self {
            Feed::Github(repo) => github_items(repo, cursor, github),
            Feed::Files(dir) => Ok(file_items(dir, cursor)),
            // A connector feed is summarized on the async path, never ingested
            // raw here, so `ingest_once` never fetches it.
            Feed::Connector { .. } => Ok((Vec::new(), cursor.map(str::to_string))),
        }
    }
}

fn clip(text: &str) -> String {
    text.chars().take(MAX_ITEM_CHARS).collect()
}

fn github_items(
    repo: &str,
    cursor: Option<&str>,
    github: &dyn Connector,
) -> Result<(Vec<IngestItem>, Option<String>), String> {
    let mut items = Vec::new();
    let mut newest = cursor.map(str::to_string);
    for (list_tool, view_tool, kind) in [
        ("list_issues", "view_issue", "Issue"),
        ("list_prs", "view_pr", "Pull request"),
    ] {
        let listed = github
            .call(
                list_tool,
                &json!({ "repo": repo, "state": "all", "limit": 100 }),
            )
            .map_err(|e| e.to_string())?;
        let listed: Vec<Value> = serde_json::from_str(&listed).unwrap_or_default();
        let mut changed: Vec<&Value> = listed
            .iter()
            .filter(|item| {
                item["updatedAt"]
                    .as_str()
                    .is_some_and(|at| cursor.is_none_or(|cursor| at > cursor))
            })
            .collect();
        changed.sort_by_key(|item| item["updatedAt"].as_str().unwrap_or_default().to_string());
        for item in changed.into_iter().take(MAX_GITHUB_ITEMS) {
            let number = item["number"].as_i64().unwrap_or_default();
            let at = item["updatedAt"].as_str().unwrap_or_default().to_string();
            let body = github
                .call(view_tool, &json!({ "repo": repo, "number": number }))
                .ok()
                .and_then(|text| serde_json::from_str::<Value>(&text).ok())
                .and_then(|view| view["body"].as_str().map(str::to_string))
                .unwrap_or_default();
            let title = item["title"].as_str().unwrap_or_default();
            items.push(IngestItem {
                name: format!("{repo}#{number}"),
                text: clip(&format!("{kind} #{number} in {repo}: {title}\n\n{body}")),
                at: at.clone(),
                url: item["url"].as_str().map(str::to_string),
            });
            if newest.as_deref().is_none_or(|newest| at.as_str() > newest) {
                newest = Some(at);
            }
        }
    }
    Ok((items, newest))
}

fn file_items(root: &Path, cursor: Option<&str>) -> (Vec<IngestItem>, Option<String>) {
    let since: i64 = cursor.and_then(|c| c.parse().ok()).unwrap_or(i64::MIN);
    let mut found: Vec<(i64, PathBuf)> = Vec::new();
    let mut pending = vec![(root.to_path_buf(), 0)];
    while let Some((dir, depth)) = pending.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if entry.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            let Ok(meta) = std::fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.is_dir() && depth < 8 {
                pending.push((path, depth + 1));
            } else if meta.is_file() && meta.len() <= MAX_FILE_BYTES {
                let kind = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or_default();
                let modified = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map_or(0, |d| d.as_secs() as i64);
                if FILE_KINDS.contains(&kind) && modified > since {
                    found.push((modified, path));
                }
            }
        }
    }
    found.sort();
    found.truncate(MAX_FILES);
    let newest = found
        .last()
        .map(|(at, _)| at.to_string())
        .or(cursor.map(str::to_string));
    let items = found
        .into_iter()
        .filter_map(|(modified, path)| {
            let text = std::fs::read_to_string(&path).ok()?;
            let name = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .display()
                .to_string();
            Some(IngestItem {
                text: clip(&format!("{name}\n\n{text}")),
                name,
                at: brain::rfc3339_utc(modified),
                url: None,
            })
        })
        .collect();
    (items, newest)
}

pub struct Cursors {
    path: PathBuf,
}

impl Cursors {
    pub fn at(path: PathBuf) -> Cursors {
        Cursors { path }
    }

    pub fn default_path() -> PathBuf {
        crate::products::default_root()
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_default()
            .join("brain")
            .join("cursors.json")
    }

    pub fn read(&self) -> BTreeMap<String, String> {
        std::fs::read_to_string(&self.path)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    fn write(&self, cursors: &BTreeMap<String, String>) -> Result<(), String> {
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        let text = serde_json::to_string_pretty(cursors).unwrap_or_default();
        whelk_core::secret_file::write_private_file(&self.path, &text)
    }

    /// The epoch second a connector feed last ran, 0 if it never did.
    pub fn last_run(&self, key: &str) -> i64 {
        self.read()
            .get(&format!("{key}#ran"))
            .and_then(|at| at.parse::<i64>().ok())
            .unwrap_or(0)
    }

    /// Record that a connector feed ran at `at` (epoch seconds).
    pub fn note_run(&self, key: &str, at: i64) -> Result<(), String> {
        let mut state = self.read();
        state.insert(format!("{key}#ran"), at.to_string());
        self.write(&state)
    }

    /// The content marker a connector feed last digested, if any.
    pub fn seen(&self, key: &str) -> Option<String> {
        self.read().get(&format!("{key}#seen")).cloned()
    }

    /// Record the content marker a connector feed just digested.
    pub fn note_seen(&self, key: &str, marker: &str) -> Result<(), String> {
        let mut state = self.read();
        state.insert(format!("{key}#seen"), marker.to_string());
        self.write(&state)
    }
}

/// A good/bad tally for one org brain fact.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tally {
    #[serde(default)]
    pub good: u32,
    #[serde(default)]
    pub bad: u32,
}

impl Tally {
    /// Good outcomes less the bad ones. Recall ranks a higher net first.
    pub fn net(&self) -> i64 {
        i64::from(self.good) - i64::from(self.bad)
    }
}

/// The outcome score of each org brain fact, kept per access label so one
/// label's outcomes never move another label's facts (WHK-1763). It is a
/// local JSON file on the operator's server, the same shape as the ingest
/// cursors. No Whelk service is in the path, and the score is free on the open
/// server (ADR-0140).
pub struct OutcomeScores {
    path: PathBuf,
}

impl OutcomeScores {
    pub fn at(path: PathBuf) -> OutcomeScores {
        OutcomeScores { path }
    }

    pub fn default_path() -> PathBuf {
        crate::products::default_root()
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_default()
            .join("brain")
            .join("outcomes.json")
    }

    pub fn read(&self) -> BTreeMap<String, BTreeMap<String, Tally>> {
        std::fs::read_to_string(&self.path)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    fn write(&self, scores: &BTreeMap<String, BTreeMap<String, Tally>>) -> Result<(), String> {
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        let text = serde_json::to_string_pretty(scores).unwrap_or_default();
        whelk_core::secret_file::write_private_file(&self.path, &text)
    }

    /// Record one outcome against each recalled fact, by the fact's own label.
    pub fn record(&self, facts: &[(String, String)], good: bool) -> Result<(), String> {
        if facts.is_empty() {
            return Ok(());
        }
        let mut scores = self.read();
        for (label, id) in facts {
            let tally = scores
                .entry(label.clone())
                .or_default()
                .entry(id.clone())
                .or_default();
            if good {
                tally.good = tally.good.saturating_add(1);
            } else {
                tally.bad = tally.bad.saturating_add(1);
            }
        }
        self.write(&scores)
    }
}

/// The writing-style profile the operator model built from the operator's sent
/// mail. It is a single local JSON file on the operator's server, the same
/// shape as the ingest cursors and the outcome scores.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredProfile {
    pub profile: String,
    pub built_at: String,
    #[serde(default)]
    pub sample_size: usize,
    #[serde(default)]
    pub edited: bool,
}

/// The store for the writing-style profile (WHK-1867). An agent reads the
/// profile when it drafts a message, so the draft matches the operator's voice.
/// No Whelk service is in the path, and the profile is free on the open server.
pub struct StyleProfile {
    path: PathBuf,
}

impl StyleProfile {
    pub fn at(path: PathBuf) -> StyleProfile {
        StyleProfile { path }
    }

    pub fn default_path() -> PathBuf {
        crate::products::default_root()
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_default()
            .join("brain")
            .join("style-profile.json")
    }

    pub fn read(&self) -> Option<StoredProfile> {
        std::fs::read_to_string(&self.path)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
    }

    pub fn write(&self, profile: &StoredProfile) -> Result<(), String> {
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        let text = serde_json::to_string_pretty(profile).unwrap_or_default();
        whelk_core::secret_file::write_private_file(&self.path, &text)
    }

    pub fn delete(&self) -> Result<(), String> {
        match std::fs::remove_file(&self.path) {
            Ok(()) => Ok(()),
            Err(why) if why.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(why) => Err(why.to_string()),
        }
    }
}

/// The org brain facts a session recalled, as (label, fact id) pairs, read
/// from the recall and related tool calls in the session log. A verdict on the
/// session records its outcome against these.
pub fn recalled_facts(log: &[crate::session::LoggedEvent]) -> Vec<(String, String)> {
    use whelk_core::event::SessionEvent;
    let mut names: HashMap<String, String> = HashMap::new();
    let mut out: Vec<(String, String)> = Vec::new();
    for logged in log {
        match &logged.event {
            SessionEvent::ToolCallStart(start) => {
                names.insert(start.tool_call_id.0.clone(), start.name.clone());
            }
            SessionEvent::ToolCallEnd(end) => {
                let name = names.get(&end.tool_call_id.0).cloned().unwrap_or_default();
                if name != brain::RECALL && name != brain::RELATED {
                    continue;
                }
                let Some(result) = &end.result else {
                    continue;
                };
                if let Some(answer) = brain::brain_answer(name, result.clone()) {
                    for fact in answer.facts {
                        let pair = (fact.label, fact.id);
                        if !out.contains(&pair) {
                            out.push(pair);
                        }
                    }
                }
            }
            _ => {}
        }
    }
    out
}

fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|since| since.as_secs() as i64)
        .unwrap_or(0)
}

/// A short, stable marker of a connector read, so an unchanged read window is
/// not summarized and written to the brain again.
fn content_marker(items: &str) -> String {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    items.hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

/// The connector read tool and arguments for one connector unit. Returns
/// `None` for a unit the digest does not read.
pub fn connector_read(unit: &str) -> Option<(&'static str, Value)> {
    match unit {
        "gmail" => Some(("gmail_read", json!({ "max": CONNECTOR_READ_MAX }))),
        "calendar" => Some(("calendar_list", json!({ "max": CONNECTOR_READ_MAX }))),
        _ => None,
    }
}

/// Summarize fetched connector items into a changes-and-decisions digest with
/// the operator's own model, through the server's own completion path. No data
/// leaves the network.
pub async fn summarize(
    proxy: &crate::proxy::ProxyState,
    source: &str,
    items: &str,
) -> Result<String, String> {
    let user = format!("New items from {source}:\n\n{items}");
    complete_text(proxy, DIGEST_INSTRUCTIONS, &user, DIGEST_TOKENS)
        .await
        .map_err(|why| format!("the operator model did not summarize the {source} items ({why})"))
}

/// Run one non-streaming completion through the server's own completion path
/// with the operator's model. The model field is empty, so the server resolves
/// it. No data leaves the network.
async fn complete_text(
    proxy: &crate::proxy::ProxyState,
    instructions: &str,
    user: &str,
    max_tokens: u32,
) -> Result<String, String> {
    use http_body_util::BodyExt;
    let body = json!({
        "model": "",
        "messages": [
            { "role": "system", "content": instructions },
            { "role": "user", "content": user },
        ],
        "stream": false,
        "max_tokens": max_tokens,
    });
    let response = crate::proxy::complete_value(
        proxy,
        "/chat/completions",
        body,
        None,
        String::new(),
        None,
        None,
        None,
        None,
    )
    .await;
    let status = response.status();
    let bytes = response
        .into_body()
        .collect()
        .await
        .map_err(|why| why.to_string())?
        .to_bytes();
    if !status.is_success() {
        return Err(format!("HTTP {status}"));
    }
    let value: Value = serde_json::from_slice(&bytes).map_err(|why| why.to_string())?;
    Ok(value["choices"][0]["message"]["content"]
        .as_str()
        .unwrap_or_default()
        .trim()
        .to_string())
}

/// The sample size the writing-style profile reads, from the setting or the
/// default, clamped to the gmail_read ceiling of 50.
pub fn style_sample_max() -> u64 {
    clamp_sample(
        crate::config::setting("STYLE_PROFILE_SAMPLE")
            .and_then(|value| value.trim().parse::<u64>().ok()),
    )
}

/// Clamp a configured sample size to 1..=50, or use the default when unset.
fn clamp_sample(value: Option<u64>) -> u64 {
    value
        .filter(|count| *count >= 1)
        .unwrap_or(STYLE_SAMPLE_MAX)
        .min(50)
}

/// Read a sample of the operator's sent mail, write a writing-style profile with
/// the operator's own model, and store it. Returns the sample size the model
/// read. The connector read and the store write block, so they run under
/// `block_in_place`; the model call is async. No data leaves the network. The
/// build sets `edited` to false, so a later hand-edit is distinct from a build.
pub async fn build_style_profile(
    proxy: &crate::proxy::ProxyState,
    connector: &dyn Connector,
    store: &StyleProfile,
) -> Result<usize, String> {
    let sample = style_sample_max();
    let args = json!({ "query": "in:sent", "max": sample });
    let raw = tokio::task::block_in_place(|| connector.call("gmail_read", &args))
        .map_err(|why| why.to_string())?;
    let items = clip(raw.trim());
    if items.trim().is_empty() {
        return Err(
            "no sent mail to read. Connect Google Workspace and send a message first.".to_string(),
        );
    }
    let profile = complete_text(proxy, STYLE_INSTRUCTIONS, &items, STYLE_TOKENS)
        .await
        .map_err(|why| format!("the operator model did not write a style profile ({why})"))?;
    if profile.trim().is_empty() {
        return Err(
            "the operator model wrote an empty style profile. Read more sent mail, or try again."
                .to_string(),
        );
    }
    let stored = StoredProfile {
        profile: profile.trim().to_string(),
        built_at: brain::rfc3339_utc(now_secs()),
        sample_size: sample as usize,
        edited: false,
    };
    tokio::task::block_in_place(|| store.write(&stored))?;
    Ok(sample as usize)
}

/// The system-prompt block that gives the agent the operator's writing style, so
/// a draft matches their voice. It is read-only guidance; it never relaxes the
/// send gate, which still asks before a message goes out.
pub fn style_profile_block(profile: &str) -> Option<String> {
    let profile = profile.trim();
    if profile.is_empty() {
        return None;
    }
    let mut block =
        format!("When you draft a message for this person, match their writing style:\n{profile}");
    if block.len() > STYLE_PROFILE_BUDGET {
        let mut end = STYLE_PROFILE_BUDGET;
        while !block.is_char_boundary(end) {
            end -= 1;
        }
        block.truncate(end);
    }
    Some(block)
}

/// Read one connector feed, summarize it with the operator's model, and write
/// the digest to the brain under the source's label. Returns the number of
/// digests written (0 or 1). The connector read and the brain write block, so
/// they run under `block_in_place`; the summary is an async model call.
pub async fn ingest_connector_feed(
    brain: &Brain,
    proxy: &crate::proxy::ProxyState,
    feed: &Feed,
    connector: &dyn Connector,
    cursors: &Cursors,
) -> Result<usize, String> {
    let Feed::Connector { unit, .. } = feed else {
        return Ok(0);
    };
    let Some((tool, args)) = connector_read(unit) else {
        return Ok(0);
    };
    let raw =
        tokio::task::block_in_place(|| connector.call(tool, &args)).map_err(|e| e.to_string())?;
    let items = clip(raw.trim());
    if items.trim().is_empty() {
        return Ok(0);
    }
    // Do not summarize and write the same read window again. A per-item cursor
    // (read only items newer than the last run) is a follow-up; this at least
    // keeps an unchanged window from writing a fresh digest every interval.
    let key = feed.key();
    let marker = content_marker(&items);
    if cursors.seen(&key).as_deref() == Some(marker.as_str()) {
        return Ok(0);
    }
    let digest = summarize(proxy, feed.source(), &items).await?;
    if digest.trim().is_empty() {
        return Ok(0);
    }
    let provenance = BrainSource {
        source: feed.source().to_string(),
        at: Some(brain::rfc3339_utc(now_secs())),
        seat: None,
        agent: Some(INGEST_AGENT.to_string()),
        url: None,
    };
    tokio::task::block_in_place(|| brain.ingest_summary(feed.source(), &digest, &provenance))?;
    let _ = cursors.note_seen(&key, &marker);
    Ok(1)
}

pub fn ingest_once(
    brain: &Brain,
    feeds: &[Feed],
    github: &dyn Connector,
    cursors: &Cursors,
) -> Vec<String> {
    let mut state = cursors.read();
    let mut report = Vec::new();
    for feed in feeds {
        let key = feed.key();
        let outcome = feed
            .fetch(state.get(&key).map(String::as_str), github)
            .and_then(|(items, newest)| Ok((brain.ingest(feed.source(), &items)?, newest)));
        match outcome {
            Ok((count, newest)) => {
                if let Some(newest) = newest {
                    state.insert(key.clone(), newest);
                }
                report.push(format!("{key}: {count} new"));
            }
            Err(why) => report.push(format!("{key}: {why}")),
        }
    }
    if let Err(why) = cursors.write(&state) {
        report.push(format!(
            "the ingest cursors did not reach {} ({why}), so the next pass reads the same items again.",
            cursors.path.display()
        ));
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Fake {
        episodes: Mutex<Vec<Value>>,
        calls: Mutex<Vec<(String, Value)>>,
        ignores_groups: bool,
    }

    impl BrainStore for Fake {
        fn call(&self, tool: &str, args: Value) -> Result<String, String> {
            self.calls
                .lock_recover()
                .push((tool.to_string(), args.clone()));
            let mut episodes = self.episodes.lock_recover();
            let asked = strings(&args["group_ids"]);
            let reach = |e: &Value| {
                self.ignores_groups || asked.iter().any(|g| e["group_id"].as_str() == Some(g))
            };
            let hits = |e: &Value| {
                let query = args["query"].as_str().unwrap_or_default().to_lowercase();
                let body = e["episode_body"]
                    .as_str()
                    .unwrap_or_default()
                    .to_lowercase();
                query.split_whitespace().any(|word| body.contains(word))
            };
            let answer = match tool {
                "add_memory" => {
                    let mut episode = args.clone();
                    episode["uuid"] = json!(format!(
                        "{:08x}-0000-4000-8000-000000000000",
                        episodes.len() + 1
                    ));
                    episodes.push(episode);
                    json!({ "message": "queued" })
                }
                "search_memory_facts" => {
                    json!({ "facts": episodes.iter().filter(|e| reach(e) && hits(e)).map(|e| {
                        let mut fact = json!({
                            "uuid": e["uuid"], "fact": e["episode_body"], "group_id": e["group_id"], "episodes": [e["uuid"]],
                        });
                        for key in ["valid_at", "invalid_at", "score"] {
                            if !e[key].is_null() {
                                fact[key] = e[key].clone();
                            }
                        }
                        fact
                    }).collect::<Vec<_>>() })
                }
                "search_nodes" => {
                    json!({ "nodes": episodes.iter().filter(|e| reach(e) && hits(e)).map(|e| json!({
                    "uuid": e["uuid"], "name": e["name"], "summary": e["episode_body"], "group_id": e["group_id"],
                })).collect::<Vec<_>>() })
                }
                "get_episodes" => {
                    json!({ "episodes": episodes.iter().filter(|e| reach(e)).map(|e| json!({
                    "uuid": e["uuid"], "content": e["episode_body"], "name": e["name"], "source_description": e["source_description"], "group_id": e["group_id"],
                })).collect::<Vec<_>>() })
                }
                "delete_episode" => {
                    let uuid = args["uuid"].as_str().unwrap_or_default().to_string();
                    episodes.retain(|e| e["uuid"].as_str() != Some(uuid.as_str()));
                    json!({ "message": "deleted" })
                }
                _ => return Err(format!("no tool {tool}")),
            };
            Ok(answer.to_string())
        }
    }

    fn policy() -> Arc<AccessPolicy> {
        let (policy, warnings) = AccessPolicy::parse(
            Some("open,team,finance"),
            Some("github:team"),
            Some("alice:team,bob:finance"),
        );
        assert!(warnings.is_empty(), "{warnings:?}");
        Arc::new(policy)
    }

    fn brain_over(fake: Arc<Fake>) -> Brain {
        Brain::new(fake, policy())
    }

    fn write(brain: &Brain, text: &str, label: &str) {
        let label = brain.policy().label(label).unwrap();
        let source = BrainSource {
            source: "session".into(),
            seat: Some("bob".into()),
            ..BrainSource::default()
        };
        brain.remember(text, "fact", &label, &source).unwrap();
    }

    fn seed(fake: &Arc<Fake>) -> Brain {
        let brain = brain_over(Arc::clone(fake));
        write(&brain, "The release train cuts on the first", "open");
        write(&brain, "The release train for payroll is frozen", "team");
        write(&brain, "The release budget for payroll is 40k", "finance");
        brain
    }

    #[test]
    fn each_label_writes_to_its_own_group() {
        let fake = Arc::new(Fake::default());
        seed(&fake);
        let groups: Vec<String> = fake
            .episodes
            .lock_recover()
            .iter()
            .map(|e| e["group_id"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(groups, ["whelk-open", "whelk-team", "whelk-finance"]);
        assert_eq!(group("Q3 Finance"), "whelkx-51332046696e616e6365");
        assert_ne!(group("x-6f"), group("o"));
    }

    #[test]
    fn a_recalled_fact_carries_its_validity_range() {
        let fake = Arc::new(Fake::default());
        let brain = brain_over(Arc::clone(&fake));
        fake.episodes.lock_recover().push(json!({
            "uuid": "aaaa0001-0000-4000-8000-000000000000",
            "episode_body": "the release train is weekly",
            "name": "fact",
            "group_id": "whelk-open",
            "source_description": "{\"source\":\"session\"}",
            "valid_at": "2026-09-01T00:00:00Z",
            "invalid_at": "2026-10-01T00:00:00Z",
        }));
        let viewer = brain.policy().access_for(Some("alice"));
        let answer = brain.recall("release", &viewer, 8).unwrap();
        let fact = answer
            .facts
            .iter()
            .find(|f| f.text.contains("weekly"))
            .expect("the fact is recalled");
        assert_eq!(fact.valid_at.as_deref(), Some("2026-09-01T00:00:00Z"));
        assert_eq!(fact.invalid_at.as_deref(), Some("2026-10-01T00:00:00Z"));
        assert!(!answer.abstained);
    }

    #[test]
    fn recall_abstains_when_no_fact_clears_the_threshold() {
        let fake = Arc::new(Fake::default());
        let brain = brain_over(Arc::clone(&fake));
        fake.episodes.lock_recover().push(json!({
            "uuid": "aaaa0002-0000-4000-8000-000000000000",
            "episode_body": "the release train is weekly",
            "name": "fact",
            "group_id": "whelk-open",
            "source_description": "{\"source\":\"session\"}",
            "score": 0.2,
        }));
        let viewer = brain.policy().access_for(Some("alice"));
        std::env::set_var("WHELK_SERVER_BRAIN_RECALL_THRESHOLD", "0.5");
        let answer = brain.recall("release", &viewer, 8).unwrap();
        std::env::remove_var("WHELK_SERVER_BRAIN_RECALL_THRESHOLD");
        assert!(
            answer.abstained,
            "a fact below the threshold must not answer"
        );
        assert!(answer.facts.is_empty());
        assert!(answer.reason.is_some());
    }

    #[test]
    fn a_write_stamps_the_episode_with_the_event_time() {
        let fake = Arc::new(Fake::default());
        let brain = brain_over(Arc::clone(&fake));
        let label = brain.policy().label("open").unwrap();
        let source = BrainSource {
            source: "session".into(),
            at: Some("2026-10-15T00:00:00Z".into()),
            ..BrainSource::default()
        };
        brain
            .remember("the login flow changed", "fact", &label, &source)
            .unwrap();
        let calls = fake.calls.lock_recover();
        let add = calls
            .iter()
            .find(|(tool, _)| tool == "add_memory")
            .expect("a write calls add_memory");
        assert_eq!(add.1["reference_time"], "2026-10-15T00:00:00Z");
    }

    #[test]
    fn outcome_scores_tally_round_trips_per_label() {
        let scores = OutcomeScores::at(scratch("roundtrip").join("outcomes.json"));
        scores
            .record(&[("open".to_string(), "aaaa0001".to_string())], true)
            .unwrap();
        scores
            .record(&[("open".to_string(), "aaaa0001".to_string())], false)
            .unwrap();
        scores
            .record(&[("open".to_string(), "bbbb0002".to_string())], true)
            .unwrap();
        let table = scores.read();
        assert_eq!(table["open"]["aaaa0001"].net(), 0);
        assert_eq!(table["open"]["bbbb0002"].net(), 1);
    }

    #[test]
    fn recall_orders_facts_by_their_outcome_score() {
        let scores = Arc::new(OutcomeScores::at(scratch("rerank").join("outcomes.json")));
        let brain = brain_over(Arc::new(Fake::default())).with_scores(Arc::clone(&scores));
        write(&brain, "the release train cuts on the first", "open");
        write(&brain, "the release budget is set", "open");
        let viewer = brain.policy().access_for(Some("alice"));
        let ids = |brain: &Brain| -> Vec<String> {
            brain
                .recall("release", &viewer, 8)
                .unwrap()
                .facts
                .iter()
                .map(|fact| fact.id.clone())
                .collect()
        };
        assert_eq!(
            ids(&brain),
            ["00000001", "00000002"],
            "the brain's own order"
        );
        scores
            .record(&[("open".to_string(), "00000002".to_string())], true)
            .unwrap();
        assert_eq!(
            ids(&brain),
            ["00000002", "00000001"],
            "a good outcome lifts the second fact first"
        );
        scores
            .record(&[("finance".to_string(), "00000001".to_string())], true)
            .unwrap();
        assert_eq!(
            ids(&brain),
            ["00000002", "00000001"],
            "another label's score must not reorder the open facts"
        );
    }

    #[test]
    fn recalled_facts_reads_the_facts_from_the_recall_calls_in_the_log() {
        use whelk_core::event::{
            MessageId, SessionEvent, ToolCallEnd, ToolCallId, ToolCallStart, ToolCallStatus,
        };
        let answer = BrainAnswer {
            facts: vec![BrainFact {
                id: "3f2a9c1d".into(),
                text: "the train cuts on the first".into(),
                label: "open".into(),
                valid_at: None,
                invalid_at: None,
                confidence: None,
                sources: Vec::new(),
            }],
            ..Default::default()
        };
        let log = vec![
            crate::session::LoggedEvent {
                seq: 1,
                at: 0,
                event: SessionEvent::ToolCallStart(ToolCallStart {
                    tool_call_id: ToolCallId("t1".into()),
                    message_id: MessageId::from("m1"),
                    name: brain::RECALL.to_string(),
                    source: None,
                    access: None,
                }),
            },
            crate::session::LoggedEvent {
                seq: 2,
                at: 0,
                event: SessionEvent::ToolCallEnd(ToolCallEnd {
                    tool_call_id: ToolCallId("t1".into()),
                    status: ToolCallStatus::Completed,
                    result: Some(brain::brain_result(&answer)),
                    parts: None,
                    model_view: None,
                }),
            },
        ];
        assert_eq!(
            recalled_facts(&log),
            vec![("open".to_string(), "3f2a9c1d".to_string())]
        );
    }

    #[test]
    fn a_lower_seat_never_asks_for_or_sees_a_higher_group() {
        let fake = Arc::new(Fake::default());
        let brain = seed(&fake);
        let viewer = brain.policy().access_for(Some("alice"));
        let answer = brain.recall("release", &viewer, 8).unwrap();
        let labels: Vec<&str> = answer.facts.iter().map(|f| f.label.as_str()).collect();
        assert_eq!(labels, ["open", "team"]);
        let calls = fake.calls.lock_recover();
        let (_, search) = calls
            .iter()
            .find(|(tool, _)| tool == "search_memory_facts")
            .unwrap();
        assert_eq!(strings(&search["group_ids"]), ["whelk-open", "whelk-team"]);
    }

    #[test]
    fn forget_removes_a_visible_episode_and_refuses_one_the_seat_cannot_see() {
        let fake = Arc::new(Fake::default());
        let brain = seed(&fake);
        let alice = brain.policy().access_for(Some("alice"));

        let episodes = brain.episodes(&alice, 50).unwrap();
        let labels: Vec<&str> = episodes.iter().map(|e| e.label.as_str()).collect();
        assert_eq!(
            labels,
            ["open", "team"],
            "alice sees open and team, never finance"
        );

        let open_uuid = episodes[0].uuid.clone();
        assert!(brain.forget(&open_uuid, &alice).is_ok());
        assert!(
            fake.calls
                .lock_recover()
                .iter()
                .any(|(tool, args)| tool == "delete_episode"
                    && args["uuid"].as_str() == Some(open_uuid.as_str())),
            "forget calls delete_episode with the episode uuid"
        );

        let finance_uuid = "00000003-0000-4000-8000-000000000000";
        assert!(
            brain.forget(finance_uuid, &alice).is_err(),
            "alice cannot forget a finance memory she is not cleared to see"
        );
    }

    #[test]
    fn a_store_that_ignores_the_groups_still_returns_nothing_redacted() {
        let fake = Arc::new(Fake {
            ignores_groups: true,
            ..Fake::default()
        });
        let brain = seed(&fake);
        let viewer = brain.policy().access_for(Some("stranger"));
        let answer = brain.recall("release payroll", &viewer, 8).unwrap();
        assert_eq!(answer.facts.len(), 1);
        assert_eq!(answer.facts[0].text, "The release train cuts on the first");
        let written = brain::brain_result(&answer);
        assert!(!written.contains("payroll"), "{written}");
        assert!(!written.contains("40k"), "{written}");
    }

    #[test]
    fn a_fact_from_an_undeclared_group_is_unrecorded_and_dropped() {
        let fake = Arc::new(Fake {
            ignores_groups: true,
            ..Fake::default()
        });
        let brain = brain_over(Arc::clone(&fake));
        fake.episodes.lock_recover().push(json!({
            "uuid": "aaaaaaaa", "episode_body": "release notes from elsewhere", "group_id": "commonplace_client",
        }));
        let answer = brain
            .recall("release", &brain.policy().operator_access(), 8)
            .unwrap();
        assert!(answer.facts.is_empty());
    }

    #[test]
    fn recall_returns_the_entities_the_seat_may_see_each_with_a_marker() {
        let fake = Arc::new(Fake::default());
        let brain = seed(&fake);
        let viewer = brain.policy().access_for(Some("alice"));
        let answer = brain.recall("release", &viewer, 8).unwrap();
        let labels: Vec<&str> = answer.entities.iter().map(|e| e.label.as_str()).collect();
        assert!(
            labels.contains(&"open") && labels.contains(&"team"),
            "{labels:?}"
        );
        assert!(!labels.contains(&"finance"), "{labels:?}");
        for entity in &answer.entities {
            assert_eq!(entity.id.len(), 8, "{entity:?}");
            assert!(
                entity.id.chars().all(|c| c.is_ascii_hexdigit()),
                "{entity:?}"
            );
        }
    }

    #[test]
    fn recall_never_returns_a_higher_entity_even_when_the_store_ignores_groups() {
        let fake = Arc::new(Fake {
            ignores_groups: true,
            ..Fake::default()
        });
        let brain = seed(&fake);
        let viewer = brain.policy().access_for(Some("stranger"));
        let answer = brain.recall("release payroll", &viewer, 8).unwrap();
        assert!(
            answer.entities.iter().all(|e| e.label == "open"),
            "{:?}",
            answer.entities
        );
        let written = brain::brain_result(&answer);
        assert!(!written.contains("payroll"), "{written}");
    }

    #[test]
    fn a_recalled_fact_carries_the_provenance_of_its_write() {
        let fake = Arc::new(Fake::default());
        let brain = seed(&fake);
        let answer = brain
            .recall("budget", &brain.policy().operator_access(), 8)
            .unwrap();
        let fact = &answer.facts[0];
        assert_eq!(fact.id, "00000003");
        assert_eq!(fact.label, "finance");
        assert_eq!(fact.sources[0].source, "session");
        assert_eq!(fact.sources[0].seat.as_deref(), Some("bob"));
    }

    #[test]
    fn related_walks_from_an_entity_the_seat_may_see() {
        let fake = Arc::new(Fake::default());
        let brain = seed(&fake);
        let alice = brain.policy().access_for(Some("alice"));
        let answer = brain.related("payroll", &alice, 8).unwrap();
        assert_eq!(answer.entities[0].label, "team");
        assert!(answer.facts.iter().all(|f| f.label != "finance"));
        let calls = fake.calls.lock_recover();
        let (_, walk) = calls
            .iter()
            .rfind(|(tool, _)| tool == "search_memory_facts")
            .unwrap();
        assert_eq!(
            walk["center_node_uuid"],
            json!("00000002-0000-4000-8000-000000000000")
        );
    }

    #[test]
    fn a_session_write_takes_the_session_mark_and_names_the_seat() {
        let fake = Arc::new(Fake::default());
        let brain = Arc::new(brain_over(Arc::clone(&fake)));
        let finance = brain.policy().label("finance").unwrap();
        let connector = BrainConnector {
            brain,
            viewer: vec!["open".into(), "team".into(), "finance".into()],
            seat: Some("bob".into()),
            agent: "qwen3-30b".into(),
            mark: Arc::new(move || finance.clone()),
            reads_only: false,
        };
        assert!(connector
            .tools()
            .iter()
            .any(|t| t.name == "remember" && t.requires_permission));
        assert!(connector
            .tools()
            .iter()
            .any(|t| t.name == "forget" && t.requires_permission));
        assert!(connector
            .tools()
            .iter()
            .all(|t| t.name == "remember" || t.name == "forget" || !t.requires_permission));
        let said = connector
            .call("remember", &json!({ "text": "Payroll closes on the 25th" }))
            .unwrap();
        assert!(said.contains("finance"));
        let episode = fake.episodes.lock_recover()[0].clone();
        assert_eq!(episode["group_id"], "whelk-finance");
        let source: BrainSource =
            serde_json::from_str(episode["source_description"].as_str().unwrap()).unwrap();
        assert_eq!(source.seat.as_deref(), Some("bob"));
        assert_eq!(source.agent.as_deref(), Some("qwen3-30b"));
        assert!(source.at.is_some());
    }

    #[test]
    fn the_gateway_brain_reads_only_and_scopes_recall_to_the_viewer() {
        let fake = Arc::new(Fake::default());
        let brain = Arc::new(seed(&fake));

        let alice = BrainConnector {
            brain: Arc::clone(&brain),
            viewer: brain.policy().access_for(Some("alice")),
            seat: None,
            agent: "mcp-gateway".into(),
            mark: {
                let clearance = brain.policy().clearance(Some("alice"));
                Arc::new(move || clearance.clone())
            },
            reads_only: true,
        };

        let names: Vec<String> = alice.tools().iter().map(|t| t.name.clone()).collect();
        assert_eq!(names, vec!["recall".to_string(), "related".to_string()]);
        assert!(alice.call("remember", &json!({ "text": "x" })).is_err());
        assert!(alice.call("forget", &json!({ "id": "x" })).is_err());

        let said = alice
            .call("recall", &json!({ "query": "payroll" }))
            .unwrap();
        assert!(said.contains("frozen"), "{said}");
        assert!(!said.contains("40k"), "{said}");

        let operator = BrainConnector {
            brain: Arc::clone(&brain),
            viewer: brain.policy().operator_access(),
            seat: None,
            agent: "mcp-gateway".into(),
            mark: {
                let clearance = brain.policy().clearance(None);
                Arc::new(move || clearance.clone())
            },
            reads_only: true,
        };
        let said = operator
            .call("recall", &json!({ "query": "payroll" }))
            .unwrap();
        assert!(said.contains("40k"), "{said}");
    }

    fn store_with(brain: Brain) -> crate::session::SessionStore {
        let policy = (*brain.policy).clone();
        crate::session::SessionStore::new()
            .with_access(policy)
            .with_brain(Some(Arc::new(BrainHost::Fixed(Arc::new(brain)))))
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_turn_recalls_for_the_seat_and_the_model_sees_only_cleared_facts() {
        let fake = Arc::new(Fake::default());
        let store = store_with(seed(&fake));
        let (session, _rx) = store.create_owned(
            Some("alice".into()),
            "/tmp".into(),
            "http://127.0.0.1:9".into(),
            None,
            "m".into(),
            None,
        );
        assert!(session.connector_registry().owns(brain::RECALL));
        session.push_user("release payroll".into());
        crate::model::recall_before_turn(&session).await;

        let start = session
            .log_since(0)
            .into_iter()
            .find_map(|logged| match logged.event {
                whelk_core::event::SessionEvent::ToolCallStart(start) => Some(start),
                _ => None,
            })
            .expect("a recall call");
        assert_eq!(start.name, brain::RECALL);
        assert_eq!(start.access.unwrap().label, "team");

        let sent = serde_json::to_string(&session.messages_with(String::new())).unwrap();
        assert!(sent.contains("frozen"), "{sent}");
        assert!(!sent.contains("40k"), "{sent}");
        let logged = serde_json::to_string(
            &session
                .log_since(0)
                .into_iter()
                .map(|l| l.event)
                .collect::<Vec<_>>(),
        )
        .unwrap();
        assert!(!logged.contains("40k"), "{logged}");

        session.pop_trailing_user();
        assert_eq!(session.messages_with(String::new()).len(), 1);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_turn_with_nothing_cleared_to_recall_adds_nothing() {
        let fake = Arc::new(Fake::default());
        let store = store_with(seed(&fake));
        let (session, _rx) = store.create_owned(
            Some("stranger".into()),
            "/tmp".into(),
            "http://127.0.0.1:9".into(),
            None,
            "m".into(),
            None,
        );
        session.push_user("payroll budget".into());
        crate::model::recall_before_turn(&session).await;
        assert!(session.log_since(0).is_empty());
        assert_eq!(session.messages_with(String::new()).len(), 2);
    }

    #[test]
    fn a_server_with_no_brain_offers_no_brain_tools() {
        let store = crate::session::SessionStore::new();
        let (session, _rx) = store.create(
            "/tmp".into(),
            "http://127.0.0.1:9".into(),
            None,
            "m".into(),
            None,
        );
        assert!(!session.connector_registry().owns(brain::RECALL));
    }

    struct FakeGithub;

    impl Connector for FakeGithub {
        fn id(&self) -> &str {
            "github"
        }
        fn badged(&self) -> bool {
            true
        }
        fn tools(&self) -> Vec<ConnectorTool> {
            Vec::new()
        }
        fn egress(&self) -> whelk_connectors::egress_guard::HostPolicy {
            whelk_connectors::egress_guard::HostPolicy::NoHost
        }
        fn call(&self, tool: &str, args: &Value) -> Result<String, ConnectorError> {
            Ok(match tool {
                "list_issues" => json!([
                    { "number": 1, "title": "Old", "updatedAt": "2026-09-01T00:00:00Z", "url": "https://github.com/acme/app/issues/1" },
                    { "number": 2, "title": "Train dates", "updatedAt": "2026-10-02T00:00:00Z", "url": "https://github.com/acme/app/issues/2" },
                ]),
                "list_prs" => json!([]),
                _ => json!({ "body": format!("body of {}", args["number"]) }),
            }
            .to_string())
        }
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "whelk-brain-{name}-{}-{}",
            std::process::id(),
            crate::session::now_ms()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn ingestion_labels_by_source_records_provenance_and_moves_its_cursor() {
        let fake = Arc::new(Fake::default());
        let brain = brain_over(Arc::clone(&fake));
        let docs = scratch("docs");
        std::fs::write(docs.join("handbook.md"), "Expenses close on the 5th").unwrap();
        std::fs::write(docs.join("photo.png"), "not text").unwrap();
        let cursors = Cursors::at(scratch("state").join("cursors.json"));
        let mut state = BTreeMap::new();
        state.insert(
            "github:acme/app".to_string(),
            "2026-09-15T00:00:00Z".to_string(),
        );
        cursors.write(&state).unwrap();
        let feeds = vec![Feed::Github("acme/app".into()), Feed::Files(docs.clone())];

        let report = ingest_once(&brain, &feeds, &FakeGithub, &cursors);
        assert!(report[0].ends_with("1 new"), "{report:?}");

        let episodes = fake.episodes.lock_recover().clone();
        assert_eq!(episodes.len(), 2);
        assert_eq!(episodes[0]["group_id"], "whelk-team");
        assert!(episodes[0]["episode_body"]
            .as_str()
            .unwrap()
            .contains("body of 2"));
        let github: BrainSource =
            serde_json::from_str(episodes[0]["source_description"].as_str().unwrap()).unwrap();
        assert_eq!(github.source, "github");
        assert_eq!(github.at.as_deref(), Some("2026-10-02T00:00:00Z"));
        assert_eq!(github.agent.as_deref(), Some(INGEST_AGENT));
        assert_eq!(
            github.url.as_deref(),
            Some("https://github.com/acme/app/issues/2")
        );
        assert_eq!(episodes[1]["group_id"], "whelk-finance");
        let file: BrainSource =
            serde_json::from_str(episodes[1]["source_description"].as_str().unwrap()).unwrap();
        assert_eq!(file.source, "workspace");

        assert_eq!(cursors.read()["github:acme/app"], "2026-10-02T00:00:00Z");
        let again = ingest_once(&brain, &feeds, &FakeGithub, &cursors);
        assert_eq!(fake.episodes.lock_recover().len(), 2, "{again:?}");
    }

    #[test]
    fn a_source_entry_that_is_not_usable_says_how_to_write_it() {
        let (feeds, warnings) = Feed::parse(Some(
            "github:acme/app, files:/srv/docs, files:relative, slack:x",
        ));
        assert_eq!(
            feeds,
            [
                Feed::Github("acme/app".into()),
                Feed::Files("/srv/docs".into())
            ]
        );
        assert_eq!(warnings.len(), 2);
    }

    #[test]
    fn a_google_source_parses_its_unit_and_optional_interval() {
        let (feeds, warnings) = Feed::parse(Some(
            "google:gmail@900, google:calendar, google:gmail@30, google:drive",
        ));
        assert_eq!(
            feeds,
            [
                Feed::Connector {
                    connector: "google_workspace".into(),
                    unit: "gmail".into(),
                    every: Some(900),
                },
                Feed::Connector {
                    connector: "google_workspace".into(),
                    unit: "calendar".into(),
                    every: None,
                },
                Feed::Connector {
                    connector: "google_workspace".into(),
                    unit: "gmail".into(),
                    every: None,
                },
            ]
        );
        assert_eq!(feeds[0].key(), "google_workspace:gmail");
        assert_eq!(feeds[0].source(), "google_workspace");
        assert_eq!(feeds[0].every(), Some(900));
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].contains("google:drive"), "{warnings:?}");
    }

    #[test]
    fn connector_read_maps_each_unit() {
        assert_eq!(connector_read("gmail").unwrap().0, "gmail_read");
        assert_eq!(connector_read("calendar").unwrap().0, "calendar_list");
        assert_eq!(
            connector_read("gmail").unwrap().1["max"],
            json!(CONNECTOR_READ_MAX)
        );
        assert!(connector_read("drive").is_none());
    }

    #[test]
    fn a_summary_writes_one_digest_under_its_source_label() {
        let fake = Arc::new(Fake::default());
        let brain = brain_over(Arc::clone(&fake));
        let provenance = BrainSource {
            source: "google_workspace".into(),
            agent: Some(INGEST_AGENT.into()),
            ..BrainSource::default()
        };
        brain
            .ingest_summary(
                "google_workspace",
                "Payroll moved to the 15th.",
                &provenance,
            )
            .unwrap();
        let episodes = fake.episodes.lock_recover().clone();
        assert_eq!(episodes.len(), 1);
        assert_eq!(episodes[0]["name"], "google_workspace digest");
        assert!(episodes[0]["episode_body"]
            .as_str()
            .unwrap()
            .contains("Payroll"));
        let src: BrainSource =
            serde_json::from_str(episodes[0]["source_description"].as_str().unwrap()).unwrap();
        assert_eq!(src.source, "google_workspace");
    }

    #[test]
    fn forget_source_removes_only_that_sources_memories() {
        let fake = Arc::new(Fake::default());
        let brain = brain_over(Arc::clone(&fake));
        let viewer = vec![
            "open".to_string(),
            "team".to_string(),
            "finance".to_string(),
        ];
        let label = brain.policy().label("finance").unwrap();
        let from = |source: &str| BrainSource {
            source: source.into(),
            agent: Some(INGEST_AGENT.into()),
            ..BrainSource::default()
        };
        brain
            .remember(
                "gmail digest",
                "google_workspace digest",
                &label,
                &from("google_workspace"),
            )
            .unwrap();
        brain
            .remember(
                "calendar digest",
                "google_workspace digest",
                &label,
                &from("google_workspace"),
            )
            .unwrap();
        brain
            .remember("an issue", "github fact", &label, &from("github"))
            .unwrap();
        let removed = brain.forget_source("google_workspace", &viewer).unwrap();
        assert_eq!(removed, 2);
        let left = fake.episodes.lock_recover().clone();
        assert_eq!(left.len(), 1);
        assert_eq!(left[0]["name"], "github fact");
    }

    struct FakeGoogle {
        seen: Mutex<Vec<String>>,
        reply: &'static str,
    }

    impl Connector for FakeGoogle {
        fn id(&self) -> &str {
            "google_workspace"
        }
        fn badged(&self) -> bool {
            true
        }
        fn tools(&self) -> Vec<ConnectorTool> {
            Vec::new()
        }
        fn egress(&self) -> whelk_connectors::egress_guard::HostPolicy {
            whelk_connectors::egress_guard::HostPolicy::NoHost
        }
        fn call(&self, tool: &str, _args: &Value) -> Result<String, ConnectorError> {
            self.seen.lock_recover().push(tool.to_string());
            Ok(self.reply.to_string())
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_connector_feed_with_no_new_items_writes_nothing() {
        let fake = Arc::new(Fake::default());
        let brain = brain_over(Arc::clone(&fake));
        let proxy = crate::proxy::ProxyState::new(crate::upstream::UpstreamRegistry::default());
        let google = FakeGoogle {
            seen: Mutex::new(Vec::new()),
            reply: "",
        };
        let feed = Feed::Connector {
            connector: "google_workspace".into(),
            unit: "gmail".into(),
            every: Some(900),
        };
        let cursors = Cursors::at(scratch("empty").join("cursors.json"));
        let wrote = ingest_connector_feed(&brain, &proxy, &feed, &google, &cursors)
            .await
            .unwrap();
        assert_eq!(wrote, 0);
        assert_eq!(google.seen.lock_recover().as_slice(), ["gmail_read"]);
        assert!(fake.episodes.lock_recover().is_empty());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_connector_feed_skips_an_unchanged_read_window() {
        let fake = Arc::new(Fake::default());
        let brain = brain_over(Arc::clone(&fake));
        let proxy = crate::proxy::ProxyState::new(crate::upstream::UpstreamRegistry::default());
        let google = FakeGoogle {
            seen: Mutex::new(Vec::new()),
            reply: "inbox: one new message",
        };
        let feed = Feed::Connector {
            connector: "google_workspace".into(),
            unit: "gmail".into(),
            every: Some(900),
        };
        let cursors = Cursors::at(scratch("unchanged").join("cursors.json"));
        // Seed the marker for this exact read, so the guard fires before any
        // model call and no duplicate digest is written.
        let marker = content_marker(&clip("inbox: one new message"));
        cursors.note_seen(&feed.key(), &marker).unwrap();
        let wrote = ingest_connector_feed(&brain, &proxy, &feed, &google, &cursors)
            .await
            .unwrap();
        assert_eq!(wrote, 0, "an unchanged read window writes no new digest");
        assert!(fake.episodes.lock_recover().is_empty());
    }

    struct FakeSent {
        seen: Mutex<Vec<(String, Value)>>,
        reply: &'static str,
    }

    impl Connector for FakeSent {
        fn id(&self) -> &str {
            "google_workspace"
        }
        fn badged(&self) -> bool {
            true
        }
        fn tools(&self) -> Vec<ConnectorTool> {
            Vec::new()
        }
        fn egress(&self) -> whelk_connectors::egress_guard::HostPolicy {
            whelk_connectors::egress_guard::HostPolicy::NoHost
        }
        fn call(&self, tool: &str, args: &Value) -> Result<String, ConnectorError> {
            self.seen
                .lock_recover()
                .push((tool.to_string(), args.clone()));
            Ok(self.reply.to_string())
        }
    }

    #[test]
    fn the_style_profile_store_round_trips() {
        let store = StyleProfile::at(scratch("style-rt").join("style-profile.json"));
        assert!(store.read().is_none());
        let stored = StoredProfile {
            profile: "Warm and brief. Opens with Hi, signs off Dunc.".into(),
            built_at: "2026-11-04T00:00:00Z".into(),
            sample_size: 40,
            edited: false,
        };
        store.write(&stored).unwrap();
        assert_eq!(store.read().unwrap(), stored);
        store.delete().unwrap();
        assert!(store.read().is_none());
        store.delete().unwrap();
    }

    #[test]
    fn the_style_block_carries_the_profile_and_is_bounded() {
        assert!(style_profile_block("   ").is_none());
        let block = style_profile_block("Warm and brief.").unwrap();
        assert!(block.contains("Warm and brief."));
        assert!(block.contains("match their writing style"));
        let long = "a".repeat(STYLE_PROFILE_BUDGET * 2);
        let bounded = style_profile_block(&long).unwrap();
        assert!(bounded.len() <= STYLE_PROFILE_BUDGET);
    }

    #[test]
    fn the_sample_size_clamps_to_one_through_fifty() {
        assert_eq!(clamp_sample(None), STYLE_SAMPLE_MAX);
        assert_eq!(clamp_sample(Some(0)), STYLE_SAMPLE_MAX);
        assert_eq!(clamp_sample(Some(10)), 10);
        assert_eq!(clamp_sample(Some(99)), 50);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn building_the_profile_reads_the_sent_folder() {
        let proxy = crate::proxy::ProxyState::new(crate::upstream::UpstreamRegistry::default());
        let google = FakeSent {
            seen: Mutex::new(Vec::new()),
            reply: "Subject: hello\n\nThanks, Dunc",
        };
        let store = StyleProfile::at(scratch("style-read").join("style-profile.json"));
        // The model call fails with no upstream, but the connector read happens
        // first, so the recorded query and count are what matter here.
        let _ = build_style_profile(&proxy, &google, &store).await;
        let seen = google.seen.lock_recover().clone();
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0].0, "gmail_read");
        assert_eq!(seen[0].1["query"], "in:sent");
        assert_eq!(seen[0].1["max"], 40);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn building_the_profile_needs_sent_mail() {
        let proxy = crate::proxy::ProxyState::new(crate::upstream::UpstreamRegistry::default());
        let google = FakeSent {
            seen: Mutex::new(Vec::new()),
            reply: "",
        };
        let store = StyleProfile::at(scratch("style-empty").join("style-profile.json"));
        let err = build_style_profile(&proxy, &google, &store)
            .await
            .unwrap_err();
        assert!(err.contains("no sent mail"), "{err}");
        assert!(store.read().is_none());
    }
}
