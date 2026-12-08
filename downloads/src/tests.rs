use std::cell::RefCell;
use std::collections::HashMap;

use futures_executor::block_on;
use serde_json::{json, Value};

use super::*;

#[derive(Default)]
struct Fake {
    objects: RefCell<HashMap<String, Vec<u8>>>,
    logs: RefCell<Vec<String>>,
    fail: RefCell<bool>,
}

impl Fake {
    fn put(&self, key: &str, bytes: &[u8]) {
        self.objects
            .borrow_mut()
            .insert(key.to_string(), bytes.to_vec());
    }
}

impl Store for Fake {
    async fn get(&self, key: &str) -> Result<Option<Vec<u8>>, String> {
        if *self.fail.borrow() {
            return Err("the store is down".into());
        }
        Ok(self.objects.borrow().get(key).cloned())
    }

    async fn size(&self, key: &str) -> Result<Option<u64>, String> {
        if *self.fail.borrow() {
            return Err("the store is down".into());
        }
        Ok(self
            .objects
            .borrow()
            .get(key)
            .map(|bytes| bytes.len() as u64))
    }

    async fn list(&self, prefix: &str) -> Result<Vec<String>, String> {
        if *self.fail.borrow() {
            return Err("the store is down".into());
        }
        Ok(self
            .objects
            .borrow()
            .keys()
            .filter(|key| key.starts_with(prefix))
            .cloned()
            .collect())
    }

    fn log(&self, line: &str) {
        self.logs.borrow_mut().push(line.to_string());
    }
}

fn call(method: &str, path: &str, fake: &Fake) -> Reply {
    block_on(route(method, path, fake))
}

fn get(path: &str, fake: &Fake) -> Reply {
    call("GET", path, fake)
}

fn manifest_bytes() -> Vec<u8> {
    json!({
        "schemaVersion": 2,
        "mediaType": "application/vnd.oci.image.manifest.v1+json",
        "config": {
            "mediaType": "application/vnd.oci.image.config.v1+json",
            "digest": "sha256:1111111111111111111111111111111111111111111111111111111111111111",
            "size": 7
        },
        "layers": [{
            "mediaType": "application/vnd.oci.image.layer.v1.tar+gzip",
            "digest": "sha256:2222222222222222222222222222222222222222222222222222222222222222",
            "size": 11
        }]
    })
    .to_string()
    .into_bytes()
}

const TAG: &str = "2026.10.0";

fn seed() -> Fake {
    let fake = Fake::default();
    let manifest = manifest_bytes();
    let manifest_digest = digest_of(&manifest);
    let manifest_hex = manifest_digest.strip_prefix("sha256:").unwrap();
    fake.put(
        &format!("oci/whelk-server/manifests/sha256/{manifest_hex}"),
        &manifest,
    );
    fake.put(
        &format!("oci/whelk-server/tags/{TAG}"),
        manifest_digest.as_bytes(),
    );
    fake.put("oci/whelk-server/tags/latest", manifest_digest.as_bytes());

    let layer = b"layer-bytes-here";
    let layer_hex = sha256_hex(layer);
    fake.put(&format!("oci/whelk-server/blobs/sha256/{layer_hex}"), layer);

    let packument = json!({
        "name": "@getwhelk/libwhelk",
        "dist-tags": {"latest": "1.2.3"},
        "versions": {"1.2.3": {
            "name": "@getwhelk/libwhelk",
            "version": "1.2.3",
            "dist": {
                "tarball": "https://downloads.getwhelk.com/@getwhelk/libwhelk/-/libwhelk-1.2.3.tgz",
                "shasum": "deadbeef"
            }
        }}
    })
    .to_string();
    fake.put(
        "npm/@getwhelk/libwhelk/packument.json",
        packument.as_bytes(),
    );
    fake.put(
        "npm/@getwhelk/libwhelk/-/libwhelk-1.2.3.tgz",
        b"tarball-bytes",
    );

    fake.put(
        "server-linux/beta/2026.10.0-1359/whelk-server-linux-x86_64",
        b"server-binary-bytes",
    );
    fake.put(
        "server-linux/beta/latest.json",
        br#"{"version":"2026.10.0-1359"}"#,
    );
    fake
}

