use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

use bytes::Bytes;
use hyper::body::Incoming;
use hyper::{Method, Request};
use regex::Regex;
use serde_json::{json, Value};
use tokio::sync::oneshot;

use crate::http::{self, Reply, Sink};

const PROTOCOL: u64 = 1;
const MCP_FIXTURE: &str =
    include_str!("../../WhelkKit/Tests/WhelkKitTests/Fixtures/wire/mcp-servers.json");
const LINK_SLOTS: [&str; 4] = ["commitment", "holder", "joiner", "wrapped"];
const TEST_COMMAND: &str = "cargo test --workspace";
const TEST_OUTPUT: [&str; 12] = [
    "   Compiling whelk-core v0.1.0",
    "   Compiling whelk-record v0.1.0",
    "    Finished `test` profile in 41.2s",
    "     Running unittests src/lib.rs",
    "running 214 tests",
    "test event::fold::replays_a_whole_log ... ok",
    "test event::fold::keeps_an_unknown_reason ... ok",
    "test record::seal::opens_what_it_sealed ... ok",
    "test record::seal::refuses_a_wrong_key ... ok",
    "test sync::segment::pages_from_a_cursor ... ok",
    "test sync::link::fills_slots_in_order ... ok",
    "test result: ok. 214 passed; 0 failed",
];
const TEST_ANSWER: &str = " All 214 tests pass.";
const DELEGATED: [(&str, &str); 2] = [
    (
        "Audit the error handling in src/",
        "No unchecked errors found.",
    ),
    (
        "Audit the tests for skipped cases",
        "Two tests are skipped in tests/sync.rs.",
    ),
];
const NO_WORKSPACE: &str = "workspace or git is required: name the directory on this machine that the agent may read and write, or a git remote for the server to clone.";
const NOT_AN_ARCHIVE: &str =
    "`archive` is required: a version 1 session archive, the shape `whelk sessions export` writes.";

static RUN_THE_TESTS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\brun the tests\b").expect("a fixed pattern compiles"));
static IN_PARALLEL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\bin parallel\b").expect("a fixed pattern compiles"));
static TAG: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[0-9a-f]{64}$").expect("a fixed pattern compiles"));

pub struct Config {
    port: u16,
    token: String,
    archive: Option<String>,
    delegate_step_ms: u64,
    output_step_ms: u64,
    output_hold_ms: u64,
    aliases: Vec<(String, String)>,
    mcp_servers: bool,
}

