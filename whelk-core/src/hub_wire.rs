use serde_json::{json, Map, Value};

use crate::client_failure::ClientFailure;
use crate::openai_chat::{header, server_sentence, ChatFailure, WireRequest};
use crate::seat_report::{seat_has_other_credential, seat_is_refusal};

pub const HUB_PROTOCOL: u32 = 1;
pub const HUB_CONNECT_SECONDS: u32 = 10;
const HUB_READ_SECONDS: u32 = 15;
const HUB_CHANGES_SECONDS: u32 = 600;
const HUB_MENTION_SECONDS: u32 = 5;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, uniffi::Record)]
pub struct HubQuery {
    pub name: String,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, uniffi::Record)]
pub struct HubCall {
    pub method: String,
    pub path: String,
    pub query: Vec<HubQuery>,
    pub body: Option<String>,
    pub timeout_seconds: u32,
    pub event_stream: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, uniffi::Record)]
pub struct HubSessionAsk {
    pub workspace: String,
    pub model: String,
    pub model_endpoint: Option<String>,
    pub system_prompt: Option<String>,
    pub policy: Option<String>,
    pub mcp_servers: Vec<String>,
    pub skills: Vec<String>,
    pub git: Option<HubGitSource>,
}

/// A repo for the server to clone into a new workspace at mint, in place of a
/// workspace path. The server clones on its host, outside the sandbox.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, uniffi::Record)]
pub struct HubGitSource {
    pub remote: String,
    pub base: String,
    pub branch: String,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, uniffi::Record)]
pub struct HubHandshake {
    pub name: String,
    pub version: String,
    pub wire_protocol: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub device_public_key: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, uniffi::Record)]
pub struct HubCheckpoint {
    pub reference: String,
    pub commit: String,
    pub turn: i64,
    pub label: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, uniffi::Record)]
pub struct HubEgress {
    pub policy: Option<String>,
    pub hosts: Option<Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, uniffi::Record)]
pub struct HubConnector {
    pub id: String,
    pub display_name: String,
    pub badged: bool,
    pub egress: Option<HubEgress>,
    pub enabled: bool,
    pub auth: String,
    pub access: Option<String>,
    pub cost_micros: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, uniffi::Record)]
pub struct HubMentions {
    pub candidates: Vec<String>,
    pub total: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, uniffi::Record)]
pub struct HubMcpServer {
    pub name: String,
    pub healthy: bool,
    pub problem: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, uniffi::Record)]
pub struct HubDevice {
    pub kind: String,
    pub bundle_id: String,
    pub registered_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, uniffi::Record)]
pub struct HubSkill {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, uniffi::Record)]
pub struct HubWorkspace {
    pub path: String,
    pub source: String,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, uniffi::Record)]
pub struct HubBroughtServer {
    pub id: String,
    pub transport: String,
    pub reaches: Option<String>,
    pub program: Option<String>,
    pub verified: bool,
    pub tier: Option<String>,
    pub served: bool,
    pub refusal: Option<String>,
    pub boundary: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, uniffi::Record)]
pub struct HubBrought {
    pub gateway_enabled: bool,
    pub brought: Vec<HubBroughtServer>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, uniffi::Record)]
pub struct HubLoopStatus {
    pub active: bool,
    pub spent_micros: Option<u64>,
    pub spend_cap_micros: Option<u64>,
    pub loop_spent_micros: Option<u64>,
    pub rule_flags: Vec<String>,
    pub hooks_run: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, uniffi::Record)]
pub struct HubVitals {
    pub load: Option<Vec<f64>>,
    pub cores: Option<i64>,
    pub memory_total: Option<i64>,
    pub memory_free: Option<i64>,
    pub uptime: Option<i64>,
    pub thermal_pressure: Option<String>,
    pub sessions: i64,
    pub loops: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, uniffi::Record)]
pub struct HubSessionSummary {
    pub session_id: String,
    pub workspace: String,
    pub model: String,
    pub looping: bool,
    pub loop_remaining: i64,
    pub loop_total: i64,
    pub scheduled: bool,
    pub interval_secs: Option<i64>,
    pub awaiting_you: bool,
    pub turns: i64,
    /// working, waiting_for_you, done or idle (WHK-1862). An older server that
    /// does not send it reads as idle.
    pub status: String,
    /// The parent session when this row is a subagent, so the list nests it
    /// under its parent.
    pub parent_id: Option<String>,
    pub shared: bool,
}

/// One top-level session with its subagents, in the order the list shows them
/// (WHK-1862). The grouping lives here so every client nests the same way.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, uniffi::Record)]
pub struct HubSessionGroup {
    pub session: HubSessionSummary,
    pub children: Vec<HubSessionSummary>,
}

/// A lower rank sorts first: waiting for you at the top, then working, then
/// idle, then done. An unknown status sorts with idle.
pub fn status_rank(status: &str) -> u8 {
    match status {
        "waiting_for_you" => 0,
        "working" => 1,
        "done" => 3,
        _ => 2,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, uniffi::Record)]
pub struct HubDigestSession {
    pub session_id: String,
    pub workspace: String,
    pub turns: i64,
    pub tools_run: i64,
    pub tools_failed: i64,
    pub awaiting_you: bool,
    pub errors: i64,
    pub last_word: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, uniffi::Record)]
pub struct HubDigest {
    pub sessions: Vec<HubDigestSession>,
    pub quiet: i64,
    pub awaiting_you: i64,
}

/// One line of the "while you were away" summary (WHK-1913). The list it sits
/// in names its category. `link` opens the item: a `whelk://` route, or a
/// conversation id.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, uniffi::Record)]
pub struct HubAwayItem {
    pub title: String,
    pub detail: String,
    pub link: String,
    pub at_ms: Option<i64>,
}

/// What changed since this device last opened (WHK-1913): the sessions that
/// finished, the sessions that wait on you, the approvals you gave or that wait,
/// and the new org brain facts under your labels. The server builds it, scoped
/// to your seat, from a `since` this device keeps. Each device keeps its own
/// last visit, so one device's glance does not clear another's.
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, uniffi::Record)]
pub struct HubAway {
    pub finished: Vec<HubAwayItem>,
    pub waiting: Vec<HubAwayItem>,
    pub approvals: Vec<HubAwayItem>,
    pub facts: Vec<HubAwayItem>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, uniffi::Record)]
