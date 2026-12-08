use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use http_body_util::{BodyExt, Empty};
use hyper::body::Incoming;
use hyper::{Method, Request, Response, Uri};
use hyper_util::rt::TokioIo;
use serde::{Deserialize, Serialize};
use tokio::io::AsyncWriteExt;
use tokio::net::TcpStream;
use tokio_rustls::rustls;

use crate::lock::LockRecover;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const HEAD_TIMEOUT: Duration = Duration::from_secs(60);
const IDLE_TIMEOUT: Duration = Duration::from_secs(120);
const MAX_REDIRECTS: usize = 5;
const MAX_API_BYTES: usize = 4 * 1024 * 1024;
const MANIFEST: &str = "whelk-manifest.json";
const HF_CACHE_VIEW: &str = ".hf-cache";
const DEFAULT_ENDPOINT: &str = "https://huggingface.co";
const MAX_JOBS: usize = 64;

#[derive(Debug, Clone)]
pub struct StoreConfig {
    pub root: PathBuf,
    pub endpoint: String,
    pub budget_bytes: Option<u64>,
}

impl StoreConfig {
    pub fn from_env() -> Self {
        let root = std::env::var("WHELK_MODEL_DIR")
            .ok()
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
            .map(|value| crate::session::expand_workspace(&value))
            .unwrap_or_else(default_root);
        let endpoint = std::env::var("WHELK_HF_ENDPOINT")
            .ok()
            .map(|value| value.trim().trim_end_matches('/').to_string())
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| DEFAULT_ENDPOINT.to_string());
        let budget_bytes = std::env::var("WHELK_MODEL_DISK_BUDGET_GB")
            .ok()
            .and_then(|value| value.trim().parse::<u64>().ok())
            .filter(|gb| *gb > 0)
            .map(|gb| gb * 1_000_000_000);
        StoreConfig {
            root,
            endpoint,
            budget_bytes,
        }
    }
}

fn default_root() -> PathBuf {
    std::env::var("HOME")
        .map(|home| PathBuf::from(home).join(".whelk/models"))
        .unwrap_or_else(|_| PathBuf::from("models"))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelFile {
    pub path: String,
    pub size: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub git_sha1: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    pub repo: String,
    pub commit: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license: Option<String>,
    pub files: Vec<ModelFile>,
    #[serde(default)]
    pub pulled_at: u64,
}

impl Manifest {
    pub fn total_bytes(&self) -> u64 {
        self.files.iter().map(|file| file.size).sum()
    }
}

pub fn validate_repo(repo: &str) -> Result<(), String> {
    let refuse = || {
        format!(
            "`{repo}` is not a Hugging Face model repo name. Use the `owner/name` form, for example `mlx-community/Qwen3-8B-4bit`."
        )
    };
    let (owner, name) = repo.split_once('/').ok_or_else(refuse)?;
    let part_ok = |part: &str| {
        !part.is_empty()
            && part != "."
            && part != ".."
            && !part.contains("--")
            && part
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    };
    if part_ok(owner) && part_ok(name) {
        Ok(())
    } else {
        Err(refuse())
    }
}

fn validate_revision(revision: &str) -> Result<(), String> {
    let ok = !revision.is_empty()
        && !revision.contains("..")
        && revision
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '/'));
    if ok {
        Ok(())
    } else {
        Err(format!(
            "`{revision}` is not a revision this server accepts. Use a branch, a tag or a commit id."
        ))
    }
}

fn validate_file_path(path: &str) -> Result<(), String> {
    let ok = !path.is_empty()
        && path != MANIFEST
        && !path.starts_with('/')
        && !path.contains('\\')
        && !path.contains('\0')
        && path
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..");
    if ok {
        Ok(())
    } else {
        Err(format!(
            "the repo lists a file named `{path}`, which would land outside the model directory or replace this server's manifest, so the pull is refused. Pull a different repo."
        ))
    }
}

fn is_commit(value: &str) -> bool {
    value.len() == 40 && value.chars().all(|c| c.is_ascii_hexdigit())
}

fn is_hex_of(value: &str, len: usize) -> bool {
    value.len() == len && value.chars().all(|c| c.is_ascii_hexdigit())
}

#[derive(Deserialize)]
struct RevisionInfo {
    sha: Option<String>,
    #[serde(default)]
    siblings: Vec<Sibling>,
    #[serde(default, rename = "cardData")]
    card_data: Option<CardData>,
}

#[derive(Deserialize)]
struct Sibling {
    rfilename: String,
    size: Option<u64>,
    #[serde(rename = "blobId")]
    blob_id: Option<String>,
    lfs: Option<Lfs>,
}

#[derive(Deserialize)]
struct Lfs {
    sha256: String,
    size: u64,
}

#[derive(Deserialize)]
struct CardData {
    license: Option<serde_json::Value>,
}

pub fn parse_revision(repo: &str, body: &[u8], quant: Option<&str>) -> Result<Manifest, String> {
    let info: RevisionInfo = serde_json::from_slice(body).map_err(|e| {
        format!("Hugging Face answered for `{repo}` with a body this server cannot read ({e}).")
    })?;
    let commit = info
        .sha
        .filter(|sha| is_commit(sha))
        .ok_or_else(|| format!("Hugging Face named no commit for `{repo}`, so nothing can be pinned. Check the repo and the revision."))?;
    if info.siblings.is_empty() {
        return Err(format!("`{repo}` at {commit} lists no files."));
    }
    let mut files = Vec::with_capacity(info.siblings.len());
    for sibling in info.siblings {
        validate_file_path(&sibling.rfilename)?;
        let file = match sibling.lfs {
            Some(lfs) if is_hex_of(&lfs.sha256, 64) => ModelFile {
                path: sibling.rfilename,
                size: lfs.size,
                sha256: Some(lfs.sha256.to_ascii_lowercase()),
                git_sha1: None,
            },
            _ => {
                let blob = sibling.blob_id.filter(|id| is_hex_of(id, 40)).ok_or_else(|| {
                    format!(
                        "Hugging Face gave no hash for `{}` in `{repo}`, so it cannot be verified and the pull is refused.",
                        sibling.rfilename
                    )
                })?;
                let size = sibling.size.ok_or_else(|| {
                    format!(
                        "Hugging Face gave no size for `{}` in `{repo}`, so it cannot be verified and the pull is refused. Try the pull again later, or pull a different repo.",
                        sibling.rfilename
                    )
                })?;
                ModelFile {
                    path: sibling.rfilename,
                    size,
                    sha256: None,
                    git_sha1: Some(blob.to_ascii_lowercase()),
                }
            }
        };
        files.push(file);
    }
    if let Some(quant) = quant {
        let needle = quant.to_ascii_lowercase();
        let kept: Vec<ModelFile> = files
            .into_iter()
            .filter(|file| {
                let name = file.path.to_ascii_lowercase();
                name.ends_with(".gguf") && name.contains(&needle)
            })
            .collect();
        if kept.is_empty() {
            return Err(format!(
                "`{repo}` at {commit} holds no GGUF file for quant `{quant}`, so there is nothing to pull. Name a quant the repo has, as owner/name:QUANT in WHELK_MODEL_HOST_MODEL."
            ));
        }
        files = kept;
    }
    let license = info
        .card_data
        .and_then(|card| card.license)
        .map(|value| match value {
            serde_json::Value::String(text) => text,
            other => other.to_string(),
        });
    Ok(Manifest {
        repo: repo.to_string(),
        commit,
        license,
        files,
        pulled_at: 0,
    })
}

