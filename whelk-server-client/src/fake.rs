//! A Whelk Server in a thread, for the tests of every crate that talks to
//! one. `whelk-mock` is a binary, not a library a test can link, and the hub's own
//! integration fixture lives in its test tree, so before this nothing
//! exercised the terminal's arm, armed send, permission answer or probe
//! against anything but a refusal.
//!
//! It speaks enough HTTP/1.1 for `ureq` on loopback: one request per
//! connection, a JSON answer or an event stream held open for a while. Every
//! request is logged as [`Seen`], which is what a test asserts on.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// One request the fake received.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seen {
    pub method: String,
    /// The request target as sent: the path, and the query when there was one.
    pub target: String,
    pub body: String,
    pub bearer: Option<String>,
}

impl Seen {
    /// The path without its query.
    pub fn route(&self) -> &str {
        self.target.split('?').next().unwrap_or("")
    }

    pub fn query(&self, name: &str) -> Option<String> {
        let (_, query) = self.target.split_once('?')?;
        query.split('&').find_map(|pair| {
            let (key, value) = pair.split_once('=')?;
            (key == name).then(|| percent_decode(value))
        })
    }

    pub fn json(&self) -> serde_json::Value {
        serde_json::from_str(&self.body).unwrap_or(serde_json::Value::Null)
    }
}

/// What the fake answers a request with.
pub enum Answer {
    Json(u16, serde_json::Value),
    /// An event stream: the frames are written as given (`id: 1\ndata: …\n\n`
    /// and so on), then the connection is held open for `hold` and closed.
    Stream {
        frames: Vec<String>,
        hold: Duration,
    },
}

impl Answer {
    pub fn ok(value: serde_json::Value) -> Self {
        Answer::Json(200, value)
    }

    /// One frame per event, numbered from `first_id`, held open afterwards
    /// so the client's tail does not read a closed stream as a failure.
    pub fn events(events: &[serde_json::Value], first_id: i64, hold: Duration) -> Self {
        Answer::Stream {
            frames: events
                .iter()
                .enumerate()
                .map(|(index, event)| format!("id: {}\ndata: {event}\n\n", first_id + index as i64))
                .collect(),
            hold,
        }
    }
}

pub const OPERATOR_TOKEN: &str = "operator";

fn manager_json() -> serde_json::Value {
    serde_json::json!({
        "root": "/srv/models",
        "models": [
            {
                "repo": "acme/coder-7b",
                "commit": "0123456789abcdef0123",
                "license": "apache-2.0",
                "files": [{ "path": "a.gguf", "size": 4_000_000_000u64, "sha256": "ab12" }],
                "pulled_at": 1,
            },
            {
                "repo": "acme/chat-3b",
                "commit": "fedcba9876543210fedc",
                "files": [{ "path": "b.gguf", "size": 500_000_000u64 }],
                "pulled_at": 2,
            },
        ],
        "pulls": [{
            "repo": "acme/big-70b",
            "revision": "main",
            "state": "running",
            "bytes_done": 2_000_000_000u64,
            "bytes_total": 8_000_000_000u64,
        }],
        "host": { "state": "ready", "model": "acme/coder-7b" },
        "certified": {},
    })
}

fn operator_only_status(seen: &Seen, status: u16, value: serde_json::Value) -> Answer {
    if seen.bearer.as_deref() == Some(OPERATOR_TOKEN) {
        Answer::Json(status, value)
    } else {
        Answer::Json(
            401,
            serde_json::json!({ "error": "the operator token is required" }),
        )
    }
}

fn operator_only(seen: &Seen, value: serde_json::Value) -> Answer {
    operator_only_status(seen, 200, value)
}

pub type SyncSpaces = Arc<Mutex<std::collections::HashMap<String, Vec<serde_json::Value>>>>;

fn stored_segment(cursor: usize, posted: &serde_json::Value) -> serde_json::Value {
    serde_json::json!({
        "cursor": cursor,
        "conversation": posted["conversation"],
        "device": posted["device"],
        "seq": posted["seq"],
        "sealed": posted["sealed"],
    })
}

