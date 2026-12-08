use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use bytes::Bytes;
use http_body_util::{BodyExt, Full, StreamBody};
use hyper::body::{Frame, Incoming};
use hyper::{Method, Request, Response, StatusCode, Uri};
use hyper_util::rt::TokioIo;
use serde::{Deserialize, Serialize};

use crate::http::{json, ResponseBody};
use crate::lock::LockRecover;
use crate::products::Products;

pub const SHA_HEADER: &str = "x-whelk-sha256";
pub const STORED_HEADER: &str = "x-whelk-stored-at";
const META: &str = ".json";
const PART: &str = ".part";
const PAIRED_DIR: &str = "_paired";
const PAIR_TOKEN: &str = "token";
const MAX_FILE: usize = 128;
const CHUNK: usize = 64 * 1024;
const MAX_INBOUND_BYTES: u64 = 1024 * 1024 * 1024 * 1024;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(4 * 3600);
pub const RETRY_EVERY: Duration = Duration::from_secs(3600);
const VERIFIED: &str = "verified";
static TEMP_SERIAL: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub file: String,
    pub sha256: String,
    pub bytes: u64,
    pub stored_at: u64,
    #[serde(default)]
    pub copies: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shelf {
    pub product: String,
    pub dir: PathBuf,
    pub keep: usize,
    pub max_bytes: u64,
}

#[derive(Debug)]
pub enum Refusal {
    Invalid(String),
    NotFound(String),
    TooLarge(String),
    Mismatch(String),
    Fault(String),
}

impl Refusal {
    fn status(&self) -> StatusCode {
        match self {
            Refusal::Invalid(_) => StatusCode::BAD_REQUEST,
            Refusal::NotFound(_) => StatusCode::NOT_FOUND,
            Refusal::TooLarge(_) => StatusCode::PAYLOAD_TOO_LARGE,
            Refusal::Mismatch(_) => StatusCode::UNPROCESSABLE_ENTITY,
            Refusal::Fault(_) => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }

    fn why(&self) -> &str {
        match self {
            Refusal::Invalid(why)
            | Refusal::NotFound(why)
            | Refusal::TooLarge(why)
            | Refusal::Mismatch(why)
            | Refusal::Fault(why) => why,
        }
    }

    fn response(&self) -> Response<ResponseBody> {
        json(self.status(), serde_json::json!({ "error": self.why() }))
    }
}

pub fn is_archive_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_FILE
        && !name.starts_with('.')
        && !name.ends_with(META)
        && !name.ends_with(PART)
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn fault(path: &Path, error: impl std::fmt::Display) -> Refusal {
    Refusal::Fault(format!(
        "could not write {}: {error}. Check the free space and that this server's user can write there.",
        path.display()
    ))
}

fn private_dir(dir: &Path) -> Result<(), Refusal> {
    std::fs::create_dir_all(dir).map_err(|e| fault(dir, e))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
            .map_err(|e| fault(dir, e))?;
    }
    Ok(())
}

async fn write_stream(mut body: Incoming, path: &Path, max: u64) -> Result<(String, u64), Refusal> {
    use tokio::io::AsyncWriteExt;
    let mut options = tokio::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    options.mode(0o600);
    let mut out = options.open(path).await.map_err(|e| fault(path, e))?;
    let mut digest = ring::digest::Context::new(&ring::digest::SHA256);
    let mut bytes = 0u64;
    while let Some(frame) = body.frame().await {
        let frame = frame.map_err(|e| {
            Refusal::Invalid(format!(
                "the archive stopped before its end ({e}). Send it again."
            ))
        })?;
        let Some(data) = frame.data_ref() else {
            continue;
        };
        bytes += data.len() as u64;
        if bytes > max {
            return Err(Refusal::TooLarge(format!(
                "the archive is over {max} bytes, the cap for this product. Raise backup.max_archive_mb in the manifest, or send a smaller archive."
            )));
        }
        digest.update(data);
        out.write_all(data).await.map_err(|e| fault(path, e))?;
    }
    out.sync_all().await.map_err(|e| fault(path, e))?;
    Ok((hex(digest.finish().as_ref()), bytes))
}

fn meta_path(dir: &Path, file: &str) -> PathBuf {
    dir.join(format!("{file}{META}"))
}

fn write_meta(dir: &Path, entry: &Entry) -> Result<(), Refusal> {
    let path = meta_path(dir, &entry.file);
    let temp = dir.join(format!(".{}{META}{PART}", entry.file));
    let text = serde_json::to_string_pretty(entry).map_err(|e| fault(&path, e))?;
    std::fs::write(&temp, text).map_err(|e| fault(&temp, e))?;
    std::fs::rename(&temp, &path).map_err(|e| fault(&path, e))
}

async fn receive(
    dir: &Path,
    file: &str,
    body: Incoming,
    claimed: Option<&str>,
    stored_at: u64,
    copies: BTreeMap<String, String>,
    max: u64,
) -> Result<Entry, Refusal> {
    if !is_archive_name(file) {
        return Err(Refusal::Invalid(format!(
            "the archive name {file:?} is not usable. Use 1 to {MAX_FILE} letters, digits, dots, dashes and underscores, not starting with a dot and not ending in .json or .part."
        )));
    }
    private_dir(dir)?;
    let serial = TEMP_SERIAL.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let temp = dir.join(format!(".{file}.{serial}{PART}"));
    let written = write_stream(body, &temp, max).await;
    let (sha256, bytes) = match written {
        Ok(done) => done,
        Err(refusal) => {
            let _ = std::fs::remove_file(&temp);
            return Err(refusal);
        }
    };
    if let Some(claimed) = claimed.filter(|c| !c.eq_ignore_ascii_case(&sha256)) {
        let _ = std::fs::remove_file(&temp);
        return Err(Refusal::Mismatch(format!(
            "the archive {file} arrived with SHA-256 {sha256}, and the sender named {claimed}. The copy changed on the way, so it was not kept. Send it again."
        )));
    }
    let entry = Entry {
        file: file.to_string(),
        sha256,
        bytes,
        stored_at,
        copies,
    };
    std::fs::rename(&temp, dir.join(file)).map_err(|e| fault(&temp, e))?;
    write_meta(dir, &entry)?;
    Ok(entry)
}