pub fn model_dir(root: &Path, repo: &str, commit: &str) -> PathBuf {
    root.join(repo.replace('/', "--")).join(commit)
}

pub fn list(root: &Path) -> Vec<Manifest> {
    let mut found = Vec::new();
    let Ok(repos) = std::fs::read_dir(root) else {
        return found;
    };
    for repo in repos.flatten() {
        let Ok(commits) = std::fs::read_dir(repo.path()) else {
            continue;
        };
        for commit in commits.flatten() {
            let text = std::fs::read_to_string(commit.path().join(MANIFEST));
            let Some(manifest) = text
                .ok()
                .and_then(|t| serde_json::from_str::<Manifest>(&t).ok())
            else {
                continue;
            };
            if manifest_matches(&manifest, &repo.file_name(), &commit.file_name()) {
                found.push(manifest);
            }
        }
    }
    found.sort_by(|a: &Manifest, b: &Manifest| {
        a.repo.cmp(&b.repo).then(b.pulled_at.cmp(&a.pulled_at))
    });
    found
}

pub fn remove(root: &Path, repo: &str) -> Result<bool, String> {
    validate_repo(repo)?;
    let dir = root.join(repo.replace('/', "--"));
    if !dir.is_dir() {
        return Ok(false);
    }
    std::fs::remove_dir_all(&dir).map_err(|why| {
        format!("`{repo}` could not be removed from the model store: {why}. Check the disk and try again.")
    })?;
    Ok(true)
}

fn manifest_matches(
    manifest: &Manifest,
    repo_dir: &std::ffi::OsStr,
    commit_dir: &std::ffi::OsStr,
) -> bool {
    validate_repo(&manifest.repo).is_ok()
        && is_commit(&manifest.commit)
        && repo_dir.to_str() == Some(manifest.repo.replace('/', "--").as_str())
        && commit_dir.to_str() == Some(manifest.commit.as_str())
}

pub fn encode_segment(segment: &str) -> String {
    segment
        .bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                (byte as char).to_string()
            }
            other => format!("%{other:02X}"),
        })
        .collect()
}

fn encode_path(path: &str) -> String {
    path.split('/')
        .map(encode_segment)
        .collect::<Vec<_>>()
        .join("/")
}

fn inflight() -> &'static Mutex<HashMap<String, u64>> {
    static INFLIGHT: OnceLock<Mutex<HashMap<String, u64>>> = OnceLock::new();
    INFLIGHT.get_or_init(|| Mutex::new(HashMap::new()))
}

pub struct Reservation {
    key: String,
}

impl Drop for Reservation {
    fn drop(&mut self) {
        inflight().lock_recover().remove(&self.key);
    }
}

pub fn reserve(
    root: &Path,
    budget: Option<u64>,
    incoming: &Manifest,
) -> Result<Reservation, String> {
    let key = model_dir(root, &incoming.repo, &incoming.commit)
        .to_string_lossy()
        .to_lowercase();
    let mut pulling = inflight().lock_recover();
    if pulling.contains_key(&key) {
        return Err(format!(
            "`{}` at {} is already being pulled. Wait for that pull, then check `whelk server model`.",
            incoming.repo, incoming.commit
        ));
    }
    let reserved: u64 = pulling.values().sum();
    check_budget(root, budget, incoming, reserved)?;
    pulling.insert(key.clone(), incoming.total_bytes());
    Ok(Reservation { key })
}

pub fn latest(root: &Path, repo: &str) -> Option<Manifest> {
    list(root)
        .into_iter()
        .filter(|manifest| manifest.repo.eq_ignore_ascii_case(repo))
        .max_by_key(|manifest| manifest.pulled_at)
}

pub fn copy_of(root: &Path, repo: &str, revision: &str) -> Option<Manifest> {
    if !is_commit(revision) {
        return latest(root, repo);
    }
    list(root).into_iter().find(|manifest| {
        manifest.repo.eq_ignore_ascii_case(repo) && manifest.commit.eq_ignore_ascii_case(revision)
    })
}

pub fn hf_cache_view(root: &Path, manifest: &Manifest) -> std::io::Result<PathBuf> {
    let cache = root.join(HF_CACHE_VIEW);
    if cache.exists() {
        std::fs::remove_dir_all(&cache)?;
    }
    let repo = cache.join(format!("models--{}", manifest.repo.replace('/', "--")));
    for part in ["blobs", "refs", "snapshots"] {
        std::fs::create_dir_all(repo.join(part))?;
    }
    std::fs::write(repo.join("refs").join("main"), &manifest.commit)?;
    std::os::unix::fs::symlink(
        model_dir(root, &manifest.repo, &manifest.commit),
        repo.join("snapshots").join(&manifest.commit),
    )?;
    Ok(cache)
}

pub fn latest_path(root: &Path, repo: &str) -> Option<PathBuf> {
    latest(root, repo).map(|manifest| model_dir(root, &manifest.repo, &manifest.commit))
}