impl Config {
    pub fn from_args(args: &[String]) -> Result<Config, String> {
        let aliases = args
            .windows(2)
            .filter(|pair| pair[0] == "--alias")
            .map(|pair| match pair[1].split_once('=') {
                Some((phrase, trigger)) if !phrase.is_empty() => Ok((phrase.to_string(), trigger.to_string())),
                _ => Err(format!(
                    "--alias takes \"<phrase>=<trigger>\", such as \"Run the tests=!test\". It was given {}",
                    pair[1]
                )),
            })
            .collect::<Result<_, _>>()?;
        Ok(Config {
            port: http::number_flag(args, "--port", 41235) as u16,
            token: http::flag(args, "--token")
                .unwrap_or("dev-token")
                .to_string(),
            archive: http::flag(args, "--archive")
                .filter(|it| !it.is_empty())
                .map(str::to_string),
            delegate_step_ms: http::number_flag(args, "--delegate-step", 1500),
            output_step_ms: http::number_flag(args, "--output-step", 400),
            output_hold_ms: http::number_flag(args, "--output-hold", 1000),
            aliases,
            mcp_servers: !args.iter().any(|arg| arg == "--no-mcp-servers"),
        })
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Answer {
    Once,
    Always,
    Reject,
    Abort,
}

struct Session {
    id: String,
    workspace: String,
    model: String,
    log: Vec<(i64, Value)>,
    next_seq: i64,
    clients: Vec<Sink>,
    pending: Option<(String, oneshot::Sender<Answer>)>,
    aborted: bool,
    running: bool,
    queued: Option<String>,
    turns: u64,
    policy: String,
}

impl Session {
    fn new(id: String, workspace: String, model: String, policy: String) -> Session {
        Session {
            id,
            workspace,
            model,
            log: Vec::new(),
            next_seq: 0,
            clients: Vec::new(),
            pending: None,
            aborted: false,
            running: false,
            queued: None,
            turns: 0,
            policy,
        }
    }

    fn emit(&mut self, event: Value) {
        let seq = self.next_seq;
        self.next_seq += 1;
        let frame = Bytes::from(format!("id: {seq}\ndata: {event}\n\n"));
        self.log.push((seq, event));
        self.clients
            .retain(|client| client.send(Ok(frame.clone())).is_ok());
    }

    fn settle_pending(&mut self) {
        if let Some((request_id, settle)) = self.pending.take() {
            self.emit(json!({
                "type": "permission_resolved",
                "request_id": request_id,
                "resolution": "turn_ended",
            }));
            let _ = settle.send(Answer::Abort);
        }
    }

    fn described(&self) -> Value {
        json!({
            "session_id": self.id,
            "workspace": self.workspace,
            "model": self.model,
            "looping": false,
            "loop_remaining": 0,
            "loop_total": 0,
            "scheduled": false,
            "awaiting_you": self.pending.is_some(),
            "turns": self.turns,
            "policy": self.policy,
        })
    }
}

#[derive(Default)]
struct State {
    sessions: HashMap<String, Session>,
    spaces: HashMap<String, Vec<Value>>,
    links: HashMap<String, [Option<String>; 4]>,
    link_counter: u64,
}

struct Hub {
    config: Config,
    mcp: Value,
    ids: AtomicU64,
    state: Mutex<State>,
}

impl Hub {
    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().expect("the mock state is never poisoned")
    }

    fn with<R>(&self, id: &str, act: impl FnOnce(&mut Session) -> R) -> Option<R> {
        self.state().sessions.get_mut(id).map(act)
    }

    fn emit(&self, id: &str, event: Value) {
        self.with(id, |session| session.emit(event));
    }

    fn aborted(&self, id: &str) -> bool {
        self.with(id, |session| session.aborted).unwrap_or(true)
    }

    fn gen_id(&self, prefix: &str) -> String {
        let count = self.ids.fetch_add(1, Ordering::Relaxed);
        format!(
            "{prefix}_{}{}",
            http::base36(count),
            http::base36(http::now_ms())
        )
    }

    fn adopt(&self, archive: &Value) -> Option<String> {
        let described = archive.get("session").filter(|it| !it.is_null())?;
        let rows = archive.get("events")?.as_array()?;
        if archive.get("version").and_then(Value::as_f64) != Some(1.0) {
            return None;
        }
        let id = match described.get("id") {
            None | Some(Value::Null) => self.gen_id("ses"),
            other => http::text(other),
        };
        let mut session = Session::new(
            id.clone(),
            or_default(described.get("workspace"), "~"),
            or_default(described.get("model"), "qwen3-coder"),
            or_default(described.get("policy"), "leaves_workspace"),
        );
        session.log = rows
            .iter()
            .filter_map(|row| row.get("event").filter(|it| it.is_object()).cloned())
            .enumerate()
            .map(|(index, event)| (index as i64, event))
            .collect();
        session.next_seq = session.log.len() as i64;
        session.turns = session
            .log
            .iter()
            .filter(|(_, event)| event.get("type").and_then(Value::as_str) == Some("done"))
            .count() as u64;
        self.state().sessions.insert(id.clone(), session);
        Some(id)
    }
}

fn or_default(value: Option<&Value>, fallback: &str) -> String {
    match value {
        None | Some(Value::Null) => fallback.to_string(),
        other => http::text(other),
    }
}

pub async fn run(config: Config) -> Result<(), String> {
    let mcp = if config.mcp_servers {
        serde_json::from_str::<Value>(MCP_FIXTURE)
            .ok()
            .and_then(|fixture| fixture.get("listing").cloned())
            .ok_or("The mcp-servers.json fixture has no listing. Restore it from git.")?
    } else {
        json!({ "servers": [] })
    };
    let hub = Arc::new(Hub {
        mcp,
        ids: AtomicU64::new(0),
        state: Mutex::new(State::default()),
        config,
    });
    if let Some(path) = hub.config.archive.clone() {
        let archive = std::fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok());
        let Some(id) = archive.and_then(|it| hub.adopt(&it)) else {
            return Err(format!(
                "{path} is not a version 1 session archive; export one with `whelk sessions export`."
            ));
        };
        http::log(&format!("replaying {path} as session {id}"));
    }
    let addr = SocketAddr::from(([127, 0, 0, 1], hub.config.port));
    let token = hub.config.token.clone();
    let banner = move |port: u16| {
        format!("whelk mock hub on http://127.0.0.1:{port} (bearer token: \"{token}\")")
    };
    http::serve(addr, banner, move |request| route(hub.clone(), request)).await
}

