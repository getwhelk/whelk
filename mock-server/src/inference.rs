use std::collections::{BTreeMap, HashMap};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

use bytes::Bytes;
use hyper::body::Incoming;
use hyper::{Method, Request};
use regex::Regex;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::http::{self, Reply, Sink};

const MODELS: [&str; 3] = [
    "whelk/mock-7b",
    "whelk/mock-reasoning-8b",
    "whelk/mock-slow-70b",
];
const REASONING_MODEL: &str = "whelk/mock-reasoning-8b";
const SLOW_MODEL: &str = "whelk/mock-slow-70b";

const CANNED_ARTIFACT_REPLY: &str = "Here is a small page.

```html
<title>Tide Table</title>
<h1>Tide Table</h1>
<p>High water at 06:12 and 18:34.</p>
```

Open it to see it rendered.";

const CANNED_REPLY: &str =
    "Your model runs on hardware you own, and the record stays on the device.

Here is the idea in code:

```swift
struct Record {
    var events: [Event] = []

    mutating func append(_ event: Event) {
        events.append(event)
    }
}
```

Key points:

1. **On your hardware.** The model runs where you point it.
2. **On this device.** The record stays local by default.
3. *Interfaces* outlive the models that pass through them.

> The harness is the durable asset.";

const CANNED_REASONING: &str =
    "The user is testing the mock server. A short, markdown-rich reply exercises \
the renderer: a code block, a list, bold text, and a quote. Streaming it \
token by token exercises delta batching.";

const LONG_SECTION: &str =
    "The record keeps every word of this reply, and the transcript draws it as it arrives.

```swift
struct Ledger {
    var entries: [String] = []

    mutating func record(_ entry: String) {
        entries.append(entry)
    }
}
```

";
const LONG_TOKEN_DELAY_MS: u64 = 2;

static TURN_PATH: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^/v1/chat/turns/([A-Za-z0-9_-]+)$").expect("a fixed pattern compiles")
});
static CHANGES_PATH: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"^/session/[^/]+/changes(?:/(diff|refs|stage|unstage|commit|pr|accept-hunk|reject-hunk|switch-ref|create-ref))?$",
    )
    .expect("a fixed pattern compiles")
});

pub struct Config {
    pub port: u16,
    pub delay_ms: u64,
    pub resume_delay_ms: u64,
}

impl Config {
    pub fn from_args(args: &[String]) -> Config {
        Config {
            port: http::number_flag(args, "--port", 1234) as u16,
            delay_ms: http::number_flag(args, "--delay", 25),
            resume_delay_ms: http::number_flag(args, "--resume-delay", 3000),
        }
    }
}

struct Inference {
    config: Config,
    fingerprint: String,
    held: Mutex<HashMap<String, Bytes>>,
    staged: AtomicBool,
    requests: AtomicU64,
    in_flight: Mutex<BTreeMap<u64, (String, Instant)>>,
    streams: Mutex<BTreeMap<u64, Instant>>,
    agents: Mutex<AgentsStore>,
}

struct AgentsStore {
    agents: Vec<Value>,
    memory: HashMap<String, Vec<Value>>,
    habits: HashMap<String, Vec<Value>>,
    next_memory_id: u64,
}

impl AgentsStore {
    fn seeded() -> AgentsStore {
        let tuck = json!({
            "id": "tuck", "name": "Tuck", "mascot": "crab", "soul": "Be careful.",
            "workspaces": [], "created_at": 1_700_000_000, "updated_at": 1_700_000_001,
        });
        let scout = json!({
            "id": "scout", "name": "Scout", "mascot": "", "soul": "",
            "workspaces": [], "created_at": 1_700_000_002, "updated_at": 1_700_000_003,
        });
        let mut memory = HashMap::new();
        memory.insert(
            "tuck".to_string(),
            vec![json!({
                "id": 1, "text": "Prefers rebase over merge.", "tags": [],
                "created_at": 1_700_000_100,
            })],
        );
        memory.insert("scout".to_string(), Vec::new());
        let mut habits = HashMap::new();
        habits.insert(
            "tuck".to_string(),
            vec![json!({
                "id": "morning", "agent": "tuck", "prompt": "what is due",
                "cadence": { "every": "daily", "minute_of_day": 480 }, "offset_minutes": 0,
                "paused": false, "created_at": 1_700_000_050, "last_run_at": 1_700_086_400,
                "last_outcome": "posted",
            })],
        );
        habits.insert("scout".to_string(), Vec::new());
        AgentsStore {
            agents: vec![tuck, scout],
            memory,
            habits,
            next_memory_id: 2,
        }
    }

