use worker::{
    console_log, event, Bucket, Context, Env, Headers, Request, Response, ResponseBuilder, Result,
};

use crate::{route, Body, Reply, Store};

struct Edge {
    env: Env,
}

impl Edge {
    fn bucket(&self) -> Result<Bucket> {
        self.env.bucket("DOWNLOADS")
    }
}

fn reason(error: impl std::fmt::Display) -> String {
    error.to_string()
}

impl Store for Edge {
    async fn get(&self, key: &str) -> std::result::Result<Option<Vec<u8>>, String> {
        let bucket = self.bucket().map_err(reason)?;
        let Some(object) = bucket.get(key).execute().await.map_err(reason)? else {
            return Ok(None);
        };
        match object.body() {
            Some(body) => body.bytes().await.map(Some).map_err(reason),
            None => Ok(Some(Vec::new())),
        }
    }

    async fn size(&self, key: &str) -> std::result::Result<Option<u64>, String> {
        let bucket = self.bucket().map_err(reason)?;
        Ok(bucket
            .head(key)
            .await
            .map_err(reason)?
            .map(|object| object.size()))
    }

    async fn list(&self, prefix: &str) -> std::result::Result<Vec<String>, String> {
        let bucket = self.bucket().map_err(reason)?;
        let mut keys = Vec::new();
        let mut cursor: Option<String> = None;
        loop {
            let mut builder = bucket.list().prefix(prefix.to_string());
            if let Some(cursor) = &cursor {
                builder = builder.cursor(cursor.clone());
            }
            let page = builder.execute().await.map_err(reason)?;
            keys.extend(page.objects().iter().map(|object| object.key()));
            if page.truncated() {
                cursor = page.cursor();
            } else {
                return Ok(keys);
            }
        }
    }

    fn log(&self, line: &str) {
        console_log!("{line}");
    }
}

async fn respond(reply: Reply, edge: &Edge) -> Result<Response> {
    let out = Headers::new();
    for (name, value) in &reply.headers {
        out.set(name, value)?;
    }
    match reply.body {
        Body::Bytes(bytes) => Ok(ResponseBuilder::new()
            .with_status(reply.status)
            .with_headers(out)
            .fixed(bytes)),
        Body::Empty => Ok(ResponseBuilder::new()
            .with_status(reply.status)
            .with_headers(out)
            .fixed(Vec::new())),
        Body::Stream(key) => stream(edge, &key, reply.status, out).await,
    }
}

async fn stream(edge: &Edge, key: &str, status: u16, out: Headers) -> Result<Response> {
    let bucket = edge.bucket()?;
    if let Some(object) = bucket.get(key).execute().await? {
        if let Some(body) = object.body() {
            return Ok(ResponseBuilder::new()
                .with_status(status)
                .with_headers(out)
                .body(body.response_body()?));
        }
    }
    Ok(ResponseBuilder::new()
        .with_status(404)
        .fixed(b"not found".to_vec()))
}

#[event(fetch)]
async fn fetch(request: Request, env: Env, _: Context) -> Result<Response> {
    let method = request.inner().method();
    let url = request.url()?;
    let path = url.path().to_string();
    let edge = Edge { env };
    let reply = route(&method, &path, &edge).await;
    respond(reply, &edge).await
}