pub fn list(dir: &Path) -> Vec<Entry> {
    let Ok(read) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut entries: Vec<Entry> = read
        .flatten()
        .filter_map(|item| {
            let name = item.file_name().to_string_lossy().into_owned();
            let file = name.strip_suffix(META)?;
            let entry: Entry =
                serde_json::from_str(&std::fs::read_to_string(item.path()).ok()?).ok()?;
            (entry.file == file && is_archive_name(file) && dir.join(file).is_file())
                .then_some(entry)
        })
        .collect();
    entries.sort_by(|a, b| (b.stored_at, &b.file).cmp(&(a.stored_at, &a.file)));
    entries
}

pub fn prune(dir: &Path, keep: usize) -> Vec<String> {
    prune_only(dir, keep, |_| true)
}

fn prune_only(dir: &Path, keep: usize, removable: impl Fn(&str) -> bool) -> Vec<String> {
    list(dir)
        .into_iter()
        .skip(keep)
        .filter(|entry| removable(&entry.file))
        .map(|entry| {
            let _ = std::fs::remove_file(dir.join(&entry.file));
            let _ = std::fs::remove_file(meta_path(dir, &entry.file));
            entry.file
        })
        .collect()
}

fn remove(dir: &Path, file: &str) -> Result<(), Refusal> {
    if !is_archive_name(file) || !dir.join(file).is_file() {
        return Err(Refusal::NotFound(format!(
            "no archive named {file:?} is here."
        )));
    }
    std::fs::remove_file(dir.join(file)).map_err(|e| fault(dir, e))?;
    let _ = std::fs::remove_file(meta_path(dir, file));
    Ok(())
}

fn hash_file(path: &Path) -> std::io::Result<String> {
    use std::io::Read;
    let mut file = std::fs::File::open(path)?;
    let mut digest = ring::digest::Context::new(&ring::digest::SHA256);
    let mut buffer = vec![0u8; CHUNK];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            return Ok(hex(digest.finish().as_ref()));
        }
        digest.update(&buffer[..read]);
    }
}

async fn verified(dir: &Path, file: &str) -> Result<Entry, Refusal> {
    let entry = list(dir)
        .into_iter()
        .find(|entry| entry.file == file)
        .ok_or_else(|| Refusal::NotFound(format!("no archive named {file:?} is here.")))?;
    let path = dir.join(file);
    let actual = tokio::task::spawn_blocking(move || hash_file(&path))
        .await
        .map_err(|e| Refusal::Fault(e.to_string()))?
        .map_err(|e| Refusal::Fault(format!("could not read the archive {file}: {e}.")))?;
    if actual != entry.sha256 {
        return Err(Refusal::Mismatch(format!(
            "the stored archive {file} has SHA-256 {actual}, not the {} it was stored with. It changed on disk, so it is not served. Restore it from the off-host copy.",
            entry.sha256
        )));
    }
    Ok(entry)
}

fn file_body(path: PathBuf) -> ResponseBody {
    let (tx, rx) = tokio::sync::mpsc::channel::<Result<Frame<Bytes>, std::io::Error>>(4);
    tokio::spawn(async move {
        use tokio::io::AsyncReadExt;
        let mut file = match tokio::fs::File::open(&path).await {
            Ok(file) => file,
            Err(e) => {
                let _ = tx.send(Err(e)).await;
                return;
            }
        };
        let mut buffer = vec![0u8; CHUNK];
        loop {
            let chunk = match file.read(&mut buffer).await {
                Ok(0) => break,
                Ok(read) => Ok(Frame::data(Bytes::copy_from_slice(&buffer[..read]))),
                Err(e) => Err(e),
            };
            let failed = chunk.is_err();
            if tx.send(chunk).await.is_err() || failed {
                break;
            }
        }
    });
    StreamBody::new(tokio_stream::wrappers::ReceiverStream::new(rx)).boxed()
}

fn serve_file(dir: &Path, entry: &Entry) -> Response<ResponseBody> {
    Response::builder()
        .status(StatusCode::OK)
        .header(hyper::header::CONTENT_TYPE, "application/octet-stream")
        .header(hyper::header::CONTENT_LENGTH, entry.bytes)
        .header(SHA_HEADER, &entry.sha256)
        .header(STORED_HEADER, entry.stored_at)
        .body(file_body(dir.join(&entry.file)))
        .expect("valid archive response")
}

fn header<'a>(req: &'a Request<Incoming>, name: &str) -> Option<&'a str> {
    req.headers().get(name).and_then(|v| v.to_str().ok())
}

fn bearer(req: &Request<Incoming>) -> Option<&str> {
    header(req, "authorization").and_then(|v| v.strip_prefix("Bearer "))
}