fn ok() -> Reply {
    http::json(200, &json!({ "ok": true }))
}

fn not_found() -> Reply {
    http::json(404, &json!({ "error": "not found" }))
}

fn refused(status: u16, message: &str) -> Reply {
    http::json(status, &json!({ "error": message }))
}

async fn route(hub: Arc<Hub>, request: Request<Incoming>) -> Reply {
    let expected = format!("Bearer {}", hub.config.token);
    if http::header(&request, "authorization").as_deref() != Some(expected.as_str()) {
        return http::json(401, &json!({ "error": "unauthorized" }));
    }
    let method = request.method().clone();
    let path = request.uri().path().to_string();
    let parts: Vec<&str> = path.split('/').filter(|it| !it.is_empty()).collect();
    match (&method, parts.as_slice()) {
        (&Method::GET, [".well-known", "whelk", ..]) => http::json(
            200,
            &json!({ "whelk": "server", "discovery": 1, "auth": { "scheme": "bearer", "credential": "partner-grant" } }),
        ),
        (&Method::GET, ["app"]) => http::json(
            200,
            &json!({ "name": "whelk-mock-server-api", "version": "0.0.1", "protocol": PROTOCOL }),
        ),
        (&Method::GET, ["mcp", "servers"]) => http::json(200, &hub.mcp),
        (&Method::POST, ["session"]) => open_session(&hub, read(request).await),
        (&Method::POST, ["session", "import", ..]) => import(&hub, read(request).await),
        (&Method::GET, ["events", ..]) => events(&hub, &request),
        (_, ["session", id, rest @ ..]) => {
            let id = id.to_string();
            let rest: Vec<String> = rest.iter().map(|it| it.to_string()).collect();
            session_route(&hub, &method, &id, &rest, request).await
        }
        (_, ["sync", "links", rest @ ..]) => {
            let rest: Vec<String> = rest.iter().map(|it| it.to_string()).collect();
            link_route(&hub, &method, &rest, request).await
        }
        (_, ["sync", space, "segments"]) => {
            let space = space.to_string();
            segment_route(&hub, &method, &space, false, request).await
        }
        (_, ["sync", space, "segments", "batch"]) => {
            let space = space.to_string();
            segment_route(&hub, &method, &space, true, request).await
        }
        _ => not_found(),
    }
}

async fn read(request: Request<Incoming>) -> Value {
    http::body_json(request).await.unwrap_or_else(|| json!({}))
}