pub struct FakeHub {
    base_url: String,
    seen: Arc<Mutex<Vec<Seen>>>,
}

impl FakeHub {
    /// Binds a loopback port and answers every request through `handler`,
    /// each on its own thread. The listener lives as long as the process.
    pub fn start(handler: impl Fn(&Seen) -> Answer + Send + Sync + 'static) -> FakeHub {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a loopback port for the fake hub");
        let address = listener.local_addr().expect("the bound address");
        let seen = Arc::new(Mutex::new(Vec::new()));
        let handler: Arc<dyn Fn(&Seen) -> Answer + Send + Sync> = Arc::new(handler);
        let log = Arc::clone(&seen);
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else {
                    continue;
                };
                let (handler, log) = (Arc::clone(&handler), Arc::clone(&log));
                std::thread::spawn(move || serve(stream, handler.as_ref(), &log));
            }
        });
        FakeHub {
            base_url: format!("http://{address}"),
            seen,
        }
    }

    /// A Whelk Server that declares the protocol, serves `models`, mints
    /// `ses_1` for any session, takes turns, answers and mentions, and
    /// streams `events` once from the start of the session. A stream asked
    /// for from a later cursor carries nothing and stays open.
    pub fn whelk_server(models: &[&str], events: Vec<serde_json::Value>) -> FakeHub {
        let models: Vec<String> = models.iter().map(|it| it.to_string()).collect();
        Self::start(move |seen| match (seen.method.as_str(), seen.route()) {
            ("GET", "/app") => Answer::ok(serde_json::json!({
                "protocol": crate::PROTOCOL,
                "name": "fake hub",
                "version": "2026.10.14",
                "channel": "live",
                "model_ready": true,
                "model": "acme/coder-7b",
                "disk": {
                    "models_bytes": 4_500_000_000u64,
                    "free_bytes": 120_000_000_000u64,
                    "budget_bytes": 200_000_000_000u64,
                },
            })),
            ("GET", "/healthz") => Answer::ok(serde_json::json!({ "status": "ok" })),
            ("GET", "/admin/models") => operator_only(seen, manager_json()),
            ("GET", "/admin/update") => operator_only(
                seen,
                serde_json::json!({
                    "current": "2026.10.14",
                    "latest": "2026.11.0",
                    "available": true,
                    "channel": "live",
                    "auto_update": false,
                }),
            ),
            ("POST", "/admin/models/pull") => {
                operator_only_status(seen, 202, serde_json::json!({ "job": "j1" }))
            }
            ("DELETE", route) if route.starts_with("/admin/models/") => {
                operator_only(seen, manager_json())
            }
            ("POST", "/admin/settings") => operator_only(
                seen,
                serde_json::json!({ "restart_required": true, "settings": {} }),
            ),
            ("GET", "/admin/connectors/memory/entries") => operator_only(
                seen,
                serde_json::json!({
                    "entries": [
                        { "id": 2, "text": "a derived fact", "tags": [], "parent_id": 1, "created_at": 1_760_000_100 },
                        { "id": 1, "text": "a root fact", "tags": ["note"], "created_at": 1_760_000_000 },
                    ],
                }),
            ),
            ("DELETE", route) if route.starts_with("/admin/connectors/memory/entries/") => {
                operator_only(seen, serde_json::json!({ "removed": [1, 2] }))
            }
            ("GET", "/admin/connectors/style-profile") => operator_only(
                seen,
                serde_json::json!({
                    "enabled": true,
                    "profile": "Warm and brief. Opens with Hi, signs off Dunc.",
                    "built_at": "2026-11-04T00:00:00Z",
                    "sample_size": 40,
                    "edited": false,
                }),
            ),
            ("POST", "/admin/connectors/style-profile/rebuild") => {
                operator_only(seen, serde_json::json!({ "built": 40 }))
            }
            ("POST", "/admin/connectors/style-profile") => operator_only(
                seen,
                serde_json::json!({
                    "profile": "Edited guidance.",
                    "built_at": "2026-11-04T01:00:00Z",
                    "sample_size": 40,
                    "edited": true,
                }),
            ),
            ("DELETE", "/admin/connectors/style-profile") => {
                operator_only(seen, serde_json::json!({ "deleted": true }))
            }
            ("GET", "/admin/connectors") => operator_only(
                seen,
                serde_json::json!({ "connectors": [], "node_present": true }),
            ),
            ("GET", "/connectors/brought") => Answer::ok(serde_json::json!({ "plugins": [] })),
            ("GET", "/plugins/catalog") => Answer::ok(serde_json::json!({ "plugins": [] })),
            ("GET", "/v1/models") => Answer::ok(serde_json::json!({
                "data": models
                    .iter()
                    .map(|id| serde_json::json!({ "id": id, "object": "model" }))
                    .collect::<Vec<_>>(),
            })),
            ("POST", "/session") => Answer::ok(serde_json::json!({ "session_id": "ses_1" })),
            ("GET", "/mcp/servers") => Answer::ok(serde_json::json!({
                "servers": [
                    { "name": "scriptorium", "healthy": true },
                    { "name": "notes", "healthy": false, "problem": "the bearer variable NOTES_TOKEN is not set on the server" },
                ],
            })),
            ("GET", "/events") => {
                let since = seen
                    .query("since")
                    .and_then(|it| it.parse::<i64>().ok())
                    .unwrap_or(-1);
                if since < 0 {
                    Answer::events(&events, 1, HOLD)
                } else {
                    Answer::Stream {
                        frames: vec![": keepalive\n\n".to_string()],
                        hold: HOLD,
                    }
                }
            }
            ("POST", route) if route.starts_with("/session/") && route.ends_with("/message") => {
                Answer::ok(serde_json::json!({ "ok": true, "images_withheld": false }))
            }
            ("POST", route) if route.starts_with("/session/") && route.ends_with("/model") => {
                Answer::ok(serde_json::json!({ "ok": true }))
            }
            ("POST", route)
                if route.starts_with("/session/") && route.contains("/permissions/") =>
            {
                Answer::ok(serde_json::json!({}))
            }
            ("POST", route) if route.starts_with("/session/") && route.ends_with("/mentions") => {
                let mention = seen.json()["mention"].as_str().unwrap_or("").to_string();
                Answer::ok(serde_json::json!({
                    "message_id": "",
                    "mention": mention,
                    "text": format!("contents of {mention}"),
                    "files": [],
                }))
            }
            _ => Answer::Json(
                404,
                serde_json::json!({ "error": format!("the fake hub has no {}", seen.route()) }),
            ),
        })
    }

    pub fn sync_relay(batch_route: bool) -> (FakeHub, SyncSpaces) {
        let spaces = SyncSpaces::default();
        let held = Arc::clone(&spaces);
        let hub = Self::start(move |seen| {
            let route = seen.route().to_string();
            let parts: Vec<&str> = route.trim_matches('/').split('/').collect();
            let mut spaces = held.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            match (seen.method.as_str(), parts.as_slice()) {
                ("POST", ["sync", space, "segments"]) => {
                    let list = spaces.entry(space.to_string()).or_default();
                    let cursor = list.len();
                    list.push(stored_segment(cursor, &seen.json()));
                    Answer::Json(201, serde_json::json!({ "cursor": cursor }))
                }
                ("POST", ["sync", space, "segments", "batch"]) if batch_route => {
                    let list = spaces.entry(space.to_string()).or_default();
                    let posted = seen.json()["segments"]
                        .as_array()
                        .cloned()
                        .unwrap_or_default();
                    let cursors: Vec<usize> = posted
                        .iter()
                        .map(|segment| {
                            list.push(stored_segment(list.len(), segment));
                            list.len() - 1
                        })
                        .collect();
                    Answer::Json(201, serde_json::json!({ "cursors": cursors }))
                }
                ("GET", ["sync", space, "segments"]) => {
                    let number = |name: &str, default: usize| {
                        seen.query(name)
                            .and_then(|it| it.parse::<usize>().ok())
                            .unwrap_or(default)
                    };
                    let since = number("since", 0);
                    let limit = number("limit", 500).clamp(1, 500);
                    let list = spaces.get(*space).cloned().unwrap_or_default();
                    let page: Vec<serde_json::Value> =
                        list.iter().skip(since).take(limit).cloned().collect();
                    let next = since.min(list.len()) + page.len();
                    Answer::ok(serde_json::json!({ "segments": page, "next": next }))
                }
                _ => Answer::Json(404, serde_json::json!({ "error": "no such sync route" })),
            }
        });
        (hub, spaces)
    }

    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    pub fn seen(&self) -> Vec<Seen> {
        self.seen
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    /// The first request `matches`, waiting up to `timeout` for it.
    pub fn wait_for(&self, timeout: Duration, matches: impl Fn(&Seen) -> bool) -> Option<Seen> {
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(hit) = self.seen().into_iter().find(&matches) {
                return Some(hit);
            }
            if Instant::now() >= deadline {
                return None;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

/// How long a stream stays open after its frames: past any test, short of
/// the client's 45 s silence cut.
const HOLD: Duration = Duration::from_secs(20);

fn serve(mut stream: TcpStream, handler: &dyn Fn(&Seen) -> Answer, log: &Mutex<Vec<Seen>>) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let Ok(reading) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(reading);
    let mut line = String::new();
    if reader.read_line(&mut line).is_err() || line.trim().is_empty() {
        return;
    }
    let mut words = line.split_whitespace();
    let method = words.next().unwrap_or("").to_string();
    let target = words.next().unwrap_or("").to_string();

    let mut content_length = 0usize;
    let mut chunked = false;
    let mut bearer = None;
    loop {
        line.clear();
        if reader.read_line(&mut line).is_err() {
            return;
        }
        let header = line.trim_end();
        if header.is_empty() {
            break;
        }
        let Some((name, value)) = header.split_once(':') else {
            continue;
        };
        let value = value.trim();
        match name.trim().to_ascii_lowercase().as_str() {
            "content-length" => content_length = value.parse().unwrap_or(0),
            "transfer-encoding" => chunked = value.eq_ignore_ascii_case("chunked"),
            "authorization" => bearer = value.strip_prefix("Bearer ").map(str::to_string),
            _ => {}
        }
    }
    let body = if chunked {
        read_chunked(&mut reader)
    } else {
        let mut bytes = vec![0u8; content_length];
        if content_length > 0 && reader.read_exact(&mut bytes).is_err() {
            return;
        }
        String::from_utf8_lossy(&bytes).into_owned()
    };

    let seen = Seen {
        method,
        target,
        body,
        bearer,
    };
    log.lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .push(seen.clone());

    match handler(&seen) {
        Answer::Json(status, value) => {
            let body = value.to_string();
            let _ = write!(
                stream,
                "HTTP/1.1 {status} {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                reason(status),
                body.len()
            );
        }
        Answer::Stream { frames, hold } => {
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nConnection: close\r\n\r\n"
            );
            for frame in frames {
                let _ = stream.write_all(frame.as_bytes());
            }
            let _ = stream.flush();
            std::thread::sleep(hold);
        }
    }
    let _ = stream.flush();
    let _ = stream.shutdown(std::net::Shutdown::Both);
}

fn read_chunked(reader: &mut BufReader<TcpStream>) -> String {
    let mut body = Vec::new();
    let mut line = String::new();
    loop {
        line.clear();
        if reader.read_line(&mut line).is_err() {
            break;
        }
        let size =
            usize::from_str_radix(line.trim().split(';').next().unwrap_or("0"), 16).unwrap_or(0);
        if size == 0 {
            break;
        }
        let mut chunk = vec![0u8; size + 2];
        if reader.read_exact(&mut chunk).is_err() {
            break;
        }
        body.extend_from_slice(&chunk[..size]);
    }
    String::from_utf8_lossy(&body).into_owned()
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        201 => "Created",
        204 => "No Content",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        409 => "Conflict",
        410 => "Gone",
        429 => "Too Many Requests",
        500 => "Internal Server Error",
        503 => "Service Unavailable",
        _ => "Answered",
    }
}

