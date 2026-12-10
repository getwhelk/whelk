use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bytes::Bytes;
use http_body_util::{BodyExt, Full, Limited, StreamBody};
use hyper::body::Frame;
use hyper::body::Incoming;
use hyper::{Method, Request, Response, StatusCode, Uri};
use hyper_util::rt::TokioIo;
use tokio::net::TcpStream;
use tokio_rustls::rustls;

use crate::anthropic_native::{
    completion_json, messages_request, round_of, speaks_messages, wants_stream, wants_usage,
    ChunkEncoder, ThinkingMemory, ToolNames,
};
use crate::held_turn::HeldTurns;
use crate::http::{json, ResponseBody};
use crate::lock::LockRecover;
use crate::route_table::{virtual_model_id, virtual_task, Ladder, RouteTable, VIRTUAL_PREFIX};
use crate::upstream::{Exposure, Upstream, UpstreamRegistry};
use whelk_core::routing::RouterTask;

const MAX_PROXY_BODY_BYTES: usize = 32 * 1024 * 1024;

const CATALOG_TTL: Duration = Duration::from_secs(60);

const MAX_AFFINITY_ENTRIES: usize = 512;

const CONVERSATION_HEADER: &str = "x-whelk-conversation";
pub(crate) const WORKSPACE_HEADER: &str = "x-whelk-workspace";

const TIMEZONE_HEADER: &str = "x-whelk-timezone";

const TZ_OFFSET_HEADER: &str = "x-whelk-tz-offset-min";

fn inject_dated_system(
    body: &mut serde_json::Value,
    timezone: Option<&str>,
    tz_offset: Option<i64>,
    now: i64,
) {
    let Some(zone) = timezone else {
        return;
    };
    let Some(messages) = body.get_mut("messages").and_then(|m| m.as_array_mut()) else {
        return;
    };
    let line = crate::prompt::now_line(now, tz_offset.unwrap_or(0), zone);
    messages.insert(0, serde_json::json!({ "role": "system", "content": line }));
}

pub struct ProxyState {
    pub registry: UpstreamRegistry,
    pub routes: RouteTable,
    pub ladder: Ladder,
    catalog: Mutex<CatalogCache>,
    affinity: Mutex<Affinity>,
    windows: Mutex<BTreeMap<String, (Option<usize>, Instant)>>,
    thinking: Arc<Mutex<ThinkingMemory>>,
    pub held: Arc<HeldTurns>,
}

#[derive(Default)]
struct CatalogCache {
    models: BTreeMap<String, (Vec<String>, Instant)>,
}

#[derive(Default)]
struct Affinity {
    seen: Vec<(String, String)>,
}

impl Affinity {
    fn get(&self, conversation: &str) -> Option<&str> {
        self.seen
            .iter()
            .find(|(id, _)| id == conversation)
            .map(|(_, upstream)| upstream.as_str())
    }

    fn remember(&mut self, conversation: String, upstream: String) {
        if let Some(entry) = self.seen.iter_mut().find(|(id, _)| *id == conversation) {
            entry.1 = upstream;
            return;
        }
        if self.seen.len() >= MAX_AFFINITY_ENTRIES {
            self.seen.remove(0);
        }
        self.seen.push((conversation, upstream));
    }
}

impl ProxyState {
    pub fn new(registry: UpstreamRegistry) -> Self {
        Self::with_routes(registry, RouteTable::default())
    }

    pub fn with_routes(registry: UpstreamRegistry, routes: RouteTable) -> Self {
        ProxyState {
            registry,
            routes,
            ladder: Ladder::default(),
            catalog: Mutex::new(CatalogCache::default()),
            affinity: Mutex::new(Affinity::default()),
            windows: Mutex::new(BTreeMap::new()),
            thinking: Arc::new(Mutex::new(ThinkingMemory::default())),
            held: Arc::new(HeldTurns::default()),
        }
    }

    pub fn with_ladder(mut self, ladder: Ladder) -> Self {
        self.ladder = ladder;
        self
    }

    pub fn enabled(&self) -> bool {
        !self.registry.is_empty()
    }

    fn cached_catalog(&self) -> BTreeMap<String, Vec<String>> {
        self.catalog
            .lock_recover()
            .models
            .iter()
            .filter(|(_, (_, at))| at.elapsed() < CATALOG_TTL)
            .map(|(name, (ids, _))| (name.clone(), ids.clone()))
            .collect()
    }

    fn store_catalog(&self, name: String, ids: Vec<String>) {
        self.catalog
            .lock_recover()
            .models
            .insert(name, (ids, Instant::now()));
    }

    pub async fn serves_locally(&self, model: &str) -> bool {
        let targets = self.targets(model).await;
        !targets.is_empty()
            && targets
                .iter()
                .all(|(upstream, _)| upstream.exposure == Exposure::Local)
    }

    pub async fn context_window(&self, model: &str) -> Option<usize> {
        let mut smallest: Option<usize> = None;
        for (upstream, id) in self.targets(model).await {
            if let Some(window) = self.upstream_window(&upstream, &id).await {
                smallest = Some(smallest.map_or(window, |known| known.min(window)));
            }
        }
        smallest
    }

    async fn targets(&self, model: &str) -> Vec<(Upstream, String)> {
        let catalog = self.catalog().await;
        match virtual_task(model) {
            Some(task) => self
                .routes
                .chain(task, &self.registry, &catalog)
                .into_iter()
                .filter_map(|candidate| {
                    self.registry
                        .by_name(&candidate.server_id)
                        .map(|upstream| (upstream.clone(), candidate.model))
                })
                .collect(),
            None => self
                .registry
                .resolve(model, &catalog)
                .map(|(upstream, id)| vec![(upstream.clone(), id)])
                .unwrap_or_default(),
        }
    }

    async fn upstream_window(&self, upstream: &Upstream, id: &str) -> Option<usize> {
        if let Some(window) = UpstreamRegistry::configured_window(&upstream.name) {
            return Some(window);
        }
        let key = format!("{}/{id}", upstream.name);
        if let Some((window, at)) = self.windows.lock_recover().get(&key) {
            if at.elapsed() < CATALOG_TTL {
                return *window;
            }
        }
        let window = probe_window(upstream, id).await;
        self.windows
            .lock_recover()
            .insert(key, (window, Instant::now()));
        window
    }

    pub async fn catalog(&self) -> BTreeMap<String, Vec<String>> {
        let mut known = self.cached_catalog();

        let stale: Vec<Upstream> = self
            .registry
            .iter()
            .filter(|upstream| !known.contains_key(&upstream.name))
            .cloned()
            .collect();
        if stale.is_empty() {
            return known;
        }

        let mut fetches = Vec::new();
        for upstream in stale {
            fetches.push(async move {
                let result = fetch_models(&upstream).await;
                (upstream.name, result)
            });
        }

        for (name, result) in futures_join(fetches).await {
            match result {
                Ok(ids) => {
                    self.store_catalog(name.clone(), ids.clone());
                    known.insert(name, ids);
                }
                Err(err) => crate::log_warn!("upstream {name} did not answer its catalog: {err}"),
            }
        }
        known
    }
}

async fn futures_join<F>(futures: Vec<F>) -> Vec<F::Output>
where
    F: std::future::Future + Send + 'static,
    F::Output: Send + 'static,
{
    let handles: Vec<_> = futures.into_iter().map(tokio::spawn).collect();
    let mut out = Vec::with_capacity(handles.len());
    for handle in handles {
        match handle.await {
            Ok(value) => out.push(value),
            Err(err) => crate::log_warn!("a catalog fetch did not finish: {err}"),
        }
    }
    out
}