fn unauthorized() -> Response<ResponseBody> {
    json(
        StatusCode::UNAUTHORIZED,
        serde_json::json!({ "error": "this route needs the product's own token, or a pairing token for a paired route. Read it from WHELK_SERVER_TOKEN in the product, or pair again with `whelk server backup pair`." }),
    )
}

fn listing(entries: &[Entry]) -> Response<ResponseBody> {
    json(StatusCode::OK, serde_json::json!({ "archives": entries }))
}

pub async fn serve_product(
    products: &Products,
    req: Request<Incoming>,
    name: &str,
    rest: &[&str],
) -> Response<ResponseBody> {
    let Some(shelf) = bearer(&req).and_then(|token| products.backup_admits(name, token)) else {
        return unauthorized();
    };
    let dir = shelf.dir.clone();
    match (req.method().clone(), rest) {
        (Method::GET, []) => listing(&list(&dir)),
        (Method::GET, [file]) => match verified(&dir, file).await {
            Ok(entry) => serve_file(&dir, &entry),
            Err(refusal) => refusal.response(),
        },
        (Method::PUT, [file]) => {
            let claimed = header(&req, SHA_HEADER).map(str::to_string);
            let stored = receive(
                &dir,
                file,
                req.into_body(),
                claimed.as_deref(),
                now(),
                BTreeMap::new(),
                shelf.max_bytes,
            )
            .await;
            match stored {
                Ok(entry) => {
                    prune(&dir, shelf.keep);
                    crate::log_info!(
                        "product {name} stored the archive {file} ({} bytes)",
                        entry.bytes
                    );
                    products.forward_backups(shelf);
                    json(StatusCode::CREATED, serde_json::json!({ "archive": entry }))
                }
                Err(refusal) => refusal.response(),
            }
        }
        _ => json(
            StatusCode::METHOD_NOT_ALLOWED,
            serde_json::json!({ "error": "use GET to list or fetch an archive, and PUT to store one." }),
        ),
    }
}

pub fn pair(root: &Path, source: &str) -> Result<String, Refusal> {
    if !crate::products::is_slug(source) {
        return Err(Refusal::Invalid(format!(
            "the source name {source:?} is not usable. Use 1 to 32 lowercase letters, digits and dashes."
        )));
    }
    let dir = root.join(PAIRED_DIR).join(source);
    private_dir(&dir)?;
    let mut bytes = [0u8; 32];
    ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut bytes).map_err(|_| {
        Refusal::Fault("this host gave no random bytes for the pairing token. Pair again.".into())
    })?;
    let token = hex(&bytes);
    whelk_core::secret_file::write_private_file(&dir.join(PAIR_TOKEN), &token)
        .map_err(Refusal::Fault)?;
    Ok(token)
}

pub fn paired_sources(root: &Path) -> Vec<String> {
    let Ok(read) = std::fs::read_dir(root.join(PAIRED_DIR)) else {
        return Vec::new();
    };
    let mut sources: Vec<String> = read
        .flatten()
        .filter(|item| item.path().join(PAIR_TOKEN).is_file())
        .map(|item| item.file_name().to_string_lossy().into_owned())
        .collect();
    sources.sort();
    sources
}

fn paired_source(root: &Path, presented: &str) -> Option<String> {
    paired_sources(root).into_iter().find(|source| {
        std::fs::read_to_string(root.join(PAIRED_DIR).join(source).join(PAIR_TOKEN)).is_ok_and(
            |token| {
                let token = token.trim();
                token.len() == 64
                    && crate::http::constant_time_eq(token.as_bytes(), presented.as_bytes())
            },
        )
    })
}

pub async fn serve_paired(
    products: &Products,
    req: Request<Incoming>,
    rest: &[&str],
) -> Response<ResponseBody> {
    let Some(root) = products.root_dir() else {
        return unauthorized();
    };
    let Some(source) = bearer(&req).and_then(|token| paired_source(&root, token)) else {
        return unauthorized();
    };
    let Some(product) = rest.first().filter(|p| crate::products::is_slug(p)) else {
        return json(
            StatusCode::NOT_FOUND,
            serde_json::json!({ "error": "name a product: /backups/paired/<product>." }),
        );
    };
    let dir = root.join(PAIRED_DIR).join(&source).join(product);
    match (req.method().clone(), &rest[1..]) {
        (Method::GET, []) => listing(&list(&dir)),
        (Method::GET, [file]) => match verified(&dir, file).await {
            Ok(entry) => serve_file(&dir, &entry),
            Err(refusal) => refusal.response(),
        },
        (Method::DELETE, [file]) => match remove(&dir, file) {
            Ok(()) => json(StatusCode::OK, serde_json::json!({ "removed": file })),
            Err(refusal) => refusal.response(),
        },
        (Method::PUT, [file]) => {
            let Some(claimed) = header(&req, SHA_HEADER).map(str::to_string) else {
                return json(
                    StatusCode::BAD_REQUEST,
                    serde_json::json!({ "error": format!("send the archive's SHA-256 in {SHA_HEADER}, so this server can check the copy.") }),
                );
            };
            let stored_at = header(&req, STORED_HEADER)
                .and_then(|v| v.parse().ok())
                .unwrap_or_else(now);
            let file = file.to_string();
            match receive(
                &dir,
                &file,
                req.into_body(),
                Some(&claimed),
                stored_at,
                BTreeMap::new(),
                MAX_INBOUND_BYTES,
            )
            .await
            {
                Ok(entry) => {
                    crate::log_info!(
                        "the paired server {source} stored the archive {file} of {product}"
                    );
                    json(StatusCode::CREATED, serde_json::json!({ "archive": entry }))
                }
                Err(refusal) => refusal.response(),
            }
        }
        _ => json(
            StatusCode::METHOD_NOT_ALLOWED,
            serde_json::json!({ "error": "use GET, PUT or DELETE on a paired archive." }),
        ),
    }
}

