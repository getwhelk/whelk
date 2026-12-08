use std::cell::RefCell;
use std::rc::Rc;

use serde_json::Value;
use worker::wasm_bindgen::JsValue;
use worker::{
    event, Context, Date, Env, Fetch, Headers, Method, Request, RequestInit, Response,
    ResponseBuilder, Result,
};

use crate::{handle, Apns, Config, Delivery, Incoming, Push, Relay};

thread_local! {
    static RELAY: Rc<RefCell<Relay>> = Rc::default();
}

struct EdgeApns;

impl Apns for EdgeApns {
    async fn send(&self, push: Push) -> std::result::Result<Delivery, String> {
        deliver(push).await.map_err(|error| error.to_string())
    }
}

async fn deliver(push: Push) -> Result<Delivery> {
    let headers = Headers::new();
    for (name, value) in &push.headers {
        headers.set(name, value)?;
    }
    let mut init = RequestInit::new();
    init.with_method(Method::Post)
        .with_headers(headers)
        .with_body(Some(JsValue::from_str(&push.body)));
    let request = Request::new_with_init(&push.url, &init)?;
    let mut response = Fetch::Request(request).send().await?;
    let status = response.status_code();
    let reason = if (200..300).contains(&status) {
        None
    } else {
        response
            .json::<Value>()
            .await
            .ok()
            .and_then(|body| body.get("reason").cloned())
    };
    Ok(Delivery { status, reason })
}

fn config(env: &Env) -> Config {
    let read = |name: &str| env.var(name).ok().map(|value| value.to_string());
    Config {
        relay_token: read("RELAY_TOKEN"),
        apns_key_id: read("APNS_KEY_ID"),
        apns_team_id: read("APNS_TEAM_ID"),
        apns_private_key: read("APNS_PRIVATE_KEY"),
        apns_topic: read("APNS_TOPIC"),
        apns_environment: read("APNS_ENVIRONMENT"),
    }
}

#[event(fetch)]
async fn fetch(mut request: Request, env: Env, _: Context) -> Result<Response> {
    let method = request.inner().method();
    let path = request.url()?.path().to_string();
    let authorization = request.headers().get("authorization")?;
    let body = if method == "POST" && path == "/wake" {
        request.bytes().await.unwrap_or_default()
    } else {
        Vec::new()
    };
    let incoming = Incoming {
        method: &method,
        path: &path,
        authorization: authorization.as_deref(),
        body: &body,
    };
    let relay = RELAY.with(Rc::clone);
    let reply = handle(
        &relay,
        &incoming,
        &config(&env),
        &EdgeApns,
        Date::now().as_millis(),
    )
    .await
    .map_err(worker::Error::RustError)?;
    let headers = Headers::new();
    headers.set("content-type", "application/json")?;
    Ok(ResponseBuilder::new()
        .with_status(reply.status)
        .with_headers(headers)
        .fixed(reply.body.into_bytes()))
}
