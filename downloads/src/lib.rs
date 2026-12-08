use sha2::{Digest, Sha256};

pub mod npm;
pub mod oci;

#[cfg(target_arch = "wasm32")]
mod edge;

pub const IMAGES: [&str; 1] = ["whelk-server"];
pub const NPM_SCOPE: &str = "@getwhelk";

pub const OCI_VERSION_HEADER: (&str, &str) = ("docker-distribution-api-version", "registry/2.0");

const IMMUTABLE: &str = "public, max-age=31536000, immutable";
const SHORT: &str = "public, max-age=300";

#[allow(async_fn_in_trait)]
pub trait Store {
    async fn get(&self, key: &str) -> Result<Option<Vec<u8>>, String>;
    async fn size(&self, key: &str) -> Result<Option<u64>, String>;
    async fn list(&self, prefix: &str) -> Result<Vec<String>, String>;
    fn log(&self, line: &str);
}

#[derive(Debug, PartialEq, Eq)]
pub enum Body {
    Bytes(Vec<u8>),
    Stream(String),
    Empty,
}

#[derive(Debug)]
pub struct Reply {
    pub status: u16,
    pub headers: Vec<(&'static str, String)>,
    pub body: Body,
}

impl Reply {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    pub fn bytes(&self) -> &[u8] {
        match &self.body {
            Body::Bytes(bytes) => bytes,
            _ => &[],
        }
    }

    pub fn text(&self) -> String {
        String::from_utf8_lossy(self.bytes()).into_owned()
    }

    pub fn stream_key(&self) -> Option<&str> {
        match &self.body {
            Body::Stream(key) => Some(key),
            _ => None,
        }
    }
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for byte in digest {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

pub fn digest_of(bytes: &[u8]) -> String {
    format!("sha256:{}", sha256_hex(bytes))
}

fn headers(content_type: &str, cache: &str) -> Vec<(&'static str, String)> {
    vec![
        ("content-type", content_type.to_string()),
        ("cache-control", cache.to_string()),
        ("x-content-type-options", "nosniff".to_string()),
    ]
}

fn plain(status: u16, message: &str) -> Reply {
    Reply {
        status,
        headers: headers("text/plain; charset=utf-8", "no-store"),
        body: Body::Bytes(message.as_bytes().to_vec()),
    }
}

fn not_found() -> Reply {
    plain(404, "not found")
}

fn decode_percent(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    let raw = path.as_bytes();
    let mut index = 0;
    while index < raw.len() {
        if raw[index] == b'%' && index + 2 < raw.len() {
            let high = (raw[index + 1] as char).to_digit(16);
            let low = (raw[index + 2] as char).to_digit(16);
            if let (Some(high), Some(low)) = (high, low) {
                out.push((high * 16 + low) as u8 as char);
                index += 3;
                continue;
            }
        }
        out.push(raw[index] as char);
        index += 1;
    }
    out
}

pub async fn route(method: &str, path: &str, store: &impl Store) -> Reply {
    if method != "GET" && method != "HEAD" {
        return plain(405, "method not allowed");
    }
    let head = method == "HEAD";
    let decoded = decode_percent(path);
    if decoded == "/v2" || decoded == "/v2/" {
        return oci::ping();
    }
    if let Some(rest) = decoded.strip_prefix("/v2/") {
        return oci::route(rest, head, store).await;
    }
    if let Some(rest) = decoded.strip_prefix('/') {
        if rest.starts_with(NPM_SCOPE) {
            return npm::route(rest, head, store).await;
        }
        return passthrough(rest, head, store).await;
    }
    not_found()
}

async fn passthrough(key: &str, head: bool, store: &impl Store) -> Reply {
    if key.is_empty() || key.ends_with('/') || key.contains("..") {
        return not_found();
    }
    match store.size(key).await {
        Ok(Some(size)) => serve_object(key, size, head, cache_for(key)),
        Ok(None) => not_found(),
        Err(error) => {
            store.log(&error);
            plain(502, "the download store could not be reached")
        }
    }
}

fn cache_for(key: &str) -> &'static str {
    if key.ends_with("latest.json") {
        SHORT
    } else {
        IMMUTABLE
    }
}

fn content_type_for(key: &str) -> &'static str {
    if key.ends_with(".json") {
        "application/json"
    } else if key.ends_with(".txt") {
        "text/plain; charset=utf-8"
    } else if key.ends_with(".tgz") || key.ends_with(".tar.gz") {
        "application/gzip"
    } else {
        "application/octet-stream"
    }
}

fn serve_object(key: &str, size: u64, head: bool, cache: &str) -> Reply {
    let mut out = headers(content_type_for(key), cache);
    out.push(("content-length", size.to_string()));
    Reply {
        status: 200,
        headers: out,
        body: if head {
            Body::Empty
        } else {
            Body::Stream(key.to_string())
        },
    }
}

#[cfg(test)]
mod tests;
