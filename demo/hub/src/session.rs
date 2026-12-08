use std::cell::RefCell;
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;

use futures_channel::mpsc::{unbounded, UnboundedSender};
use futures_channel::oneshot;
use serde_json::{json, Value};
use whelk_demo_completions::MODEL_ID;

use crate::{json_reply, not_found, Body, Incoming, Reply};

const CHUNK_DELAY_MS: u64 = 20;
const CHUNK_CHARS: usize = 12;
const WORKSPACE: &str = "~/demo";

pub const OPENING: &str =
    "This is the Whelk Work demo. The agent surface here is real. The work is scripted, and no machine sits behind this session.";
pub const AFTER_ALLOWED: &str =
    " That listing came from the script, not from a machine. Against your own Whelk Server, the step runs on your hardware and the record of it stays yours.";
pub const AFTER_REJECTED: &str =
    " The tool did not run. Against a real server, a denied permission stops the step exactly like this.";
pub const LISTING: &str = "connectors.md\nparity.md\nrecord.md\nstreaming.md";

pub type Task = Pin<Box<dyn Future<Output = ()>>>;

pub trait Runtime {
    fn spawn(&self, task: Task);
    fn sleep(&self, millis: u64) -> Task;
    fn random_hex(&self, bytes: usize) -> String;
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Answer {
    Once,
    Always,
    Reject,
    Abort,
}

struct Pending {
    request_id: String,
    settle: Option<oneshot::Sender<Answer>>,
}

impl Pending {
    fn settle(&mut self, answer: Answer) {
        if let Some(settle) = self.settle.take() {
            let _ = settle.send(answer);
        }
    }
}

#[derive(Default)]
struct State {
    log: Vec<(u64, String)>,
    next_seq: u64,
    clients: Vec<UnboundedSender<String>>,
    pending: Option<Pending>,
    aborted: bool,
    running: bool,
    queued: bool,
    turns: u64,
    id_counter: u64,
}

pub struct SessionCore {
    runtime: Rc<dyn Runtime>,
    state: RefCell<State>,
}

impl SessionCore {
    pub fn new(runtime: Rc<dyn Runtime>) -> Rc<Self> {
        Rc::new(Self {
            runtime,
            state: RefCell::default(),
        })
    }

    pub fn handle(self: &Rc<Self>, request: &Incoming<'_>) -> Reply {
        let parts = request.parts();
        let method = request.method;
        if method == "GET" && parts.first() == Some(&"events") {
            return self.events(request);
        }
        match (method, parts.get(2).copied(), parts.get(3).copied()) {
            ("GET", None, _) => json_reply(200, self.summary(parts.get(1).copied().unwrap_or(""))),
            ("DELETE", None, _) => {
                self.abort();
                json_reply(200, json!({"torn_down": true}))
            }
            ("POST", Some("message"), _) => {
                self.message();
                json_reply(200, json!({"ok": true}))
            }
            ("POST", Some("permissions"), Some(request_id)) => {
                self.answer(request_id, &request.json_body())
            }
            ("POST", Some("abort"), _) => {
                self.abort();
                json_reply(200, json!({"ok": true}))
            }
            ("GET", Some("diff"), _) => json_reply(200, json!({"diff": ""})),
            _ => not_found(),
        }
    }

    fn summary(&self, session_id: &str) -> Value {
        let state = self.state.borrow();
        json!({
            "session_id": session_id,
            "workspace": WORKSPACE,
            "model": MODEL_ID,
            "looping": false,
            "loop_remaining": 0,
            "loop_total": 0,
            "scheduled": false,
            "awaiting_you": state.pending.is_some(),
            "turns": state.turns,
            "policy": "writes",
        })
    }

