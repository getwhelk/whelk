use std::collections::HashMap;
use std::convert::Infallible;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::service::service_fn;
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use serde_json::{json, Value};
use tokio::net::{TcpListener, TcpStream};
use whelk_server::lock::LockRecover;

const OPERATOR: &str = "operator-token-for-the-backup-test-0123456789";
const PRODUCT_TOKEN: &str = "5ec7e75ec7e75ec7e75ec7e75ec7e75ec7e75ec7e75ec7e75ec7e75ec7e75ec7";
const ACCESS_KEY: &str = "AKIDWHELKBACKUPTEST";
const SECRET_KEY: &str = "s3-secret-key-that-must-never-be-logged";
const DIGEST: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

fn sha256(data: &[u8]) -> String {
    ring::digest::digest(&ring::digest::SHA256, data)
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn hmac(key: &[u8], data: &str) -> Vec<u8> {
    let key = ring::hmac::Key::new(ring::hmac::HMAC_SHA256, key);
    ring::hmac::sign(&key, data.as_bytes()).as_ref().to_vec()
}

type Object = (Vec<u8>, String, String);

#[derive(Default)]
struct Bucket {
    objects: Mutex<HashMap<String, Object>>,
    signed: AtomicUsize,
    refused: AtomicUsize,
    tamper: AtomicBool,
}

fn signature_holds(parts: &hyper::http::request::Parts, payload: &[u8]) -> bool {
    let header = |name: &str| {
        parts
            .headers
            .get(name)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_string()
    };
    let auth = header("authorization");
    let Some(fields) = auth.strip_prefix("AWS4-HMAC-SHA256 ") else {
        return false;
    };
    let field = |name: &str| {
        fields
            .split(", ")
            .find_map(|f| f.strip_prefix(name))
            .unwrap_or("")
            .to_string()
    };
    let credential = field("Credential=");
    let signed_headers = field("SignedHeaders=");
    let signature = field("Signature=");
    let scope: Vec<&str> = credential.splitn(2, '/').collect();
    if scope.len() != 2 || scope[0] != ACCESS_KEY {
        return false;
    }
    let payload_hash = header("x-amz-content-sha256");
    if parts.method == Method::PUT && payload_hash != sha256(payload) {
        return false;
    }
    let mut query: Vec<&str> = parts
        .uri
        .query()
        .map(|q| q.split('&').collect())
        .unwrap_or_default();
    query.sort();
    let canonical_headers: String = signed_headers
        .split(';')
        .map(|name| format!("{name}:{}\n", header(name).trim()))
        .collect();
    let canonical = format!(
        "{}\n{}\n{}\n{canonical_headers}\n{signed_headers}\n{payload_hash}",
        parts.method,
        parts.uri.path(),
        query.join("&"),
    );
    let amz_date = header("x-amz-date");
    let to_sign = format!(
        "AWS4-HMAC-SHA256\n{amz_date}\n{}\n{}",
        scope[1],
        sha256(canonical.as_bytes())
    );
    let pieces: Vec<&str> = scope[1].split('/').collect();
    let mut key = format!("AWS4{SECRET_KEY}").into_bytes();
    for piece in &pieces[..4] {
        key = hmac(&key, piece);
    }
    let expected: String = hmac(&key, &to_sign)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    pieces[2] == "s3" && pieces[3] == "aws4_request" && expected == signature
}

async fn answer(bucket: Arc<Bucket>, req: Request<Incoming>) -> Response<Full<Bytes>> {
    let (parts, body) = req.into_parts();
    let payload = body.collect().await.unwrap().to_bytes().to_vec();
    let reply = |status: u16, body: Vec<u8>| {
        Response::builder()
            .status(status)
            .body(Full::new(Bytes::from(body)))
            .unwrap()
    };
    if !signature_holds(&parts, &payload) {
        bucket.refused.fetch_add(1, Ordering::SeqCst);
        return reply(
            403,
            b"<Error><Code>SignatureDoesNotMatch</Code></Error>".to_vec(),
        );
    }
    bucket.signed.fetch_add(1, Ordering::SeqCst);
    let key = parts.uri.path().to_string();
    let mut objects = bucket.objects.lock_recover();
    match parts.method {
        Method::PUT => {
            let meta = |name: &str| parts.headers[name].to_str().unwrap().to_string();
            objects.insert(
                key,
                (
                    payload,
                    meta("x-amz-meta-sha256"),
                    meta("x-amz-meta-stored-at"),
                ),
            );
            reply(200, Vec::new())
        }
        Method::GET if parts.uri.query().is_some() => {
            let mut keys: Vec<&String> = objects.keys().collect();
            keys.sort();
            let listed: String = keys
                .iter()
                .map(|k| {
                    format!(
                        "<Contents><Key>{}</Key></Contents>",
                        k.trim_start_matches("/backups/")
                    )
                })
                .collect();
            reply(
                200,
                format!("<ListBucketResult>{listed}</ListBucketResult>").into_bytes(),
            )
        }
        Method::GET => match objects.get(&key) {
            Some((data, sha, stored)) => {
                let mut data = data.clone();
                if bucket.tamper.load(Ordering::SeqCst) {
                    data.push(b'!');
                }
                Response::builder()
                    .status(200)
                    .header("x-amz-meta-sha256", sha)
                    .header("x-amz-meta-stored-at", stored)
                    .body(Full::new(Bytes::from(data)))
                    .unwrap()
            }
            None => reply(404, b"<Error><Code>NoSuchKey</Code></Error>".to_vec()),
        },
        Method::DELETE => {
            objects.remove(&key);
            reply(204, Vec::new())
        }
        _ => reply(405, Vec::new()),
    }
}

async fn spawn_bucket() -> (String, Arc<Bucket>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let bucket = Arc::new(Bucket::default());
    let shared = bucket.clone();
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let bucket = shared.clone();
            tokio::spawn(async move {
                let service = service_fn(move |req| {
                    let bucket = bucket.clone();
                    async move { Ok::<_, Infallible>(answer(bucket, req).await) }
                });
                let _ = hyper::server::conn::http1::Builder::new()
                    .serve_connection(TokioIo::new(stream), service)
                    .await;
            });
        }
    });
    (format!("http://{addr}"), bucket)
}

