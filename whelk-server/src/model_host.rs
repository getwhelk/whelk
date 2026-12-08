use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Serialize;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::config::ModelHostConfig;
use crate::engine::{self, Choice};
use crate::lock::LockRecover;
use crate::model_store::Pulls;
use crate::upstream::{Exposure, Upstream, UpstreamRegistry};

const RESTART_BACKOFF: Duration = Duration::from_secs(3);
const MODEL_WAIT: Duration = Duration::from_secs(10);
const HEALTH_INTERVAL: Duration = Duration::from_secs(1);
const HEALTH_TIMEOUT: Duration = Duration::from_secs(2);
const MAX_PROBE_BYTES: u64 = 64 * 1024;

pub fn upstream(config: &ModelHostConfig) -> Option<Upstream> {
    if !config.enabled {
        return None;
    }
    Some(Upstream {
        name: config.name.clone(),
        base_url: format!("http://127.0.0.1:{}/v1", config.port),
        exposure: Exposure::Local,
        api_key: None,
    })
}

pub fn register(config: &ModelHostConfig, upstreams: &mut UpstreamRegistry) -> bool {
    let Some(up) = upstream(config) else {
        return false;
    };
    if up
        .name
        .eq_ignore_ascii_case(crate::route_table::VIRTUAL_PREFIX)
    {
        crate::log_warn!(
            "the model host name {:?} is reserved for the per-task virtual models, so it is not registered. Set WHELK_MODEL_HOST_NAME to another name.",
            up.name
        );
        return false;
    }
    if upstreams
        .iter()
        .any(|existing| existing.name.eq_ignore_ascii_case(&up.name))
    {
        crate::log_warn!(
            "an upstream named {:?} is already configured, so the model host is not registered. Set WHELK_MODEL_HOST_NAME to a free name.",
            up.name
        );
        return false;
    }
    crate::log_info!(
        "model host registered as upstream {:?} at {}. Whelk Server picks its engine and supervises it.",
        up.name,
        up.base_url
    );
    upstreams.push(up);
    true
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HostReport {
    pub state: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub engine: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub program: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

impl Default for HostReport {
    fn default() -> Self {
        HostReport {
            state: "off",
            model: None,
            engine: None,
            program: None,
            reason: None,
        }
    }
}

impl HostReport {
    pub fn gap(&self) -> Option<String> {
        if self.state == "refused" {
            self.reason.clone()
        } else {
            None
        }
    }
}

#[derive(Clone, Default)]
pub struct HostStatus(Arc<Mutex<HostReport>>);

impl HostStatus {
    pub fn report(&self) -> HostReport {
        self.0.lock_recover().clone()
    }

    fn set(&self, report: HostReport) -> bool {
        let mut current = self.0.lock_recover();
        let changed = *current != report;
        *current = report;
        changed
    }
}

#[derive(Debug, PartialEq, Eq)]
struct Launch {
    engine: String,
    command: Vec<String>,
    health: &'static str,
    model: Option<String>,
    model_dir: Option<PathBuf>,
    hf_cache: Option<PathBuf>,
}

impl Launch {
    fn report(&self, state: &'static str) -> HostReport {
        HostReport {
            state,
            model: self.model.clone(),
            engine: Some(self.engine.clone()),
            program: self.command.first().cloned(),
            reason: None,
        }
    }
}

pub async fn supervise(config: ModelHostConfig, pulls: Pulls, status: HostStatus) {
    if !config.enabled {
        return;
    }
    let mut pull_asked = false;
    loop {
        match plan(&config, &pulls, &status, &mut pull_asked) {
            Some(launch) => {
                run_once(&config, &launch, &status).await;
                tokio::time::sleep(RESTART_BACKOFF).await;
            }
            None => {
                tokio::select! {
                    () = tokio::time::sleep(MODEL_WAIT) => {}
                    () = pulls.a_pull_ends() => {}
                }
            }
        }
    }
}

fn plan(
    config: &ModelHostConfig,
    pulls: &Pulls,
    status: &HostStatus,
    pull_asked: &mut bool,
) -> Option<Launch> {
    if let Some(reason) = &config.refused {
        log_report(
            status,
            HostReport {
                state: "refused",
                reason: Some(reason.clone()),
                ..HostReport::default()
            },
        );
        return None;
    }
    if let Some(path) = config.local_gguf.clone() {
        if !path.is_file() {
            log_report(
                status,
                HostReport {
                    state: "refused",
                    reason: Some(format!(
                        "WHELK_MODEL_GGUF points at {}, which is not a file. Point it at a GGUF model on disk, then restart Whelk Server.",
                        path.display()
                    )),
                    ..HostReport::default()
                },
            );
            return None;
        }
        let alias = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or("model")
            .to_string();
        return match engine::bundled_file(&config.bundled, &path, &alias, config.port) {
            Choice::Specific { engine, command } => Some(Launch {
                engine: engine.id.to_string(),
                command,
                health: engine.health,
                model: Some(alias),
                model_dir: path.parent().map(std::path::Path::to_path_buf),
                hf_cache: None,
            }),
            other => {
                let reason = match other {
                    Choice::Refused(why) => why,
                    _ => "The carried engine cannot serve a local GGUF.".to_string(),
                };
                log_report(
                    status,
                    HostReport {
                        state: "refused",
                        model: Some(alias),
                        reason: Some(reason),
                        ..HostReport::default()
                    },
                );
                None
            }
        };
    }
    let root = &pulls.config.root;
    let manifest = match config.model.as_deref() {
        None => None,
        Some(repo) => match crate::model_store::copy_of(root, repo, &config.revision) {
            Some(manifest) => Some(manifest),
            None => {
                await_model(
                    repo,
                    &config.revision,
                    config.quant.as_deref(),
                    pulls,
                    status,
                    pull_asked,
                );
                return None;
            }
        },
    };
    let model_dir = manifest
        .as_ref()
        .map(|m| crate::model_store::model_dir(root, &m.repo, &m.commit));
    let model = manifest.as_ref().map(|m| m.repo.clone());
    let hf_cache = match manifest.as_ref() {
        None => None,
        Some(m) => match crate::model_store::hf_cache_view(root, m) {
            Ok(path) => Some(path),
            Err(e) => {
                log_report(
                    status,
                    HostReport {
                        state: "refused",
                        model,
                        reason: Some(format!(
                            "Whelk Server could not write the engine's view of the model under {}: {e}. Check that the store is writable, then restart Whelk Server.",
                            root.display()
                        )),
                        ..HostReport::default()
                    },
                );
                return None;
            }
        },
    };
    let choice = engine::choose(
        &config.engines,
        &config.command,
        &config.bundled,
        manifest.as_ref().zip(model_dir.as_deref()),
        config.port,
    );
    let mut launch = match choice {
        Choice::Specific { engine, command } => Launch {
            engine: engine.id.to_string(),
            command,
            health: engine.health,
            model,
            model_dir,
            hf_cache,
        },
        Choice::General { command } => Launch {
            engine: engine::GENERAL.to_string(),
            command,
            health: engine::GENERAL_HEALTH,
            model,
            model_dir,
            hf_cache,
        },
        Choice::Refused(reason) => {
            log_report(
                status,
                HostReport {
                    state: "refused",
                    model,
                    reason: Some(reason),
                    ..HostReport::default()
                },
            );
            return None;
        }
    };
    if config.embedding {
        launch.command.extend([
            "--embedding".to_string(),
            "--pooling".to_string(),
            "mean".to_string(),
        ]);
    }
    Some(launch)
}

fn await_model(
    repo: &str,
    revision: &str,
    quant: Option<&str>,
    pulls: &Pulls,
    status: &HostStatus,
    pull_asked: &mut bool,
) {
    let waiting = |state: &'static str, reason: String| HostReport {
        state,
        model: Some(repo.to_string()),
        reason: Some(reason),
        ..HostReport::default()
    };
    if !*pull_asked {
        *pull_asked = true;
        let report = match pulls.start(repo, revision, quant) {
            Ok(_) => waiting(
                "pulling",
                format!(
                    "No copy of `{repo}` at `{revision}` is pulled, so Whelk Server pulls and verifies it now, then serves it. Watch it with `whelk server model`."
                ),
            ),
            Err(why) => waiting("refused", why),
        };
        log_report(status, report);
        return;
    }
    let Some(pull) = pulls
        .statuses()
        .into_iter()
        .find(|pull| pull.repo.eq_ignore_ascii_case(repo))
    else {
        return;
    };
    match pull.state {
        "failed" => log_report(
            status,
            waiting(
                "refused",
                format!(
                    "the pull of `{repo}` failed: {}. Fix the cause, then restart Whelk Server to pull it again.",
                    pull.error.unwrap_or_default()
                ),
            ),
        ),
        "running" if pull.bytes_total > 0 => log_report(
            status,
            waiting("pulling", pulling_sentence(repo, pull.bytes_total)),
        ),
        _ => {}
    }
}

fn pulling_sentence(repo: &str, total: u64) -> String {
    format!(
        "Whelk Server pulls `{repo}` ({}), checks every file against its published hash, then serves it. Watch it with `whelk server model`.",
        crate::model_store::gigabytes(total)
    )
}

fn log_report(status: &HostStatus, report: HostReport) {
    let line = report.reason.clone().unwrap_or_default();
    let refused = report.state == "refused";
    if !status.set(report) {
        return;
    }
    if refused {
        crate::log_error!("the model host does not start: {line}");
    } else {
        crate::log_info!("{line}");
    }
}

async fn run_once(config: &ModelHostConfig, launch: &Launch, status: &HostStatus) {
    let program = launch.command[0].clone();
    let mut command = tokio::process::Command::from(whelk_connectors::child_env::command(&program));
    command.args(&launch.command[1..]);
    command.env("WHELK_MODEL_HOST_PORT", config.port.to_string());
    if let Some(dir) = &launch.model_dir {
        command.env("WHELK_MODEL_PATH", dir);
    }
    if let Some(cache) = &launch.hf_cache {
        command.env("HF_HUB_CACHE", cache);
        command.env("HF_HUB_OFFLINE", "1");
    }
    command.kill_on_drop(true);

    let serving = launch
        .model
        .as_deref()
        .map(|repo| format!("`{repo}`"))
        .unwrap_or_else(|| "its configured model".to_string());
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(e) => {
            let mut report = launch.report("refused");
            report.reason = Some(format!(
                "the {} engine {program:?} could not start: {e}. Check that the path is right and the file is executable. Whelk Server tries again in {}s.",
                launch.engine,
                RESTART_BACKOFF.as_secs()
            ));
            log_report(status, report);
            return;
        }
    };
    status.set(launch.report("starting"));
    crate::log_info!(
        "the model host serves {serving} with the {} engine ({program:?}) as upstream {:?} on port {}.",
        launch.engine,
        config.name,
        config.port
    );
    let exit = tokio::select! {
        exit = child.wait() => exit,
        () = wait_ready(config.port, launch.health) => {
            status.set(launch.report("ready"));
            crate::log_info!(
                "the {} engine answers on port {}, so {serving} is ready for a first answer.",
                launch.engine,
                config.port
            );
            child.wait().await
        }
    };
    status.set(launch.report("exited"));
    match exit {
        Ok(code) => crate::log_warn!(
            "the {} engine {program:?} exited ({code}). Restarting in {}s.",
            launch.engine,
            RESTART_BACKOFF.as_secs()
        ),
        Err(e) => crate::log_error!(
            "the {} engine {program:?} could not be waited on: {e}. Restarting in {}s.",
            launch.engine,
            RESTART_BACKOFF.as_secs()
        ),
    }
}

