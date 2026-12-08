use serde_json::{json, Value};
use worker::wasm_bindgen::JsValue;
use worker::{
    console_log, durable_object, event, Bucket, Context, Date, DurableObject, Env, Error, Fetch,
    Headers, KvStore, Method, Request, RequestInit, Response, ResponseBuilder, Result,
    SendEmailBuilder, State,
};

use crate::checkout::STRIPE_API;
use crate::email::Email;
use crate::seat_counter::{self, Storage};
use crate::{route, Config, Incoming, Platform};

struct Edge {
    env: Env,
}

impl Edge {
    fn seats(&self) -> Option<KvStore> {
        self.env.kv("SEATS").ok()
    }

    fn modules(&self) -> Result<Bucket> {
        self.env.bucket("MODULES")
    }
}

fn reason(error: impl std::fmt::Display) -> String {
    error.to_string()
}

impl Platform for Edge {
    async fn kv_get(&self, key: &str) -> std::result::Result<Option<String>, String> {
        match self.seats() {
            Some(seats) => seats.get(key).text().await.map_err(reason),
            None => Ok(None),
        }
    }

    async fn kv_put(
        &self,
        key: &str,
        value: &str,
        ttl: Option<u64>,
    ) -> std::result::Result<(), String> {
        let Some(seats) = self.seats() else {
            return Ok(());
        };
        let put = seats.put(key, value).map_err(reason)?;
        match ttl {
            Some(ttl) => put.expiration_ttl(ttl).execute().await,
            None => put.execute().await,
        }
        .map_err(reason)
    }

    async fn kv_delete(&self, key: &str) -> std::result::Result<(), String> {
        match self.seats() {
            Some(seats) => seats.delete(key).await.map_err(reason),
            None => Ok(()),
        }
    }

    async fn ask_seat_counter(
        &self,
        subscription: &str,
        body: &Value,
    ) -> Option<std::result::Result<Value, String>> {
        let namespace = self.env.durable_object("SEAT_COUNTER").ok()?;
        Some(ask(namespace, subscription, body).await.map_err(reason))
    }

    async fn stripe_post(
        &self,
        path: &str,
        form: &str,
        secret_key: &str,
    ) -> std::result::Result<(u16, String), String> {
        stripe_post(path, form, secret_key).await.map_err(reason)
    }

    async fn module_exists(&self, key: &str) -> std::result::Result<bool, String> {
        let Ok(modules) = self.modules() else {
            return Ok(false);
        };
        modules
            .head(key)
            .await
            .map(|object| object.is_some())
            .map_err(reason)
    }

    fn has_email(&self) -> bool {
        self.env.send_email("EMAIL").is_ok()
    }

    async fn send_email(&self, email: &Email) -> std::result::Result<(), String> {
        let binding = self.env.send_email("EMAIL").map_err(reason)?;
        let message = SendEmailBuilder::builder(&email.from, &email.to, &email.subject)
            .reply_to(&email.reply_to)
            .text(&email.text)
            .html(&email.html)
            .build();
        binding
            .send_with_builder(&message)
            .await
            .map(|_| ())
            .map_err(|error| String::from(error.message()))
    }

    fn log(&self, line: &str) {
        console_log!("{line}");
    }

    fn random(&self, buffer: &mut [u8]) {
        getrandom::getrandom(buffer).expect("the Workers runtime supplies crypto.getRandomValues");
    }
}

async fn ask(
    namespace: worker::ObjectNamespace,
    subscription: &str,
    body: &Value,
) -> Result<Value> {
    let headers = Headers::new();
    headers.set("content-type", "application/json")?;
    let mut init = RequestInit::new();
    init.with_method(Method::Post)
        .with_headers(headers)
        .with_body(Some(JsValue::from_str(&body.to_string())));
    let request = Request::new_with_init("https://seat-counter.invalid/", &init)?;
    let mut response = namespace
        .id_from_name(subscription)?
        .get_stub()?
        .fetch_with_request(request)
        .await?;
    response.json::<Value>().await
}