#[derive(Clone)]
pub struct Peer {
    url: String,
    token: String,
}

#[derive(Clone)]
pub struct Bucket {
    endpoint: String,
    bucket: String,
    region: String,
    prefix: String,
    access_key: String,
    secret_key: String,
}

#[derive(Clone)]
pub enum Target {
    Peer(Peer),
    S3(Bucket),
}

#[derive(Clone, Default)]
pub struct Offsite {
    pub targets: Vec<Target>,
    pub problems: Vec<String>,
}

pub const SECRET_SETTINGS: [&str; 3] = [
    "BACKUP_PEER_TOKEN",
    "BACKUP_S3_ACCESS_KEY_ID",
    "BACKUP_S3_SECRET_ACCESS_KEY",
];

fn is_http_url(url: &str) -> bool {
    url.parse::<Uri>().is_ok_and(|uri| {
        matches!(uri.scheme_str(), Some("http" | "https"))
            && uri.host().is_some()
            && uri.path().trim_end_matches('/').is_empty()
            && uri.query().is_none()
    })
}

impl Offsite {
    pub fn from_env() -> Offsite {
        Offsite::from_lookup(|suffix| {
            crate::config::setting(suffix)
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty())
        })
    }

    pub fn from_lookup(get: impl Fn(&str) -> Option<String>) -> Offsite {
        let mut offsite = Offsite::default();
        match (get("BACKUP_PEER_URL"), get("BACKUP_PEER_TOKEN")) {
            (None, None) => {}
            (Some(url), Some(token)) if is_http_url(&url) && token.len() == 64 => {
                offsite.targets.push(Target::Peer(Peer {
                    url: url.trim_end_matches('/').to_string(),
                    token,
                }))
            }
            _ => offsite.problems.push("the paired server is not used: set WHELK_SERVER_BACKUP_PEER_URL to its http or https address with no path, and WHELK_SERVER_BACKUP_PEER_TOKEN to the 64 hex digits that `whelk server backup pair` printed on it.".to_string()),
        }
        let s3 = [
            "BACKUP_S3_ENDPOINT",
            "BACKUP_S3_BUCKET",
            "BACKUP_S3_ACCESS_KEY_ID",
            "BACKUP_S3_SECRET_ACCESS_KEY",
        ]
        .map(&get);
        let prefix = get("BACKUP_S3_PREFIX").unwrap_or_else(|| "whelk/".to_string());
        let region = get("BACKUP_S3_REGION").unwrap_or_else(|| "auto".to_string());
        match s3 {
            [None, None, None, None] => {}
            [Some(endpoint), Some(bucket), Some(access_key), Some(secret_key)]
                if is_http_url(&endpoint)
                    && !bucket.is_empty()
                    && bucket.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '-'))
                    && (prefix.is_empty() || prefix.ends_with('/'))
                    && prefix.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '/'))
                    && region.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') =>
            {
                offsite.targets.push(Target::S3(Bucket {
                    endpoint: endpoint.trim_end_matches('/').to_string(),
                    bucket,
                    region,
                    prefix,
                    access_key,
                    secret_key,
                }))
            }
            _ => offsite.problems.push("the S3 bucket is not used: set WHELK_SERVER_BACKUP_S3_ENDPOINT (an http or https address with no path), WHELK_SERVER_BACKUP_S3_BUCKET, WHELK_SERVER_BACKUP_S3_ACCESS_KEY_ID and WHELK_SERVER_BACKUP_S3_SECRET_ACCESS_KEY together. A prefix ends in a slash, and a bucket name uses lowercase letters, digits, dots and dashes.".to_string()),
        }
        offsite
    }

    pub fn find(&self, name: &str) -> Option<&Target> {
        self.targets.iter().find(|target| target.name() == name)
    }

    pub fn report(&self) -> serde_json::Value {
        serde_json::json!({
            "targets": self.targets.iter().map(Target::describe).collect::<Vec<_>>(),
            "problems": self.problems,
        })
    }
}

struct Call {
    method: Method,
    url: String,
    body: ResponseBody,
    headers: Vec<(&'static str, String)>,
    payload_sha: String,
}

const EMPTY_SHA: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

fn empty() -> ResponseBody {
    Full::new(Bytes::new())
        .map_err(|never| match never {})
        .boxed()
}

impl Target {
    pub fn name(&self) -> &'static str {
        match self {
            Target::Peer(_) => "peer",
            Target::S3(_) => "s3",
        }
    }

    fn describe(&self) -> serde_json::Value {
        match self {
            Target::Peer(peer) => serde_json::json!({ "name": "peer", "url": peer.url }),
            Target::S3(bucket) => serde_json::json!({
                "name": "s3",
                "endpoint": bucket.endpoint,
                "bucket": bucket.bucket,
                "region": bucket.region,
                "prefix": bucket.prefix,
            }),
        }
    }

    fn url(&self, product: &str, file: Option<&str>) -> String {
        let file = file.map(|f| format!("/{f}")).unwrap_or_default();
        match self {
            Target::Peer(peer) => format!("{}/backups/paired/{product}{file}", peer.url),
            Target::S3(bucket) if file.is_empty() => format!(
                "{}/{}?list-type=2&prefix={}{product}%2F",
                bucket.endpoint,
                bucket.bucket,
                bucket.prefix.replace('/', "%2F")
            ),
            Target::S3(bucket) => format!(
                "{}/{}/{}{product}{file}",
                bucket.endpoint, bucket.bucket, bucket.prefix
            ),
        }
    }