    fn index_of(&self, id: &str) -> Option<usize> {
        self.agents
            .iter()
            .position(|agent| agent.get("id").and_then(Value::as_str) == Some(id))
    }
}

impl Inference {
    fn begin(&self, seq: u64, label: &str) {
        let mut in_flight = self
            .in_flight
            .lock()
            .expect("the request table is never poisoned");
        in_flight.insert(seq, (label.to_string(), Instant::now()));
        http::log(&format!(
            "{} --> #{seq} {label}  [in flight {}]",
            http::stamp(),
            in_flight.len()
        ));
    }

    fn end(&self, seq: u64, note: &str) {
        let mut in_flight = self
            .in_flight
            .lock()
            .expect("the request table is never poisoned");
        let (label, started) = in_flight
            .remove(&seq)
            .unwrap_or_else(|| ("unknown".to_string(), Instant::now()));
        http::log(&format!(
            "{} <-- #{seq} {label} {note} {}ms  [in flight {}]",
            http::stamp(),
            started.elapsed().as_millis(),
            in_flight.len()
        ));
    }

    fn open_stream(&self, seq: u64) {
        let mut streams = self
            .streams
            .lock()
            .expect("the stream table is never poisoned");
        streams.insert(seq, Instant::now());
        http::log(&format!(
            "{} ... #{seq} stream open  [streams {}]",
            http::stamp(),
            streams.len()
        ));
    }

    fn close_stream(&self, seq: u64, note: &str) {
        let mut streams = self
            .streams
            .lock()
            .expect("the stream table is never poisoned");
        let elapsed = streams
            .remove(&seq)
            .map(|it| it.elapsed().as_millis())
            .unwrap_or(0);
        http::log(&format!(
            "{} === #{seq} stream {note} {elapsed}ms  [streams {}]",
            http::stamp(),
            streams.len()
        ));
    }

    fn heartbeat(&self) {
        let in_flight = self
            .in_flight
            .lock()
            .expect("the request table is never poisoned");
        let streams = self
            .streams
            .lock()
            .expect("the stream table is never poisoned")
            .len();
        let open: Vec<String> = in_flight
            .iter()
            .map(|(seq, (label, started))| {
                format!("#{seq} {label} {}ms", started.elapsed().as_millis())
            })
            .collect();
        let open = if open.is_empty() {
            String::new()
        } else {
            format!("  open: {}", open.join(", "))
        };
        http::log(&format!(
            "{} ~~~ alive  [in flight {}, streams {streams}]{open}",
            http::stamp(),
            in_flight.len()
        ));
    }
}

const HEARTBEAT: Duration = Duration::from_secs(15);

pub async fn run(config: Config) -> Result<(), String> {
    let inference = Arc::new(Inference {
        fingerprint: fingerprint(),
        held: Mutex::new(HashMap::new()),
        staged: AtomicBool::new(false),
        requests: AtomicU64::new(0),
        in_flight: Mutex::new(BTreeMap::new()),
        streams: Mutex::new(BTreeMap::new()),
        agents: Mutex::new(AgentsStore::seeded()),
        config,
    });
    let beating = inference.clone();
    tokio::spawn(async move {
        let mut ticks =
            tokio::time::interval_at(tokio::time::Instant::now() + HEARTBEAT, HEARTBEAT);
        loop {
            ticks.tick().await;
            beating.heartbeat();
        }
    });
    let addr = SocketAddr::from(([0, 0, 0, 0], inference.config.port));
    let banner = |port: u16| {
        format!(
            "whelk mock server listening on http://127.0.0.1:{port}/v1  (models: {})",
            MODELS.join(", ")
        )
    };
    http::serve(addr, banner, move |request| {
        logged(inference.clone(), request)
    })
    .await
}

