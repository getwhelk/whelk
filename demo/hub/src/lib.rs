use futures_channel::mpsc::UnboundedReceiver;
use serde_json::{json, Value};
use whelk_demo_completions::{non_stream_body, stream_frames, truthy, Frame, MODEL_ID};

mod session;

#[cfg(target_arch = "wasm32")]
mod edge;

pub use session::{Runtime, SessionCore};

pub const PROTOCOL: u64 = 1;
pub const TOKEN: &str = "demo";
pub const RATE_LIMITED: &str =
    "Too many requests from this address. Wait 10 seconds and try again.";
const SESSION_PREFIX: &str = "ses_demo_";

pub enum Body {
    Text(String),
    Frames(Vec<Frame>),
    Events(UnboundedReceiver<String>),
}

pub struct Reply {
    pub status: u16,
    pub headers: Vec<(&'static str, &'static str)>,
    pub body: Body,
}

pub enum Decision {
    Reply(Reply),
    Forward(String),
}

#[allow(async_fn_in_trait)]
pub trait Limiter {
    async fn allows(&self, key: &str) -> Result<bool, String>;
}

pub struct Incoming<'a> {
    pub method: &'a str,
    pub path: &'a str,
    pub query: Vec<(String, String)>,
    pub authorization: Option<&'a str>,
    pub last_event_id: Option<&'a str>,
    pub client_ip: Option<&'a str>,
    pub body: &'a [u8],
}

impl Incoming<'_> {
    pub fn parts(&self) -> Vec<&str> {
        self.path
            .split('/')
            .filter(|part| !part.is_empty())
            .collect()
    }

    pub fn param(&self, name: &str) -> Option<&str> {
        self.query
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    pub fn json_body(&self) -> Value {
        serde_json::from_slice(self.body).unwrap_or_else(|_| json!({}))
    }
}

pub async fn serve(
    request: &Incoming<'_>,
    limiter: Option<&impl Limiter>,
    new_session_suffix: impl FnOnce() -> String,
    now: u64,
) -> Result<Decision, String> {
    if let Some(limiter) = limiter {
        if !limiter
            .allows(request.client_ip.unwrap_or("unknown"))
            .await?
        {
            return Ok(Decision::Reply(reply(
                429,
                json!({"error": RATE_LIMITED}),
                &[("Retry-After", "10")],
            )));
        }
    }
    Ok(route(request, new_session_suffix, now))
}

fn route(
    request: &Incoming<'_>,
    new_session_suffix: impl FnOnce() -> String,
    now: u64,
) -> Decision {
    let parts = request.parts();
    if request.authorization != Some(&format!("Bearer {TOKEN}")) {
        return Decision::Reply(json_reply(401, json!({"error": "unauthorized"})));
    }
    let answer = match (request.method, parts.as_slice()) {
        ("GET", ["sessions"]) => json_reply(200, json!({"sessions": []})),
        ("GET", ["v1", "models"]) => json_reply(
            200,
            json!({
                "object": "list",
                "data": [{"id": MODEL_ID, "object": "model", "owned_by": "whelk-demo", "whelk_exposure": "local"}],
            }),
        ),
        ("POST", ["v1", "chat", "completions"]) => {
            if truthy(request.json_body().get("stream")) {
                Reply {
                    status: 200,
                    headers: vec![
                        ("Content-Type", "text/event-stream"),
                        ("Cache-Control", "no-cache"),
                        ("Connection", "keep-alive"),
                    ],
                    body: Body::Frames(stream_frames()),
                }
            } else {
                Reply {
                    status: 200,
                    headers: vec![("Content-Type", "application/json")],
                    body: Body::Text(non_stream_body(now)),
                }
            }
        }
        ("GET", ["app"]) => json_reply(
            200,
            json!({"name": "whelk-demo-hub", "version": "1.0.0", "protocol": PROTOCOL}),
        ),
        ("POST", ["session"]) => json_reply(
            200,
            json!({"session_id": format!("{SESSION_PREFIX}{}", new_session_suffix())}),
        ),
        ("GET", ["events", ..]) => return forward(request.param("session").unwrap_or("")),
        (_, ["session", id, ..]) => return forward(id),
        _ => not_found(),
    };
    Decision::Reply(answer)
}

fn forward(session: &str) -> Decision {
    if session.starts_with(SESSION_PREFIX) {
        Decision::Forward(session.to_string())
    } else {
        Decision::Reply(not_found())
    }
}

pub fn not_found() -> Reply {
    json_reply(404, json!({"error": "not found"}))
}

pub fn json_reply(status: u16, body: Value) -> Reply {
    reply(status, body, &[])
}

fn reply(status: u16, body: Value, extra: &[(&'static str, &'static str)]) -> Reply {
    let mut headers = vec![("content-type", "application/json")];
    headers.extend_from_slice(extra);
    Reply {
        status,
        headers,
        body: Body::Text(body.to_string()),
    }
}

#[cfg(test)]
mod tests;