async fn stripe_post(path: &str, form: &str, secret_key: &str) -> Result<(u16, String)> {
    let headers = Headers::new();
    headers.set("authorization", &format!("Bearer {secret_key}"))?;
    headers.set("content-type", "application/x-www-form-urlencoded")?;
    let mut init = RequestInit::new();
    init.with_method(Method::Post)
        .with_headers(headers)
        .with_body(Some(JsValue::from_str(form)));
    let request = Request::new_with_init(&format!("{STRIPE_API}{path}"), &init)?;
    let mut response = Fetch::Request(request).send().await?;
    Ok((response.status_code(), response.text().await?))
}

fn config(env: &Env) -> Config {
    Config::from_env(|name| env.var(name).ok().map(|value| value.to_string()))
}

fn respond(status: u16, headers: &[(&str, String)], body: Vec<u8>) -> Result<Response> {
    let out = Headers::new();
    for (name, value) in headers {
        out.set(name, value)?;
    }
    Ok(ResponseBuilder::new()
        .with_status(status)
        .with_headers(out)
        .fixed(body))
}

#[event(fetch)]
async fn fetch(mut request: Request, env: Env, _: Context) -> Result<Response> {
    let method = request.inner().method();
    let url = request.url()?;
    let path = url.path().to_string();
    let origin = url.origin().ascii_serialization();
    let query = url
        .query_pairs()
        .map(|(key, value)| (key.into_owned(), value.into_owned()))
        .collect();
    let authorization = request.headers().get("authorization")?;
    let stripe_signature = request.headers().get("stripe-signature")?;
    let body = if method == "POST" && (path == "/stripe/webhook" || path == "/checkout") {
        request.bytes().await.unwrap_or_default()
    } else {
        Vec::new()
    };
    let incoming = Incoming {
        method: &method,
        origin: &origin,
        path: &path,
        query,
        authorization: authorization.as_deref(),
        stripe_signature: stripe_signature.as_deref(),
        body: &body,
    };
    let config = config(&env);
    let now = (Date::now().as_millis() / 1000) as i64;
    let edge = Edge { env };
    let reply = route(&incoming, &config, &edge, now)
        .await
        .map_err(Error::RustError)?;
    match &reply.stream {
        Some(key) => stream_module(&edge, key, reply.status, &reply.headers).await,
        None => respond(reply.status, &reply.headers, reply.body),
    }
}

async fn stream_module(
    edge: &Edge,
    key: &str,
    status: u16,
    headers: &[(&str, String)],
) -> Result<Response> {
    let object = edge.modules()?.get(key).execute().await?;
    let Some(body) = object.as_ref().and_then(|object| object.body()) else {
        let missing = json!({"error": "The module left the bucket during the download. Try again in a minute."});
        let json = [("content-type", "application/json".to_string())];
        return respond(404, &json, missing.to_string().into_bytes());
    };
    let out = Headers::new();
    for (name, value) in headers {
        out.set(name, value)?;
    }
    Ok(ResponseBuilder::new()
        .with_status(status)
        .with_headers(out)
        .body(body.response_body()?))
}

struct EdgeStorage(worker::Storage);

impl Storage for EdgeStorage {
    async fn get(&self, key: &str) -> std::result::Result<Option<Value>, String> {
        self.0.get::<Value>(key).await.map_err(reason)
    }

    async fn put(&self, key: &str, value: Value) -> std::result::Result<(), String> {
        self.0.put(key, value).await.map_err(reason)
    }

    async fn delete(&self, key: &str) -> std::result::Result<(), String> {
        self.0.delete(key).await.map(|_| ()).map_err(reason)
    }
}

#[durable_object]
pub struct SeatCounter {
    state: State,
}

impl DurableObject for SeatCounter {
    fn new(state: State, _: Env) -> Self {
        Self { state }
    }

    async fn fetch(&self, mut request: Request) -> Result<Response> {
        let bytes = request.bytes().await.unwrap_or_default();
        let json = [("content-type", "application/json".to_string())];
        let body = match seat_counter::parse(&bytes) {
            Ok(body) => body,
            Err((status, answer)) => {
                return respond(status, &json, answer.to_string().into_bytes())
            }
        };
        let storage = EdgeStorage(self.state.storage());
        let (status, answer) = self
            .state
            .block_concurrency_while(async move {
                seat_counter::answer(&storage, &body)
                    .await
                    .map_err(Error::RustError)
            })
            .await?;
        respond(status, &json, answer.to_string().into_bytes())
    }
}