    fn call(&self, method: Method, product: &str, file: Option<&str>) -> Call {
        Call {
            method,
            url: self.url(product, file),
            body: empty(),
            headers: Vec::new(),
            payload_sha: EMPTY_SHA.to_string(),
        }
    }

    async fn send(&self, call: Call) -> Result<Response<Incoming>, String> {
        let uri: Uri = call
            .url
            .parse()
            .map_err(|e| format!("the address is not usable: {e}"))?;
        let host = uri.host().unwrap_or_default().to_string();
        let tls = uri.scheme_str() == Some("https");
        let port = uri.port_u16().unwrap_or(if tls { 443 } else { 80 });
        let authority = uri
            .authority()
            .map(|a| a.as_str().to_string())
            .unwrap_or_default();
        let mut builder = Request::builder()
            .method(call.method)
            .uri(&uri)
            .header(hyper::header::HOST, &authority)
            .header(hyper::header::USER_AGENT, "whelk-server");
        for (name, value) in &call.headers {
            builder = builder.header(*name, value);
        }
        let mut request = builder.body(call.body).map_err(|e| e.to_string())?;
        match self {
            Target::Peer(peer) => {
                request.headers_mut().insert(
                    hyper::header::AUTHORIZATION,
                    format!("Bearer {}", peer.token)
                        .parse()
                        .map_err(|_| "the pairing token is not usable".to_string())?,
                );
            }
            Target::S3(bucket) => bucket.sign(&mut request, &call.payload_sha)?,
        }
        let path = uri
            .path_and_query()
            .map(|p| p.as_str().to_string())
            .unwrap_or_else(|| "/".to_string());
        *request.uri_mut() = path.parse().map_err(|_| "the path is not usable")?;
        let tcp = tokio::time::timeout(
            CONNECT_TIMEOUT,
            tokio::net::TcpStream::connect((host.as_str(), port)),
        )
        .await
        .map_err(|_| format!("timed out connecting to {host}"))?
        .map_err(|e| format!("could not reach {host}: {e}"))?;
        let exchange = async {
            if !tls {
                return exchange(TokioIo::new(tcp), request).await;
            }
            let name = tokio_rustls::rustls::pki_types::ServerName::try_from(host.clone())
                .map_err(|_| format!("{host} is not a valid name for TLS"))?
                .to_owned();
            let stream = tokio_rustls::TlsConnector::from(crate::proxy::tls_config())
                .connect(name, tcp)
                .await
                .map_err(|e| format!("the TLS handshake with {host} failed: {e}"))?;
            exchange(TokioIo::new(stream), request).await
        };
        tokio::time::timeout(REQUEST_TIMEOUT, exchange)
            .await
            .map_err(|_| {
                format!(
                    "{host} did not answer within {} hours",
                    REQUEST_TIMEOUT.as_secs() / 3600
                )
            })?
    }

    async fn expect(&self, call: Call, what: &str) -> Result<Response<Incoming>, String> {
        let response = self.send(call).await?;
        if response.status().is_success() {
            return Ok(response);
        }
        let status = response.status();
        let text = read_capped(response.into_body(), 4096).await;
        let code = between(&text, "<Code>", "</Code>")
            .or_else(|| {
                serde_json::from_str::<serde_json::Value>(&text)
                    .ok()
                    .and_then(|v| v["error"].as_str().map(str::to_string))
            })
            .map(|why| format!(": {why}"))
            .unwrap_or_default();
        Err(format!(
            "the {} target answered {status} to the {what}{code}",
            self.name()
        ))
    }

    async fn put(&self, product: &str, dir: &Path, entry: &Entry) -> Result<(), String> {
        let mut call = self.call(Method::PUT, product, Some(&entry.file));
        call.body = file_body(dir.join(&entry.file));
        call.payload_sha = entry.sha256.clone();
        call.headers = vec![
            ("content-length", entry.bytes.to_string()),
            ("content-type", "application/octet-stream".to_string()),
        ];
        match self {
            Target::Peer(_) => {
                call.headers.push((SHA_HEADER, entry.sha256.clone()));
                call.headers
                    .push((STORED_HEADER, entry.stored_at.to_string()));
            }
            Target::S3(_) => {
                call.headers
                    .push(("x-amz-meta-sha256", entry.sha256.clone()));
                call.headers
                    .push(("x-amz-meta-stored-at", entry.stored_at.to_string()));
            }
        }
        self.expect(call, &format!("upload of {}", entry.file))
            .await
            .map(drop)
    }

    async fn get(&self, product: &str, file: &str) -> Result<(String, u64, Incoming), String> {
        let call = self.call(Method::GET, product, Some(file));
        let response = self.expect(call, &format!("download of {file}")).await?;
        let (sha, stored) = match self {
            Target::Peer(_) => (SHA_HEADER, STORED_HEADER),
            Target::S3(_) => ("x-amz-meta-sha256", "x-amz-meta-stored-at"),
        };
        let read = |name: &str| {
            response
                .headers()
                .get(name)
                .and_then(|v| v.to_str().ok())
                .map(str::to_string)
        };
        let claimed = read(sha).filter(|s| s.len() == 64).ok_or_else(|| {
            format!(
                "the {} target gave no SHA-256 for {file}, so the copy cannot be checked",
                self.name()
            )
        })?;
        let stored_at = read(stored)
            .and_then(|v| v.parse().ok())
            .unwrap_or_else(now);
        Ok((claimed, stored_at, response.into_body()))
    }