struct Server {
    child: Child,
    port: u16,
    root: PathBuf,
    log: PathBuf,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "whelk-backup-it-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn host_product(root: &Path) {
    let dir = root.join("app");
    std::fs::create_dir_all(&dir).unwrap();
    let manifest = json!({
        "name": "app",
        "service": { "image": format!("ghcr.io/example/app@sha256:{DIGEST}") },
        "backup": { "keep": 2 },
    });
    std::fs::write(dir.join("product.json"), manifest.to_string()).unwrap();
    std::fs::write(dir.join("server.token"), PRODUCT_TOKEN).unwrap();
}

async fn start(tag: &str, env: &[(&str, String)]) -> Server {
    let home = scratch(tag);
    let root = home.join("products");
    host_product(&root);
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let log = home.join("stderr.log");
    let child = Command::new(env!("CARGO_BIN_EXE_whelk-server"))
        .env_clear()
        .env("HOME", &home)
        .env("PATH", "/usr/bin:/bin")
        .env("WHELK_SERVER_TOKEN", OPERATOR)
        .env("WHELK_SERVER_PORT", port.to_string())
        .env("WHELK_SERVER_LOG", "debug")
        .env("WHELK_ADMIN_ENABLED", "1")
        .env("WHELK_PRODUCTS_ROOT", &root)
        .env("WHELK_SERVER_CONTAINER_RUNTIME", home.join("no-runtime"))
        .envs(env.iter().map(|(k, v)| (*k, v.as_str())))
        .stdout(Stdio::null())
        .stderr(std::fs::File::create(&log).unwrap())
        .spawn()
        .unwrap();
    let server = Server {
        child,
        port,
        root,
        log,
    };
    for _ in 0..200 {
        if TcpStream::connect(("127.0.0.1", port)).await.is_ok() {
            return server;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the {tag} server did not listen");
}

async fn call(
    port: u16,
    method: Method,
    path: &str,
    token: Option<&str>,
    headers: &[(&str, &str)],
    body: Vec<u8>,
) -> (StatusCode, hyper::HeaderMap, Vec<u8>) {
    let stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    let (mut sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
        .await
        .unwrap();
    tokio::spawn(connection);
    let mut builder = Request::builder()
        .method(method)
        .uri(path)
        .header("host", format!("127.0.0.1:{port}"));
    if let Some(token) = token {
        builder = builder.header("authorization", format!("Bearer {token}"));
    }
    for (name, value) in headers {
        builder = builder.header(*name, *value);
    }
    let response = sender
        .send_request(builder.body(Full::new(Bytes::from(body))).unwrap())
        .await
        .unwrap();
    let (parts, body) = response.into_parts();
    let bytes = body.collect().await.unwrap().to_bytes().to_vec();
    (parts.status, parts.headers, bytes)
}

async fn get_json(port: u16, path: &str, token: &str) -> Value {
    let (status, _, body) = call(port, Method::GET, path, Some(token), &[], Vec::new()).await;
    assert_eq!(status, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
    serde_json::from_slice(&body).unwrap()
}

async fn store(port: u16, file: &str, data: &[u8]) -> StatusCode {
    let sha = sha256(data);
    let path = format!("/products/app/backups/{file}");
    let headers = [("x-whelk-sha256", sha.as_str())];
    call(
        port,
        Method::PUT,
        &path,
        Some(PRODUCT_TOKEN),
        &headers,
        data.to_vec(),
    )
    .await
    .0
}

fn archives(listing: &Value) -> Vec<String> {
    listing["archives"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["file"].as_str().unwrap().to_string())
        .collect()
}

async fn wait_for(what: &str, mut done: impl AsyncFnMut() -> bool) {
    for _ in 0..200 {
        if done().await {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("timed out waiting for {what}");
}

async fn restore(port: u16, from: &str) -> (StatusCode, Value) {
    let body = json!({ "from": from }).to_string().into_bytes();
    let (status, _, body) = call(
        port,
        Method::POST,
        "/admin/products/app/restore",
        Some(OPERATOR),
        &[("content-type", "application/json")],
        body,
    )
    .await;
    (status, serde_json::from_slice(&body).unwrap())
}

fn targets(peer: &Server, pair: &str, bucket: &str) -> Vec<(&'static str, String)> {
    vec![
        (
            "WHELK_SERVER_BACKUP_PEER_URL",
            format!("http://127.0.0.1:{}", peer.port),
        ),
        ("WHELK_SERVER_BACKUP_PEER_TOKEN", pair.to_string()),
        ("WHELK_SERVER_BACKUP_S3_ENDPOINT", bucket.to_string()),
        ("WHELK_SERVER_BACKUP_S3_BUCKET", "backups".to_string()),
        (
            "WHELK_SERVER_BACKUP_S3_ACCESS_KEY_ID",
            ACCESS_KEY.to_string(),
        ),
        (
            "WHELK_SERVER_BACKUP_S3_SECRET_ACCESS_KEY",
            SECRET_KEY.to_string(),
        ),
    ]
}

#[tokio::test]
async fn archives_go_off_the_host_and_the_restore_drill_passes_from_each_target() {
    let peer = start("peer", &[]).await;
    let body = json!({ "source": "primary" }).to_string().into_bytes();
    let (status, _, paired) = call(
        peer.port,
        Method::POST,
        "/admin/backups/pair",
        Some(OPERATOR),
        &[],
        body,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let pair: Value = serde_json::from_slice(&paired).unwrap();
    let pair = pair["token"].as_str().unwrap().to_string();
    let (bucket_url, bucket) = spawn_bucket().await;
    let primary = start("primary", &targets(&peer, &pair, &bucket_url)).await;

    let report = get_json(primary.port, "/admin/backups", OPERATOR).await;
    assert_eq!(report["targets"].as_array().unwrap().len(), 2, "{report}");

    let (status, _, _) = call(
        primary.port,
        Method::GET,
        "/products/app/backups",
        Some(OPERATOR),
        &[],
        Vec::new(),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::UNAUTHORIZED,
        "the operator token is not the product's"
    );
    let headers = [("x-whelk-sha256", DIGEST)];
    let (status, _, _) = call(
        primary.port,
        Method::PUT,
        "/products/app/backups/bad.sealed",
        Some(PRODUCT_TOKEN),
        &headers,
        b"x".to_vec(),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "a copy that changed on the way is refused"
    );

    for file in ["one.sealed", "two.sealed", "three.sealed"] {
        assert_eq!(
            store(primary.port, file, file.as_bytes()).await,
            StatusCode::CREATED
        );
        tokio::time::sleep(Duration::from_millis(1100)).await;
    }
    let path = "/products/app/backups";
    wait_for("both copies of each kept archive", async || {
        let listing = get_json(primary.port, path, PRODUCT_TOKEN).await;
        listing["archives"]
            .as_array()
            .unwrap()
            .iter()
            .all(|a| a["copies"]["peer"] == "verified" && a["copies"]["s3"] == "verified")
    })
    .await;
    let listing = get_json(primary.port, path, PRODUCT_TOKEN).await;
    assert_eq!(
        archives(&listing),
        ["three.sealed", "two.sealed"],
        "keep is 2"
    );
    let paired_dir = peer.root.join("_paired/primary/app");
    wait_for("the old copies to leave both targets", async || {
        !paired_dir.join("one.sealed").exists()
            && !bucket
                .objects
                .lock_recover()
                .contains_key("/backups/whelk/app/one.sealed")
    })
    .await;
    assert!(paired_dir.join("three.sealed").exists());
    assert_eq!(bucket.objects.lock_recover().len(), 2);

    let (status, headers, data) = call(
        primary.port,
        Method::GET,
        "/products/app/backups/three.sealed",
        Some(PRODUCT_TOKEN),
        &[],
        Vec::new(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(data, b"three.sealed");
    assert_eq!(headers["x-whelk-sha256"], sha256(b"three.sealed").as_str());

    let fresh = start("fresh", &targets(&peer, &pair, &bucket_url)).await;
    let shelf = fresh.root.join("app/backups");
    for from in ["peer", "s3"] {
        let _ = std::fs::remove_dir_all(&shelf);
        let (status, outcome) = restore(fresh.port, from).await;
        assert_eq!(status, StatusCode::OK, "{from}: {outcome}");
        let (status, _, data) = call(
            fresh.port,
            Method::GET,
            "/products/app/backups/two.sealed",
            Some(PRODUCT_TOKEN),
            &[],
            Vec::new(),
        )
        .await;
        assert_eq!(
            (status, data.as_slice()),
            (StatusCode::OK, &b"two.sealed"[..]),
            "{from}"
        );
        let listing = get_json(fresh.port, path, PRODUCT_TOKEN).await;
        assert_eq!(
            archives(&listing),
            ["three.sealed", "two.sealed"],
            "{from} keeps the order"
        );
    }

    let _ = std::fs::remove_dir_all(&shelf);
    std::fs::create_dir_all(&shelf).unwrap();
    std::fs::write(shelf.join("held.sealed"), b"held").unwrap();
    std::fs::write(
        shelf.join("held.sealed.json"),
        json!({ "file": "held.sealed", "sha256": sha256(b"held"), "bytes": 4, "stored_at": 1 })
            .to_string(),
    )
    .unwrap();
    let (status, outcome) = restore(fresh.port, "peer").await;
    assert_eq!(status, StatusCode::OK, "{outcome}");
    let listing = get_json(fresh.port, path, PRODUCT_TOKEN).await;
    assert_eq!(
        archives(&listing),
        ["three.sealed", "two.sealed", "held.sealed"],
        "a restore never removes an archive that the server already held"
    );

    std::fs::write(paired_dir.join("two.sealed"), "tampered").unwrap();
    bucket.tamper.store(true, Ordering::SeqCst);
    for from in ["peer", "s3"] {
        let _ = std::fs::remove_dir_all(&shelf);
        let (status, outcome) = restore(fresh.port, from).await;
        assert_eq!(status, StatusCode::BAD_GATEWAY, "{from}: {outcome}");
        assert!(
            !outcome["refused"].as_array().unwrap().is_empty(),
            "{from}: {outcome}"
        );
        assert!(
            !shelf.join("two.sealed").exists(),
            "{from}: a tampered copy is not kept"
        );
    }
    assert_eq!(
        store(primary.port, "four.sealed", b"four").await,
        StatusCode::CREATED
    );
    wait_for("the tampered bucket copy to be refused", async || {
        let listing = get_json(primary.port, path, PRODUCT_TOKEN).await;
        listing["archives"][0]["copies"]["s3"]
            .as_str()
            .is_some_and(|state| state.starts_with("failed:") && state.contains("not trusted"))
    })
    .await;

    assert!(bucket.signed.load(Ordering::SeqCst) > 0);
    assert_eq!(
        bucket.refused.load(Ordering::SeqCst),
        0,
        "every request carries a good SigV4 signature"
    );
    for server in [&peer, &primary, &fresh] {
        let log = std::fs::read_to_string(&server.log).unwrap();
        assert!(
            log.lines()
                .any(|line| line.contains(" info  on http://127.0.0.1:")),
            "{log}"
        );
        for secret in [
            OPERATOR,
            PRODUCT_TOKEN,
            pair.as_str(),
            ACCESS_KEY,
            SECRET_KEY,
        ] {
            assert!(!log.contains(secret), "a secret reached the log: {log}");
        }
    }
}