pub async fn models(
    state: &ProxyState,
    partner_scope: Option<whelk_core::seat::PartnerScope>,
) -> Response<ResponseBody> {
    let catalog = state.catalog().await;
    let mut data = Vec::new();
    // An upstream whose catalog could not be fetched is named, so a client can
    // say "gpu-box is down" rather than listing one server fewer.
    let mut unreachable = Vec::new();
    for upstream in state.registry.iter() {
        let Some(ids) = catalog.get(&upstream.name) else {
            unreachable.push(upstream.name.clone());
            continue;
        };
        for id in ids {
            data.push(serde_json::json!({
                "id": format!("{}/{}", upstream.name, id),
                "object": "model",
                "owned_by": upstream.name,
                "whelk_exposure": upstream.exposure.wire(),
            }));
        }
    }
    let mut virtual_models = Vec::new();
    for task in state.routes.configured_tasks() {
        virtual_models.push(serde_json::json!({
            "id": virtual_model_id(task),
            "object": "model",
            "owned_by": VIRTUAL_PREFIX,
            "whelk_exposure": chain_exposure(state, task),
        }));
    }
    virtual_models.extend(data);

    if let Some(scope) = &partner_scope {
        virtual_models.retain(|model| {
            model["owned_by"].as_str() != Some(VIRTUAL_PREFIX)
                && model["id"]
                    .as_str()
                    .is_some_and(|id| scope.allowed_models.iter().any(|allowed| allowed == id))
        });
    }

    json(
        StatusCode::OK,
        serde_json::json!({ "object": "list", "data": virtual_models, "unreachable": unreachable }),
    )
}

fn prompt_token_estimate(body: &serde_json::Value) -> u32 {
    let Some(messages) = body.get("messages").and_then(|value| value.as_array()) else {
        return 0;
    };
    let total: usize = messages
        .iter()
        .map(|message| match message.get("content") {
            Some(serde_json::Value::String(text)) => crate::context::estimate_tokens(text),
            Some(serde_json::Value::Array(parts)) => parts
                .iter()
                .filter_map(|part| part.get("text").and_then(|text| text.as_str()))
                .map(crate::context::estimate_tokens)
                .sum(),
            _ => 0,
        })
        .sum();
    u32::try_from(total).unwrap_or(u32::MAX)
}

fn chain_exposure(state: &ProxyState, task: whelk_core::routing::RouterTask) -> &'static str {
    let catalog = state.cached_catalog();
    // Before the catalog has warmed the chain cannot be resolved, and a route
    // that may reach a cloud upstream must not read "local" for that reason.
    if catalog.is_empty()
        && state
            .registry
            .iter()
            .any(|upstream| upstream.exposure == crate::upstream::Exposure::Cloud)
    {
        return crate::upstream::Exposure::Cloud.wire();
    }
    let any_cloud = state
        .routes
        .chain(task, &state.registry, &catalog)
        .iter()
        .any(|candidate| {
            state
                .registry
                .by_name(&candidate.server_id)
                .is_some_and(|upstream| upstream.exposure == crate::upstream::Exposure::Cloud)
        });
    if any_cloud {
        crate::upstream::Exposure::Cloud.wire()
    } else {
        crate::upstream::Exposure::Local.wire()
    }
}

pub async fn model(
    state: &ProxyState,
    id: &str,
    partner_scope: Option<whelk_core::seat::PartnerScope>,
) -> Response<ResponseBody> {
    let granted = partner_scope.as_ref().is_none_or(|scope| {
        virtual_task(id).is_none() && scope.allowed_models.iter().any(|allowed| allowed == id)
    });
    if !granted {
        return json(
            StatusCode::NOT_FOUND,
            serde_json::json!({
                "error": {
                    "message": format!("{id} is not a model this credential may call. Ask GET /v1/models for the ids it lists."),
                    "type": "invalid_request_error",
                }
            }),
        );
    }
    let mut answer = serde_json::json!({ "id": id, "object": "model" });
    if let Some(window) = state.context_window(id).await {
        answer["context_length"] = serde_json::json!(window);
    }
    json(StatusCode::OK, answer)
}

async fn probe_window(upstream: &Upstream, id: &str) -> Option<usize> {
    let root = upstream.base_url.trim_end_matches("/v1");
    for target in [
        format!("{root}/api/v0/models/{id}"),
        format!("{root}/props"),
    ] {
        let Ok(request) = build_request_at(upstream, &target, Method::GET, None) else {
            continue;
        };
        let Ok(response) = send(upstream, request).await else {
            continue;
        };
        if !response.status().is_success() {
            continue;
        }
        let Ok(collected) = Limited::new(response.into_body(), MAX_PROXY_BODY_BYTES)
            .collect()
            .await
        else {
            continue;
        };
        let answer: serde_json::Value =
            serde_json::from_slice(&collected.to_bytes()).unwrap_or_default();
        if let Some(window) = crate::context::window_from(&answer) {
            return Some(window);
        }
    }
    None
}