async fn wait_ready(port: u16, path: &str) {
    while !answers(port, path).await {
        tokio::time::sleep(HEALTH_INTERVAL).await;
    }
}

async fn answers(port: u16, path: &str) -> bool {
    tokio::time::timeout(HEALTH_TIMEOUT, probe(port, path))
        .await
        .unwrap_or(false)
}

async fn probe(port: u16, path: &str) -> bool {
    let Ok(mut stream) = tokio::net::TcpStream::connect((Ipv4Addr::LOCALHOST, port)).await else {
        return false;
    };
    let request =
        format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n");
    if stream.write_all(request.as_bytes()).await.is_err() {
        return false;
    }
    let mut response = Vec::new();
    if (&mut stream)
        .take(MAX_PROBE_BYTES)
        .read_to_end(&mut response)
        .await
        .is_err()
    {
        return false;
    }
    ready_answer(&String::from_utf8_lossy(&response))
}

fn status_code(response: &str) -> Option<u16> {
    response
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse::<u16>().ok())
}

fn ready_answer(response: &str) -> bool {
    let code = status_code(response);
    let body = response.split_once("\r\n\r\n").map_or("", |(_, body)| body);
    match code {
        Some(401 | 403) => true,
        Some(200..=299) => body.contains("\"id\""),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model_store::{Manifest, ModelFile, StoreConfig};
    use std::collections::BTreeMap;

    fn config(enabled: bool, name: &str, port: u16) -> ModelHostConfig {
        ModelHostConfig {
            enabled,
            name: name.to_string(),
            command: if enabled {
                vec!["a-server".to_string()]
            } else {
                Vec::new()
            },
            port,
            model: None,
            revision: "main".to_string(),
            quant: None,
            local_gguf: None,
            refused: None,
            engines: Vec::new(),
            bundled: engine::Bundled::Unknown,
            embedding: false,
        }
    }

    fn upstream_named(name: &str, url: &str) -> Upstream {
        Upstream {
            name: name.to_string(),
            base_url: url.to_string(),
            exposure: Exposure::Local,
            api_key: None,
        }
    }

    fn store(tag: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "whelk-model-host-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&root).unwrap();
        root
    }

    fn pulled(root: &std::path::Path, repo: &str, files: &[&str]) -> PathBuf {
        let commit = "b".repeat(40);
        let dir = crate::model_store::model_dir(root, repo, &commit);
        std::fs::create_dir_all(&dir).unwrap();
        let manifest = Manifest {
            repo: repo.to_string(),
            commit,
            license: None,
            files: files
                .iter()
                .map(|path| ModelFile {
                    path: path.to_string(),
                    size: 1,
                    sha256: None,
                    git_sha1: None,
                })
                .collect(),
            pulled_at: 1,
        };
        std::fs::write(
            dir.join("whelk-manifest.json"),
            serde_json::to_vec(&manifest).unwrap(),
        )
        .unwrap();
        dir
    }

    fn pulls_at(root: PathBuf) -> Pulls {
        Pulls::new(StoreConfig {
            root,
            endpoint: "http://127.0.0.1:9".to_string(),
            budget_bytes: None,
        })
    }

    fn ds4_installed() -> Vec<engine::Installed> {
        vec![engine::Installed {
            spec: &engine::KNOWN[0],
            binary: PathBuf::from("/opt/ds4-server"),
            args: vec!["--model".to_string(), "{model}".to_string()],
        }]
    }

    #[test]
    fn register_appends_a_local_upstream_when_the_name_is_free() {
        let mut reg = UpstreamRegistry::of(Vec::new());
        assert!(register(&config(true, "builtin", 8091), &mut reg));
        let up = reg.by_name("builtin").expect("registered");
        assert_eq!(up.base_url, "http://127.0.0.1:8091/v1");
        assert_eq!(up.exposure, Exposure::Local);
        assert!(up.api_key.is_none());
    }

    #[test]
    fn register_does_not_overwrite_an_operator_upstream_of_the_same_name() {
        let mut reg =
            UpstreamRegistry::of(vec![upstream_named("builtin", "http://elsewhere:9/v1")]);
        assert!(
            !register(&config(true, "builtin", 8091), &mut reg),
            "a refused registration reports false, so the host is not supervised either"
        );
        assert_eq!(
            reg.by_name("builtin").unwrap().base_url,
            "http://elsewhere:9/v1",
            "the operator's upstream stands; the built-in does not clobber it"
        );
    }

    #[test]
    fn register_treats_a_name_collision_case_insensitively() {
        let mut reg =
            UpstreamRegistry::of(vec![upstream_named("Builtin", "http://elsewhere:9/v1")]);
        assert!(
            !register(&config(true, "builtin", 8091), &mut reg),
            "a case-only difference is still the same upstream name, and the reserved-name check is already case-insensitive"
        );
    }

    #[test]
    fn register_refuses_the_reserved_virtual_name() {
        let mut reg = UpstreamRegistry::of(Vec::new());
        assert!(!register(
            &config(true, crate::route_table::VIRTUAL_PREFIX, 8091),
            &mut reg,
        ));
        assert!(reg.by_name(crate::route_table::VIRTUAL_PREFIX).is_none());
    }

    #[test]
    fn a_disabled_config_registers_nothing() {
        let mut reg = UpstreamRegistry::of(Vec::new());
        assert!(!register(&config(false, "builtin", 8091), &mut reg));
        assert!(reg.is_empty());
    }

    #[test]
    fn the_builtin_is_appended_so_it_is_never_the_default_bare_model_target() {
        let mut reg =
            UpstreamRegistry::of(vec![upstream_named("lmstudio", "http://127.0.0.1:1234/v1")]);
        assert!(register(&config(true, "builtin", 8091), &mut reg));
        let (up, _) = reg
            .resolve("some-unlisted-model", &BTreeMap::new())
            .expect("resolves to an upstream");
        assert_eq!(
            up.name, "lmstudio",
            "a bare unmatched model must resolve to the operator's own first upstream, not the built-in"
        );
    }

    #[tokio::test]
    async fn supervise_returns_at_once_when_disabled() {
        tokio::time::timeout(
            Duration::from_secs(1),
            supervise(
                config(false, "builtin", 8091),
                pulls_at(store("disabled")),
                HostStatus::default(),
            ),
        )
        .await
        .expect("a disabled model host returns without looping");
    }

    #[test]
    fn a_pulled_model_made_for_ds4_launches_ds4_with_the_model_path() {
        let root = store("ds4");
        let dir = pulled(&root, "org/GLM-5.3-ds4-GGUF", &["glm.gguf"]);
        let mut host = config(false, "builtin", 8091);
        host.enabled = true;
        host.model = Some("org/GLM-5.3-ds4-GGUF".to_string());
        host.engines = ds4_installed();
        let status = HostStatus::default();
        let launch = plan(&host, &pulls_at(root), &status, &mut false).expect("ds4 serves it");
        assert_eq!(launch.engine, "ds4");
        assert_eq!(
            launch.command,
            vec![
                "/opt/ds4-server".to_string(),
                "--model".to_string(),
                dir.join("glm.gguf").display().to_string(),
            ]
        );
        assert_eq!(launch.model_dir, Some(dir));
    }

    #[test]
    fn the_engine_sees_only_the_served_model_through_a_cache_view_of_the_store() {
        let root = store("view");
        let dir = pulled(&root, "org/Qwen-MLX", &["config.json"]);
        pulled(&root, "org/Other-MLX", &["config.json"]);
        let mut host = config(true, "builtin", 8091);
        host.model = Some("org/Qwen-MLX".to_string());
        let launch = plan(
            &host,
            &pulls_at(root.clone()),
            &HostStatus::default(),
            &mut false,
        )
        .expect("the general engine serves it");
        let cache = launch.hf_cache.expect("a view for the engine");
        let repos: Vec<_> = std::fs::read_dir(&cache)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        assert_eq!(repos, vec!["models--org--Qwen-MLX"]);
        let repo = cache.join("models--org--Qwen-MLX");
        let commit = "b".repeat(40);
        assert_eq!(
            std::fs::read_to_string(repo.join("refs/main")).unwrap(),
            commit
        );
        assert_eq!(
            std::fs::canonicalize(repo.join("snapshots").join(&commit)).unwrap(),
            std::fs::canonicalize(&dir).unwrap()
        );
        assert_eq!(
            crate::model_store::list(&root).len(),
            2,
            "the view is not read as a pulled model"
        );
    }

    #[test]
    fn a_model_ds4_cannot_read_launches_the_general_engine() {
        let root = store("general");
        pulled(&root, "org/Qwen3-8B-GGUF", &["q.gguf"]);
        let mut host = config(true, "builtin", 8091);
        host.model = Some("org/Qwen3-8B-GGUF".to_string());
        host.engines = ds4_installed();
        let launch = plan(&host, &pulls_at(root), &HostStatus::default(), &mut false)
            .expect("the general engine serves it");
        assert_eq!(launch.engine, "general");
        assert_eq!(launch.command, vec!["a-server".to_string()]);
    }

    #[test]
    fn a_pulled_gguf_with_no_engine_set_launches_the_carried_llama_server() {
        let root = store("carried");
        let dir = pulled(&root, "org/Qwen3-8B-GGUF", &["q.gguf"]);
        let mut host = config(true, "builtin", 8091);
        host.command = Vec::new();
        host.model = Some("org/Qwen3-8B-GGUF".to_string());
        host.bundled =
            engine::Bundled::Present(PathBuf::from("/opt/whelk/whelk-llama/llama-server"));
        let launch = plan(&host, &pulls_at(root), &HostStatus::default(), &mut false)
            .expect("the carried engine serves it");
        assert_eq!(launch.engine, "llama");
        assert_eq!(launch.command[0], "/opt/whelk/whelk-llama/llama-server");
        assert_eq!(launch.command[2], dir.join("q.gguf").display().to_string());
        assert_eq!(launch.health, "/v1/models");
    }

    #[test]
    fn no_engine_for_the_model_is_refused_and_reported() {
        let root = store("refused");
        pulled(&root, "org/Qwen3-8B-GGUF", &["q.gguf"]);
        let mut host = config(false, "builtin", 8091);
        host.enabled = true;
        host.model = Some("org/Qwen3-8B-GGUF".to_string());
        host.engines = ds4_installed();
        let status = HostStatus::default();
        assert!(plan(&host, &pulls_at(root), &status, &mut false).is_none());
        let report = status.report();
        assert_eq!(report.state, "refused");
        assert!(report.reason.unwrap().contains("WHELK_MODEL_HOST_COMMAND"));
    }

    #[test]
    fn a_certified_pick_with_no_model_for_the_tier_is_refused_and_pulls_nothing() {
        let mut host = config(true, "builtin", 8091);
        host.refused = Some("no model is certified for the tier".to_string());
        let status = HostStatus::default();
        let pulls = pulls_at(store("refused"));
        let mut asked = false;
        assert!(plan(&host, &pulls, &status, &mut asked).is_none());
        assert!(!asked);
        assert!(pulls.statuses().is_empty());
        let report = status.report();
        assert_eq!(report.state, "refused");
        assert_eq!(
            report.reason.as_deref(),
            Some("no model is certified for the tier")
        );
    }

    #[tokio::test]
    async fn a_pinned_revision_ignores_a_copy_at_another_commit_and_pulls_the_pin() {
        let root = store("pinned");
        pulled(&root, "org/Qwen-MLX", &["config.json"]);
        let pin = "a".repeat(40);
        let mut host = config(true, "builtin", 8091);
        host.model = Some("org/Qwen-MLX".to_string());
        host.revision = pin.clone();
        let pulls = pulls_at(root.clone());
        let status = HostStatus::default();
        let mut asked = false;
        assert!(plan(&host, &pulls, &status, &mut asked).is_none());
        let started = pulls.statuses();
        assert_eq!(started.len(), 1);
        assert_eq!(started[0].revision, pin);

        host.revision = "b".repeat(40);
        let launch =
            plan(&host, &pulls_at(root), &status, &mut false).expect("the pinned copy serves");
        assert_eq!(launch.model.as_deref(), Some("org/Qwen-MLX"));
    }

    #[tokio::test]
    async fn the_engine_runs_offline_so_a_request_cannot_make_it_download_a_model() {
        let out = store("offline").join("env");
        let launch = Launch {
            engine: engine::GENERAL.to_string(),
            command: vec![
                "/bin/sh".to_string(),
                "-c".to_string(),
                format!(
                    "printf '%s %s' \"$HF_HUB_OFFLINE\" \"$HF_HUB_CACHE\" > '{}'",
                    out.display()
                ),
            ],
            health: engine::GENERAL_HEALTH,
            model: Some("org/Qwen-MLX".to_string()),
            model_dir: Some(PathBuf::from("/store/org--Qwen-MLX/c")),
            hf_cache: Some(PathBuf::from("/store/.hf-cache")),
        };
        let port = {
            let listener = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
            listener.local_addr().unwrap().port()
        };
        run_once(
            &config(true, "builtin", port),
            &launch,
            &HostStatus::default(),
        )
        .await;
        assert_eq!(std::fs::read_to_string(out).unwrap(), "1 /store/.hf-cache");
    }

    #[tokio::test]
    async fn the_host_wakes_when_a_pull_ends_rather_than_at_its_next_poll() {
        let pulls = pulls_at(store("wake"));
        pulls.start("org/Never-Served", "main", None).unwrap();
        tokio::time::timeout(Duration::from_secs(5), pulls.a_pull_ends())
            .await
            .expect("the end of a pull wakes the host well before MODEL_WAIT");
        assert_eq!(pulls.statuses()[0].state, "failed");
    }

    #[tokio::test]
    async fn a_named_model_with_no_copy_is_pulled_once_and_waited_for() {
        let mut host = config(true, "builtin", 8091);
        host.model = Some("org/Not-Pulled".to_string());
        let status = HostStatus::default();
        let pulls = pulls_at(store("pull"));
        let mut asked = false;
        assert!(plan(&host, &pulls, &status, &mut asked).is_none());
        assert!(asked);
        assert_eq!(status.report().state, "pulling");
        assert_eq!(pulls.statuses().len(), 1, "one pull starts");
        assert!(plan(&host, &pulls, &status, &mut asked).is_none());
        assert_eq!(
            pulls.statuses().len(),
            1,
            "a second plan starts no second pull"
        );
    }

    #[tokio::test]
    async fn the_pulling_status_names_the_total_size_once_it_is_known() {
        let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .await
            .unwrap();
        let port = listener.local_addr().unwrap().port();
        let body = format!(
            r#"{{"sha":"{}","siblings":[{{"rfilename":"w.gguf","size":1,"blobId":"{}","lfs":{{"sha256":"{}","size":1}}}}]}}"#,
            "c".repeat(40),
            "e".repeat(40),
            "d".repeat(64)
        );
        tokio::spawn(async move {
            let mut held = Vec::new();
            let mut first = true;
            while let Ok((mut socket, _)) = listener.accept().await {
                let mut buf = [0u8; 2048];
                let _ = socket.read(&mut buf).await;
                if first {
                    first = false;
                    let reply = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = socket.write_all(reply.as_bytes()).await;
                } else {
                    held.push(socket);
                }
            }
        });
        let mut host = config(true, "builtin", 8091);
        host.model = Some("org/Sized".to_string());
        let pulls = Pulls::new(StoreConfig {
            root: store("sized"),
            endpoint: format!("http://127.0.0.1:{port}"),
            budget_bytes: None,
        });
        let status = HostStatus::default();
        let mut asked = false;
        assert!(plan(&host, &pulls, &status, &mut asked).is_none());
        for _ in 0..50 {
            if pulls.statuses().first().is_some_and(|p| p.bytes_total > 0) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(plan(&host, &pulls, &status, &mut asked).is_none());
        let report = status.report();
        assert_eq!(report.state, "pulling");
        assert!(report.reason.unwrap().contains("(0.0 GB)"));
    }

    #[tokio::test]
    async fn the_probe_reads_an_answering_engine_as_ready() {
        let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .await
            .unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            if let Ok((mut socket, _)) = listener.accept().await {
                let mut buf = [0u8; 256];
                let _ = socket.read(&mut buf).await;
                let _ = socket
                    .write_all(
                        b"HTTP/1.1 200 OK\r\nContent-Length: 21\r\n\r\n{\"data\":[{\"id\":\"m\"}]}",
                    )
                    .await;
            }
        });
        assert!(answers(port, "/v1/models").await);
    }

    #[test]
    fn an_engine_that_lists_no_model_is_not_ready() {
        assert!(ready_answer(
            "HTTP/1.0 200 OK\r\n\r\n{\"object\":\"list\",\"data\":[{\"id\":\"org/m\"}]}"
        ));
        assert!(!ready_answer(
            "HTTP/1.0 200 OK\r\n\r\n{\"object\":\"list\",\"data\":[]}"
        ));
        assert!(
            !ready_answer("HTTP/1.0 200 OK\r\nContent-Type: application/json\r\n\r\n"),
            "a 200 whose body never came is an engine that failed mid-answer"
        );
        assert!(ready_answer("HTTP/1.1 401 Unauthorized\r\n\r\n"));
        assert!(!ready_answer("HTTP/1.1 500 Internal Server Error\r\n\r\n"));
    }

    #[tokio::test]
    async fn the_probe_reads_a_closed_port_as_not_ready() {
        let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .await
            .unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        assert!(!answers(port, "/v1/models").await);
    }
}
