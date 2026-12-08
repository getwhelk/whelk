use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bytes::Bytes;
use http_body_util::{BodyExt, Full, Limited};
use hyper::body::Incoming;
use hyper::{Request, Response, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::{mpsc, oneshot};
use whelk_core::seat::{
    module_public_keys, root_public_keys, verify_org_license_against, OrgLicense, SeatProblem,
};
use whelk_core::signature::{
    decode_base64_url, encode_base64_url, Ed25519Verifier, SignatureVerifier,
};

use crate::http::{json as json_response, AppState, ResponseBody};
use crate::lock::LockRecover;

pub const PROTOCOL_VERSION: u64 = 1;
pub const ROUTE_PREFIX: &str = "enterprise";
pub const LICENSE_FEATURE: &str = "enterprise";
pub const MODULE_PATH_VARIABLE: &str = "WHELK_SERVER_ENTERPRISE_MODULE";
const SIGNATURE_CONTEXT: &[u8] = b"whelk-enterprise-module-v1\n";
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
const CALL_TIMEOUT: Duration = Duration::from_secs(30);
const SIGN_ON_TIMEOUT: Duration = Duration::from_secs(3);
const RECHECK_INTERVAL: Duration = Duration::from_secs(10 * 60);
const POLICY_INTERVAL: Duration = Duration::from_secs(60);
const POLICY_TIMEOUT: Duration = Duration::from_secs(5);
pub const POLICY_PATH: &str = "/enterprise/policy";
const OUTBOX_CAPACITY: usize = 256;
const MAX_FORWARD_BODY: usize = 1024 * 1024;
const RESTART_FLOOR: Duration = Duration::from_secs(1);
const RESTART_CEILING: Duration = Duration::from_secs(60);
const STEADY_RUN: Duration = Duration::from_secs(60);
const LAPSE_INTERVAL: Duration = Duration::from_secs(60);
const CARRIED_VARIABLES: &[&str] = &["PATH", "HOME", "TMPDIR", "LANG"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    NoLicense,
    License(SeatProblem),
    FeatureNotLicensed { org: String },
    ModuleUnreadable { path: String, reason: String },
    NoModuleKeyInBuild,
    Unsigned { path: String },
    SignatureMalformed { path: String },
    UnknownModuleKey { kid: String },
    SignatureRejected { path: String },
    Install(String),
    Relative { path: String },
    Spawn(String),
    Handshake(String),
    Version { spoken: u64 },
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoLicense => write!(
                f,
                "this server holds no Enterprise license. Buy seats at https://account.getwhelk.com/ and store the license, or unset {MODULE_PATH_VARIABLE}."
            ),
            Self::License(problem) => write!(
                f,
                "the stored license is not valid: {} Then restart Whelk Server.",
                crate::licensing::license_problem_sentence(problem)
            ),
            Self::FeatureNotLicensed { org } => write!(
                f,
                "the license for `{org}` does not name the `{LICENSE_FEATURE}` feature. Store the Enterprise license from your license email, or unset {MODULE_PATH_VARIABLE}."
            ),
            Self::ModuleUnreadable { path, reason } => write!(
                f,
                "the module at {path} could not be read ({reason}). Check {MODULE_PATH_VARIABLE} and the file permissions."
            ),
            Self::NoModuleKeyInBuild => write!(
                f,
                "this build pins no module signing key, so it loads no Enterprise module. Install a signed Whelk Server release, or unset {MODULE_PATH_VARIABLE}."
            ),
            Self::Unsigned { path } => write!(
                f,
                "the module at {path} has no signature file at {path}.sig. Install the module release with its signature."
            ),
            Self::SignatureMalformed { path } => write!(
                f,
                "the signature file {path}.sig is not a module signature. Install the signature that came with the module release."
            ),
            Self::UnknownModuleKey { kid } => write!(
                f,
                "the module is signed with key `{kid}`, which this build does not pin. Install the module release that matches this server."
            ),
            Self::SignatureRejected { path } => write!(
                f,
                "the signature does not match the module at {path}. The file changed after it was signed. Install the module release again."
            ),
            Self::Install(reason) => write!(
                f,
                "the verified module could not be copied to the server's state directory ({reason}). Check that the directory is writable."
            ),
            Self::Relative { path } => write!(
                f,
                "the path {path} for the verified module copy cannot be made absolute. Set WHELK_LICENSING_PATH to an absolute path."
            ),
            Self::Spawn(reason) => write!(
                f,
                "the module could not start ({reason}). Check that the file is an executable for this machine."
            ),
            Self::Handshake(reason) => write!(
                f,
                "the module did not complete the protocol handshake ({reason}). Install the module release that matches this server."
            ),
            Self::Version { spoken } => write!(
                f,
                "the module speaks protocol version {spoken}, and this server speaks version {PROTOCOL_VERSION}. Install the module release that matches this server."
            ),
        }
    }
}