async fn fetch_models(upstream: &Upstream) -> Result<Vec<String>, String> {
    let request = build_request(upstream, "/models", Method::GET, None)?;
    let response = send(upstream, request)
        .await
        .map_err(|failure| failure.detail().to_string())?;
    if !response.status().is_success() {
        return Err(format!("status {}", response.status().as_u16()));
    }
    let bytes = Limited::new(response.into_body(), MAX_PROXY_BODY_BYTES)
        .collect()
        .await
        .map_err(|e| e.to_string())?
        .to_bytes();
    let parsed: serde_json::Value =
        serde_json::from_slice(&bytes).map_err(|e| format!("unreadable catalog: {e}"))?;
    Ok(parsed["data"]
        .as_array()
        .map(|entries| {
            entries
                .iter()
                .filter_map(|entry| entry["id"].as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default())
}

fn is_embedding_like(model: &str) -> bool {
    let lower = model.to_ascii_lowercase();
    lower.contains("embed") || lower.contains("rerank")
}

fn default_model_from(
    routes: &RouteTable,
    registry: &UpstreamRegistry,
    catalog: &BTreeMap<String, Vec<String>>,
) -> Option<String> {
    if routes.configured_tasks().contains(&RouterTask::General) {
        return Some(virtual_model_id(RouterTask::General));
    }
    for prefer_chat in [true, false] {
        let found = registry
            .iter()
            .filter(|upstream| upstream.exposure == Exposure::Local)
            .find_map(|upstream| {
                catalog
                    .get(&upstream.name)
                    .and_then(|models| {
                        models
                            .iter()
                            .find(|model| !prefer_chat || !is_embedding_like(model))
                    })
                    .map(|model| format!("{}/{}", upstream.name, model))
            });
        if found.is_some() {
            return found;
        }
    }
    None
}

async fn default_model_id(state: &ProxyState) -> Option<String> {
    let cached = state.cached_catalog();
    if let Some(id) = default_model_from(&state.routes, &state.registry, &cached) {
        return Some(id);
    }
    let fresh = state.catalog().await;
    default_model_from(&state.routes, &state.registry, &fresh)
}

pub async fn draft(state: &ProxyState, system: &str, user: &str) -> Option<String> {
    let model = default_model_id(state).await?;
    let catalog = state.catalog().await;
    let candidates: Vec<(Upstream, String)> = match virtual_task(&model) {
        Some(task) => state
            .routes
            .chain(task, &state.registry, &catalog)
            .into_iter()
            .filter_map(|candidate| {
                state
                    .registry
                    .by_name(&candidate.server_id)
                    .map(|upstream| (upstream.clone(), candidate.model))
            })
            .collect(),
        None => state
            .registry
            .resolve(&model, &catalog)
            .map(|(upstream, model)| (upstream.clone(), model))
            .into_iter()
            .collect(),
    };
    for (upstream, model) in candidates
        .into_iter()
        .filter(|(upstream, _)| upstream.exposure == Exposure::Local)
    {
        let body = serde_json::json!({
            "model": model,
            "stream": false,
            "max_tokens": 400,
            "messages": [
                { "role": "system", "content": system },
                { "role": "user", "content": user },
            ],
        });
        if let Some(text) = ask_once(&upstream, body.to_string()).await {
            return Some(text);
        }
    }
    None
}

async fn ask_once(upstream: &Upstream, body: String) -> Option<String> {
    let request = build_request(upstream, "/chat/completions", Method::POST, Some(body)).ok()?;
    let response = send(upstream, request).await.ok()?;
    if !response.status().is_success() {
        return None;
    }
    let bytes = Limited::new(response.into_body(), MAX_PROXY_BODY_BYTES)
        .collect()
        .await
        .ok()?
        .to_bytes();
    let parsed: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    let text = parsed["choices"][0]["message"]["content"].as_str()?;
    let text = text
        .rsplit_once("</think>")
        .map_or(text, |(_, after)| after);
    Some(text.trim().to_string()).filter(|text| !text.is_empty())
}

/// Ask one upstream, by name, for a single non-streaming answer. The council
/// uses this for each seat (WHK-608); `send` already wraps the call in the
/// model timeouts, so a dead endpoint returns an error here rather than
/// hanging the council. The error string names what went wrong, for the
/// per-column error the client shows.
pub async fn ask_seat(
    state: &ProxyState,
    server: &str,
    model: &str,
    messages: &[(&str, &str)],
    max_tokens: u64,
) -> Result<String, String> {
    let upstream = state
        .registry
        .by_name(server)
        .ok_or_else(|| format!("this server has no endpoint named {server:?}"))?
        .clone();
    let body = serde_json::json!({
        "model": model,
        "stream": false,
        "max_tokens": max_tokens,
        "messages": messages
            .iter()
            .map(|(role, content)| serde_json::json!({ "role": role, "content": content }))
            .collect::<Vec<_>>(),
    });
    let request = build_request(
        &upstream,
        "/chat/completions",
        Method::POST,
        Some(body.to_string()),
    )?;
    let response = send(&upstream, request)
        .await
        .map_err(|failure| failure.detail().to_string())?;
    let status = response.status();
    if !status.is_success() {
        return Err(format!("the endpoint answered {status}"));
    }
    let bytes = Limited::new(response.into_body(), MAX_PROXY_BODY_BYTES)
        .collect()
        .await
        .map_err(|error| error.to_string())?
        .to_bytes();
    let parsed: serde_json::Value =
        serde_json::from_slice(&bytes).map_err(|error| error.to_string())?;
    let text = parsed["choices"][0]["message"]["content"]
        .as_str()
        .ok_or_else(|| "the endpoint returned no message content".to_string())?;
    let text = text
        .rsplit_once("</think>")
        .map_or(text, |(_, after)| after);
    Ok(text.trim().to_string())
}

fn only_upstream_model(catalog: &BTreeMap<String, Vec<String>>) -> Option<(String, String)> {
    let mut pairs = catalog.iter().flat_map(|(server, models)| {
        models
            .iter()
            .map(move |model| (server.clone(), model.clone()))
    });
    let first = pairs.next()?;
    match pairs.next() {
        Some(_) => None,
        None => Some(first),
    }
}

pub async fn completion(
    state: &ProxyState,
    route: &'static str,
    req: Request<Incoming>,
    partner_scope: Option<whelk_core::seat::PartnerScope>,
) -> Response<ResponseBody> {
    let conversation = req
        .headers()
        .get(CONVERSATION_HEADER)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    let conversation = if partner_scope.is_some() {
        None
    } else {
        conversation
    };
    let workspace = if partner_scope.is_some() {
        String::new()
    } else {
        req.headers()
            .get(WORKSPACE_HEADER)
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default()
            .to_string()
    };
    let timezone = req
        .headers()
        .get(TIMEZONE_HEADER)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    let tz_offset = req
        .headers()
        .get(TZ_OFFSET_HEADER)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<i64>().ok());
    let hold_as = (route == "/chat/completions")
        .then(|| {
            req.headers()
                .get(whelk_core::chat_resume::TURN_HEADER)
                .and_then(|v| v.to_str().ok())
                .filter(|turn| whelk_core::chat_resume::valid_turn_id(turn))
                .map(|turn| {
                    let bearer = req
                        .headers()
                        .get(hyper::header::AUTHORIZATION)
                        .and_then(|v| v.to_str().ok())
                        .and_then(|v| v.strip_prefix("Bearer "));
                    (HeldTurns::caller_key(bearer), turn.to_string())
                })
        })
        .flatten();
    if let Some((caller, turn)) = &hold_as {
        if let Some(body) = state.held.resume(caller, turn, 0) {
            return held_answer(body);
        }
    }

    let bytes = match Limited::new(req.into_body(), MAX_PROXY_BODY_BYTES)
        .collect()
        .await
    {
        Ok(collected) => collected.to_bytes(),
        Err(_) => {
            return json(
                StatusCode::PAYLOAD_TOO_LARGE,
                serde_json::json!({
                    "error": {
                        "message": format!(
                            "the request body is larger than this server proxies ({} bytes).",
                            MAX_PROXY_BODY_BYTES
                        ),
                        "type": "invalid_request_error",
                    }
                }),
            );
        }
    };

    let Ok(body) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
        return json(
            StatusCode::BAD_REQUEST,
            serde_json::json!({
                "error": { "message": "the request body is not JSON.", "type": "invalid_request_error" }
            }),
        );
    };

    complete_value(
        state,
        route,
        body,
        conversation,
        workspace,
        timezone,
        tz_offset,
        hold_as,
        partner_scope,
    )
    .await
}

/// The core of `completion`, after the request is read into a JSON body and
/// the hold-resume shortcut is handled. The Anthropic Messages ingress
/// (`messages`) also calls this with a translated OpenAI body, so model
/// resolution, the candidate chain and the streaming reply have one
/// implementation.
#[allow(clippy::too_many_arguments)]
pub async fn complete_value(
    state: &ProxyState,
    route: &'static str,
    mut body: serde_json::Value,
    conversation: Option<String>,
    workspace: String,
    timezone: Option<String>,
    tz_offset: Option<i64>,
    hold_as: Option<(String, String)>,
    partner_scope: Option<whelk_core::seat::PartnerScope>,
) -> Response<ResponseBody> {
    if !body.is_object() {
        return json(
            StatusCode::BAD_REQUEST,
            serde_json::json!({
                "error": {
                    "message": "the request body must be a JSON object with a model field. Ask GET /v1/models for what this server serves.",
                    "type": "invalid_request_error",
                }
            }),
        );
    }

    if route == "/chat/completions" {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        inject_dated_system(&mut body, timezone.as_deref(), tz_offset, now);
    }

    let requested = match body.get("model") {
        None | Some(serde_json::Value::Null) => String::new(),
        Some(serde_json::Value::String(model)) => model.clone(),
        Some(_) => {
            return json(
                StatusCode::BAD_REQUEST,
                serde_json::json!({
                    "error": {
                        "message": "the model field must be a string. Ask GET /v1/models for what this server serves.",
                        "type": "invalid_request_error",
                    }
                }),
            );
        }
    };

    let requested = if requested.trim().is_empty() {
        if partner_scope.is_some() {
            return json(
                StatusCode::BAD_REQUEST,
                serde_json::json!({
                    "error": {
                        "message": "no model was named. A partner credential must name a model it is allowed to call. Ask GET /v1/models for the ids this grant lists.",
                        "type": "invalid_request_error",
                    }
                }),
            );
        }
        if route != "/chat/completions" {
            return json(
                StatusCode::BAD_REQUEST,
                serde_json::json!({
                    "error": {
                        "message": "no model was named. Ask GET /v1/models for what this server serves.",
                        "type": "invalid_request_error",
                    }
                }),
            );
        }
        match default_model_id(state).await {
            Some(id) => id,
            None => {
                return json(
                    StatusCode::BAD_REQUEST,
                    serde_json::json!({
                        "error": {
                            "message": "no model was named, and this server has no route or local upstream model to fall back to. Ask GET /v1/models for what this server serves, or set WHELK_ROUTE_GENERAL.",
                            "type": "invalid_request_error",
                        }
                    }),
                );
            }
        }
    } else {
        requested
    };

    if partner_scope.is_some() && virtual_task(&requested).is_some() {
        return json(
            StatusCode::FORBIDDEN,
            serde_json::json!({
                "error": {
                    "message": format!(
                        "A partner credential names a concrete <upstream>/<model>, not a virtual route like {requested}. Ask GET /v1/models for the ids this grant lists."
                    ),
                    "type": "invalid_request_error",
                }
            }),
        );
    }

    let candidates: Vec<(Upstream, String)> = if let Some(task) = virtual_task(&requested) {
        let catalog = state.catalog().await;
        let mut chain = state.routes.chain(task, &state.registry, &catalog);
        if state.ladder.has(task) {
            let prompt_tokens = prompt_token_estimate(&body);
            if let Some(rung) = state.ladder.rung_for(task, prompt_tokens) {
                if state.registry.by_name(&rung.server_id).is_some() {
                    chain.retain(|candidate| {
                        !(candidate.server_id == rung.server_id && candidate.model == rung.model)
                    });
                    chain.insert(0, rung);
                }
            }
        }
        if !workspace.is_empty() && state.ladder.lan_only(&workspace) {
            chain.retain(|candidate| {
                state
                    .registry
                    .by_name(&candidate.server_id)
                    .map(|upstream| upstream.exposure == Exposure::Local)
                    .unwrap_or(false)
            });
        }
        if chain.is_empty() {
            if let Some((server_id, model)) = only_upstream_model(&catalog) {
                crate::log_info!(
                    "{requested:?} has no route, and one upstream model {server_id}/{model} is available, so it resolves there. Pick a model for this task on the admin page Model host, in the client's server settings, or set WHELK_ROUTE_{} to <upstream>/<model>.",
                    task.wire().to_ascii_uppercase()
                );
                chain = vec![whelk_core::routing::RoutingCandidate {
                    server_id,
                    model,
                    on_device: false,
                }];
            }
        }
        if chain.is_empty() {
            crate::log_info!(
                "no route for {requested:?} and not exactly one upstream model, so it cannot resolve. Pick a model for the {} task on the admin Model host, in the client's server settings, or set WHELK_ROUTE_{} to an ordered list of <upstream>/<model>.",
                task.wire(),
                task.wire().to_ascii_uppercase()
            );
            return json(
                StatusCode::NOT_FOUND,
                serde_json::json!({
                    "error": {
                        "message": format!(
                            "This server has no model set for {} work, so it cannot answer this one. Choose a model for it in the server's model settings, or pick a model for this chat.",
                            task.wire()
                        ),
                        "type": "invalid_request_error",
                    }
                }),
            );
        }
        chain
            .into_iter()
            .filter_map(|candidate| {
                state
                    .registry
                    .by_name(&candidate.server_id)
                    .map(|upstream| (upstream.clone(), candidate.model))
            })
            .collect()
    } else {
        let resolved = if names_an_upstream(&requested, &state.registry) {
            state
                .registry
                .resolve(&requested, &BTreeMap::new())
                .map(|(upstream, model)| (upstream.clone(), model))
        } else {
            let fresh = state.cached_catalog();
            let pinned = conversation
                .as_deref()
                .and_then(|id| state.affinity.lock_recover().get(id).map(str::to_string))
                .filter(|name| match fresh.get(name) {
                    Some(ids) if !ids.is_empty() => ids.contains(&requested),
                    _ => true,
                })
                .and_then(|name| state.registry.by_name(&name).cloned());

            match pinned {
                Some(upstream) => Some((upstream, requested.clone())),
                None => {
                    let catalog = state.catalog().await;
                    state
                        .registry
                        .resolve(&requested, &catalog)
                        .map(|(upstream, model)| (upstream.clone(), model))
                }
            }
        };
        resolved.into_iter().collect()
    };

    if candidates.is_empty() {
        return json(
            StatusCode::NOT_FOUND,
            serde_json::json!({
                "error": {
                    "message": "this server has no upstream configured. Set WHELK_UPSTREAMS.",
                    "type": "invalid_request_error",
                }
            }),
        );
    }

    if let Some(scope) = &partner_scope {
        let named: Vec<String> = candidates
            .iter()
            .map(|(upstream, model)| format!("{}/{}", upstream.name, model))
            .collect();
        if !named
            .iter()
            .all(|id| scope.allowed_models.iter().any(|allowed| allowed == id))
        {
            let allowed = if scope.allowed_models.is_empty() {
                "nothing".to_string()
            } else {
                scope.allowed_models.join(", ")
            };
            return json(
                StatusCode::FORBIDDEN,
                serde_json::json!({
                    "error": {
                        "message": format!(
                            "This partner credential may call {allowed}, not {requested}."
                        ),
                        "type": "invalid_request_error",
                    }
                }),
            );
        }
    }

    let mut failures: Vec<(String, StepFailure)> = Vec::new();
    for (index, (upstream, model)) in candidates.into_iter().enumerate() {
        let mut forwarded = body.clone();
        let answering = format!("{}/{model}", upstream.name);
        forwarded["model"] = serde_json::Value::String(model);
        let native = route == "/chat/completions" && speaks_messages(&upstream);
        if route == "/chat/completions" && !native {
            crate::upstream::fit_to_dialect(&upstream.base_url, &mut forwarded);
        }

        let (built, names) = if native {
            let (translated, names) = messages_request(&forwarded, &state.thinking.lock_recover());
            (
                build_messages_request(&upstream, translated.to_string()),
                names,
            )
        } else {
            (
                build_request(&upstream, route, Method::POST, Some(forwarded.to_string())),
                ToolNames::default(),
            )
        };
        let request = match built {
            Ok(request) => request,
            Err(err) => {
                failures.push((upstream.name.clone(), StepFailure::Misconfigured(err)));
                continue;
            }
        };

        match send(&upstream, request).await {
            Ok(response) => {
                crate::request_log::note(|record| record.model = Some(answering));
                if let Some(id) = &conversation {
                    state
                        .affinity
                        .lock_recover()
                        .remember(id.clone(), upstream.name.clone());
                }
                if index > 0 {
                    crate::log_warn!(
                        "upstream {} answered after {} earlier step(s) failed",
                        upstream.name,
                        index
                    );
                }
                if native && response.status().is_success() {
                    return from_messages(state, response, &forwarded, names, index > 0, &upstream)
                        .await;
                }
                let admitted = hold_as
                    .filter(|_| answers_a_stream(&forwarded, &response))
                    .and_then(|(caller, turn)| state.held.admit(caller, turn));
                return pass_through(response, index > 0, &upstream, admitted);
            }
            Err(err) => {
                crate::log_warn!(
                    "upstream {} did not answer: {}",
                    upstream.name,
                    err.detail()
                );
                failures.push((upstream.name.clone(), err));
            }
        }
    }

    json(StatusCode::BAD_GATEWAY, all_failed(&failures))
}

fn all_failed(failures: &[(String, StepFailure)]) -> serde_json::Value {
    let tried = failures
        .iter()
        .map(|(name, failure)| format!("{name}: {}", failure.detail()))
        .collect::<Vec<_>>()
        .join("; ");
    let subject = if failures.len() == 1 {
        "the upstream"
    } else {
        "any upstream in the chain"
    };
    let advice = if let Some((_, StepFailure::Refused(refusal))) = failures
        .iter()
        .find(|(_, failure)| matches!(failure, StepFailure::Refused(_)))
    {
        refusal.clone()
    } else if failures
        .iter()
        .all(|(_, failure)| matches!(failure, StepFailure::TimedOut(_)))
    {
        format!(
            "It was reached and did not answer within {} s, so it may still be working on a long prompt. Raise {}, or try a smaller model or a shorter prompt.",
            crate::model_timeouts::current().response.as_secs(),
            crate::model_timeouts::RESPONSE.name()
        )
    } else if failures
        .iter()
        .all(|(_, failure)| matches!(failure, StepFailure::Misconfigured(_)))
    {
        "Its address could not be used at all. Check WHELK_UPSTREAM_<NAME>_URL.".to_string()
    } else {
        "Check that the serving stack is running and that Whelk Server can reach its address."
            .to_string()
    };
    serde_json::json!({
        "error": {
            "message": format!("Whelk Server got no answer from {subject}. {advice} Tried: {tried}."),
            "type": "api_error",
        }
    })
}

fn names_an_upstream(model: &str, registry: &UpstreamRegistry) -> bool {
    model
        .split_once('/')
        .is_some_and(|(name, rest)| !rest.is_empty() && registry.by_name(name).is_some())
}

fn answers_a_stream(forwarded: &serde_json::Value, response: &Response<Incoming>) -> bool {
    forwarded.get("stream") == Some(&serde_json::Value::Bool(true))
        && response.status().is_success()
        && response
            .headers()
            .get(hyper::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.starts_with("text/event-stream"))
}

pub async fn resume(
    state: &ProxyState,
    turn: &str,
    query: Option<&str>,
    bearer: Option<&str>,
) -> Response<ResponseBody> {
    let since = query
        .unwrap_or_default()
        .split('&')
        .find_map(|pair| pair.strip_prefix("since="))
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(0);
    match state
        .held
        .resume(&HeldTurns::caller_key(bearer), turn, since)
    {
        Some(body) => held_answer(body),
        None => json(
            StatusCode::GONE,
            serde_json::json!({
                "error": {
                    "message": "this server no longer holds that answer. It holds an answer for ten minutes after it ends, and only for the credential that asked for it.",
                    "type": "answer_gone",
                }
            }),
        ),
    }
}

pub fn cancel(state: &ProxyState, turn: &str, bearer: Option<&str>) -> Response<ResponseBody> {
    if state.held.cancel(&HeldTurns::caller_key(bearer), turn) {
        json(StatusCode::OK, serde_json::json!({ "cancelled": turn }))
    } else {
        json(
            StatusCode::GONE,
            serde_json::json!({
                "error": {
                    "message": "this server holds no answer by that turn for this credential.",
                    "type": "answer_gone",
                }
            }),
        )
    }
}

fn held_answer(body: ResponseBody) -> Response<ResponseBody> {
    Response::builder()
        .status(StatusCode::OK)
        .header(hyper::header::CONTENT_TYPE, "text/event-stream")
        .header(hyper::header::CACHE_CONTROL, "no-store")
        .header("x-accel-buffering", "no")
        .header(whelk_core::chat_resume::RESUMABLE_HEADER, "1")
        .body(body)
        .expect("a valid held answer")
}

fn pass_through(
    response: Response<Incoming>,
    moved: bool,
    answered_by: &Upstream,
    held: Option<crate::held_turn::Admitted>,
) -> Response<ResponseBody> {
    let status = response.status();
    let content_type = response
        .headers()
        .get(hyper::header::CONTENT_TYPE)
        .cloned()
        .unwrap_or_else(|| hyper::header::HeaderValue::from_static("application/json"));
    let retry_after = response.headers().get("retry-after").cloned();

    let resumable = held.is_some();
    let upstream = crate::request_log::Usage::new(response.into_body());
    let body = match held {
        Some(admitted) => admitted.hold(upstream),
        None => upstream.map_err(std::io::Error::other).boxed(),
    };
    proxied(
        status,
        content_type,
        retry_after,
        body,
        moved,
        answered_by,
        resumable,
    )
}

async fn from_messages(
    state: &ProxyState,
    response: Response<Incoming>,
    chat: &serde_json::Value,
    names: ToolNames,
    moved: bool,
    answered_by: &Upstream,
) -> Response<ResponseBody> {
    let status = response.status();
    let model = chat["model"].as_str().unwrap_or_default().to_string();
    if wants_stream(chat) {
        let body = chunk_stream(
            response.into_body(),
            ChunkEncoder::new(&model, wants_usage(chat), names),
            state.thinking.clone(),
        );
        let content_type = hyper::header::HeaderValue::from_static("text/event-stream");
        return proxied(status, content_type, None, body, moved, answered_by, false);
    }
    let message = match Limited::new(response.into_body(), MAX_PROXY_BODY_BYTES)
        .collect()
        .await
        .ok()
        .and_then(|collected| {
            serde_json::from_slice::<serde_json::Value>(&collected.to_bytes()).ok()
        }) {
        Some(message) => message,
        None => {
            return json(
                StatusCode::BAD_GATEWAY,
                serde_json::json!({
                    "error": {
                        "message": format!("upstream {} answered with a reply that is not a Messages API object.", answered_by.name),
                        "type": "api_error",
                    }
                }),
            );
        }
    };
    if let Some((id, blocks)) = round_of(&message) {
        state.thinking.lock_recover().remember(id, blocks);
    }
    let body = Full::new(Bytes::from(completion_json(&message, &names).to_string()))
        .map_err(std::io::Error::other)
        .boxed();
    let content_type = hyper::header::HeaderValue::from_static("application/json");
    proxied(status, content_type, None, body, moved, answered_by, false)
}

fn chunk_stream<B>(
    upstream_body: B,
    mut encoder: ChunkEncoder,
    memory: Arc<Mutex<ThinkingMemory>>,
) -> ResponseBody
where
    B: hyper::body::Body<Data = Bytes> + Send + Unpin + 'static,
    B::Error: std::fmt::Display + Send,
{
    let (tx, rx) = tokio::sync::mpsc::channel::<Result<Frame<Bytes>, std::io::Error>>(32);
    tokio::spawn(async move {
        let mut upstream_body = upstream_body;
        let mut parser = whelk_core::sse::SseParser::new();
        loop {
            let (events, ended) = match upstream_body.frame().await {
                Some(Ok(frame)) => match frame.into_data() {
                    Ok(data) => (parser.feed(&data), false),
                    Err(_) => continue,
                },
                Some(Err(e)) => {
                    let _ = tx.send(Err(std::io::Error::other(e.to_string()))).await;
                    return;
                }
                None => (parser.finish(), true),
            };
            for event in events {
                for chunk in encoder.feed(&event.data) {
                    if tx.send(Ok(Frame::data(Bytes::from(chunk)))).await.is_err() {
                        return;
                    }
                }
            }
            if ended {
                break;
            }
        }
        if let Some((id, blocks)) = encoder.round() {
            memory.lock_recover().remember(id, blocks);
        }
    });
    StreamBody::new(tokio_stream::wrappers::ReceiverStream::new(rx)).boxed()
}

fn proxied(
    status: StatusCode,
    content_type: hyper::header::HeaderValue,
    retry_after: Option<hyper::header::HeaderValue>,
    body: ResponseBody,
    moved: bool,
    answered_by: &Upstream,
    resumable: bool,
) -> Response<ResponseBody> {
    Response::builder()
        .status(status)
        .header(hyper::header::CONTENT_TYPE, content_type)
        .header(hyper::header::CACHE_CONTROL, "no-store")
        .header("x-accel-buffering", "no")
        .header(
            "x-whelk-routing",
            if moved { "fell-back" } else { "as-selected" },
        )
        .header("x-whelk-exposure", answered_by.exposure.wire())
        .body(body)
        .map(|mut response| {
            if let Some(value) = retry_after {
                response.headers_mut().insert("retry-after", value);
            }
            if let Ok(name) = hyper::header::HeaderValue::from_str(&answered_by.name) {
                response.headers_mut().insert("x-whelk-upstream", name);
            }
            if resumable {
                response.headers_mut().insert(
                    whelk_core::chat_resume::RESUMABLE_HEADER,
                    hyper::header::HeaderValue::from_static("1"),
                );
            }
            response
        })
        .expect("a valid proxied response")
}

/// The Anthropic Messages API ingress (WHK-1823). It reads an Anthropic
/// request, translates it to this server's OpenAI-compatible chat body, runs
/// it through the same `complete_value` path, and maps the reply back to
/// Anthropic events. It names no host (tenet 3) and meters nothing (tenet 6).
///
/// The Anthropic `model` field means a Whelk model id here, the way
/// `GET /v1/models` lists it, not an anthropic.com id. The caller authenticates
/// with the same credential `/v1/chat/completions` needs.
pub async fn messages(
    state: &ProxyState,
    req: Request<Incoming>,
    partner_scope: Option<whelk_core::seat::PartnerScope>,
) -> Response<ResponseBody> {
    let conversation = req
        .headers()
        .get(CONVERSATION_HEADER)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    let conversation = if partner_scope.is_some() {
        None
    } else {
        conversation
    };
    let workspace = if partner_scope.is_some() {
        String::new()
    } else {
        req.headers()
            .get(WORKSPACE_HEADER)
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default()
            .to_string()
    };
    let timezone = req
        .headers()
        .get(TIMEZONE_HEADER)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    let tz_offset = req
        .headers()
        .get(TZ_OFFSET_HEADER)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<i64>().ok());

    let bytes = match Limited::new(req.into_body(), MAX_PROXY_BODY_BYTES)
        .collect()
        .await
    {
        Ok(collected) => collected.to_bytes(),
        Err(_) => {
            return anthropic_error(
                StatusCode::PAYLOAD_TOO_LARGE,
                "invalid_request_error",
                &format!(
                    "the request body is larger than this server proxies ({} bytes).",
                    MAX_PROXY_BODY_BYTES
                ),
            );
        }
    };
    let Ok(body) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
        return anthropic_error(
            StatusCode::BAD_REQUEST,
            "invalid_request_error",
            "the request body is not JSON.",
        );
    };

    let want_stream = body
        .get("stream")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false);
    let model = body
        .get("model")
        .and_then(|m| m.as_str())
        .unwrap_or_default()
        .to_string();
    let mut openai = match crate::anthropic_ingress::openai_request_from_anthropic(&body) {
        Ok(value) => value,
        Err(message) => {
            return anthropic_error(StatusCode::BAD_REQUEST, "invalid_request_error", &message)
        }
    };
    // Always stream from the OpenAI path; the ingress buffers it when the
    // caller did not ask to stream.
    openai["stream"] = serde_json::Value::Bool(true);
    let message_id = new_message_id();

    let resp = complete_value(
        state,
        "/chat/completions",
        openai,
        conversation,
        workspace,
        timezone,
        tz_offset,
        None,
        partner_scope,
    )
    .await;

    let status = resp.status();
    let is_sse = resp
        .headers()
        .get(hyper::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.starts_with("text/event-stream"));

    if is_sse && want_stream {
        let encoder = crate::anthropic_ingress::StreamEncoder::new(message_id, model);
        let body = anthropic_chunk_stream(resp.into_body(), encoder);
        return Response::builder()
            .status(StatusCode::OK)
            .header(hyper::header::CONTENT_TYPE, "text/event-stream")
            .header(hyper::header::CACHE_CONTROL, "no-store")
            .header("x-accel-buffering", "no")
            .body(body)
            .expect("a valid anthropic stream response");
    }

    let payload = match Limited::new(resp.into_body(), MAX_PROXY_BODY_BYTES)
        .collect()
        .await
    {
        Ok(collected) => collected.to_bytes(),
        Err(_) => {
            return anthropic_error(
                StatusCode::BAD_GATEWAY,
                "api_error",
                "the upstream reply was too large to read.",
            );
        }
    };
    if is_sse {
        let chunks = openai_chunks(&payload);
        let message =
            crate::anthropic_ingress::StreamEncoder::message_body(&message_id, &model, &chunks);
        return json(StatusCode::OK, message);
    }
    let value: serde_json::Value = serde_json::from_slice(&payload).unwrap_or_else(
        |_| serde_json::json!({ "error": { "message": "the server returned an error." } }),
    );
    let message = value
        .get("error")
        .and_then(|e| e.get("message"))
        .and_then(|m| m.as_str())
        .unwrap_or("the server returned an error.");
    anthropic_error(status, "api_error", message)
}