fn open_session(hub: &Arc<Hub>, body: Value) -> Reply {
    let named: Vec<String> = body
        .get("mcp_servers")
        .and_then(Value::as_array)
        .map(|names| names.iter().map(|name| http::text(Some(name))).collect())
        .unwrap_or_default();
    let servers = hub
        .mcp
        .get("servers")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let configured = |name: &str| {
        servers
            .iter()
            .any(|server| server.get("name").and_then(Value::as_str) == Some(name))
    };
    let unknown: Vec<String> = named
        .iter()
        .filter(|name| !configured(name))
        .map(|name| format!("`{name}`"))
        .collect();
    if !unknown.is_empty() {
        return refused(
            400,
            &format!(
                "`mcp_servers` names {}, which this server does not configure.",
                unknown.join(", ")
            ),
        );
    }
    let unready = servers.iter().find(|server| {
        let name = server
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or_default();
        named.iter().any(|it| it == name)
            && server.get("healthy").and_then(Value::as_bool) != Some(true)
    });
    if let Some(server) = unready {
        let problem = server
            .get("problem")
            .and_then(Value::as_str)
            .unwrap_or_default();
        return refused(400, &format!("`mcp_servers`: {problem}"));
    }
    let workspace = http::text(body.get("workspace")).trim().to_string();
    if workspace.is_empty() {
        return refused(400, NO_WORKSPACE);
    }
    let id = hub.gen_id("ses");
    let session = Session::new(
        id.clone(),
        workspace,
        or_default(body.get("model"), "qwen3-coder"),
        or_default(body.get("policy"), "leaves_workspace"),
    );
    hub.state().sessions.insert(id.clone(), session);
    if named.is_empty() {
        http::json(200, &json!({ "session_id": id }))
    } else {
        http::json(200, &json!({ "session_id": id, "mcp_servers": named }))
    }
}

fn import(hub: &Arc<Hub>, body: Value) -> Reply {
    let Some(archive) = body.get("archive").filter(|it| !it.is_null()) else {
        return refused(400, NOT_AN_ARCHIVE);
    };
    let Some(id) = hub.adopt(archive) else {
        return refused(400, NOT_AN_ARCHIVE);
    };
    let events = hub.with(&id, |session| session.log.len()).unwrap_or(0);
    http::json(
        200,
        &json!({
            "session_id": id,
            "events": events,
            "imported_from": http::text(archive.get("exported_from")),
        }),
    )
}

fn events(hub: &Arc<Hub>, request: &Request<Incoming>) -> Reply {
    let id = http::query_param(request, "session").unwrap_or_default();
    let cursor =
        http::header(request, "last-event-id").or_else(|| http::query_param(request, "since"));
    let (sink, reply) = http::stream(&[
        ("content-type", "text/event-stream"),
        ("cache-control", "no-cache"),
        ("connection", "keep-alive"),
    ]);
    let attached = hub.with(&id, |session| {
        let since = cursor
            .as_deref()
            .and_then(|it| it.trim().parse::<i64>().ok())
            .unwrap_or(session.next_seq - 1);
        for (seq, event) in &session.log {
            if *seq > since {
                let _ = sink.send(Ok(Bytes::from(format!("id: {seq}\ndata: {event}\n\n"))));
            }
        }
        let _ = sink.send(Ok(Bytes::from_static(b": connected\n\n")));
        session.clients.push(sink);
    });
    match attached {
        Some(()) => reply,
        None => not_found(),
    }
}