    fn events(&self, request: &Incoming<'_>) -> Reply {
        let cursor = request.last_event_id.or_else(|| request.param("since"));
        let mut state = self.state.borrow_mut();
        let fallback = state.next_seq as f64 - 1.0;
        let since = cursor
            .map(js_number)
            .filter(|since| since.is_finite())
            .unwrap_or(fallback);
        let (sender, receiver) = unbounded();
        for (seq, event) in &state.log {
            if *seq as f64 > since {
                let _ = sender.unbounded_send(frame(*seq, event));
            }
        }
        let _ = sender.unbounded_send(": connected\n\n".to_string());
        state.clients.push(sender);
        Reply {
            status: 200,
            headers: vec![
                ("content-type", "text/event-stream"),
                ("cache-control", "no-cache"),
                ("connection", "keep-alive"),
            ],
            body: Body::Events(receiver),
        }
    }

    fn abort(&self) {
        let mut state = self.state.borrow_mut();
        state.aborted = true;
        if let Some(pending) = state.pending.as_mut() {
            pending.settle(Answer::Abort);
        }
    }

    fn message(self: &Rc<Self>) {
        let mut state = self.state.borrow_mut();
        if state.running {
            state.queued = true;
            return;
        }
        state.aborted = false;
        state.running = true;
        drop(state);
        let core = Rc::clone(self);
        self.runtime
            .spawn(Box::pin(async move { core.drive().await }));
    }

    fn answer(&self, request_id: &str, body: &Value) -> Reply {
        let option = match body.get("option_id") {
            None | Some(Value::Null) => "reject".to_string(),
            Some(value) => js_string(value),
        };
        let mut state = self.state.borrow_mut();
        match state.pending.as_mut() {
            Some(pending) if pending.request_id == request_id => {
                pending.settle(match option.as_str() {
                    "once" => Answer::Once,
                    "always" => Answer::Always,
                    _ => Answer::Reject,
                });
                json_reply(200, json!({"ok": true}))
            }
            _ => json_reply(409, json!({"error": "no such pending permission"})),
        }
    }

    async fn drive(self: Rc<Self>) {
        loop {
            self.run_turn().await;
            let mut state = self.state.borrow_mut();
            if state.queued && !state.aborted {
                state.queued = false;
                continue;
            }
            state.queued = false;
            state.running = false;
            return;
        }
    }

    fn aborted(&self) -> bool {
        self.state.borrow().aborted
    }

    fn gen_id(&self, prefix: &str) -> String {
        let counter = {
            let mut state = self.state.borrow_mut();
            let counter = state.id_counter;
            state.id_counter += 1;
            counter
        };
        format!("{prefix}_{}{}", base36(counter), self.runtime.random_hex(4))
    }

    fn emit(&self, event: Value) {
        let mut state = self.state.borrow_mut();
        let seq = state.next_seq;
        state.next_seq += 1;
        let text = event.to_string();
        let framed = frame(seq, &text);
        state.log.push((seq, text));
        state
            .clients
            .retain(|client| client.unbounded_send(framed.clone()).is_ok());
    }

    async fn stream_text(&self, message_id: &str, text: &str) {
        let chars: Vec<char> = text.chars().collect();
        for chunk in chars.chunks(CHUNK_CHARS) {
            if self.aborted() {
                return;
            }
            self.emit(json!({
                "type": "message_delta",
                "message_id": message_id,
                "channel": "text",
                "text": chunk.iter().collect::<String>(),
            }));
            self.runtime.sleep(CHUNK_DELAY_MS).await;
        }
    }

    fn finish_aborted(&self, message_id: &str) {
        self.emit(
            json!({"type": "message_end", "message_id": message_id, "stop_reason": "cancelled"}),
        );
        self.emit(json!({"type": "done"}));
    }