fn new_message_id() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("msg_{nanos:x}")
}

fn anthropic_error(status: StatusCode, type_: &str, message: &str) -> Response<ResponseBody> {
    json(
        status,
        serde_json::json!({ "type": "error", "error": { "type": type_, "message": message } }),
    )
}

fn openai_chunks(bytes: &[u8]) -> Vec<serde_json::Value> {
    let mut parser = whelk_core::sse::SseParser::new();
    let mut chunks = Vec::new();
    let mut events = parser.feed(bytes);
    events.extend(parser.finish());
    for event in events {
        let data = event.data.trim();
        if data.is_empty() || data == "[DONE]" {
            continue;
        }
        if let Ok(value) = serde_json::from_str::<serde_json::Value>(data) {
            chunks.push(value);
        }
    }
    chunks
}

/// Re-encode an OpenAI chat-completions SSE body as Anthropic Messages events.
/// It mirrors `chunk_stream`, but the encoder maps OpenAI chunks to Anthropic
/// events instead of the other way round.
fn anthropic_chunk_stream<B>(
    openai_body: B,
    mut encoder: crate::anthropic_ingress::StreamEncoder,
) -> ResponseBody
where
    B: hyper::body::Body<Data = Bytes> + Send + Unpin + 'static,
    B::Error: std::fmt::Display + Send,
{
    let (tx, rx) = tokio::sync::mpsc::channel::<Result<Frame<Bytes>, std::io::Error>>(32);
    tokio::spawn(async move {
        let mut openai_body = openai_body;
        let mut parser = whelk_core::sse::SseParser::new();
        loop {
            let (events, ended) = match openai_body.frame().await {
                Some(Ok(frame)) => match frame.into_data() {
                    Ok(data) => (parser.feed(&data), false),
                    Err(_) => continue,
                },
                Some(Err(e)) => {
                    let _ = tx.send(Err(std::io::Error::other(e.to_string()))).await;
                    return;
                }
                None => (parser.finish(), true),
            };
            for event in events {
                let data = event.data.trim();
                if data.is_empty() || data == "[DONE]" {
                    continue;
                }
                let Ok(chunk) = serde_json::from_str::<serde_json::Value>(data) else {
                    continue;
                };
                for anthropic in encoder.push(&chunk) {
                    let frame = Frame::data(Bytes::from(crate::anthropic_ingress::sse(&anthropic)));
                    if tx.send(Ok(frame)).await.is_err() {
                        return;
                    }
                }
            }
            if ended {
                break;
            }
        }
        for anthropic in encoder.finish() {
            let frame = Frame::data(Bytes::from(crate::anthropic_ingress::sse(&anthropic)));
            if tx.send(Ok(frame)).await.is_err() {
                return;
            }
        }
    });
    StreamBody::new(tokio_stream::wrappers::ReceiverStream::new(rx)).boxed()
}