#[derive(Clone)]
pub struct Trust {
    license_roots: Vec<(String, String)>,
    module_keys: Vec<(String, String)>,
}

impl Trust {
    pub fn pinned() -> Self {
        Self {
            license_roots: owned(root_public_keys()),
            module_keys: owned(module_public_keys()),
        }
    }

    #[cfg(feature = "test-roots")]
    pub fn with_keys(
        license_roots: Vec<(String, String)>,
        module_keys: Vec<(String, String)>,
    ) -> Self {
        Self {
            license_roots,
            module_keys,
        }
    }
}

fn owned(keys: &[(&str, &str)]) -> Vec<(String, String)> {
    keys.iter()
        .map(|(kid, key)| (kid.to_string(), key.to_string()))
        .collect()
}

fn key_for<'a>(kid: &str, keys: &'a [(String, String)]) -> Option<&'a str> {
    match kid.is_empty() {
        true => keys.first(),
        false => keys.iter().find(|(named, _)| named == kid),
    }
    .map(|(_, key)| key.as_str())
}

#[derive(Deserialize)]
struct DetachedSignature {
    #[serde(default)]
    kid: String,
    signature: String,
}

pub fn module_signature_message(module: &[u8]) -> Vec<u8> {
    let digest = ring::digest::digest(&ring::digest::SHA256, module);
    [SIGNATURE_CONTEXT, digest.as_ref()].concat()
}

pub fn admit_license(
    license: Option<&str>,
    trust: &Trust,
    now: i64,
) -> Result<OrgLicense, Refusal> {
    let token = license.ok_or(Refusal::NoLicense)?;
    if trust.license_roots.is_empty() {
        return Err(Refusal::License(SeatProblem::NoRootKeyInBuild));
    }
    let roots: Vec<(&str, &str)> = trust
        .license_roots
        .iter()
        .map(|(kid, key)| (kid.as_str(), key.as_str()))
        .collect();
    let license = verify_org_license_against(token, now, &roots).map_err(Refusal::License)?;
    if !license.features.iter().any(|it| it == LICENSE_FEATURE) {
        return Err(Refusal::FeatureNotLicensed { org: license.org });
    }
    Ok(license)
}

pub fn verify_module(
    module: &[u8],
    signature: Option<&str>,
    path: &Path,
    trust: &Trust,
) -> Result<(), Refusal> {
    let shown = path.display().to_string();
    if trust.module_keys.is_empty() {
        return Err(Refusal::NoModuleKeyInBuild);
    }
    let text = signature.ok_or(Refusal::Unsigned {
        path: shown.clone(),
    })?;
    let detached: DetachedSignature =
        serde_json::from_str(text).map_err(|_| Refusal::SignatureMalformed {
            path: shown.clone(),
        })?;
    let key = key_for(&detached.kid, &trust.module_keys)
        .and_then(whelk_core::seal::unhex)
        .ok_or(Refusal::UnknownModuleKey {
            kid: detached.kid.clone(),
        })?;
    let signature = decode_base64_url(&detached.signature).ok_or(Refusal::SignatureMalformed {
        path: shown.clone(),
    })?;
    match Ed25519Verifier.verify(module_signature_message(module), signature, key) {
        true => Ok(()),
        false => Err(Refusal::SignatureRejected { path: shown }),
    }
}

