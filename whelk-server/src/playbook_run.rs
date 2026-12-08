use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Arc;

use serde_json::Value;
use tokio::sync::Semaphore;

use whelk_core::event::{ErrorCode, SessionError, SessionEvent};
use whelk_core::playbook::{
    decode_playbook, verify_signed_playbook, OnError, PlaybookManifest, Step, StepKind,
    CURRENT_VERSION,
};
use whelk_core::plugin::{reconcile, ManifestRefusal};
use whelk_core::signature::{decode_base64_url, Ed25519Verifier};

use crate::model::{run_outside_turn, run_turn};
use crate::session::{Session, ToolCall};

fn playbook_roots() -> Vec<Vec<u8>> {
    std::env::var("WHELK_PLAYBOOK_ROOTS")
        .ok()
        .into_iter()
        .flat_map(|value| {
            value
                .split([',', ':'])
                .map(str::trim)
                .filter(|entry| !entry.is_empty())
                .filter_map(|entry| match decode_base64_url(entry) {
                    Some(key) => Some(key),
                    None => {
                        crate::log_error!(
                            "a WHELK_PLAYBOOK_ROOTS entry is not base64url, so it was dropped; a \
                             playbook it signed drops from verified to community"
                        );
                        None
                    }
                })
                .collect::<Vec<_>>()
        })
        .collect()
}

fn playbook_dirs() -> Vec<String> {
    std::env::var("WHELK_PLAYBOOKS")
        .ok()
        .into_iter()
        .flat_map(|value| {
            value
                .split([',', ':', '\n'])
                .map(|entry| entry.trim().to_string())
                .filter(|entry| !entry.is_empty())
                .collect::<Vec<_>>()
        })
        .collect()
}

fn collect_json_files(path: &Path, files: &mut Vec<PathBuf>) {
    if path.is_dir() {
        if let Ok(entries) = std::fs::read_dir(path) {
            let mut found: Vec<PathBuf> = entries
                .flatten()
                .map(|entry| entry.path())
                .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("json"))
                .collect();
            found.sort();
            files.extend(found);
        }
    } else if path.is_file() {
        files.push(path.to_path_buf());
    }
}

fn candidate_files(workspace: Option<&Path>) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for entry in playbook_dirs() {
        collect_json_files(&crate::session::expand_workspace(&entry), &mut files);
    }
    if let Some(root) = workspace {
        collect_json_files(&root.join(".whelk").join("playbooks"), &mut files);
    }
    files
}

pub fn resolve_playbook(id: &str, workspace: Option<&Path>) -> Option<PlaybookManifest> {
    let roots = playbook_roots();
    for file in candidate_files(workspace) {
        let Ok(json) = std::fs::read_to_string(&file) else {
            continue;
        };
        let Some(manifest) = decode_playbook(&json) else {
            crate::log_error!("playbook `{}` could not be decoded", file.display());
            continue;
        };
        if manifest.id != id {
            continue;
        }
        if manifest.version > CURRENT_VERSION {
            crate::log_error!(
                "playbook `{}` declares version {}, but this server understands playbooks up to \
                 version {}, so it will not run. Update the server.",
                manifest.id,
                manifest.version,
                CURRENT_VERSION
            );
            continue;
        }
        match verify_signed_playbook(&manifest, &roots, &Ed25519Verifier) {
            Ok(_) => return Some(manifest),
            Err(refusal) => {
                crate::log_error!(
                    "playbook `{}` will not run: {}",
                    manifest.id,
                    refusal_reason(&refusal)
                );
            }
        }
    }
    None
}