pub struct ToolDiffLine {
    pub op: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, uniffi::Record)]
pub struct ToolVersion {
    pub version: i64,
    pub kind: String,
    pub text: String,
    pub at: i64,
    pub from: Option<i64>,
    pub diff: Vec<ToolDiffLine>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, uniffi::Record)]
pub struct ReviewedTool {
    pub name: String,
    pub source: String,
    pub kind: String,
    pub enabled: bool,
    pub reads: Option<bool>,
    pub description: String,
    pub version: i64,
    pub versions: Vec<ToolVersion>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, uniffi::Record)]
pub struct ApiToolSource {
    pub id: String,
    pub title: String,
    pub document: String,
    pub base_url: String,
    pub credential: bool,
    pub skipped: Vec<String>,
    pub drafting: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, uniffi::Record)]
pub struct ToolReview {
    pub tools: Vec<ReviewedTool>,
    pub sources: Vec<ApiToolSource>,
}

fn get(path: String, timeout_seconds: u32) -> HubCall {
    HubCall {
        method: "GET".into(),
        path,
        query: Vec::new(),
        body: None,
        timeout_seconds,
        event_stream: false,
    }
}

fn post(path: String, body: Option<Value>, timeout_seconds: u32) -> HubCall {
    HubCall {
        method: "POST".into(),
        path,
        query: Vec::new(),
        body: body.map(|it| it.to_string()),
        timeout_seconds,
        event_stream: false,
    }
}

fn delete(path: String, timeout_seconds: u32) -> HubCall {
    HubCall {
        method: "DELETE".into(),
        ..get(path, timeout_seconds)
    }
}

fn with_query(mut call: HubCall, name: &str, value: String) -> HubCall {
    call.query.push(HubQuery {
        name: name.into(),
        value,
    });
    call
}

fn segment(raw: &str) -> String {
    raw.bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                (byte as char).to_string()
            }
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

fn session_path(session_id: &str, rest: &str) -> String {
    if rest.is_empty() {
        format!("session/{}", segment(session_id))
    } else {
        format!("session/{}/{rest}", segment(session_id))
    }
}

#[uniffi::export]
pub fn hub_wire_request(base_url: String, call: HubCall, bearer: Option<String>) -> WireRequest {
    let mut url = format!("{}/{}", base_url.trim_end_matches('/'), call.path);
    if !call.query.is_empty() {
        let query: Vec<String> = call
            .query
            .iter()
            .map(|item| format!("{}={}", segment(&item.name), segment(&item.value)))
            .collect();
        url = format!("{url}?{}", query.join("&"));
    }
    let mut headers = Vec::new();
    if call.body.is_some() {
        headers.push(header("Content-Type", "application/json"));
    }
    if call.event_stream {
        headers.push(header("Accept", "text/event-stream"));
    }
    if let Some(bearer) = bearer.as_deref().map(str::trim).filter(|it| !it.is_empty()) {
        headers.push(header("Authorization", &format!("Bearer {bearer}")));
    }
    WireRequest {
        url,
        method: call.method,
        headers,
        body: call.body,
    }
}

#[uniffi::export]
pub fn hub_handshake_call() -> HubCall {
    get("app".into(), HUB_CONNECT_SECONDS)
}

pub fn hub_session_body(ask: &HubSessionAsk) -> Value {
    let mut body = json!({ "model": ask.model });
    if !ask.workspace.trim().is_empty() {
        body["workspace"] = ask.workspace.clone().into();
    }
    let filled = |value: &Option<String>| {
        value
            .as_deref()
            .map(str::trim)
            .filter(|it| !it.is_empty())
            .map(str::to_string)
    };
    if let Some(endpoint) = filled(&ask.model_endpoint) {
        body["model_endpoint"] = endpoint.into();
    }
    if let Some(prompt) = ask
        .system_prompt
        .as_deref()
        .filter(|it| !it.trim().is_empty())
    {
        body["system_prompt"] = prompt.into();
    }
    if let Some(policy) = filled(&ask.policy) {
        body["policy"] = policy.into();
    }
    if !ask.mcp_servers.is_empty() {
        body["mcp_servers"] = json!(ask.mcp_servers);
    }
    if !ask.skills.is_empty() {
        body["skills"] = json!(ask.skills);
    }
    if let Some(git) = &ask.git {
        body["git"] = json!({
            "remote": git.remote,
            "base": git.base,
            "branch": git.branch,
        });
    }
    body
}

#[uniffi::export]
pub fn hub_mint_call(ask: HubSessionAsk, path: String) -> HubCall {
    post(
        path.trim_matches('/').to_string(),
        Some(hub_session_body(&ask)),
        HUB_CONNECT_SECONDS,
    )
}

#[uniffi::export]
pub fn hub_events_call(session_id: String, since: Option<i64>) -> HubCall {
    let mut call = with_query(get("events".into(), 0), "session", session_id);
    if let Some(since) = since {
        call = with_query(call, "since", since.to_string());
    }
    call.event_stream = true;
    call
}

#[uniffi::export]
pub fn hub_share_call(session_id: String) -> HubCall {
    post(
        session_path(&session_id, "share"),
        Some(json!({})),
        HUB_READ_SECONDS,
    )
}

#[uniffi::export]
pub fn hub_unshare_call(session_id: String) -> HubCall {
    delete(session_path(&session_id, "share"), HUB_READ_SECONDS)
}

#[uniffi::export]
pub fn parse_hub_share(body: String) -> Option<String> {
    text(&object(&body)?, "share").filter(|share| crate::watch_link::is_share_token(share))
}

#[uniffi::export]
pub fn hub_watch_call(share: String) -> HubCall {
    get(format!("watch/{}", segment(&share)), HUB_READ_SECONDS)
}

#[uniffi::export]
pub fn hub_watch_events_call(share: String, since: Option<i64>) -> HubCall {
    let mut call = get(format!("watch/{}/events", segment(&share)), 0);
    if let Some(since) = since {
        call = with_query(call, "since", since.to_string());
    }
    call.event_stream = true;
    call
}

#[uniffi::export]
pub fn parse_hub_watch(body: String) -> Option<HubSessionSummary> {
    summary_row(&object(&body)?)
}