async fn session_route(
    hub: &Arc<Hub>,
    method: &Method,
    id: &str,
    rest: &[String],
    request: Request<Incoming>,
) -> Reply {
    if !hub.state().sessions.contains_key(id) {
        return not_found();
    }
    let rest: Vec<&str> = rest.iter().map(String::as_str).collect();
    match (method, rest.as_slice()) {
        (&Method::GET, []) => hub
            .with(id, |session| http::json(200, &session.described()))
            .unwrap_or_else(not_found),
        (&Method::DELETE, []) => {
            let mut state = hub.state();
            if let Some(mut session) = state.sessions.remove(id) {
                session.aborted = true;
                session.settle_pending();
            }
            http::json(200, &json!({ "torn_down": true }))
        }
        (&Method::POST, ["message", ..]) => {
            let text = http::text(read(request).await.get("text"));
            let starts = hub.with(id, |session| {
                if session.running {
                    session.queued = Some(text.clone());
                    false
                } else {
                    session.aborted = false;
                    session.running = true;
                    true
                }
            });
            match starts {
                None => not_found(),
                Some(starts) => {
                    if starts {
                        tokio::spawn(run_turns(hub.clone(), id.to_string(), text));
                    }
                    ok()
                }
            }
        }
        (&Method::POST, ["permissions", request_id, ..]) => {
            let request_id = request_id.to_string();
            let option = or_default(read(request).await.get("option_id"), "reject");
            let answer = match option.as_str() {
                "once" => Answer::Once,
                "always" | "always_kind" => Answer::Always,
                _ => Answer::Reject,
            };
            let settled = hub
                .with(id, |session| match session.pending.take() {
                    Some((pending, settle)) if pending == request_id => {
                        let _ = settle.send(answer);
                        true
                    }
                    other => {
                        session.pending = other;
                        false
                    }
                })
                .unwrap_or(false);
            if settled {
                ok()
            } else {
                refused(409, "no such pending permission")
            }
        }
        (&Method::POST, ["abort", ..]) => {
            hub.with(id, |session| {
                session.aborted = true;
                session.settle_pending();
            });
            ok()
        }
        (&Method::GET, ["diff", ..]) => http::json(
            200,
            &json!({ "diff": "diff --git a/README.md b/README.md\n+mock change\n" }),
        ),
        _ => not_found(),
    }
}

async fn run_turns(hub: Arc<Hub>, id: String, mut text: String) {
    loop {
        run_turn(&hub, &id, &text).await;
        let next = hub
            .with(&id, |session| match session.queued.take() {
                Some(next) if !session.aborted => Some(next),
                _ => {
                    session.running = false;
                    None
                }
            })
            .flatten();
        match next {
            Some(next) => text = next,
            None => return,
        }
    }
}

fn with_aliases(aliases: &[(String, String)], text: &str) -> String {
    let mut words = vec![text.to_string()];
    words.extend(
        aliases
            .iter()
            .filter(|(phrase, _)| text.contains(phrase.as_str()))
            .map(|(_, trigger)| trigger.clone()),
    );
    words.join(" ")
}

async fn pause(ms: u64) {
    tokio::time::sleep(Duration::from_millis(ms)).await;
}

async fn stream_text(hub: &Hub, id: &str, message_id: &str, text: &str) {
    let chars: Vec<char> = text.chars().collect();
    for chunk in chars.chunks(12) {
        if hub.aborted(id) {
            return;
        }
        let chunk: String = chunk.iter().collect();
        hub.emit(
            id,
            json!({ "type": "message_delta", "message_id": message_id, "channel": "text", "text": chunk }),
        );
        pause(20).await;
    }
}

async fn stream_output(hub: &Hub, id: &str, tool_call_id: &str) {
    for line in TEST_OUTPUT {
        if hub.aborted(id) {
            return;
        }
        hub.emit(
            id,
            json!({ "type": "tool_call_output", "tool_call_id": tool_call_id, "text": format!("{line}\n") }),
        );
        pause(hub.config.output_step_ms).await;
    }
}

fn finish(hub: &Hub, id: &str, message_id: &str, stop_reason: &str) {
    hub.emit(
        id,
        json!({ "type": "message_end", "message_id": message_id, "stop_reason": stop_reason }),
    );
    hub.emit(id, json!({ "type": "done" }));
}

