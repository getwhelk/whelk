use serde_json::{json, Value};

use crate::{digest_of, headers, Body, Reply, Store, IMAGES, OCI_VERSION_HEADER};

const DEFAULT_MANIFEST_TYPE: &str = "application/vnd.oci.image.manifest.v1+json";
const IMMUTABLE: &str = "public, max-age=31536000, immutable";
const SHORT: &str = "public, max-age=300";

pub fn ping() -> Reply {
    let mut out = headers("application/json", "no-store");
    out.push((OCI_VERSION_HEADER.0, OCI_VERSION_HEADER.1.to_string()));
    Reply {
        status: 200,
        headers: out,
        body: Body::Bytes(b"{}".to_vec()),
    }
}

fn error(status: u16, code: &str, message: &str) -> Reply {
    let mut out = headers("application/json", "no-store");
    out.push((OCI_VERSION_HEADER.0, OCI_VERSION_HEADER.1.to_string()));
    let body = json!({"errors": [{"code": code, "message": message}]});
    Reply {
        status,
        headers: out,
        body: Body::Bytes(body.to_string().into_bytes()),
    }
}

fn known_image(name: &str) -> bool {
    IMAGES.contains(&name)
}

fn digest_hex(reference: &str) -> Option<&str> {
    let hex = reference.strip_prefix("sha256:")?;
    if hex.len() == 64
        && hex
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    {
        Some(hex)
    } else {
        None
    }
}

fn is_tag(reference: &str) -> bool {
    let mut bytes = reference.bytes();
    let Some(first) = bytes.next() else {
        return false;
    };
    if !(first.is_ascii_alphanumeric() || first == b'_') {
        return false;
    }
    reference.len() <= 128
        && bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.' || b == b'-')
}

pub async fn route(rest: &str, head: bool, store: &impl Store) -> Reply {
    let parts: Vec<&str> = rest.split('/').collect();
    match parts.as_slice() {
        [name, "manifests", reference] if !name.is_empty() && !reference.is_empty() => {
            manifest(name, reference, head, store).await
        }
        [name, "blobs", digest] if !name.is_empty() && !digest.is_empty() => {
            blob(name, digest, head, store).await
        }
        [name, "tags", "list"] if !name.is_empty() => tags(name, store).await,
        _ => error(404, "NOT_FOUND", "the registry does not serve this path"),
    }
}

async fn resolve_tag(name: &str, tag: &str, store: &impl Store) -> Result<Option<String>, String> {
    let key = format!("oci/{name}/tags/{tag}");
    let Some(bytes) = store.get(&key).await? else {
        return Ok(None);
    };
    let text = String::from_utf8_lossy(&bytes).trim().to_string();
    Ok(digest_hex(&text).map(|hex| hex.to_string()))
}

async fn manifest(name: &str, reference: &str, head: bool, store: &impl Store) -> Reply {
    if !known_image(name) {
        return error(
            404,
            "NAME_UNKNOWN",
            "the registry does not serve this image",
        );
    }
    let (hex, immutable) = if let Some(hex) = digest_hex(reference) {
        (hex.to_string(), true)
    } else if is_tag(reference) {
        match resolve_tag(name, reference, store).await {
            Ok(Some(hex)) => (hex, false),
            Ok(None) => {
                return error(
                    404,
                    "MANIFEST_UNKNOWN",
                    "the registry does not serve this tag",
                )
            }
            Err(problem) => return store_error(store, problem),
        }
    } else {
        return error(
            404,
            "MANIFEST_UNKNOWN",
            "the reference is not a tag or a digest",
        );
    };
    let key = format!("oci/{name}/manifests/sha256/{hex}");
    let bytes = match store.get(&key).await {
        Ok(Some(bytes)) => bytes,
        Ok(None) => {
            return error(
                404,
                "MANIFEST_UNKNOWN",
                "the registry does not serve this manifest",
            )
        }
        Err(problem) => return store_error(store, problem),
    };
    let media_type = media_type_of(&bytes);
    let mut out = headers(&media_type, if immutable { IMMUTABLE } else { SHORT });
    out.push((OCI_VERSION_HEADER.0, OCI_VERSION_HEADER.1.to_string()));
    out.push(("docker-content-digest", digest_of(&bytes)));
    out.push(("content-length", bytes.len().to_string()));
    Reply {
        status: 200,
        headers: out,
        body: if head {
            Body::Empty
        } else {
            Body::Bytes(bytes)
        },
    }
}

fn media_type_of(bytes: &[u8]) -> String {
    serde_json::from_slice::<Value>(bytes)
        .ok()
        .and_then(|value| {
            value
                .get("mediaType")
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .unwrap_or_else(|| DEFAULT_MANIFEST_TYPE.to_string())
}

async fn blob(name: &str, digest: &str, head: bool, store: &impl Store) -> Reply {
    if !known_image(name) {
        return error(
            404,
            "NAME_UNKNOWN",
            "the registry does not serve this image",
        );
    }
    let Some(hex) = digest_hex(digest) else {
        return error(
            400,
            "DIGEST_INVALID",
            "the blob digest is not a sha256 digest",
        );
    };
    let key = format!("oci/{name}/blobs/sha256/{hex}");
    match store.size(&key).await {
        Ok(Some(size)) => {
            let mut out = headers("application/octet-stream", IMMUTABLE);
            out.push((OCI_VERSION_HEADER.0, OCI_VERSION_HEADER.1.to_string()));
            out.push(("docker-content-digest", digest.to_string()));
            out.push(("content-length", size.to_string()));
            Reply {
                status: 200,
                headers: out,
                body: if head { Body::Empty } else { Body::Stream(key) },
            }
        }
        Ok(None) => error(404, "BLOB_UNKNOWN", "the registry does not serve this blob"),
        Err(problem) => store_error(store, problem),
    }
}

async fn tags(name: &str, store: &impl Store) -> Reply {
    if !known_image(name) {
        return error(
            404,
            "NAME_UNKNOWN",
            "the registry does not serve this image",
        );
    }
    let prefix = format!("oci/{name}/tags/");
    let keys = match store.list(&prefix).await {
        Ok(keys) => keys,
        Err(problem) => return store_error(store, problem),
    };
    let mut names: Vec<String> = keys
        .iter()
        .filter_map(|key| key.strip_prefix(&prefix))
        .filter(|tag| !tag.is_empty() && !tag.contains('/'))
        .map(str::to_string)
        .collect();
    names.sort();
    let mut out = headers("application/json", SHORT);
    out.push((OCI_VERSION_HEADER.0, OCI_VERSION_HEADER.1.to_string()));
    let body = json!({"name": name, "tags": names});
    Reply {
        status: 200,
        headers: out,
        body: Body::Bytes(body.to_string().into_bytes()),
    }
}

fn store_error(store: &impl Store, problem: String) -> Reply {
    store.log(&problem);
    error(
        502,
        "UNAVAILABLE",
        "the download store could not be reached",
    )
}