fn build_request(
    upstream: &Upstream,
    route: &str,
    method: Method,
    body: Option<String>,
) -> Result<Request<Full<Bytes>>, String> {
    build_request_at(
        upstream,
        &format!("{}{route}", upstream.base_url),
        method,
        body,
    )
}

fn build_messages_request(
    upstream: &Upstream,
    body: String,
) -> Result<Request<Full<Bytes>>, String> {
    let mut request = build_request(upstream, "/messages", Method::POST, Some(body))?;
    let headers = request.headers_mut();
    headers.remove(hyper::header::AUTHORIZATION);
    if let Some(key) = &upstream.api_key {
        let value = hyper::header::HeaderValue::from_str(key).map_err(|_| {
            format!(
                "upstream {:?} has an API key that is not a valid header value",
                upstream.name
            )
        })?;
        headers.insert("x-api-key", value);
    }
    headers.insert(
        "accept",
        hyper::header::HeaderValue::from_static("text/event-stream, application/json"),
    );
    Ok(request)
}

fn build_request_at(
    upstream: &Upstream,
    target: &str,
    method: Method,
    body: Option<String>,
) -> Result<Request<Full<Bytes>>, String> {
    let route = target;
    let uri: Uri = target
        .parse()
        .map_err(|e| format!("upstream {:?} has an unusable address: {e}", upstream.name))?;
    let authority = uri
        .authority()
        .map(|a| a.as_str().to_string())
        .ok_or_else(|| format!("upstream {:?} has no host in its address", upstream.name))?;
    let path_and_query = uri
        .path_and_query()
        .map(|p| p.as_str().to_string())
        .unwrap_or_else(|| route.to_string());

    // Anthropic's OpenAI-compatible endpoint accepts Bearer auth on
    // /chat/completions, but /models answers 400 without an API version header,
    // so its model catalog cannot be fetched. Send the version for that host so
    // an Anthropic upstream is a first-class catalog entry, not an unreachable one.
    let is_anthropic = authority.contains("api.anthropic.com");

    let mut builder = Request::builder()
        .method(method)
        .uri(path_and_query)
        .header("host", authority)
        .header("content-type", "application/json")
        .header("accept", "*/*");

    if let Some(key) = &upstream.api_key {
        builder = builder.header("authorization", format!("Bearer {key}"));
    }

    if is_anthropic {
        builder = builder.header("anthropic-version", "2023-06-01");
    }

    builder
        .body(Full::new(Bytes::from(body.unwrap_or_default())))
        .map_err(|e| e.to_string())
}