pub fn free_bytes(path: &Path) -> Option<u64> {
    let existing = path.ancestors().find(|candidate| candidate.exists())?;
    let out = std::process::Command::new("df")
        .arg("-Pk")
        .arg(existing)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let kib: u64 = text
        .lines()
        .nth(1)?
        .split_whitespace()
        .nth(3)?
        .parse()
        .ok()?;
    Some(kib * 1024)
}

pub fn check_space(manifest: &Manifest, root: &Path, free: Option<u64>) -> Result<(), String> {
    let Some(free) = free else {
        return Ok(());
    };
    let needed = manifest.total_bytes();
    if needed > free {
        return Err(format!(
            "pulling `{}` needs {} and the volume that holds {} has {} free. Free space on that volume, or set WHELK_MODEL_DIR to a larger one, then pull again.",
            manifest.repo,
            gigabytes(needed),
            root.display(),
            gigabytes(free)
        ));
    }
    Ok(())
}

pub fn gigabytes(bytes: u64) -> String {
    format!("{:.1} GB", bytes as f64 / 1_000_000_000.0)
}

pub fn check_budget(
    root: &Path,
    budget: Option<u64>,
    incoming: &Manifest,
    reserved: u64,
) -> Result<(), String> {
    let Some(budget) = budget else {
        return Ok(());
    };
    let held: u64 = list(root)
        .iter()
        .filter(|m| !(m.repo == incoming.repo && m.commit == incoming.commit))
        .map(Manifest::total_bytes)
        .sum::<u64>()
        + reserved;
    let needed = held + incoming.total_bytes();
    if needed > budget {
        return Err(format!(
            "pulling `{}` needs {} bytes, and the store already holds or is pulling {held} bytes against a budget of {budget} (WHELK_MODEL_DISK_BUDGET_GB). Remove a model from {} or raise the budget.",
            incoming.repo,
            incoming.total_bytes(),
            root.display()
        ));
    }
    Ok(())
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct PullStatus {
    pub repo: String,
    pub revision: String,
    pub state: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
    pub bytes_done: u64,
    pub bytes_total: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Clone)]
pub struct Pulls {
    pub config: StoreConfig,
    jobs: Arc<Mutex<HashMap<String, PullStatus>>>,
    ended: Arc<tokio::sync::Notify>,
}

impl Default for Pulls {
    fn default() -> Self {
        Pulls::new(StoreConfig::from_env())
    }
}

impl Pulls {
    pub fn new(config: StoreConfig) -> Self {
        Pulls {
            config,
            jobs: Arc::new(Mutex::new(HashMap::new())),
            ended: Arc::new(tokio::sync::Notify::new()),
        }
    }

    pub async fn a_pull_ends(&self) {
        self.ended.notified().await;
    }

    pub fn statuses(&self) -> Vec<PullStatus> {
        let mut all: Vec<PullStatus> = self.jobs.lock_recover().values().cloned().collect();
        all.sort_by(|a, b| a.repo.cmp(&b.repo));
        all
    }

    pub fn start(&self, repo: &str, revision: &str, quant: Option<&str>) -> Result<String, String> {
        validate_repo(repo)?;
        validate_revision(revision)?;
        let key = match quant {
            Some(quant) => format!("{repo}@{revision}:{quant}"),
            None => format!("{repo}@{revision}"),
        };
        {
            let mut jobs = self.jobs.lock_recover();
            if jobs.get(&key).is_some_and(|job| job.state == "running") {
                return Err(format!(
                    "`{key}` is already being pulled. Check its progress with `whelk server model`."
                ));
            }
            if jobs.len() >= MAX_JOBS {
                jobs.retain(|_, job| job.state == "running");
            }
            jobs.insert(
                key.clone(),
                PullStatus {
                    repo: repo.to_string(),
                    revision: revision.to_string(),
                    state: "running",
                    ..PullStatus::default()
                },
            );
        }
        let this = self.clone();
        let (repo, revision, job) = (repo.to_string(), revision.to_string(), key.clone());
        let quant = quant.map(str::to_string);
        tokio::spawn(async move {
            let outcome = this.run(&job, &repo, &revision, quant.as_deref()).await;
            let mut jobs = this.jobs.lock_recover();
            if let Some(status) = jobs.get_mut(&job) {
                match outcome {
                    Ok(_) => status.state = "done",
                    Err(why) => {
                        crate::log_warn!("model pull {job} failed: {why}");
                        status.state = "failed";
                        status.error = Some(why);
                    }
                }
            }
            drop(jobs);
            this.ended.notify_one();
        });
        Ok(key)
    }

    fn update(&self, job: &str, change: impl FnOnce(&mut PullStatus)) {
        if let Some(status) = self.jobs.lock_recover().get_mut(job) {
            change(status);
        }
    }

    async fn run(
        &self,
        job: &str,
        repo: &str,
        revision: &str,
        quant: Option<&str>,
    ) -> Result<PathBuf, String> {
        let manifest = resolve(&self.config.endpoint, repo, revision, quant).await?;
        self.update(job, |status| {
            status.commit = Some(manifest.commit.clone());
            status.bytes_total = manifest.total_bytes();
        });
        let progress = |done: u64| self.update(job, |status| status.bytes_done = done);
        pull(&self.config, manifest, &progress).await
    }
}

pub async fn resolve(
    endpoint: &str,
    repo: &str,
    revision: &str,
    quant: Option<&str>,
) -> Result<Manifest, String> {
    validate_repo(repo)?;
    validate_revision(revision)?;
    let url = format!(
        "{endpoint}/api/models/{repo}/revision/{}?blobs=true",
        encode_segment(revision)
    );
    let response = get_following(&url).await?;
    let status = response.status();
    let body = read_limited(response).await?;
    if !status.is_success() {
        return Err(format!(
            "the model endpoint answered {} for `{repo}` at `{revision}`. Check the repo name and the revision, and that the repo is public, then run the pull again.",
            status.as_u16()
        ));
    }
    parse_revision(repo, &body, quant)
}

