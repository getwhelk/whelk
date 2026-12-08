use std::path::{Path, PathBuf};

use bytes::Bytes;
use http_body_util::{BodyExt, Full, StreamBody};
use hyper::body::{Frame, Incoming};
use hyper::{Method, Request, Response, StatusCode};
use serde::Deserialize;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_stream::wrappers::ReceiverStream;

use crate::git_mirror::{make_private_dir, size_of};
use crate::http::ResponseBody;
use crate::products::MirrorTarget;

const MEDIA_TYPE: &str = "application/vnd.git-lfs+json";
const BATCH_BODY_CAP: usize = 4 * 1024 * 1024;
const TEMP_DIR: &str = "tmp";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Batch,
    Verify,
    Upload { oid: String, size: u64 },
    Download { oid: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LfsCall {
    pub repo: String,
    pub action: Action,
}

fn is_oid(text: &str) -> bool {
    text.len() == 64
        && text
            .chars()
            .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c))
}

pub fn parse(method: &Method, rest: &[&str]) -> Option<LfsCall> {
    let (first, tail) = rest.split_first()?;
    let repo = first.strip_suffix(".git")?.to_string();
    let action = match (method, tail) {
        (&Method::POST, ["info", "lfs", "objects", "batch"]) => Action::Batch,
        (&Method::POST, ["info", "lfs", "objects", "verify"]) => Action::Verify,
        (&Method::PUT, ["info", "lfs", "objects", oid, size]) if is_oid(oid) => Action::Upload {
            oid: oid.to_string(),
            size: size.parse().ok()?,
        },
        (&Method::GET, ["info", "lfs", "objects", oid]) if is_oid(oid) => Action::Download {
            oid: oid.to_string(),
        },
        _ => return None,
    };
    Some(LfsCall { repo, action })
}

pub fn object_path(lfs: &Path, oid: &str) -> PathBuf {
    lfs.join(&oid[..2]).join(&oid[2..4]).join(oid)
}

fn stored_size(lfs: &Path, oid: &str) -> Option<u64> {
    std::fs::metadata(object_path(lfs, oid))
        .ok()
        .filter(|m| m.is_file())
        .map(|m| m.len())
}

fn answer(status: StatusCode, value: serde_json::Value) -> Response<ResponseBody> {
    Response::builder()
        .status(status)
        .header(hyper::header::CONTENT_TYPE, MEDIA_TYPE)
        .body(
            Full::new(Bytes::from(value.to_string()))
                .map_err(|never| match never {})
                .boxed(),
        )
        .expect("valid LFS response")
}

fn refuse(status: StatusCode, message: String) -> Response<ResponseBody> {
    answer(status, serde_json::json!({ "message": message }))
}

pub fn stored_bytes(lfs: &Path) -> u64 {
    size_of(lfs).saturating_sub(size_of(&lfs.join(TEMP_DIR)))
}

pub fn sweep_partial_uploads(products_root: &Path) -> usize {
    let mut swept = 0;
    let products = std::fs::read_dir(products_root)
        .into_iter()
        .flatten()
        .flatten();
    for product in products {
        let repos = std::fs::read_dir(product.path().join(crate::products::MIRROR_LFS_DIR));
        for repo in repos.into_iter().flatten().flatten() {
            let temps = std::fs::read_dir(repo.path().join(TEMP_DIR));
            for temp in temps.into_iter().flatten().flatten() {
                if std::fs::remove_file(temp.path()).is_ok() {
                    swept += 1;
                }
            }
        }
    }
    swept
}

struct PartialUpload {
    path: PathBuf,
    kept: bool,
}