pub(crate) fn tls_config() -> Arc<rustls::ClientConfig> {
    static CONFIG: std::sync::OnceLock<Arc<rustls::ClientConfig>> = std::sync::OnceLock::new();
    CONFIG
        .get_or_init(|| {
            let roots = rustls::RootCertStore {
                roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
            };
            let config =
                rustls::ClientConfig::builder_with_provider(crate::ingress::ring_provider().into())
                    .with_safe_default_protocol_versions()
                    .expect("ring supports the default protocol versions")
                    .with_root_certificates(roots)
                    .with_no_client_auth();
            Arc::new(config)
        })
        .clone()
}

#[derive(Debug)]
enum StepFailure {
    Unreachable(String),
    TimedOut(String),
    Misconfigured(String),
    Refused(String),
}

impl StepFailure {
    fn detail(&self) -> &str {
        match self {
            StepFailure::Unreachable(d)
            | StepFailure::TimedOut(d)
            | StepFailure::Misconfigured(d)
            | StepFailure::Refused(d) => d,
        }
    }
}

async fn send(
    upstream: &Upstream,
    request: Request<Full<Bytes>>,
) -> Result<Response<Incoming>, StepFailure> {
    if let Some(refusal) =
        crate::managed_policy::refuses_upstream(upstream.exposure, &upstream.base_url)
    {
        return Err(StepFailure::Refused(refusal));
    }
    let uri: Uri = upstream
        .base_url
        .parse()
        .map_err(|e| StepFailure::Misconfigured(format!("unusable address: {e}")))?;
    let host = uri
        .host()
        .ok_or_else(|| StepFailure::Misconfigured("no host in the address".into()))?
        .to_string();
    let tls = upstream.is_tls();
    let port = uri.port_u16().unwrap_or_else(|| upstream.default_port());

    let timeouts = crate::model_timeouts::current();
    let tcp = tokio::time::timeout(timeouts.connect, TcpStream::connect((host.as_str(), port)))
        .await
        .map_err(|_| StepFailure::Unreachable("timed out connecting".into()))?
        .map_err(|e| StepFailure::Unreachable(e.to_string()))?;

    if !tls {
        return send_over(TokioIo::new(tcp), request).await;
    }

    let server_name = rustls::pki_types::ServerName::try_from(host.clone())
        .map_err(|_| {
            StepFailure::Misconfigured(format!("{host:?} is not a valid DNS name for TLS"))
        })?
        .to_owned();
    let connector = tokio_rustls::TlsConnector::from(tls_config());
    let stream = tokio::time::timeout(timeouts.connect, connector.connect(server_name, tcp))
        .await
        .map_err(|_| StepFailure::Unreachable("timed out in the TLS handshake".into()))?
        .map_err(|e| StepFailure::Unreachable(format!("TLS handshake failed: {e}")))?;
    send_over(TokioIo::new(stream), request).await
}