#[test]
fn the_ping_is_a_two_hundred_with_the_version_header() {
    let reply = get("/v2/", &seed());
    assert_eq!(reply.status, 200);
    assert_eq!(
        reply.header("docker-distribution-api-version"),
        Some("registry/2.0")
    );
    let reply = get("/v2", &seed());
    assert_eq!(reply.status, 200);
}

#[test]
fn a_manifest_by_tag_carries_its_digest_and_media_type() {
    let reply = get(&format!("/v2/whelk-server/manifests/{TAG}"), &seed());
    assert_eq!(reply.status, 200);
    assert_eq!(
        reply.header("content-type"),
        Some("application/vnd.oci.image.manifest.v1+json")
    );
    assert_eq!(
        reply.header("docker-content-digest"),
        Some(digest_of(&manifest_bytes()).as_str())
    );
    assert_eq!(reply.bytes(), manifest_bytes().as_slice());
}

#[test]
fn the_digest_header_is_the_sha256_of_the_manifest_bytes() {
    let reply = get(&format!("/v2/whelk-server/manifests/{TAG}"), &seed());
    let header = reply.header("docker-content-digest").unwrap().to_string();
    assert_eq!(header, format!("sha256:{}", sha256_hex(reply.bytes())));
}

#[test]
fn a_manifest_by_digest_is_served_from_the_content_addressed_key() {
    let digest = digest_of(&manifest_bytes());
    let reply = get(&format!("/v2/whelk-server/manifests/{digest}"), &seed());
    assert_eq!(reply.status, 200);
    assert_eq!(reply.header("docker-content-digest"), Some(digest.as_str()));
    assert_eq!(reply.bytes(), manifest_bytes().as_slice());
}

#[test]
fn an_unknown_tag_is_a_manifest_unknown() {
    let reply = get("/v2/whelk-server/manifests/does-not-exist", &seed());
    assert_eq!(reply.status, 404);
    assert_eq!(
        reply.json_error_code(),
        Some("MANIFEST_UNKNOWN".to_string())
    );
}

#[test]
fn a_blob_streams_from_its_content_addressed_key() {
    let fake = seed();
    let hex = sha256_hex(b"layer-bytes-here");
    let reply = get(&format!("/v2/whelk-server/blobs/sha256:{hex}"), &fake);
    assert_eq!(reply.status, 200);
    assert_eq!(
        reply.header("docker-content-digest"),
        Some(format!("sha256:{hex}").as_str())
    );
    assert_eq!(reply.header("content-length"), Some("16"));
    assert_eq!(
        reply.stream_key(),
        Some(format!("oci/whelk-server/blobs/sha256/{hex}").as_str())
    );
}

#[test]
fn a_missing_blob_is_a_blob_unknown() {
    let hex = "a".repeat(64);
    let reply = get(&format!("/v2/whelk-server/blobs/sha256:{hex}"), &seed());
    assert_eq!(reply.status, 404);
    assert_eq!(reply.json_error_code(), Some("BLOB_UNKNOWN".to_string()));
}

#[test]
fn a_blob_with_a_bad_digest_is_refused() {
    let reply = get("/v2/whelk-server/blobs/sha256:short", &seed());
    assert_eq!(reply.status, 400);
    assert_eq!(reply.json_error_code(), Some("DIGEST_INVALID".to_string()));
}

#[test]
fn the_tags_list_names_each_tag_in_order() {
    let reply = get("/v2/whelk-server/tags/list", &seed());
    assert_eq!(reply.status, 200);
    assert_eq!(reply.json()["name"], "whelk-server");
    assert_eq!(reply.json()["tags"], json!([TAG, "latest"]));
}

#[test]
fn an_unknown_image_is_a_name_unknown() {
    let hex = "a".repeat(64);
    for path in [
        "/v2/not-an-image/manifests/latest".to_string(),
        format!("/v2/not-an-image/blobs/sha256:{hex}"),
        "/v2/not-an-image/tags/list".to_string(),
    ] {
        let reply = get(&path, &seed());
        assert_eq!(reply.status, 404, "{path}");
        assert_eq!(
            reply.json_error_code(),
            Some("NAME_UNKNOWN".to_string()),
            "{path}"
        );
    }
}

