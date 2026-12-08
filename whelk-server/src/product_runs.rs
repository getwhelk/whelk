use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::sync::{watch, Semaphore};

use crate::lock::LockRecover;
use crate::macos_runner::{self, MacAvailability, MacRunner, MAX_VMS};
use crate::product_secrets::{Injection, Redactor, Secrets, SKIP_EXIT};
use crate::products::{is_slug, Kind, Lane, Manifest, ProductError, Runtime};

const RUNS_DIR: &str = "runs";
const MIRROR_DIR: &str = "mirror";
const RECORD_FILE: &str = "run.json";
const OUTPUT_FILE: &str = "output.log";
const ENV_FILE: &str = "lane.env";
const WORK_DIR: &str = "work";
const INDEX_FILE: &str = "checkout.index";
const CACHE_DIR: &str = "cache";
const CACHES_DIR: &str = "caches";
const OUT_DIR: &str = "out";
const ARTIFACTS_FILE: &str = "artifacts.tar";
const DOCKERFILE_FILE: &str = "Dockerfile";
const KEEP_CACHE_KEYS: usize = 3;
const KEEP_IMAGES: usize = 3;
const IMAGES_DIR: &str = "images";
const OUTPUT_CAP_BYTES: u64 = 32 * 1024 * 1024;
const OUTPUT_CHUNK_BYTES: u64 = 1024 * 1024;
const KEEP_FINISHED: usize = 50;
const MAX_QUEUED: usize = 32;
const MAX_COMMAND_ARGS: usize = 64;
const MAX_ARG_BYTES: usize = 8192;
const PIDS_LIMIT: &str = "4096";
const STOP_SECS: u64 = 10;
const STOP_GRACE: Duration = Duration::from_secs(5);
const COPY_GRACE: Duration = Duration::from_secs(5);
const DEFAULT_SLOTS: usize = 2;
const READY_POLL: Duration = Duration::from_secs(2);
const MAX_SLOTS: usize = 64;
const ID_LEN: usize = 20;
const DELIVERIES_FILE: &str = "deliveries.json";
const DELIVER_SCRIPT: &str = r#"set -eu
from="$1"; dest="$2/$3"; sha="$4"
tmp="$dest/.whelk-new-$5"; old="$dest/.whelk-old-$5"
trap 'rm -rf "$tmp"' EXIT
mkdir -p "$dest"
rm -rf "$tmp" "$old"
cp -RP "$from" "$tmp"
if [ -e "$dest/$sha" ]; then mv "$dest/$sha" "$old"; fi
mv "$tmp" "$dest/$sha"
rm -rf "$old" || echo "the old copy $old was not removed"
echo "delivered $sha"
"#;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RunRequest {
    pub lane: String,
    pub repo: String,
    pub sha: String,
    pub command: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RunState {
    Queued,
    Running,
    Passed,
    Failed,
    Skipped,
    Cancelled,
    TimedOut,
    Error,
}