async fn run_turn(hub: &Arc<Hub>, id: &str, sent: &str) {
    let user = with_aliases(&hub.config.aliases, sent);
    let test_run = user.contains("!test") || RUN_THE_TESTS.is_match(&user);
    let delegates = user.contains("!delegate") || IN_PARALLEL.is_match(&user);
    let command = if test_run { TEST_COMMAND } else { "uname -a" };
    let Some(model) = hub.with(id, |session| {
        session.turns += 1;
        session.model.clone()
    }) else {
        return;
    };
    let message_id = hub.gen_id("msg");
    hub.emit(id, json!({ "type": "turn_accepted", "model": model }));
    hub.emit(
        id,
        json!({ "type": "message_start", "message_id": message_id, "role": "assistant", "model": model }),
    );
    if user.contains("!error") {
        hub.emit(
            id,
            json!({ "type": "error", "code": "server", "message": "The mock hub hit a scripted error.", "message_id": message_id }),
        );
        return finish(hub, id, &message_id, "error");
    }
    let opening = if test_run {
        "On it. I will run the test suite."
    } else if delegates {
        "On it. I will split the audit in two."
    } else {
        "On it. Let me check the system."
    };
    stream_text(hub, id, &message_id, opening).await;
    if hub.aborted(id) {
        return finish(hub, id, &message_id, "cancelled");
    }
    if user.contains("!notool") {
        stream_text(hub, id, &message_id, " Nothing to run; here's your answer.").await;
        return finish(hub, id, &message_id, "natural");
    }
    if delegates {
        return run_delegate(hub, id, &message_id).await;
    }
    let tool_call_id = hub.gen_id("call");
    hub.emit(
        id,
        json!({ "type": "tool_call_start", "tool_call_id": tool_call_id, "message_id": message_id, "name": "bash" }),
    );
    hub.emit(
        id,
        json!({
            "type": "tool_call_update",
            "tool_call_id": tool_call_id,
            "arguments_fragment": json!({ "command": command }).to_string(),
        }),
    );
    let request_id = hub.gen_id("perm");
    let (settle, answer) = oneshot::channel();
    let always = if test_run { "cargo test *" } else { "uname *" };
    hub.with(id, |session| {
        session.pending = Some((request_id.clone(), settle));
        let workspace = session.workspace.clone();
        session.emit(json!({
            "type": "permission_request",
            "request_id": request_id,
            "tool_call_id": tool_call_id,
            "title": "Allow bash?",
            "detail": command,
            "kind": "bash",
            "patterns": [command],
            "always_scope": [always],
            "working_directory": workspace,
            "options": [
                { "id": "once", "label": "Allow once", "kind": "allow" },
                { "id": "always", "label": "Allow for this session", "kind": "allow_always" },
                { "id": "always_kind", "label": "Allow all bash for this session", "kind": "allow_always" },
                { "id": "reject", "label": "Reject", "kind": "deny" },
            ],
        }));
    });
    let answer = answer.await.unwrap_or(Answer::Abort);
    match answer {
        Answer::Abort => {
            hub.emit(id, json!({ "type": "tool_call_end", "tool_call_id": tool_call_id, "status": "cancelled" }));
            return finish(hub, id, &message_id, "cancelled");
        }
        Answer::Reject => {
            hub.emit(id, json!({ "type": "tool_call_end", "tool_call_id": tool_call_id, "status": "cancelled" }));
            stream_text(hub, id, &message_id, " Understood. I won't run it.").await;
        }
        Answer::Once | Answer::Always if test_run => {
            stream_output(hub, id, &tool_call_id).await;
            pause(hub.config.output_hold_ms).await;
            if hub.aborted(id) {
                return finish(hub, id, &message_id, "cancelled");
            }
            hub.emit(
                id,
                json!({
                    "type": "tool_call_end",
                    "tool_call_id": tool_call_id,
                    "status": "completed",
                    "result": TEST_OUTPUT.join("\n"),
                }),
            );
            stream_text(hub, id, &message_id, TEST_ANSWER).await;
        }
        Answer::Once | Answer::Always => {
            hub.emit(
                id,
                json!({
                    "type": "tool_call_end",
                    "tool_call_id": tool_call_id,
                    "status": "completed",
                    "result": "Darwin whelk-server.local 25.5.0 arm64",
                }),
            );
            stream_text(
                hub,
                id,
                &message_id,
                " You're on Darwin (arm64), kernel 25.5.0.",
            )
            .await;
        }
    }
    if hub.aborted(id) {
        return finish(hub, id, &message_id, "cancelled");
    }
    finish(hub, id, &message_id, "natural");
}