pub async fn pull(
    config: &StoreConfig,
    mut manifest: Manifest,
    progress: &(dyn Fn(u64) + Sync),
) -> Result<PathBuf, String> {
    let dir = model_dir(&config.root, &manifest.repo, &manifest.commit);
    if dir.join(MANIFEST).exists() {
        return Ok(dir);
    }
    check_space(&manifest, &config.root, free_bytes(&config.root))?;
    let _reservation = reserve(&config.root, config.budget_bytes, &manifest)?;
    if dir.exists() {
        let _ = tokio::fs::remove_dir_all(&dir).await;
    }
    let mut done = 0u64;
    for file in &manifest.files {
        let target = dir.join(&file.path);
        let url = format!(
            "{}/{}/resolve/{}/{}",
            config.endpoint,
            manifest.repo,
            manifest.commit,
            encode_path(&file.path)
        );
        match download(&url, &target, file, &|n| progress(done + n)).await {
            Ok(written) => done += written,
            Err(why) => {
                let _ = tokio::fs::remove_dir_all(&dir).await;
                return Err(why);
            }
        }
        progress(done);
    }
    manifest.pulled_at = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let text = serde_json::to_string_pretty(&manifest).map_err(|e| e.to_string())?;
    tokio::fs::write(dir.join(MANIFEST), text)
        .await
        .map_err(|e| format!("couldn't write the manifest in {}: {e}", dir.display()))?;
    crate::log_info!(
        "pulled {} at {} into {} ({} files, {done} bytes, license {}).",
        manifest.repo,
        manifest.commit,
        dir.display(),
        manifest.files.len(),
        manifest.license.as_deref().unwrap_or("not stated")
    );
    Ok(dir)
}

async fn download(
    url: &str,
    target: &Path,
    file: &ModelFile,
    progress: &(dyn Fn(u64) + Sync),
) -> Result<u64, String> {
    if let Some(parent) = target.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|e| format!("couldn't create {}: {e}", parent.display()))?;
    }
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let part = target.with_file_name(format!(
        ".{}.{}-{nonce}.part",
        target
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default(),
        std::process::id()
    ));
    let result = stream_to(url, &part, file, progress).await;
    match result {
        Ok(written) => {
            tokio::fs::rename(&part, target)
                .await
                .map_err(|e| format!("couldn't move {} into place: {e}", target.display()))?;
            Ok(written)
        }
        Err(why) => {
            let _ = tokio::fs::remove_file(&part).await;
            Err(why)
        }
    }
}

async fn stream_to(
    url: &str,
    part: &Path,
    file: &ModelFile,
    progress: &(dyn Fn(u64) + Sync),
) -> Result<u64, String> {
    let response = get_following(url).await?;
    if !response.status().is_success() {
        return Err(format!(
            "the model endpoint answered {} for `{}`. Run the pull again; if it repeats, the repo may have changed access.",
            response.status().as_u16(),
            file.path
        ));
    }
    let mut out = tokio::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(part)
        .await
        .map_err(|e| format!("couldn't create {}: {e}", part.display()))?;
    let mut verifier = Verifier::for_file(file)?;
    let mut body = response.into_body();
    let mut written = 0u64;
    loop {
        let frame = tokio::time::timeout(IDLE_TIMEOUT, body.frame())
            .await
            .map_err(|_| {
                format!(
                    "the download of `{}` stalled for {}s. Check the server's network, then run the pull again.",
                    file.path,
                    IDLE_TIMEOUT.as_secs()
                )
            })?;
        let Some(frame) = frame else {
            break;
        };
        let frame = frame.map_err(|e| {
            format!(
                "the download of `{}` broke: {e}. Run the pull again.",
                file.path
            )
        })?;
        if let Ok(data) = frame.into_data() {
            written += data.len() as u64;
            if written > file.size {
                return Err(format!(
                    "`{}` is larger than the {} bytes Hugging Face listed, so it is refused.",
                    file.path, file.size
                ));
            }
            verifier.update(&data);
            out.write_all(&data)
                .await
                .map_err(|e| format!("couldn't write `{}`: {e}", file.path))?;
            progress(written);
        }
    }
    out.flush()
        .await
        .map_err(|e| format!("couldn't write `{}`: {e}", file.path))?;
    if written != file.size {
        return Err(format!(
            "`{}` arrived as {written} bytes, not the {} Hugging Face listed.",
            file.path, file.size
        ));
    }
    verifier.finish(&file.path)?;
    Ok(written)
}

enum Verifier {
    Sha256(ring::digest::Context, String),
    GitBlob(ring::digest::Context, String),
}

impl Verifier {
    fn for_file(file: &ModelFile) -> Result<Self, String> {
        match (&file.sha256, &file.git_sha1) {
            (Some(sha256), _) => Ok(Verifier::Sha256(
                ring::digest::Context::new(&ring::digest::SHA256),
                sha256.clone(),
            )),
            (None, Some(sha1)) => {
                let mut context =
                    ring::digest::Context::new(&ring::digest::SHA1_FOR_LEGACY_USE_ONLY);
                context.update(format!("blob {}\0", file.size).as_bytes());
                Ok(Verifier::GitBlob(context, sha1.clone()))
            }
            (None, None) => Err(format!(
                "`{}` has no hash to check, so it is refused.",
                file.path
            )),
        }
    }

    fn update(&mut self, data: &[u8]) {
        match self {
            Verifier::Sha256(context, _) | Verifier::GitBlob(context, _) => context.update(data),
        }
    }

    fn finish(self, path: &str) -> Result<(), String> {
        let (context, expected, kind) = match self {
            Verifier::Sha256(context, expected) => (context, expected, "SHA-256"),
            Verifier::GitBlob(context, expected) => (context, expected, "git blob SHA-1"),
        };
        let actual: String = context
            .finish()
            .as_ref()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        if actual != expected {
            return Err(format!(
                "`{path}` failed verification: its {kind} is {actual}, and Hugging Face listed {expected}. The pull was discarded. Run it again; if it fails again, the file on the endpoint does not match its listing."
            ));
        }
        Ok(())
    }
}

async fn read_limited(response: Response<Incoming>) -> Result<Bytes, String> {
    http_body_util::Limited::new(response.into_body(), MAX_API_BYTES)
        .collect()
        .await
        .map(|collected| collected.to_bytes())
        .map_err(|e| format!("couldn't read Hugging Face's answer: {e}"))
}