    async fn run_turn(&self) {
        self.state.borrow_mut().turns += 1;
        let message_id = self.gen_id("msg");
        self.emit(json!({"type": "turn_accepted", "model": MODEL_ID}));
        self.emit(json!({
            "type": "message_start",
            "message_id": message_id,
            "role": "assistant",
            "model": MODEL_ID,
        }));

        self.stream_text(&message_id, OPENING).await;
        if self.aborted() {
            return self.finish_aborted(&message_id);
        }

        let tool_call_id = self.gen_id("call");
        self.emit(json!({
            "type": "tool_call_start",
            "tool_call_id": tool_call_id,
            "message_id": message_id,
            "name": "bash",
        }));
        self.emit(json!({
            "type": "tool_call_update",
            "tool_call_id": tool_call_id,
            "arguments_fragment": "{\"command\":\"ls docs/\"}",
        }));

        let request_id = self.gen_id("perm");
        let (settle, settled) = oneshot::channel();
        self.state.borrow_mut().pending = Some(Pending {
            request_id: request_id.clone(),
            settle: Some(settle),
        });
        self.emit(json!({
            "type": "permission_request",
            "request_id": request_id,
            "tool_call_id": tool_call_id,
            "title": "Allow bash?",
            "detail": "ls docs/",
            "kind": "bash",
            "patterns": ["ls docs/"],
            "always_scope": ["ls *"],
            "working_directory": WORKSPACE,
            "options": [
                {"id": "once", "label": "Allow once", "kind": "allow"},
                {"id": "always", "label": "Allow for this session", "kind": "allow_always"},
                {"id": "reject", "label": "Reject", "kind": "deny"},
            ],
        }));
        let answer = settled.await.unwrap_or(Answer::Abort);
        self.state.borrow_mut().pending = None;

        match answer {
            Answer::Abort => {
                self.emit(json!({
                    "type": "permission_resolved",
                    "request_id": request_id,
                    "resolution": "turn_ended",
                }));
                self.emit(json!({"type": "tool_call_end", "tool_call_id": tool_call_id, "status": "cancelled"}));
                return self.finish_aborted(&message_id);
            }
            Answer::Reject => {
                self.emit(json!({"type": "tool_call_end", "tool_call_id": tool_call_id, "status": "cancelled"}));
                self.stream_text(&message_id, AFTER_REJECTED).await;
            }
            Answer::Once | Answer::Always => {
                self.emit(json!({
                    "type": "tool_call_end",
                    "tool_call_id": tool_call_id,
                    "status": "completed",
                    "result": LISTING,
                }));
                self.stream_text(&message_id, AFTER_ALLOWED).await;
            }
        }
        if self.aborted() {
            return self.finish_aborted(&message_id);
        }
        self.emit(
            json!({"type": "message_end", "message_id": message_id, "stop_reason": "natural"}),
        );
        self.emit(json!({"type": "done"}));
    }
}

fn frame(seq: u64, event: &str) -> String {
    format!("id: {seq}\ndata: {event}\n\n")
}

fn base36(mut value: u64) -> String {
    const DIGITS: &[u8; 36] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    let mut out = Vec::new();
    loop {
        out.push(DIGITS[(value % 36) as usize]);
        value /= 36;
        if value == 0 {
            break;
        }
    }
    out.reverse();
    String::from_utf8(out).expect("base36 digits are ASCII")
}

pub fn js_number(text: &str) -> f64 {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return 0.0;
    }
    let radix = |prefix: [&str; 2], base: u32| {
        prefix
            .iter()
            .find_map(|p| trimmed.strip_prefix(p))
            .map(|digits| u64::from_str_radix(digits, base).map_or(f64::NAN, |n| n as f64))
    };
    if let Some(value) = radix(["0x", "0X"], 16)
        .or_else(|| radix(["0o", "0O"], 8))
        .or_else(|| radix(["0b", "0B"], 2))
    {
        return value;
    }
    match trimmed {
        "Infinity" | "+Infinity" => f64::INFINITY,
        "-Infinity" => f64::NEG_INFINITY,
        _ if trimmed
            .chars()
            .all(|c| c.is_ascii_digit() || "+-.eE".contains(c)) =>
        {
            trimmed.parse().unwrap_or(f64::NAN)
        }
        _ => f64::NAN,
    }
}

fn js_string(value: &Value) -> String {
    match value {
        Value::Null => "null".to_string(),
        Value::String(text) => text.clone(),
        Value::Bool(flag) => flag.to_string(),
        Value::Number(number) => number.to_string(),
        Value::Array(items) => items
            .iter()
            .map(|item| match item {
                Value::Null => String::new(),
                other => js_string(other),
            })
            .collect::<Vec<_>>()
            .join(","),
        Value::Object(_) => "[object Object]".to_string(),
    }
}