#[uniffi::export]
pub fn hub_message_call(
    session_id: String,
    text: String,
    queue_id: Option<String>,
    message_id: Option<String>,
    images: Vec<String>,
    timeout_seconds: u32,
) -> HubCall {
    let mut body = json!({ "text": text });
    if let Some(queue_id) = queue_id {
        body["queue_id"] = queue_id.into();
    }
    if let Some(message_id) = message_id {
        body["message_id"] = message_id.into();
    }
    if !images.is_empty() {
        body["images"] = json!(images);
    }
    post(
        session_path(&session_id, "message"),
        Some(body),
        timeout_seconds,
    )
}

/// One seat the client picked for a council (WHK-608): the server and the
/// model it should answer on.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, uniffi::Record)]
pub struct HubCouncilSeat {
    pub server: String,
    pub model: String,
}

/// One endpoint a client can pick for a council (WHK-608): the server, its
/// exposure class, and the models it serves.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize, uniffi::Record)]
pub struct CouncilSeatOption {
    pub server: String,
    #[serde(default)]
    pub exposure: String,
    #[serde(default)]
    pub models: Vec<String>,
}

/// Ask a session which seats a council could fan to (WHK-608).
#[uniffi::export]
pub fn hub_council_seats_call(session_id: String) -> HubCall {
    get(
        session_path(&session_id, "council/seats"),
        HUB_CONNECT_SECONDS,
    )
}

/// Read the seat list the server returned, so every client parses it one way.
#[uniffi::export]
pub fn parse_council_seats(body: String) -> Vec<CouncilSeatOption> {
    serde_json::from_str::<Value>(&body)
        .ok()
        .and_then(|value| value.get("seats").cloned())
        .and_then(|seats| serde_json::from_value(seats).ok())
        .unwrap_or_default()
}

/// Start a council on a session: fan the prompt to the picked seats, review,
/// and synthesize (WHK-608). The server resolves each seat's exposure and
/// orchestrates the stages into the session tail.
#[uniffi::export]
pub fn hub_council_call(
    session_id: String,
    text: String,
    seats: Vec<HubCouncilSeat>,
    review: bool,
    chairman: Option<String>,
) -> HubCall {
    let mut body = json!({
        "text": text,
        "seats": seats
            .iter()
            .map(|seat| json!({ "server": seat.server, "model": seat.model }))
            .collect::<Vec<_>>(),
        "review": review,
    });
    if let Some(chairman) = chairman {
        body["chairman"] = chairman.into();
    }
    post(session_path(&session_id, "council"), Some(body), 0)
}

#[uniffi::export]
pub fn hub_model_call(session_id: String, model: String) -> HubCall {
    post(
        session_path(&session_id, "model"),
        Some(json!({ "model": model })),
        0,
    )
}

#[uniffi::export]
pub fn hub_permission_call(session_id: String, request_id: String, option_id: String) -> HubCall {
    post(
        session_path(
            &session_id,
            &format!("permissions/{}", segment(&request_id)),
        ),
        Some(json!({ "option_id": option_id })),
        HUB_CONNECT_SECONDS,
    )
}

#[uniffi::export]
pub fn hub_abort_call(session_id: String) -> HubCall {
    post(session_path(&session_id, "abort"), Some(json!({})), 0)
}

#[uniffi::export]
pub fn hub_diff_call(session_id: String) -> HubCall {
    get(session_path(&session_id, "diff"), HUB_READ_SECONDS)
}

#[uniffi::export]
pub fn hub_changes_call(session_id: String) -> HubCall {
    get(session_path(&session_id, "changes"), HUB_READ_SECONDS)
}

#[uniffi::export]
pub fn hub_refs_call(session_id: String) -> HubCall {
    get(session_path(&session_id, "changes/refs"), HUB_READ_SECONDS)
}

#[uniffi::export]
pub fn hub_change_diff_call(session_id: String, path: String) -> HubCall {
    with_query(
        get(session_path(&session_id, "changes/diff"), HUB_READ_SECONDS),
        "path",
        path,
    )
}

#[uniffi::export]
pub fn hub_write_changes_call(
    session_id: String,
    action: String,
    fields: std::collections::HashMap<String, String>,
) -> HubCall {
    let body: Map<String, Value> = fields
        .into_iter()
        .map(|(key, value)| (key, Value::String(value)))
        .collect();
    post(
        session_path(&session_id, &format!("changes/{}", segment(&action))),
        Some(Value::Object(body)),
        HUB_CHANGES_SECONDS,
    )
}

#[uniffi::export]
pub fn hub_checkpoints_call(session_id: String) -> HubCall {
    get(session_path(&session_id, "checkpoints"), HUB_READ_SECONDS)
}

#[uniffi::export]
pub fn hub_rewind_call(session_id: String, index: i64) -> HubCall {
    post(
        session_path(&session_id, "rewind"),
        Some(json!({ "index": index })),
        HUB_READ_SECONDS,
    )
}

#[uniffi::export]
pub fn hub_start_loop_call(
    session_id: String,
    prompt: String,
    max_iterations: u32,
    done_marker: Option<String>,
    max_spend_micros: u64,
) -> HubCall {
    let mut body = json!({
        "prompt": prompt,
        "max_iterations": max_iterations,
        "max_spend_micros": max_spend_micros,
    });
    if let Some(marker) = done_marker.filter(|it| !it.is_empty()) {
        body["done_marker"] = marker.into();
    }
    post(
        session_path(&session_id, "loop"),
        Some(body),
        HUB_READ_SECONDS,
    )
}

#[uniffi::export]
pub fn hub_verdict_call(
    session_id: String,
    message_id: String,
    verdict: String,
    correction: Option<String>,
) -> HubCall {
    let mut body = json!({ "message_id": message_id, "verdict": verdict });
    if let Some(correction) = correction.filter(|it| !it.is_empty()) {
        body["correction"] = correction.into();
    }
    post(
        session_path(&session_id, "verdict"),
        Some(body),
        HUB_READ_SECONDS,
    )
}

#[uniffi::export]
pub fn hub_stop_loop_call(session_id: String) -> HubCall {
    post(
        session_path(&session_id, "loop/stop"),
        None,
        HUB_READ_SECONDS,
    )
}

#[uniffi::export]
pub fn hub_loop_status_call(session_id: String) -> HubCall {
    get(session_path(&session_id, "loop"), HUB_READ_SECONDS)
}