impl RunState {
    pub fn finished(self) -> bool {
        !matches!(self, RunState::Queued | RunState::Running)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            RunState::Queued => "queued",
            RunState::Running => "running",
            RunState::Passed => "passed",
            RunState::Failed => "failed",
            RunState::Skipped => "skipped",
            RunState::Cancelled => "cancelled",
            RunState::TimedOut => "timed-out",
            RunState::Error => "error",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunReport {
    pub id: String,
    pub product: String,
    pub lane: String,
    pub repo: String,
    pub sha: String,
    pub state: RunState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    pub queued_at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finished_at: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artifacts_bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delivered_to: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Delivery {
    pub lane: String,
    pub sha: String,
    pub run: String,
    pub volume: String,
    pub path: String,
    pub delivered_at: u64,
}

pub struct Output {
    pub bytes: Vec<u8>,
    pub next: u64,
    pub state: RunState,
}

struct Outcome {
    state: RunState,
    exit_code: Option<i32>,
    reason: Option<String>,
}

impl Outcome {
    fn of(state: RunState, exit_code: Option<i32>, reason: impl Into<String>) -> Outcome {
        Outcome {
            state,
            exit_code,
            reason: Some(reason.into()),
        }
    }

    fn error(reason: impl Into<String>) -> Outcome {
        Outcome::of(RunState::Error, None, reason)
    }
}

struct Live {
    token: Option<String>,
    image: Option<String>,
    cancel: watch::Sender<bool>,
    report: Arc<Mutex<RunReport>>,
    task: Option<tokio::task::JoinHandle<()>>,
}

struct RunsInner {
    slots: Arc<Semaphore>,
    git: PathBuf,
    live: Mutex<BTreeMap<String, Live>>,
    images: tokio::sync::Mutex<()>,
    deliveries: Mutex<()>,
    mac: MacAvailability,
}

#[derive(Clone)]
pub struct Runs {
    inner: Arc<RunsInner>,
}

impl Default for Runs {
    fn default() -> Self {
        Runs::new(DEFAULT_SLOTS, PathBuf::from("git"))
    }
}

struct Job {
    runtime: Runtime,
    git: PathBuf,
    product_dir: PathBuf,
    run_dir: PathBuf,
    repo: PathBuf,
    lane: Lane,
    service_user: Option<String>,
    command: Vec<String>,
    server: Option<(u16, String)>,
    build: Option<(String, Vec<u8>)>,
    mac: Option<MacRunner>,
    runs: Runs,
    report: Arc<Mutex<RunReport>>,
}

impl Runs {
    pub fn new(slots: usize, git: PathBuf) -> Runs {
        Runs::with_mac(
            slots,
            git,
            MacAvailability::Unavailable("this server has no macOS runner.".to_string()),
        )
    }

    pub fn with_mac(slots: usize, git: PathBuf, mac: MacAvailability) -> Runs {
        Runs {
            inner: Arc::new(RunsInner {
                slots: Arc::new(Semaphore::new(slots.clamp(1, MAX_SLOTS))),
                git,
                live: Mutex::new(BTreeMap::new()),
                images: tokio::sync::Mutex::new(()),
                deliveries: Mutex::new(()),
                mac,
            }),
        }
    }

    pub fn from_env() -> Runs {
        let slots = crate::config::setting("RUNS_MAX")
            .and_then(|value| value.trim().parse().ok())
            .unwrap_or(DEFAULT_SLOTS);
        let git = crate::config::setting("GIT")
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| "git".to_string());
        Runs::with_mac(slots, PathBuf::from(git), macos_runner::from_env())
    }

    pub fn macos_report(&self) -> serde_json::Value {
        macos_runner::report(&self.inner.mac)
    }

    pub fn mac_availability(&self) -> &MacAvailability {
        &self.inner.mac
    }

    pub async fn start(
        &self,
        runtime: Runtime,
        dir: PathBuf,
        manifest: Manifest,
        request: RunRequest,
        server_port: u16,
    ) -> Result<RunReport, ProductError> {
        let lane = check_request(&manifest, &request)?.clone();
        let mac = match (&lane.macos, &self.inner.mac) {
            (None, _) => None,
            (Some(_), MacAvailability::Ready(runner)) => Some(runner.clone()),
            (Some(_), MacAvailability::Unavailable(reason)) => {
                return Err(ProductError::Unavailable(format!(
                    "the lane {:?} runs in a macOS VM, and this server has no macOS runner: {reason}",
                    lane.name
                )))
            }
        };
        let repo = dir.join(MIRROR_DIR).join(format!("{}.git", request.repo));
        let mirrored = manifest
            .mirror
            .as_ref()
            .is_some_and(|m| m.repos.contains(&request.repo));
        if !mirrored || !repo.is_dir() {
            return Err(ProductError::Invalid(format!(
                "the product {:?} has no mirror repo {:?}. Name it in mirror.repos of the manifest, and push it to /products/{}/git/{}.git first.",
                manifest.name, request.repo, manifest.name, request.repo
            )));
        }
        let commit = format!("{}^{{commit}}", request.sha);
        if git(&self.inner.git, &repo, &[], &["cat-file", "-e", &commit])
            .await
            .is_err()
        {
            return Err(ProductError::Invalid(format!(
                "the commit {} is not in the mirror repo {:?}. Push it to the mirror first, then start the run again.",
                request.sha, request.repo
            )));
        }
        let build = match &lane.dockerfile {
            Some(path) => Some(
                dockerfile_tag(
                    &self.inner.git,
                    &repo,
                    &manifest.name,
                    &lane.name,
                    path,
                    &request.sha,
                )
                .await
                .map_err(ProductError::Invalid)?,
            ),
            None => None,
        };
        let id = new_id()?;
        let runs_dir = dir.join(RUNS_DIR);
        let run_dir = runs_dir.join(&id);
        make_private_dir(&runs_dir)
            .and_then(|_| make_private_dir(&run_dir))
            .map_err(|e| {
                ProductError::Fault(format!(
                    "could not make the run directory in {}: {e}. Check that this server's user can write there.",
                    runs_dir.display()
                ))
            })?;
        let report = RunReport {
            id: id.clone(),
            product: manifest.name.clone(),
            lane: lane.name.clone(),
            repo: request.repo,
            sha: request.sha,
            state: RunState::Queued,
            exit_code: None,
            reason: None,
            queued_at: now(),
            started_at: None,
            finished_at: None,
            artifacts_bytes: None,
            delivered_to: None,
        };
        let token = match lane.reach_server {
            true => Some(random_hex(32)?),
            false => None,
        };
        let shared = Arc::new(Mutex::new(report.clone()));
        let (cancel, cancelled) = watch::channel(false);
        let job = Job {
            runtime,
            git: self.inner.git.clone(),
            product_dir: dir,
            run_dir,
            repo,
            lane,
            service_user: manifest.service.user.clone(),
            command: request.command,
            server: token.clone().map(|token| (server_port, token)),
            build,
            mac,
            runs: self.clone(),
            report: shared.clone(),
        };
        let image = job.build.as_ref().map(|(tag, _)| tag.clone());
        let _images = self.inner.images.lock().await;
        let mut live = self.inner.live.lock_recover();
        let queued = live
            .values()
            .filter(|l| l.report.lock_recover().state == RunState::Queued)
            .count();
        if queued >= MAX_QUEUED {
            let _ = std::fs::remove_dir_all(&job.run_dir);
            return Err(ProductError::Busy(format!(
                "{MAX_QUEUED} runs already wait for a slot on this server. Start the run again when one finishes."
            )));
        }
        save(&job.run_dir, &report).map_err(ProductError::Fault)?;
        let task = tokio::spawn(self.clone().drive(job, cancelled));
        live.insert(
            id,
            Live {
                token,
                image,
                cancel,
                report: shared,
                task: Some(task),
            },
        );
        Ok(report)
    }

    async fn drive(self, job: Job, cancelled: watch::Receiver<bool>) {
        let slots = self.inner.slots.clone();
        let mut early = cancelled.clone();
        let outcome = tokio::select! {
            permit = slots.acquire_owned() => {
                let _permit = permit;
                job.update(|r| {
                    r.state = RunState::Running;
                    r.started_at = Some(now());
                });
                let outcome = job.execute(cancelled).await;
                job.clean_up().await;
                outcome
            }
            _ = asked_to_cancel(&mut early) => Outcome::of(RunState::Cancelled, None, "cancelled before it started."),
        };
        job.update(|r| {
            r.state = outcome.state;
            r.exit_code = outcome.exit_code;
            r.reason = outcome.reason;
            r.finished_at = Some(now());
        });
        let report = job.report.lock_recover().clone();
        crate::log_info!(
            "run {} of product {} lane {} ended: {}",
            report.id,
            report.product,
            report.lane,
            report.state.as_str()
        );
        self.inner.live.lock_recover().remove(&report.id);
        prune(&job.product_dir.join(RUNS_DIR), KEEP_FINISHED);
    }

    async fn note_image(&self, runtime: &Runtime, dir: &Path, lane: &str, tag: &str) {
        let _held = self.inner.images.lock().await;
        let mut tags = read_tags(dir, lane);
        tags.retain(|t| t != tag);
        tags.push(tag.to_string());
        self.collect(runtime, dir, lane, tags).await;
    }

    pub async fn collect_images(self, runtime: Runtime, dir: PathBuf) {
        let _held = self.inner.images.lock().await;
        let lanes: Vec<String> = std::fs::read_dir(dir.join(IMAGES_DIR))
            .map(|entries| {
                entries
                    .flatten()
                    .filter_map(|e| e.file_name().into_string().ok())
                    .filter(|name| is_slug(name))
                    .collect()
            })
            .unwrap_or_default();
        for lane in lanes {
            let tags = read_tags(&dir, &lane);
            self.collect(&runtime, &dir, &lane, tags).await;
        }
    }

    async fn collect(&self, runtime: &Runtime, dir: &Path, lane: &str, mut tags: Vec<String>) {
        let used: Vec<String> = self
            .inner
            .live
            .lock_recover()
            .values()
            .filter_map(|l| l.image.clone())
            .collect();
        let excess = tags.len().saturating_sub(KEEP_IMAGES);
        let old: Vec<String> = tags[..excess]
            .iter()
            .filter(|tag| !used.contains(tag))
            .cloned()
            .collect();
        for tag in old {
            runtime.quietly(image_remove_args(runtime.kind, &tag)).await;
            if !quiet_ok(runtime, image_exists_args(runtime.kind, &tag)).await {
                tags.retain(|t| *t != tag);
            }
        }
        if let Err(why) = write_tags(dir, lane, &tags) {
            crate::log_warn!("could not record the images of lane {lane}: {why}");
        }
    }

    pub fn admits(&self, presented: &str) -> bool {
        self.inner.live.lock_recover().values().any(|live| {
            live.token.as_deref().is_some_and(|token| {
                crate::http::constant_time_eq(token.as_bytes(), presented.as_bytes())
            })
        })
    }

    pub fn artifacts(&self, dir: &Path, product: &str, id: &str) -> Result<PathBuf, ProductError> {
        let report = self.status(dir, product, id)?;
        let path = dir.join(RUNS_DIR).join(id).join(ARTIFACTS_FILE);
        match report.artifacts_bytes.is_some() && path.is_file() {
            true => Ok(path),
            false => Err(ProductError::NotFound(format!(
                "the run {id} kept no artifacts. A run keeps them only when its lane declares artifacts and the run passed."
            ))),
        }
    }

    pub fn status(&self, dir: &Path, product: &str, id: &str) -> Result<RunReport, ProductError> {
        let missing = || {
            ProductError::NotFound(format!(
                "the product {product:?} has no run {id:?}. List its runs with GET /products/{product}/runs."
            ))
        };
        if !is_run_id(id) {
            return Err(missing());
        }
        let live = self
            .inner
            .live
            .lock_recover()
            .get(id)
            .map(|l| l.report.lock_recover().clone());
        live.or_else(|| load(&dir.join(RUNS_DIR).join(id)))
            .filter(|report| report.product == product)
            .ok_or_else(missing)
    }

    pub fn list(&self, dir: &Path, product: &str) -> Vec<RunReport> {
        let mut ids = run_ids(&dir.join(RUNS_DIR));
        ids.sort_by(|a, b| b.cmp(a));
        ids.iter()
            .filter_map(|id| self.status(dir, product, id).ok())
            .collect()
    }

    pub fn output(
        &self,
        dir: &Path,
        product: &str,
        id: &str,
        from: u64,
    ) -> Result<Output, ProductError> {
        let state = self.status(dir, product, id)?.state;
        let path = dir.join(RUNS_DIR).join(id).join(OUTPUT_FILE);
        let bytes = read_range(&path, from, OUTPUT_CHUNK_BYTES).map_err(|e| {
            ProductError::Fault(format!(
                "could not read {}: {e}. Check that this server's user can read it.",
                path.display()
            ))
        })?;
        Ok(Output {
            next: from + bytes.len() as u64,
            bytes,
            state,
        })
    }

    pub fn cancel(&self, dir: &Path, product: &str, id: &str) -> Result<RunReport, ProductError> {
        let report = self.status(dir, product, id)?;
        if let Some(live) = self.inner.live.lock_recover().get(id) {
            let _ = live.cancel.send(true);
        }
        Ok(report)
    }

    pub async fn stop(&self, product: Option<&str>) {
        let tasks: Vec<_> = self
            .inner
            .live
            .lock_recover()
            .values_mut()
            .filter(|l| product.is_none_or(|p| l.report.lock_recover().product == p))
            .filter_map(|l| {
                let _ = l.cancel.send(true);
                l.task.take()
            })
            .collect();
        for task in tasks {
            let _ = task.await;
        }
    }

    pub fn recover(&self, runtime: &Runtime, dir: &Path, manifest: &Manifest) {
        let runs_dir = dir.join(RUNS_DIR);
        for id in run_ids(&runs_dir) {
            let run_dir = runs_dir.join(&id);
            let Some(mut report) = load(&run_dir).filter(|r| !r.state.finished()) else {
                continue;
            };
            if self.inner.live.lock_recover().contains_key(&id) {
                continue;
            }
            report.state = RunState::Error;
            report.reason =
                Some("Whelk Server stopped during the run. Start the run again.".to_string());
            report.finished_at = Some(now());
            if let Err(why) = save(&run_dir, &report) {
                crate::log_warn!("could not mark run {id} as stopped: {why}");
            }
            let secrets = manifest
                .lane(&report.lane)
                .map(|lane| lane.secrets.clone())
                .unwrap_or_default();
            let runtime = runtime.clone();
            let product = manifest.name.clone();
            let mac = match (&self.inner.mac, manifest.lane(&report.lane)) {
                (MacAvailability::Ready(runner), Some(lane)) if lane.macos.is_some() => {
                    Some(runner.clone())
                }
                _ => None,
            };
            tokio::spawn(async move {
                if let Some(mac) = mac {
                    remove_vm(&mac, &macos_runner::vm_name(&product, &id)).await;
                }
                clean_up(&runtime, &run_dir, &product, &id, &secrets).await;
            });
        }
    }
}

impl Job {
    fn update(&self, change: impl FnOnce(&mut RunReport)) {
        let snapshot = {
            let mut report = self.report.lock_recover();
            change(&mut report);
            report.clone()
        };
        if let Err(why) = save(&self.run_dir, &snapshot) {
            crate::log_warn!("could not record run {}: {why}", snapshot.id);
        }
    }

    fn names(&self) -> (String, String) {
        let report = self.report.lock_recover();
        (report.product.clone(), report.id.clone())
    }

    async fn execute(&self, cancelled: watch::Receiver<bool>) -> Outcome {
        let output = match OutputLog::open(&self.run_dir) {
            Ok(output) => Arc::new(output),
            Err(e) => {
                return Outcome::error(format!(
                    "could not open the run output in {}: {e}. Check that this server's user can write there.",
                    self.run_dir.display()
                ))
            }
        };
        let (product, _) = self.names();
        let injection = match Secrets::of(&self.product_dir).for_lane(&product, &self.lane.secrets)
        {
            Ok(injection) => injection,
            Err(skip) => {
                output.write(format!("{}\n", skip.reason()).as_bytes());
                return Outcome::of(RunState::Skipped, Some(skip.exit_code()), skip.reason());
            }
        };
        if let Err(why) = self.check_out().await {
            output.write(format!("{why}\n").as_bytes());
            return Outcome::error(why);
        }
        let mut cancelled = cancelled;
        let image = match &self.mac {
            Some(_) => String::new(),
            None => match self.image(&output, &mut cancelled).await {
                Ok(image) => image,
                Err(outcome) => return outcome,
            },
        };
        let cache = self.lane_cache().await;
        self.copy_cache(&cache, &output).await;
        let mut outcome = match &self.mac {
            Some(mac) => {
                self.virtualize(mac, &injection, &output, &mut cancelled)
                    .await
            }
            None => {
                self.contain(&injection, &image, output.clone(), &mut cancelled)
                    .await
            }
        };
        if outcome.state == RunState::Passed {
            let kept = match self.keep_artifacts().await {
                Ok(()) => self.deliver(&image, &output, &mut cancelled).await,
                Err(failed) => Err(failed),
            };
            match kept {
                Ok(()) => self.promote_cache(&cache).await,
                Err(failed) => outcome = failed,
            }
        }
        outcome
    }

    fn sha(&self) -> String {
        self.report.lock_recover().sha.clone()
    }

    async fn image(
        &self,
        output: &Arc<OutputLog>,
        cancelled: &mut watch::Receiver<bool>,
    ) -> Result<String, Outcome> {
        let (Some(dockerfile), Some((tag, text))) = (&self.lane.dockerfile, &self.build) else {
            return Ok(self.lane.image.clone().unwrap_or_default());
        };
        let tag = tag.clone();
        let context = dockerfile.rsplit_once('/').map_or("", |(dir, _)| dir);
        let runtime = &self.runtime;
        if quiet_ok(runtime, image_exists_args(runtime.kind, &tag)).await {
            output.write(
                format!(
                    "using the image {tag}, built before from the same dockerfile and context\n"
                )
                .as_bytes(),
            );
            self.runs
                .note_image(runtime, &self.product_dir, &self.lane.name, &tag)
                .await;
            return Ok(tag);
        }
        let file = self.run_dir.join(DOCKERFILE_FILE);
        std::fs::write(&file, text).map_err(|e| {
            Outcome::error(format!(
                "could not write the dockerfile in {}: {e}.",
                self.run_dir.display()
            ))
        })?;
        output.write(format!("building the image {tag} on this server\n").as_bytes());
        let args: Vec<String> = vec![
            "build".into(),
            "--file".into(),
            file.display().to_string(),
            "--tag".into(),
            tag.clone(),
            self.run_dir
                .join(WORK_DIR)
                .join(context)
                .display()
                .to_string(),
        ];
        let mut build = spawn(runtime, args, output, &Redactor::default())?;
        let limit = self.lane.timeout_secs;
        let built = tokio::select! {
            status = build.child.wait() => status.map_err(|e| e.to_string()),
            _ = tokio::time::sleep(Duration::from_secs(limit)) => {
                return Err(Outcome::of(RunState::TimedOut, None, format!("the image build passed the limit of {limit} s and was stopped.")));
            }
            _ = asked_to_cancel(cancelled) => {
                return Err(Outcome::of(RunState::Cancelled, None, "cancelled while the image was built."));
            }
        };
        build.finish_copies().await;
        match built {
            Ok(status) if status.success() => {
                self.runs.note_image(runtime, &self.product_dir, &self.lane.name, &tag).await;
                Ok(tag)
            }
            Ok(status) => Err(Outcome::of(
                RunState::Failed,
                status.code(),
                format!("the image build from {dockerfile} failed ({status}). Read the output for the cause."),
            )),
            Err(why) => Err(Outcome::error(format!("could not read the exit of the image build: {why}."))),
        }
    }

    async fn lane_cache(&self) -> PathBuf {
        let sha = self.sha();
        let mut key = String::from("default");
        if !self.lane.cache_key.is_empty() {
            let mut digest = ring::digest::Context::new(&ring::digest::SHA256);
            for path in &self.lane.cache_key {
                let id = git(
                    &self.git,
                    &self.repo,
                    &[],
                    &["rev-parse", &format!("{sha}:{path}")],
                )
                .await
                .unwrap_or_else(|_| b"missing".to_vec());
                digest.update(format!("{path}\0").as_bytes());
                digest.update(&id);
            }
            key = digest.finish().as_ref()[..8]
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect();
        }
        self.product_dir
            .join(CACHES_DIR)
            .join(&self.lane.name)
            .join(key)
    }

    async fn copy_cache(&self, cache: &Path, output: &OutputLog) {
        let copy = self.run_dir.join(CACHE_DIR);
        if cache.is_dir() {
            if let Err(why) = copy_tree(cache, &copy).await {
                output.write(format!("the lane cache was not copied ({why}), so this run starts with an empty cache\n").as_bytes());
                remove_tree(&self.runtime, &copy).await;
            }
        }
        let _ = std::fs::create_dir_all(&copy);
    }

    async fn promote_cache(&self, cache: &Path) {
        let (_, id) = self.names();
        let Some(lane_dir) = cache.parent() else {
            return;
        };
        let old = lane_dir.join(format!(".old-{id}"));
        let moved = make_private_dir(lane_dir)
            .and_then(|_| match cache.exists() {
                true => std::fs::rename(cache, &old),
                false => Ok(()),
            })
            .and_then(|_| std::fs::rename(self.run_dir.join(CACHE_DIR), cache));
        if let Err(e) = moved {
            crate::log_warn!("the cache of run {id} was not kept: {e}");
        }
        remove_tree(&self.runtime, &old).await;
        prune_caches(lane_dir, KEEP_CACHE_KEYS);
    }

    async fn keep_artifacts(&self) -> Result<(), Outcome> {
        if self.lane.artifacts.is_empty() {
            return Ok(());
        }
        let out = self.run_dir.join(WORK_DIR).join(OUT_DIR);
        let mut bytes = 0;
        for path in &self.lane.artifacts {
            if !inside_without_links(&out, path) {
                return Err(Outcome::of(
                    RunState::Failed,
                    None,
                    format!("the lane declares the artifact out/{path}, and the run did not write it as a file or a directory under /work/out."),
                ));
            }
            bytes += tree_size(&out.join(path));
        }
        let cap = self.lane.artifacts_max_mb * 1024 * 1024;
        if bytes > cap {
            return Err(Outcome::of(
                RunState::Failed,
                Some(0),
                format!("the artifacts are {bytes} bytes, over the cap of {} MB. Raise artifacts_max_mb of the lane, or keep fewer files.", self.lane.artifacts_max_mb),
            ));
        }
        let path = self.run_dir.join(ARTIFACTS_FILE);
        let packed = pack(&out, &self.lane.artifacts, &path).await;
        let size = packed.and_then(|_| {
            std::fs::metadata(&path)
                .map(|m| m.len())
                .map_err(|e| e.to_string())
        });
        match size {
            Ok(size) => {
                self.update(|r| r.artifacts_bytes = Some(size));
                Ok(())
            }
            Err(why) => {
                let _ = std::fs::remove_file(&path);
                Err(Outcome::error(format!("could not pack the artifacts: {why}. Check that the lane writes files that this server's user can read.")))
            }
        }
    }

    async fn deliver(
        &self,
        image: &str,
        output: &Arc<OutputLog>,
        cancelled: &mut watch::Receiver<bool>,
    ) -> Result<(), Outcome> {
        let Some(deliver) = &self.lane.deliver else {
            return Ok(());
        };
        let (product, id) = self.names();
        let sha = self.sha();
        let work = self.run_dir.join(WORK_DIR);
        let from = work.join(&deliver.from);
        let target = format!("{}:{}/{sha}", deliver.volume, deliver.path);
        let refuse = |outcome: Outcome| {
            let why = outcome.reason.clone().unwrap_or_default();
            output.write(format!("{why}\n").as_bytes());
            crate::products::note_in_log(
                &self.product_dir,
                &format!(
                    "run {id} of lane {} delivered nothing: {why}",
                    self.lane.name
                ),
            );
            Err(outcome)
        };
        if !inside_without_links(&work, &deliver.from) || !from.is_dir() {
            return refuse(Outcome::of(
                RunState::Failed,
                None,
                format!("the lane delivers /work/{}, and the run did not write a directory there. Write the build to that directory, with no symbolic link on the path.", deliver.from),
            ));
        }
        output.write(format!("delivering /work/{} to {target}\n", deliver.from).as_bytes());
        let args = deliver_args(
            &self.runtime,
            &DeliverPlan {
                product: &product,
                id: &id,
                image,
                user: self.service_user.as_deref(),
                from: &from,
                volume: &crate::products::volume_name(&product, &deliver.volume),
                path: &deliver.path,
                sha: &sha,
            },
        );
        let mut copy = match spawn(&self.runtime, args, output, &Redactor::default()) {
            Ok(copy) => copy,
            Err(outcome) => return refuse(outcome),
        };
        let container = deliver_container_name(&product, &id);
        let limit = self.lane.timeout_secs;
        let ended = tokio::select! {
            status = copy.child.wait() => status.map_err(|e| format!("could not read the exit of the delivery: {e}.")),
            _ = tokio::time::sleep(Duration::from_secs(limit)) => {
                halt(&self.runtime, &container, &mut copy.child).await;
                Err(format!("the delivery passed the limit of {limit} s and was stopped."))
            }
            _ = asked_to_cancel(cancelled) => {
                halt(&self.runtime, &container, &mut copy.child).await;
                copy.finish_copies().await;
                return refuse(Outcome::of(RunState::Cancelled, None, "cancelled while the build was delivered."));
            }
        };
        copy.finish_copies().await;
        match ended {
            Ok(status) if status.success() => {}
            Ok(status) => return refuse(Outcome::error(format!(
                "the lane passed, and the copy to {target} failed ({status}). Read the output for the cause, and check that the user of the service can write to the volume."
            ))),
            Err(why) => return refuse(Outcome::error(why)),
        }
        self.update(|r| r.delivered_to = Some(target.clone()));
        let delivery = Delivery {
            lane: self.lane.name.clone(),
            sha: sha.clone(),
            run: id.clone(),
            volume: deliver.volume.clone(),
            path: format!("{}/{sha}", deliver.path),
            delivered_at: now(),
        };
        if let Err(why) = self.runs.record_delivery(&self.product_dir, delivery) {
            crate::log_warn!("could not record the delivery of run {id}: {why}");
        }
        crate::products::note_in_log(
            &self.product_dir,
            &format!(
                "run {id} of lane {} delivered {sha} to {target}",
                self.lane.name
            ),
        );
        crate::log_info!("run {id} of product {product} delivered {sha} to {target}");
        Ok(())
    }

    async fn check_out(&self) -> Result<(), String> {
        let work = self.run_dir.join(WORK_DIR);
        std::fs::create_dir_all(&work).map_err(|e| {
            format!(
                "could not make the work directory {}: {e}. Check that this server's user can write there.",
                work.display()
            )
        })?;
        let (sha, repo) = {
            let report = self.report.lock_recover();
            (report.sha.clone(), report.repo.clone())
        };
        let index = self.run_dir.join(INDEX_FILE);
        let env = [
            ("GIT_INDEX_FILE", index.as_path()),
            ("GIT_WORK_TREE", &work),
        ];
        let checked_out = async {
            git(&self.git, &self.repo, &env, &["read-tree", &sha]).await?;
            git(&self.git, &self.repo, &env, &["checkout-index", "--all"]).await
        }
        .await;
        let _ = std::fs::remove_file(&index);
        checked_out.map(|_| ()).map_err(|why| {
            format!("could not check out {sha} from the mirror repo {repo:?}: {why}")
        })
    }

    async fn contain(
        &self,
        injection: &Injection,
        image: &str,
        output: Arc<OutputLog>,
        cancelled: &mut watch::Receiver<bool>,
    ) -> Outcome {
        let runtime = &self.runtime;
        let (product, id) = self.names();
        let sha = self.sha();
        let work = self.run_dir.join(WORK_DIR);
        if work.to_string_lossy().contains([':', ',']) {
            return Outcome::error(format!(
                "the work directory {} holds a colon or a comma, which the runtime cannot mount. Set WHELK_PRODUCTS_ROOT to a path without one.",
                work.display()
            ));
        }
        let redactor = Redactor::new(
            injection
                .values()
                .iter()
                .map(|(_, value)| value.clone())
                .chain(self.server.as_ref().map(|(_, token)| token.clone())),
        );
        let mut env_file = None;
        let mut handed = Vec::new();
        let mut text = String::new();
        if let Some((port, token)) = &self.server {
            let url = runtime.server_url(*port);
            text.push_str(&format!(
                "WHELK_SERVER_URL={url}\nWHELK_SERVER_TOKEN={token}\n"
            ));
            if runtime.kind == Kind::AppleContainer && !self.lane.network {
                output.write(b"on Apple container, reach_server gives this run the full network, because a container there reaches the server only through its network\n");
            }
        }
        if runtime.kind == Kind::AppleContainer {
            for (name, value) in injection.values() {
                text.push_str(&format!("{name}={value}\n"));
            }
        }
        if !text.is_empty() {
            let path = self.run_dir.join(ENV_FILE);
            if let Err(e) = whelk_core::secret_file::write_private_file(&path, &text) {
                return Outcome::error(format!(
                    "could not write the lane environment in {}: {e}. Check that this server's user can write there.",
                    self.run_dir.display()
                ));
            }
            env_file = Some(path);
        }
        match runtime.kind {
            Kind::AppleContainer => {}
            Kind::Podman => {
                for (name, value) in injection.values() {
                    let secret = run_secret_name(&product, &id, name);
                    let args = ["secret", "create", &secret, "-"]
                        .map(String::from)
                        .to_vec();
                    if let Err(why) = runtime.create_secret(args, value).await {
                        return Outcome::error(format!(
                            "could not hand the secret {name} to podman: {}. Check that podman works for this server's user.",
                            redactor.mask_text(&why)
                        ));
                    }
                    handed.push(name.clone());
                }
            }
        }
        let args = lane_run_args(
            runtime,
            &RunPlan {
                product: &product,
                id: &id,
                lane: &self.lane,
                image,
                sha: &sha,
                work: &work,
                cache: &self.run_dir.join(CACHE_DIR),
                server_port: self.server.as_ref().map(|(port, _)| *port),
                env_file: env_file.as_deref(),
                secrets: &handed,
                command: &self.command,
            },
        );
        let mut run = match spawn(runtime, args, &output, &redactor) {
            Ok(run) => run,
            Err(outcome) => return outcome,
        };
        let container = run_container_name(&product, &id);
        let limit = self.lane.timeout_secs;
        let outcome = tokio::select! {
            status = run.child.wait() => exited(status),
            _ = tokio::time::sleep(Duration::from_secs(limit)) => {
                halt(runtime, &container, &mut run.child).await;
                Outcome::of(RunState::TimedOut, None, format!("the run passed its limit of {limit} s and was stopped. Raise timeout_secs of the lane, or make the lane faster."))
            }
            _ = asked_to_cancel(cancelled) => {
                halt(runtime, &container, &mut run.child).await;
                Outcome::of(RunState::Cancelled, None, "cancelled while it ran.")
            }
        };
        run.finish_copies().await;
        outcome
    }

    async fn virtualize(
        &self,
        mac: &MacRunner,
        injection: &Injection,
        output: &Arc<OutputLog>,
        cancelled: &mut watch::Receiver<bool>,
    ) -> Outcome {
        let vms = mac.vms();
        let _vm = match vms.clone().try_acquire_owned() {
            Ok(permit) => permit,
            Err(_) => {
                output.write(format!("the {MAX_VMS} macOS VMs that Apple permits on this Mac are in use, so this run waits for one\n").as_bytes());
                tokio::select! {
                    permit = vms.acquire_owned() => match permit {
                        Ok(permit) => permit,
                        Err(_) => return Outcome::error("the macOS runner closed. Restart Whelk Server."),
                    },
                    _ = asked_to_cancel(cancelled) => {
                        return Outcome::of(RunState::Cancelled, None, "cancelled while it waited for a macOS VM.");
                    }
                }
            }
        };
        let (product, id) = self.names();
        let vm = macos_runner::vm_name(&product, &id);
        let redactor = injection.redactor();
        let outcome = self
            .in_vm(mac, &vm, injection, output, &redactor, cancelled)
            .await;
        remove_vm(mac, &vm).await;
        output.write(format!("the VM {vm} is stopped and deleted\n").as_bytes());
        outcome
    }

    async fn in_vm(
        &self,
        mac: &MacRunner,
        vm: &str,
        injection: &Injection,
        output: &Arc<OutputLog>,
        redactor: &Redactor,
        cancelled: &mut watch::Receiver<bool>,
    ) -> Outcome {
        let work = self.run_dir.join(WORK_DIR);
        if work.to_string_lossy().contains(':') {
            return Outcome::error(format!(
                "the work directory {} holds a colon, which tart cannot share into the VM. Set WHELK_PRODUCTS_ROOT to a path without one.",
                work.display()
            ));
        }
        let deadline = tokio::time::Instant::now() + Duration::from_secs(self.lane.timeout_secs);
        output.write(format!("cloning the golden image {} to the VM {vm}\n", mac.image).as_bytes());
        if let Err(why) = vm_tool(mac, macos_runner::clone_args(&mac.image, vm)).await {
            return Outcome::error(format!(
                "could not clone the golden image {}: {why}. Check the image with `tart list`.",
                mac.image
            ));
        }
        let size = macos_runner::set_args(vm, self.lane.cpus, self.lane.memory_mb);
        if let Err(why) = vm_tool(mac, size).await {
            return Outcome::error(format!("could not set the size of the VM {vm}: {why}."));
        }
        let shares =
            macos_runner::run_args(vm, &work, &self.run_dir.join(CACHE_DIR), self.lane.network);
        let mut boot = match launch(&mac.tool, shares, output, redactor, false) {
            Ok(boot) => boot,
            Err(e) => return Outcome::error(tool_missing(mac, &e)),
        };
        let outcome = match self.boot(mac, vm, &mut boot, deadline, cancelled).await {
            Ok(()) => {
                self.exec(mac, vm, injection, output, redactor, deadline, cancelled)
                    .await
            }
            Err(outcome) => outcome,
        };
        vm_quietly(mac, macos_runner::stop_args(vm)).await;
        let grace = Duration::from_secs(STOP_SECS) + STOP_GRACE;
        if tokio::time::timeout(grace, boot.child.wait())
            .await
            .is_err()
        {
            let _ = boot.child.kill().await;
        }
        boot.finish_copies().await;
        outcome
    }

    async fn boot(
        &self,
        mac: &MacRunner,
        vm: &str,
        boot: &mut Watched,
        deadline: tokio::time::Instant,
        cancelled: &mut watch::Receiver<bool>,
    ) -> Result<(), Outcome> {
        let limit = self.lane.timeout_secs;
        let ready = async {
            loop {
                if vm_tool(mac, macos_runner::ready_args(vm)).await.is_ok() {
                    return Ok(());
                }
                if let Ok(Some(status)) = boot.child.try_wait() {
                    return Err(format!("the VM {vm} stopped before it was ready ({status}). Read the output for the cause."));
                }
                tokio::time::sleep(READY_POLL).await;
            }
        };
        tokio::select! {
            ready = ready => ready.map_err(Outcome::error),
            _ = tokio::time::sleep_until(deadline) => Err(Outcome::of(
                RunState::TimedOut,
                None,
                format!("the VM was not ready within the limit of {limit} s and was stopped. Raise timeout_secs of the lane."),
            )),
            _ = asked_to_cancel(cancelled) => Err(Outcome::of(RunState::Cancelled, None, "cancelled while the VM started.")),
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn exec(
        &self,
        mac: &MacRunner,
        vm: &str,
        injection: &Injection,
        output: &Arc<OutputLog>,
        redactor: &Redactor,
        deadline: tokio::time::Instant,
        cancelled: &mut watch::Receiver<bool>,
    ) -> Outcome {
        use tokio::io::AsyncWriteExt;
        let limit = self.lane.timeout_secs;
        let (_, id) = self.names();
        let sha = self.sha();
        let run = [
            ("WHELK_RUN_ID", id.as_str()),
            ("WHELK_RUN_LANE", self.lane.name.as_str()),
            ("WHELK_RUN_SHA", sha.as_str()),
        ];
        let mac_lane = self.lane.macos.clone().unwrap_or_default();
        let block = macos_runner::stdin_block(&mac_lane, &run, injection.values());
        let args = macos_runner::exec_args(vm, &self.command);
        let mut exec = match launch(&mac.tool, args, output, redactor, true) {
            Ok(exec) => exec,
            Err(e) => return Outcome::error(tool_missing(mac, &e)),
        };
        if let Some(mut stdin) = exec.child.stdin.take() {
            if let Err(e) = stdin.write_all(block.as_bytes()).await {
                let _ = exec.child.kill().await;
                exec.finish_copies().await;
                return Outcome::error(format!(
                    "could not hand the environment to the VM {vm}: {e}."
                ));
            }
        }
        let outcome = tokio::select! {
            status = exec.child.wait() => exited(status),
            _ = tokio::time::sleep_until(deadline) => {
                let _ = exec.child.kill().await;
                Outcome::of(RunState::TimedOut, None, format!("the run passed its limit of {limit} s and was stopped. Raise timeout_secs of the lane, or make the lane faster."))
            }
            _ = asked_to_cancel(cancelled) => {
                let _ = exec.child.kill().await;
                Outcome::of(RunState::Cancelled, None, "cancelled while it ran.")
            }
        };
        exec.finish_copies().await;
        outcome
    }

    async fn clean_up(&self) {
        let (product, id) = self.names();
        clean_up(
            &self.runtime,
            &self.run_dir,
            &product,
            &id,
            &self.lane.secrets,
        )
        .await;
    }
}

async fn asked_to_cancel(cancelled: &mut watch::Receiver<bool>) {
    let _ = cancelled.wait_for(|c| *c).await;
}

async fn halt(runtime: &Runtime, container: &str, child: &mut tokio::process::Child) {
    runtime
        .quietly(runtime.stop_container_args(container, STOP_SECS))
        .await;
    let grace = Duration::from_secs(STOP_SECS) + STOP_GRACE;
    if tokio::time::timeout(grace, child.wait()).await.is_err() {
        let _ = child.kill().await;
    }
}

fn exited(status: std::io::Result<std::process::ExitStatus>) -> Outcome {
    match status.map(|s| s.code()) {
        Ok(Some(0)) => Outcome {
            state: RunState::Passed,
            exit_code: Some(0),
            reason: None,
        },
        Ok(Some(SKIP_EXIT)) => Outcome::of(
            RunState::Skipped,
            Some(SKIP_EXIT),
            "the lane exited 78, which asks to skip it.",
        ),
        Ok(Some(code)) => Outcome::of(
            RunState::Failed,
            Some(code),
            format!("the lane exited {code}. Read the output for the cause."),
        ),
        Ok(None) => Outcome::of(
            RunState::Failed,
            None,
            "the runtime process ended on a signal. Read the output for the cause.",
        ),
        Err(e) => Outcome::error(format!("could not read the exit of the runtime: {e}.")),
    }
}

async fn clean_up(runtime: &Runtime, run_dir: &Path, product: &str, id: &str, secrets: &[String]) {
    for container in [
        run_container_name(product, id),
        deliver_container_name(product, id),
    ] {
        runtime
            .quietly(runtime.remove_container_args(&container))
            .await;
    }
    if runtime.kind == Kind::Podman {
        for name in secrets {
            let secret = run_secret_name(product, id, name);
            runtime
                .quietly(["secret", "rm", &secret].map(String::from).to_vec())
                .await;
        }
    }
    let _ = std::fs::remove_file(run_dir.join(ENV_FILE));
    let _ = std::fs::remove_file(run_dir.join(DOCKERFILE_FILE));
    remove_tree(runtime, &run_dir.join(WORK_DIR)).await;
    remove_tree(runtime, &run_dir.join(CACHE_DIR)).await;
}

async fn remove_tree(runtime: &Runtime, path: &Path) {
    if path.exists() && std::fs::remove_dir_all(path).is_err() && runtime.kind == Kind::Podman {
        let path = path.display().to_string();
        runtime
            .quietly(["unshare", "rm", "-rf", &path].map(String::from).to_vec())
            .await;
    }
}

struct Watched {
    child: tokio::process::Child,
    copies: Vec<tokio::task::JoinHandle<()>>,
}

impl Watched {
    async fn finish_copies(self) {
        for task in self.copies {
            let _ = tokio::time::timeout(COPY_GRACE, task).await;
        }
    }
}

fn spawn(
    runtime: &Runtime,
    args: Vec<String>,
    output: &Arc<OutputLog>,
    redactor: &Redactor,
) -> Result<Watched, Outcome> {
    launch(&runtime.program, args, output, redactor, false).map_err(|e| {
        Outcome::error(format!(
            "could not start {}: {e}. Install the container runtime for this server's user, or set WHELK_SERVER_CONTAINER_RUNTIME to its path.",
            runtime.program.display()
        ))
    })
}

fn launch(
    program: &Path,
    args: Vec<String>,
    output: &Arc<OutputLog>,
    redactor: &Redactor,
    stdin: bool,
) -> std::io::Result<Watched> {
    let mut child = tokio::process::Command::from(whelk_connectors::child_env::command(program))
        .args(args)
        .stdin(match stdin {
            true => Stdio::piped(),
            false => Stdio::null(),
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()?;
    let mut copies = Vec::new();
    if let Some(out) = child.stdout.take() {
        copies.push(tokio::spawn(copy(out, output.clone(), redactor.clone())));
    }
    if let Some(err) = child.stderr.take() {
        copies.push(tokio::spawn(copy(err, output.clone(), redactor.clone())));
    }
    Ok(Watched { child, copies })
}

fn tool_missing(mac: &MacRunner, e: &std::io::Error) -> String {
    format!(
        "could not start {}: {e}. Install tart for this server's user, or set WHELK_SERVER_MACOS_TOOL to its path.",
        mac.tool.display()
    )
}

async fn vm_tool(mac: &MacRunner, args: Vec<String>) -> Result<(), String> {
    let output = tokio::process::Command::from(whelk_connectors::child_env::command(&mac.tool))
        .args(args)
        .stdin(Stdio::null())
        .kill_on_drop(true)
        .output()
        .await
        .map_err(|e| tool_missing(mac, &e))?;
    match output.status.success() {
        true => Ok(()),
        false => Err(format!(
            "{} ({})",
            String::from_utf8_lossy(&output.stderr).trim(),
            output.status
        )),
    }
}

async fn vm_quietly(mac: &MacRunner, args: Vec<String>) {
    if let Err(why) = vm_tool(mac, args).await {
        crate::log_warn!("the macOS runner tool failed: {why}");
    }
}

async fn remove_vm(mac: &MacRunner, vm: &str) {
    let _ = vm_tool(mac, macos_runner::stop_args(vm)).await;
    vm_quietly(mac, macos_runner::delete_args(vm)).await;
}

async fn quiet_ok(runtime: &Runtime, args: Vec<String>) -> bool {
    tokio::process::Command::from(whelk_connectors::child_env::command(&runtime.program))
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .await
        .is_ok_and(|s| s.success())
}

pub fn image_exists_args(kind: Kind, tag: &str) -> Vec<String> {
    let verb: &[&str] = match kind {
        Kind::Podman => &["image", "exists"],
        Kind::AppleContainer => &["image", "inspect"],
    };
    let mut args: Vec<String> = verb.iter().map(|s| s.to_string()).collect();
    args.push(tag.to_string());
    args
}

pub fn image_remove_args(kind: Kind, tag: &str) -> Vec<String> {
    let verb = match kind {
        Kind::Podman => "rm",
        Kind::AppleContainer => "delete",
    };
    vec!["image".to_string(), verb.to_string(), tag.to_string()]
}

fn read_tags(dir: &Path, lane: &str) -> Vec<String> {
    std::fs::read_to_string(dir.join(IMAGES_DIR).join(lane))
        .map(|text| text.lines().map(String::from).collect())
        .unwrap_or_default()
}

fn write_tags(dir: &Path, lane: &str, tags: &[String]) -> Result<(), String> {
    let images = dir.join(IMAGES_DIR);
    make_private_dir(&images).map_err(|e| e.to_string())?;
    let temp = images.join(format!(".{lane}.tmp"));
    let text: String = tags.iter().map(|tag| format!("{tag}\n")).collect();
    std::fs::write(&temp, text)
        .and_then(|_| std::fs::rename(&temp, images.join(lane)))
        .map_err(|e| e.to_string())
}

async fn dockerfile_tag(
    program: &Path,
    repo: &Path,
    product: &str,
    lane: &str,
    dockerfile: &str,
    sha: &str,
) -> Result<(String, Vec<u8>), String> {
    let text = git(program, repo, &[], &["cat-file", "blob", &format!("{sha}:{dockerfile}")])
        .await
        .map_err(|why| {
            format!("the commit {sha} has no dockerfile at {dockerfile:?} ({why}). Commit it, or fix dockerfile in the lane.")
        })?;
    let context = dockerfile.rsplit_once('/').map_or("", |(dir, _)| dir);
    let tree = git(
        program,
        repo,
        &[],
        &["rev-parse", &format!("{sha}:{context}")],
    )
    .await
    .map_err(|why| format!("could not hash the build context {context:?}: {why}"))?;
    let mut digest = ring::digest::Context::new(&ring::digest::SHA256);
    digest.update(&text);
    digest.update(b"\n");
    digest.update(&tree);
    let hash: String = digest
        .finish()
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    Ok((format!("whelk-{product}_lane-{lane}:{hash}"), text))
}

async fn copy_tree(from: &Path, to: &Path) -> Result<(), String> {
    let attempts: &[&[&str]] = if cfg!(target_os = "macos") {
        &[&["-c", "-R", "-p"], &["-R", "-p"]]
    } else {
        &[&["-a", "--reflink=auto"]]
    };
    let mut why = String::new();
    for flags in attempts {
        let output = tokio::process::Command::new("cp")
            .args(*flags)
            .arg(from)
            .arg(to)
            .stdin(Stdio::null())
            .output()
            .await
            .map_err(|e| e.to_string())?;
        if output.status.success() {
            return Ok(());
        }
        why = String::from_utf8_lossy(&output.stderr).trim().to_string();
        let _ = std::fs::remove_dir_all(to);
    }
    Err(why)
}

fn prune_caches(lane_dir: &Path, keep: usize) {
    let Ok(entries) = std::fs::read_dir(lane_dir) else {
        return;
    };
    let mut keys: Vec<(std::time::SystemTime, PathBuf)> = entries
        .flatten()
        .filter(|e| !e.file_name().to_string_lossy().starts_with('.'))
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    keys.sort_by_key(|key| std::cmp::Reverse(key.0));
    for (_, path) in keys.into_iter().skip(keep) {
        let _ = std::fs::remove_dir_all(path);
    }
}

fn inside_without_links(root: &Path, path: &str) -> bool {
    let mut at = root.to_path_buf();
    let parts: Vec<&str> = path.split('/').collect();
    let is_dir = |p: &Path| std::fs::symlink_metadata(p).is_ok_and(|m| m.is_dir());
    if !is_dir(&at) {
        return false;
    }
    for (index, part) in parts.iter().enumerate() {
        at.push(part);
        let Ok(meta) = std::fs::symlink_metadata(&at) else {
            return false;
        };
        let last = index + 1 == parts.len();
        if (!last && !meta.is_dir()) || (last && !meta.is_dir() && !meta.is_file()) {
            return false;
        }
    }
    true
}

fn tree_size(path: &Path) -> u64 {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return 0;
    };
    if !meta.is_dir() {
        return meta.len();
    }
    std::fs::read_dir(path)
        .map(|entries| entries.flatten().map(|e| tree_size(&e.path())).sum())
        .unwrap_or(0)
}

async fn pack(out: &Path, paths: &[String], into: &Path) -> Result<(), String> {
    let file = crate::products::open_append(into).map_err(|e| e.to_string())?;
    file.set_len(0).map_err(|e| e.to_string())?;
    let output = tokio::process::Command::new("tar")
        .arg("-C")
        .arg(out)
        .args(["-cf", "-", "--"])
        .args(paths)
        .stdin(Stdio::null())
        .stdout(Stdio::from(file))
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("could not start tar: {e}"))?
        .wait_with_output()
        .await
        .map_err(|e| e.to_string())?;
    match output.status.success() {
        true => Ok(()),
        false => Err(String::from_utf8_lossy(&output.stderr).trim().to_string()),
    }
}

pub struct RunPlan<'a> {
    pub product: &'a str,
    pub id: &'a str,
    pub lane: &'a Lane,
    pub image: &'a str,
    pub sha: &'a str,
    pub work: &'a Path,
    pub cache: &'a Path,
    pub server_port: Option<u16>,
    pub env_file: Option<&'a Path>,
    pub secrets: &'a [String],
    pub command: &'a [String],
}

pub fn run_container_name(product: &str, id: &str) -> String {
    format!("whelk-{product}_run-{id}")
}

pub fn deliver_container_name(product: &str, id: &str) -> String {
    format!("whelk-{product}_deliver-{id}")
}

pub struct DeliverPlan<'a> {
    pub product: &'a str,
    pub id: &'a str,
    pub image: &'a str,
    pub user: Option<&'a str>,
    pub from: &'a Path,
    pub volume: &'a str,
    pub path: &'a str,
    pub sha: &'a str,
}

pub fn deliver_args(runtime: &Runtime, plan: &DeliverPlan) -> Vec<String> {
    let mut args: Vec<String> = vec![
        "run".into(),
        "--rm".into(),
        "--name".into(),
        deliver_container_name(plan.product, plan.id),
        "--read-only".into(),
        "--init".into(),
    ];
    let (platform, from_mount): (&[&str], &str) = match runtime.kind {
        Kind::Podman => (&["--security-opt", "no-new-privileges"], ":ro,Z"),
        Kind::AppleContainer => (&["--progress", "none"], ""),
    };
    args.extend(platform.iter().map(|s| s.to_string()));
    args.extend([
        "--network".into(),
        "none".into(),
        "--user".into(),
        plan.user.unwrap_or("0").to_string(),
        "--volume".into(),
        format!("{}:/from{from_mount}", plan.from.display()),
        "--volume".into(),
        format!("{}:/volume", plan.volume),
        "--entrypoint".into(),
        "sh".into(),
        plan.image.to_string(),
        "-c".into(),
        DELIVER_SCRIPT.into(),
        "sh".into(),
        "/from".into(),
        "/volume".into(),
        plan.path.to_string(),
        plan.sha.to_string(),
        plan.id.to_string(),
    ]);
    args
}

pub fn deliveries(dir: &Path) -> Vec<Delivery> {
    read_deliveries(dir).into_values().collect()
}

fn read_deliveries(dir: &Path) -> BTreeMap<String, Delivery> {
    std::fs::read_to_string(dir.join(DELIVERIES_FILE))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

impl Runs {
    fn record_delivery(&self, dir: &Path, delivery: Delivery) -> Result<(), String> {
        let _held = self.inner.deliveries.lock_recover();
        let mut all = read_deliveries(dir);
        all.insert(delivery.lane.clone(), delivery);
        let text = serde_json::to_string_pretty(&all).map_err(|e| e.to_string())?;
        let temp = dir.join(format!("{DELIVERIES_FILE}.tmp"));
        std::fs::write(&temp, text)
            .and_then(|_| std::fs::rename(&temp, dir.join(DELIVERIES_FILE)))
            .map_err(|e| e.to_string())
    }
}

pub fn run_secret_name(product: &str, id: &str, name: &str) -> String {
    format!("whelk-{product}_run-{id}-{name}")
}

pub fn lane_run_args(runtime: &Runtime, plan: &RunPlan) -> Vec<String> {
    let lane = plan.lane;
    let mut args: Vec<String> = vec![
        "run".into(),
        "--rm".into(),
        "--name".into(),
        run_container_name(plan.product, plan.id),
        "--read-only".into(),
        "--init".into(),
    ];
    let platform: &[&str] = match runtime.kind {
        Kind::Podman => &[
            "--security-opt",
            "no-new-privileges",
            "--pids-limit",
            PIDS_LIMIT,
        ],
        Kind::AppleContainer => &["--progress", "none", "--tmpfs", "/tmp"],
    };
    args.extend(platform.iter().map(|s| s.to_string()));
    let network: Vec<String> = match (lane.network, plan.server_port) {
        (false, None) => vec!["--network".into(), "none".into()],
        (general, Some(port)) => runtime.reach_network(&[port], general),
        (true, None) => Vec::new(),
    };
    args.extend(network);
    args.extend([
        "--memory".into(),
        format!("{}M", lane.memory_mb),
        "--cpus".into(),
        lane.cpus.to_string(),
        "--workdir".into(),
        "/work".into(),
    ]);
    for (key, value) in [
        ("WHELK_RUN_ID", plan.id),
        ("WHELK_RUN_LANE", lane.name.as_str()),
        ("WHELK_RUN_SHA", plan.sha),
    ] {
        args.extend(["--env".into(), format!("{key}={value}")]);
    }
    let relabel = if runtime.kind == Kind::Podman {
        ":Z"
    } else {
        ""
    };
    args.extend([
        "--volume".into(),
        format!("{}:/work{relabel}", plan.work.display()),
        "--volume".into(),
        format!("{}:/cache{relabel}", plan.cache.display()),
    ]);
    if let Some(file) = plan.env_file {
        args.extend(["--env-file".into(), file.display().to_string()]);
    }
    for name in plan.secrets {
        args.extend([
            "--secret".into(),
            format!(
                "{},type=env,target={name}",
                run_secret_name(plan.product, plan.id, name)
            ),
        ]);
    }
    args.push(plan.image.to_string());
    args.extend(plan.command.iter().cloned());
    args
}

fn check_request<'m>(
    manifest: &'m Manifest,
    request: &RunRequest,
) -> Result<&'m Lane, ProductError> {
    let lane = manifest.lane(&request.lane).ok_or_else(|| {
        let names: Vec<&str> = manifest.lanes.iter().map(|l| l.name.as_str()).collect();
        ProductError::Invalid(format!(
            "the product {:?} declares no lane {:?}. Its lanes are: {}.",
            manifest.name,
            request.lane,
            names.join(", ")
        ))
    })?;
    if !is_slug(&request.repo) {
        return Err(ProductError::Invalid(format!(
            "the repo name {:?} is not usable. Send the name of a mirror repo: lowercase letters, digits and dashes.",
            request.repo
        )));
    }
    if !is_sha(&request.sha) {
        return Err(ProductError::Invalid(format!(
            "the sha {:?} is not a full commit id. Send the 40 or 64 lowercase hex digits of the commit.",
            request.sha
        )));
    }
    let command = &request.command;
    if command.is_empty()
        || command.len() > MAX_COMMAND_ARGS
        || command[0].is_empty()
        || command
            .iter()
            .any(|a| a.len() > MAX_ARG_BYTES || a.contains('\0'))
    {
        return Err(ProductError::Invalid(format!(
            "the command is not usable. Send 1 to {MAX_COMMAND_ARGS} arguments of {MAX_ARG_BYTES} bytes or fewer, with no NUL byte. The first names the program to run in the lane image."
        )));
    }
    Ok(lane)
}

fn is_sha(text: &str) -> bool {
    matches!(text.len(), 40 | 64)
        && text
            .chars()
            .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c))
}