impl Drop for PartialUpload {
    fn drop(&mut self) {
        if !self.kept {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

async fn used_bytes(target: &MirrorTarget) -> u64 {
    let repo = target.root.join(format!("{}.git", target.repo));
    let lfs = target.lfs.clone();
    tokio::task::spawn_blocking(move || size_of(&repo) + stored_bytes(&lfs))
        .await
        .unwrap_or(u64::MAX)
}

fn over_cap(target: &MirrorTarget, used: u64, adding: u64) -> Option<Response<ResponseBody>> {
    (used.saturating_add(adding) > target.max_bytes).then(|| {
        refuse(
            StatusCode::PAYLOAD_TOO_LARGE,
            format!(
                "the mirror {} of the product {} holds {used} bytes with its LFS objects, and {adding} more bytes would pass its cap of {} bytes. Raise mirror.max_repo_mb in the product manifest.",
                target.repo, target.product, target.max_bytes
            ),
        )
    })
}

pub async fn serve(
    target: MirrorTarget,
    call: LfsCall,
    authorization: String,
    req: Request<Incoming>,
) -> Response<ResponseBody> {
    match call.action {
        Action::Batch => batch(&target, &authorization, req).await,
        Action::Verify => verify(&target, req).await,
        Action::Upload { oid, size } => upload(&target, &oid, size, req.into_body()).await,
        Action::Download { oid } => download(&target, &oid).await,
    }
}

#[derive(Debug, Deserialize)]
struct BatchRequest {
    operation: String,
    objects: Vec<Pointer>,
    #[serde(default)]
    hash_algo: Option<String>,
}

#[derive(Debug, Deserialize)]
struct Pointer {
    oid: String,
    size: u64,
}

async fn read_json<T: serde::de::DeserializeOwned>(mut body: Incoming) -> Result<T, String> {
    let mut kept = Vec::new();
    while let Some(frame) = body.frame().await {
        let frame = frame.map_err(|e| format!("the request could not be read: {e}."))?;
        if let Ok(data) = frame.into_data() {
            kept.extend_from_slice(&data);
            if kept.len() > BATCH_BODY_CAP {
                return Err(format!(
                    "the request is larger than {BATCH_BODY_CAP} bytes. Send fewer objects in one batch."
                ));
            }
        }
    }
    serde_json::from_slice(&kept)
        .map_err(|e| format!("the request is not a valid Git LFS request: {e}."))
}

fn base_href(headers: &hyper::HeaderMap, target: &MirrorTarget) -> Option<String> {
    let host = headers.get(hyper::header::HOST)?.to_str().ok()?;
    let scheme = match headers
        .get("x-forwarded-proto")
        .and_then(|v| v.to_str().ok())
    {
        Some(proto) if proto.eq_ignore_ascii_case("https") => "https",
        _ => "http",
    };
    Some(format!(
        "{scheme}://{host}/products/{}/git/{}.git/info/lfs/objects",
        target.product, target.repo
    ))
}

async fn batch(
    target: &MirrorTarget,
    authorization: &str,
    req: Request<Incoming>,
) -> Response<ResponseBody> {
    let Some(base) = base_href(req.headers(), target) else {
        return refuse(
            StatusCode::BAD_REQUEST,
            "the request has no Host header. Send one, so the server can name the object routes."
                .to_string(),
        );
    };
    let request: BatchRequest = match read_json(req.into_body()).await {
        Ok(request) => request,
        Err(why) => return refuse(StatusCode::UNPROCESSABLE_ENTITY, why),
    };
    if request
        .hash_algo
        .as_deref()
        .is_some_and(|algo| algo != "sha256")
    {
        return refuse(
            StatusCode::CONFLICT,
            "this mirror keeps LFS objects by sha256 only.".to_string(),
        );
    }
    let header = serde_json::json!({ "Authorization": authorization });
    let upload = match request.operation.as_str() {
        "upload" => true,
        "download" => false,
        other => {
            return refuse(
                StatusCode::UNPROCESSABLE_ENTITY,
                format!("the operation {other:?} is not known. Send upload or download."),
            )
        }
    };
    if upload {
        let adding: u64 = request
            .objects
            .iter()
            .filter(|p| is_oid(&p.oid) && stored_size(&target.lfs, &p.oid) != Some(p.size))
            .map(|p| p.size)
            .fold(0, u64::saturating_add);
        if let Some(refused) = over_cap(target, used_bytes(target).await, adding) {
            return refused;
        }
    }
    let objects: Vec<serde_json::Value> = request
        .objects
        .iter()
        .map(|p| {
            let stored = is_oid(&p.oid)
                .then(|| stored_size(&target.lfs, &p.oid))
                .flatten();
            let actions = match (is_oid(&p.oid), upload, stored == Some(p.size)) {
                (false, _, _) => {
                    return serde_json::json!({
                        "oid": p.oid, "size": p.size,
                        "error": { "code": 422, "message": "the oid is not 64 lowercase hex digits." }
                    })
                }
                (true, true, true) => None,
                (true, true, false) => Some(serde_json::json!({
                    "upload": { "href": format!("{base}/{}/{}", p.oid, p.size), "header": header },
                    "verify": { "href": format!("{base}/verify"), "header": header },
                })),
                (true, false, true) => Some(serde_json::json!({
                    "download": { "href": format!("{base}/{}", p.oid), "header": header },
                })),
                (true, false, false) => {
                    return serde_json::json!({
                        "oid": p.oid, "size": p.size,
                        "error": { "code": 404, "message": "this mirror holds no such object." }
                    })
                }
            };
            let mut object = serde_json::json!({ "oid": p.oid, "size": p.size, "authenticated": true });
            if let Some(actions) = actions {
                object["actions"] = actions;
            }
            object
        })
        .collect();
    answer(
        StatusCode::OK,
        serde_json::json!({ "transfer": "basic", "objects": objects, "hash_algo": "sha256" }),
    )
}

async fn verify(target: &MirrorTarget, req: Request<Incoming>) -> Response<ResponseBody> {
    let pointer: Pointer = match read_json(req.into_body()).await {
        Ok(pointer) => pointer,
        Err(why) => return refuse(StatusCode::UNPROCESSABLE_ENTITY, why),
    };
    if is_oid(&pointer.oid) && stored_size(&target.lfs, &pointer.oid) == Some(pointer.size) {
        answer(StatusCode::OK, serde_json::json!({}))
    } else {
        refuse(
            StatusCode::NOT_FOUND,
            format!(
                "this mirror holds no object {} of {} bytes. Upload it again.",
                pointer.oid, pointer.size
            ),
        )
    }
}

fn private_dirs(dirs: &[&Path]) -> std::io::Result<()> {
    dirs.iter().try_for_each(|dir| make_private_dir(dir))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

async fn upload(
    target: &MirrorTarget,
    oid: &str,
    size: u64,
    body: Incoming,
) -> Response<ResponseBody> {
    if stored_size(&target.lfs, oid) == Some(size) {
        return answer(StatusCode::OK, serde_json::json!({}));
    }
    if let Some(refused) = over_cap(target, used_bytes(target).await, size) {
        return refused;
    }
    let temp_dir = target.lfs.join(TEMP_DIR);
    let made = private_dirs(&[
        target.lfs.parent().unwrap_or(&target.lfs),
        &target.lfs,
        &temp_dir,
    ]);
    if let Err(e) = made {
        return fault(target, e);
    }
    let mut nonce = [0u8; 8];
    let _ = ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut nonce);
    let temp = temp_dir.join(format!("{oid}-{}", hex(&nonce)));
    let mut partial = PartialUpload {
        path: temp.clone(),
        kept: false,
    };
    let kept = receive(&temp, size, body).await;
    let result = match kept {
        Ok((length, digest)) if length == size && digest == oid => keep(&temp, &target.lfs, oid),
        Ok((length, digest)) => Err(Mismatch(format!(
            "the upload is {length} bytes with sha256 {digest}, and the batch request named {size} bytes with sha256 {oid}. The server kept nothing. Upload the object again."
        ))),
        Err(e) => Err(e),
    };
    match result {
        Ok(()) => {
            partial.kept = true;
            answer(StatusCode::OK, serde_json::json!({}))
        }
        Err(Mismatch(why)) => refuse(StatusCode::UNPROCESSABLE_ENTITY, why),
    }
}

struct Mismatch(String);

async fn receive(temp: &Path, size: u64, mut body: Incoming) -> Result<(u64, String), Mismatch> {
    let mut file = open_private(temp).await.map_err(|e| {
        Mismatch(format!(
            "could not write {}: {e}. Check that this server's user can write there.",
            temp.display()
        ))
    })?;
    let mut digest = ring::digest::Context::new(&ring::digest::SHA256);
    let mut length = 0u64;
    while let Some(frame) = body.frame().await {
        let frame =
            frame.map_err(|e| Mismatch(format!("the upload stopped: {e}. Upload it again.")))?;
        let Ok(data) = frame.into_data() else {
            continue;
        };
        length += data.len() as u64;
        if length > size {
            return Err(Mismatch(format!(
                "the upload is larger than the {size} bytes that the batch request named. The server kept nothing."
            )));
        }
        digest.update(&data);
        file.write_all(&data)
            .await
            .map_err(|e| Mismatch(format!("could not write {}: {e}.", temp.display())))?;
    }
    file.sync_all()
        .await
        .map_err(|e| Mismatch(format!("could not write {}: {e}.", temp.display())))?;
    Ok((length, hex(digest.finish().as_ref())))
}

async fn open_private(path: &Path) -> std::io::Result<tokio::fs::File> {
    let mut options = tokio::fs::OpenOptions::new();
    options.create_new(true).write(true);
    #[cfg(unix)]
    options.mode(0o600);
    options.open(path).await
}

fn keep(temp: &Path, lfs: &Path, oid: &str) -> Result<(), Mismatch> {
    let path = object_path(lfs, oid);
    let placed = private_dirs(&[&lfs.join(&oid[..2]), &lfs.join(&oid[..2]).join(&oid[2..4])])
        .and_then(|_| std::fs::rename(temp, &path));
    placed.map_err(|e| {
        Mismatch(format!(
            "could not keep the object in {}: {e}.",
            path.display()
        ))
    })
}

fn fault(target: &MirrorTarget, e: std::io::Error) -> Response<ResponseBody> {
    let why = format!(
        "could not write the LFS store of the mirror {} of the product {} in {}: {e}. Check that this server's user can write there.",
        target.repo,
        target.product,
        target.lfs.display()
    );
    crate::log_warn!("{why}");
    refuse(StatusCode::INTERNAL_SERVER_ERROR, why)
}

async fn download(target: &MirrorTarget, oid: &str) -> Response<ResponseBody> {
    let path = object_path(&target.lfs, oid);
    let (Ok(mut file), Some(length)) = (
        tokio::fs::File::open(&path).await,
        stored_size(&target.lfs, oid),
    ) else {
        return refuse(
            StatusCode::NOT_FOUND,
            "this mirror holds no such object.".to_string(),
        );
    };
    let (sender, receiver) = tokio::sync::mpsc::channel(8);
    tokio::spawn(async move {
        let mut buffer = vec![0u8; 64 * 1024];
        loop {
            let chunk = match file.read(&mut buffer).await {
                Ok(0) => return,
                Ok(read) => Ok(Frame::data(Bytes::copy_from_slice(&buffer[..read]))),
                Err(e) => Err(e),
            };
            let failed = chunk.is_err();
            if sender.send(chunk).await.is_err() || failed {
                return;
            }
        }
    });
    Response::builder()
        .status(StatusCode::OK)
        .header(hyper::header::CONTENT_TYPE, "application/octet-stream")
        .header(hyper::header::CONTENT_LENGTH, length)
        .body(StreamBody::new(ReceiverStream::new(receiver)).boxed())
        .expect("valid download response")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target() -> MirrorTarget {
        MirrorTarget {
            product: "app".into(),
            root: PathBuf::from("/p/app/mirror"),
            lfs: PathBuf::from("/p/app/mirror-lfs"),
            repo: "main".into(),
            allow_rewrite: false,
            max_bytes: 1,
        }
    }

    fn headers(pairs: &[(&'static str, &str)]) -> hyper::HeaderMap {
        let mut map = hyper::HeaderMap::new();
        for (name, value) in pairs {
            map.insert(*name, value.parse().unwrap());
        }
        map
    }

    #[test]
    fn a_direct_request_gets_http_hrefs() {
        assert_eq!(
            base_href(&headers(&[("host", "127.0.0.1:41235")]), &target()).unwrap(),
            "http://127.0.0.1:41235/products/app/git/main.git/info/lfs/objects"
        );
    }

    #[test]
    fn a_request_through_the_ingress_gets_https_hrefs() {
        let forwarded = headers(&[("host", "ci.example.com"), ("x-forwarded-proto", "https")]);
        assert_eq!(
            base_href(&forwarded, &target()).unwrap(),
            "https://ci.example.com/products/app/git/main.git/info/lfs/objects"
        );
    }
}