fn fingerprint() -> String {
    let binary = std::env::current_exe()
        .and_then(std::fs::read)
        .unwrap_or_default();
    Sha256::digest(binary)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

async fn logged(inference: Arc<Inference>, request: Request<Incoming>) -> Reply {
    let seq = inference.requests.fetch_add(1, Ordering::Relaxed) + 1;
    inference.begin(
        seq,
        &format!("{} {}", request.method(), request.uri().path()),
    );
    let reply = route(&inference, request, seq).await;
    let streaming = reply
        .headers()
        .get("content-type")
        .is_some_and(|it| it == "text/event-stream");
    let kind = if streaming { "streaming " } else { "" };
    inference.end(seq, &format!("{kind}{}", reply.status().as_u16()));
    reply
}

async fn route(inference: &Arc<Inference>, request: Request<Incoming>, seq: u64) -> Reply {
    let method = request.method().clone();
    let path = request.uri().path().to_string();
    if method == Method::GET && path == "/__fingerprint" {
        return http::json(
            200,
            &json!({
                "sha256": inference.fingerprint,
                "pid": std::process::id(),
                "delayMs": inference.config.delay_ms,
            }),
        );
    }
    if method == Method::GET && path == "/v1/models" {
        let data: Vec<Value> = MODELS
            .iter()
            .map(|id| json!({ "id": id, "object": "model", "created": 1753000000, "owned_by": "whelk-mock" }))
            .collect();
        return http::json(200, &json!({ "object": "list", "data": data }));
    }
    if method == Method::POST && path == "/session" {
        let now = http::now_ms();
        return http::json(
            200,
            &json!({
                "id": format!("ses-mock-{}", http::random_suffix()),
                "projectID": "prj-mock",
                "directory": "/mock/workspace",
                "title": "New session",
                "version": "0.0.0-mock",
                "time": { "created": now, "updated": now },
            }),
        );
    }
    if method == Method::GET {
        if let Some(turn) = TURN_PATH.captures(&path).map(|it| it[1].to_string()) {
            let since = http::query_param(&request, "since")
                .and_then(|it| it.parse::<usize>().ok())
                .unwrap_or(0);
            return resume_turn(inference, &turn, since).await;
        }
    }
    if method == Method::POST && path == "/v1/chat/completions" {
        let turn = http::header(&request, "x-whelk-turn");
        let Some(body) = http::body_json(request).await else {
            return error(400, "request body is not JSON");
        };
        let streaming = http::truthy(body.get("stream"));
        if streaming && turn.is_some() && last_user_content(&body).contains("!resume") {
            return resumable_completion(inference, &body, &turn.unwrap_or_default());
        }
        if streaming {
            return stream_completion(inference, &body, seq).await;
        }
        return non_stream_completion(&body);
    }
    if path == "/agents" || path.starts_with("/agents/") {
        return agents(inference, request, &method, &path).await;
    }
    if let Some(action) = CHANGES_PATH
        .captures(&path)
        .map(|it| it.get(1).map(|m| m.as_str().to_string()))
    {
        return changes(inference, &method, action.as_deref());
    }
    error(404, &format!("no mock route for {method} {path}"))
}

fn error(status: u16, message: &str) -> Reply {
    http::json(
        status,
        &json!({ "error": { "message": message, "type": "mock_error" } }),
    )
}

fn model_of(body: &Value) -> String {
    match body.get("model") {
        None | Some(Value::Null) => MODELS[0].to_string(),
        other => http::text(other),
    }
}

fn last_user_content(body: &Value) -> String {
    body.get("messages")
        .and_then(Value::as_array)
        .and_then(|messages| {
            messages
                .iter()
                .rev()
                .find(|message| message.get("role").and_then(Value::as_str) == Some("user"))
        })
        .map(|message| http::text(message.get("content")))
        .unwrap_or_default()
}

fn tokenize(text: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        let word = rest.find(char::is_whitespace).unwrap_or(rest.len());
        let after_word = &rest[word..];
        let space = after_word
            .find(|c: char| !c.is_whitespace())
            .unwrap_or(after_word.len());
        let end = word + space;
        tokens.push(rest[..end].to_string());
        rest = &rest[end..];
    }
    tokens
}

fn sse(chunk: &Value) -> String {
    format!("data: {chunk}\n\n")
}

fn envelope(id: &str, model: &str, delta: Value, finish: Option<&str>) -> Value {
    json!({
        "id": id,
        "object": "chat.completion.chunk",
        "created": http::now_ms() / 1000,
        "model": model,
        "system_fingerprint": model,
        "choices": [{ "index": 0, "delta": delta, "logprobs": null, "finish_reason": finish }],
    })
}

fn completion_id() -> String {
    format!("chatcmpl-mock-{}", http::random_suffix())
}

const STREAM_HEADERS: [(&str, &str); 3] = [
    ("content-type", "text/event-stream"),
    ("cache-control", "no-cache"),
    ("connection", "keep-alive"),
];