fn authority_of(url: &str) -> Option<String> {
    url.parse::<Uri>()
        .ok()
        .and_then(|uri| uri.authority().map(|a| a.as_str().to_ascii_lowercase()))
}

async fn get_following(url: &str) -> Result<Response<Incoming>, String> {
    let origin = authority_of(url);
    let mut current = url.to_string();
    for _ in 0..=MAX_REDIRECTS {
        let trust = if authority_of(&current) == origin {
            Trust::Operator
        } else {
            Trust::Public
        };
        let response = get_once(&current, trust).await?;
        if !response.status().is_redirection() {
            return Ok(response);
        }
        let location = response
            .headers()
            .get(hyper::header::LOCATION)
            .and_then(|value| value.to_str().ok())
            .ok_or_else(|| format!("`{current}` redirected without saying where."))?;
        current = next_location(&current, location)?;
    }
    Err(format!(
        "`{url}` redirected more than {MAX_REDIRECTS} times, so the download stopped."
    ))
}

pub fn next_location(current: &str, location: &str) -> Result<String, String> {
    if location.starts_with("http://") && current.starts_with("https://") {
        return Err(format!(
            "`{current}` redirected from https to plain http (`{location}`), so the download stopped. Check WHELK_HF_ENDPOINT."
        ));
    }
    if location.starts_with("https://") || location.starts_with("http://") {
        return Ok(location.to_string());
    }
    let uri: Uri = current
        .parse()
        .map_err(|e| format!("unusable address `{current}`: {e}"))?;
    let scheme = uri.scheme_str().unwrap_or("https");
    let authority = uri
        .authority()
        .map(|a| a.as_str())
        .ok_or_else(|| format!("no host in `{current}`"))?;
    if location.starts_with('/') {
        Ok(format!("{scheme}://{authority}{location}"))
    } else {
        Err(format!(
            "`{current}` redirected to `{location}`, which is not an address this server follows."
        ))
    }
}

#[derive(Clone, Copy)]
enum Trust {
    Operator,
    Public,
}

async fn addresses(
    host: &str,
    port: u16,
    trust: Trust,
) -> Result<Vec<std::net::SocketAddr>, String> {
    match trust {
        Trust::Operator => whelk_connectors::egress_guard::operator_addrs_async(host, port).await,
        Trust::Public => {
            let addrs: Vec<std::net::SocketAddr> = tokio::net::lookup_host((host, port))
                .await
                .map_err(|e| format!("couldn't resolve `{host}`: {e}"))?
                .collect();
            if addrs.is_empty() {
                return Err(format!("`{host}` didn't resolve to any address."));
            }
            if let Some(blocked) = addrs
                .iter()
                .find(|sa| whelk_connectors::egress_guard::ip_is_blocked(sa.ip()))
            {
                return Err(format!(
                    "the model endpoint redirected to `{host}`, which resolves to {}, a private, loopback or metadata address. A redirect may only reach a public host, so the download stopped.",
                    blocked.ip()
                ));
            }
            Ok(addrs)
        }
    }
}

async fn get_once(url: &str, trust: Trust) -> Result<Response<Incoming>, String> {
    let uri: Uri = url
        .parse()
        .map_err(|e| format!("unusable address `{url}`: {e}"))?;
    let tls = match uri.scheme_str() {
        Some("https") => true,
        Some("http") => false,
        _ => return Err(format!("`{url}` is not an http or https address.")),
    };
    let host = uri
        .host()
        .ok_or_else(|| format!("no host in `{url}`"))?
        .to_string();
    let port = uri.port_u16().unwrap_or(if tls { 443 } else { 80 });
    let authority = uri
        .authority()
        .map(|a| a.as_str().to_string())
        .ok_or_else(|| format!("no host in `{url}`"))?;
    let path = uri
        .path_and_query()
        .map(|p| p.as_str().to_string())
        .unwrap_or_else(|| "/".to_string());
    let addrs = tokio::time::timeout(CONNECT_TIMEOUT, addresses(&host, port, trust))
        .await
        .map_err(|_| format!("timed out resolving `{host}`"))??;
    let tcp = tokio::time::timeout(CONNECT_TIMEOUT, TcpStream::connect(addrs.as_slice()))
        .await
        .map_err(|_| format!("timed out connecting to `{host}`"))?
        .map_err(|e| format!("couldn't reach `{host}`: {e}"))?;
    let request = Request::builder()
        .method(Method::GET)
        .uri(path)
        .header(hyper::header::HOST, authority)
        .header(hyper::header::USER_AGENT, "whelk-server")
        .body(Empty::<Bytes>::new())
        .map_err(|e| e.to_string())?;
    if !tls {
        return send(TokioIo::new(tcp), request).await;
    }
    let server_name = rustls::pki_types::ServerName::try_from(host.clone())
        .map_err(|_| format!("`{host}` is not a valid name for TLS"))?
        .to_owned();
    let connector = tokio_rustls::TlsConnector::from(crate::proxy::tls_config());
    let stream = tokio::time::timeout(CONNECT_TIMEOUT, connector.connect(server_name, tcp))
        .await
        .map_err(|_| format!("timed out in the TLS handshake with `{host}`"))?
        .map_err(|e| format!("TLS handshake with `{host}` failed: {e}"))?;
    send(TokioIo::new(stream), request).await
}