pub fn signature_path(module: &Path) -> PathBuf {
    let mut path = module.as_os_str().to_owned();
    path.push(".sig");
    path.into()
}

type LicenseSource = Arc<dyn Fn() -> Option<String> + Send + Sync>;
pub type RosterSource = Arc<dyn Fn() -> Vec<Lease> + Send + Sync>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Lease {
    pub subject: String,
    pub lease_exp: i64,
}

pub fn leases(members: &[crate::licensing::Member]) -> Vec<Lease> {
    members
        .iter()
        .map(|member| Lease {
            subject: member.sub.clone(),
            lease_exp: member.lease_exp,
        })
        .collect()
}

pub fn lapsed(roster: &[Lease], now: i64) -> BTreeSet<String> {
    roster
        .iter()
        .filter(|lease| {
            lease.lease_exp > 0 && now > lease.lease_exp + whelk_core::seat::LEASE_GRACE_SECONDS
        })
        .map(|lease| lease.subject.clone())
        .collect()
}

fn roster_message(roster: &[Lease]) -> Value {
    json!({ "type": "event", "kind": "roster", "event": { "roster": roster } })
}

pub fn roster_source(state: &Arc<AppState>) -> RosterSource {
    let holder = Arc::downgrade(state);
    Arc::new(move || {
        holder
            .upgrade()
            .map(|state| leases(&state.licensing.roster()))
            .unwrap_or_default()
    })
}

pub struct Source {
    pub module: PathBuf,
    pub installed: PathBuf,
    pub trust: Trust,
    pub license: LicenseSource,
    pub roster: RosterSource,
    pub recheck: Duration,
    pub policy_interval: Duration,
    pub lapse_interval: Duration,
}

pub struct Admitted {
    license: OrgLicense,
    token: String,
    installed: PathBuf,
    signature: Option<String>,
}

pub fn absolute_install_path(path: &Path) -> Result<PathBuf, Refusal> {
    std::path::absolute(path)
        .ok()
        .filter(|absolute| absolute.is_absolute())
        .ok_or_else(|| Refusal::Relative {
            path: path.display().to_string(),
        })
}

impl Source {
    pub fn from_env(license: LicenseSource, roster: RosterSource) -> Option<Self> {
        let module = std::env::var_os(MODULE_PATH_VARIABLE).filter(|it| !it.is_empty())?;
        Some(Self {
            module: PathBuf::from(module),
            installed: crate::licensing::state_path().with_file_name("enterprise-module.verified"),
            trust: Trust::pinned(),
            license,
            roster,
            recheck: RECHECK_INTERVAL,
            policy_interval: POLICY_INTERVAL,
            lapse_interval: LAPSE_INTERVAL,
        })
    }

    fn admit(&self, now: i64) -> Result<Admitted, Refusal> {
        let installed = absolute_install_path(&self.installed)?;
        let token = (self.license)().ok_or(Refusal::NoLicense)?;
        let license = admit_license(Some(&token), &self.trust, now)?;
        let bytes = std::fs::read(&self.module).map_err(|error| Refusal::ModuleUnreadable {
            path: self.module.display().to_string(),
            reason: error.to_string(),
        })?;
        let signature = std::fs::read_to_string(signature_path(&self.module)).ok();
        verify_module(&bytes, signature.as_deref(), &self.module, &self.trust)?;
        install(&self.module, &installed, &bytes)
            .map_err(|error| Refusal::Install(error.to_string()))?;
        Ok(Admitted {
            license,
            token,
            installed,
            signature,
        })
    }

    fn still_admits(&self, admitted: &Admitted, now: i64) -> Result<(), Refusal> {
        admit_license((self.license)().as_deref(), &self.trust, now)?;
        let bytes =
            std::fs::read(&admitted.installed).map_err(|error| Refusal::ModuleUnreadable {
                path: admitted.installed.display().to_string(),
                reason: error.to_string(),
            })?;
        verify_module(
            &bytes,
            admitted.signature.as_deref(),
            &admitted.installed,
            &self.trust,
        )
    }
}