#[test]
fn a_head_request_keeps_the_headers_and_drops_the_body() {
    let reply = call(
        "HEAD",
        &format!("/v2/whelk-server/manifests/{TAG}"),
        &seed(),
    );
    assert_eq!(reply.status, 200);
    assert_eq!(
        reply.header("docker-content-digest"),
        Some(digest_of(&manifest_bytes()).as_str())
    );
    assert_eq!(
        reply.header("content-length"),
        Some(manifest_bytes().len().to_string().as_str())
    );
    assert_eq!(reply.body, Body::Empty);

    let hex = sha256_hex(b"layer-bytes-here");
    let reply = call(
        "HEAD",
        &format!("/v2/whelk-server/blobs/sha256:{hex}"),
        &seed(),
    );
    assert_eq!(reply.status, 200);
    assert_eq!(reply.header("content-length"), Some("16"));
    assert_eq!(reply.body, Body::Empty);
}

#[test]
fn the_npm_packument_is_served_as_json() {
    let reply = get("/@getwhelk/libwhelk", &seed());
    assert_eq!(reply.status, 200);
    assert_eq!(reply.header("content-type"), Some("application/json"));
    assert_eq!(reply.json()["dist-tags"]["latest"], "1.2.3");
    assert_eq!(
        reply.json()["versions"]["1.2.3"]["dist"]["tarball"],
        "https://downloads.getwhelk.com/@getwhelk/libwhelk/-/libwhelk-1.2.3.tgz"
    );
}

#[test]
fn the_npm_packument_answers_the_percent_encoded_scope() {
    let reply = get("/@getwhelk%2flibwhelk", &seed());
    assert_eq!(reply.status, 200);
    assert_eq!(reply.json()["name"], "@getwhelk/libwhelk");
}

#[test]
fn the_npm_tarball_streams_from_its_key() {
    let reply = get("/@getwhelk/libwhelk/-/libwhelk-1.2.3.tgz", &seed());
    assert_eq!(reply.status, 200);
    assert_eq!(reply.header("content-length"), Some("13"));
    assert_eq!(
        reply.stream_key(),
        Some("npm/@getwhelk/libwhelk/-/libwhelk-1.2.3.tgz")
    );
}

#[test]
fn a_missing_npm_package_is_a_clean_404() {
    assert_eq!(get("/@getwhelk/absent", &seed()).status, 404);
    assert_eq!(get("/@other/libwhelk", &seed()).status, 404);
}

#[test]
fn an_existing_artifact_still_streams_through_the_worker() {
    let reply = get(
        "/server-linux/beta/2026.10.0-1359/whelk-server-linux-x86_64",
        &seed(),
    );
    assert_eq!(reply.status, 200);
    assert_eq!(
        reply.stream_key(),
        Some("server-linux/beta/2026.10.0-1359/whelk-server-linux-x86_64")
    );
    assert_eq!(reply.header("content-length"), Some("19"));

    let pointer = get("/server-linux/beta/latest.json", &seed());
    assert_eq!(pointer.status, 200);
    assert_eq!(pointer.header("content-type"), Some("application/json"));
    assert_eq!(pointer.header("cache-control"), Some("public, max-age=300"));
}

#[test]
fn a_missing_artifact_is_a_clean_404() {
    assert_eq!(
        get(
            "/server-linux/beta/9.9.9/whelk-server-linux-x86_64",
            &seed()
        )
        .status,
        404
    );
    assert_eq!(get("/", &seed()).status, 404);
    assert_eq!(get("/server-linux/../secret", &seed()).status, 404);
}

#[test]
fn a_write_method_is_refused() {
    for method in ["PUT", "POST", "DELETE", "PATCH"] {
        let reply = call(method, "/v2/whelk-server/blobs/sha256:x", &seed());
        assert_eq!(reply.status, 405, "{method}");
    }
}

#[test]
fn a_store_failure_is_a_bad_gateway() {
    let fake = seed();
    *fake.fail.borrow_mut() = true;
    let reply = get(&format!("/v2/whelk-server/manifests/{TAG}"), &fake);
    assert_eq!(reply.status, 502);
    assert!(!fake.logs.borrow().is_empty());
}

impl Reply {
    fn json(&self) -> Value {
        serde_json::from_slice(self.bytes()).unwrap_or(Value::Null)
    }

    fn json_error_code(&self) -> Option<String> {
        self.json()
            .get("errors")?
            .get(0)?
            .get("code")?
            .as_str()
            .map(str::to_string)
    }
}
