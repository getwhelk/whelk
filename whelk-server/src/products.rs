use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tokio::sync::watch;

use crate::lock::LockRecover;
use crate::product_runs::{RunReport, RunRequest, Runs};
use crate::product_secrets::{Injection, Redactor, Secrets};

const MANIFEST_FILE: &str = "product.json";
const LOG_FILE: &str = "service.log";
const LOG_CAP_BYTES: u64 = 8 * 1024 * 1024;
const LOG_TAIL_BYTES: u64 = 64 * 1024;
const MAX_NAME: usize = 32;
const MAX_STOP_SECS: u64 = 600;
const STOP_GRACE: Duration = Duration::from_secs(5);
const MIN_MACOS: u32 = 26;
const TOKEN_FILE: &str = "server.token";
const ENV_FILE: &str = "server.env";
const APPLE_GATEWAY: &str = "192.168.64.1";
const MIRROR_DIR: &str = "mirror";
pub(crate) const MIRROR_LFS_DIR: &str = "mirror-lfs";
const DEFAULT_MIRROR_MB: u64 = 2048;
const MAX_MIRROR_MB: u64 = 1024 * 1024;
const BACKUP_DIR: &str = "backups";
const DEFAULT_KEEP: usize = 7;
const MAX_KEEP: usize = 100;
const DEFAULT_ARCHIVE_MB: u64 = 16 * 1024;
const MAX_ARCHIVE_MB: u64 = 1024 * 1024;
const MAX_LANE_SECS: u64 = 24 * 60 * 60;
const MAX_LANE_MEMORY_MB: u64 = 256 * 1024;
const MIN_LANE_MEMORY_MB: u64 = 256;
const MAX_LANE_CPUS: u32 = 64;
const MAX_ARTIFACTS_MB: u64 = 64 * 1024;
const MAX_LANE_PATHS: usize = 64;
const DEFAULT_MESSAGE_KB: u64 = 10 * 1024;
const MAX_MESSAGE_KB: u64 = 50 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub name: String,
    pub service: Service,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mirror: Option<Mirror>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backup: Option<Backup>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mail: Option<Mail>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub push: Option<crate::push_relay::Push>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lanes: Vec<Lane>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mail {
    #[serde(default = "default_message_kb")]
    pub max_message_kb: u64,
}