#[uniffi::export]
pub fn hub_session_connectors_call(session_id: String) -> HubCall {
    get(session_path(&session_id, "connectors"), HUB_READ_SECONDS)
}

#[uniffi::export]
pub fn hub_set_connector_call(session_id: String, connector_id: String, enabled: bool) -> HubCall {
    post(
        session_path(
            &session_id,
            &format!("connectors/{}", segment(&connector_id)),
        ),
        Some(json!({ "enabled": enabled })),
        HUB_READ_SECONDS,
    )
}

#[uniffi::export]
pub fn hub_connector_auth_call(connector_id: String) -> HubCall {
    get(
        format!("connectors/{}/auth/where", segment(&connector_id)),
        HUB_READ_SECONDS,
    )
}

#[uniffi::export]
pub fn hub_connector_access_call(connector_id: String, access: String) -> HubCall {
    post(
        format!("connectors/{}/access", segment(&connector_id)),
        Some(json!({ "access": access })),
        HUB_READ_SECONDS,
    )
}

#[uniffi::export]
pub fn hub_catalog_call() -> HubCall {
    get("connectors".into(), HUB_READ_SECONDS)
}

#[uniffi::export]
pub fn hub_brought_call() -> HubCall {
    get("connectors/brought".into(), HUB_READ_SECONDS)
}

#[uniffi::export]
pub fn hub_mcp_servers_call() -> HubCall {
    get("mcp/servers".into(), HUB_READ_SECONDS)
}

#[uniffi::export]
pub fn hub_devices_call() -> HubCall {
    get("push/devices".into(), HUB_READ_SECONDS)
}

#[uniffi::export]
pub fn hub_skills_call() -> HubCall {
    get("skills".into(), HUB_READ_SECONDS)
}

#[uniffi::export]
pub fn hub_workspaces_call() -> HubCall {
    get("workspaces".into(), HUB_READ_SECONDS)
}

#[uniffi::export]
pub fn hub_mentions_call(session_id: String, prefix: String) -> HubCall {
    with_query(
        get(session_path(&session_id, "mentions"), HUB_MENTION_SECONDS),
        "prefix",
        prefix,
    )
}

#[uniffi::export]
pub fn hub_sessions_call() -> HubCall {
    get("sessions".into(), HUB_READ_SECONDS)
}

#[uniffi::export]
pub fn hub_vitals_call() -> HubCall {
    get("vitals".into(), 0)
}

#[uniffi::export]
pub fn hub_digest_call() -> HubCall {
    get("digest".into(), 0)
}

#[uniffi::export]
pub fn hub_away_call(since: Option<i64>) -> HubCall {
    let call = get("away".into(), HUB_READ_SECONDS);
    match since {
        Some(ms) => with_query(call, "since", ms.to_string()),
        None => call,
    }
}

#[uniffi::export]
pub fn hub_tool_review_call() -> HubCall {
    get("tools".into(), HUB_READ_SECONDS)
}

#[uniffi::export]
pub fn hub_set_tool_call(name: String, enabled: bool) -> HubCall {
    tool_change(&name, "enabled", json!({ "enabled": enabled }))
}

#[uniffi::export]
pub fn hub_describe_tool_call(name: String, text: String) -> HubCall {
    tool_change(&name, "description", json!({ "text": text }))
}

#[uniffi::export]
pub fn hub_rollback_tool_call(name: String, version: i64) -> HubCall {
    tool_change(&name, "rollback", json!({ "version": version }))
}

fn tool_change(name: &str, action: &str, body: Value) -> HubCall {
    post(
        format!("tools/{}/{action}", segment(name)),
        Some(body),
        HUB_READ_SECONDS,
    )
}

#[uniffi::export]
pub fn hub_expected_protocol() -> u32 {
    HUB_PROTOCOL
}

#[uniffi::export]
pub fn hub_handshake(status: u16, body: String) -> HubHandshake {
    let empty = HubHandshake {
        name: String::new(),
        version: String::new(),
        wire_protocol: None,
        device_public_key: None,
    };
    if status == 404 {
        return empty;
    }
    let Some(object) = object(&body) else {
        return empty;
    };
    let wire_protocol = match object.get("protocol") {
        Some(Value::Number(number)) => number.as_u64().map(|it| it as u32),
        Some(Value::String(text)) => text.trim().parse().ok(),
        _ => None,
    };
    HubHandshake {
        name: text(&object, "name").unwrap_or_default(),
        version: text(&object, "version").unwrap_or_default(),
        wire_protocol,
        device_public_key: text(&object, "device_public_key").filter(|it| !it.is_empty()),
    }
}

#[uniffi::export]
pub fn hub_incompatibility(handshake: HubHandshake, address: String) -> Option<ClientFailure> {
    match handshake.wire_protocol {
        Some(HUB_PROTOCOL) => None,
        hub => Some(ClientFailure::ProtocolMismatch {
            address,
            hub,
            client: HUB_PROTOCOL,
        }),
    }
}

#[uniffi::export]
pub fn hub_refusal(status: u16, body: String) -> ClientFailure {
    if status == 403 {
        if let Some(said) =
            server_sentence(&body).filter(|said| said.to_lowercase().contains("seat"))
        {
            return ClientFailure::ServerRefused { said };
        }
    }
    ClientFailure::Chat {
        failure: ChatFailure::Http {
            status,
            body: body.into_bytes(),
            retry_after: None,
            now_seconds: 0,
        },
    }
}

#[uniffi::export]
pub fn hub_is_refusal(status: u16) -> bool {
    seat_is_refusal(status)
}

#[uniffi::export]
pub fn hub_retry_bearer(
    status: u16,
    token: Option<String>,
    member: Option<String>,
) -> Option<String> {
    (seat_is_refusal(status) && seat_has_other_credential(token.as_deref(), member.as_deref()))
        .then_some(member)
        .flatten()
}

#[uniffi::export]
pub fn hub_mint_falls_through(status: u16) -> bool {
    seat_is_refusal(status)
}

fn object(body: &str) -> Option<Map<String, Value>> {
    match serde_json::from_str::<Value>(body) {
        Ok(Value::Object(object)) => Some(object),
        _ => None,
    }
}

fn text(object: &Map<String, Value>, key: &str) -> Option<String> {
    object.get(key).and_then(Value::as_str).map(str::to_string)
}