fn child_session(hub: &Hub, parent: &str, prompt: &str, answer: &str) -> Option<String> {
    let (workspace, model, policy) = hub.with(parent, |session| {
        (
            session.workspace.clone(),
            session.model.clone(),
            session.policy.clone(),
        )
    })?;
    let id = hub.gen_id("ses");
    let mut child = Session::new(id.clone(), workspace, model.clone(), policy);
    child.turns = 1;
    let prompt_id = hub.gen_id("msg");
    let message_id = hub.gen_id("msg");
    child.emit(json!({ "type": "message_start", "message_id": prompt_id, "role": "user" }));
    child.emit(json!({ "type": "message_delta", "message_id": prompt_id, "channel": "text", "text": prompt }));
    child.emit(json!({ "type": "message_end", "message_id": prompt_id, "stop_reason": "natural" }));
    child.emit(json!({ "type": "message_start", "message_id": message_id, "role": "assistant", "model": model }));
    child.emit(json!({ "type": "message_delta", "message_id": message_id, "channel": "text", "text": answer }));
    child
        .emit(json!({ "type": "message_end", "message_id": message_id, "stop_reason": "natural" }));
    child.emit(json!({ "type": "done" }));
    hub.state().sessions.insert(id.clone(), child);
    Some(id)
}

async fn run_delegate(hub: &Arc<Hub>, id: &str, message_id: &str) {
    let tool_call_id = hub.gen_id("call");
    hub.emit(
        id,
        json!({ "type": "tool_call_start", "tool_call_id": tool_call_id, "message_id": message_id, "name": "delegate" }),
    );
    let children: Vec<Value> = DELEGATED
        .iter()
        .map(|(prompt, _)| json!({ "prompt": prompt, "tools": ["read_file", "grep"] }))
        .collect();
    hub.emit(
        id,
        json!({
            "type": "tool_call_update",
            "tool_call_id": tool_call_id,
            "arguments_fragment": json!({ "children": children }).to_string(),
        }),
    );
    let mut started = Vec::new();
    for (prompt, answer) in DELEGATED {
        let Some(child) = child_session(hub, id, prompt, answer) else {
            return;
        };
        hub.emit(
            id,
            json!({
                "type": "child_session_start",
                "tool_call_id": tool_call_id,
                "session_id": child,
                "prompt": prompt,
                "tools": ["read_file", "grep"],
            }),
        );
        started.push((child, answer));
    }
    for (child, answer) in &started {
        pause(hub.config.delegate_step_ms).await;
        if hub.aborted(id) {
            return finish(hub, id, message_id, "cancelled");
        }
        hub.emit(
            id,
            json!({ "type": "child_session_end", "session_id": child, "status": "completed", "answer": answer }),
        );
    }
    let result: Vec<&str> = started.iter().map(|(_, answer)| *answer).collect();
    hub.emit(
        id,
        json!({ "type": "tool_call_end", "tool_call_id": tool_call_id, "status": "completed", "result": result.join("\n") }),
    );
    stream_text(hub, id, message_id, " Both audits are done.").await;
    finish(hub, id, message_id, "natural");
}

async fn link_route(
    hub: &Arc<Hub>,
    method: &Method,
    rest: &[String],
    request: Request<Incoming>,
) -> Reply {
    let rest: Vec<&str> = rest.iter().map(String::as_str).collect();
    match (method, rest.as_slice()) {
        (&Method::POST, []) => {
            let mut state = hub.state();
            let link = format!("lnk{:0>5}", http::base36(state.link_counter));
            state.link_counter += 1;
            state.links.insert(link.clone(), [None, None, None, None]);
            http::json(201, &json!({ "link": link, "expires_in": 600 }))
        }
        (&Method::DELETE, [link]) => {
            hub.state().links.remove(*link);
            http::json(202, &json!({}))
        }
        (_, [link, slot]) => {
            let Some(index) = LINK_SLOTS.iter().position(|it| it == slot) else {
                return not_found();
            };
            let link = link.to_string();
            if *method == Method::PUT {
                let data = match read(request).await.get("data") {
                    Some(Value::String(data)) => data.clone(),
                    _ => String::new(),
                };
                let mut state = hub.state();
                let Some(slots) = state.links.get_mut(&link) else {
                    return not_found();
                };
                if data.is_empty() || data.len() > 512 {
                    return refused(400, "data must be base64 of at most 512 characters");
                }
                if slots[index].is_some() {
                    return refused(409, "this step of the link is already written");
                }
                if index > 0 && slots[index - 1].is_none() {
                    return refused(409, "this step comes too early");
                }
                slots[index] = Some(data);
                return http::json(202, &json!({}));
            }
            if *method == Method::GET {
                let state = hub.state();
                return match state.links.get(&link) {
                    Some(slots) => http::json(200, &json!({ "data": slots[index] })),
                    None => not_found(),
                };
            }
            not_found()
        }
        _ => not_found(),
    }
}

