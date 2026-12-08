use std::time::Duration;

use whelk_demo_completions::{hex, stream_id, Frame, TOKEN_DELAY_MS};
use worker::{
    event, Context, Date, Delay, Env, Headers, RateLimiter, Request, Response, ResponseBuilder,
    Result,
};

use crate::{serve, Body, Incoming, Limiter, Reply};

struct Edge(RateLimiter);

impl Limiter for Edge {
    async fn allows(&self, key: &str) -> std::result::Result<bool, String> {
        self.0
            .limit(key.to_string())
            .await
            .map(|outcome| outcome.success)
            .map_err(|error| error.to_string())
    }
}

#[event(fetch)]
async fn fetch(mut request: Request, env: Env, _: Context) -> Result<Response> {
    let method = request.inner().method();
    let url = request.url()?;
    let client_ip = request.headers().get("CF-Connecting-IP")?;
    let body = request.bytes().await.unwrap_or_default();
    let incoming = Incoming {
        method: &method,
        path: url.path(),
        client_ip: client_ip.as_deref(),
        body: &body,
    };
    let limiter = env.rate_limiter("RATE_LIMITER").ok().map(Edge);
    let reply = serve(&incoming, limiter.as_ref(), now())
        .await
        .map_err(worker::Error::RustError)?;
    respond(reply)
}

fn respond(reply: Reply) -> Result<Response> {
    let headers = Headers::new();
    for (name, value) in &reply.headers {
        headers.set(name, value)?;
    }
    let builder = ResponseBuilder::new()
        .with_status(reply.status)
        .with_headers(headers);
    match reply.body {
        Body::Text(text) => Ok(builder.fixed(text.into_bytes())),
        Body::Stream(frames) => builder.from_stream(frame_stream(frames)),
    }
}

fn frame_stream(frames: Vec<Frame>) -> impl futures_util::Stream<Item = Result<Vec<u8>>> {
    let id = stream_id(&random_hex(4));
    futures_util::stream::unfold(frames.into_iter(), move |mut rest| {
        let id = id.clone();
        async move {
            let frame = rest.next()?;
            if frame.waits() {
                Delay::from(Duration::from_millis(TOKEN_DELAY_MS)).await;
            }
            Some((Ok(frame.render(&id, now()).into_bytes()), rest))
        }
    })
}

fn random_hex(bytes: usize) -> String {
    let mut buffer = vec![0u8; bytes];
    getrandom::getrandom(&mut buffer).expect("the Workers runtime supplies crypto.getRandomValues");
    hex(&buffer)
}

fn now() -> u64 {
    Date::now().as_millis() / 1000
}