async fn stream_completion(inference: &Arc<Inference>, body: &Value, seq: u64) -> Reply {
    let delay_ms = inference.config.delay_ms;
    let model = model_of(body);
    let trigger = last_user_content(body);
    if trigger.contains("!hang") {
        http::log(&format!(
            "{} ... #{seq} !hang, never resolving by design",
            http::stamp()
        ));
        std::future::pending::<()>().await;
    }
    if trigger.contains("!error500") {
        return error(500, "mock internal server error");
    }
    if trigger.contains("!error401") {
        return error(401, "mock invalid api key");
    }
    let per_token = if model == SLOW_MODEL {
        delay_ms.max(200)
    } else {
        delay_ms
    };
    let (sink, reply) = http::stream(&STREAM_HEADERS);
    let inference = inference.clone();
    tokio::spawn(async move {
        inference.open_stream(seq);
        let note = write_completion(sink, model, trigger, per_token).await;
        inference.close_stream(seq, note);
    });
    reply
}

async fn write_completion(
    sink: Sink,
    model: String,
    trigger: String,
    per_token: u64,
) -> &'static str {
    const CANCELLED: &str = "cancelled by the client";
    let id = completion_id();
    let send = |text: String| sink.send(Ok(Bytes::from(text))).is_ok();
    let pause = |ms: u64| tokio::time::sleep(Duration::from_millis(ms));
    let mut completion_tokens = 0u64;
    send(sse(&envelope(
        &id,
        &model,
        json!({ "role": "assistant", "content": "" }),
        None,
    )));
    if trigger.contains("!tool") {
        let opening = json!({ "tool_calls": [{
            "index": 0, "id": "call_mock01", "type": "function",
            "function": { "name": "get_tide", "arguments": "" },
        }] });
        send(sse(&envelope(&id, &model, opening, None)));
        for fragment in ["{\"har", "bor\": ", "\"Astoria\"}"] {
            pause(per_token).await;
            let delta =
                json!({ "tool_calls": [{ "index": 0, "function": { "arguments": fragment } }] });
            if !send(sse(&envelope(&id, &model, delta, None))) {
                return CANCELLED;
            }
            completion_tokens += 1;
        }
        send(sse(&envelope(&id, &model, json!({}), Some("tool_calls"))));
    } else {
        if model == REASONING_MODEL {
            for token in tokenize(CANNED_REASONING) {
                pause(per_token).await;
                if !send(sse(&envelope(
                    &id,
                    &model,
                    json!({ "reasoning_content": token }),
                    None,
                ))) {
                    return CANCELLED;
                }
                completion_tokens += 1;
            }
        }
        let long = trigger.contains("!long");
        let reply = if long {
            LONG_SECTION.repeat(20_000usize.div_ceil(LONG_SECTION.len()))
        } else if trigger.contains("!artifact") {
            CANNED_ARTIFACT_REPLY.to_string()
        } else {
            CANNED_REPLY.to_string()
        };
        let tokens = tokenize(&reply);
        let drop_at = if trigger.contains("!drop") {
            tokens.len() / 2
        } else {
            usize::MAX
        };
        for (index, token) in tokens.into_iter().enumerate() {
            if index >= drop_at {
                let _ = sink.send(http::drop_connection());
                return "errored (!drop, no [DONE])";
            }
            pause(if long { LONG_TOKEN_DELAY_MS } else { per_token }).await;
            if !send(sse(&envelope(
                &id,
                &model,
                json!({ "content": token }),
                None,
            ))) {
                return CANCELLED;
            }
            completion_tokens += 1;
        }
        send(sse(&envelope(&id, &model, json!({}), Some("stop"))));
    }
    send(sse(&json!({
        "id": id,
        "object": "chat.completion.chunk",
        "created": http::now_ms() / 1000,
        "model": model,
        "system_fingerprint": model,
        "choices": [],
        "usage": {
            "prompt_tokens": 32,
            "completion_tokens": completion_tokens,
            "total_tokens": 32 + completion_tokens,
        },
    })));
    send("data: [DONE]\n\n".to_string());
    "closed"
}