fn percent_decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            if let Ok(byte) = u8::from_str_radix(&value[index + 1..index + 3], 16) {
                out.push(byte);
                index += 3;
                continue;
            }
        }
        out.push(if bytes[index] == b'+' {
            b' '
        } else {
            bytes[index]
        });
        index += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn read_request(socket: &mut TcpStream) -> String {
    let _ = socket.set_read_timeout(Some(std::time::Duration::from_secs(5)));
    let mut request = Vec::new();
    let mut scratch = [0u8; 512];
    loop {
        let read = socket.read(&mut scratch).unwrap_or(0);
        if read == 0 {
            break;
        }
        request.extend_from_slice(&scratch[..read]);
        let text = String::from_utf8_lossy(&request).to_string();
        let Some(head_end) = text.find("\r\n\r\n") else {
            continue;
        };
        let wanted: usize = text[..head_end]
            .lines()
            .find_map(|line| {
                let (name, value) = line.split_once(':')?;
                name.eq_ignore_ascii_case("content-length")
                    .then(|| value.trim().parse().ok())?
            })
            .unwrap_or(0);
        if request.len() >= head_end + 4 + wanted {
            return text;
        }
    }
    String::from_utf8_lossy(&request).to_string()
}

pub fn chat_cut_mid_reply(
    head: &'static str,
    rest: &'static str,
) -> (String, std::sync::mpsc::Receiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
    let base = format!("http://{}", listener.local_addr().expect("an address"));
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let Ok((mut socket, _)) = listener.accept() else {
            return;
        };
        let _ = sender.send(read_request(&mut socket));
        let _ = socket.write_all(
            format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nX-Whelk-Resumable: 1\r\nContent-Length: {}\r\n\r\n{head}",
                head.len() + rest.len()
            )
            .as_bytes(),
        );
        let _ = socket.flush();
        drop(socket);
        let Ok((mut socket, _)) = listener.accept() else {
            return;
        };
        let _ = sender.send(read_request(&mut socket));
        let _ = socket.write_all(
            format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{rest}",
                rest.len()
            )
            .as_bytes(),
        );
    });
    (base, receiver)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fake_answers_json_and_logs_what_it_saw() {
        let hub = FakeHub::whelk_server(&["qwen3"], Vec::new());
        assert!(crate::is_whelk_server(hub.base_url(), None));
        let models = crate::served_models(hub.base_url(), Some("tok")).expect("served");
        assert_eq!(models.len(), 1);
        assert_eq!(models[0].id, "qwen3");
        let seen = hub.seen();
        assert_eq!(seen[0].route(), "/app");
        assert_eq!(seen[1].route(), "/v1/models");
        assert_eq!(seen[1].bearer.as_deref(), Some("tok"));
    }

    #[test]
    fn a_session_is_minted_and_a_turn_is_taken() {
        let hub = FakeHub::whelk_server(&["qwen3"], Vec::new());
        let id = crate::create_session(
            hub.base_url(),
            None,
            None,
            "/srv/work",
            "qwen3",
            None,
            None,
            "session",
        )
        .expect("minted");
        assert_eq!(id, "ses_1");
        let picture = "data:image/png;base64,AAAA".to_string();
        let sent = crate::send_turn(hub.base_url(), None, None, &id, "hello", &[picture], None);
        assert!(!sent.expect("taken").images_withheld);
        let turn = hub
            .wait_for(Duration::from_secs(2), |seen| {
                seen.route().ends_with("/message")
            })
            .expect("the turn reached the fake");
        assert_eq!(turn.json()["text"], "hello");
        assert_eq!(turn.json()["images"][0], "data:image/png;base64,AAAA");
        crate::set_session_model(hub.base_url(), None, None, &id, "qwen3-vl").expect("changed");
        let changed = hub
            .wait_for(Duration::from_secs(2), |seen| {
                seen.route().ends_with("/model")
            })
            .expect("the change reached the fake");
        assert_eq!(changed.json()["model"], "qwen3-vl");
        let minted = hub
            .seen()
            .into_iter()
            .find(|it| it.route() == "/session")
            .expect("minted");
        assert_eq!(minted.json()["workspace"], "/srv/work");
        assert!(
            minted.json().get("mcp_servers").is_none(),
            "a session that names no MCP server sends no key, so the dsh path still takes it"
        );
    }

    #[test]
    fn named_mcp_servers_are_listed_and_the_picked_names_reach_the_session() {
        let hub = FakeHub::whelk_server(&["qwen3"], Vec::new());
        let servers = crate::mcp_servers(hub.base_url(), Some("tok"), None).expect("listed");
        assert_eq!(
            servers,
            vec![
                crate::NamedMcpServer {
                    name: "scriptorium".into(),
                    healthy: true,
                    problem: None,
                },
                crate::NamedMcpServer {
                    name: "notes".into(),
                    healthy: false,
                    problem: Some(
                        "the bearer variable NOTES_TOKEN is not set on the server".into()
                    ),
                },
            ]
        );
        let picked = vec!["scriptorium".to_string()];
        let id = crate::create_session_naming(
            hub.base_url(),
            Some("tok"),
            None,
            &crate::SessionAsk {
                workspace: "/srv/work",
                model: "qwen3",
                mcp_servers: &picked,
                ..Default::default()
            },
            "session",
        )
        .expect("minted");
        assert_eq!(id, "ses_1");
        let minted = hub
            .seen()
            .into_iter()
            .find(|it| it.route() == "/session")
            .expect("minted");
        assert_eq!(
            minted.json()["mcp_servers"],
            serde_json::json!(["scriptorium"])
        );
    }

    #[test]
    fn an_unreadable_server_list_is_an_error_not_an_empty_list() {
        assert_eq!(
            whelk_core::hub_wire::hub_mcp_servers(
                serde_json::json!({ "servers": [{ "healthy": true }] }).to_string()
            ),
            None
        );
        assert_eq!(
            whelk_core::hub_wire::hub_mcp_servers(serde_json::json!({}).to_string()),
            None
        );
    }

    #[test]
    fn the_stream_carries_the_events_once_with_their_ids() {
        let hub = FakeHub::whelk_server(
            &["qwen3"],
            vec![serde_json::json!({ "type": "turn_accepted", "model": "qwen3" })],
        );
        let (sender, receiver) = std::sync::mpsc::channel();
        let base = hub.base_url().to_string();
        std::thread::spawn(move || {
            crate::subscribe(&base, None, None, "ses_1", Some(-1), sender);
        });
        let opened = receiver
            .recv_timeout(Duration::from_secs(2))
            .expect("an update");
        assert!(
            matches!(opened, crate::HubUpdate::Opened),
            "an accepted stream says so before its first frame"
        );
        let first = receiver
            .recv_timeout(Duration::from_secs(2))
            .expect("an update");
        match first {
            crate::HubUpdate::Opened => panic!("opened twice"),
            crate::HubUpdate::Events(events) => {
                assert_eq!(events.len(), 1);
                assert_eq!(events[0].1, Some(1), "the id line is the cursor");
                assert!(events[0].0.contains("turn_accepted"));
            }
            crate::HubUpdate::Ended(end) => panic!("ended first: {end:?}"),
        }
    }

    #[test]
    fn a_query_is_read_back_decoded() {
        let seen = Seen {
            method: "GET".into(),
            target: "/events?session=ses%201&since=-1".into(),
            body: String::new(),
            bearer: None,
        };
        assert_eq!(seen.route(), "/events");
        assert_eq!(seen.query("session").as_deref(), Some("ses 1"));
        assert_eq!(seen.query("since").as_deref(), Some("-1"));
        assert_eq!(seen.query("missing"), None);
    }
}