fn install(module: &Path, path: &Path, verified: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let temp = path.with_extension("tmp");
    let _ = std::fs::remove_file(&temp);
    copy_in_child(module, &temp)?;
    #[cfg(unix)]
    std::fs::set_permissions(&temp, std::os::unix::fs::PermissionsExt::from_mode(0o700))?;
    if std::fs::read(&temp)? != verified {
        let _ = std::fs::remove_file(&temp);
        return Err(std::io::Error::other(
            "the module changed while it was copied. Install the module release again",
        ));
    }
    std::fs::rename(&temp, path)
}

fn copy_in_child(from: &Path, to: &Path) -> std::io::Result<()> {
    let output = std::process::Command::new("cp")
        .arg("--")
        .arg(from)
        .arg(to)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()?;
    if output.status.success() {
        return Ok(());
    }
    Err(std::io::Error::other(format!(
        "cp exited with {}: {}",
        output.status,
        String::from_utf8_lossy(&output.stderr).trim()
    )))
}

struct Module {
    outbox: mpsc::Sender<String>,
    dropped: AtomicU64,
    pending: Mutex<HashMap<u64, oneshot::Sender<Value>>>,
    next: AtomicU64,
    closed: AtomicBool,
}

impl Module {
    async fn call(&self, message: Value) -> Option<Value> {
        self.call_within(message, CALL_TIMEOUT).await
    }

    async fn call_within(&self, mut message: Value, limit: Duration) -> Option<Value> {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        message["id"] = json!(id);
        let (sender, receiver) = oneshot::channel();
        self.pending.lock_recover().insert(id, sender);
        let answer = match self.closed.load(Ordering::SeqCst) {
            true => None,
            false => tokio::time::timeout(limit, async {
                self.outbox.send(message.to_string()).await.ok()?;
                receiver.await.ok()
            })
            .await
            .ok()
            .flatten(),
        };
        self.pending.lock_recover().remove(&id);
        answer
    }

    fn notify(&self, message: Value) {
        if let Err(mpsc::error::TrySendError::Full(_)) = self.outbox.try_send(message.to_string()) {
            let dropped = self.dropped.fetch_add(1, Ordering::Relaxed) + 1;
            if dropped == 1 || dropped.is_multiple_of(100) {
                crate::log_warn!(
                    "the Enterprise module reads its events slower than the server sends them, so {dropped} event(s) were dropped since it started"
                );
            }
        }
    }

    fn deliver(&self, line: &str) {
        let Ok(answer) = serde_json::from_str::<Value>(line) else {
            crate::log_warn!(
                "the Enterprise module wrote a line that is not JSON, so it was dropped"
            );
            return;
        };
        let waiting = answer["id"]
            .as_u64()
            .and_then(|id| self.pending.lock_recover().remove(&id));
        if let Some(sender) = waiting {
            let _ = sender.send(answer);
        }
    }

    fn fail_pending(&self) {
        self.closed.store(true, Ordering::SeqCst);
        self.pending.lock_recover().clear();
    }
}