fn default_message_kb() -> u64 {
    DEFAULT_MESSAGE_KB
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lane {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dockerfile: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub macos: Option<crate::macos_runner::MacLane>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub secrets: Vec<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub network: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reach_server: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub artifacts: Vec<String>,
    #[serde(default = "default_artifacts_mb")]
    pub artifacts_max_mb: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cache_key: Vec<String>,
    #[serde(default = "default_lane_timeout")]
    pub timeout_secs: u64,
    #[serde(default = "default_lane_memory")]
    pub memory_mb: u64,
    #[serde(default = "default_lane_cpus")]
    pub cpus: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deliver: Option<Deliver>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Deliver {
    pub volume: String,
    pub path: String,
    pub from: String,
}

fn default_lane_timeout() -> u64 {
    60 * 60
}

fn default_lane_memory() -> u64 {
    4096
}

fn default_lane_cpus() -> u32 {
    2
}

fn default_artifacts_mb() -> u64 {
    1024
}

pub(crate) fn is_repo_path(path: &str) -> bool {
    !path.is_empty()
        && path.len() <= 512
        && !path.contains(['\\', ':', ',', '\n', '\0'])
        && path.split('/').all(|part| !matches!(part, "" | "." | ".."))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mirror {
    pub repos: Vec<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub allow_rewrite: bool,
    #[serde(default = "default_mirror_mb")]
    pub max_repo_mb: u64,
}

fn default_mirror_mb() -> u64 {
    DEFAULT_MIRROR_MB
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Backup {
    #[serde(default = "default_keep")]
    pub keep: usize,
    #[serde(default = "default_archive_mb")]
    pub max_archive_mb: u64,
}

fn default_keep() -> usize {
    DEFAULT_KEEP
}

fn default_archive_mb() -> u64 {
    DEFAULT_ARCHIVE_MB
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Service {
    pub image: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub user: Option<String>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    #[serde(default)]
    pub volumes: Vec<Volume>,
    #[serde(default)]
    pub ports: Vec<Port>,
    #[serde(default = "default_stop_timeout")]
    pub stop_timeout_secs: u64,
    #[serde(default)]
    pub restart: Restart,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reach_server: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub secrets: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Volume {
    pub name: String,
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Port {
    pub name: String,
    pub container: u16,
    #[serde(default)]
    pub host: Option<u16>,
}

impl Port {
    pub fn host_port(&self) -> u16 {
        self.host.unwrap_or(self.container)
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Restart {
    #[default]
    Always,
    OnFailure,
}

fn default_stop_timeout() -> u64 {
    30
}

pub(crate) fn is_slug(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= MAX_NAME
        && !text.starts_with('-')
        && text
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

fn is_digest_pinned(image: &str) -> bool {
    let Some((reference, digest)) = image.split_once("@sha256:") else {
        return false;
    };
    !reference.is_empty()
        && !reference.starts_with('-')
        && !reference.chars().any(char::is_whitespace)
        && digest.len() == 64
        && digest
            .chars()
            .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c))
}

fn is_user(text: &str) -> bool {
    !text.is_empty()
        && !text.starts_with('-')
        && text.split(':').count() <= 2
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-' | ':'))
}

fn is_env_name(text: &str) -> bool {
    let mut chars = text.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn is_mount_path(path: &str) -> bool {
    path.starts_with('/')
        && path != "/"
        && !path.contains([':', ',', '\n', '\0'])
        && !path.split('/').any(|part| part == "..")
}

impl Manifest {
    pub fn parse(text: &str) -> Result<Manifest, String> {
        let manifest: Manifest = serde_json::from_str(text).map_err(|e| {
            format!("the product manifest is not valid: {e}. A manifest needs \"name\" and \"service\" with an \"image\", and it takes no field that this server does not know.")
        })?;
        manifest.validate()?;
        Ok(manifest)
    }

    pub fn validate(&self) -> Result<(), String> {
        let service = &self.service;
        if !is_slug(&self.name) {
            return Err(format!(
                "the product name {:?} is not usable. Use 1 to {MAX_NAME} lowercase letters, digits and dashes, not starting with a dash.",
                self.name
            ));
        }
        if !is_digest_pinned(&service.image) {
            return Err(format!(
                "the image {:?} has no digest pin. Name it as <image>@sha256:<64 hex digits>, so this server runs exactly the image you accepted.",
                service.image
            ));
        }
        if service.args.iter().any(|a| a.contains('\0')) {
            return Err("an argument holds a NUL byte. Remove it.".to_string());
        }
        if let Some(user) = &service.user {
            if !is_user(user) {
                return Err(format!(
                    "the user {user:?} is not usable. Write a name or a uid, with an optional :group."
                ));
            }
        }
        for (key, value) in &service.env {
            if !is_env_name(key) || value.contains(['\0', '\n']) {
                return Err(format!(
                    "the environment variable {key:?} is not usable. Use letters, digits and underscores in the name, and one line in the value."
                ));
            }
        }
        for (at, name) in service.secrets.iter().enumerate() {
            if !crate::product_secrets::is_secret_name(name)
                || service.secrets[..at].contains(name)
                || service.env.contains_key(name)
                || name.starts_with("WHELK_SERVER_")
            {
                return Err(format!(
                    "the secret name {name:?} is not usable. Use letters, digits and underscores, name each secret once, and use a name that is not in env and does not start with WHELK_SERVER_."
                ));
            }
        }
        let mut volume_names = Vec::new();
        for volume in &service.volumes {
            if !is_slug(&volume.name) || volume_names.contains(&&volume.name) {
                return Err(format!(
                    "the volume name {:?} is not usable or is used twice. Give each volume its own name of lowercase letters, digits and dashes.",
                    volume.name
                ));
            }
            if !is_mount_path(&volume.path) {
                return Err(format!(
                    "the volume path {:?} is not usable. Write an absolute path inside the container, other than /, with no \"..\", colon or comma.",
                    volume.path
                ));
            }
            volume_names.push(&volume.name);
        }
        let mut port_names = Vec::new();
        let mut host_ports = Vec::new();
        for port in &service.ports {
            if !is_slug(&port.name) || port_names.contains(&&port.name) {
                return Err(format!(
                    "the port name {:?} is not usable or is used twice. Give each port its own name of lowercase letters, digits and dashes.",
                    port.name
                ));
            }
            if port.container == 0 || port.host_port() < 1024 {
                return Err(format!(
                    "the port {:?} is not usable. Publish a container port to a host port of 1024 or more, because a rootless runtime cannot bind a lower one.",
                    port.name
                ));
            }
            if host_ports.contains(&port.host_port()) {
                return Err(format!(
                    "the host port {} is published twice. Give each port its own host port.",
                    port.host_port()
                ));
            }
            port_names.push(&port.name);
            host_ports.push(port.host_port());
        }
        if !(1..=MAX_STOP_SECS).contains(&service.stop_timeout_secs) {
            return Err(format!(
                "stop_timeout_secs is {}. Write a number of seconds from 1 to {MAX_STOP_SECS}.",
                service.stop_timeout_secs
            ));
        }
        if let Some(mirror) = &self.mirror {
            validate_mirror(mirror)?;
        }
        if let Some(backup) = &self.backup {
            if !(1..=MAX_KEEP).contains(&backup.keep) {
                return Err(format!(
                    "backup.keep is {}. Write a count of archives from 1 to {MAX_KEEP}.",
                    backup.keep
                ));
            }
            if !(1..=MAX_ARCHIVE_MB).contains(&backup.max_archive_mb) {
                return Err(format!(
                    "backup.max_archive_mb is {}. Write a number of megabytes from 1 to {MAX_ARCHIVE_MB}.",
                    backup.max_archive_mb
                ));
            }
        }
        if let Some(mail) = &self.mail {
            if !(1..=MAX_MESSAGE_KB).contains(&mail.max_message_kb) {
                return Err(format!(
                    "mail.max_message_kb is {}. Write a number of kilobytes from 1 to {MAX_MESSAGE_KB}.",
                    mail.max_message_kb
                ));
            }
        }
        if let Some(push) = &self.push {
            push.validate()?;
        }
        for (at, lane) in self.lanes.iter().enumerate() {
            if self.lanes[..at].iter().any(|other| other.name == lane.name) {
                return Err(format!(
                    "the lane name {:?} is used twice. Give each lane its own name.",
                    lane.name
                ));
            }
            validate_lane(lane, &service.volumes)?;
        }
        Ok(())
    }

    pub fn holds_token(&self) -> bool {
        self.service.reach_server
            || self.mirror.is_some()
            || self.backup.is_some()
            || self.mail.is_some()
            || self.push.is_some()
            || !self.lanes.is_empty()
    }

    pub fn declared_secrets(&self) -> Vec<String> {
        let mut names = self.service.secrets.clone();
        let relay = self.push.iter().flat_map(|push| push.secret_names());
        for name in relay.chain(self.lanes.iter().flat_map(|lane| lane.secrets.clone())) {
            if !names.contains(&name) {
                names.push(name);
            }
        }
        names
    }

    pub fn relays(&self) -> Vec<&'static str> {
        [(self.mail.is_some(), "mail"), (self.push.is_some(), "push")]
            .into_iter()
            .filter_map(|(on, name)| on.then_some(name))
            .collect()
    }

    pub fn lane(&self, name: &str) -> Option<&Lane> {
        self.lanes.iter().find(|lane| lane.name == name)
    }
}

fn validate_deliver(lane: &str, deliver: &Deliver, volumes: &[Volume]) -> Result<(), String> {
    if !volumes.iter().any(|v| v.name == deliver.volume) {
        return Err(format!(
            "deliver of the lane {lane:?} names the volume {:?}, which service.volumes does not declare. Name a volume of the service.",
            deliver.volume
        ));
    }
    for (field, path) in [("path", &deliver.path), ("from", &deliver.from)] {
        if !is_repo_path(path) {
            return Err(format!(
                "deliver.{field} of the lane {lane:?} is {path:?}, which is not usable. Write a relative path with no leading slash, no \"..\", colon or comma."
            ));
        }
    }
    Ok(())
}

fn validate_lane(lane: &Lane, volumes: &[Volume]) -> Result<(), String> {
    let name = &lane.name;
    if !is_slug(name) {
        return Err(format!(
            "the lane name {name:?} is not usable. Use 1 to {MAX_NAME} lowercase letters, digits and dashes, not starting with a dash."
        ));
    }
    if let Some(deliver) = &lane.deliver {
        validate_deliver(name, deliver, volumes)?;
    }
    match (&lane.image, &lane.dockerfile) {
        _ if lane.macos.is_some() => {}
        (Some(image), None) if !is_digest_pinned(image) => {
            return Err(format!(
                "the image {image:?} of the lane {name:?} has no digest pin. Name it as <image>@sha256:<64 hex digits>, so this server runs exactly the image you accepted."
            ))
        }
        (None, Some(path)) if !is_repo_path(path) => {
            return Err(format!(
                "the dockerfile {path:?} of the lane {name:?} is not usable. Write a path in the repo, with no leading slash and no \"..\"."
            ))
        }
        (Some(_), None) | (None, Some(_)) => {}
        _ => {
            return Err(format!(
                "the lane {name:?} must name exactly one of image, dockerfile and macos."
            ))
        }
    }
    for (field, paths) in [
        ("artifacts", &lane.artifacts),
        ("cache_key", &lane.cache_key),
    ] {
        if paths.len() > MAX_LANE_PATHS
            || paths
                .iter()
                .enumerate()
                .any(|(at, path)| !is_repo_path(path) || paths[..at].contains(path))
        {
            return Err(format!(
                "{field} of the lane {name:?} is not usable. Name at most {MAX_LANE_PATHS} relative paths, each once, with no leading slash and no \"..\"."
            ));
        }
    }
    if !(1..=MAX_ARTIFACTS_MB).contains(&lane.artifacts_max_mb) {
        return Err(format!(
            "artifacts_max_mb of the lane {name:?} is {}. Write a number of megabytes from 1 to {MAX_ARTIFACTS_MB}.",
            lane.artifacts_max_mb
        ));
    }
    for (at, secret) in lane.secrets.iter().enumerate() {
        if !crate::product_secrets::is_secret_name(secret)
            || lane.secrets[..at].contains(secret)
            || secret.starts_with("WHELK_")
        {
            return Err(format!(
                "the secret name {secret:?} of the lane {name:?} is not usable. Use letters, digits and underscores, name each secret once, and use a name that does not start with WHELK_."
            ));
        }
    }
    if !(1..=MAX_LANE_SECS).contains(&lane.timeout_secs) {
        return Err(format!(
            "timeout_secs of the lane {name:?} is {}. Write a number of seconds from 1 to {MAX_LANE_SECS}.",
            lane.timeout_secs
        ));
    }
    if !(MIN_LANE_MEMORY_MB..=MAX_LANE_MEMORY_MB).contains(&lane.memory_mb) {
        return Err(format!(
            "memory_mb of the lane {name:?} is {}. Write a number of megabytes from {MIN_LANE_MEMORY_MB} to {MAX_LANE_MEMORY_MB}.",
            lane.memory_mb
        ));
    }
    if !(1..=MAX_LANE_CPUS).contains(&lane.cpus) {
        return Err(format!(
            "cpus of the lane {name:?} is {}. Write a number from 1 to {MAX_LANE_CPUS}.",
            lane.cpus
        ));
    }
    match &lane.macos {
        Some(mac) => crate::macos_runner::validate(name, mac, lane),
        None => Ok(()),
    }
}

fn validate_mirror(mirror: &Mirror) -> Result<(), String> {
    if mirror.repos.is_empty() {
        return Err(
            "the mirror names no repo. List each repo in mirror.repos, or remove mirror."
                .to_string(),
        );
    }
    for (at, repo) in mirror.repos.iter().enumerate() {
        if !is_slug(repo) || mirror.repos[..at].contains(repo) {
            return Err(format!(
                "the mirror repo name {repo:?} is not usable or is used twice. Give each repo its own name of lowercase letters, digits and dashes."
            ));
        }
    }
    if !(1..=MAX_MIRROR_MB).contains(&mirror.max_repo_mb) {
        return Err(format!(
            "mirror.max_repo_mb is {}. Write a number of megabytes from 1 to {MAX_MIRROR_MB}.",
            mirror.max_repo_mb
        ));
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MirrorTarget {
    pub product: String,
    pub root: PathBuf,
    pub lfs: PathBuf,
    pub repo: String,
    pub allow_rewrite: bool,
    pub max_bytes: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    Podman,
    AppleContainer,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Runtime {
    pub kind: Kind,
    pub program: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Availability {
    Ready(Runtime),
    Unavailable(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostFacts {
    pub os: String,
    pub arch: String,
    pub macos_major: Option<u32>,
    pub in_container: bool,
}

impl HostFacts {
    pub fn read() -> HostFacts {
        let os = std::env::consts::OS.to_string();
        let macos_major = (os == "macos").then(macos_major).flatten();
        HostFacts {
            os,
            arch: std::env::consts::ARCH.to_string(),
            macos_major,
            in_container: Path::new("/.dockerenv").exists()
                || Path::new("/run/.containerenv").exists(),
        }
    }
}

fn macos_major() -> Option<u32> {
    let output = std::process::Command::new("/usr/bin/sw_vers")
        .arg("-productVersion")
        .output()
        .ok()?;
    String::from_utf8_lossy(&output.stdout)
        .trim()
        .split('.')
        .next()?
        .parse()
        .ok()
}

pub fn decide(facts: &HostFacts, program: Option<String>) -> Availability {
    if facts.in_container {
        return Availability::Unavailable(
            "this Whelk Server runs inside a container, so it cannot host products. Hosting a product needs the host's container runtime, and handing that to a container gives it control of the host. Install the signed Whelk Server binary on the host to host products.".to_string(),
        );
    }
    match facts.os.as_str() {
        "linux" => Availability::Ready(Runtime {
            kind: Kind::Podman,
            program: PathBuf::from(program.unwrap_or_else(|| "podman".to_string())),
        }),
        "macos" if facts.arch != "aarch64" => Availability::Unavailable(
            "this Mac has an Intel processor. Products run in Apple container, which needs Apple silicon, so this Mac cannot host products.".to_string(),
        ),
        "macos" if facts.macos_major.unwrap_or(0) < MIN_MACOS => Availability::Unavailable(format!(
            "products run in Apple container, which needs macOS {MIN_MACOS} or later. Update macOS to host products."
        )),
        "macos" => Availability::Ready(Runtime {
            kind: Kind::AppleContainer,
            program: PathBuf::from(
                program.unwrap_or_else(|| "/usr/local/bin/container".to_string()),
            ),
        }),
        other => Availability::Unavailable(format!(
            "Whelk Server hosts products on Linux and macOS only, and this host runs {other}."
        )),
    }
}

pub fn container_name(product: &str) -> String {
    format!("whelk-{product}")
}

pub fn volume_name(product: &str, volume: &str) -> String {
    format!("whelk-{product}-{volume}")
}

pub fn secret_name(product: &str, name: &str) -> String {
    format!("whelk-{product}-{name}")
}

impl Runtime {
    pub fn reach_network(&self, ports: &[u16], general: bool) -> Vec<String> {
        let forwards: Vec<String> = ports.iter().map(|port| format!("-T,{port}")).collect();
        let forwards = forwards.join(",");
        let pasta = match general {
            true => format!("pasta:{forwards}"),
            false => format!("pasta:{forwards},-o,127.0.0.1,-4,--no-udp,--no-icmp,--no-map-gw"),
        };
        match self.kind {
            Kind::Podman => vec!["--network".to_string(), pasta],
            Kind::AppleContainer => Vec::new(),
        }
    }

    pub fn server_host(&self) -> &'static str {
        match self.kind {
            Kind::Podman => "127.0.0.1",
            Kind::AppleContainer => APPLE_GATEWAY,
        }
    }

    pub fn server_url(&self, port: u16) -> String {
        format!("http://{}:{port}", self.server_host())
    }

    pub fn run_args(
        &self,
        manifest: &Manifest,
        env_file: Option<&Path>,
        secrets: &[String],
        reach_ports: &[u16],
    ) -> Vec<String> {
        let service = &manifest.service;
        let mut args: Vec<String> = [
            "run",
            "--rm",
            "--name",
            &container_name(&manifest.name),
            "--read-only",
            "--init",
        ]
        .map(String::from)
        .to_vec();
        match self.kind {
            Kind::Podman => args.extend(["--security-opt", "no-new-privileges"].map(String::from)),
            Kind::AppleContainer => args.extend(["--progress", "none"].map(String::from)),
        }
        if let Some(user) = &service.user {
            args.extend(["--user".to_string(), user.clone()]);
        }
        for (key, value) in &service.env {
            args.extend(["--env".to_string(), format!("{key}={value}")]);
        }
        if !reach_ports.is_empty() {
            args.extend(self.reach_network(reach_ports, true));
        }
        if let Some(file) = env_file {
            args.extend(["--env-file".to_string(), file.display().to_string()]);
        }
        for name in secrets {
            args.extend([
                "--secret".to_string(),
                format!(
                    "{},type=env,target={name}",
                    secret_name(&manifest.name, name)
                ),
            ]);
        }
        for volume in &service.volumes {
            args.extend([
                "--volume".to_string(),
                format!(
                    "{}:{}",
                    volume_name(&manifest.name, &volume.name),
                    volume.path
                ),
            ]);
        }
        for port in &service.ports {
            args.extend([
                "--publish".to_string(),
                format!("127.0.0.1:{}:{}", port.host_port(), port.container),
            ]);
        }
        args.push(service.image.clone());
        args.extend(service.args.iter().cloned());
        args
    }

    pub fn stop_args(&self, product: &str, seconds: u64) -> Vec<String> {
        self.stop_container_args(&container_name(product), seconds)
    }

    pub fn stop_container_args(&self, container: &str, seconds: u64) -> Vec<String> {
        vec![
            "stop".to_string(),
            "--time".to_string(),
            seconds.to_string(),
            container.to_string(),
        ]
    }

    pub fn remove_args(&self, product: &str) -> Vec<String> {
        self.remove_container_args(&container_name(product))
    }

    pub fn remove_container_args(&self, container: &str) -> Vec<String> {
        match self.kind {
            Kind::Podman => vec![
                "rm".to_string(),
                "--force".to_string(),
                "--ignore".to_string(),
                container.to_string(),
            ],
            Kind::AppleContainer => vec![
                "delete".to_string(),
                "--force".to_string(),
                container.to_string(),
            ],
        }
    }

    pub fn secret_create_args(&self, product: &str, name: &str) -> Vec<String> {
        vec![
            "secret".to_string(),
            "create".to_string(),
            secret_name(product, name),
            "-".to_string(),
        ]
    }

    pub fn secret_remove_args(&self, product: &str, name: &str) -> Vec<String> {
        vec![
            "secret".to_string(),
            "rm".to_string(),
            secret_name(product, name),
        ]
    }

    async fn hand_over(
        &self,
        manifest: &Manifest,
        injection: &Injection,
        redactor: &Redactor,
    ) -> Result<Vec<String>, String> {
        if self.kind != Kind::Podman {
            return Ok(Vec::new());
        }
        for name in &manifest.service.secrets {
            self.quietly(self.secret_remove_args(&manifest.name, name))
                .await;
        }
        for (name, value) in injection.values() {
            self.create_secret(self.secret_create_args(&manifest.name, name), value)
                .await
                .map_err(|why| {
                    format!(
                        "could not hand the secret {name} to podman: {}. Check that podman works for this server's user.",
                        redactor.mask_text(&why)
                    )
                })?;
        }
        Ok(injection.names().map(String::from).collect())
    }

    pub(crate) async fn create_secret(&self, args: Vec<String>, value: &str) -> Result<(), String> {
        use tokio::io::AsyncWriteExt;
        let mut child =
            tokio::process::Command::from(whelk_connectors::child_env::command(&self.program))
                .args(args)
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::piped())
                .kill_on_drop(true)
                .spawn()
                .map_err(|e| e.to_string())?;
        if let Some(mut stdin) = child.stdin.take() {
            stdin
                .write_all(value.as_bytes())
                .await
                .map_err(|e| e.to_string())?;
        }
        let output = child.wait_with_output().await.map_err(|e| e.to_string())?;
        if output.status.success() {
            Ok(())
        } else {
            Err(format!(
                "{} ({})",
                String::from_utf8_lossy(&output.stderr).trim(),
                output.status
            ))
        }
    }

    async fn forget_secrets(&self, manifest: &Manifest) {
        if self.kind == Kind::Podman {
            for name in &manifest.service.secrets {
                self.quietly(self.secret_remove_args(&manifest.name, name))
                    .await;
            }
        }
    }

    pub(crate) async fn quietly(&self, args: Vec<String>) {
        let _ = tokio::process::Command::from(whelk_connectors::child_env::command(&self.program))
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .await;
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProductError {
    Invalid(String),
    Conflict(String),
    Unavailable(String),
    NotFound(String),
    Busy(String),
    Fault(String),
}

impl std::fmt::Display for ProductError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ProductError::Invalid(why)
            | ProductError::Conflict(why)
            | ProductError::Unavailable(why)
            | ProductError::NotFound(why)
            | ProductError::Busy(why)
            | ProductError::Fault(why) => f.write_str(why),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum State {
    Starting,
    Running,
    Waiting,
    Stopped,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Report {
    pub name: String,
    pub image: String,
    pub state: State,
    pub starts: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_exit: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    pub volumes: Vec<String>,
    pub ports: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub mirror: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub relays: Vec<&'static str>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub secrets: Vec<SecretState>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub deliveries: Vec<crate::product_runs::Delivery>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SecretState {
    pub name: String,
    pub set: bool,
}

fn secret_states(dir: &Path, manifest: &Manifest) -> Vec<SecretState> {
    let secrets = Secrets::of(dir);
    manifest
        .declared_secrets()
        .into_iter()
        .map(|name| SecretState {
            set: secrets.is_set(&name),
            name,
        })
        .collect()
}

impl Report {
    fn new(manifest: &Manifest) -> Report {
        Report {
            name: manifest.name.clone(),
            image: manifest.service.image.clone(),
            state: State::Starting,
            starts: 0,
            last_exit: None,
            reason: None,
            volumes: manifest
                .service
                .volumes
                .iter()
                .map(|v| volume_name(&manifest.name, &v.name))
                .collect(),
            ports: manifest
                .service
                .ports
                .iter()
                .map(|p| format!("{} 127.0.0.1:{}", p.name, p.host_port()))
                .collect(),
            secrets: Vec::new(),
            deliveries: Vec::new(),
            relays: manifest.relays(),
            mirror: manifest
                .mirror
                .iter()
                .flat_map(|m| &m.repos)
                .map(|repo| format!("/products/{}/git/{repo}.git", manifest.name))
                .collect(),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Backoff {
    pub first: Duration,
    pub max: Duration,
    pub healthy: Duration,
}

impl Default for Backoff {
    fn default() -> Self {
        Backoff {
            first: Duration::from_secs(1),
            max: Duration::from_secs(60),
            healthy: Duration::from_secs(60),
        }
    }
}

struct Handle {
    manifest: Manifest,
    token: Option<String>,
    stop: watch::Sender<bool>,
    task: tokio::task::JoinHandle<()>,
    report: Arc<Mutex<Report>>,
}

struct Inner {
    root: Option<PathBuf>,
    availability: Availability,
    backoff: Backoff,
    running: Mutex<BTreeMap<String, Handle>>,
    changes: tokio::sync::Mutex<()>,
    server_port: std::sync::atomic::AtomicU16,
    mail_port: std::sync::atomic::AtomicU16,
    courier: crate::backup::Courier,
    runs: Runs,
}

#[derive(Clone)]
pub struct Products {
    inner: Arc<Inner>,
}

impl Default for Products {
    fn default() -> Self {
        Products::new(
            None,
            Availability::Unavailable(
                "this server has no products directory configured.".to_string(),
            ),
            Backoff::default(),
        )
    }
}

pub fn default_root() -> PathBuf {
    std::env::var("WHELK_PRODUCTS_ROOT")
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .map(|value| crate::session::expand_workspace(&value))
        .unwrap_or_else(|| {
            std::env::var("HOME")
                .map(PathBuf::from)
                .unwrap_or_else(|_| PathBuf::from("."))
                .join(".whelk")
                .join("products")
        })
}

impl Products {
    pub fn new(root: Option<PathBuf>, availability: Availability, backoff: Backoff) -> Products {
        Products::with_runs(root, availability, backoff, Runs::default())
    }

    pub fn with_runs(
        root: Option<PathBuf>,
        availability: Availability,
        backoff: Backoff,
        runs: Runs,
    ) -> Products {
        Products {
            inner: Arc::new(Inner {
                root,
                availability,
                backoff,
                running: Mutex::new(BTreeMap::new()),
                changes: tokio::sync::Mutex::new(()),
                server_port: std::sync::atomic::AtomicU16::new(0),
                mail_port: std::sync::atomic::AtomicU16::new(0),
                courier: Default::default(),
                runs,
            }),
        }
    }

    pub fn from_env() -> Products {
        let program = crate::config::setting("CONTAINER_RUNTIME").filter(|s| !s.trim().is_empty());
        Products::with_runs(
            Some(default_root()),
            decide(&HostFacts::read(), program),
            Backoff::default(),
            Runs::from_env(),
        )
    }

    pub fn set_server_port(&self, port: u16) {
        self.inner
            .server_port
            .store(port, std::sync::atomic::Ordering::Relaxed);
    }

    pub fn set_mail_port(&self, port: u16) {
        self.inner
            .mail_port
            .store(port, std::sync::atomic::Ordering::Relaxed);
    }

    pub fn mail_admits(&self, name: &str, presented: &str) -> Option<usize> {
        let (dir, manifest) = self.saved(name).ok()?;
        let mail = manifest.mail?;
        token_matches(&dir, presented).then_some(mail.max_message_kb as usize * 1024)
    }

    pub fn push_admits(&self, name: &str, presented: &str) -> Option<crate::push_relay::Grant> {
        let (dir, manifest) = self.saved(name).ok()?;
        let push = manifest.push?;
        token_matches(&dir, presented).then_some(crate::push_relay::Grant {
            product: manifest.name,
            push,
            dir,
        })
    }

    pub fn endpoint(&self, name: &str, port: &str) -> Option<(u16, Option<String>)> {
        let dir = self.inner.root.as_ref()?.join(name);
        let text = std::fs::read_to_string(dir.join(MANIFEST_FILE)).ok()?;
        let manifest = Manifest::parse(&text).ok()?;
        let port = manifest
            .service
            .ports
            .iter()
            .find(|candidate| candidate.name == port)?;
        let token = manifest
            .holds_token()
            .then(|| server_token(&dir).ok())
            .flatten();
        Some((port.host_port(), token))
    }

    pub fn admits(&self, presented: &str) -> bool {
        self.inner.runs.admits(presented)
            || self.inner.running.lock_recover().values().any(|handle| {
                handle.manifest.service.reach_server
                    && handle.token.as_deref().is_some_and(|token| {
                        crate::http::constant_time_eq(token.as_bytes(), presented.as_bytes())
                    })
            })
    }

    pub fn ci_admits(&self, name: &str, presented: &str) -> bool {
        let Ok((dir, manifest)) = self.saved(name) else {
            return false;
        };
        let Ok(token) = std::fs::read_to_string(dir.join(TOKEN_FILE)) else {
            return false;
        };
        let token = token.trim();
        !manifest.lanes.is_empty()
            && token.len() == 64
            && crate::http::constant_time_eq(token.as_bytes(), presented.as_bytes())
    }

    pub async fn start_run(
        &self,
        product: &str,
        request: RunRequest,
    ) -> Result<RunReport, ProductError> {
        let runtime = self.runtime()?.clone();
        let (dir, manifest) = self.saved(product)?;
        let port = self
            .inner
            .server_port
            .load(std::sync::atomic::Ordering::Relaxed);
        self.inner
            .runs
            .start(runtime, dir, manifest, request, port)
            .await
    }

    pub fn run_artifacts(&self, product: &str, id: &str) -> Result<PathBuf, ProductError> {
        let (dir, _) = self.saved(product)?;
        self.inner.runs.artifacts(&dir, product, id)
    }

    pub fn run(&self, product: &str, id: &str) -> Result<RunReport, ProductError> {
        let (dir, _) = self.saved(product)?;
        self.inner.runs.status(&dir, product, id)
    }

    pub fn runs(&self, product: &str) -> Result<Vec<RunReport>, ProductError> {
        let (dir, _) = self.saved(product)?;
        Ok(self.inner.runs.list(&dir, product))
    }

    pub fn mac_availability(&self) -> &crate::macos_runner::MacAvailability {
        self.inner.runs.mac_availability()
    }

    pub fn run_output(
        &self,
        product: &str,
        id: &str,
        from: u64,
    ) -> Result<crate::product_runs::Output, ProductError> {
        let (dir, _) = self.saved(product)?;
        self.inner.runs.output(&dir, product, id, from)
    }

    pub fn cancel_run(&self, product: &str, id: &str) -> Result<RunReport, ProductError> {
        let (dir, _) = self.saved(product)?;
        self.inner.runs.cancel(&dir, product, id)
    }

    pub fn mirror(&self, name: &str, repo: &str, presented: &str) -> Option<MirrorTarget> {
        if !is_slug(name) || !is_slug(repo) {
            return None;
        }
        let dir = self.inner.root.as_ref()?.join(name);
        let manifest =
            Manifest::parse(&std::fs::read_to_string(dir.join(MANIFEST_FILE)).ok()?).ok()?;
        let mirror = manifest
            .mirror
            .filter(|m| m.repos.iter().any(|r| r == repo))?;
        let token = std::fs::read_to_string(dir.join(TOKEN_FILE)).ok()?;
        let token = token.trim();
        (token.len() == 64 && crate::http::constant_time_eq(token.as_bytes(), presented.as_bytes()))
            .then(|| MirrorTarget {
                product: manifest.name,
                root: dir.join(MIRROR_DIR),
                lfs: dir.join(MIRROR_LFS_DIR).join(repo),
                repo: repo.to_string(),
                allow_rewrite: mirror.allow_rewrite,
                max_bytes: mirror.max_repo_mb * 1024 * 1024,
            })
    }

    pub fn root_dir(&self) -> Option<PathBuf> {
        self.inner.root.clone()
    }

    pub fn set_offsite(&self, offsite: crate::backup::Offsite) {
        self.inner.courier.set(offsite);
    }

    pub fn offsite(&self) -> Arc<crate::backup::Offsite> {
        self.inner.courier.offsite()
    }

    pub fn backup_shelf(&self, name: &str) -> Option<crate::backup::Shelf> {
        if !is_slug(name) {
            return None;
        }
        let dir = self.inner.root.as_ref()?.join(name);
        let manifest =
            Manifest::parse(&std::fs::read_to_string(dir.join(MANIFEST_FILE)).ok()?).ok()?;
        let backup = manifest.backup?;
        Some(crate::backup::Shelf {
            product: manifest.name,
            dir: dir.join(BACKUP_DIR),
            keep: backup.keep,
            max_bytes: backup.max_archive_mb * 1024 * 1024,
        })
    }

    pub fn backup_admits(&self, name: &str, presented: &str) -> Option<crate::backup::Shelf> {
        let shelf = self.backup_shelf(name)?;
        let dir = shelf.dir.parent()?;
        let token = std::fs::read_to_string(dir.join(TOKEN_FILE)).ok()?;
        let token = token.trim();
        (token.len() == 64 && crate::http::constant_time_eq(token.as_bytes(), presented.as_bytes()))
            .then_some(shelf)
    }

    pub fn backup_shelves(&self) -> Vec<crate::backup::Shelf> {
        let Some(Ok(entries)) = self.inner.root.as_ref().map(std::fs::read_dir) else {
            return Vec::new();
        };
        entries
            .flatten()
            .filter_map(|entry| self.backup_shelf(&entry.file_name().to_string_lossy()))
            .collect()
    }

    pub fn backup_lock(&self, name: &str) -> Arc<tokio::sync::Mutex<()>> {
        self.inner.courier.lock(name)
    }

    pub fn forward_backups(&self, shelf: crate::backup::Shelf) {
        let offsite = self.offsite();
        if offsite.targets.is_empty() {
            return;
        }
        let lock = self.backup_lock(&shelf.product);
        tokio::spawn(async move {
            let _held = lock.lock().await;
            crate::backup::forward(&shelf, &offsite).await;
        });
    }

    fn runtime(&self) -> Result<&Runtime, ProductError> {
        match &self.inner.availability {
            Availability::Ready(runtime) => Ok(runtime),
            Availability::Unavailable(reason) => Err(ProductError::Unavailable(reason.clone())),
        }
    }

    fn root(&self) -> Result<&Path, ProductError> {
        self.inner.root.as_deref().ok_or_else(|| {
            ProductError::Unavailable(
                "this server has no products directory configured.".to_string(),
            )
        })
    }

    pub fn sweep_partial_uploads(&self) -> usize {
        self.inner
            .root
            .as_deref()
            .map_or(0, crate::git_lfs::sweep_partial_uploads)
    }

    pub fn start_all(&self) -> usize {
        let (Ok(runtime), Ok(root)) = (self.runtime(), self.root()) else {
            return 0;
        };
        let Ok(entries) = std::fs::read_dir(root) else {
            return 0;
        };
        let mut started = 0;
        for entry in entries.flatten() {
            let path = entry.path().join(MANIFEST_FILE);
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            match Manifest::parse(&text) {
                Ok(manifest) if entry.file_name() != manifest.name.as_str() => crate::log_warn!(
                    "the product at {} was not started: its name is {:?}, and its directory must have the same name.",
                    path.display(),
                    manifest.name
                ),
                Ok(manifest) => {
                    self.inner
                        .runs
                        .recover(runtime, &entry.path(), &manifest);
                    tokio::spawn(
                        self.inner
                            .runs
                            .clone()
                            .collect_images(runtime.clone(), entry.path()),
                    );
                    self.spawn(runtime.clone(), manifest);
                    started += 1;
                }
                Err(why) => {
                    crate::log_warn!("the product at {} was not started: {why}", path.display())
                }
            }
        }
        started
    }

    pub async fn add(&self, manifest: Manifest) -> Result<Report, ProductError> {
        manifest.validate().map_err(ProductError::Invalid)?;
        let runtime = self.runtime()?.clone();
        let root = self.root()?.to_path_buf();
        let _change = self.inner.changes.lock().await;
        self.refuse_port_clash(&manifest)?;
        let dir = root.join(&manifest.name);
        write_manifest(&dir, &manifest).map_err(|e| {
            ProductError::Fault(format!(
                "could not write the product manifest in {}: {e}. Check that this server's user can write there.",
                dir.display()
            ))
        })?;
        self.stop(&manifest.name).await;
        let report = self.spawn(runtime, manifest);
        let snapshot = report.lock_recover().clone();
        Ok(snapshot)
    }

    pub async fn remove(&self, name: &str) -> Result<(), ProductError> {
        let root = self.root()?.to_path_buf();
        let _change = self.inner.changes.lock().await;
        let dir = root.join(name);
        if !is_slug(name) || !dir.join(MANIFEST_FILE).exists() {
            return Err(ProductError::NotFound(format!(
                "no product named {name:?} is on this server. List them with `whelk server product`."
            )));
        }
        self.stop(name).await;
        self.inner.runs.stop(Some(name)).await;
        std::fs::remove_file(dir.join(MANIFEST_FILE)).map_err(|e| {
            ProductError::Fault(format!(
                "the product stopped, but its manifest in {} could not be removed: {e}. Remove it by hand, or it starts again with this server.",
                dir.display()
            ))
        })
    }

    pub async fn stop_all(&self) {
        let names: Vec<String> = self.inner.running.lock_recover().keys().cloned().collect();
        let mut stopping = tokio::task::JoinSet::new();
        for name in names {
            let products = self.clone();
            stopping.spawn(async move { products.stop(&name).await });
        }
        while stopping.join_next().await.is_some() {}
        self.inner.runs.stop(None).await;
    }

    pub fn reports(&self) -> Vec<Report> {
        let root = self.inner.root.clone().unwrap_or_default();
        self.inner
            .running
            .lock_recover()
            .values()
            .map(|h| {
                let mut report = h.report.lock_recover().clone();
                let dir = root.join(&report.name);
                report.secrets = secret_states(&dir, &h.manifest);
                report.deliveries = crate::product_runs::deliveries(&dir);
                report
            })
            .collect()
    }

    fn saved(&self, product: &str) -> Result<(PathBuf, Manifest), ProductError> {
        let dir = self.root()?.join(product);
        let missing = || {
            ProductError::NotFound(format!(
                "no product named {product:?} is on this server. List them with `whelk server product`."
            ))
        };
        if !is_slug(product) {
            return Err(missing());
        }
        let text = std::fs::read_to_string(dir.join(MANIFEST_FILE)).map_err(|_| missing())?;
        let manifest = Manifest::parse(&text).map_err(ProductError::Fault)?;
        Ok((dir, manifest))
    }

    pub async fn set_secret(
        &self,
        product: &str,
        name: &str,
        value: &str,
    ) -> Result<Vec<SecretState>, ProductError> {
        let _change = self.inner.changes.lock().await;
        let (dir, manifest) = self.saved(product)?;
        if !manifest.declared_secrets().iter().any(|n| n == name) {
            return Err(ProductError::Invalid(format!(
                "the product {product:?} does not declare the secret {name:?}, so it cannot read it. Add the name to service.secrets or to the secrets of a lane in its manifest, and add the manifest again."
            )));
        }
        crate::product_secrets::check_value(name, value).map_err(ProductError::Invalid)?;
        Secrets::of(&dir)
            .set(name, value)
            .map_err(ProductError::Fault)?;
        if manifest.service.secrets.iter().any(|n| n == name) {
            self.restart(&manifest).await;
        }
        Ok(secret_states(&dir, &manifest))
    }

    pub async fn remove_secret(
        &self,
        product: &str,
        name: &str,
    ) -> Result<Vec<SecretState>, ProductError> {
        let _change = self.inner.changes.lock().await;
        let (dir, manifest) = self.saved(product)?;
        if !crate::product_secrets::is_secret_name(name) {
            return Err(ProductError::Invalid(format!(
                "the secret name {name:?} is not usable. Use letters, digits and underscores."
            )));
        }
        let removed = Secrets::of(&dir)
            .remove(name)
            .map_err(ProductError::Fault)?;
        if !removed {
            return Err(ProductError::NotFound(format!(
                "the secret {name:?} is not set for the product {product:?}."
            )));
        }
        if manifest.service.secrets.iter().any(|n| n == name) {
            self.restart(&manifest).await;
        }
        Ok(secret_states(&dir, &manifest))
    }

    async fn restart(&self, manifest: &Manifest) {
        let running = self
            .inner
            .running
            .lock_recover()
            .contains_key(&manifest.name);
        if let (true, Ok(runtime)) = (running, self.runtime()) {
            let runtime = runtime.clone();
            self.stop(&manifest.name).await;
            self.spawn(runtime, manifest.clone());
        }
    }

    pub fn report(&self) -> serde_json::Value {
        let runtime = match &self.inner.availability {
            Availability::Ready(runtime) => serde_json::json!({
                "available": true,
                "kind": runtime.kind,
                "program": runtime.program.display().to_string(),
            }),
            Availability::Unavailable(reason) => serde_json::json!({
                "available": false,
                "reason": reason,
            }),
        };
        serde_json::json!({
            "runtime": runtime,
            "macos_runner": self.inner.runs.macos_report(),
            "root": self.inner.root.as_ref().map(|r| r.display().to_string()),
            "products": self.reports(),
        })
    }

    pub fn log_tail(&self, name: &str, lines: usize) -> Result<String, ProductError> {
        let root = self.root()?;
        if !is_slug(name) {
            return Err(ProductError::NotFound(format!(
                "no product named {name:?} is on this server."
            )));
        }
        let path = root.join(name).join(LOG_FILE);
        let text = read_end(&path, LOG_TAIL_BYTES).map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => {
                ProductError::NotFound(format!("the product {name:?} has written no output yet."))
            }
            _ => ProductError::Fault(format!(
                "could not read {}: {e}. Check that this server's user can read it.",
                path.display()
            )),
        })?;
        let all: Vec<&str> = text.lines().collect();
        Ok(all[all.len().saturating_sub(lines)..].join("\n"))
    }

    fn refuse_port_clash(&self, manifest: &Manifest) -> Result<(), ProductError> {
        let running = self.inner.running.lock_recover();
        for (name, handle) in running.iter() {
            if *name == manifest.name {
                continue;
            }
            for port in &manifest.service.ports {
                if handle
                    .manifest
                    .service
                    .ports
                    .iter()
                    .any(|other| other.host_port() == port.host_port())
                {
                    return Err(ProductError::Conflict(format!(
                        "the host port {} is already published by the product {name:?}. Give this product another host port.",
                        port.host_port()
                    )));
                }
            }
        }
        Ok(())
    }

    async fn stop(&self, name: &str) {
        let handle = self.inner.running.lock_recover().remove(name);
        if let Some(handle) = handle {
            let _ = handle.stop.send(true);
            let _ = handle.task.await;
        }
    }

    fn spawn(&self, runtime: Runtime, manifest: Manifest) -> Arc<Mutex<Report>> {
        let report = Arc::new(Mutex::new(Report::new(&manifest)));
        let (stop, stopped) = watch::channel(false);
        let dir = self
            .inner
            .root
            .clone()
            .unwrap_or_default()
            .join(&manifest.name);
        let token = manifest
            .holds_token()
            .then(|| server_token(&dir))
            .and_then(|made| {
                made.map_err(|why| update(&report, |r| r.reason = Some(why)))
                    .ok()
            });
        let mail_port = self
            .inner
            .mail_port
            .load(std::sync::atomic::Ordering::Relaxed);
        let reach = token.as_ref().map(|token| Reach {
            token: token.clone(),
            port: self
                .inner
                .server_port
                .load(std::sync::atomic::Ordering::Relaxed),
            mail_port: (manifest.mail.is_some() && mail_port != 0).then_some(mail_port),
        });
        let task = tokio::spawn(supervise(
            runtime,
            manifest.clone(),
            dir,
            report.clone(),
            stopped,
            self.inner.backoff,
            reach,
        ));
        self.inner.running.lock_recover().insert(
            manifest.name.clone(),
            Handle {
                manifest,
                token,
                stop,
                task,
                report: report.clone(),
            },
        );
        report
    }
}

fn write_manifest(dir: &Path, manifest: &Manifest) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    let text = serde_json::to_string_pretty(manifest).map_err(std::io::Error::other)?;
    let temp = dir.join(format!("{MANIFEST_FILE}.tmp"));
    std::fs::write(&temp, text)?;
    std::fs::rename(temp, dir.join(MANIFEST_FILE))
}

pub struct ServiceLog {
    path: PathBuf,
    cap: u64,
    file: Mutex<(std::fs::File, u64)>,
}

pub(crate) fn open_append(path: &Path) -> std::io::Result<std::fs::File> {
    let mut options = std::fs::OpenOptions::new();
    options.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)
}

impl ServiceLog {
    pub fn open(dir: &Path, cap: u64) -> std::io::Result<ServiceLog> {
        let path = dir.join(LOG_FILE);
        let file = open_append(&path)?;
        let size = file.metadata()?.len();
        Ok(ServiceLog {
            path,
            cap,
            file: Mutex::new((file, size)),
        })
    }

    pub fn write(&self, bytes: &[u8]) -> std::io::Result<()> {
        use std::io::Write;
        let mut guard = self.file.lock_recover();
        if guard.1 > 0 && guard.1 + bytes.len() as u64 > self.cap {
            std::fs::rename(&self.path, self.path.with_extension("log.1"))?;
            *guard = (open_append(&self.path)?, 0);
        }
        guard.0.write_all(bytes)?;
        guard.1 += bytes.len() as u64;
        Ok(())
    }
}

pub(crate) fn note_in_log(dir: &Path, line: &str) {
    let written = ServiceLog::open(dir, LOG_CAP_BYTES)
        .and_then(|log| log.write(format!("[whelk] {line}\n").as_bytes()));
    if let Err(e) = written {
        crate::log_warn!(
            "could not write to the product log in {}: {e}",
            dir.display()
        );
    }
}

async fn copy_into(
    mut from: impl tokio::io::AsyncRead + Unpin,
    log: Arc<ServiceLog>,
    redactor: Redactor,
) {
    use tokio::io::AsyncReadExt;
    let mut masking = redactor.stream();
    let mut buffer = vec![0u8; 8192];
    while let Ok(read) = from.read(&mut buffer).await {
        if read == 0 || log.write(&masking.push(&buffer[..read])).is_err() {
            break;
        }
    }
    let _ = log.write(&masking.finish());
}

fn read_end(path: &Path, bytes: u64) -> std::io::Result<String> {
    use std::io::{Read, Seek, SeekFrom};
    let mut file = std::fs::File::open(path)?;
    let length = file.metadata()?.len();
    let from = length.saturating_sub(bytes);
    file.seek(SeekFrom::Start(from))?;
    let mut buffer = Vec::new();
    file.read_to_end(&mut buffer)?;
    let text = String::from_utf8_lossy(&buffer).into_owned();
    Ok(match (from > 0, text.split_once('\n')) {
        (true, Some((_, rest))) => rest.to_string(),
        _ => text,
    })
}

fn update(report: &Mutex<Report>, change: impl FnOnce(&mut Report)) {
    change(&mut report.lock_recover());
}

async fn supervise(
    runtime: Runtime,
    manifest: Manifest,
    dir: PathBuf,
    report: Arc<Mutex<Report>>,
    mut stop: watch::Receiver<bool>,
    backoff: Backoff,
    reach: Option<Reach>,
) {
    let name = manifest.name.clone();
    let mut delay = backoff.first;
    loop {
        if *stop.borrow() {
            break;
        }
        runtime.quietly(runtime.remove_args(&name)).await;
        update(&report, |r| r.state = State::Starting);
        let started = Instant::now();
        match launch(&runtime, &manifest, &dir, reach.as_ref()).await {
            Err(why) => update(&report, |r| r.reason = Some(why)),
            Ok(mut child) => {
                update(&report, |r| {
                    r.state = State::Running;
                    r.starts += 1;
                    r.reason = None;
                });
                crate::log_info!("product {name} started in {:?}", runtime.kind);
                tokio::select! {
                    status = child.wait() => {
                        let success = status.as_ref().is_ok_and(|s| s.success());
                        let status = status.map(|s| s.to_string()).unwrap_or_else(|e| format!("not readable: {e}"));
                        crate::log_warn!("product {name} exited ({status})");
                        update(&report, |r| r.last_exit = Some(status));
                        if success && manifest.service.restart == Restart::OnFailure {
                            break;
                        }
                    }
                    _ = stop.changed() => {
                        runtime.quietly(runtime.stop_args(&name, manifest.service.stop_timeout_secs)).await;
                        let grace = Duration::from_secs(manifest.service.stop_timeout_secs) + STOP_GRACE;
                        if tokio::time::timeout(grace, child.wait()).await.is_err() {
                            let _ = child.kill().await;
                        }
                        break;
                    }
                }
            }
        }
        if started.elapsed() >= backoff.healthy {
            delay = backoff.first;
        }
        update(&report, |r| {
            r.state = State::Waiting;
            if r.reason.is_none() {
                r.reason = Some(format!("restarting in {} ms", delay.as_millis()));
            }
        });
        tokio::select! {
            _ = tokio::time::sleep(delay) => {}
            _ = stop.changed() => break,
        }
        update(&report, |r| r.reason = None);
        delay = (delay * 2).min(backoff.max);
    }
    runtime.quietly(runtime.remove_args(&name)).await;
    runtime.forget_secrets(&manifest).await;
    let _ = std::fs::remove_file(dir.join(ENV_FILE));
    update(&report, |r| {
        r.state = State::Stopped;
        r.reason = None;
    });
}

#[derive(Debug, Clone)]
struct Reach {
    token: String,
    port: u16,
    mail_port: Option<u16>,
}

impl Reach {
    fn ports(&self) -> Vec<u16> {
        std::iter::once(self.port).chain(self.mail_port).collect()
    }
}

fn token_matches(dir: &Path, presented: &str) -> bool {
    std::fs::read_to_string(dir.join(TOKEN_FILE)).is_ok_and(|token| {
        let token = token.trim();
        token.len() == 64 && crate::http::constant_time_eq(token.as_bytes(), presented.as_bytes())
    })
}

fn server_token(dir: &Path) -> Result<String, String> {
    let path = dir.join(TOKEN_FILE);
    if let Ok(token) = std::fs::read_to_string(&path) {
        if token.trim().len() == 64 {
            return Ok(token.trim().to_string());
        }
    }
    let mut bytes = [0u8; 32];
    ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut bytes).map_err(|_| {
        "this host gave no random bytes for the product token. Start the product again.".to_string()
    })?;
    let token: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    std::fs::create_dir_all(dir)
        .map_err(|e| e.to_string())
        .and_then(|_| whelk_core::secret_file::write_private_file(&path, &token))
        .map_err(|e| {
            format!(
                "could not write the product token in {}: {e}. Check that this server's user can write there.",
                dir.display()
            )
        })?;
    Ok(token)
}

fn env_lines(runtime: &Runtime, reach: Option<&Reach>, injection: &Injection) -> String {
    let mut text = String::new();
    if let Some(reach) = reach {
        text.push_str(&format!(
            "WHELK_SERVER_URL={}\nWHELK_SERVER_TOKEN={}\n",
            runtime.server_url(reach.port),
            reach.token
        ));
        if let Some(port) = reach.mail_port {
            text.push_str(&format!(
                "WHELK_SERVER_SMTP_HOST={}\nWHELK_SERVER_SMTP_PORT={port}\n",
                runtime.server_host()
            ));
        }
    }
    if runtime.kind == Kind::AppleContainer {
        for (name, value) in injection.values() {
            text.push_str(&format!("{name}={value}\n"));
        }
    }
    text
}

fn write_env_file(dir: &Path, text: &str) -> Result<Option<PathBuf>, String> {
    let path = dir.join(ENV_FILE);
    if text.is_empty() {
        let _ = std::fs::remove_file(&path);
        return Ok(None);
    }
    whelk_core::secret_file::write_private_file(&path, text).map_err(|e| {
        format!(
            "could not write the product environment in {}: {e}. Check that this server's user can write there.",
            dir.display()
        )
    })?;
    Ok(Some(path))
}

async fn launch(
    runtime: &Runtime,
    manifest: &Manifest,
    dir: &Path,
    reach: Option<&Reach>,
) -> Result<tokio::process::Child, String> {
    let (injection, missing) = Secrets::of(dir).gather(&manifest.service.secrets);
    for name in &missing {
        crate::log_warn!(
            "product {} starts without the secret {name}, which is not set. Set it with `whelk server secret set {} {name}`.",
            manifest.name,
            manifest.name
        );
    }
    let redactor = injection.redactor();
    crate::log::withhold(injection.values().iter().map(|(_, value)| value.clone()));
    let env_file = write_env_file(dir, &env_lines(runtime, reach, &injection))?;
    let handed = runtime.hand_over(manifest, &injection, &redactor).await?;
    let log = Arc::new(ServiceLog::open(dir, LOG_CAP_BYTES).map_err(|e| {
        format!(
            "could not open the product log in {}: {e}. Check that this server's user can write there.",
            dir.display()
        )
    })?);
    let mut child = tokio::process::Command::from(whelk_connectors::child_env::command(&runtime.program))
        .args(runtime.run_args(
            manifest,
            env_file.as_deref(),
            &handed,
            &reach.map(Reach::ports).unwrap_or_default(),
        ))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| {
            let install = match runtime.kind {
                Kind::Podman => "Install podman for this server's user, or set WHELK_SERVER_CONTAINER_RUNTIME to its path.",
                Kind::AppleContainer => "Install Apple container and run `container system start`, or set WHELK_SERVER_CONTAINER_RUNTIME to its path.",
            };
            format!(
                "could not start {}: {e}. {install}",
                runtime.program.display()
            )
        })?;
    if let Some(out) = child.stdout.take() {
        tokio::spawn(copy_into(out, log.clone(), redactor.clone()));
    }
    if let Some(err) = child.stderr.take() {
        tokio::spawn(copy_into(err, log, redactor));
    }
    Ok(child)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DIGEST: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    fn manifest(name: &str) -> Manifest {
        Manifest::parse(&format!(
            r#"{{"name":"{name}","service":{{"image":"ghcr.io/example/app@sha256:{DIGEST}","args":["run"],"user":"10420","env":{{"TMPDIR":"/var/lib/app/tmp"}},"volumes":[{{"name":"state","path":"/var/lib/app"}}],"ports":[{{"name":"web","container":7420}}],"stop_timeout_secs":1}}}}"#
        ))
        .expect("a valid manifest")
    }

    fn facts(os: &str, arch: &str, major: Option<u32>, in_container: bool) -> HostFacts {
        HostFacts {
            os: os.to_string(),
            arch: arch.to_string(),
            macos_major: major,
            in_container,
        }
    }

    #[test]
    fn a_manifest_names_the_service_its_volumes_and_its_ports() {
        let m = manifest("scriptorium");
        assert_eq!(m.service.restart, Restart::Always);
        assert_eq!(m.service.volumes[0].path, "/var/lib/app");
        assert_eq!(m.service.ports[0].host_port(), 7420);
    }

    #[test]
    fn a_manifest_refuses_what_it_does_not_know() {
        let text = format!(
            r#"{{"name":"a","service":{{"image":"x@sha256:{DIGEST}","privileged":true}}}}"#
        );
        assert!(Manifest::parse(&text).is_err());
    }

    #[test]
    fn an_unusable_manifest_says_what_to_change() {
        let refused = |change: fn(&mut Manifest)| {
            let mut m = manifest("app");
            change(&mut m);
            m.validate().expect_err("refused")
        };
        assert!(refused(|m| m.name = "App".into()).contains("product name"));
        assert!(refused(|m| m.name = "-a".into()).contains("product name"));
        assert!(
            refused(|m| m.service.image = "ghcr.io/example/app:latest".into())
                .contains("digest pin")
        );
        assert!(refused(|m| m.service.image = format!("-x@sha256:{DIGEST}")).contains("digest pin"));
        assert!(refused(|m| m.service.user = Some("--privileged".into())).contains("user"));
        assert!(refused(|m| m.service.volumes[0].path = "/".into()).contains("volume path"));
        assert!(refused(|m| m.service.volumes[0].path = "/a/../etc".into()).contains("volume path"));
        assert!(refused(|m| m.service.volumes[0].path = "/a:/b".into()).contains("volume path"));
        assert!(
            refused(|m| m.service.volumes.push(m.service.volumes[0].clone()))
                .contains("volume name")
        );
        assert!(refused(|m| m.service.ports[0].host = Some(80)).contains("1024"));
        assert!(refused(|m| m
            .service
            .env
            .insert("A B".into(), "x".into())
            .map(|_| ())
            .unwrap_or(()))
        .contains("environment"));
        assert!(refused(|m| m.service.stop_timeout_secs = 0).contains("stop_timeout_secs"));
        assert!(refused(|m| {
            let mut other = m.service.ports[0].clone();
            other.name = "other".into();
            m.service.ports.push(other);
        })
        .contains("published twice"));
    }

    #[test]
    fn linux_hosts_products_in_rootless_podman() {
        let decided = decide(&facts("linux", "x86_64", None, false), None);
        assert_eq!(
            decided,
            Availability::Ready(Runtime {
                kind: Kind::Podman,
                program: PathBuf::from("podman")
            })
        );
    }

    #[test]
    fn a_mac_on_apple_silicon_with_macos_26_hosts_products_in_apple_container() {
        let decided = decide(&facts("macos", "aarch64", Some(26), false), None);
        assert!(matches!(
            decided,
            Availability::Ready(Runtime {
                kind: Kind::AppleContainer,
                ..
            })
        ));
    }

    #[test]
    fn an_intel_mac_says_it_can_not_host_products() {
        let Availability::Unavailable(reason) =
            decide(&facts("macos", "x86_64", Some(26), false), None)
        else {
            panic!("an Intel Mac must not host products");
        };
        assert!(reason.contains("Intel"));
    }

    #[test]
    fn a_mac_before_macos_26_says_to_update() {
        let Availability::Unavailable(reason) =
            decide(&facts("macos", "aarch64", Some(15), false), None)
        else {
            panic!("macOS 15 must not host products");
        };
        assert!(reason.contains("macOS 26"));
    }

    #[test]
    fn a_containerized_server_refuses_to_host_products() {
        let Availability::Unavailable(reason) = decide(&facts("linux", "x86_64", None, true), None)
        else {
            panic!("a containerized server must not host products");
        };
        assert!(reason.contains("inside a container"));
    }

    #[test]
    fn the_operator_can_name_the_runtime_program() {
        let decided = decide(
            &facts("linux", "aarch64", None, false),
            Some("/opt/bin/podman".into()),
        );
        assert!(
            matches!(decided, Availability::Ready(Runtime { program, .. }) if program == Path::new("/opt/bin/podman"))
        );
    }

    #[test]
    fn podman_runs_the_service_read_only_with_named_volumes_and_loopback_ports() {
        let runtime = Runtime {
            kind: Kind::Podman,
            program: "podman".into(),
        };
        let args = runtime.run_args(&manifest("scriptorium"), None, &[], &[]);
        let joined = args.join(" ");
        assert!(joined.starts_with(
            "run --rm --name whelk-scriptorium --read-only --init --security-opt no-new-privileges"
        ));
        assert!(joined.contains("--volume whelk-scriptorium-state:/var/lib/app"));
        assert!(joined.contains("--publish 127.0.0.1:7420:7420"));
        assert!(joined.contains("--user 10420"));
        assert!(joined.contains("--env TMPDIR=/var/lib/app/tmp"));
        assert!(joined.ends_with(&format!("ghcr.io/example/app@sha256:{DIGEST} run")));
        assert!(!joined.contains("--privileged"));
        assert!(!joined.contains("--network"));
    }

    #[test]
    fn apple_container_takes_the_same_shape_and_its_own_delete_verb() {
        let runtime = Runtime {
            kind: Kind::AppleContainer,
            program: "container".into(),
        };
        let args = runtime
            .run_args(&manifest("scriptorium"), None, &[], &[])
            .join(" ");
        assert!(args.starts_with(
            "run --rm --name whelk-scriptorium --read-only --init --progress none --user"
        ));
        assert_eq!(
            runtime.remove_args("scriptorium"),
            ["delete", "--force", "whelk-scriptorium"]
        );
        assert_eq!(
            runtime.stop_args("scriptorium", 60),
            ["stop", "--time", "60", "whelk-scriptorium"]
        );
    }

    #[test]
    fn a_product_that_reaches_the_server_gets_a_loopback_path_and_its_env_file() {
        let runtime = Runtime {
            kind: Kind::Podman,
            program: "podman".into(),
        };
        let args = runtime
            .run_args(
                &manifest("brain"),
                Some(Path::new("/p/brain/server.env")),
                &[],
                &[41235],
            )
            .join(" ");
        assert!(args.contains("--network pasta:-T,41235"));
        assert!(!args.contains("--map-host-loopback"));
        assert!(!args.contains("--add-host"));
        assert!(args.contains("--env-file /p/brain/server.env"));
        assert!(!args.contains("WHELK_SERVER_TOKEN"));
        assert_eq!(runtime.server_url(41235), "http://127.0.0.1:41235");
        let apple = Runtime {
            kind: Kind::AppleContainer,
            program: "container".into(),
        };
        let args = apple
            .run_args(
                &manifest("brain"),
                Some(Path::new("/p/brain/server.env")),
                &[],
                &[41235],
            )
            .join(" ");
        assert!(!args.contains("--network"));
        assert!(args.contains("--env-file /p/brain/server.env"));
        assert_eq!(apple.server_url(41235), "http://192.168.64.1:41235");
    }

    #[tokio::test]
    async fn a_product_that_reaches_the_server_holds_a_private_token_the_server_admits() {
        let fake = fake(0);
        fake.products.set_server_port(41235);
        let mut brain = manifest("brain");
        brain.service.reach_server = true;
        brain.service.ports[0].name = "mcp".into();
        fake.products.add(brain).await.unwrap();
        let (port, token) = fake.products.endpoint("brain", "mcp").unwrap();
        let token = token.expect("a token");
        assert_eq!(port, 7420);
        assert_eq!(token.len(), 64);
        assert!(fake.products.admits(&token));
        assert!(!fake.products.admits("not-the-token"));
        let dir = fake.dir.join("products/brain");
        until(|| dir.join("server.env").exists()).await;
        let env = std::fs::read_to_string(dir.join("server.env")).unwrap();
        assert!(env.contains("WHELK_SERVER_URL=http://127.0.0.1:41235"));
        assert!(env.contains(&format!("WHELK_SERVER_TOKEN={token}")));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dir.join("server.token"))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        fake.products.stop_all().await;
        let again = Products::new(
            Some(fake.dir.join("products")),
            Availability::Ready(Runtime {
                kind: Kind::Podman,
                program: fake.dir.join("runtime"),
            }),
            Backoff::default(),
        );
        again.start_all();
        assert_eq!(again.endpoint("brain", "mcp").unwrap().1, Some(token));
        again.stop_all().await;
        assert!(fake.products.endpoint("scriptorium", "web").is_none());
    }

    #[tokio::test]
    async fn a_product_with_mail_gets_the_relay_address_and_its_port_forward() {
        let fake = fake(0);
        fake.products.set_server_port(41235);
        fake.products.set_mail_port(2525);
        let mut app = manifest("app");
        app.mail = Some(Mail { max_message_kb: 8 });
        fake.products.add(app).await.unwrap();
        let dir = fake.dir.join("products/app");
        until(|| dir.join("server.env").exists()).await;
        let env = std::fs::read_to_string(dir.join("server.env")).unwrap();
        assert!(env.contains("WHELK_SERVER_SMTP_HOST=127.0.0.1\nWHELK_SERVER_SMTP_PORT=2525\n"));
        let token = std::fs::read_to_string(dir.join("server.token")).unwrap();
        assert_eq!(
            fake.products.mail_admits("app", token.trim()),
            Some(8 * 1024)
        );
        assert_eq!(fake.products.mail_admits("app", &"0".repeat(64)), None);
        fake.products.stop_all().await;
        let runtime = Runtime {
            kind: Kind::Podman,
            program: "podman".into(),
        };
        let args = runtime.reach_network(&[41235, 2525], true).join(" ");
        assert_eq!(args, "--network pasta:-T,41235,-T,2525");
    }

    #[tokio::test]
    async fn the_push_keys_are_settable_and_only_the_product_token_opens_push() {
        let fake = fake(0);
        let mut app = manifest("app");
        app.push = Some(crate::push_relay::Push {
            apns: None,
            web_push: Some(crate::push_relay::WebPush {
                subject: "mailto:ops@example.com".into(),
            }),
        });
        fake.products.add(app).await.unwrap();
        let states = fake
            .products
            .set_secret("app", crate::push_relay::VAPID_KEY, "a-key")
            .await
            .unwrap();
        assert!(states
            .iter()
            .any(|s| s.name == crate::push_relay::VAPID_KEY && s.set));
        let dir = fake.dir.join("products/app");
        until(|| dir.join("server.env").exists()).await;
        let env = std::fs::read_to_string(dir.join("server.env")).unwrap();
        assert!(!env.contains("a-key"));
        let token = std::fs::read_to_string(dir.join("server.token")).unwrap();
        assert!(fake.products.push_admits("app", token.trim()).is_some());
        assert!(fake.products.push_admits("app", &"0".repeat(64)).is_none());
        assert!(fake.products.mail_admits("app", token.trim()).is_none());
        fake.products.stop_all().await;
    }

    #[tokio::test]
    async fn a_product_without_mail_gets_no_relay_address() {
        let fake = fake(0);
        fake.products.set_server_port(41235);
        fake.products.set_mail_port(2525);
        let mut brain = manifest("brain");
        brain.service.reach_server = true;
        fake.products.add(brain).await.unwrap();
        let dir = fake.dir.join("products/brain");
        until(|| dir.join("server.env").exists()).await;
        let env = std::fs::read_to_string(dir.join("server.env")).unwrap();
        assert!(!env.contains("SMTP"));
        let token = std::fs::read_to_string(dir.join("server.token")).unwrap();
        assert_eq!(fake.products.mail_admits("brain", token.trim()), None);
        fake.products.stop_all().await;
    }

    #[test]
    fn a_mirror_names_its_repos_and_refuses_a_bad_one() {
        let mut m = manifest("app");
        m.mirror = Some(Mirror {
            repos: vec!["main".into(), "workspace".into()],
            allow_rewrite: false,
            max_repo_mb: DEFAULT_MIRROR_MB,
        });
        assert!(m.validate().is_ok());
        assert!(m.holds_token());
        let text = serde_json::to_string(&m).unwrap();
        assert_eq!(Manifest::parse(&text).unwrap(), m);
        let refused = |change: fn(&mut Mirror)| {
            let mut m = m.clone();
            change(m.mirror.as_mut().unwrap());
            m.validate().expect_err("refused")
        };
        assert!(refused(|m| m.repos.clear()).contains("names no repo"));
        assert!(refused(|m| m.repos.push("main".into())).contains("used twice"));
        assert!(refused(|m| m.repos.push("../x".into())).contains("not usable"));
        assert!(refused(|m| m.max_repo_mb = 0).contains("max_repo_mb"));
    }

    #[tokio::test]
    async fn a_mirror_token_opens_the_mirror_and_not_the_inference_routes() {
        let fake = fake(0);
        let mut app = manifest("app");
        app.mirror = Some(Mirror {
            repos: vec!["main".into()],
            allow_rewrite: false,
            max_repo_mb: 5,
        });
        let report = fake.products.add(app).await.unwrap();
        assert_eq!(report.mirror, ["/products/app/git/main.git"]);
        let token = fake
            .products
            .endpoint("app", "web")
            .unwrap()
            .1
            .expect("a token");
        assert!(
            !fake.products.admits(&token),
            "a mirror token does not open /v1"
        );
        let target = fake
            .products
            .mirror("app", "main", &token)
            .expect("admitted");
        assert_eq!(target.root, fake.dir.join("products/app/mirror"));
        assert_eq!(target.lfs, fake.dir.join("products/app/mirror-lfs/main"));
        assert_eq!(target.max_bytes, 5 * 1024 * 1024);
        assert!(!target.allow_rewrite);
        assert!(fake
            .products
            .mirror("app", "main", "not-the-token")
            .is_none());
        assert!(fake.products.mirror("app", "other", &token).is_none());
        assert!(fake.products.mirror("../app", "main", &token).is_none());
        fake.products.stop_all().await;
        let _ = std::fs::remove_dir_all(&fake.dir);
    }

    #[tokio::test]
    async fn a_backup_token_opens_the_product_shelf_and_not_the_inference_routes() {
        let fake = fake(0);
        let text = serde_json::to_string(&manifest("app"))
            .unwrap()
            .replace(r#""name":"app""#, r#""name":"app","backup":{"keep":3}"#);
        let app = Manifest::parse(&text).unwrap();
        assert_eq!(
            app.backup.as_ref().unwrap().max_archive_mb,
            DEFAULT_ARCHIVE_MB
        );
        assert!(app.holds_token());
        for (keep, mb) in [(0, 1), (MAX_KEEP + 1, 1), (1, 0), (1, MAX_ARCHIVE_MB + 1)] {
            let mut bad = app.clone();
            bad.backup = Some(Backup {
                keep,
                max_archive_mb: mb,
            });
            assert!(bad.validate().unwrap_err().contains("backup."));
        }
        fake.products.add(app).await.unwrap();
        let token = fake
            .products
            .endpoint("app", "web")
            .unwrap()
            .1
            .expect("a token");
        assert!(
            !fake.products.admits(&token),
            "a backup token does not open /v1"
        );
        let shelf = fake
            .products
            .backup_admits("app", &token)
            .expect("admitted");
        assert_eq!(shelf.dir, fake.dir.join("products/app/backups"));
        assert_eq!(
            (shelf.keep, shelf.max_bytes),
            (3, DEFAULT_ARCHIVE_MB * 1024 * 1024)
        );
        assert!(fake
            .products
            .backup_admits("app", &"0".repeat(64))
            .is_none());
        assert!(fake.products.backup_admits("../app", &token).is_none());
        assert_eq!(fake.products.backup_shelves(), [shelf]);
        fake.products.stop_all().await;
        let _ = std::fs::remove_dir_all(&fake.dir);
    }

    struct Fake {
        dir: PathBuf,
        products: Products,
    }

    fn fake(exit: i32) -> Fake {
        let dir = std::env::temp_dir().join(format!(
            "whelk-products-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(dir.join("volume")).unwrap();
        let script = dir.join("runtime");
        std::fs::write(
            &script,
            format!(
                "#!/bin/sh\necho \"$1\" >> '{calls}'\nif [ \"$1\" = run ]; then\n  n=$(cat '{count}' 2>/dev/null || echo 0)\n  echo $((n + 1)) > '{count}'\n  echo started $((n + 1))\n  exit {exit}\nfi\n",
                calls = dir.join("calls").display(),
                count = dir.join("volume/count").display(),
            ),
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let products = Products::new(
            Some(dir.join("products")),
            Availability::Ready(Runtime {
                kind: Kind::Podman,
                program: script,
            }),
            Backoff {
                first: Duration::from_millis(10),
                max: Duration::from_millis(40),
                healthy: Duration::from_secs(60),
            },
        );
        Fake { dir, products }
    }

    fn count(dir: &Path) -> u32 {
        std::fs::read_to_string(dir.join("volume/count"))
            .ok()
            .and_then(|t| t.trim().parse().ok())
            .unwrap_or(0)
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

    #[tokio::test]
    async fn a_service_that_exits_is_started_again_and_its_state_is_kept() {
        let fake = fake(3);
        fake.products.add(manifest("app")).await.expect("added");
        until(|| {
            fake.products
                .log_tail("app", 10)
                .is_ok_and(|log| log.contains("started 3"))
        })
        .await;
        let report = &fake.products.reports()[0];
        assert!(report.starts >= 3);
        assert!(report.last_exit.as_deref().unwrap_or("").contains('3'));

        fake.products.remove("app").await.expect("removed");
        let after = count(&fake.dir);
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(
            count(&fake.dir),
            after,
            "a removed product must not start again"
        );
        assert!(!fake.dir.join("products/app/product.json").exists());
        let calls = std::fs::read_to_string(fake.dir.join("calls")).unwrap();
        assert!(calls.lines().last() == Some("rm"));
        let _ = std::fs::remove_dir_all(&fake.dir);
    }

    #[tokio::test]
    async fn an_on_failure_service_that_exits_cleanly_stays_stopped() {
        let fake = fake(0);
        let mut m = manifest("once");
        m.service.restart = Restart::OnFailure;
        fake.products.add(m).await.expect("added");
        until(|| fake.products.reports()[0].state == State::Stopped).await;
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(count(&fake.dir), 1);
        let _ = std::fs::remove_dir_all(&fake.dir);
    }

    #[tokio::test]
    async fn a_saved_product_starts_again_with_the_server() {
        let fake = fake(3);
        fake.products.add(manifest("app")).await.expect("added");
        fake.products.stop_all().await;
        let again = Products::new(
            fake.products.inner.root.clone(),
            fake.products.inner.availability.clone(),
            fake.products.inner.backoff,
        );
        assert_eq!(again.start_all(), 1);
        let before = count(&fake.dir);
        until(|| count(&fake.dir) > before).await;
        again.stop_all().await;
        let _ = std::fs::remove_dir_all(&fake.dir);
    }

    #[tokio::test]
    async fn two_products_can_not_publish_one_host_port() {
        let fake = fake(3);
        fake.products.add(manifest("one")).await.expect("added");
        let refused = fake
            .products
            .add(manifest("two"))
            .await
            .expect_err("refused");
        assert!(matches!(&refused, ProductError::Conflict(why) if why.contains("7420")));
        fake.products.stop_all().await;
        let _ = std::fs::remove_dir_all(&fake.dir);
    }

    #[tokio::test]
    async fn a_manifest_whose_directory_has_another_name_is_not_started() {
        let fake = fake(3);
        let dir = fake.dir.join("products/other");
        write_manifest(&dir, &manifest("app")).unwrap();
        assert_eq!(fake.products.start_all(), 0);
        assert!(fake.products.reports().is_empty());
        let _ = std::fs::remove_dir_all(&fake.dir);
    }

    #[test]
    fn the_log_moves_aside_while_the_service_writes() {
        let dir = std::env::temp_dir().join(format!("whelk-product-log-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let log = ServiceLog::open(&dir, 100).unwrap();
        for _ in 0..3 {
            log.write(&[b'x'; 60]).unwrap();
        }
        assert_eq!(std::fs::metadata(dir.join(LOG_FILE)).unwrap().len(), 60);
        assert_eq!(
            std::fs::metadata(dir.join("service.log.1")).unwrap().len(),
            60
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dir.join(LOG_FILE))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_tail_reads_only_the_end_and_drops_a_cut_line() {
        let dir = std::env::temp_dir().join(format!("whelk-product-tail-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(LOG_FILE);
        std::fs::write(&path, "first line\nsecond\nthird\n").unwrap();
        assert_eq!(read_end(&path, 13).unwrap(), "third\n");
        assert_eq!(
            read_end(&path, 1000).unwrap(),
            "first line\nsecond\nthird\n"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn the_server_stops_every_product_at_once() {
        let fake = fake(3);
        std::fs::write(
            fake.dir.join("runtime"),
            format!(
                "#!/bin/sh\ncase \"$1\" in\n  run) echo $$ > '{pids}'-\"$4\"; exec sleep 30;;\n  stop) sleep 2; kill $(cat '{pids}'-\"$4\");;\nesac\n",
                pids = fake.dir.join("pid").display(),
            ),
        )
        .unwrap();
        fake.products.add(manifest("one")).await.expect("added");
        let mut two = manifest("two");
        two.service.ports[0].host = Some(7421);
        fake.products.add(two).await.expect("added");
        until(|| {
            fake.dir.join("pid-whelk-one").exists() && fake.dir.join("pid-whelk-two").exists()
        })
        .await;
        let started = Instant::now();
        fake.products.stop_all().await;
        assert!(
            started.elapsed() < Duration::from_millis(3500),
            "two stops of two seconds each took {:?}",
            started.elapsed()
        );
        assert!(fake.products.reports().is_empty());
        let _ = std::fs::remove_dir_all(&fake.dir);
    }

    fn secret_runtime(fake: &Fake) {
        std::fs::write(
            fake.dir.join("runtime"),
            format!(
                "#!/bin/sh\ncd '{dir}'\nprintf '%s\\n' \"$*\" >> calls\ncase \"$1\" in\n  secret) [ \"$2\" = create ] && cat > \"given-$3\";;\n  run) for f in given-*; do [ -f \"$f\" ] && echo \"leak $(cat \"$f\") end\"; done; [ -f '{dir}/products/app/server.env' ] && cp -p '{dir}/products/app/server.env' envseen && cat '{dir}/products/app/server.env' >&2; exit 0;;\nesac\nexit 0\n",
                dir = fake.dir.display(),
            ),
        )
        .unwrap();
    }

    fn secret_manifest() -> Manifest {
        let mut m = manifest("app");
        m.service.restart = Restart::OnFailure;
        m.service.secrets = vec!["DB_PASSWORD".into(), "API_KEY".into()];
        m
    }

    #[test]
    fn a_secret_name_must_be_declared_once_and_not_shadow_the_environment() {
        let refused = |names: &[&str]| {
            let mut m = manifest("app");
            m.service.secrets = names.iter().map(|n| n.to_string()).collect();
            m.validate()
        };
        assert!(refused(&["DB_PASSWORD"]).is_ok());
        assert!(refused(&["A", "A"]).unwrap_err().contains("secret name"));
        assert!(refused(&["TMPDIR"]).unwrap_err().contains("secret name"));
        assert!(refused(&["WHELK_SERVER_TOKEN"])
            .unwrap_err()
            .contains("secret name"));
        assert!(refused(&["../x"]).unwrap_err().contains("secret name"));
    }

    #[test]
    fn podman_takes_a_secret_by_name_and_never_by_value() {
        let runtime = Runtime {
            kind: Kind::Podman,
            program: "podman".into(),
        };
        let args = runtime
            .run_args(&secret_manifest(), None, &["DB_PASSWORD".into()], &[])
            .join(" ");
        assert!(args.contains("--secret whelk-app-DB_PASSWORD,type=env,target=DB_PASSWORD"));
        assert!(!args.contains("API_KEY"));
        assert_eq!(
            runtime.secret_create_args("app", "DB_PASSWORD"),
            ["secret", "create", "whelk-app-DB_PASSWORD", "-"]
        );
    }

    #[tokio::test]
    async fn podman_gets_only_declared_secrets_on_stdin_and_the_log_masks_them() {
        let fake = fake(0);
        secret_runtime(&fake);
        let dir = fake.dir.join("products/app");
        Secrets::of(&dir).set("DB_PASSWORD", "pw-4f9c2a71").unwrap();
        Secrets::of(&dir)
            .set("UNDECLARED", "undeclared-8e1b")
            .unwrap();
        fake.products.add(secret_manifest()).await.unwrap();
        until(|| fake.products.reports()[0].state == State::Stopped).await;
        let given = std::fs::read_to_string(fake.dir.join("given-whelk-app-DB_PASSWORD")).unwrap();
        assert_eq!(given, "pw-4f9c2a71");
        assert!(!fake.dir.join("given-whelk-app-UNDECLARED").exists());
        assert!(!fake.dir.join("given-whelk-app-API_KEY").exists());
        let calls = std::fs::read_to_string(fake.dir.join("calls")).unwrap();
        assert!(!calls.contains("pw-4f9c2a71"), "{calls}");
        assert!(calls.contains("--secret whelk-app-DB_PASSWORD,type=env,target=DB_PASSWORD"));
        assert!(!calls.contains("target=API_KEY"));
        assert!(calls
            .lines()
            .last()
            .unwrap()
            .starts_with("secret rm whelk-app-"));
        until(|| {
            fake.products
                .log_tail("app", 10)
                .is_ok_and(|l| l.contains("leak"))
        })
        .await;
        let log = fake.products.log_tail("app", 10).unwrap();
        assert!(log.contains("leak *** end"), "{log}");
        assert!(!log.contains("pw-4f9c2a71"));
        let report = serde_json::to_string(&fake.products.report()).unwrap();
        assert!(
            report.contains(r#"{"name":"DB_PASSWORD","set":true}"#),
            "{report}"
        );
        assert!(
            report.contains(r#"{"name":"API_KEY","set":false}"#),
            "{report}"
        );
        assert!(!report.contains("pw-4f9c2a71"));
        let _ = std::fs::remove_dir_all(&fake.dir);
    }

    #[tokio::test]
    async fn apple_container_reads_declared_secrets_from_a_private_env_file() {
        let fake = fake(0);
        secret_runtime(&fake);
        let products = Products::new(
            Some(fake.dir.join("products")),
            Availability::Ready(Runtime {
                kind: Kind::AppleContainer,
                program: fake.dir.join("runtime"),
            }),
            Backoff::default(),
        );
        let dir = fake.dir.join("products/app");
        Secrets::of(&dir).set("API_KEY", "key-77d1e0").unwrap();
        Secrets::of(&dir)
            .set("UNDECLARED", "undeclared-8e1b")
            .unwrap();
        products.add(secret_manifest()).await.unwrap();
        until(|| products.reports()[0].state == State::Stopped).await;
        let seen = fake.dir.join("envseen");
        let env = std::fs::read_to_string(&seen).unwrap();
        assert_eq!(env, "API_KEY=key-77d1e0\n");
        assert!(
            !dir.join(ENV_FILE).exists(),
            "a stopped service leaves no value in server.env"
        );
        products.remove_secret("app", "API_KEY").await.unwrap();
        assert!(
            !dir.join(ENV_FILE).exists(),
            "a secret rm on a stopped product writes no server.env"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&seen).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        let calls = std::fs::read_to_string(fake.dir.join("calls")).unwrap();
        assert!(calls.contains(&format!("--env-file {}", dir.join(ENV_FILE).display())));
        assert!(!calls.contains("key-77d1e0"));
        assert!(
            !calls.contains("secret "),
            "Apple container has no secret verb: {calls}"
        );
        until(|| {
            products
                .log_tail("app", 10)
                .is_ok_and(|l| l.contains("API_KEY"))
        })
        .await;
        let log = products.log_tail("app", 10).unwrap();
        assert!(log.contains("API_KEY=***"), "{log}");
        let _ = std::fs::remove_dir_all(&fake.dir);
    }

    #[tokio::test]
    async fn setting_a_secret_needs_a_declared_name_and_starts_the_service_again() {
        let fake = fake(0);
        secret_runtime(&fake);
        fake.products.add(secret_manifest()).await.unwrap();
        until(|| fake.products.reports()[0].state == State::Stopped).await;
        let refused = fake
            .products
            .set_secret("app", "UNDECLARED", "x")
            .await
            .unwrap_err();
        assert!(matches!(&refused, ProductError::Invalid(why) if why.contains("does not declare")));
        let missing = fake
            .products
            .set_secret("nope", "DB_PASSWORD", "x")
            .await
            .unwrap_err();
        assert!(matches!(missing, ProductError::NotFound(_)));
        let bad = fake
            .products
            .set_secret("app", "DB_PASSWORD", "two\nlines")
            .await
            .unwrap_err();
        assert!(matches!(&bad, ProductError::Invalid(why) if !why.contains("two")));
        let states = fake
            .products
            .set_secret("app", "DB_PASSWORD", "pw-4f9c2a71")
            .await
            .unwrap();
        assert!(states.contains(&SecretState {
            name: "DB_PASSWORD".into(),
            set: true
        }));
        until(|| fake.dir.join("given-whelk-app-DB_PASSWORD").exists()).await;
        until(|| fake.products.reports()[0].state == State::Stopped).await;
        let states = fake
            .products
            .remove_secret("app", "DB_PASSWORD")
            .await
            .unwrap();
        assert!(states.contains(&SecretState {
            name: "DB_PASSWORD".into(),
            set: false
        }));
        assert!(matches!(
            fake.products.remove_secret("app", "DB_PASSWORD").await,
            Err(ProductError::NotFound(_))
        ));
        fake.products.stop_all().await;
        let _ = std::fs::remove_dir_all(&fake.dir);
    }

    #[tokio::test]
    async fn an_unavailable_runtime_refuses_with_its_reason() {
        let products = Products::new(
            Some(std::env::temp_dir()),
            Availability::Unavailable("this Mac has an Intel processor.".into()),
            Backoff::default(),
        );
        let refused = products.add(manifest("app")).await.expect_err("refused");
        assert!(matches!(&refused, ProductError::Unavailable(why) if why.contains("Intel")));
        assert_eq!(products.report()["runtime"]["available"], false);
    }
}