async fn send_over<I>(
    io: I,
    request: Request<Full<Bytes>>,
) -> Result<Response<Incoming>, StepFailure>
where
    I: hyper::rt::Read + hyper::rt::Write + Unpin + Send + 'static,
{
    let (mut sender, conn) = hyper::client::conn::http1::handshake(io)
        .await
        .map_err(|e| StepFailure::Unreachable(e.to_string()))?;
    tokio::spawn(async move {
        let _ = conn.await;
    });

    let head = crate::model_timeouts::current().response;
    tokio::time::timeout(head, sender.send_request(request))
        .await
        .map_err(|_| StepFailure::TimedOut(format!("no response head within {}s", head.as_secs())))?
        .map_err(|e| StepFailure::Unreachable(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::upstream::Exposure;

    #[test]
    fn the_dated_system_line_goes_in_when_the_zone_is_present() {
        let mut body = serde_json::json!({
            "model": "m",
            "messages": [{ "role": "user", "content": "hi" }],
        });
        inject_dated_system(&mut body, Some("Asia/Tokyo"), Some(9 * 60), 18 * 3600);
        let messages = body["messages"].as_array().expect("messages stay a list");
        assert_eq!(messages[0]["role"], "system");
        assert!(
            messages[0]["content"]
                .as_str()
                .unwrap()
                .contains("Friday, 1970-01-02 03:00 (Asia/Tokyo)"),
            "the first message is the dated system line: {messages:?}"
        );
        assert_eq!(messages[1]["role"], "user");
    }

    #[test]
    fn no_dated_system_line_goes_in_when_the_zone_is_absent() {
        let mut body = serde_json::json!({
            "model": "m",
            "messages": [{ "role": "user", "content": "hi" }],
        });
        inject_dated_system(&mut body, None, None, 0);
        let messages = body["messages"].as_array().expect("messages stay a list");
        assert_eq!(messages.len(), 1, "no system line is added: {messages:?}");
        assert_eq!(messages[0]["role"], "user");
    }

    #[test]
    fn one_upstream_model_resolves_and_more_than_one_does_not() {
        let mut catalog = BTreeMap::new();
        assert_eq!(only_upstream_model(&catalog), None);
        catalog.insert("lmstudio".to_string(), vec!["qwen3-coder".to_string()]);
        assert_eq!(
            only_upstream_model(&catalog),
            Some(("lmstudio".to_string(), "qwen3-coder".to_string()))
        );
        catalog.insert("ollama".to_string(), vec!["llama3".to_string()]);
        assert_eq!(only_upstream_model(&catalog), None);
    }

    fn registry_of(names: &[(&str, &str)]) -> UpstreamRegistry {
        UpstreamRegistry::of(
            names
                .iter()
                .map(|(name, url)| Upstream {
                    name: name.to_string(),
                    base_url: url.to_string(),
                    exposure: Exposure::Local,
                    api_key: None,
                })
                .collect(),
        )
    }

    #[test]
    fn a_qualified_model_is_recognized_as_naming_an_upstream() {
        let reg = registry_of(&[("lmstudio", "http://127.0.0.1:1234/v1")]);
        assert!(names_an_upstream("lmstudio/qwen3", &reg));
    }

    #[test]
    fn a_bare_model_with_a_slash_does_not_name_an_upstream() {
        let reg = registry_of(&[("lmstudio", "http://127.0.0.1:1234/v1")]);
        assert!(!names_an_upstream("meta-llama/Llama-3-8B", &reg));
    }

    #[test]
    fn an_empty_qualifier_tail_does_not_name_an_upstream() {
        let reg = registry_of(&[("lmstudio", "http://127.0.0.1:1234/v1")]);
        assert!(!names_an_upstream("lmstudio/", &reg));
    }

    #[test]
    fn an_empty_model_falls_back_to_a_route_then_the_first_catalog_model() {
        use whelk_core::routing::PinnedRule;
        let reg = registry_of(&[("lmstudio", "http://127.0.0.1:1234/v1")]);

        let routed = RouteTable::of(vec![PinnedRule {
            task: RouterTask::General,
            server_id: "lmstudio".to_string(),
            model: "qwen3-coder".to_string(),
        }]);
        assert_eq!(
            default_model_from(&routed, &reg, &BTreeMap::new()),
            Some(virtual_model_id(RouterTask::General))
        );

        let mut catalog = BTreeMap::new();
        catalog.insert(
            "lmstudio".to_string(),
            vec![
                "text-embedding-nomic".to_string(),
                "qwen3-coder".to_string(),
            ],
        );
        assert_eq!(
            default_model_from(&RouteTable::default(), &reg, &catalog),
            Some("lmstudio/qwen3-coder".to_string()),
            "an embedding model is skipped in favor of a chat model"
        );

        let mut only_embed = BTreeMap::new();
        only_embed.insert(
            "lmstudio".to_string(),
            vec!["text-embedding-nomic".to_string()],
        );
        assert_eq!(
            default_model_from(&RouteTable::default(), &reg, &only_embed),
            Some("lmstudio/text-embedding-nomic".to_string()),
            "with only an embedding model, it is better than nothing"
        );

        assert_eq!(
            default_model_from(&RouteTable::default(), &reg, &BTreeMap::new()),
            None
        );
    }

    #[test]
    fn a_blank_model_never_picks_a_cloud_upstream_on_its_own() {
        let cloud = |name: &str, url: &str| Upstream {
            name: name.to_string(),
            base_url: url.to_string(),
            exposure: Exposure::Cloud,
            api_key: Some("sk-byok".to_string()),
        };
        let local = |name: &str, url: &str| Upstream {
            name: name.to_string(),
            base_url: url.to_string(),
            exposure: Exposure::Local,
            api_key: None,
        };

        let reg = UpstreamRegistry::of(vec![
            cloud("anthropic", "https://api.anthropic.com/v1"),
            local("lmstudio", "http://127.0.0.1:1234/v1"),
        ]);
        let mut catalog = BTreeMap::new();
        catalog.insert("anthropic".to_string(), vec!["claude".to_string()]);
        catalog.insert("lmstudio".to_string(), vec!["qwen3".to_string()]);
        assert_eq!(
            default_model_from(&RouteTable::default(), &reg, &catalog),
            Some("lmstudio/qwen3".to_string()),
            "the local upstream is chosen even though the cloud one is declared first"
        );

        let cloud_only =
            UpstreamRegistry::of(vec![cloud("anthropic", "https://api.anthropic.com/v1")]);
        let mut c2 = BTreeMap::new();
        c2.insert("anthropic".to_string(), vec!["claude".to_string()]);
        assert_eq!(
            default_model_from(&RouteTable::default(), &cloud_only, &c2),
            None,
            "a blank model must not silently spend the operator's cloud key"
        );
    }

    #[test]
    fn a_messages_request_carries_the_key_as_x_api_key_and_no_bearer() {
        let anthropic = Upstream {
            name: "anthropic".to_string(),
            base_url: "https://api.anthropic.com/v1".to_string(),
            exposure: Exposure::Cloud,
            api_key: Some("sk-ant-test".to_string()),
        };
        let req = build_messages_request(&anthropic, "{}".to_string()).unwrap();
        assert_eq!(req.uri().path(), "/v1/messages");
        assert_eq!(req.headers().get("x-api-key").unwrap(), "sk-ant-test");
        assert!(req.headers().get("authorization").is_none());
        assert_eq!(
            req.headers().get("anthropic-version").unwrap(),
            "2023-06-01"
        );
    }

    #[tokio::test]
    async fn a_native_stream_reaches_the_caller_as_chat_chunks_and_keeps_its_thinking() {
        let upstream = [
            r#"{"type":"message_start","message":{"id":"msg_1","model":"claude-opus-5-5","usage":{"input_tokens":3}}}"#,
            r#"{"type":"content_block_start","index":0,"content_block":{"type":"thinking","thinking":"","signature":""}}"#,
            r#"{"type":"content_block_delta","index":0,"delta":{"type":"signature_delta","signature":"sig"}}"#,
            r#"{"type":"content_block_start","index":1,"content_block":{"type":"tool_use","id":"toolu_7","name":"grep","input":{}}}"#,
            r#"{"type":"message_delta","delta":{"stop_reason":"tool_use"},"usage":{"output_tokens":4}}"#,
            r#"{"type":"message_stop"}"#,
        ]
        .iter()
        .map(|data| format!("event: x\ndata: {data}\n\n"))
        .collect::<String>();
        let memory = Arc::new(Mutex::new(ThinkingMemory::default()));
        let body = chunk_stream(
            Full::new(Bytes::from(upstream)),
            ChunkEncoder::new("claude-opus-5-5", true, ToolNames::default()),
            memory.clone(),
        );
        let out = body.collect().await.unwrap().to_bytes();
        let out = String::from_utf8(out.to_vec()).unwrap();
        assert!(out.contains(r#""finish_reason":"tool_calls""#), "{out}");
        assert!(out.contains(r#""name":"grep""#), "{out}");
        assert!(out.ends_with("data: [DONE]\n\n"), "{out}");
        assert!(memory.lock_recover().recall("toolu_7").is_some());
    }

    #[test]
    fn an_anthropic_upstream_gets_the_api_version_header() {
        let anthropic = Upstream {
            name: "anthropic".to_string(),
            base_url: "https://api.anthropic.com/v1".to_string(),
            exposure: Exposure::Cloud,
            api_key: Some("sk-x".to_string()),
        };
        let req = build_request(&anthropic, "/models", Method::GET, None).unwrap();
        assert_eq!(
            req.headers()
                .get("anthropic-version")
                .map(|v| v.to_str().unwrap()),
            Some("2023-06-01"),
            "an Anthropic upstream needs the version header or /models 400s"
        );

        let openai = Upstream {
            name: "lmstudio".to_string(),
            base_url: "http://127.0.0.1:1234/v1".to_string(),
            exposure: Exposure::Local,
            api_key: None,
        };
        let req = build_request(&openai, "/models", Method::GET, None).unwrap();
        assert!(
            req.headers().get("anthropic-version").is_none(),
            "a non-Anthropic upstream is not sent the version header"
        );
    }

    #[test]
    fn a_blank_model_reads_exposure_not_the_key() {
        let keyless_cloud = UpstreamRegistry::of(vec![Upstream {
            name: "studio".to_string(),
            base_url: "http://studio.local:1234/v1".to_string(),
            exposure: Exposure::Cloud,
            api_key: None,
        }]);
        let mut c1 = BTreeMap::new();
        c1.insert("studio".to_string(), vec!["qwen3".to_string()]);
        assert_eq!(
            default_model_from(&RouteTable::default(), &keyless_cloud, &c1),
            None,
            "a keyless upstream marked cloud is still cloud: a blank model must not pick it"
        );

        let keyed_local = UpstreamRegistry::of(vec![Upstream {
            name: "vllm".to_string(),
            base_url: "http://10.0.0.5:8000/v1".to_string(),
            exposure: Exposure::Local,
            api_key: Some("sk-lan".to_string()),
        }]);
        let mut c2 = BTreeMap::new();
        c2.insert("vllm".to_string(), vec!["qwen3".to_string()]);
        assert_eq!(
            default_model_from(&RouteTable::default(), &keyed_local, &c2),
            Some("vllm/qwen3".to_string()),
            "a local upstream that carries a key is still local: a blank model may pick it"
        );
    }

    #[test]
    fn affinity_returns_the_remembered_upstream() {
        let mut affinity = Affinity::default();
        affinity.remember("convo-1".into(), "workstation".into());
        assert_eq!(affinity.get("convo-1"), Some("workstation"));
        assert_eq!(affinity.get("convo-2"), None);
    }

    #[test]
    fn affinity_updates_rather_than_duplicating() {
        let mut affinity = Affinity::default();
        affinity.remember("convo".into(), "a".into());
        affinity.remember("convo".into(), "b".into());
        assert_eq!(affinity.get("convo"), Some("b"));
        assert_eq!(affinity.seen.len(), 1);
    }

    #[test]
    fn affinity_evicts_the_oldest_entry_when_full() {
        let mut affinity = Affinity::default();
        for i in 0..MAX_AFFINITY_ENTRIES + 10 {
            affinity.remember(format!("convo-{i}"), "a".into());
        }
        assert_eq!(affinity.seen.len(), MAX_AFFINITY_ENTRIES);
        assert_eq!(affinity.get("convo-0"), None, "the oldest went first");
        assert!(affinity
            .get(&format!("convo-{}", MAX_AFFINITY_ENTRIES + 9))
            .is_some());
    }

    #[test]
    fn a_hub_with_no_upstreams_is_not_a_router() {
        assert!(!ProxyState::new(UpstreamRegistry::default()).enabled());
        assert!(ProxyState::new(registry_of(&[("a", "http://a:1/v1")])).enabled());
    }
}

#[cfg(test)]
mod tls_tests {
    use super::*;

    #[test]
    fn the_tls_configuration_builds_with_a_provider_and_roots() {
        let config = tls_config();

        let again = tls_config();
        assert!(
            Arc::ptr_eq(&config, &again),
            "the configuration is built once, not per request"
        );
    }

    #[test]
    fn the_bundled_root_store_carries_roots() {
        assert!(
            !webpki_roots::TLS_SERVER_ROOTS.is_empty(),
            "an empty root store refuses every upstream and blames the upstream"
        );
    }
}
