use std::rc::Rc;
use std::time::Duration;

use futures_util::StreamExt;
use whelk_demo_completions::{hex, stream_id, uuid_prefix, Frame, TOKEN_DELAY_MS};
use worker::{
    durable_object, event, Context, Date, Delay, DurableObject, Env, Headers, RateLimiter, Request,
    Response, ResponseBuilder, Result, State,
};

use crate::session::Task;
use crate::{serve, Body, Decision, Incoming, Limiter, Reply, Runtime, SessionCore};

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

struct EdgeRuntime;

impl Runtime for EdgeRuntime {
    fn spawn(&self, task: Task) {
        wasm_bindgen_futures::spawn_local(task);
    }

    fn sleep(&self, millis: u64) -> Task {
        Box::pin(Delay::from(Duration::from_millis(millis)))
    }

    fn random_hex(&self, bytes: usize) -> String {
        hex(&random_bytes(bytes))
    }
}

#[durable_object]
pub struct DemoSession {
    core: Rc<SessionCore>,
}

impl DurableObject for DemoSession {
    fn new(_: State, _: Env) -> Self {
        Self {
            core: SessionCore::new(Rc::new(EdgeRuntime)),
        }
    }

    async fn fetch(&self, mut request: Request) -> Result<Response> {
        let parts = Parts::read(&mut request).await?;
        respond(self.core.handle(&parts.incoming()))
    }
}

struct Parts {
    method: String,
    path: String,
    query: Vec<(String, String)>,
    authorization: Option<String>,
    last_event_id: Option<String>,
    client_ip: Option<String>,
    body: Vec<u8>,
}

impl Parts {
    async fn read(request: &mut Request) -> Result<Self> {
        let url = request.url()?;
        let headers = request.headers();
        Ok(Self {
            method: request.inner().method(),
            path: url.path().to_string(),
            query: url
                .query_pairs()
                .map(|(k, v)| (k.into_owned(), v.into_owned()))
                .collect(),
            authorization: headers.get("authorization")?,
            last_event_id: headers.get("last-event-id")?,
            client_ip: headers.get("CF-Connecting-IP")?,
            body: if request.inner().body().is_some() {
                request.bytes().await.unwrap_or_default()
            } else {
                Vec::new()
            },
        })
    }

    fn incoming(&self) -> Incoming<'_> {
        Incoming {
            method: &self.method,
            path: &self.path,
            query: self.query.clone(),
            authorization: self.authorization.as_deref(),
            last_event_id: self.last_event_id.as_deref(),
            client_ip: self.client_ip.as_deref(),
            body: &self.body,
        }
    }
}

#[event(fetch)]
async fn fetch(request: Request, env: Env, _: Context) -> Result<Response> {
    let forwarded = request.clone()?;
    let mut request = request;
    let parts = Parts::read(&mut request).await?;
    let limiter = env.rate_limiter("RATE_LIMITER").ok().map(Edge);
    let decision = serve(
        &parts.incoming(),
        limiter.as_ref(),
        || uuid_prefix(&random_bytes(6).try_into().expect("six bytes")),
        now(),
    )
    .await
    .map_err(worker::Error::RustError)?;
    match decision {
        Decision::Reply(reply) => respond(reply),
        Decision::Forward(name) => {
            env.durable_object("SESSIONS")?
                .id_from_name(&name)?
                .get_stub()?
                .fetch_with_request(forwarded)
                .await
        }
    }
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
        Body::Frames(frames) => builder.from_stream(frame_stream(frames)),
        Body::Events(events) => {
            builder.from_stream(events.map(|text| Ok::<Vec<u8>, worker::Error>(text.into_bytes())))
        }
    }
}

fn frame_stream(frames: Vec<Frame>) -> impl futures_util::Stream<Item = Result<Vec<u8>>> {
    let id = stream_id(&hex(&random_bytes(4)));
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

fn random_bytes(count: usize) -> Vec<u8> {
    let mut buffer = vec![0u8; count];
    getrandom::getrandom(&mut buffer).expect("the Workers runtime supplies crypto.getRandomValues");
    buffer
}

fn now() -> u64 {
    Date::now().as_millis() / 1000
}