fn is_run_id(text: &str) -> bool {
    text.len() == ID_LEN
        && text
            .chars()
            .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c))
}

fn random_hex(len: usize) -> Result<String, ProductError> {
    let mut bytes = vec![0u8; len];
    ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut bytes).map_err(|_| {
        ProductError::Fault(
            "this host gave no random bytes for the run. Start the run again.".to_string(),
        )
    })?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

fn new_id() -> Result<String, ProductError> {
    let random = random_hex(4)?;
    let millis = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    Ok(format!("{:012x}{random}", millis & 0xffff_ffff_ffff))
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn make_private_dir(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

fn save(run_dir: &Path, report: &RunReport) -> Result<(), String> {
    let text = serde_json::to_string_pretty(report).map_err(|e| e.to_string())?;
    let temp = run_dir.join(format!("{RECORD_FILE}.tmp"));
    std::fs::write(&temp, text)
        .and_then(|_| std::fs::rename(&temp, run_dir.join(RECORD_FILE)))
        .map_err(|e| {
            format!(
                "could not write the run record in {}: {e}. Check that this server's user can write there.",
                run_dir.display()
            )
        })
}

fn load(run_dir: &Path) -> Option<RunReport> {
    serde_json::from_str(&std::fs::read_to_string(run_dir.join(RECORD_FILE)).ok()?).ok()
}

fn run_ids(runs_dir: &Path) -> Vec<String> {
    std::fs::read_dir(runs_dir)
        .map(|entries| {
            entries
                .flatten()
                .filter_map(|e| e.file_name().into_string().ok())
                .filter(|name| is_run_id(name))
                .collect()
        })
        .unwrap_or_default()
}

fn prune(runs_dir: &Path, keep: usize) {
    let mut finished: Vec<String> = run_ids(runs_dir)
        .into_iter()
        .filter(|id| load(&runs_dir.join(id)).is_some_and(|r| r.state.finished()))
        .collect();
    finished.sort();
    let excess = finished.len().saturating_sub(keep);
    for id in &finished[..excess] {
        let _ = std::fs::remove_dir_all(runs_dir.join(id));
    }
}

fn read_range(path: &Path, from: u64, most: u64) -> std::io::Result<Vec<u8>> {
    use std::io::{Read, Seek, SeekFrom};
    let mut file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    file.seek(SeekFrom::Start(from))?;
    let mut bytes = Vec::new();
    file.take(most).read_to_end(&mut bytes)?;
    Ok(bytes)
}

async fn git(
    program: &Path,
    repo: &Path,
    env: &[(&str, &Path)],
    args: &[&str],
) -> Result<Vec<u8>, String> {
    let mut command = tokio::process::Command::new(program);
    command
        .env_clear()
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_DIR", repo);
    for (key, value) in env {
        command.env(key, value);
    }
    let output = command
        .args(args)
        .stdin(Stdio::null())
        .output()
        .await
        .map_err(|e| {
            format!(
                "could not start {}: {e}. Install git for this server's user, or set WHELK_SERVER_GIT to its path.",
                program.display()
            )
        })?;
    if output.status.success() {
        Ok(output.stdout)
    } else {
        Err(String::from_utf8_lossy(&output.stderr).trim().to_string())
    }
}

struct OutputLog {
    file: Mutex<(std::fs::File, u64)>,
}

impl OutputLog {
    fn open(run_dir: &Path) -> std::io::Result<OutputLog> {
        let file = crate::products::open_append(&run_dir.join(OUTPUT_FILE))?;
        let size = file.metadata()?.len();
        Ok(OutputLog {
            file: Mutex::new((file, size)),
        })
    }

    fn write(&self, bytes: &[u8]) {
        use std::io::Write;
        let mut guard = self.file.lock_recover();
        if guard.1 >= OUTPUT_CAP_BYTES {
            return;
        }
        let room = (OUTPUT_CAP_BYTES - guard.1) as usize;
        if bytes.len() <= room {
            let _ = guard.0.write_all(bytes);
            guard.1 += bytes.len() as u64;
            return;
        }
        let note = format!(
            "\n[the output passed {} MB, and Whelk Server dropped the rest]\n",
            OUTPUT_CAP_BYTES / (1024 * 1024)
        );
        let _ = guard.0.write_all(&bytes[..room]);
        let _ = guard.0.write_all(note.as_bytes());
        guard.1 = OUTPUT_CAP_BYTES;
    }
}

async fn copy(
    mut from: impl tokio::io::AsyncRead + Unpin,
    output: Arc<OutputLog>,
    redactor: Redactor,
) {
    use tokio::io::AsyncReadExt;
    let mut masking = redactor.stream();
    let mut buffer = vec![0u8; 8192];
    while let Ok(read) = from.read(&mut buffer).await {
        if read == 0 {
            break;
        }
        output.write(&masking.push(&buffer[..read]));
    }
    output.write(&masking.finish());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::products::{Availability, Backoff, Products};

    const DIGEST: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    fn manifest(lane: &str) -> Manifest {
        Manifest::parse(&format!(
            r#"{{"name":"app","service":{{"image":"ghcr.io/example/app@sha256:{DIGEST}","restart":"on-failure","volumes":[{{"name":"state","path":"/var/lib/app"}}]}},"mirror":{{"repos":["main"]}},"lanes":[{lane}]}}"#
        ))
        .expect("a valid manifest")
    }

    fn lane_json(extra: &str) -> String {
        format!(r#"{{"name":"image","image":"docker.io/library/rust@sha256:{DIGEST}"{extra}}}"#)
    }

    struct Fake {
        dir: PathBuf,
        products: Products,
        sha: String,
    }

    impl Drop for Fake {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    fn sh(dir: &Path, script: &str) -> String {
        let output = std::process::Command::new("sh")
            .arg("-c")
            .arg(script)
            .current_dir(dir)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_AUTHOR_NAME", "Whelk Test")
            .env("GIT_AUTHOR_EMAIL", "test@example.invalid")
            .env("GIT_COMMITTER_NAME", "Whelk Test")
            .env("GIT_COMMITTER_EMAIL", "test@example.invalid")
            .output()
            .unwrap();
        assert!(output.status.success(), "{script}: {output:?}");
        String::from_utf8(output.stdout).unwrap().trim().to_string()
    }

    async fn fake(kind: Kind, slots: usize, lane: &str) -> Fake {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "whelk-runs-{}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(dir.join("source")).unwrap();
        let sha = sh(
            &dir.join("source"),
            "git init -q && echo hello-from-the-mirror > hello.txt && git add . && git commit -qm one && git rev-parse HEAD",
        );
        std::fs::create_dir_all(dir.join("products/app/mirror")).unwrap();
        sh(
            &dir,
            "git clone -q --bare source products/app/mirror/main.git",
        );
        let script = dir.join("runtime");
        std::fs::write(
            &script,
            format!(
                concat!(
                    "#!/bin/sh\ncd '{dir}'\nprintf '%s\\n' \"$*\" >> calls\ncase \"$1\" in\n",
                    "  secret) [ \"$2\" = create ] && cat > \"given-$3\";;\n",
                    "  stop) kill $(cat \"pid-$4\");;\n",
                    "  image) f=\"images/$(echo \"$3\" | tr '/:' '__')\"; case \"$2\" in rm|delete) rm -f \"$f\";; esac; [ -f \"$f\" ]; [ $? = 0 ] || [ \"$2\" = rm ] || [ \"$2\" = delete ]; exit $?;;\n",
                    "  build) mkdir -p images; touch \"images/$(echo \"$5\" | tr '/:' '__')\"; echo \"built $5\"; exit 0;;\n",
                    "  run)\n    case \"$4\" in *_deliver-*)\n",
                    "      for a in \"$@\"; do case \"$a\" in *:/from*) f=\"${{a%%:/from*}}\";; *:/volume) v=\"${{a%%:/volume}}\";; esac; done\n",
                    "      [ -f deliver-fail ] && exit 9\n",
                    "      while [ \"$1\" != -c ]; do shift; done; script=\"$2\"; shift 3; mkdir -p \"volumes/$v\"\n",
                    "      exec sh -x -c \"$script\" sh \"$f\" \"volumes/$v\" \"$3\" \"$4\" \"$5\" 2>> deliver-trace;;\n    esac\n",
                    "    mode=$(cat mode 2>/dev/null || echo 0)\n    echo $$ > \"pid-$4\"\n",
                    "    for a in \"$@\"; do case \"$a\" in *:/work*) w=\"${{a%%:/work*}}\";; *:/cache*) c=\"${{a%%:/cache*}}\";; esac; done\n",
                    "    prev=\"\"; for a in \"$@\"; do [ \"$prev\" = --env-file ] && cp \"$a\" \"envcopy-$4\" && cat \"$a\"; prev=\"$a\"; done\n",
                    "    cat \"$w/hello.txt\"\n",
                    "    for f in given-*; do [ -f \"$f\" ] && echo \"leak $(cat \"$f\") end\" >&2; done\n",
                    "    echo \"$(cat \"$c/marker\" 2>/dev/null)x\" > \"$c/marker\"\n",
                    "    mkdir -p \"$w/out\"; [ -f artifact-size ] && head -c \"$(cat artifact-size)\" /dev/zero > \"$w/out/app.bin\"\n",
                    "    [ -f artifact-link ] && rm -rf \"$w/out\" && ln -s / \"$w/out\"\n",
                    "    [ \"$mode\" = sleep ] && exec sleep 30\n    exit \"$mode\";;\nesac\nexit 0\n",
                ),
                dir = dir.display(),
            ),
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let products = Products::with_runs(
            Some(dir.join("products")),
            Availability::Ready(Runtime {
                kind,
                program: script,
            }),
            Backoff::default(),
            Runs::with_mac(slots, PathBuf::from("git"), fake_tart(&dir)),
        );
        products.add(manifest(lane)).await.unwrap();
        Fake { dir, products, sha }
    }

    fn commit(fake: &mut Fake, script: &str) {
        fake.sha = sh(
            &fake.dir.join("source"),
            &format!("{script} && git add -A && git commit -qm next && git push -q ../products/app/mirror/main.git HEAD:refs/heads/next-$(date +%s%N) && git rev-parse HEAD"),
        );
    }

    async fn passes(fake: &Fake) -> RunReport {
        let run = fake.products.start_run("app", request(fake)).await.unwrap();
        finished(fake, &run.id).await
    }

    fn request(fake: &Fake) -> RunRequest {
        RunRequest {
            lane: "image".into(),
            repo: "main".into(),
            sha: fake.sha.clone(),
            command: vec!["sh".into(), "ci/build.sh".into()],
        }
    }

    async fn finished(fake: &Fake, id: &str) -> RunReport {
        for _ in 0..1000 {
            let run = fake.products.run("app", id).unwrap();
            if run.state.finished() {
                return run;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("the run did not finish in 10 s");
    }

    async fn until(mut done: impl FnMut() -> bool) {
        for _ in 0..500 {
            if done() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("the condition did not come true in 5 s");
    }

    fn log(fake: &Fake, id: &str) -> String {
        String::from_utf8(fake.products.run_output("app", id, 0).unwrap().bytes).unwrap()
    }

    fn calls(fake: &Fake) -> String {
        std::fs::read_to_string(fake.dir.join("calls")).unwrap_or_default()
    }

    #[test]
    fn a_lane_is_pinned_bounded_and_refuses_what_it_does_not_know() {
        let refused = |extra: &str| {
            Manifest::parse(&format!(
                r#"{{"name":"app","service":{{"image":"x@sha256:{DIGEST}"}},"lanes":[{}]}}"#,
                lane_json(extra)
            ))
            .expect_err("refused")
        };
        let lane = &manifest(&lane_json("")).lanes[0];
        assert!(!lane.network);
        assert_eq!(
            (lane.timeout_secs, lane.memory_mb, lane.cpus),
            (3600, 4096, 2)
        );
        assert!(refused(r#","privileged":true"#).contains("unknown field"));
        assert!(refused(r#","volumes":["state"]"#).contains("unknown field"));
        assert!(refused(r#","timeout_secs":0"#).contains("timeout_secs"));
        assert!(refused(r#","memory_mb":1"#).contains("memory_mb"));
        assert!(refused(r#","cpus":0"#).contains("cpus"));
        assert!(refused(r#","secrets":["A","A"]"#).contains("secret name"));
        assert!(refused(r#","secrets":["WHELK_RUN_ID"]"#).contains("secret name"));
        let unpinned = Manifest::parse(&format!(
            r#"{{"name":"app","service":{{"image":"x@sha256:{DIGEST}"}},"lanes":[{{"name":"image","image":"rust:latest"}}]}}"#
        ))
        .expect_err("refused");
        assert!(unpinned.contains("digest pin"));
        let twice = format!("{},{}", lane_json(""), lane_json(""));
        assert!(Manifest::parse(&format!(
            r#"{{"name":"app","service":{{"image":"x@sha256:{DIGEST}"}},"lanes":[{twice}]}}"#
        ))
        .expect_err("refused")
        .contains("used twice"));
    }

    #[test]
    fn a_lane_runs_with_no_network_and_mounts_only_its_work_and_cache() {
        let lane = manifest(&lane_json(r#","memory_mb":2048,"cpus":4"#)).lanes[0].clone();
        let plan_with = |lane: &Lane, kind: Kind, server_port: Option<u16>| {
            lane_run_args(
                &Runtime {
                    kind,
                    program: "podman".into(),
                },
                &RunPlan {
                    product: "app",
                    id: "0123456789abcdef0123",
                    lane,
                    image: lane.image.as_deref().unwrap_or_default(),
                    sha: "abc",
                    work: Path::new("/p/app/runs/r/work"),
                    cache: Path::new("/p/app/runs/r/cache"),
                    server_port,
                    env_file: None,
                    secrets: &["MODEL_KEY".to_string()],
                    command: &["sh".to_string(), "ci/build.sh".to_string()],
                },
            )
            .join(" ")
        };
        let plan = |lane: &Lane, kind: Kind| plan_with(lane, kind, None);
        let args = plan(&lane, Kind::Podman);
        assert!(args.starts_with(
            "run --rm --name whelk-app_run-0123456789abcdef0123 --read-only --init --security-opt no-new-privileges --pids-limit 4096 --network none --memory 2048M --cpus 4 --workdir /work"
        ));
        assert!(args.contains("--volume /p/app/runs/r/work:/work:Z"));
        assert!(args.contains("--volume /p/app/runs/r/cache:/cache:Z"));
        assert_eq!(args.matches("--volume").count(), 2);
        assert!(!args.contains("whelk-app-"), "no product volume: {args}");
        assert!(args.contains(
            "--secret whelk-app_run-0123456789abcdef0123-MODEL_KEY,type=env,target=MODEL_KEY"
        ));
        assert!(args.contains("--env WHELK_RUN_SHA=abc"));
        assert!(args.ends_with(&format!("rust@sha256:{DIGEST} sh ci/build.sh")));
        let mut open = lane.clone();
        open.network = true;
        assert!(!plan(&open, Kind::Podman).contains("--network"));
        let reach = plan_with(&open, Kind::Podman, Some(41235));
        assert!(reach.contains("--network pasta:-T,41235 "), "{reach}");
        assert!(!reach.contains("map-host-loopback"));
        let apple = plan(&lane, Kind::AppleContainer);
        assert!(apple.contains("--progress none --tmpfs /tmp --network none"));
        assert!(apple.contains("--volume /p/app/runs/r/work:/work "));
        assert!(!apple.contains("--pids-limit"));
    }

    #[tokio::test]
    async fn a_run_checks_out_the_commit_runs_the_lane_and_masks_its_secret() {
        let fake = fake(Kind::Podman, 2, &lane_json(r#","secrets":["MODEL_KEY"]"#)).await;
        crate::product_secrets::Secrets::of(&fake.dir.join("products/app"))
            .set("MODEL_KEY", "model-key-5c1e")
            .unwrap();
        let run = fake
            .products
            .start_run("app", request(&fake))
            .await
            .unwrap();
        assert_eq!(run.state, RunState::Queued);
        let run = finished(&fake, &run.id).await;
        assert_eq!(run.state, RunState::Passed, "{run:?}");
        assert_eq!(run.exit_code, Some(0));
        assert!(run.started_at.is_some() && run.finished_at.is_some());
        let output = log(&fake, &run.id);
        assert!(output.contains("hello-from-the-mirror"), "{output}");
        assert!(output.contains("leak *** end"), "{output}");
        assert!(!output.contains("model-key-5c1e"));
        let given = fake
            .dir
            .join(format!("given-whelk-app_run-{}-MODEL_KEY", run.id));
        assert_eq!(std::fs::read_to_string(given).unwrap(), "model-key-5c1e");
        let calls = calls(&fake);
        assert!(!calls.contains("model-key-5c1e"));
        assert!(calls.contains(&format!("secret rm whelk-app_run-{}-MODEL_KEY", run.id)));
        let run_dir = fake.dir.join("products/app/runs").join(&run.id);
        assert!(
            !run_dir.join("work").exists(),
            "the work directory is removed"
        );
        assert!(!run_dir.join("checkout.index").exists());
        assert_eq!(fake.products.runs("app").unwrap()[0].id, run.id);
        let tail = fake.products.run_output("app", &run.id, 6).unwrap();
        assert!(String::from_utf8(tail.bytes)
            .unwrap()
            .starts_with("from-the-mirror"));
        assert_eq!(tail.next, output.len() as u64);
        assert_eq!(tail.state, RunState::Passed);
    }

    #[tokio::test]
    async fn a_secret_that_only_a_lane_declares_does_not_restart_the_service() {
        let fake = fake(Kind::Podman, 1, &lane_json(r#","secrets":["MODEL_KEY"]"#)).await;
        let service_starts =
            |fake: &Fake| calls(fake).matches("run --rm --name whelk-app --").count();
        until(|| service_starts(&fake) == 1).await;
        until(|| fake.products.reports()[0].state == crate::products::State::Stopped).await;
        let states = fake
            .products
            .set_secret("app", "MODEL_KEY", "model-key-5c1e")
            .await
            .unwrap();
        assert!(states.iter().any(|s| s.name == "MODEL_KEY" && s.set));
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(service_starts(&fake), 1);
    }

    #[tokio::test]
    async fn a_lane_with_a_missing_secret_is_skipped_with_exit_78_and_never_runs() {
        let fake = fake(Kind::Podman, 2, &lane_json(r#","secrets":["ASC_KEY_ID"]"#)).await;
        let run = fake
            .products
            .start_run("app", request(&fake))
            .await
            .unwrap();
        let run = finished(&fake, &run.id).await;
        assert_eq!(run.state, RunState::Skipped);
        assert_eq!(run.exit_code, Some(78));
        assert!(run
            .reason
            .unwrap()
            .contains("whelk server secret set app ASC_KEY_ID"));
        assert!(log(&fake, &run.id).contains("ASC_KEY_ID"));
        assert!(!calls(&fake)
            .lines()
            .any(|l| l.contains("--name whelk-app_run-")));
    }

    #[tokio::test]
    async fn the_exit_code_names_the_state() {
        let fake = fake(Kind::AppleContainer, 2, &lane_json("")).await;
        for (mode, state, code) in [
            ("3", RunState::Failed, Some(3)),
            ("78", RunState::Skipped, Some(78)),
        ] {
            std::fs::write(fake.dir.join("mode"), mode).unwrap();
            let run = fake
                .products
                .start_run("app", request(&fake))
                .await
                .unwrap();
            let run = finished(&fake, &run.id).await;
            assert_eq!((run.state, run.exit_code), (state, code));
        }
        assert!(!calls(&fake).contains("secret"));
    }

    #[tokio::test]
    async fn a_run_past_its_limit_is_stopped() {
        let fake = fake(Kind::Podman, 2, &lane_json(r#","timeout_secs":1"#)).await;
        std::fs::write(fake.dir.join("mode"), "sleep").unwrap();
        let run = fake
            .products
            .start_run("app", request(&fake))
            .await
            .unwrap();
        let run = finished(&fake, &run.id).await;
        assert_eq!(run.state, RunState::TimedOut);
        assert!(calls(&fake).contains(&format!("stop --time 10 whelk-app_run-{}", run.id)));
    }

    #[tokio::test]
    async fn the_cap_queues_a_run_and_a_cancel_reaches_both_states() {
        let fake = fake(Kind::Podman, 1, &lane_json("")).await;
        std::fs::write(fake.dir.join("mode"), "sleep").unwrap();
        let first = fake
            .products
            .start_run("app", request(&fake))
            .await
            .unwrap();
        let second = fake
            .products
            .start_run("app", request(&fake))
            .await
            .unwrap();
        let pid = fake.dir.join(format!("pid-whelk-app_run-{}", first.id));
        until(|| pid.exists()).await;
        assert_eq!(
            fake.products.run("app", &second.id).unwrap().state,
            RunState::Queued
        );
        fake.products.cancel_run("app", &second.id).unwrap();
        let second = finished(&fake, &second.id).await;
        assert_eq!(second.state, RunState::Cancelled);
        assert!(second.started_at.is_none());
        fake.products.cancel_run("app", &first.id).unwrap();
        let first = finished(&fake, &first.id).await;
        assert_eq!(first.state, RunState::Cancelled);
        assert!(first.reason.unwrap().contains("while it ran"));
        assert_eq!(
            calls(&fake)
                .lines()
                .filter(|l| l.contains("--name whelk-app_run-"))
                .count(),
            1
        );
    }

    type Change = fn(&mut RunRequest);

    #[tokio::test]
    async fn a_request_that_names_no_lane_commit_or_command_is_refused() {
        let fake = fake(Kind::Podman, 1, &lane_json("")).await;
        let refused = |change: Change| {
            let mut request = request(&fake);
            change(&mut request);
            let products = fake.products.clone();
            async move { products.start_run("app", request).await.unwrap_err() }
        };
        let cases: [(Change, &str); 6] = [
            (|r| r.lane = "deploy".into(), "Its lanes are: image"),
            (|r| r.repo = "other".into(), "no mirror repo"),
            (|r| r.repo = "../x".into(), "repo name"),
            (|r| r.sha = "HEAD".into(), "full commit id"),
            (|r| r.sha = "f".repeat(40), "not in the mirror"),
            (|r| r.command.clear(), "command"),
        ];
        for (change, says) in cases {
            let why = refused(change).await;
            assert!(
                matches!(&why, ProductError::Invalid(w) if w.contains(says)),
                "{why}"
            );
        }
        assert!(matches!(
            fake.products.run("app", "00000000000000000000"),
            Err(ProductError::NotFound(_))
        ));
        assert!(matches!(
            fake.products.run("app", "../../x"),
            Err(ProductError::NotFound(_))
        ));
    }

    #[tokio::test]
    async fn the_product_token_opens_the_runs_and_not_the_inference_routes() {
        let fake = fake(Kind::Podman, 1, &lane_json("")).await;
        let token = std::fs::read_to_string(fake.dir.join("products/app/server.token")).unwrap();
        assert!(fake.products.ci_admits("app", token.trim()));
        assert!(!fake.products.ci_admits("app", "not-the-token"));
        assert!(!fake.products.ci_admits("other", token.trim()));
        assert!(!fake.products.admits(token.trim()));
    }

    #[tokio::test]
    async fn a_run_left_running_by_a_stopped_server_is_marked_and_cleaned() {
        let fake = fake(Kind::Podman, 1, &lane_json("")).await;
        let run_dir = fake.dir.join("products/app/runs/0000000000000000beef");
        std::fs::create_dir_all(run_dir.join("work")).unwrap();
        let mut report = fake.products.runs("app").unwrap_or_default();
        assert!(report.is_empty());
        report.push(RunReport {
            id: "0000000000000000beef".into(),
            product: "app".into(),
            lane: "image".into(),
            repo: "main".into(),
            sha: fake.sha.clone(),
            state: RunState::Running,
            exit_code: None,
            reason: None,
            queued_at: 1,
            started_at: Some(1),
            finished_at: None,
            artifacts_bytes: None,
            delivered_to: None,
        });
        save(&run_dir, &report[0]).unwrap();
        fake.products.stop_all().await;
        assert_eq!(fake.products.start_all(), 1);
        let run = fake.products.run("app", "0000000000000000beef").unwrap();
        assert_eq!(run.state, RunState::Error);
        assert!(run.reason.unwrap().contains("stopped during the run"));
        until(|| !run_dir.join("work").exists()).await;
        assert!(calls(&fake).contains("rm --force --ignore whelk-app_run-0000000000000000beef"));
        fake.products.stop_all().await;
    }

    #[tokio::test]
    async fn a_passed_run_keeps_its_declared_artifacts_under_the_cap() {
        let fake = fake(
            Kind::Podman,
            1,
            &lane_json(r#","artifacts":["app.bin"],"artifacts_max_mb":1"#),
        )
        .await;
        std::fs::write(fake.dir.join("artifact-size"), "1000").unwrap();
        let run = passes(&fake).await;
        assert_eq!(run.state, RunState::Passed, "{run:?}");
        let tar = fake.products.run_artifacts("app", &run.id).unwrap();
        assert_eq!(
            run.artifacts_bytes,
            Some(std::fs::metadata(&tar).unwrap().len())
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&tar).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        let listed = sh(&fake.dir, &format!("tar -tvf '{}'", tar.display()));
        assert!(
            listed.contains("1000") && listed.contains("app.bin"),
            "{listed}"
        );
        std::fs::write(fake.dir.join("artifact-size"), "2000000").unwrap();
        let over = passes(&fake).await;
        assert_eq!(over.state, RunState::Failed);
        assert!(over.reason.unwrap().contains("over the cap of 1 MB"));
        assert!(fake.products.run_artifacts("app", &over.id).is_err());
        std::fs::remove_file(fake.dir.join("artifact-size")).unwrap();
        std::fs::write(fake.dir.join("artifact-link"), "").unwrap();
        let linked = passes(&fake).await;
        assert_eq!(linked.state, RunState::Failed);
        assert!(linked.reason.unwrap().contains("did not write it"));
    }

    #[tokio::test]
    async fn a_dockerfile_lane_builds_once_for_each_dockerfile_and_context() {
        let lane = r#"{"name":"image","dockerfile":"ci/image/Dockerfile"}"#;
        let mut fake = fake(Kind::Podman, 1, lane).await;
        commit(
            &mut fake,
            "mkdir -p ci/image && echo 'FROM scratch' > ci/image/Dockerfile",
        );
        let builds = |fake: &Fake| {
            calls(fake)
                .lines()
                .filter(|l| l.starts_with("build "))
                .count()
        };
        let first = passes(&fake).await;
        assert_eq!(first.state, RunState::Passed, "{first:?}");
        assert_eq!(builds(&fake), 1);
        assert!(log(&fake, &first.id).contains("building the image whelk-app_lane-image:"));
        let tag = |fake: &Fake| {
            calls(fake)
                .lines()
                .rfind(|l| l.contains("--name whelk-app_run-"))
                .and_then(|l| {
                    l.split_whitespace()
                        .find(|w| w.starts_with("whelk-app_lane-image:"))
                        .map(String::from)
                })
                .unwrap()
        };
        let built = tag(&fake);
        assert_eq!(built.len(), "whelk-app_lane-image:".len() + 64);
        commit(&mut fake, "echo changed > hello.txt");
        let again = passes(&fake).await;
        assert_eq!(again.state, RunState::Passed);
        assert_eq!(
            builds(&fake),
            1,
            "a change outside the context reuses the image"
        );
        assert_eq!(tag(&fake), built);
        commit(&mut fake, "echo 'RUN true' >> ci/image/Dockerfile");
        assert_eq!(passes(&fake).await.state, RunState::Passed);
        assert_eq!(builds(&fake), 2, "a changed dockerfile builds again");
        assert_ne!(tag(&fake), built);
        let build = calls(&fake)
            .lines()
            .find(|l| l.starts_with("build "))
            .unwrap()
            .to_string();
        assert!(
            !build.contains("--secret") && !build.contains("--volume"),
            "{build}"
        );
        assert!(build.ends_with("/work/ci/image"), "{build}");
        let both =
            format!(r#"{{"name":"image","image":"x@sha256:{DIGEST}","dockerfile":"Dockerfile"}}"#);
        let refused = |lane: &str| {
            Manifest::parse(&format!(
                r#"{{"name":"app","service":{{"image":"x@sha256:{DIGEST}"}},"lanes":[{lane}]}}"#
            ))
            .unwrap_err()
        };
        assert!(refused(&both).contains("exactly one"));
        assert!(refused(r#"{"name":"image"}"#).contains("exactly one"));
        assert!(refused(r#"{"name":"image","dockerfile":"../Dockerfile"}"#).contains("dockerfile"));
    }

    #[tokio::test]
    async fn the_server_keeps_the_newest_three_lane_images_and_every_one_in_use() {
        let lane = r#"{"name":"image","dockerfile":"Dockerfile"}"#;
        let mut fake = fake(Kind::Podman, 2, lane).await;
        let images = |fake: &Fake| {
            std::fs::read_dir(fake.dir.join("images"))
                .map(|e| e.count())
                .unwrap_or(0)
        };
        commit(&mut fake, "echo 'FROM scratch' > Dockerfile");
        std::fs::write(fake.dir.join("mode"), "sleep").unwrap();
        let held = fake
            .products
            .start_run("app", request(&fake))
            .await
            .unwrap();
        let pid = fake.dir.join(format!("pid-whelk-app_run-{}", held.id));
        until(|| pid.exists()).await;
        std::fs::remove_file(fake.dir.join("mode")).unwrap();
        for n in 1..=4 {
            commit(&mut fake, &format!("echo 'RUN echo {n}' >> Dockerfile"));
            assert_eq!(passes(&fake).await.state, RunState::Passed);
        }
        assert_eq!(
            images(&fake),
            4,
            "the three newest and the one a running run uses"
        );
        let record = |fake: &Fake| {
            std::fs::read_to_string(fake.dir.join("products/app/images/image")).unwrap()
        };
        assert_eq!(record(&fake).lines().count(), 4);
        fake.products.cancel_run("app", &held.id).unwrap();
        finished(&fake, &held.id).await;
        fake.products.stop_all().await;
        assert_eq!(fake.products.start_all(), 1);
        until(|| images(&fake) == 3).await;
        until(|| record(&fake).lines().count() == 3).await;
        assert!(calls(&fake).contains("image rm whelk-app_lane-image:"));
        fake.products.stop_all().await;
    }

    #[tokio::test]
    async fn only_a_passed_run_promotes_its_copy_of_the_cache() {
        let mut fake = fake(
            Kind::Podman,
            1,
            &lane_json(r#","cache_key":["Cargo.lock"]"#),
        )
        .await;
        let caches = fake.dir.join("products/app/caches/image");
        let marker = |caches: &Path| {
            let keys: Vec<_> = std::fs::read_dir(caches).unwrap().flatten().collect();
            let newest = keys
                .iter()
                .max_by_key(|e| e.metadata().unwrap().modified().unwrap())
                .unwrap()
                .path();
            (
                keys.len(),
                std::fs::read_to_string(newest.join("marker")).unwrap(),
            )
        };
        assert_eq!(passes(&fake).await.state, RunState::Passed);
        assert_eq!(passes(&fake).await.state, RunState::Passed);
        assert_eq!(marker(&caches), (1, "xx\n".to_string()));
        for mode in ["3", "78"] {
            std::fs::write(fake.dir.join("mode"), mode).unwrap();
            assert!(passes(&fake).await.state != RunState::Passed);
            assert_eq!(marker(&caches), (1, "xx\n".to_string()), "mode {mode}");
        }
        std::fs::remove_file(fake.dir.join("mode")).unwrap();
        commit(&mut fake, "echo v2 > Cargo.lock");
        assert_eq!(passes(&fake).await.state, RunState::Passed);
        assert_eq!(
            marker(&caches),
            (2, "x\n".to_string()),
            "a new key starts a new cache"
        );
    }

    #[tokio::test]
    async fn a_lane_that_reaches_the_server_gets_a_run_token_and_no_general_network() {
        let fake = fake(Kind::Podman, 1, &lane_json(r#","reach_server":true"#)).await;
        fake.products.set_server_port(41235);
        std::fs::write(fake.dir.join("mode"), "sleep").unwrap();
        let run = fake
            .products
            .start_run("app", request(&fake))
            .await
            .unwrap();
        let env = fake.dir.join(format!("envcopy-whelk-app_run-{}", run.id));
        until(|| std::fs::read_to_string(&env).is_ok_and(|t| t.contains("TOKEN"))).await;
        let text = std::fs::read_to_string(&env).unwrap();
        assert!(
            text.contains("WHELK_SERVER_URL=http://127.0.0.1:41235\n"),
            "{text}"
        );
        let token = text
            .split("WHELK_SERVER_TOKEN=")
            .nth(1)
            .unwrap()
            .trim()
            .to_string();
        assert_eq!(token.len(), 64);
        assert!(
            fake.products.admits(&token),
            "the run token opens /v1 while the run lives"
        );
        assert!(
            !fake.products.ci_admits("app", &token),
            "and never the runs routes"
        );
        let calls_now = calls(&fake);
        assert!(
            calls_now.contains(
                "--network pasta:-T,41235,-o,127.0.0.1,-4,--no-udp,--no-icmp,--no-map-gw"
            ),
            "{calls_now}"
        );
        assert!(!calls_now.contains(&token));
        fake.products.cancel_run("app", &run.id).unwrap();
        finished(&fake, &run.id).await;
        assert!(!fake.products.admits(&token), "the token ends with the run");
        assert!(log(&fake, &run.id).contains("WHELK_SERVER_TOKEN=***"));
    }

    const DELIVER: &str = r#","deliver":{"volume":"state","path":"builds","from":"out"}"#;

    fn delivered(fake: &Fake) -> Vec<String> {
        let mut names: Vec<String> =
            std::fs::read_dir(fake.dir.join("volumes/whelk-app-state/builds"))
                .map(|entries| {
                    entries
                        .flatten()
                        .map(|e| e.file_name().to_string_lossy().into_owned())
                        .collect()
                })
                .unwrap_or_default();
        names.sort();
        names
    }

    fn deliver_calls(fake: &Fake) -> Vec<String> {
        calls(fake)
            .lines()
            .filter(|l| l.contains("--name whelk-app_deliver-"))
            .map(String::from)
            .collect()
    }

    #[test]
    fn the_copy_container_is_read_only_offline_and_reads_the_output_read_only() {
        let plan = |kind: Kind, user: Option<&str>| {
            deliver_args(
                &Runtime {
                    kind,
                    program: "podman".into(),
                },
                &DeliverPlan {
                    product: "app",
                    id: "0123456789abcdef0123",
                    image: "x@sha256:abc",
                    user,
                    from: Path::new("/p/app/runs/r/work/out"),
                    volume: "whelk-app-state",
                    path: "builds",
                    sha: "abc",
                },
            )
        };
        let podman = plan(Kind::Podman, Some("10420"));
        let joined = podman.join(" ");
        assert!(joined.starts_with(
            "run --rm --name whelk-app_deliver-0123456789abcdef0123 --read-only --init --security-opt no-new-privileges --network none --user 10420"
        ), "{joined}");
        let mounts: Vec<&String> = podman
            .iter()
            .zip(podman.iter().skip(1))
            .filter(|(flag, _)| *flag == "--volume")
            .map(|(_, value)| value)
            .collect();
        assert_eq!(
            mounts,
            [
                "/p/app/runs/r/work/out:/from:ro,Z",
                "whelk-app-state:/volume"
            ]
        );
        assert!(!joined.contains("--secret") && !joined.contains("--env"));
        let apple = plan(Kind::AppleContainer, None).join(" ");
        assert!(apple.starts_with(
            "run --rm --name whelk-app_deliver-0123456789abcdef0123 --read-only --init --progress none --network none --user 0"
        ), "{apple}");
        assert!(apple.contains("--volume /p/app/runs/r/work/out:/from "));
        assert!(apple.contains("--volume whelk-app-state:/volume "));
    }

    #[tokio::test]
    async fn a_passed_lane_delivers_its_output_to_a_temporary_name_and_renames_it() {
        let fake = fake(Kind::Podman, 1, &lane_json(DELIVER)).await;
        std::fs::write(fake.dir.join("artifact-size"), "10").unwrap();
        let run = passes(&fake).await;
        assert_eq!(run.state, RunState::Passed, "{run:?}");
        let target = format!("state:builds/{}", fake.sha);
        assert_eq!(run.delivered_to.as_deref(), Some(target.as_str()));
        assert_eq!(delivered(&fake), std::slice::from_ref(&fake.sha));
        let bin = fake
            .dir
            .join("volumes/whelk-app-state/builds")
            .join(&fake.sha)
            .join("app.bin");
        assert_eq!(std::fs::metadata(bin).unwrap().len(), 10);
        let trace = std::fs::read_to_string(fake.dir.join("deliver-trace")).unwrap();
        let temp = format!(".whelk-new-{}", run.id);
        let copied = trace.find("cp -RP").unwrap();
        let renamed = trace
            .find(&format!("mv volumes/whelk-app-state/builds/{temp}"))
            .unwrap();
        assert!(copied < renamed, "{trace}");
        let call = deliver_calls(&fake).join("\n");
        assert!(
            call.contains("--read-only --init --security-opt no-new-privileges"),
            "{call}"
        );
        assert!(call.contains("--network none --user 0"), "{call}");
        assert!(call.contains("/work/out:/from:ro,Z"), "{call}");
        assert!(call.contains("--volume whelk-app-state:/volume"), "{call}");
        assert!(log(&fake, &run.id).contains(&format!("delivering /work/out to {target}")));
        let product_log =
            std::fs::read_to_string(fake.dir.join("products/app/service.log")).unwrap();
        assert!(product_log.contains(&format!("delivered {} to {target}", fake.sha)));
        let report = fake.products.reports().remove(0);
        assert_eq!(report.deliveries.len(), 1);
        assert_eq!(report.deliveries[0].sha, fake.sha);
        assert_eq!(report.deliveries[0].run, run.id);
        let again = passes(&fake).await;
        assert_eq!(again.state, RunState::Passed);
        assert_eq!(
            delivered(&fake),
            std::slice::from_ref(&fake.sha),
            "a second delivery replaces the first"
        );
        assert_eq!(fake.products.reports()[0].deliveries[0].run, again.id);
    }

    #[tokio::test]
    async fn a_lane_that_does_not_pass_delivers_nothing() {
        let fake = fake(Kind::Podman, 1, &lane_json(DELIVER)).await;
        std::fs::write(fake.dir.join("mode"), "3").unwrap();
        let failed = passes(&fake).await;
        assert_eq!(failed.state, RunState::Failed);
        assert!(failed.delivered_to.is_none());
        assert!(deliver_calls(&fake).is_empty());
        std::fs::remove_file(fake.dir.join("mode")).unwrap();
        std::fs::write(fake.dir.join("artifact-link"), "").unwrap();
        let linked = passes(&fake).await;
        assert_eq!(linked.state, RunState::Failed);
        assert!(linked.reason.unwrap().contains("did not write a directory"));
        assert!(deliver_calls(&fake).is_empty());
        std::fs::remove_file(fake.dir.join("artifact-link")).unwrap();
        std::fs::write(fake.dir.join("deliver-fail"), "").unwrap();
        let broken = passes(&fake).await;
        assert_eq!(broken.state, RunState::Error);
        assert!(broken.reason.unwrap().contains("the copy to state:builds/"));
        assert!(delivered(&fake).is_empty());
        assert!(fake.products.reports()[0].deliveries.is_empty());
        let product_log =
            std::fs::read_to_string(fake.dir.join("products/app/service.log")).unwrap();
        assert!(product_log.contains("delivered nothing"));
    }

    #[test]
    fn a_delivery_names_a_declared_volume_and_relative_paths() {
        let refused = |deliver: &str| {
            Manifest::parse(&format!(
                r#"{{"name":"app","service":{{"image":"x@sha256:{DIGEST}","volumes":[{{"name":"state","path":"/s"}}]}},"lanes":[{}]}}"#,
                lane_json(&format!(r#","deliver":{deliver}"#))
            ))
            .err()
        };
        let ok = r#"{"volume":"state","path":"builds/main","from":"out"}"#;
        assert_eq!(refused(ok), None);
        for (deliver, says) in [
            (
                r#"{"volume":"other","path":"builds","from":"out"}"#,
                "does not declare",
            ),
            (
                r#"{"volume":"state","path":"../builds","from":"out"}"#,
                "deliver.path",
            ),
            (
                r#"{"volume":"state","path":"/builds","from":"out"}"#,
                "deliver.path",
            ),
            (
                r#"{"volume":"state","path":"builds","from":"out/.."}"#,
                "deliver.from",
            ),
            (
                r#"{"volume":"state","path":"builds","from":"/work/out"}"#,
                "deliver.from",
            ),
            (
                r#"{"volume":"state","path":"builds","from":"out","host":"/"}"#,
                "unknown field",
            ),
        ] {
            let why = refused(deliver).expect("refused");
            assert!(why.contains(says), "{deliver}: {why}");
        }
    }

    #[test]
    fn only_the_newest_finished_runs_are_kept() {
        let dir = std::env::temp_dir().join(format!("whelk-runs-prune-{}", std::process::id()));
        for (n, state) in [
            (1, RunState::Passed),
            (2, RunState::Failed),
            (3, RunState::Running),
            (4, RunState::Passed),
        ] {
            let id = format!("{n:020x}");
            let run_dir = dir.join(&id);
            std::fs::create_dir_all(&run_dir).unwrap();
            let report = RunReport {
                id,
                product: "app".into(),
                lane: "image".into(),
                repo: "main".into(),
                sha: "a".repeat(40),
                state,
                exit_code: None,
                reason: None,
                queued_at: n,
                started_at: None,
                finished_at: None,
                artifacts_bytes: None,
                delivered_to: None,
            };
            save(&run_dir, &report).unwrap();
        }
        prune(&dir, 2);
        let mut left = run_ids(&dir);
        left.sort();
        assert_eq!(left, [2, 3, 4].map(|n| format!("{n:020x}")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    const GOLDEN: &str = "xcode-golden";
    const NETWORK: &str = r#","network":true"#;

    fn fake_tart(dir: &Path) -> MacAvailability {
        let script = dir.join("tart");
        std::fs::write(
            &script,
            format!(
                concat!(
                    "#!/bin/sh\ncd '{dir}'\nprintf '%s\\n' \"$(printf '%s' \"$*\" | tr '\\n' '~')\" >> vm-calls\ncase \"$1\" in\n",
                    "  clone) [ -f clone-fail ] && {{ echo 'no such image' >&2; exit 1; }}; touch \"vm-$3\";;\n",
                    "  run) echo $$ > \"vmpid-$2\"; exec sleep 60;;\n",
                    "  exec) [ \"$2\" = -i ] || exit 0\n",
                    "    cat > \"stdin-$3\"\n",
                    "    while IFS= read -r l; do [ -z \"$l\" ] && break; printf '%s=%s\\n' \"${{l%%=*}}\" \"$(printf '%s' \"${{l#*=}}\" | base64 -d)\"; done < \"stdin-$3\"\n",
                    "    mode=$(cat vm-mode 2>/dev/null || echo 0)\n",
                    "    [ \"$mode\" = sleep ] && exec sleep 60\n    exit \"$mode\";;\n",
                    "  stop) [ -f \"vmpid-$2\" ] && kill \"$(cat \"vmpid-$2\")\" 2>/dev/null;;\n",
                    "  delete) rm -f \"vm-$2\";;\nesac\nexit 0\n",
                ),
                dir = dir.display(),
            ),
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        MacAvailability::Ready(MacRunner::new(script, GOLDEN.to_string()))
    }

    fn mac_lane(extra: &str) -> String {
        format!(
            r#"{{"name":"image","macos":{{"identity":"P12","identity_password":"P12_PASSWORD"}},"secrets":["P12","P12_PASSWORD","TOKEN"]{extra}}}"#
        )
    }

    async fn fake_mac(slots: usize, extra: &str) -> Fake {
        let fake = fake(Kind::AppleContainer, slots, &mac_lane(extra)).await;
        for (name, value) in [
            ("P12", "cGtjcy1pZGVudGl0eQ"),
            ("P12_PASSWORD", "identity-password-1"),
            ("TOKEN", "token-value-1"),
        ] {
            fake.products.set_secret("app", name, value).await.unwrap();
        }
        fake
    }

    fn vm_calls(fake: &Fake) -> String {
        std::fs::read_to_string(fake.dir.join("vm-calls")).unwrap_or_default()
    }

    fn live_vms(fake: &Fake) -> usize {
        std::fs::read_dir(&fake.dir)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with("vm-whelk-"))
            .count()
    }

    #[test]
    fn a_macos_lane_names_its_identity_among_its_secrets_and_keeps_its_build_as_artifacts() {
        let refused = |lane: &str| {
            Manifest::parse(&format!(
                r#"{{"name":"app","service":{{"image":"x@sha256:{DIGEST}","volumes":[{{"name":"state","path":"/s"}}]}},"lanes":[{lane}]}}"#
            ))
            .expect_err("refused")
        };
        assert_eq!(
            manifest(&mac_lane("")).lanes[0]
                .macos
                .as_ref()
                .unwrap()
                .identity
                .as_deref(),
            Some("P12")
        );
        assert!(
            refused(&mac_lane(&format!(r#","image":"x@sha256:{DIGEST}""#)))
                .contains("exactly one of image, dockerfile and macos")
        );
        assert!(refused(&mac_lane(
            r#","deliver":{"volume":"state","path":"b","from":"out"}"#
        ))
        .contains("deliver or reach_server"));
        assert!(refused(&mac_lane(r#","reach_server":true"#)).contains("deliver or reach_server"));
        assert!(refused(&mac_lane(r#","memory_mb":2048"#)).contains("4096"));
        assert!(
            refused(r#"{"name":"image","macos":{"identity":"P12"},"secrets":["P12"]}"#)
                .contains("identity_password")
        );
        assert!(
            refused(r#"{"name":"image","macos":{"identity":"A","identity_password":"B"}}"#)
                .contains("must declare both")
        );
        assert!(refused(r#"{"name":"image","macos":{"golden":"x"}}"#).contains("unknown field"));
    }

    #[tokio::test]
    async fn a_macos_run_clones_boots_runs_and_deletes_its_own_vm() {
        let fake = fake_mac(2, NETWORK).await;
        let run = passes(&fake).await;
        assert_eq!(run.state, RunState::Passed, "{}", log(&fake, &run.id));
        let vm = macos_runner::vm_name("app", &run.id);
        let mut verbs: Vec<String> = vm_calls(&fake)
            .lines()
            .map(|line| line.split(' ').next().unwrap_or("").to_string())
            .collect();
        assert_eq!(verbs.len(), 8, "{verbs:?}");
        verbs[2..5].sort();
        assert_eq!(
            verbs,
            ["clone", "set", "exec", "exec", "run", "stop", "stop", "delete"]
        );
        let calls = vm_calls(&fake);
        assert!(calls.starts_with(&format!(
            "clone {GOLDEN} {vm}\nset {vm} --cpu 2 --memory 4096 --random-mac --random-serial\n"
        )));
        assert!(calls.contains(&format!(
            "--dir=work:{}",
            fake.dir
                .join("products/app/runs")
                .join(&run.id)
                .join("work")
                .display()
        )));
        assert!(!calls.contains("--net-host"));
        assert!(calls.contains("exec -i"));
        assert!(calls.ends_with(&format!("delete {vm}\n")));
        assert_eq!(live_vms(&fake), 0);
        let given = std::fs::read_to_string(fake.dir.join(format!("stdin-{vm}"))).unwrap();
        let encoded = |value: &str| {
            whelk_core::codec::base64_encode(
                value.as_bytes(),
                whelk_core::codec::Alphabet::Standard,
            )
        };
        assert!(given.starts_with(&format!(
            "WHELK_RUN_ID={}\nWHELK_RUN_LANE={}\nWHELK_RUN_SHA={}\n",
            encoded(&run.id),
            encoded("image"),
            encoded(&fake.sha)
        )));
        assert!(given.contains(&format!(
            "WHELK_MACOS_IDENTITY={}\nWHELK_MACOS_IDENTITY_PASSWORD={}\nTOKEN={}\n\n",
            encoded("cGtjcy1pZGVudGl0eQ"),
            encoded("identity-password-1"),
            encoded("token-value-1")
        )));
        assert!(!given.contains("P12="));
        let output = log(&fake, &run.id);
        for value in ["cGtjcy1pZGVudGl0eQ", "identity-password-1", "token-value-1"] {
            assert!(!output.contains(value), "{output}");
            assert!(!calls.contains(value));
        }
        assert!(output.contains("WHELK_MACOS_IDENTITY=***"));
        assert!(output.contains(&format!("the VM {vm} is stopped and deleted")));
    }

    #[tokio::test]
    async fn the_identity_never_reaches_the_golden_image_or_the_run_directory() {
        let fake = fake_mac(2, NETWORK).await;
        let run = passes(&fake).await;
        let calls = vm_calls(&fake);
        let golden: Vec<&str> = calls.lines().filter(|l| l.contains(GOLDEN)).collect();
        let clone = format!("clone {GOLDEN} {}", macos_runner::vm_name("app", &run.id));
        assert_eq!(golden, [clone.as_str()]);
        let run_dir = fake.dir.join("products/app/runs").join(&run.id);
        let left = sh(&run_dir, "grep -rl cGtjcy1pZGVudGl0eQ . || true");
        assert_eq!(left, "");
    }

    #[tokio::test]
    async fn a_macos_lane_without_network_reaches_only_the_host() {
        let fake = fake_mac(2, "").await;
        let run = passes(&fake).await;
        assert_eq!(run.state, RunState::Passed);
        assert!(vm_calls(&fake).contains("--net-host"));
    }

    #[tokio::test]
    async fn a_failed_command_fails_the_run_and_still_deletes_the_vm() {
        let fake = fake_mac(2, NETWORK).await;
        std::fs::write(fake.dir.join("vm-mode"), "3").unwrap();
        let run = passes(&fake).await;
        assert_eq!((run.state, run.exit_code), (RunState::Failed, Some(3)));
        assert_eq!(live_vms(&fake), 0);
        std::fs::write(fake.dir.join("clone-fail"), "").unwrap();
        let run = passes(&fake).await;
        assert_eq!(run.state, RunState::Error);
        assert!(run
            .reason
            .unwrap()
            .contains("could not clone the golden image xcode-golden: no such image"));
        assert!(vm_calls(&fake).ends_with(&format!(
            "delete {}\n",
            macos_runner::vm_name("app", &run.id)
        )));
    }

    #[tokio::test]
    async fn at_most_two_macos_vms_run_at_one_time() {
        let fake = fake_mac(4, NETWORK).await;
        std::fs::write(fake.dir.join("vm-mode"), "sleep").unwrap();
        let mut ids = Vec::new();
        for _ in 0..3 {
            ids.push(
                fake.products
                    .start_run("app", request(&fake))
                    .await
                    .unwrap()
                    .id,
            );
        }
        until(|| vm_calls(&fake).matches("exec -i").count() == 2).await;
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!(live_vms(&fake), 2);
        assert_eq!(vm_calls(&fake).matches("clone ").count(), 2);
        assert_eq!(fake.products.report()["macos_runner"]["vms_running"], 2);
        let waiting = ids
            .iter()
            .find(|id| {
                log(&fake, id).contains("the 2 macOS VMs that Apple permits on this Mac are in use")
            })
            .expect("one run waits")
            .clone();
        assert_eq!(
            fake.products.run("app", &waiting).unwrap().state,
            RunState::Running
        );
        let first = ids.iter().find(|id| **id != waiting).unwrap().clone();
        fake.products.cancel_run("app", &first).unwrap();
        assert_eq!(finished(&fake, &first).await.state, RunState::Cancelled);
        until(|| vm_calls(&fake).matches("exec -i").count() == 3).await;
        assert!(live_vms(&fake) <= 2);
        for id in &ids {
            fake.products.cancel_run("app", id).unwrap();
        }
        for id in &ids {
            finished(&fake, id).await;
        }
        assert_eq!(live_vms(&fake), 0);
        assert_eq!(vm_calls(&fake).matches("delete ").count(), 3);
    }

    #[tokio::test]
    async fn a_macos_lane_on_a_server_without_the_runner_is_refused() {
        let fake = fake(Kind::Podman, 2, &mac_lane("")).await;
        let products = Products::with_runs(
            Some(fake.dir.join("products")),
            Availability::Ready(Runtime {
                kind: Kind::Podman,
                program: fake.dir.join("runtime"),
            }),
            Backoff::default(),
            Runs::new(2, PathBuf::from("git")),
        );
        let refused = products.start_run("app", request(&fake)).await.unwrap_err();
        assert!(
            matches!(refused, ProductError::Unavailable(ref why) if why.contains("no macOS runner")),
            "{refused}"
        );
        assert_eq!(products.report()["macos_runner"]["available"], false);
    }

    #[tokio::test]
    async fn the_vm_of_a_run_left_by_a_stopped_server_is_deleted_at_start() {
        let fake = fake_mac(2, NETWORK).await;
        let id = "0000000000000000cafe";
        let run_dir = fake.dir.join("products/app/runs").join(id);
        std::fs::create_dir_all(run_dir.join("work")).unwrap();
        let report = RunReport {
            id: id.into(),
            product: "app".into(),
            lane: "image".into(),
            repo: "main".into(),
            sha: fake.sha.clone(),
            state: RunState::Running,
            exit_code: None,
            reason: None,
            queued_at: 1,
            started_at: Some(1),
            finished_at: None,
            artifacts_bytes: None,
            delivered_to: None,
        };
        save(&run_dir, &report).unwrap();
        fake.products.stop_all().await;
        assert_eq!(fake.products.start_all(), 1);
        let vm = macos_runner::vm_name("app", id);
        until(|| vm_calls(&fake).contains(&format!("delete {vm}"))).await;
        assert!(vm_calls(&fake).contains(&format!("stop {vm} --timeout 10")));
    }
}