fn resumable_completion(inference: &Arc<Inference>, body: &Value, turn: &str) -> Reply {
    let model = model_of(body);
    let id = completion_id();
    let mut frames = vec![sse(&envelope(
        &id,
        &model,
        json!({ "role": "assistant", "content": "" }),
        None,
    ))];
    if model == REASONING_MODEL {
        for token in tokenize(CANNED_REASONING) {
            frames.push(sse(&envelope(
                &id,
                &model,
                json!({ "reasoning_content": token }),
                None,
            )));
        }
    }
    for token in tokenize(CANNED_REPLY) {
        frames.push(sse(&envelope(
            &id,
            &model,
            json!({ "content": token }),
            None,
        )));
    }
    frames.push(sse(&envelope(&id, &model, json!({}), Some("stop"))));
    frames.push("data: [DONE]\n\n".to_string());
    let whole = Bytes::from(frames.concat());
    let cut = whole.len() / 2;
    inference
        .held
        .lock()
        .expect("the held turns are never poisoned")
        .insert(turn.to_string(), whole.clone());
    let (sink, reply) = http::stream(&[
        ("content-type", "text/event-stream"),
        ("x-whelk-resumable", "1"),
    ]);
    tokio::spawn(async move {
        let _ = sink.send(Ok(whole.slice(..cut)));
        tokio::time::sleep(Duration::from_millis(500)).await;
        let _ = sink.send(http::drop_connection());
    });
    reply
}

async fn resume_turn(inference: &Arc<Inference>, turn: &str, since: usize) -> Reply {
    let whole = inference
        .held
        .lock()
        .expect("the held turns are never poisoned")
        .get(turn)
        .cloned();
    let Some(whole) = whole.filter(|it| since <= it.len()) else {
        return error(410, "this server no longer holds that answer.");
    };
    tokio::time::sleep(Duration::from_millis(inference.config.resume_delay_ms)).await;
    hyper::Response::builder()
        .header("content-type", "text/event-stream")
        .header("x-whelk-resumable", "1")
        .body(http::full(whole.slice(since..)))
        .expect("fixed headers always build")
}

fn non_stream_completion(body: &Value) -> Reply {
    http::json(
        200,
        &json!({
            "id": "chatcmpl-mock-nonstream",
            "object": "chat.completion",
            "created": http::now_ms() / 1000,
            "model": model_of(body),
            "choices": [{
                "index": 0,
                "message": { "role": "assistant", "content": CANNED_REPLY },
                "finish_reason": "stop",
            }],
            "usage": { "prompt_tokens": 32, "completion_tokens": 128, "total_tokens": 160 },
        }),
    )
}

fn changes(inference: &Arc<Inference>, method: &Method, action: Option<&str>) -> Reply {
    if *method == Method::POST && action == Some("pr") {
        return http::json(
            200,
            &json!({ "pr": "https://github.com/owner/name/pull/7" }),
        );
    }
    if *method == Method::POST
        && matches!(
            action,
            Some("stage") | Some("unstage") | Some("accept-hunk")
        )
    {
        inference
            .staged
            .store(action != Some("unstage"), Ordering::Relaxed);
    }
    if *method == Method::GET && action == Some("diff") {
        return http::json(
            200,
            &json!({
                "path": "src/main.rs",
                "patch": "diff --git a/src/main.rs b/src/main.rs\n--- a/src/main.rs\n+++ b/src/main.rs\n@@ -1 +1 @@\n-old\n+new\n"
            }),
        );
    }
    if *method == Method::GET && action == Some("refs") {
        return http::json(
            200,
            &json!({ "refs": [
                { "name": "feature/changes", "kind": "branch", "current": true },
                { "name": "main", "kind": "branch", "current": false },
            ]}),
        );
    }
    let staged = inference.staged.load(Ordering::Relaxed);
    http::json(
        200,
        &json!({
            "branch": "feature/changes",
            "repo": "owner/name",
            "files": [
                { "path": "src/main.rs", "status": "modified", "staged": staged, "unstaged": !staged },
                { "path": "README.md", "status": "untracked", "staged": false, "unstaged": true },
            ],
        }),
    )
}