    async fn list(&self, product: &str) -> Result<Vec<String>, String> {
        let call = self.call(Method::GET, product, None);
        let response = self.expect(call, "listing").await?;
        let text = read_capped(response.into_body(), 4 * 1024 * 1024).await;
        let names: Vec<String> = match self {
            Target::Peer(_) => serde_json::from_str::<serde_json::Value>(&text)
                .ok()
                .and_then(|v| v["archives"].as_array().cloned())
                .unwrap_or_default()
                .iter()
                .filter_map(|a| a["file"].as_str().map(str::to_string))
                .collect(),
            Target::S3(bucket) => {
                let prefix = format!("{}{product}/", bucket.prefix);
                text.split("<Key>")
                    .skip(1)
                    .filter_map(|part| part.split_once("</Key>"))
                    .filter_map(|(key, _)| key.strip_prefix(&prefix).map(str::to_string))
                    .collect()
            }
        };
        Ok(names.into_iter().filter(|n| is_archive_name(n)).collect())
    }

    async fn delete(&self, product: &str, file: &str) -> Result<(), String> {
        let call = self.call(Method::DELETE, product, Some(file));
        self.expect(call, &format!("removal of {file}"))
            .await
            .map(drop)
    }
}

impl Bucket {
    fn sign(&self, request: &mut Request<ResponseBody>, payload_sha: &str) -> Result<(), String> {
        use aws_sigv4::http_request::{
            sign, PayloadChecksumKind, PercentEncodingMode, SignableBody, SignableRequest,
            SigningSettings, UriPathNormalizationMode,
        };
        let identity: aws_smithy_runtime_api::client::identity::Identity =
            aws_credential_types::Credentials::new(
                &self.access_key,
                &self.secret_key,
                None,
                None,
                "whelk-server",
            )
            .into();
        let mut settings = SigningSettings::default();
        settings.payload_checksum_kind = PayloadChecksumKind::XAmzSha256;
        settings.percent_encoding_mode = PercentEncodingMode::Single;
        settings.uri_path_normalization_mode = UriPathNormalizationMode::Disabled;
        let params = aws_sigv4::sign::v4::SigningParams::builder()
            .identity(&identity)
            .region(&self.region)
            .name("s3")
            .time(SystemTime::now())
            .settings(settings)
            .build()
            .map_err(|e| format!("the S3 request could not be signed: {e}"))?
            .into();
        let headers: Vec<(String, String)> = request
            .headers()
            .iter()
            .filter_map(|(k, v)| Some((k.as_str().to_string(), v.to_str().ok()?.to_string())))
            .collect();
        let uri = request.uri().to_string();
        let signable = SignableRequest::new(
            request.method().as_str(),
            uri,
            headers.iter().map(|(k, v)| (k.as_str(), v.as_str())),
            SignableBody::Precomputed(payload_sha.to_string()),
        )
        .map_err(|e| format!("the S3 request could not be signed: {e}"))?;
        let (instructions, _) = sign(signable, &params)
            .map_err(|e| format!("the S3 request could not be signed: {e}"))?
            .into_parts();
        instructions.apply_to_request_http1x(request);
        Ok(())
    }
}

async fn exchange<I>(io: I, request: Request<ResponseBody>) -> Result<Response<Incoming>, String>
where
    I: hyper::rt::Read + hyper::rt::Write + Unpin + Send + 'static,
{
    let (mut sender, connection) = hyper::client::conn::http1::handshake(io)
        .await
        .map_err(|e| e.to_string())?;
    tokio::spawn(async move {
        let _ = connection.await;
    });
    sender
        .send_request(request)
        .await
        .map_err(|e| e.to_string())
}