fn segment(body: &Value) -> Option<(String, String, i64, String)> {
    let conversation = http::text(body.get("conversation"));
    let device = http::text(body.get("device"));
    let seq = body
        .get("seq")
        .and_then(Value::as_f64)
        .filter(|it| it.fract() == 0.0)? as i64;
    let sealed = http::text(body.get("sealed"));
    let valid = TAG.is_match(&conversation)
        && TAG.is_match(&device)
        && !sealed.is_empty()
        && sealed.len() <= 700_000;
    valid.then_some((conversation, device, seq, sealed))
}

fn store(
    store: &mut Vec<Value>,
    (conversation, device, seq, sealed): (String, String, i64, String),
) -> usize {
    let cursor = store.len();
    store.push(json!({
        "cursor": cursor,
        "conversation": conversation,
        "device": device,
        "seq": seq,
        "sealed": sealed,
    }));
    cursor
}

fn whole_number(raw: Option<String>, fallback: usize) -> Option<usize> {
    match raw {
        None => Some(fallback),
        Some(raw) if raw.is_empty() => Some(0),
        Some(raw) => raw.parse::<usize>().ok(),
    }
}

async fn segment_route(
    hub: &Arc<Hub>,
    method: &Method,
    space: &str,
    batch: bool,
    request: Request<Incoming>,
) -> Reply {
    if !TAG.is_match(space) {
        return refused(400, "space must be 64 lowercase hex characters");
    }
    match (method, batch) {
        (&Method::POST, true) => {
            let body = read(request).await;
            let rows = body
                .get("segments")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let segments: Option<Vec<_>> = rows.iter().map(segment).collect();
            let Some(segments) = segments.filter(|it| !it.is_empty() && it.len() <= 500) else {
                return refused(400, "a segment field is not valid");
            };
            let mut state = hub.state();
            let space = state.spaces.entry(space.to_string()).or_default();
            let cursors: Vec<usize> = segments.into_iter().map(|it| store(space, it)).collect();
            http::json(201, &json!({ "cursors": cursors }))
        }
        (&Method::POST, false) => {
            let Some(segment) = segment(&read(request).await) else {
                return refused(400, "a segment field is not valid");
            };
            let mut state = hub.state();
            let cursor = store(state.spaces.entry(space.to_string()).or_default(), segment);
            http::json(201, &json!({ "cursor": cursor }))
        }
        (&Method::GET, false) => {
            let Some(since) = whole_number(http::query_param(&request, "since"), 0) else {
                return refused(400, "since must be a whole number");
            };
            let Some(limit) = whole_number(http::query_param(&request, "limit"), 500) else {
                return refused(400, "limit must be a whole number");
            };
            let mut state = hub.state();
            let stored = state.spaces.entry(space.to_string()).or_default();
            let start = since.min(stored.len());
            let end = since
                .saturating_add(limit.clamp(1, 500))
                .min(stored.len())
                .max(start);
            let page = stored[start..end].to_vec();
            http::json(
                200,
                &json!({ "next": start + page.len(), "segments": page }),
            )
        }
        _ => not_found(),
    }
}
