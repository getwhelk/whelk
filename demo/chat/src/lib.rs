use serde_json::{json, Value};
use whelk_demo_completions::{non_stream_body, stream_frames, truthy, Frame, MODEL_ID};

#[cfg(target_arch = "wasm32")]
mod edge;

pub const RATE_LIMITED: &str =
    "Too many requests from this address. Wait 10 seconds and try again.";

#[derive(Debug)]
pub enum Body {
    Text(String),
    Stream(Vec<Frame>),
}

#[derive(Debug)]
pub struct Reply {
    pub status: u16,
    pub headers: Vec<(&'static str, &'static str)>,
    pub body: Body,
}

#[allow(async_fn_in_trait)]
pub trait Limiter {
    async fn allows(&self, key: &str) -> Result<bool, String>;
}

pub struct Incoming<'a> {
    pub method: &'a str,
    pub path: &'a str,
    pub client_ip: Option<&'a str>,
    pub body: &'a [u8],
}

pub async fn serve(
    request: &Incoming<'_>,
    limiter: Option<&impl Limiter>,
    now: u64,
) -> Result<Reply, String> {
    if let Some(limiter) = limiter {
        if !limiter
            .allows(request.client_ip.unwrap_or("unknown"))
            .await?
        {
            return Ok(rate_limited());
        }
    }
    Ok(route(request, now))
}

pub fn route(request: &Incoming<'_>, now: u64) -> Reply {
    match (request.method, request.path) {
        ("GET", "/v1/models") => json_reply(200, model_list()),
        ("POST", "/v1/chat/completions") => match serde_json::from_slice::<Value>(request.body) {
            Err(_) => error(400, "request body is not JSON"),
            Ok(body) if truthy(body.get("stream")) => Reply {
                status: 200,
                headers: vec![
                    ("Content-Type", "text/event-stream"),
                    ("Cache-Control", "no-cache"),
                    ("Connection", "keep-alive"),
                ],
                body: Body::Stream(stream_frames()),
            },
            Ok(_) => json_reply(200, non_stream_body(now)),
        },
        (method, path) => error(404, &format!("no demo route for {method} {path}")),
    }
}

pub fn rate_limited() -> Reply {
    Reply {
        status: 429,
        headers: vec![("Content-Type", "application/json"), ("Retry-After", "10")],
        body: Body::Text(
            json!({"error": {"message": RATE_LIMITED, "type": "rate_limited"}}).to_string(),
        ),
    }
}

fn model_list() -> String {
    json!({
        "object": "list",
        "data": [{"id": MODEL_ID, "object": "model", "created": 1753000000, "owned_by": "whelk-demo"}],
    })
    .to_string()
}

fn error(status: u16, message: &str) -> Reply {
    json_reply(
        status,
        json!({"error": {"message": message, "type": "demo_error"}}).to_string(),
    )
}

fn json_reply(status: u16, text: String) -> Reply {
    Reply {
        status,
        headers: vec![("Content-Type", "application/json")],
        body: Body::Text(text),
    }
}

#[cfg(test)]
mod tests;