async fn read_capped(mut body: Incoming, cap: usize) -> String {
    let mut bytes = Vec::new();
    while let Some(Ok(frame)) = body.frame().await {
        if let Some(data) = frame.data_ref() {
            bytes.extend_from_slice(data);
            if bytes.len() > cap {
                bytes.truncate(cap);
                break;
            }
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

fn between(text: &str, open: &str, close: &str) -> Option<String> {
    let (_, rest) = text.split_once(open)?;
    Some(rest.split_once(close)?.0.to_string())
}

async fn hash_body(mut body: Incoming) -> Result<String, String> {
    let mut digest = ring::digest::Context::new(&ring::digest::SHA256);
    while let Some(frame) = body.frame().await {
        let frame = frame.map_err(|e| format!("the copy stopped before its end: {e}"))?;
        if let Some(data) = frame.data_ref() {
            digest.update(data);
        }
    }
    Ok(hex(digest.finish().as_ref()))
}

async fn copy_and_verify(target: &Target, shelf: &Shelf, entry: &Entry) -> Result<(), String> {
    target.put(&shelf.product, &shelf.dir, entry).await?;
    let (claimed, _, body) = target.get(&shelf.product, &entry.file).await?;
    let actual = hash_body(body).await?;
    if claimed != entry.sha256 || actual != entry.sha256 {
        return Err(format!(
            "the copy of {} on the {} target has SHA-256 {actual} and records {claimed}, not {}. It is not trusted",
            entry.file,
            target.name(),
            entry.sha256
        ));
    }
    Ok(())
}

pub async fn forward(shelf: &Shelf, offsite: &Offsite) {
    for target in &offsite.targets {
        let name = target.name();
        let kept = list(&shelf.dir);
        for entry in kept
            .iter()
            .filter(|e| e.copies.get(name).map(String::as_str) != Some(VERIFIED))
        {
            let outcome = copy_and_verify(target, shelf, entry).await;
            let state = match &outcome {
                Ok(()) => VERIFIED.to_string(),
                Err(why) => {
                    crate::log_warn!(
                        "the off-host copy of {} for product {} failed: {why}. This server tries it again within the hour.",
                        entry.file,
                        shelf.product
                    );
                    format!("failed: {why}")
                }
            };
            let mut entry = entry.clone();
            if list(&shelf.dir)
                .iter()
                .any(|e| e.file == entry.file && e.sha256 == entry.sha256)
            {
                entry.copies.insert(name.to_string(), state);
                let _ = write_meta(&shelf.dir, &entry);
            }
        }
        let Ok(remote) = target.list(&shelf.product).await else {
            continue;
        };
        let kept: Vec<String> = list(&shelf.dir).into_iter().map(|e| e.file).collect();
        for file in remote.iter().filter(|f| !kept.contains(f)) {
            if let Err(why) = target.delete(&shelf.product, file).await {
                crate::log_warn!("an old off-host copy was not removed: {why}");
            }
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Restored {
    pub restored: Vec<String>,
    pub refused: Vec<String>,
}

pub async fn restore(shelf: &Shelf, target: &Target) -> Result<Restored, String> {
    let mut outcome = Restored::default();
    let held: Vec<String> = list(&shelf.dir).into_iter().map(|e| e.file).collect();
    for file in target.list(&shelf.product).await? {
        if held.contains(&file) {
            continue;
        }
        let fetched = async {
            let (claimed, stored_at, body) = target.get(&shelf.product, &file).await?;
            let copies = BTreeMap::from([(target.name().to_string(), VERIFIED.to_string())]);
            receive(
                &shelf.dir,
                &file,
                body,
                Some(&claimed),
                stored_at,
                copies,
                shelf.max_bytes,
            )
            .await
            .map_err(|refusal| refusal.why().to_string())
        };
        match fetched.await {
            Ok(_) => outcome.restored.push(file),
            Err(why) => outcome.refused.push(why),
        }
    }
    prune_only(&shelf.dir, shelf.keep, |file| {
        !held.contains(&file.to_string())
    });
    Ok(outcome)
}

fn no_shelf(name: &str) -> Response<ResponseBody> {
    json(
        StatusCode::NOT_FOUND,
        serde_json::json!({ "error": format!("no product named {name:?} on this server has a backup section in its manifest. Add \"backup\" to the manifest with `whelk server product add`.") }),
    )
}

pub fn admin_list(products: &Products, name: &str) -> Response<ResponseBody> {
    match products.backup_shelf(name) {
        Some(shelf) => listing(&list(&shelf.dir)),
        None => no_shelf(name),
    }
}

pub async fn admin_restore(
    products: &Products,
    name: &str,
    body: &serde_json::Value,
) -> Response<ResponseBody> {
    let Some(shelf) = products.backup_shelf(name) else {
        return no_shelf(name);
    };
    let offsite = products.offsite();
    let from = body["from"].as_str().unwrap_or_default();
    let Some(target) = offsite.find(from) else {
        return json(
            StatusCode::BAD_REQUEST,
            serde_json::json!({ "error": format!("{from:?} is not an off-host target of this server. Name \"peer\" or \"s3\", and set its settings first (`whelk server backup` lists them).") }),
        );
    };
    let lock = products.backup_lock(name);
    let _held = lock.lock().await;
    match restore(&shelf, target).await {
        Ok(outcome) if outcome.refused.is_empty() => {
            json(StatusCode::OK, serde_json::json!(outcome))
        }
        Ok(outcome) => json(StatusCode::BAD_GATEWAY, serde_json::json!(outcome)),
        Err(why) => json(StatusCode::BAD_GATEWAY, serde_json::json!({ "error": why })),
    }
}

pub fn admin_report(products: &Products) -> Response<ResponseBody> {
    let mut report = products.offsite().report();
    report["paired"] = serde_json::json!(products
        .root_dir()
        .map(|root| paired_sources(&root))
        .unwrap_or_default());
    json(StatusCode::OK, report)
}

pub fn admin_pair(products: &Products, body: &serde_json::Value) -> Response<ResponseBody> {
    let Some(root) = products.root_dir() else {
        return json(
            StatusCode::SERVICE_UNAVAILABLE,
            serde_json::json!({ "error": "this server has no products directory configured." }),
        );
    };
    let source = body["source"].as_str().unwrap_or_default();
    match pair(&root, source) {
        Ok(token) => {
            crate::log_info!("paired the source {source} as a backup target");
            json(
                StatusCode::CREATED,
                serde_json::json!({ "source": source, "token": token }),
            )
        }
        Err(refusal) => refusal.response(),
    }
}

pub async fn retry_forever(products: Products) {
    loop {
        tokio::time::sleep(RETRY_EVERY).await;
        for shelf in products.backup_shelves() {
            products.forward_backups(shelf);
        }
    }
}

#[derive(Default)]
pub struct Courier {
    offsite: OnceLock<Arc<Offsite>>,
    locks: Mutex<BTreeMap<String, Arc<tokio::sync::Mutex<()>>>>,
}

impl Courier {
    pub fn set(&self, offsite: Offsite) {
        let _ = self.offsite.set(Arc::new(offsite));
    }

    pub fn offsite(&self) -> Arc<Offsite> {
        self.offsite.get().cloned().unwrap_or_default()
    }

    pub fn lock(&self, product: &str) -> Arc<tokio::sync::Mutex<()>> {
        self.locks
            .lock_recover()
            .entry(product.to_string())
            .or_default()
            .clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "whelk-backup-{tag}-{}-{}",
            std::process::id(),
            now()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    fn put(dir: &Path, file: &str, stored_at: u64) {
        private_dir(dir).unwrap();
        std::fs::write(dir.join(file), file).unwrap();
        let entry = Entry {
            file: file.to_string(),
            sha256: hex(ring::digest::digest(&ring::digest::SHA256, file.as_bytes()).as_ref()),
            bytes: file.len() as u64,
            stored_at,
            copies: BTreeMap::new(),
        };
        write_meta(dir, &entry).unwrap();
    }

    #[test]
    fn an_archive_name_is_a_plain_file_name() {
        assert!(is_archive_name("2026-10-03T00-00.tar.sealed"));
        for bad in [
            "",
            ".hidden",
            "a/b",
            "../x",
            "x.json",
            "x.part",
            "a b",
            &"x".repeat(129),
        ] {
            assert!(!is_archive_name(bad), "{bad:?} must be refused");
        }
    }

    #[test]
    fn the_newest_archives_are_kept_and_the_rest_removed() {
        let dir = temp("keep");
        for (at, file) in [(1, "a"), (3, "c"), (2, "b"), (4, "d")] {
            put(&dir, file, at);
        }
        assert_eq!(prune(&dir, 2), ["b", "a"]);
        let kept: Vec<String> = list(&dir).into_iter().map(|e| e.file).collect();
        assert_eq!(kept, ["d", "c"]);
        assert!(!dir.join("a").exists() && !dir.join("a.json").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_restore_never_removes_an_archive_that_was_already_held() {
        let dir = temp("held");
        for (at, file) in [(1, "a"), (2, "b")] {
            put(&dir, file, at);
        }
        let held: Vec<String> = list(&dir).into_iter().map(|e| e.file).collect();
        for (at, file) in [(9, "x"), (8, "y"), (7, "z")] {
            put(&dir, file, at);
        }
        let removed = prune_only(&dir, 2, |file| !held.contains(&file.to_string()));
        assert_eq!(removed, ["z"]);
        let kept: Vec<String> = list(&dir).into_iter().map(|e| e.file).collect();
        assert_eq!(kept, ["x", "y", "b", "a"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_changed_archive_on_disk_is_not_served() {
        let dir = temp("tamper");
        put(&dir, "x", 1);
        assert!(verified(&dir, "x").await.is_ok());
        std::fs::write(dir.join("x"), "y").unwrap();
        let refusal = verified(&dir, "x").await.unwrap_err();
        assert_eq!(refusal.status(), StatusCode::UNPROCESSABLE_ENTITY);
        assert!(refusal.why().contains("changed on disk"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn pairing_makes_a_token_that_names_its_source_only() {
        let root = temp("pair");
        let token = pair(&root, "primary").unwrap();
        assert_eq!(token.len(), 64);
        assert_eq!(paired_source(&root, &token).as_deref(), Some("primary"));
        assert_eq!(paired_source(&root, &"0".repeat(64)), None);
        assert!(pair(&root, "../x").is_err());
        assert_eq!(paired_sources(&root), ["primary"]);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_target_is_used_only_when_it_is_whole() {
        let peer = |url: &str, token: &str| {
            let (url, token) = (url.to_string(), token.to_string());
            Offsite::from_lookup(move |name| match name {
                "BACKUP_PEER_URL" => Some(url.clone()),
                "BACKUP_PEER_TOKEN" => Some(token.clone()),
                _ => None,
            })
        };
        let good = peer("http://second:41235/", &"a".repeat(64));
        assert_eq!(good.targets.len(), 1);
        assert_eq!(
            good.targets[0].url("app", Some("f")),
            "http://second:41235/backups/paired/app/f"
        );
        assert!(good.problems.is_empty());
        for bad in [
            peer("second:41235", &"a".repeat(64)),
            peer("http://second/x", &"a".repeat(64)),
            peer("http://second", "short"),
        ] {
            assert!(bad.targets.is_empty());
            assert_eq!(bad.problems.len(), 1);
        }
        let half =
            Offsite::from_lookup(|name| (name == "BACKUP_S3_BUCKET").then(|| "b".to_string()));
        assert!(half.targets.is_empty() && half.problems[0].contains("S3"));
        assert!(Offsite::from_lookup(|_| None).problems.is_empty());
    }

    #[test]
    fn the_report_names_no_secret() {
        let offsite = Offsite::from_lookup(|name| {
            Some(match name {
                "BACKUP_PEER_URL" => "http://second:41235".to_string(),
                "BACKUP_PEER_TOKEN" => "f".repeat(64),
                "BACKUP_S3_ENDPOINT" => "https://s3.example".to_string(),
                "BACKUP_S3_BUCKET" => "backups".to_string(),
                "BACKUP_S3_ACCESS_KEY_ID" => "AKIDSECRETID".to_string(),
                "BACKUP_S3_SECRET_ACCESS_KEY" => "the-secret-key".to_string(),
                _ => return None,
            })
        });
        assert_eq!(offsite.targets.len(), 2);
        let text = offsite.report().to_string();
        for secret in [
            "f".repeat(64),
            "AKIDSECRETID".to_string(),
            "the-secret-key".to_string(),
        ] {
            assert!(!text.contains(&secret), "{text}");
        }
        assert_eq!(
            offsite.targets[1].url("app", None),
            "https://s3.example/backups?list-type=2&prefix=whelk%2Fapp%2F"
        );
    }
}