async fn launch(admitted: &Admitted, roster: &[Lease]) -> Result<(Arc<Module>, Child), Refusal> {
    let (path, license) = (&admitted.installed, &admitted.license);
    let mut child = Command::new(path)
        .env_clear()
        .envs(
            CARRIED_VARIABLES
                .iter()
                .filter_map(|name| Some((name, std::env::var_os(name)?))),
        )
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .kill_on_drop(true)
        .spawn()
        .map_err(|error| Refusal::Spawn(error.to_string()))?;
    let (Some(mut stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
        return Err(Refusal::Spawn(
            "its standard streams were not opened".into(),
        ));
    };
    let mut lines = BufReader::new(stdout).lines();
    let hello = json!({
        "type": "hello",
        "versions": [PROTOCOL_VERSION],
        "server": env!("CARGO_PKG_VERSION"),
        "license": {
            "org": license.org,
            "tier": license.tier,
            "seats": license.seats,
            "features": license.features,
            "exp": license.exp,
        },
        "license_token": admitted.token,
        "roster": roster,
    });
    let handshake = |reason: &str| Refusal::Handshake(reason.to_string());
    stdin
        .write_all(format!("{hello}\n").as_bytes())
        .await
        .map_err(|error| handshake(&error.to_string()))?;
    let line = tokio::time::timeout(HANDSHAKE_TIMEOUT, lines.next_line())
        .await
        .map_err(|_| handshake("it did not answer the hello within 10 seconds"))?
        .map_err(|error| handshake(&error.to_string()))?
        .ok_or_else(|| handshake("it closed its output before it answered the hello"))?;
    let answer: Value =
        serde_json::from_str(&line).map_err(|_| handshake("its first line is not JSON"))?;
    if answer["type"] != "hello" {
        return Err(handshake("its first line is not a hello"));
    }
    let spoken = answer["version"]
        .as_u64()
        .ok_or_else(|| handshake("its hello names no version"))?;
    if spoken != PROTOCOL_VERSION {
        return Err(Refusal::Version { spoken });
    }
    let (outbox, mut inbox) = mpsc::channel::<String>(OUTBOX_CAPACITY);
    let module = Arc::new(Module {
        outbox,
        dropped: AtomicU64::new(0),
        pending: Mutex::new(HashMap::new()),
        next: AtomicU64::new(1),
        closed: AtomicBool::new(false),
    });
    tokio::spawn(async move {
        while let Some(line) = inbox.recv().await {
            if stdin
                .write_all(format!("{line}\n").as_bytes())
                .await
                .is_err()
            {
                break;
            }
        }
    });
    let reader = module.clone();
    tokio::spawn(async move {
        while let Ok(Some(line)) = lines.next_line().await {
            reader.deliver(&line);
        }
        reader.fail_pending();
    });
    Ok((module, child))
}

#[derive(Default)]
enum Slot {
    #[default]
    Closed,
    Starting,
    Running(Arc<Module>),
    Down(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    Closed,
    Starting,
    Running,
    Down,
}

#[derive(Clone, Default)]
pub struct Enterprise {
    slot: Arc<Mutex<Slot>>,
}

enum Reach {
    Closed,
    Running(Arc<Module>),
    Down(String),
}

impl Enterprise {
    pub fn status(&self) -> Status {
        match &*self.slot.lock_recover() {
            Slot::Closed => Status::Closed,
            Slot::Starting => Status::Starting,
            Slot::Running(_) => Status::Running,
            Slot::Down(_) => Status::Down,
        }
    }

    fn set(&self, slot: Slot) {
        *self.slot.lock_recover() = slot;
    }

    fn reach(&self) -> Reach {
        match &*self.slot.lock_recover() {
            Slot::Closed | Slot::Starting => Reach::Closed,
            Slot::Running(module) => Reach::Running(module.clone()),
            Slot::Down(reason) => Reach::Down(reason.clone()),
        }
    }

    pub fn start(&self, source: Source) {
        self.set(Slot::Starting);
        let enterprise = self.clone();
        tokio::spawn(async move { enterprise.supervise(source).await });
    }

    async fn supervise(&self, source: Source) {
        let mut delay = RESTART_FLOOR;
        loop {
            let launched = match source.admit(crate::http::now_unix()) {
                Ok(admitted) => launch(&admitted, &(source.roster)())
                    .await
                    .map(|pair| (pair, admitted)),
                Err(refusal) => Err(refusal),
            };
            let ((module, mut child), admitted) = match launched {
                Ok(launched) => launched,
                Err(
                    refusal @ (Refusal::Spawn(_) | Refusal::Handshake(_) | Refusal::Install(_)),
                ) => {
                    crate::log_error!(
                        "the Enterprise module did not start: {refusal} Whelk Server tries again in {} seconds.",
                        delay.as_secs()
                    );
                    self.set(Slot::Down(format!(
                        "the Enterprise module is not running, so this route cannot answer now. Whelk Server tries to start it again in {} seconds. The server log says why it stopped.",
                        delay.as_secs()
                    )));
                    tokio::time::sleep(delay).await;
                    delay = (delay * 2).min(RESTART_CEILING);
                    continue;
                }
                Err(refusal) => {
                    crate::log_error!("Whelk Server did not load the Enterprise module: {refusal}");
                    self.set(Slot::Closed);
                    return;
                }
            };
            crate::log_info!(
                "the Enterprise module for `{}` runs on protocol version {PROTOCOL_VERSION}",
                admitted.license.org
            );
            self.set(Slot::Running(module.clone()));
            let started = Instant::now();
            let mut recheck = tokio::time::interval_at(
                tokio::time::Instant::now() + source.recheck,
                source.recheck,
            );
            let mut policy = tokio::time::interval(source.policy_interval);
            let mut lapse = tokio::time::interval(source.lapse_interval);
            let mut held_lapsed = lapsed(&(source.roster)(), crate::http::now_unix());
            let exit = loop {
                tokio::select! {
                    status = child.wait() => {
                        break status
                            .map(|status| status.to_string())
                            .unwrap_or_else(|error| error.to_string());
                    }
                    _ = policy.tick() => {
                        refresh_policy(&module, &admitted.license.org, &source.trust).await;
                    }
                    _ = lapse.tick() => {
                        let roster = (source.roster)();
                        let now_lapsed = lapsed(&roster, crate::http::now_unix());
                        if now_lapsed.difference(&held_lapsed).next().is_some() {
                            module.notify(roster_message(&roster));
                        }
                        held_lapsed = now_lapsed;
                    }
                    _ = recheck.tick() => {
                        if let Err(refusal) = source.still_admits(&admitted, crate::http::now_unix()) {
                            crate::log_error!(
                                "Whelk Server stopped the Enterprise module, because the gate no longer admits it: {refusal}"
                            );
                            self.set(Slot::Closed);
                            crate::managed_policy::clear();
                            module.fail_pending();
                            let _ = child.kill().await;
                            return;
                        }
                    }
                }
            };
            if started.elapsed() >= STEADY_RUN {
                delay = RESTART_FLOOR;
            }
            crate::log_error!(
                "the Enterprise module stopped ({exit}). Whelk Server restarts it in {} seconds.",
                delay.as_secs()
            );
            self.set(Slot::Down(format!(
                "the Enterprise module stopped, so this route cannot answer now. Whelk Server restarts it in {} seconds. The server log says why it stopped.",
                delay.as_secs()
            )));
            module.fail_pending();
            tokio::time::sleep(delay).await;
            delay = (delay * 2).min(RESTART_CEILING);
        }
    }

    pub async fn forward(&self, req: Request<Incoming>, caller: Value) -> Response<ResponseBody> {
        let module = match self.reach() {
            Reach::Closed => return not_found(),
            Reach::Down(reason) => return unavailable(&reason),
            Reach::Running(module) => module,
        };
        let (parts, body) = req.into_parts();
        let Ok(body) = Limited::new(body, MAX_FORWARD_BODY).collect().await else {
            return json_response(
                StatusCode::PAYLOAD_TOO_LARGE,
                json!({ "error": "the request body is over 1 MiB, or it did not arrive whole. Send a smaller body." }),
            );
        };
        let headers: Vec<(String, String)> = parts
            .headers
            .iter()
            .filter(|(name, _)| *name != hyper::header::AUTHORIZATION)
            .filter_map(|(name, value)| Some((name.to_string(), value.to_str().ok()?.to_string())))
            .collect();
        let message = json!({
            "type": "http",
            "method": parts.method.as_str(),
            "path": parts.uri.path(),
            "query": parts.uri.query(),
            "headers": headers,
            "body": encode_base64_url(&body.to_bytes()),
            "caller": caller,
        });
        match module.call(message).await {
            Some(answer) => module_response(&answer),
            None => unavailable(
                "the Enterprise module did not answer within 30 seconds, or it stopped before it answered. The server log says why.",
            ),
        }
    }

    pub async fn sign_on(&self, credential: &str) -> Option<String> {
        let Reach::Running(module) = self.reach() else {
            return None;
        };
        let answer = module
            .call_within(
                json!({ "type": "sign_on", "credential": credential }),
                SIGN_ON_TIMEOUT,
            )
            .await?;
        answer["subject"]
            .as_str()
            .filter(|subject| !subject.is_empty())
            .map(str::to_string)
    }

    pub fn dropped_events(&self) -> u64 {
        match self.reach() {
            Reach::Running(module) => module.dropped.load(Ordering::Relaxed),
            _ => 0,
        }
    }

    pub fn event(&self, kind: &str, event: Value) {
        if let Reach::Running(module) = self.reach() {
            module.notify(json!({ "type": "event", "kind": kind, "event": event }));
        }
    }

    pub fn roster_changed(&self, members: &[crate::licensing::Member]) {
        if let Reach::Running(module) = self.reach() {
            module.notify(roster_message(&leases(members)));
        }
    }

    pub fn session_audit(&self, action: &str, session: &str, caller: Option<&str>) {
        self.event(
            "audit",
            json!({
                "action": action,
                "session": session,
                "caller": caller.unwrap_or("operator"),
            }),
        );
    }
}

async fn refresh_policy(module: &Module, org: &str, trust: &Trust) {
    let request = json!({
        "type": "http",
        "method": "GET",
        "path": POLICY_PATH,
        "query": null,
        "headers": [],
        "body": "",
        "caller": { "operator": true, "subject": null },
    });
    let Some(answer) = module.call_within(request, POLICY_TIMEOUT).await else {
        return;
    };
    if answer["status"].as_u64() != Some(200) {
        return;
    }
    let Some(body) = answer["body"]
        .as_str()
        .and_then(decode_base64_url)
        .and_then(|bytes| String::from_utf8(bytes).ok())
    else {
        return;
    };
    let roots = crate::managed_policy::trusted_roots(&trust.license_roots);
    if let Err(refusal) = crate::managed_policy::adopt(&body, org, crate::http::now_unix(), roots) {
        crate::log_warn!("{refusal}");
    }
}

pub fn start_from_env(state: &Arc<AppState>) -> bool {
    let holder = Arc::downgrade(state);
    let license: LicenseSource = Arc::new(move || {
        holder
            .upgrade()
            .and_then(|state| state.licensing.license_token())
    });
    match Source::from_env(license, roster_source(state)) {
        Some(source) => {
            state.enterprise.start(source);
            true
        }
        None => false,
    }
}

fn not_found() -> Response<ResponseBody> {
    json_response(StatusCode::NOT_FOUND, json!({ "error": "not found" }))
}

fn unavailable(reason: &str) -> Response<ResponseBody> {
    json_response(StatusCode::SERVICE_UNAVAILABLE, json!({ "error": reason }))
}

fn module_response(answer: &Value) -> Response<ResponseBody> {
    let status = answer["status"]
        .as_u64()
        .and_then(|code| u16::try_from(code).ok())
        .and_then(|code| StatusCode::from_u16(code).ok());
    let body = match answer["body"].as_str() {
        Some(text) => decode_base64_url(text),
        None => Some(Vec::new()),
    };
    let headers: Option<Vec<(String, String)>> = match answer.get("headers") {
        Some(headers) => serde_json::from_value(headers.clone()).ok(),
        None => Some(Vec::new()),
    };
    let (Some(status), Some(body), Some(headers)) = (status, body, headers) else {
        return unreadable();
    };
    let mut builder = Response::builder().status(status);
    for (name, value) in headers {
        builder = builder.header(name, value);
    }
    builder
        .body(
            Full::new(Bytes::from(body))
                .map_err(|never| match never {})
                .boxed(),
        )
        .unwrap_or_else(|_| unreadable())
}

fn unreadable() -> Response<ResponseBody> {
    json_response(
        StatusCode::BAD_GATEWAY,
        json!({ "error": "the Enterprise module sent an answer this server could not read. Install the module release that matches this server." }),
    )
}