async fn agents(
    inference: &Arc<Inference>,
    request: Request<Incoming>,
    method: &Method,
    path: &str,
) -> Reply {
    let body = http::body_json(request).await.unwrap_or(Value::Null);
    let text = |key: &str| {
        body.get(key)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    };
    let rest: Vec<String> = path
        .trim_start_matches('/')
        .split('/')
        .map(str::to_string)
        .collect();
    let mut store = inference
        .agents
        .lock()
        .expect("the agent store is never poisoned");
    let segments: Vec<&str> = rest.iter().map(String::as_str).collect();
    match (method, segments.as_slice()) {
        (&Method::GET, ["agents"]) => http::json(200, &json!({ "agents": store.agents.clone() })),
        (&Method::POST, ["agents"]) => {
            let id = format!("agt-{}", http::random_suffix());
            let now = http::now_ms();
            let agent = json!({
                "id": id, "name": text("name"), "mascot": text("mascot"), "soul": text("soul"),
                "workspaces": [], "created_at": now, "updated_at": now,
            });
            store.agents.push(agent.clone());
            store.memory.insert(id.clone(), Vec::new());
            store.habits.insert(id, Vec::new());
            http::json(200, &agent)
        }
        (&Method::GET, ["agents", id]) => match store.index_of(id) {
            Some(index) => http::json(200, &store.agents[index].clone()),
            None => error(404, "no such agent"),
        },
        (&Method::PUT, ["agents", id]) => match store.index_of(id) {
            Some(index) => {
                store.agents[index]["soul"] = Value::String(text("soul"));
                store.agents[index]["updated_at"] = json!(http::now_ms());
                http::json(200, &store.agents[index].clone())
            }
            None => error(404, "no such agent"),
        },
        (&Method::DELETE, ["agents", id]) => {
            if let Some(index) = store.index_of(id) {
                store.agents.remove(index);
            }
            store.memory.remove(*id);
            store.habits.remove(*id);
            http::json(200, &json!({}))
        }
        (&Method::POST, ["agents", _id, "conversation"]) => http::json(
            200,
            &json!({ "session_id": format!("ses-mock-{}", http::random_suffix()) }),
        ),
        (&Method::GET, ["agents", id, "memory"]) => {
            let entries = store.memory.get(*id).cloned().unwrap_or_default();
            http::json(200, &json!({ "entries": entries }))
        }
        (&Method::POST, ["agents", id, "memory"]) => {
            let entry_id = store.next_memory_id;
            store.next_memory_id += 1;
            let entry = json!({
                "id": entry_id, "text": text("text"), "tags": [], "created_at": http::now_ms(),
            });
            store
                .memory
                .entry((*id).to_string())
                .or_default()
                .insert(0, entry.clone());
            http::json(200, &entry)
        }
        (&Method::PUT, ["agents", id, "memory", entry]) => {
            let entry_id: u64 = entry.parse().unwrap_or_default();
            if let Some(list) = store.memory.get_mut(*id) {
                if let Some(row) = list
                    .iter_mut()
                    .find(|row| row.get("id").and_then(Value::as_u64) == Some(entry_id))
                {
                    row["text"] = Value::String(text("text"));
                    return http::json(200, &row.clone());
                }
            }
            error(404, "no such memory entry")
        }
        (&Method::DELETE, ["agents", id, "memory", entry]) => {
            let entry_id: u64 = entry.parse().unwrap_or_default();
            if let Some(list) = store.memory.get_mut(*id) {
                list.retain(|row| row.get("id").and_then(Value::as_u64) != Some(entry_id));
            }
            http::json(200, &json!({ "removed": [entry_id] }))
        }
        (&Method::GET, ["agents", id, "habits"]) => {
            let habits = store.habits.get(*id).cloned().unwrap_or_default();
            http::json(200, &json!({ "habits": habits }))
        }
        (&Method::POST, ["agents", id, "habits", habit, "pause"]) => {
            let paused = http::truthy(body.get("paused"));
            if let Some(list) = store.habits.get_mut(*id) {
                if let Some(row) = list
                    .iter_mut()
                    .find(|row| row.get("id").and_then(Value::as_str) == Some(habit))
                {
                    row["paused"] = Value::Bool(paused);
                    return http::json(200, &row.clone());
                }
            }
            error(404, "no such habit")
        }
        (&Method::POST, ["agents", _id, "habits", _habit, "run"]) => {
            http::json(200, &json!({ "ok": true }))
        }
        (&Method::DELETE, ["agents", id, "habits", habit]) => {
            if let Some(list) = store.habits.get_mut(*id) {
                list.retain(|row| row.get("id").and_then(Value::as_str) != Some(*habit));
            }
            http::json(200, &json!({}))
        }
        _ => error(404, &format!("no mock agent route for {method} {path}")),
    }
}

#[cfg(test)]
mod tests {
    use super::tokenize;

    #[test]
    fn a_token_keeps_the_space_after_it() {
        assert_eq!(tokenize("  ab cd\n\nef"), ["  ", "ab ", "cd\n\n", "ef"]);
        assert_eq!(tokenize("").len(), 0);
    }
}