pub fn refusal_reason(refusal: &ManifestRefusal) -> String {
    match refusal {
        ManifestRefusal::Unsigned => {
            "it is unsigned, and a playbook grants a tool scope, so only a signed one runs"
                .to_string()
        }
        ManifestRefusal::Altered => {
            "it was altered after it was signed, so its scope grant can no longer be trusted"
                .to_string()
        }
        ManifestRefusal::SignatureRejected => {
            "its signature does not verify against its own key".to_string()
        }
        ManifestRefusal::Undeclared(names) => format!(
            "a step names tools the manifest does not declare in its scope: {}",
            names.join(", ")
        ),
        ManifestRefusal::Untrusted => {
            "it is signed, but not by any key in WHELK_PLAYBOOK_ROOTS, and this server is \
             configured to run only root-signed playbooks"
                .to_string()
        }
        ManifestRefusal::BoundaryMismatch { declared, derived } => format!(
            "its declared data boundary `{declared}` does not match the boundary `{derived}` \
             that its transport earns"
        ),
        ManifestRefusal::EmptyEgress => {
            "it declares a host list with no host, so it would reach nothing".to_string()
        }
        ManifestRefusal::IncoherentPlacement(why) => {
            format!("its placement is not coherent: {why}")
        }
        ManifestRefusal::UnpinnedImage(why) => {
            format!("its container image is not pinned by digest: {why}")
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaybookScope {
    pub tools: HashSet<String>,
    pub connectors: HashSet<String>,
}

pub fn collapse_scope(manifest: &PlaybookManifest) -> Result<PlaybookScope, ManifestRefusal> {
    reconcile(&manifest.declared_tools(), &manifest.referenced_tools())?;
    Ok(PlaybookScope {
        tools: manifest.scopes.tools.iter().cloned().collect(),
        connectors: manifest.scopes.connectors.iter().cloned().collect(),
    })
}

fn interpolate_text(text: &str, outputs: &HashMap<String, String>) -> String {
    let bytes = text.as_bytes();
    let mut rendered = String::with_capacity(text.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'{' && i + 1 < bytes.len() && bytes[i + 1] == b'{' {
            if let Some(close) = text[i + 2..].find("}}") {
                let name = &text[i + 2..i + 2 + close];
                if let Some(value) = outputs.get(name) {
                    rendered.push_str(value);
                    i = i + 2 + close + 2;
                    continue;
                }
            }
        }
        let ch = text[i..].chars().next().unwrap();
        rendered.push(ch);
        i += ch.len_utf8();
    }
    rendered
}

fn interpolate_value(value: &Value, outputs: &HashMap<String, String>) -> Value {
    match value {
        Value::String(text) => Value::String(interpolate_text(text, outputs)),
        Value::Array(items) => Value::Array(
            items
                .iter()
                .map(|item| interpolate_value(item, outputs))
                .collect(),
        ),
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(key, item)| (key.clone(), interpolate_value(item, outputs)))
                .collect(),
        ),
        other => other.clone(),
    }
}

pub fn validation_passed(result: &Result<String, String>) -> bool {
    match result {
        Err(_) => false,
        Ok(text) => match text.find("Exit code: ") {
            None => true,
            Some(at) => text[at..].starts_with("Exit code: 0"),
        },
    }
}

#[derive(Debug, PartialEq, Eq)]
enum StepOutcome {
    Advanced,
    Failed,
    Aborted,
}

#[derive(Debug, PartialEq, Eq)]
enum RunExit {
    Completed,
    ValidationNeverPassed { passes: u32 },
    SpendExhausted { spent_micros: u64, cap_micros: u64 },
    StepFailed { step: String },
    Aborted,
}

impl RunExit {
    fn failure_message(&self, id: &str) -> Option<String> {
        match self {
            RunExit::Completed | RunExit::Aborted => None,
            RunExit::ValidationNeverPassed { passes } => Some(format!(
                "playbook `{id}` ran {passes} pass(es) without its validation step passing, its \
                 configured cap, so it stopped."
            )),
            RunExit::SpendExhausted {
                spent_micros,
                cap_micros,
            } => Some(format!(
                "playbook `{id}` stopped: it spent {spent_micros} micro-units, reaching its \
                 {cap_micros}-micro cap."
            )),
            RunExit::StepFailed { step } => Some(format!(
                "playbook `{id}` stopped: step `{step}` failed and does not carry \
                 on_error: continue."
            )),
        }
    }
}

async fn run_deterministic(
    session: &Arc<Session>,
    step_id: &str,
    tool: &str,
    args: &Value,
    registry: &Arc<whelk_connectors::ConnectorRegistry>,
    scope: &PlaybookScope,
) -> Result<String, String> {
    let tool_call = ToolCall {
        id: format!("{}-{step_id}", session.id),
        name: tool.to_string(),
        arguments: args.to_string(),
    };
    run_outside_turn(
        session,
        &tool_call,
        Some(session.model()),
        registry,
        Some(&scope.tools),
        Some(&scope.connectors),
    )
    .await
}

async fn run_step(
    session: &Arc<Session>,
    step: &Step,
    scope: &PlaybookScope,
    registry: &Arc<whelk_connectors::ConnectorRegistry>,
    turn_semaphore: &Semaphore,
    outputs: &mut HashMap<String, String>,
) -> StepOutcome {
    if session.aborted.load(Ordering::SeqCst) {
        return StepOutcome::Aborted;
    }
    match &step.kind {
        StepKind::Agentic { prompt, tools } => {
            let subset: HashSet<String> = tools.iter().cloned().collect();
            session.set_loop_scope(Some(subset), Some(scope.connectors.clone()));
            session.push_user(interpolate_text(prompt, outputs));
            run_turn(session.clone(), turn_semaphore).await;
            session.set_loop_scope(Some(scope.tools.clone()), Some(scope.connectors.clone()));
            if let Some(text) = session.last_assistant_text() {
                outputs.insert(step.id.clone(), text);
            }
            StepOutcome::Advanced
        }
        StepKind::Deterministic {
            tool,
            args,
            produces,
            on_error,
        } => {
            let rendered = interpolate_value(args, outputs);
            let result =
                run_deterministic(session, &step.id, tool, &rendered, registry, scope).await;
            match result {
                Ok(text) => {
                    outputs.insert(step.id.clone(), text.clone());
                    for name in produces {
                        outputs.insert(name.clone(), text.clone());
                    }
                    StepOutcome::Advanced
                }
                Err(text) => {
                    outputs.insert(step.id.clone(), text);
                    match on_error {
                        OnError::Continue => StepOutcome::Advanced,
                        OnError::Abort => StepOutcome::Failed,
                    }
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub async fn run_playbook(
    manifest: PlaybookManifest,
    session: Arc<Session>,
    scope: PlaybookScope,
    inputs: HashMap<String, String>,
    turn_semaphore: Arc<Semaphore>,
    max_iterations: u32,
    spend_cap_micros: u64,
    plugin_manager: crate::plugin_manager::PluginManager,
) {
    session.mark_hosted();
    if !session.start_loop(
        manifest.id.clone(),
        max_iterations,
        None,
        Some(scope.tools.clone()),
        Some(scope.connectors.clone()),
        spend_cap_micros,
    ) {
        return;
    }
    crate::http::install_manifest_connectors(&session, &plugin_manager).await;
    session.set_loop_driving(true);
    session.reset_tool_breakers();
    let registry = Arc::new(session.connector_registry());
    let mut outputs = inputs;

    let cap = max_iterations.max(1);
    let mut exit = RunExit::ValidationNeverPassed { passes: 0 };
    'passes: for pass_index in 0..cap {
        if session.aborted.load(Ordering::SeqCst) {
            exit = RunExit::Aborted;
            break;
        }
        let spent = session.loop_spent_micros().unwrap_or(0);
        if spend_cap_micros > 0 && spent >= spend_cap_micros {
            exit = RunExit::SpendExhausted {
                spent_micros: spent,
                cap_micros: spend_cap_micros,
            };
            break;
        }
        let passes = pass_index + 1;
        for step in &manifest.steps {
            match run_step(
                &session,
                step,
                &scope,
                &registry,
                &turn_semaphore,
                &mut outputs,
            )
            .await
            {
                StepOutcome::Advanced => {}
                StepOutcome::Aborted => {
                    exit = RunExit::Aborted;
                    break 'passes;
                }
                StepOutcome::Failed => {
                    exit = RunExit::StepFailed {
                        step: step.id.clone(),
                    };
                    break 'passes;
                }
            }
        }
        match &manifest.validation {
            None => {
                exit = RunExit::Completed;
                break;
            }
            Some(step) => match &step.kind {
                StepKind::Deterministic { tool, args, .. } => {
                    let rendered = interpolate_value(args, &outputs);
                    let result =
                        run_deterministic(&session, &step.id, tool, &rendered, &registry, &scope)
                            .await;
                    if validation_passed(&result) {
                        exit = RunExit::Completed;
                        break;
                    }
                    exit = RunExit::ValidationNeverPassed { passes };
                }
                StepKind::Agentic { .. } => {
                    exit = RunExit::Completed;
                    break;
                }
            },
        }
    }

    if let Some(message) = exit.failure_message(&manifest.id) {
        session.emit(SessionEvent::Error(SessionError {
            code: ErrorCode::Server,
            message,
            underlying: None,
            message_id: None,
            retry_after: None,
            message_key: None,
            message_args: None,
        }));
    }
    session.set_loop_driving(false);
    session.stop_loop();
    session.emit(SessionEvent::Done);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::{LoggedEvent, SessionStore};
    use tokio::sync::mpsc::Receiver;
    use whelk_core::playbook::{sign_playbook, Scopes, StepKind};

    fn drained(rx: &mut Receiver<LoggedEvent>) -> Vec<String> {
        let mut out = Vec::new();
        while let Ok(logged) = rx.try_recv() {
            out.push(logged.event.type_tag().to_string());
        }
        out
    }

    fn manifest_with(steps: Vec<Step>, tools: Vec<&str>) -> PlaybookManifest {
        PlaybookManifest {
            version: CURRENT_VERSION,
            id: "acme.triage".into(),
            name: "Triage".into(),
            system_prompt: None,
            model_id: None,
            inputs: vec![],
            scopes: Scopes {
                tools: tools.into_iter().map(str::to_string).collect(),
                connectors: vec![],
            },
            steps,
            validation: None,
            fingerprint: None,
            signed_by: None,
            signature: None,
        }
    }

    fn det(id: &str, tool: &str, args: Value) -> Step {
        Step {
            id: id.into(),
            kind: StepKind::Deterministic {
                tool: tool.into(),
                args,
                produces: vec![],
                on_error: OnError::Abort,
            },
        }
    }

    #[test]
    fn resolution_reads_a_signed_manifest_from_the_workspace_and_refuses_an_unsigned_one() {
        let dir = std::env::temp_dir().join(format!("whelk-pb-{}", std::process::id()));
        let books = dir.join(".whelk").join("playbooks");
        std::fs::create_dir_all(&books).expect("mkdir");

        let signed = sign_playbook(
            &manifest_with(
                vec![det("s", "list_dir", serde_json::json!({}))],
                vec!["list_dir"],
            ),
            &[3u8; 32],
        )
        .expect("signs");
        std::fs::write(
            books.join("triage.json"),
            whelk_core::playbook::encode_playbook(&signed),
        )
        .expect("write");

        let resolved = resolve_playbook("acme.triage", Some(&dir));
        assert_eq!(
            resolved.as_ref().map(|m| m.id.clone()),
            Some("acme.triage".to_string())
        );

        let mut unsigned = manifest_with(vec![], vec![]);
        unsigned.id = "acme.unsigned".into();
        std::fs::write(
            books.join("unsigned.json"),
            whelk_core::playbook::encode_playbook(&unsigned),
        )
        .expect("write");
        assert!(resolve_playbook("acme.unsigned", Some(&dir)).is_none());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_step_naming_an_undeclared_tool_fails_the_scope_closed() {
        let manifest = manifest_with(
            vec![det("s", "bash", serde_json::json!({ "command": "true" }))],
            vec!["list_dir"],
        );
        assert_eq!(
            collapse_scope(&manifest),
            Err(ManifestRefusal::Undeclared(vec!["bash".to_string()]))
        );
    }

    #[test]
    fn validation_reads_the_shell_exit_code() {
        assert!(validation_passed(&Ok(
            "Exit code: 0\nstdout:\nok".to_string()
        )));
        assert!(!validation_passed(&Ok(
            "Exit code: 1\nstderr:\nno".to_string()
        )));
        assert!(!validation_passed(&Err("boom".to_string())));
        assert!(validation_passed(&Ok(
            "a plain non-shell result".to_string()
        )));
    }

    #[tokio::test]
    async fn a_deterministic_step_runs_through_the_gate_and_emits_the_ordinary_pair() {
        let store = SessionStore::new();
        let (session, _rx) = store.create(
            "/tmp".to_string(),
            "http://127.0.0.1:1".to_string(),
            None,
            "m".to_string(),
            None,
        );
        let (_, mut events) = session.subscribe(None);
        let registry = Arc::new(session.connector_registry());
        let scope = PlaybookScope {
            tools: ["list_dir".to_string()].into_iter().collect(),
            connectors: HashSet::new(),
        };
        let result = run_deterministic(
            &session,
            "look",
            "list_dir",
            &serde_json::json!({ "path": "." }),
            &registry,
            &scope,
        )
        .await;
        assert!(result.is_ok(), "list_dir refused: {result:?}");
        assert_eq!(
            drained(&mut events),
            vec![
                "message_start".to_string(),
                "tool_call_start".to_string(),
                "tool_call_update".to_string(),
                "tool_call_end".to_string(),
                "message_end".to_string(),
            ]
        );
    }

    #[tokio::test]
    async fn a_tool_outside_the_declared_scope_is_refused() {
        let store = SessionStore::new();
        let (session, _rx) = store.create(
            "/tmp".to_string(),
            "http://127.0.0.1:1".to_string(),
            None,
            "m".to_string(),
            None,
        );
        let registry = Arc::new(session.connector_registry());
        let scope = PlaybookScope {
            tools: ["list_dir".to_string()].into_iter().collect(),
            connectors: HashSet::new(),
        };
        let result = run_deterministic(
            &session,
            "escape",
            "read_file",
            &serde_json::json!({ "path": "." }),
            &registry,
            &scope,
        )
        .await;
        let refused = result.expect_err("an out-of-scope tool must be refused");
        assert!(
            refused.contains("outside this loop's pre-authorized scope"),
            "{refused}"
        );
    }

    #[tokio::test]
    async fn a_run_whose_last_step_is_deterministic_ends_with_done() {
        let store = SessionStore::new();
        let (session, _rx) = store.create(
            "/tmp".to_string(),
            "http://127.0.0.1:1".to_string(),
            None,
            "m".to_string(),
            None,
        );
        let (_, mut events) = session.subscribe(None);
        let manifest = manifest_with(
            vec![det("s", "list_dir", serde_json::json!({ "path": "." }))],
            vec!["list_dir"],
        );
        let scope = collapse_scope(&manifest).expect("scope");
        run_playbook(
            manifest,
            session.clone(),
            scope,
            HashMap::new(),
            Arc::new(Semaphore::new(1)),
            1,
            0,
            crate::plugin_manager::PluginManager::new(),
        )
        .await;
        let tags = drained(&mut events);
        assert_eq!(tags.last(), Some(&"done".to_string()), "{tags:?}");
        assert!(!tags.contains(&"error".to_string()), "{tags:?}");
    }

    #[test]
    fn interpolation_is_a_single_deterministic_pass() {
        let mut outputs = HashMap::new();
        outputs.insert("a".to_string(), "{{b}}".to_string());
        outputs.insert("b".to_string(), "SECRET".to_string());
        assert_eq!(interpolate_text("x {{a}} y", &outputs), "x {{b}} y");
        assert_eq!(interpolate_text("{{missing}}", &outputs), "{{missing}}");
        assert_eq!(interpolate_text("{{b}}", &outputs), "SECRET");
    }

    #[test]
    fn the_spend_cap_exit_names_the_real_numbers_not_the_pass_cap() {
        let msg = RunExit::SpendExhausted {
            spent_micros: 500,
            cap_micros: 400,
        }
        .failure_message("acme.triage")
        .expect("a message");
        assert!(msg.contains("500"), "{msg}");
        assert!(msg.contains("400"), "{msg}");
        assert!(!msg.contains("pass"), "{msg}");

        let never = RunExit::ValidationNeverPassed { passes: 3 }
            .failure_message("acme.triage")
            .expect("a message");
        assert!(never.contains("3 pass"), "{never}");

        assert!(RunExit::Completed.failure_message("x").is_none());
        assert!(RunExit::Aborted.failure_message("x").is_none());
    }
}