fn flag(object: &Map<String, Value>, key: &str, default: bool) -> bool {
    object.get(key).and_then(Value::as_bool).unwrap_or(default)
}

fn number(object: &Map<String, Value>, key: &str) -> Option<i64> {
    object.get(key).and_then(Value::as_i64)
}

fn micros(object: &Map<String, Value>, key: &str) -> Result<Option<u64>, ()> {
    match object.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => value.as_u64().map(Some).ok_or(()),
    }
}

fn strings(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn rows(object: &Map<String, Value>, key: &str) -> Option<Vec<Map<String, Value>>> {
    Some(
        object
            .get(key)?
            .as_array()?
            .iter()
            .filter_map(|row| row.as_object().cloned())
            .collect(),
    )
}

#[uniffi::export]
pub fn hub_session_id(body: String) -> Option<String> {
    text(&object(&body)?, "session_id").filter(|it| !it.is_empty())
}

#[uniffi::export]
pub fn hub_images_withheld(body: String) -> bool {
    object(&body).is_some_and(|it| flag(&it, "images_withheld", false))
}

#[uniffi::export]
pub fn hub_diff(body: String) -> Option<String> {
    text(&object(&body)?, "diff")
}

#[uniffi::export]
pub fn hub_patch(body: String) -> Option<String> {
    text(&object(&body)?, "patch")
}

#[uniffi::export]
pub fn hub_loop_stopped(body: String) -> bool {
    object(&body).is_some_and(|it| flag(&it, "stopped", false))
}

#[uniffi::export]
pub fn hub_auth_url(body: String, base_url: String) -> Option<String> {
    let object = object(&body)?;
    let path = text(&object, "auth_path")?;
    if path.starts_with("http://") || path.starts_with("https://") {
        return Some(path);
    }
    let base = base_url.trim_end_matches('/');
    let origin_end = base
        .find("://")
        .and_then(|at| base[at + 3..].find('/').map(|slash| at + 3 + slash))
        .unwrap_or(base.len());
    Some(if path.starts_with('/') {
        format!("{}{path}", &base[..origin_end])
    } else {
        format!("{base}/{path}")
    })
}

#[uniffi::export]
pub fn hub_checkpoints(body: String) -> Option<Vec<HubCheckpoint>> {
    rows(&object(&body)?, "checkpoints")?
        .iter()
        .map(|row| {
            Some(HubCheckpoint {
                reference: text(row, "reference")?,
                commit: text(row, "commit")?,
                turn: number(row, "turn")?,
                label: text(row, "label")?,
                created_at: number(row, "created_at")?,
            })
        })
        .collect()
}

fn egress(value: Option<&Value>) -> Option<HubEgress> {
    let object = value?.as_object()?;
    Some(HubEgress {
        policy: text(object, "policy"),
        hosts: object.get("hosts").and_then(Value::as_array).map(|hosts| {
            hosts
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        }),
    })
}

#[uniffi::export]
pub fn hub_connectors(body: String) -> Option<Vec<HubConnector>> {
    let mut connectors = Vec::new();
    for row in rows(&object(&body)?, "connectors")? {
        let cost_micros = micros(&row, "cost_micros").ok()?;
        let Some(id) = text(&row, "id") else {
            continue;
        };
        connectors.push(HubConnector {
            display_name: text(&row, "display_name").unwrap_or_else(|| id.clone()),
            badged: flag(&row, "badged", false),
            egress: egress(row.get("egress")),
            enabled: flag(&row, "enabled", false),
            auth: text(&row, "auth").unwrap_or_else(|| "not_required".into()),
            access: text(&row, "access"),
            cost_micros,
            id,
        });
    }
    Some(connectors)
}

#[uniffi::export]
pub fn hub_mentions(body: String) -> HubMentions {
    let Some(object) = object(&body) else {
        return HubMentions {
            candidates: Vec::new(),
            total: 0,
        };
    };
    let candidates = strings(object.get("candidates"));
    HubMentions {
        total: number(&object, "total").unwrap_or(candidates.len() as i64),
        candidates,
    }
}

#[uniffi::export]
pub fn hub_mcp_servers(body: String) -> Option<Vec<HubMcpServer>> {
    rows(&object(&body)?, "servers")?
        .iter()
        .map(|row| {
            Some(HubMcpServer {
                name: text(row, "name")?,
                healthy: flag(row, "healthy", false),
                problem: text(row, "problem"),
            })
        })
        .collect()
}

#[uniffi::export]
pub fn hub_devices(body: String) -> Option<Vec<HubDevice>> {
    Some(
        rows(&object(&body)?, "devices")?
            .iter()
            .map(|row| HubDevice {
                kind: text(row, "kind").unwrap_or_default(),
                bundle_id: text(row, "bundle_id").unwrap_or_default(),
                registered_at: number(row, "registered_at").unwrap_or(0),
            })
            .collect(),
    )
}

#[uniffi::export]
pub fn hub_skills(body: String) -> Option<Vec<HubSkill>> {
    Some(
        rows(&object(&body)?, "skills")?
            .iter()
            .map(|row| HubSkill {
                id: text(row, "id").unwrap_or_default(),
                name: text(row, "name").unwrap_or_default(),
                version: text(row, "version").unwrap_or_default(),
                description: text(row, "description").unwrap_or_default(),
            })
            .collect(),
    )
}

#[uniffi::export]
pub fn hub_workspaces(body: String) -> Option<Vec<HubWorkspace>> {
    rows(&object(&body)?, "workspaces")?
        .iter()
        .map(|row| {
            Some(HubWorkspace {
                path: text(row, "path")?,
                source: text(row, "source").unwrap_or_else(|| "recent".to_string()),
            })
        })
        .collect()
}

#[uniffi::export]
pub fn hub_picked_mcp_servers(servers: Vec<HubMcpServer>, picked: Vec<String>) -> Vec<String> {
    servers
        .into_iter()
        .filter(|server| server.healthy && picked.contains(&server.name))
        .map(|server| server.name)
        .collect()
}

#[uniffi::export]
pub fn hub_brought(body: String) -> Option<HubBrought> {
    let object = object(&body)?;
    Some(HubBrought {
        gateway_enabled: flag(&object, "gateway_enabled", false),
        brought: rows(&object, "brought")
            .unwrap_or_default()
            .iter()
            .filter_map(|row| {
                let transport = match text(row, "transport").as_deref() {
                    Some(it @ ("remote" | "stdio")) => it.to_string(),
                    _ => "unknown".to_string(),
                };
                Some(HubBroughtServer {
                    id: text(row, "id")?,
                    transport,
                    reaches: text(row, "reaches"),
                    program: text(row, "program"),
                    verified: flag(row, "verified", false),
                    tier: text(row, "tier"),
                    served: flag(row, "served", true),
                    refusal: text(row, "refusal"),
                    boundary: text(row, "boundary"),
                })
            })
            .collect(),
    })
}

#[uniffi::export]
pub fn hub_loop_status(body: String) -> Option<HubLoopStatus> {
    let object = object(&body)?;
    Some(HubLoopStatus {
        active: flag(&object, "active", false),
        spent_micros: micros(&object, "spent_micros").ok()?,
        spend_cap_micros: micros(&object, "spend_cap_micros").ok()?,
        loop_spent_micros: micros(&object, "loop_spent_micros").ok()?,
        rule_flags: strings(object.get("rule_flags")),
        hooks_run: strings(object.get("hooks_run")),
    })
}

#[uniffi::export]
pub fn hub_vitals(body: String) -> Option<HubVitals> {
    let object = object(&body)?;
    Some(HubVitals {
        load: object
            .get("load")
            .and_then(Value::as_array)
            .map(|load| load.iter().filter_map(Value::as_f64).collect()),
        cores: number(&object, "cores"),
        memory_total: number(&object, "memory_total"),
        memory_free: number(&object, "memory_free"),
        uptime: number(&object, "uptime"),
        thermal_pressure: text(&object, "thermal_pressure"),
        sessions: number(&object, "sessions")?,
        loops: number(&object, "loops")?,
    })
}

#[uniffi::export]
pub fn hub_sessions(body: String) -> Option<Vec<HubSessionSummary>> {
    Some(
        rows(&object(&body)?, "sessions")?
            .iter()
            .filter_map(summary_row)
            .collect(),
    )
}

fn summary_row(row: &Map<String, Value>) -> Option<HubSessionSummary> {
    Some(HubSessionSummary {
        session_id: text(row, "session_id").filter(|it| !it.is_empty())?,
        workspace: text(row, "workspace").unwrap_or_default(),
        model: text(row, "model").unwrap_or_default(),
        looping: flag(row, "looping", false),
        loop_remaining: number(row, "loop_remaining").unwrap_or(0),
        loop_total: number(row, "loop_total").unwrap_or(0),
        scheduled: flag(row, "scheduled", false),
        interval_secs: number(row, "interval_secs"),
        awaiting_you: flag(row, "awaiting_you", false),
        turns: number(row, "turns").unwrap_or(0),
        status: text(row, "status")
            .filter(|it| !it.is_empty())
            .unwrap_or_else(|| "idle".to_string()),
        parent_id: text(row, "parent_id").filter(|it| !it.is_empty()),
        shared: flag(row, "shared", false),
    })
}

/// Parse the sessions and nest each subagent under its parent, in the order the
/// list shows them: top-level sessions sorted by status (waiting first), and
/// each session's subagents under it, sorted the same way (WHK-1862).
#[uniffi::export]
pub fn hub_session_groups(body: String) -> Option<Vec<HubSessionGroup>> {
    Some(group_sessions(hub_sessions(body)?))
}

fn away_item(row: &Map<String, Value>) -> Option<HubAwayItem> {
    Some(HubAwayItem {
        title: text(row, "title").filter(|it| !it.is_empty())?,
        detail: text(row, "detail").unwrap_or_default(),
        link: text(row, "link").unwrap_or_default(),
        at_ms: number(row, "at_ms"),
    })
}

#[uniffi::export]
pub fn hub_away(body: String) -> Option<HubAway> {
    let root = object(&body)?;
    let list = |key: &str| -> Vec<HubAwayItem> {
        rows(&root, key)
            .map(|rows| rows.iter().filter_map(away_item).collect())
            .unwrap_or_default()
    };
    Some(HubAway {
        finished: list("finished"),
        waiting: list("waiting"),
        approvals: list("approvals"),
        facts: list("facts"),
    })
}

fn group_sessions(sessions: Vec<HubSessionSummary>) -> Vec<HubSessionGroup> {
    let by_rank = |a: &HubSessionSummary, b: &HubSessionSummary| {
        status_rank(&a.status)
            .cmp(&status_rank(&b.status))
            .then(b.turns.cmp(&a.turns))
            .then(a.session_id.cmp(&b.session_id))
    };
    let ids: std::collections::HashSet<&str> =
        sessions.iter().map(|it| it.session_id.as_str()).collect();
    // A row is top-level when it has no parent, or its parent is not in the
    // list (an orphaned subagent still shows rather than vanishing).
    let is_top = |it: &HubSessionSummary| {
        it.parent_id
            .as_deref()
            .is_none_or(|parent| !ids.contains(parent))
    };
    let mut parents: Vec<HubSessionSummary> =
        sessions.iter().filter(|it| is_top(it)).cloned().collect();
    parents.sort_by(by_rank);
    parents
        .into_iter()
        .map(|session| {
            let mut children: Vec<HubSessionSummary> = sessions
                .iter()
                .filter(|it| it.parent_id.as_deref() == Some(session.session_id.as_str()))
                .cloned()
                .collect();
            children.sort_by(by_rank);
            HubSessionGroup { session, children }
        })
        .collect()
}

#[uniffi::export]
pub fn hub_digest(body: String) -> Option<HubDigest> {
    let object = object(&body)?;
    Some(HubDigest {
        sessions: rows(&object, "sessions")?
            .iter()
            .map(|row| {
                Some(HubDigestSession {
                    session_id: text(row, "session_id")?,
                    workspace: text(row, "workspace")?,
                    turns: number(row, "turns")?,
                    tools_run: number(row, "tools_run")?,
                    tools_failed: number(row, "tools_failed")?,
                    awaiting_you: row.get("awaiting_you")?.as_bool()?,
                    errors: number(row, "errors")?,
                    last_word: text(row, "last_word"),
                })
            })
            .collect::<Option<_>>()?,
        quiet: number(&object, "quiet")?,
        awaiting_you: number(&object, "awaiting_you")?,
    })
}

fn tool_version(row: &Map<String, Value>) -> Option<ToolVersion> {
    Some(ToolVersion {
        version: number(row, "version")?,
        kind: text(row, "kind")?,
        text: text(row, "text")?,
        at: number(row, "at")?,
        from: number(row, "from"),
        diff: rows(row, "diff")?
            .iter()
            .map(|line| {
                Some(ToolDiffLine {
                    op: text(line, "op")?,
                    text: text(line, "text")?,
                })
            })
            .collect::<Option<_>>()?,
    })
}

fn reviewed_tool(row: &Map<String, Value>) -> Option<ReviewedTool> {
    Some(ReviewedTool {
        name: text(row, "name")?,
        source: text(row, "source")?,
        kind: text(row, "kind")?,
        enabled: row.get("enabled")?.as_bool()?,
        reads: row.get("reads").and_then(Value::as_bool),
        description: text(row, "description")?,
        version: number(row, "version")?,
        versions: rows(row, "versions")?
            .iter()
            .map(tool_version)
            .collect::<Option<_>>()?,
    })
}

#[uniffi::export]
pub fn hub_reviewed_tool(body: String) -> Option<ReviewedTool> {
    reviewed_tool(&object(&body)?)
}

#[uniffi::export]
pub fn hub_tool_review(body: String) -> Option<ToolReview> {
    let object = object(&body)?;
    Some(ToolReview {
        tools: rows(&object, "tools")?
            .iter()
            .map(reviewed_tool)
            .collect::<Option<_>>()?,
        sources: rows(&object, "sources")
            .unwrap_or_default()
            .iter()
            .filter_map(|row| {
                Some(ApiToolSource {
                    id: text(row, "id")?,
                    title: text(row, "title")?,
                    document: text(row, "document").unwrap_or_default(),
                    base_url: text(row, "base_url")?,
                    credential: flag(row, "credential", false),
                    skipped: strings(row.get("skipped")),
                    drafting: flag(row, "drafting", false),
                })
            })
            .collect(),
    })
}

#[uniffi::export]
pub fn hub_connect_seconds() -> u32 {
    HUB_CONNECT_SECONDS
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_workspaces_call_reads_the_server_list() {
        assert_eq!(hub_workspaces_call().path, "workspaces");
    }

    #[test]
    fn the_share_calls_post_and_delete_on_the_session() {
        let share = hub_share_call("ses_1".into());
        assert_eq!(
            (share.method.as_str(), share.path.as_str()),
            ("POST", "session/ses_1/share")
        );
        let unshare = hub_unshare_call("ses_1".into());
        assert_eq!(
            (unshare.method.as_str(), unshare.path.as_str()),
            ("DELETE", "session/ses_1/share")
        );
        assert!(unshare.body.is_none());
    }

    #[test]
    fn the_watch_calls_read_by_the_share_token() {
        let summary = hub_watch_call("shr_abc".into());
        assert_eq!(
            (summary.method.as_str(), summary.path.as_str()),
            ("GET", "watch/shr_abc")
        );
        assert!(!summary.event_stream);
        let events = hub_watch_events_call("shr_abc".into(), Some(-1));
        assert_eq!(events.path, "watch/shr_abc/events");
        assert!(events.event_stream);
        assert_eq!(events.query[0].name, "since");
        assert_eq!(events.query[0].value, "-1");
        assert_eq!(hub_watch_call("shr_a/b".into()).path, "watch/shr_a%2Fb");
    }

    #[test]
    fn a_share_answer_and_a_watch_summary_parse() {
        assert_eq!(
            parse_hub_share(r#"{"share":"shr_abc"}"#.into()),
            Some("shr_abc".to_string())
        );
        assert_eq!(parse_hub_share(r#"{"share":"../x"}"#.into()), None);
        assert_eq!(parse_hub_share("{}".into()), None);
        let watched = parse_hub_watch(
            r#"{"session_id":"ses_1","workspace":"/w","model":"m","status":"working","shared":true}"#
                .into(),
        )
        .expect("a summary");
        assert_eq!(watched.session_id, "ses_1");
        assert_eq!(watched.status, "working");
        assert!(watched.shared);
        assert!(parse_hub_watch(r#"{"error":"gone"}"#.into()).is_none());
    }

    #[test]
    fn a_session_row_reads_whether_it_is_shared() {
        let rows = hub_sessions(
            r#"{"sessions":[{"session_id":"a","shared":true},{"session_id":"b"}]}"#.into(),
        )
        .expect("rows");
        assert!(rows[0].shared);
        assert!(!rows[1].shared, "an older server reads as not shared");
    }

    #[test]
    fn the_council_call_posts_the_seats_and_the_plan() {
        let call = hub_council_call(
            "s1".into(),
            "why the sky".into(),
            vec![
                HubCouncilSeat {
                    server: "gpu-box".into(),
                    model: "qwen3".into(),
                },
                HubCouncilSeat {
                    server: "anthropic".into(),
                    model: "claude".into(),
                },
            ],
            true,
            Some("gpu-box".into()),
        );
        assert_eq!(call.method, "POST");
        assert_eq!(call.path, "session/s1/council");
        let body: Value = serde_json::from_str(call.body.as_deref().unwrap()).unwrap();
        assert_eq!(body["text"], "why the sky");
        assert_eq!(body["review"], true);
        assert_eq!(body["chairman"], "gpu-box");
        assert_eq!(body["seats"][1]["server"], "anthropic");
    }

    #[test]
    fn the_seat_list_parses_one_way_for_every_client() {
        let body = serde_json::json!({
            "seats": [
                { "server": "gpu-box", "exposure": "local", "models": ["qwen3"] },
                { "server": "anthropic", "exposure": "cloud", "models": ["claude"] },
            ]
        })
        .to_string();
        let seats = parse_council_seats(body);
        assert_eq!(seats.len(), 2);
        assert_eq!(seats[0].server, "gpu-box");
        assert_eq!(seats[1].exposure, "cloud");
        assert_eq!(seats[0].models, vec!["qwen3".to_string()]);
        // A body with no seats is empty, never an error.
        assert!(parse_council_seats("{}".into()).is_empty());
    }

    #[test]
    fn hub_sessions_reads_the_status_and_defaults_it_to_idle() {
        let body = serde_json::json!({ "sessions": [
            { "session_id": "a", "status": "working" },
            { "session_id": "b" },
        ] })
        .to_string();
        let sessions = hub_sessions(body).expect("a list");
        assert_eq!(sessions[0].status, "working");
        assert_eq!(sessions[1].status, "idle", "an older server reads as idle");
        assert_eq!(sessions[1].parent_id, None);
    }

    #[test]
    fn hub_session_groups_nests_subagents_and_puts_waiting_first() {
        let body = serde_json::json!({ "sessions": [
            { "session_id": "chat", "status": "idle" },
            { "session_id": "run", "status": "working" },
            { "session_id": "sub", "status": "waiting_for_you", "parent_id": "run" },
            { "session_id": "ask", "status": "waiting_for_you" },
        ] })
        .to_string();
        let groups = hub_session_groups(body).expect("groups");
        // Top level is sorted waiting first, then working, then idle; the
        // subagent nests under its parent and is not a top-level row.
        let tops: Vec<&str> = groups
            .iter()
            .map(|g| g.session.session_id.as_str())
            .collect();
        assert_eq!(tops, ["ask", "run", "chat"]);
        let run = groups
            .iter()
            .find(|g| g.session.session_id == "run")
            .unwrap();
        assert_eq!(run.children.len(), 1);
        assert_eq!(run.children[0].session_id, "sub");
    }

    #[test]
    fn hub_session_groups_keeps_an_orphan_subagent_as_a_top_row() {
        let body = serde_json::json!({ "sessions": [
            { "session_id": "sub", "status": "working", "parent_id": "gone" },
        ] })
        .to_string();
        let groups = hub_session_groups(body).expect("groups");
        assert_eq!(
            groups.len(),
            1,
            "an orphan still shows rather than vanishing"
        );
        assert_eq!(groups[0].session.session_id, "sub");
    }

    #[test]
    fn a_mint_body_carries_a_clone_source_and_omits_an_empty_workspace() {
        let ask = HubSessionAsk {
            workspace: String::new(),
            model: "m".to_string(),
            model_endpoint: None,
            system_prompt: None,
            policy: None,
            mcp_servers: Vec::new(),
            skills: Vec::new(),
            git: Some(HubGitSource {
                remote: "git@github.com:owner/repo.git".to_string(),
                base: "main".to_string(),
                branch: "feature/x".to_string(),
            }),
        };
        let body = hub_session_body(&ask);
        assert!(
            body.get("workspace").is_none(),
            "an empty workspace is omitted: {body}"
        );
        assert_eq!(body["git"]["remote"], "git@github.com:owner/repo.git");
        assert_eq!(body["git"]["base"], "main");
        assert_eq!(body["git"]["branch"], "feature/x");

        let plain = HubSessionAsk { git: None, ..ask };
        assert!(
            hub_session_body(&plain).get("git").is_none(),
            "no clone source means no git field"
        );
    }

    #[test]
    fn a_mint_body_carries_chosen_skills_and_omits_an_empty_list() {
        let ask = HubSessionAsk {
            workspace: "/w".to_string(),
            model: "m".to_string(),
            model_endpoint: None,
            system_prompt: None,
            policy: None,
            mcp_servers: Vec::new(),
            skills: vec!["pdf".to_string(), "xlsx".to_string()],
            git: None,
        };
        let body = hub_session_body(&ask);
        assert_eq!(body["skills"], json!(["pdf", "xlsx"]));

        let none = HubSessionAsk {
            skills: Vec::new(),
            ..ask
        };
        assert!(
            hub_session_body(&none).get("skills").is_none(),
            "an empty skills list is omitted so the server keeps every skill available"
        );
    }

    #[test]
    fn a_skills_body_decodes_each_skill() {
        let body = r#"{"skills":[
            {"id":"pdf","name":"PDF","version":"1.0.0","description":"Fill PDFs.","skill":"skill://pdf/SKILL.md","resources":[]},
            {"id":"xlsx","name":"Spreadsheets","version":"2.1.0","description":"Edit sheets."}
        ]}"#;
        let decoded = hub_skills(body.to_string()).expect("the body decodes");
        assert_eq!(decoded.len(), 2);
        assert_eq!(decoded[0].id, "pdf");
        assert_eq!(decoded[0].name, "PDF");
        assert_eq!(decoded[0].version, "1.0.0");
        assert_eq!(decoded[0].description, "Fill PDFs.");
        assert_eq!(decoded[1].id, "xlsx");
        assert_eq!(decoded[1].description, "Edit sheets.");
    }

    #[test]
    fn a_skills_call_reads_the_skills_route() {
        let call = hub_skills_call();
        assert_eq!(call.path, "skills");
        assert_eq!(call.method, "GET");
    }

    #[test]
    fn a_workspaces_body_decodes_with_the_source_of_each() {
        let body = r#"{"workspaces":[{"path":"/w/one","source":"configured"},{"path":"/w/two","source":"recent"}]}"#;
        let decoded = hub_workspaces(body.to_string()).expect("the body decodes");
        assert_eq!(decoded.len(), 2);
        assert_eq!(decoded[0].path, "/w/one");
        assert_eq!(decoded[0].source, "configured");
        assert_eq!(decoded[1].source, "recent");
    }

    #[test]
    fn a_workspace_with_no_source_falls_back_to_recent() {
        let body = r#"{"workspaces":[{"path":"/w/one"}]}"#;
        let decoded = hub_workspaces(body.to_string()).expect("the body decodes");
        assert_eq!(decoded[0].source, "recent");
    }

    #[test]
    fn the_handshake_reads_the_server_device_public_key_when_present() {
        let with = hub_handshake(
            200,
            r#"{"name":"whelk-hub","version":"1","protocol":1,"device_public_key":"ab12cd"}"#
                .to_string(),
        );
        assert_eq!(with.name, "whelk-hub");
        assert_eq!(
            with.device_public_key.as_deref(),
            Some("ab12cd"),
            "a client reads the server seat-signing key from the handshake to verify a free seat"
        );
        let without = hub_handshake(
            200,
            r#"{"name":"whelk-hub","version":"1","protocol":1}"#.to_string(),
        );
        assert_eq!(
            without.device_public_key, None,
            "an older server that names no device key reads as none"
        );
    }
}