async fn send<I>(io: I, request: Request<Empty<Bytes>>) -> Result<Response<Incoming>, String>
where
    I: hyper::rt::Read + hyper::rt::Write + Unpin + Send + 'static,
{
    let (mut sender, conn) = hyper::client::conn::http1::handshake(io)
        .await
        .map_err(|e| e.to_string())?;
    tokio::spawn(async move {
        let _ = conn.await;
    });
    tokio::time::timeout(HEAD_TIMEOUT, sender.send_request(request))
        .await
        .map_err(|_| format!("no response head within {}s", HEAD_TIMEOUT.as_secs()))?
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[test]
    fn remove_deletes_a_pulled_repo_then_reports_a_miss() {
        let root = std::env::temp_dir().join(format!(
            "whelk-store-remove-{}-{:?}",
            std::process::id(),
            std::time::SystemTime::now()
        ));
        let dir = model_dir(&root, "owner/name", "abc123");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(MANIFEST), "{}").unwrap();
        assert!(root.join("owner--name").is_dir());
        assert_eq!(remove(&root, "owner/name"), Ok(true));
        assert!(!root.join("owner--name").exists());
        assert_eq!(remove(&root, "owner/name"), Ok(false));
        assert!(remove(&root, "not a repo").is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    fn sha256_hex(data: &[u8]) -> String {
        ring::digest::digest(&ring::digest::SHA256, data)
            .as_ref()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    }

    fn git_sha1_hex(data: &[u8]) -> String {
        let mut input = format!("blob {}\0", data.len()).into_bytes();
        input.extend_from_slice(data);
        ring::digest::digest(&ring::digest::SHA1_FOR_LEGACY_USE_ONLY, &input)
            .as_ref()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    }

    fn temp_root(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "whelk-model-store-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

    #[test]
    fn a_git_blob_hash_matches_git_hash_object() {
        assert_eq!(
            git_sha1_hex(b""),
            "e69de29bb2d1d6434b8b29ae775ad8c2e48c5391"
        );
    }

    #[test]
    fn repo_names_are_owner_slash_name_only() {
        assert!(validate_repo("mlx-community/Qwen3-8B-4bit").is_ok());
        for bad in [
            "qwen", "a/b/c", "../x", "a/..", "a/b c", "/b", "a/", "a--b/c",
        ] {
            assert!(validate_repo(bad).is_err(), "{bad} must be refused");
        }
    }

    #[test]
    fn a_file_path_that_escapes_the_model_dir_refuses_the_pull() {
        let body = format!(
            r#"{{"sha":"{COMMIT}","siblings":[{{"rfilename":"../../etc/x","size":1,"blobId":"{}"}}]}}"#,
            "a".repeat(40)
        );
        assert!(parse_revision("o/n", body.as_bytes(), None).is_err());
    }

    #[test]
    fn the_revision_answer_pins_the_commit_and_every_file_hash() {
        let body = format!(
            r#"{{"sha":"{COMMIT}","cardData":{{"license":"apache-2.0"}},"siblings":[
                {{"rfilename":"config.json","size":2,"blobId":"{}"}},
                {{"rfilename":"model.safetensors","size":9,"blobId":"{}","lfs":{{"sha256":"{}","size":9}}}}]}}"#,
            "b".repeat(40),
            "c".repeat(40),
            "D".repeat(64)
        );
        let manifest = parse_revision("o/n", body.as_bytes(), None).unwrap();
        assert_eq!(manifest.commit, COMMIT);
        assert_eq!(manifest.license.as_deref(), Some("apache-2.0"));
        assert_eq!(
            manifest.files[0].git_sha1.as_deref(),
            Some(&*"b".repeat(40))
        );
        assert_eq!(manifest.files[1].sha256.as_deref(), Some(&*"d".repeat(64)));
        assert_eq!(manifest.total_bytes(), 11);
    }

    #[test]
    fn a_quant_takes_only_its_gguf_files() {
        let blob = "b".repeat(40);
        let sha = "d".repeat(64);
        let body = format!(
            r#"{{"sha":"{COMMIT}","siblings":[
                {{"rfilename":"config.json","size":2,"blobId":"{blob}"}},
                {{"rfilename":"Qwen3-Coder-Q4_K_M.gguf","size":4,"blobId":"{blob}","lfs":{{"sha256":"{sha}","size":4}}}},
                {{"rfilename":"Qwen3-Coder-Q8_0-00001-of-00002.gguf","size":8,"blobId":"{blob}","lfs":{{"sha256":"{sha}","size":8}}}},
                {{"rfilename":"Qwen3-Coder-Q8_0-00002-of-00002.gguf","size":8,"blobId":"{blob}","lfs":{{"sha256":"{sha}","size":8}}}}]}}"#
        );
        let manifest = parse_revision("o/n", body.as_bytes(), Some("Q8_0")).unwrap();
        let names: Vec<&str> = manifest.files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(
            names,
            vec![
                "Qwen3-Coder-Q8_0-00001-of-00002.gguf",
                "Qwen3-Coder-Q8_0-00002-of-00002.gguf",
            ]
        );
        assert!(parse_revision("o/n", body.as_bytes(), Some("Q5_K_M")).is_err());
    }

    #[test]
    fn a_file_with_no_hash_refuses_the_pull() {
        let body = format!(r#"{{"sha":"{COMMIT}","siblings":[{{"rfilename":"x.bin","size":3}}]}}"#);
        assert!(parse_revision("o/n", body.as_bytes(), None).is_err());
    }

    #[test]
    fn an_answer_with_no_commit_refuses_the_pull() {
        assert!(parse_revision("o/n", br#"{"sha":"main","siblings":[]}"#, None).is_err());
    }

    #[test]
    fn a_relative_redirect_stays_on_the_same_host() {
        assert_eq!(
            next_location(
                "https://huggingface.co/o/n/resolve/x/f",
                "/api/resolve-cache/f"
            )
            .unwrap(),
            "https://huggingface.co/api/resolve-cache/f"
        );
        assert_eq!(
            next_location("https://huggingface.co/a", "https://cdn.example/b").unwrap(),
            "https://cdn.example/b"
        );
        assert!(next_location("https://huggingface.co/a", "ftp://x/y").is_err());
    }

    #[test]
    fn a_pull_over_the_budget_is_refused_before_any_download() {
        let root = temp_root("budget");
        let manifest = Manifest {
            repo: "o/n".into(),
            commit: COMMIT.into(),
            license: None,
            files: vec![ModelFile {
                path: "big.bin".into(),
                size: 2_000,
                sha256: Some("0".repeat(64)),
                git_sha1: None,
            }],
            pulled_at: 0,
        };
        assert!(check_budget(&root, Some(1_000), &manifest, 0).is_err());
        assert!(check_budget(&root, Some(5_000), &manifest, 0).is_ok());
        assert!(check_budget(&root, Some(5_000), &manifest, 4_000).is_err());
        assert!(check_budget(&root, None, &manifest, 0).is_ok());
    }

    #[tokio::test]
    async fn a_pull_larger_than_the_free_space_is_refused_before_any_download() {
        let root = temp_root("space");
        let config = StoreConfig {
            root: root.clone(),
            endpoint: "http://127.0.0.1:9".to_string(),
            budget_bytes: None,
        };
        let manifest = Manifest {
            repo: "o/huge".into(),
            commit: COMMIT.into(),
            license: None,
            files: vec![ModelFile {
                path: "w.gguf".into(),
                size: 1_000_000_000_000_000_000,
                sha256: Some("0".repeat(64)),
                git_sha1: None,
            }],
            pulled_at: 0,
        };
        let why = pull(&config, manifest, &|_| {}).await.unwrap_err();
        assert!(why.contains("free"), "{why}");
        assert!(why.contains("1000000000.0 GB"), "{why}");
        assert!(!model_dir(&root, "o/huge", COMMIT).exists());
    }

    #[test]
    fn the_free_space_of_a_new_store_is_read_from_its_nearest_parent() {
        let missing = temp_root("free").join("not/yet/made");
        assert!(free_bytes(&missing).is_some_and(|free| free > 0));
    }

    type Route = (String, u16, Vec<(String, String)>, Vec<u8>);

    async fn bind() -> (tokio::net::TcpListener, u16) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        (listener, port)
    }

    async fn serve(routes: Vec<Route>) -> String {
        let (listener, port) = bind().await;
        serve_on(listener, routes);
        format!("http://127.0.0.1:{port}")
    }

    fn serve_on(listener: tokio::net::TcpListener, routes: Vec<Route>) {
        let routes = Arc::new(routes);
        tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    return;
                };
                let routes = routes.clone();
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 8192];
                    let n = socket.read(&mut buf).await.unwrap_or(0);
                    let head = String::from_utf8_lossy(&buf[..n]).to_string();
                    let path = head.split_whitespace().nth(1).unwrap_or("/").to_string();
                    let found = routes.iter().find(|(p, ..)| *p == path);
                    let (status, headers, body) = match found {
                        Some((_, status, headers, body)) => {
                            (*status, headers.clone(), body.clone())
                        }
                        None => (404, vec![], b"missing".to_vec()),
                    };
                    let mut response =
                        format!("HTTP/1.1 {status} X\r\ncontent-length: {}\r\n", body.len());
                    for (name, value) in headers {
                        response.push_str(&format!("{name}: {value}\r\n"));
                    }
                    response.push_str("connection: close\r\n\r\n");
                    let _ = socket.write_all(response.as_bytes()).await;
                    let _ = socket.write_all(&body).await;
                });
            }
        });
    }

    fn revision_body(config: &[u8], weights: &[u8], weights_sha: &str) -> Vec<u8> {
        format!(
            r#"{{"sha":"{COMMIT}","cardData":{{"license":"mit"}},"siblings":[
                {{"rfilename":"config.json","size":{},"blobId":"{}"}},
                {{"rfilename":"weights/model.safetensors","size":{},"blobId":"{}","lfs":{{"sha256":"{weights_sha}","size":{}}}}}]}}"#,
            config.len(),
            git_sha1_hex(config),
            weights.len(),
            "e".repeat(40),
            weights.len()
        )
        .into_bytes()
    }

    #[tokio::test]
    async fn a_pull_verifies_every_file_follows_a_redirect_and_writes_the_manifest() {
        let config = br#"{"model_type":"qwen3"}"#.to_vec();
        let weights = b"pretend tensors".to_vec();
        let readme = b"read me".to_vec();
        let mut listing: serde_json::Value =
            serde_json::from_slice(&revision_body(&config, &weights, &sha256_hex(&weights)))
                .unwrap();
        listing["siblings"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({
                "rfilename": "README copy.md",
                "size": readme.len(),
                "blobId": git_sha1_hex(&readme),
            }));
        let routes = vec![
            (
                "/api/models/o/n/revision/main?blobs=true".to_string(),
                200,
                vec![],
                serde_json::to_vec(&listing).unwrap(),
            ),
            (
                format!("/o/n/resolve/{COMMIT}/README%20copy.md"),
                200,
                vec![],
                readme.clone(),
            ),
            (
                format!("/o/n/resolve/{COMMIT}/config.json"),
                200,
                vec![],
                config.clone(),
            ),
            (
                format!("/o/n/resolve/{COMMIT}/weights/model.safetensors"),
                302,
                vec![("location".into(), "/cdn/blob".into())],
                vec![],
            ),
            ("/cdn/blob".to_string(), 200, vec![], weights.clone()),
        ];
        let base = serve(routes).await;
        let root = temp_root("pull");
        let store = StoreConfig {
            root: root.clone(),
            endpoint: base.clone(),
            budget_bytes: None,
        };
        let manifest = resolve(&base, "o/n", "main", None).await.unwrap();
        let dir = pull(&store, manifest, &|_| {}).await.unwrap();
        assert_eq!(std::fs::read(dir.join("config.json")).unwrap(), config);
        assert_eq!(std::fs::read(dir.join("README copy.md")).unwrap(), readme);
        assert_eq!(
            std::fs::read(dir.join("weights/model.safetensors")).unwrap(),
            weights
        );
        let listed = list(&root);
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].commit, COMMIT);
        assert_eq!(listed[0].license.as_deref(), Some("mit"));
        assert_eq!(latest_path(&root, "o/n"), Some(dir));
    }

    #[tokio::test]
    async fn a_file_whose_hash_does_not_match_is_discarded_and_the_pull_fails() {
        let config = b"{}".to_vec();
        let weights = b"tampered bytes!".to_vec();
        let routes = vec![
            (
                "/api/models/o/n/revision/main?blobs=true".to_string(),
                200,
                vec![],
                revision_body(&config, &weights, &"0".repeat(64)),
            ),
            (
                format!("/o/n/resolve/{COMMIT}/config.json"),
                200,
                vec![],
                config,
            ),
            (
                format!("/o/n/resolve/{COMMIT}/weights/model.safetensors"),
                200,
                vec![],
                weights,
            ),
        ];
        let base = serve(routes).await;
        let root = temp_root("tamper");
        let store = StoreConfig {
            root: root.clone(),
            endpoint: base.clone(),
            budget_bytes: None,
        };
        let manifest = resolve(&base, "o/n", "main", None).await.unwrap();
        let err = pull(&store, manifest, &|_| {}).await.unwrap_err();
        assert!(err.contains("failed verification"), "{err}");
        assert!(
            !model_dir(&root, "o/n", COMMIT).exists(),
            "a failed pull leaves nothing the budget cannot see"
        );
        assert!(list(&root).is_empty());
    }

    #[tokio::test]
    async fn a_metadata_endpoint_is_refused_before_any_request() {
        let err = resolve("http://169.254.169.254", "o/n", "main", None)
            .await
            .unwrap_err();
        assert!(err.contains("cloud-metadata"), "{err}");
    }

    #[test]
    fn a_repo_that_ships_this_servers_manifest_name_is_refused() {
        let body = format!(
            r#"{{"sha":"{COMMIT}","siblings":[{{"rfilename":"{MANIFEST}","size":2,"blobId":"{}"}}]}}"#,
            "a".repeat(40)
        );
        assert!(parse_revision("o/n", body.as_bytes(), None).is_err());
    }

    #[test]
    fn a_file_with_no_size_is_refused_when_the_listing_is_read() {
        let body = format!(
            r#"{{"sha":"{COMMIT}","siblings":[{{"rfilename":"x.json","blobId":"{}"}}]}}"#,
            "a".repeat(40)
        );
        let err = parse_revision("o/n", body.as_bytes(), None).unwrap_err();
        assert!(err.contains("no size"), "{err}");
    }

    #[test]
    fn a_forged_or_misplaced_manifest_is_not_listed() {
        let root = temp_root("forged");
        let forged = root.join("x--y").join(COMMIT);
        std::fs::create_dir_all(&forged).unwrap();
        std::fs::write(
            forged.join(MANIFEST),
            format!(r#"{{"repo":"..","commit":"{COMMIT}","files":[]}}"#),
        )
        .unwrap();
        let elsewhere = root.join("x--y").join("f".repeat(40));
        std::fs::create_dir_all(&elsewhere).unwrap();
        std::fs::write(
            elsewhere.join(MANIFEST),
            format!(r#"{{"repo":"a/b","commit":"{COMMIT}","files":[]}}"#),
        )
        .unwrap();
        assert!(list(&root).is_empty());
    }

    #[test]
    fn a_file_name_and_a_revision_are_encoded_for_the_url() {
        assert_eq!(encode_segment("README copy.md"), "README%20copy.md");
        assert_eq!(encode_segment("refs/pr/1"), "refs%2Fpr%2F1");
        assert_eq!(encode_path("weights/a#b?.bin"), "weights/a%23b%3F.bin");
    }

    #[test]
    fn a_redirect_from_https_to_http_is_refused() {
        assert!(next_location("https://huggingface.co/a", "http://cdn.example/b").is_err());
    }

    #[test]
    fn one_model_directory_takes_one_pull_at_a_time_and_counts_against_the_budget() {
        let root = temp_root("reserve");
        let manifest = |commit: &str, size: u64| Manifest {
            repo: "o/n".into(),
            commit: commit.into(),
            license: None,
            files: vec![ModelFile {
                path: "w.bin".into(),
                size,
                sha256: Some("0".repeat(64)),
                git_sha1: None,
            }],
            pulled_at: 0,
        };
        let first = reserve(&root, Some(1_000), &manifest(COMMIT, 600)).unwrap();
        assert!(reserve(&root, Some(10_000), &manifest(COMMIT, 600)).is_err());
        assert!(reserve(&root, Some(1_000), &manifest(&"f".repeat(40), 600)).is_err());
        drop(first);
        assert!(reserve(&root, Some(1_000), &manifest(COMMIT, 600)).is_ok());
    }

    #[tokio::test]
    async fn a_body_longer_than_its_listing_is_refused() {
        let config = b"{}".to_vec();
        let mut listing: serde_json::Value =
            serde_json::from_slice(&revision_body(&config, b"abc", &sha256_hex(b"abc"))).unwrap();
        listing["siblings"].as_array_mut().unwrap().remove(1);
        let routes = vec![
            (
                "/api/models/o/n/revision/main?blobs=true".to_string(),
                200,
                vec![],
                serde_json::to_vec(&listing).unwrap(),
            ),
            (
                format!("/o/n/resolve/{COMMIT}/config.json"),
                200,
                vec![],
                b"{} and then some".to_vec(),
            ),
        ];
        let base = serve(routes).await;
        let store = StoreConfig {
            root: temp_root("long"),
            endpoint: base.clone(),
            budget_bytes: None,
        };
        let manifest = resolve(&base, "o/n", "main", None).await.unwrap();
        let err = pull(&store, manifest, &|_| {}).await.unwrap_err();
        assert!(err.contains("larger than"), "{err}");
    }

    #[tokio::test]
    async fn a_redirect_to_another_host_may_reach_only_a_public_address() {
        let (listener, port) = bind().await;
        let config = b"{}".to_vec();
        let mut listing: serde_json::Value =
            serde_json::from_slice(&revision_body(&config, b"abc", &sha256_hex(b"abc"))).unwrap();
        listing["siblings"].as_array_mut().unwrap().remove(1);
        let routes = vec![
            (
                "/api/models/o/n/revision/main?blobs=true".to_string(),
                200,
                vec![],
                serde_json::to_vec(&listing).unwrap(),
            ),
            (
                format!("/o/n/resolve/{COMMIT}/config.json"),
                302,
                vec![("location".into(), format!("http://localhost:{port}/cdn"))],
                vec![],
            ),
            ("/cdn".to_string(), 200, vec![], config),
        ];
        serve_on(listener, routes);
        let base = format!("http://127.0.0.1:{port}");
        let store = StoreConfig {
            root: temp_root("redirect-host"),
            endpoint: base.clone(),
            budget_bytes: None,
        };
        let manifest = resolve(&base, "o/n", "main", None).await.unwrap();
        let err = pull(&store, manifest, &|_| {}).await.unwrap_err();
        assert!(err.contains("public host"), "{err}");
    }
}
