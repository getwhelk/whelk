use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use agent_client_protocol::schema::v1::{
    CancelNotification, ClientCapabilities, ContentBlock, FileSystemCapabilities, ImageContent,
    InitializeRequest, NewSessionRequest, PermissionOptionKind as AcpOptionKind, PromptRequest,
    ReadTextFileRequest, ReadTextFileResponse, RequestPermissionOutcome, RequestPermissionRequest,
    RequestPermissionResponse, SelectedPermissionOutcome, SessionId, SessionNotification,
    SessionUpdate, TextContent, ToolCallUpdateFields, ToolKind, WriteTextFileRequest,
    WriteTextFileResponse,
};
use agent_client_protocol::schema::ProtocolVersion;
use agent_client_protocol::{Agent, ByteStreams, Client, ConnectTo, ConnectionTo};
use tokio::process::Command;
use tokio::sync::mpsc;
use tokio_util::compat::{TokioAsyncReadCompatExt, TokioAsyncWriteCompatExt};

use whelk_acp::mapping::{map_permission, map_stop_reason, map_update};
use whelk_connectors::mcp::{Egress, McpConnector};
use whelk_core::event::{
    ErrorCode, MessageEnd, MessageId, MessageStart, Role, SessionError, SessionEvent, TurnAccepted,
};

use crate::approval::{CallFacts, PolicyExt};
use crate::lock::LockRecover;
use crate::rules::RuleVerdict;
use crate::session::{InboxMsg, PermissionReply, Session};

const HIGH_CHURN_TAGS: [&str; 2] = ["acp_usage_update", "acp_plan"];

const ABORT_POLL: Duration = Duration::from_millis(100);

#[derive(Debug)]
pub enum AcpError {
    Spawn(String),
    Workspace(String),
    Protocol(String),
    Config(String),
}

impl std::fmt::Display for AcpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AcpError::Spawn(why) => write!(f, "the dsh harness could not be started: {why}"),
            AcpError::Workspace(why) => write!(f, "{why}"),
            AcpError::Protocol(why) => write!(f, "the dsh session ended: {why}"),
            AcpError::Config(why) => write!(f, "{why}"),
        }
    }
}

impl std::error::Error for AcpError {}

#[derive(Clone)]
pub struct DshSpawn {
    pub program: String,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    pub egress: Egress,
}

pub const COMMAND_ENV: &str = "WHELK_ACP_DSH_COMMAND";
pub const NETWORK_ENV: &str = "WHELK_ACP_DSH_NETWORK";
pub const ENV_ENV: &str = "WHELK_ACP_DSH_ENV";

pub const DSH: &str = "dsh";

static HARNESSES: std::sync::OnceLock<std::collections::BTreeMap<String, DshSpawn>> =
    std::sync::OnceLock::new();

/// Record the harnesses the operator configured in the stack, so the server can
/// drive any of them by name. The server calls this once at boot.
pub fn install_harnesses(harnesses: std::collections::BTreeMap<String, crate::stack::Harness>) {
    let specs = harnesses
        .into_iter()
        .filter_map(|(name, harness)| {
            spec_from_harness(&harness).map(|mut spec| {
                spec.env.extend(env_from_var(&name));
                (name, spec)
            })
        })
        .collect();
    let _ = HARNESSES.set(specs);
}

fn env_var_for(name: &str) -> String {
    let suffix: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_uppercase()
            } else {
                '_'
            }
        })
        .collect();
    format!("WHELK_ACP_{suffix}_ENV")
}

fn env_from_var(name: &str) -> Vec<(String, String)> {
    env_pairs(std::env::var(env_var_for(name)).ok().as_deref()).unwrap_or_default()
}

fn spec_from_harness(harness: &crate::stack::Harness) -> Option<DshSpawn> {
    let mut words = harness.command.iter();
    let program = words.next()?.clone();
    let args = words.cloned().collect();
    let egress = if harness.network {
        Egress::Allowed
    } else {
        Egress::Denied
    };
    let env = harness
        .env
        .iter()
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect();
    Some(DshSpawn {
        program,
        args,
        env,
        egress,
    })
}

/// The harness names the operator configured, for a client that lists them.
pub fn harness_names() -> Vec<String> {
    let mut names: Vec<String> = HARNESSES
        .get()
        .map(|map| map.keys().cloned().collect())
        .unwrap_or_default();
    if !names.iter().any(|name| name == DSH) && dsh_spawn_from_env().ok().flatten().is_some() {
        names.push(DSH.to_string());
    }
    names.sort();
    names
}

/// Resolve the spawn spec for a named harness. A harness in the stack config
/// wins. The name `dsh` falls back to the environment, so a server with only
/// the `WHELK_ACP_DSH_*` variables still drives its one harness.
pub fn harness_spec(name: &str) -> Result<Option<DshSpawn>, AcpError> {
    if let Some(spec) = HARNESSES.get().and_then(|map| map.get(name)).cloned() {
        return Ok(Some(spec));
    }
    if name == DSH {
        return dsh_spawn_from_env();
    }
    Ok(None)
}

pub fn dsh_spawn_from_env() -> Result<Option<DshSpawn>, AcpError> {
    let Some(raw) = std::env::var(COMMAND_ENV).ok() else {
        return Ok(None);
    };
    let mut words = raw.split_whitespace();
    let Some(program) = words.next() else {
        return Ok(None);
    };
    let program = program.to_string();
    let args = words.map(str::to_string).collect();
    let egress = if crate::config::env_flag(NETWORK_ENV) {
        Egress::Allowed
    } else {
        Egress::Denied
    };
    let env = env_pairs(std::env::var(ENV_ENV).ok().as_deref())?;
    Ok(Some(DshSpawn {
        program,
        args,
        env,
        egress,
    }))
}

fn env_pairs(raw: Option<&str>) -> Result<Vec<(String, String)>, AcpError> {
    let mut pairs = Vec::new();
    for entry in raw.unwrap_or_default().split(',') {
        let entry = entry.trim();
        if entry.is_empty() {
            continue;
        }
        let Some((name, value)) = entry.split_once('=') else {
            return Err(AcpError::Config(format!(
                "{ENV_ENV} entry \"{entry}\" is not a NAME=VALUE pair. Pairs are separated by commas, so a name or value may not itself contain a comma; pass a variable whose value needs one through {COMMAND_ENV} instead."
            )));
        };
        let name = name.trim();
        if name.is_empty() {
            return Err(AcpError::Config(format!(
                "{ENV_ENV} entry \"{entry}\" has an empty name. Each pair is NAME=VALUE, separated by commas."
            )));
        }
        pairs.push((name.to_string(), value.to_string()));
    }
    Ok(pairs)
}

pub fn spawn_command(spec: &DshSpawn, workspace: &Path) -> Result<Command, AcpError> {
    let mut command = McpConnector::sandboxed(
        &spec.program,
        &spec.args,
        workspace,
        spec.egress,
        spec.env.clone(),
    )
    .map_err(|why| AcpError::Spawn(why.to_string()))?;
    command
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    Ok(command)
}

pub async fn drive(
    session: Arc<Session>,
    inbox: mpsc::Receiver<InboxMsg>,
    spec: DshSpawn,
) -> Result<(), AcpError> {
    let workspace = session.workspace_root();
    let root = workspace.canonicalize().map_err(|why| {
        AcpError::Workspace(format!(
            "the workspace \"{}\" is not a resolvable directory, so the dsh harness has nowhere to act: {why}",
            workspace.display()
        ))
    })?;

    let mut command = spawn_command(&spec, &root)?;
    let mut child = command
        .spawn()
        .map_err(|why| AcpError::Spawn(why.to_string()))?;

    let stdin = child
        .stdin
        .take()
        .ok_or_else(|| AcpError::Spawn("the harness exposed no stdin to write to".to_string()))?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| AcpError::Spawn("the harness exposed no stdout to read from".to_string()))?;
    if let Some(stderr) = child.stderr.take() {
        drain_stderr(stderr);
    }

    let transport = ByteStreams::new(stdin.compat_write(), stdout.compat());
    let result = run_client(session, inbox, transport, root).await;
    let _ = child.start_kill();
    result
}

fn drain_stderr(stderr: tokio::process::ChildStderr) {
    tokio::spawn(async move {
        use tokio::io::AsyncReadExt;
        let mut stderr = stderr;
        let mut sink = Vec::new();
        let _ = stderr.read_to_end(&mut sink).await;
    });
}

struct TurnSink {
    session: Arc<Session>,
    opened: Mutex<HashSet<String>>,
    coalesced: Mutex<HashMap<String, SessionEvent>>,
}

impl TurnSink {
    fn new(session: Arc<Session>) -> Self {
        TurnSink {
            session,
            opened: Mutex::new(HashSet::new()),
            coalesced: Mutex::new(HashMap::new()),
        }
    }

    fn open(&self, id: &MessageId) {
        let fresh = self.opened.lock_recover().insert(id.0.clone());
        if fresh {
            self.session.emit(SessionEvent::MessageStart(MessageStart {
                message_id: id.clone(),
                role: Role::Assistant,
                model: None,
                server: None,
                supersedes: None,
                access: None,
            }));
        }
    }

    fn pump(&self, update: &SessionUpdate, turn: &MessageId) {
        for event in map_update(update, turn) {
            if let Some(tag) = high_churn_tag(&event) {
                self.coalesced.lock_recover().insert(tag, event);
                continue;
            }
            if let Some(id) = opens_message(&event) {
                self.open(&id);
            }
            self.session.emit(event);
        }
    }

    fn begin_turn(&self) {
        self.flush();
    }

    fn flush(&self) {
        let mut drained: Vec<(String, SessionEvent)> =
            self.coalesced.lock_recover().drain().collect();
        drained.sort_by(|a, b| a.0.cmp(&b.0));
        for (_, event) in drained {
            self.session.emit(event);
        }
    }
}

fn high_churn_tag(event: &SessionEvent) -> Option<String> {
    match event {
        SessionEvent::Unrecognized(carrier)
            if HIGH_CHURN_TAGS.contains(&carrier.type_tag.as_str()) =>
        {
            Some(carrier.type_tag.clone())
        }
        _ => None,
    }
}

fn opens_message(event: &SessionEvent) -> Option<MessageId> {
    match event {
        SessionEvent::MessageDelta(delta) => Some(delta.message_id.clone()),
        SessionEvent::ToolCallStart(start) => Some(start.message_id.clone()),
        _ => None,
    }
}

async fn run_client<T>(
    session: Arc<Session>,
    mut inbox: mpsc::Receiver<InboxMsg>,
    transport: T,
    root: PathBuf,
) -> Result<(), AcpError>
where
    T: ConnectTo<Client> + 'static,
{
    let turn_id = Arc::new(Mutex::new(MessageId(String::new())));
    let sink = Arc::new(TurnSink::new(session.clone()));

    let root_read = root.clone();
    let root_write = root.clone();

    let sink_notify = sink.clone();
    let turn_notify = turn_id.clone();
    let session_perm = session.clone();

    let session_main = session.clone();
    let turn_main = turn_id.clone();
    let sink_main = sink.clone();

    let outcome = Client
        .builder()
        .name("whelk-hub")
        .on_receive_notification(
            async move |notification: SessionNotification, _cx| {
                let turn = turn_notify.lock_recover().clone();
                sink_notify.pump(&notification.update, &turn);
                Ok(())
            },
            agent_client_protocol::on_receive_notification!(),
        )
        .on_receive_request(
            async move |request: ReadTextFileRequest, responder, _cx| match read_text_file(
                &root_read,
                &request,
            ) {
                Ok(response) => responder.respond(response),
                Err(message) => {
                    responder.respond_with_error(agent_client_protocol::util::internal_error(message))
                }
            },
            agent_client_protocol::on_receive_request!(),
        )
        .on_receive_request(
            async move |request: WriteTextFileRequest, responder, _cx| match write_text_file(
                &root_write,
                &request,
            ) {
                Ok(response) => responder.respond(response),
                Err(message) => {
                    responder.respond_with_error(agent_client_protocol::util::internal_error(message))
                }
            },
            agent_client_protocol::on_receive_request!(),
        )
        .on_receive_request(
            async move |request: RequestPermissionRequest, responder, _cx| {
                let response = request_permission(&session_perm, &request).await;
                responder.respond(response)
            },
            agent_client_protocol::on_receive_request!(),
        )
        .connect_with(transport, async move |cx: ConnectionTo<Agent>| {
            let initialized = cx.send_request(
                InitializeRequest::new(ProtocolVersion::V1).client_capabilities(
                    ClientCapabilities::default().fs(FileSystemCapabilities::new()
                        .read_text_file(true)
                        .write_text_file(true)),
                ),
            )
            .block_task()
            .await?;
            session_main.keep_image_input(
                session_main.model(),
                Some(initialized.agent_capabilities.prompt_capabilities.image),
            );

            let created = cx
                .send_request(NewSessionRequest::new(root.clone()))
                .block_task()
                .await?;
            let acp_session_id = created.session_id;
            let mut first_turn = true;

            loop {
                tokio::select! {
                    message = inbox.recv() => match message {
                        Some(msg) => {
                            if let Some(prompt) = msg.into_turn(&session_main) {
                                session_main.aborted.store(false, Ordering::SeqCst);
                                let include_system = std::mem::replace(&mut first_turn, false);
                                run_prompt(&session_main, &sink_main, &turn_main, &cx, &acp_session_id, prompt, include_system).await?;
                            }
                        }
                        None => break,
                    },
                    _ = session_main.shutdown_notified() => break,
                }
            }
            sink_main.flush();
            Ok(())
        })
        .await;

    outcome.map_err(|why| AcpError::Protocol(why.to_string()))
}

fn prompt_blocks(
    session: &Session,
    prompt: crate::session::Prompt,
    include_system: bool,
) -> Vec<ContentBlock> {
    let takes_images = session.known_image_input(&session.model()) == Some(Some(true));
    let images = prompt
        .images
        .iter()
        .filter(|_| takes_images)
        .filter_map(|url| crate::inbox_log::data_url_parts(url))
        .map(|(mime, data)| ContentBlock::Image(ImageContent::new(data, mime)));
    let system = include_system
        .then(|| session.system_prompt.clone())
        .flatten()
        .filter(|text| !text.trim().is_empty())
        .map(|text| ContentBlock::Text(TextContent::new(text)));
    system
        .into_iter()
        .chain(std::iter::once(ContentBlock::Text(TextContent::new(
            prompt.text,
        ))))
        .chain(images)
        .collect()
}

async fn run_prompt(
    session: &Session,
    sink: &TurnSink,
    turn_id: &Mutex<MessageId>,
    cx: &ConnectionTo<Agent>,
    acp_session_id: &SessionId,
    prompt: crate::session::Prompt,
    include_system: bool,
) -> Result<(), agent_client_protocol::Error> {
    let turn = MessageId(session.next_assistant_id());
    *turn_id.lock_recover() = turn.clone();
    sink.begin_turn();
    session.emit(SessionEvent::TurnAccepted(TurnAccepted { model: None }));

    let sent = cx.send_request(PromptRequest::new(
        acp_session_id.clone(),
        prompt_blocks(session, prompt, include_system),
    ));
    let prompt = sent.block_task();
    tokio::pin!(prompt);

    let mut cancel_sent = false;
    let stop = loop {
        tokio::select! {
            result = &mut prompt => break result,
            _ = wait_abort(session), if !cancel_sent => {
                let _ = cx.send_notification(CancelNotification::new(acp_session_id.clone()));
                cancel_sent = true;
            }
        }
    };

    sink.flush();

    match stop {
        Ok(response) => session.emit(SessionEvent::MessageEnd(MessageEnd {
            message_id: turn,
            stop_reason: map_stop_reason(response.stop_reason),
            usage: None,
        })),
        Err(error) => session.emit(SessionEvent::Error(SessionError {
            code: ErrorCode::Server,
            message: "the dsh harness ended the turn with an error".to_string(),
            underlying: Some(error.to_string()),
            message_id: None,
            retry_after: None,
            message_key: None,
            message_args: None,
        })),
    }
    session.emit(SessionEvent::Done);
    Ok(())
}

async fn wait_abort(session: &Session) {
    while !session.aborted.load(Ordering::SeqCst) {
        tokio::time::sleep(ABORT_POLL).await;
    }
}

async fn request_permission(
    session: &Session,
    request: &RequestPermissionRequest,
) -> RequestPermissionResponse {
    if session.aborted.load(Ordering::SeqCst) {
        return RequestPermissionResponse::new(outcome_for(
            PermissionReply::Reject,
            &request.options,
        ));
    }

    let facts = permission_facts(request, &session.workspace);
    let name = permission_call_name(request);
    let class = crate::reversibility::classify(request.tool_call.fields.kind, &name, &facts);
    let needs_permission =
        session.gated_policy().parks(&facts) || crate::reversibility::always_asks(class);

    let args = request
        .tool_call
        .fields
        .raw_input
        .clone()
        .unwrap_or_else(|| serde_json::json!({}));
    let verdict = session.judge_call(&name, &args, facts.reaches_third_party, None);
    if matches!(verdict, RuleVerdict::Block { .. }) {
        return RequestPermissionResponse::new(outcome_for(
            PermissionReply::Reject,
            &request.options,
        ));
    }
    let rule_asks = verdict.needs_a_card();

    if !(needs_permission || rule_asks) {
        if let Some(option) = request
            .options
            .iter()
            .find(|option| option.kind == AcpOptionKind::AllowOnce)
        {
            return RequestPermissionResponse::new(RequestPermissionOutcome::Selected(
                SelectedPermissionOutcome::new(option.option_id.clone()),
            ));
        }
    }

    let request_id = request.tool_call.tool_call_id.0.to_string();
    let mut receiver = session.register_permission(request_id);
    let mut event = map_permission(request, Some(session.workspace.clone()));
    if let SessionEvent::PermissionRequest(ref mut parked) = event {
        parked.reversibility = Some(class);
        parked.anchor = crate::anchors::anchor_for(&name, &args);
    }
    session.emit(event);

    let reply = loop {
        if session.aborted.load(Ordering::SeqCst) {
            break PermissionReply::Reject;
        }
        match tokio::time::timeout(ABORT_POLL, &mut receiver).await {
            Ok(Ok(reply)) => break reply,
            Ok(Err(_)) => break PermissionReply::Reject,
            Err(_) => continue,
        }
    };

    RequestPermissionResponse::new(outcome_for(reply, &request.options))
}

fn permission_facts(request: &RequestPermissionRequest, workspace: &str) -> CallFacts {
    let fields = &request.tool_call.fields;
    let declared_read = matches!(
        fields.kind,
        Some(ToolKind::Read | ToolKind::Search | ToolKind::Think | ToolKind::SwitchMode)
    );
    let leaves_workspace = locations_leave_workspace(fields, workspace);
    CallFacts {
        side_effecting: !declared_read || leaves_workspace,
        reaches_third_party: matches!(fields.kind, Some(ToolKind::Fetch)),
        is_shell: matches!(fields.kind, Some(ToolKind::Execute)),
        leaves_workspace,
    }
}

fn locations_leave_workspace(fields: &ToolCallUpdateFields, workspace: &str) -> bool {
    let Some(locations) = fields.locations.as_ref() else {
        return false;
    };
    let root = crate::session::expand_workspace(workspace);
    let root = root.to_string_lossy();
    let root = root.trim_end_matches('/');
    locations.iter().any(|location| {
        let path = location.path.to_string_lossy();
        let path = path.trim();
        if path.split(['/', '\\']).any(|part| part == "..") {
            return true;
        }
        if !path.starts_with('/') && !path.starts_with('~') {
            return false;
        }
        let named = crate::session::expand_workspace(path);
        let named = named.to_string_lossy();
        !(named == root || named.starts_with(&format!("{root}/")))
    })
}

fn permission_call_name(request: &RequestPermissionRequest) -> String {
    let fields = &request.tool_call.fields;
    if let Some(kind) = fields.kind {
        return format!("{kind:?}").to_lowercase();
    }
    if let Some(title) = &fields.title {
        return title.clone();
    }
    request.tool_call.tool_call_id.0.to_string()
}

fn outcome_for(
    reply: PermissionReply,
    options: &[agent_client_protocol::schema::v1::PermissionOption],
) -> RequestPermissionOutcome {
    let wanted: &[AcpOptionKind] = match reply {
        PermissionReply::Once => &[AcpOptionKind::AllowOnce],
        PermissionReply::Always | PermissionReply::AlwaysKind => &[AcpOptionKind::AllowAlways],
        PermissionReply::Reject => &[AcpOptionKind::RejectOnce, AcpOptionKind::RejectAlways],
    };
    for kind in wanted {
        if let Some(option) = options.iter().find(|option| option.kind == *kind) {
            return RequestPermissionOutcome::Selected(SelectedPermissionOutcome::new(
                option.option_id.clone(),
            ));
        }
    }
    match reply {
        PermissionReply::Reject => RequestPermissionOutcome::Cancelled,
        _ => options
            .first()
            .map(|option| {
                RequestPermissionOutcome::Selected(SelectedPermissionOutcome::new(
                    option.option_id.clone(),
                ))
            })
            .unwrap_or(RequestPermissionOutcome::Cancelled),
    }
}

fn read_text_file(
    root: &Path,
    request: &ReadTextFileRequest,
) -> Result<ReadTextFileResponse, String> {
    let path = confine(root, &request.path)?;
    let content = std::fs::read_to_string(&path).map_err(|why| {
        format!(
            "the dsh harness could not read \"{}\": {why}",
            request.path.display()
        )
    })?;
    Ok(ReadTextFileResponse::new(slice(
        content,
        request.line,
        request.limit,
    )))
}

fn write_text_file(
    root: &Path,
    request: &WriteTextFileRequest,
) -> Result<WriteTextFileResponse, String> {
    let path = confine(root, &request.path)?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|why| {
            format!(
                "the dsh harness could not create the directory for \"{}\": {why}",
                request.path.display()
            )
        })?;
    }
    std::fs::write(&path, &request.content).map_err(|why| {
        format!(
            "the dsh harness could not write \"{}\": {why}",
            request.path.display()
        )
    })?;
    Ok(WriteTextFileResponse::new())
}

fn confine(root: &Path, requested: &Path) -> Result<PathBuf, String> {
    let relative = if requested.is_absolute() {
        requested
            .strip_prefix(root)
            .map_err(|_| outside(requested))?
            .to_path_buf()
    } else {
        requested.to_path_buf()
    };
    let relative = relative.to_str().ok_or_else(|| outside(requested))?;
    whelk_core::mention::resolve_within(root, relative).map_err(|_| outside(requested))
}

fn outside(requested: &Path) -> String {
    format!(
        "\"{}\" is outside the session workspace, so the dsh harness may not touch it",
        requested.display()
    )
}

fn slice(content: String, line: Option<u32>, limit: Option<u32>) -> String {
    if line.is_none() && limit.is_none() {
        return content;
    }
    let start = line.unwrap_or(1).max(1) as usize - 1;
    let take = limit.map(|n| n as usize).unwrap_or(usize::MAX);
    content
        .lines()
        .skip(start)
        .take(take)
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::sync::atomic::{AtomicU64, Ordering as AtomicOrdering};

    use agent_client_protocol::schema::v1::{
        AgentCapabilities, InitializeResponse, NewSessionResponse, PermissionOption,
        PromptResponse, StopReason as AcpStop,
    };
    use serde_json::json;
    use tokio_util::compat::{TokioAsyncReadCompatExt, TokioAsyncWriteCompatExt};

    use crate::session::SessionStore;

    #[test]
    fn a_harness_becomes_a_spawn_spec() {
        let harness = crate::stack::Harness {
            command: vec!["claude-code".to_string(), "acp".to_string()],
            network: true,
            env: std::collections::BTreeMap::from([("HOME".to_string(), "/tmp".to_string())]),
        };
        let spec = spec_from_harness(&harness).expect("a command of one word or more spawns");
        assert_eq!(spec.program, "claude-code");
        assert_eq!(spec.args, vec!["acp".to_string()]);
        assert!(matches!(spec.egress, Egress::Allowed));
        assert_eq!(spec.env, vec![("HOME".to_string(), "/tmp".to_string())]);
    }

    #[test]
    fn an_empty_command_spawns_nothing() {
        let harness = crate::stack::Harness {
            command: vec![],
            network: false,
            env: std::collections::BTreeMap::new(),
        };
        assert!(spec_from_harness(&harness).is_none());
    }

    #[test]
    fn each_harness_reads_its_own_environment_variable() {
        assert_eq!(env_var_for("dsh"), ENV_ENV);
        assert_eq!(env_var_for("claude-code"), "WHELK_ACP_CLAUDE_CODE_ENV");
    }

    #[test]
    fn a_configured_harness_denies_egress_until_the_operator_opens_it() {
        std::env::set_var(COMMAND_ENV, "dsh --stdio");
        std::env::remove_var(NETWORK_ENV);
        std::env::remove_var(ENV_ENV);

        let spec = dsh_spawn_from_env()
            .expect("a named command builds a spec")
            .expect("the command is set");
        assert_eq!(spec.program, "dsh");
        assert_eq!(spec.args, vec!["--stdio".to_string()]);
        assert_eq!(
            spec.egress,
            Egress::Denied,
            "with no WHELK_ACP_DSH_NETWORK opt-in the harness reaches no network"
        );

        std::env::set_var(NETWORK_ENV, "on");
        assert_eq!(
            dsh_spawn_from_env()
                .expect("still builds")
                .expect("the command is set")
                .egress,
            Egress::Allowed,
            "the operator opting in is the only thing that opens egress"
        );

        std::env::remove_var(COMMAND_ENV);
        std::env::remove_var(NETWORK_ENV);
        assert!(
            dsh_spawn_from_env()
                .expect("an unset command is not an error")
                .is_none(),
            "no WHELK_ACP_DSH_COMMAND means there is no harness to arm"
        );
    }

    #[test]
    fn an_env_value_carrying_a_comma_is_refused_rather_than_truncated() {
        assert!(
            env_pairs(Some("A=1,B=2"))
                .expect("two clean pairs build")
                .len()
                == 2,
            "a comma is the pair separator when every entry is a clean NAME=VALUE"
        );

        let refused = env_pairs(Some("TOKEN=a,b,c")).expect_err("a value with a comma is refused");
        assert!(
            matches!(refused, AcpError::Config(_)),
            "the truncated tail is a configuration error, not a silent drop"
        );
        assert!(
            refused.to_string().contains(ENV_ENV),
            "the message names the setting so the operator can fix it: {refused}"
        );

        assert!(
            matches!(env_pairs(Some("=lonely")), Err(AcpError::Config(_))),
            "an empty name is refused too"
        );

        assert!(
            env_pairs(None).expect("no env is no pairs").is_empty(),
            "an unset {ENV_ENV} passes none through"
        );
    }

    struct TmpWs {
        path: PathBuf,
    }

    impl TmpWs {
        fn root(&self) -> PathBuf {
            self.path.canonicalize().expect("canonical workspace")
        }
    }

    impl Drop for TmpWs {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }

    fn temp_workspace() -> TmpWs {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let unique = SEQ.fetch_add(1, AtomicOrdering::SeqCst);
        let path =
            std::env::temp_dir().join(format!("whelk-acp-{}-{}", std::process::id(), unique));
        std::fs::create_dir_all(&path).expect("mkdir workspace");
        TmpWs { path }
    }

    #[test]
    fn slice_honors_line_and_limit() {
        assert_eq!(slice("a\nb\nc".to_string(), None, None), "a\nb\nc");
        assert_eq!(slice("a\nb\nc".to_string(), Some(2), Some(1)), "b");
        assert_eq!(slice("a\nb\nc".to_string(), Some(2), None), "b\nc");
    }

    fn options(specs: serde_json::Value) -> Vec<PermissionOption> {
        serde_json::from_value(specs).expect("valid options")
    }

    #[test]
    fn a_reply_selects_the_option_of_the_matching_kind() {
        let all = options(json!([
            {"optionId":"once","name":"Allow once","kind":"allow_once"},
            {"optionId":"always","name":"Always","kind":"allow_always"},
            {"optionId":"no","name":"Reject","kind":"reject_once"}
        ]));
        let selected = |reply| match outcome_for(reply, &all) {
            RequestPermissionOutcome::Selected(chosen) => chosen.option_id.0.to_string(),
            other => panic!("expected a selection, got {other:?}"),
        };
        assert_eq!(selected(PermissionReply::Once), "once");
        assert_eq!(selected(PermissionReply::Always), "always");
        assert_eq!(selected(PermissionReply::Reject), "no");

        let allow_only = options(json!([{"optionId":"once","name":"x","kind":"allow_once"}]));
        assert!(
            matches!(
                outcome_for(PermissionReply::Reject, &allow_only),
                RequestPermissionOutcome::Cancelled
            ),
            "a reject with no reject option cancels rather than allowing"
        );
    }

    #[test]
    fn the_client_half_confines_reads_and_writes_to_the_workspace() {
        let ws = temp_workspace();
        let root = ws.root();

        let inside = root.join("notes.txt");
        let write = WriteTextFileRequest::new("s", inside.clone(), "body");
        write_text_file(&root, &write).expect("a write inside the workspace is allowed");

        let read = ReadTextFileRequest::new("s", inside);
        assert_eq!(
            read_text_file(&root, &read)
                .expect("a read inside the workspace is allowed")
                .content,
            "body"
        );

        let outside_read = ReadTextFileRequest::new("s", PathBuf::from("/etc/hosts"));
        assert!(
            read_text_file(&root, &outside_read).is_err(),
            "an absolute path outside the workspace is refused"
        );

        let sibling = root.parent().expect("a parent").join("sibling-escape.txt");
        let outside_write = WriteTextFileRequest::new("s", sibling, "x");
        assert!(
            write_text_file(&root, &outside_write).is_err(),
            "a write outside the workspace is refused"
        );

        let dotdot = root.join("..").join("escape.txt");
        let escape_write = WriteTextFileRequest::new("s", dotdot, "x");
        assert!(
            write_text_file(&root, &escape_write).is_err(),
            "a `..` escape from inside the workspace is refused"
        );
    }

    #[test]
    fn an_unfindable_harness_is_refused_before_it_runs() {
        let ws = temp_workspace();
        let spec = DshSpawn {
            program: "definitely-not-installed-dsh".to_string(),
            args: Vec::new(),
            env: Vec::new(),
            egress: Egress::Denied,
        };
        assert!(matches!(
            spawn_command(&spec, &ws.root()),
            Err(AcpError::Spawn(_))
        ));
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    #[test]
    fn a_findable_harness_builds_a_sandboxed_command() {
        let ws = temp_workspace();
        let spec = DshSpawn {
            program: "cat".to_string(),
            args: Vec::new(),
            env: Vec::new(),
            egress: Egress::Denied,
        };
        let command = spawn_command(&spec, &ws.root()).expect("cat is on PATH and sandboxable");
        let program = command.as_std().get_program().to_string_lossy().to_string();
        assert!(
            program.contains("sandbox-exec") || program.ends_with("cat"),
            "the harness is wrapped by the sandbox on macOS or execs under a confinement on Linux, never bare: {program}"
        );
    }

    fn permission_request() -> RequestPermissionRequest {
        serde_json::from_value(json!({
            "sessionId":"s",
            "toolCall":{"toolCallId":"tc-1","title":"Write file"},
            "options":[
                {"optionId":"once","name":"Allow once","kind":"allow_once"},
                {"optionId":"always","name":"Always allow","kind":"allow_always"},
                {"optionId":"no","name":"Reject","kind":"reject_once"}
            ]
        }))
        .expect("valid permission request")
    }

    #[tokio::test]
    async fn the_permission_round_trip_emits_a_card_and_carries_the_answer_back() {
        let store = SessionStore::new();
        let (session, _inbox) = store.create(
            "/tmp/w".to_string(),
            "http://x".to_string(),
            None,
            "dsh".to_string(),
            None,
        );
        session.set_policy(crate::approval::ApprovalPolicy::Writes);
        let (_backlog, mut events) = session.subscribe(None);
        let request = permission_request();

        let handler = request_permission(&session, &request);
        let answer = async {
            while !session.has_pending_permission() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            assert!(
                session.resolve_permission("tc-1", PermissionReply::Once),
                "the card registered under the tool call id the agent named"
            );
        };
        let (response, ()) = tokio::join!(handler, answer);

        match response.outcome {
            RequestPermissionOutcome::Selected(chosen) => {
                assert_eq!(chosen.option_id.0.to_string(), "once")
            }
            other => panic!("expected the once option, got {other:?}"),
        }

        let mut saw_card = false;
        while let Ok(logged) = events.try_recv() {
            if logged.event.type_tag() == "permission_request" {
                saw_card = true;
            }
        }
        assert!(
            saw_card,
            "the agent's permission request must reach the session log as a card"
        );
    }

    fn drain_events(events: &mut mpsc::Receiver<crate::session::LoggedEvent>) -> Vec<SessionEvent> {
        let mut out = Vec::new();
        while let Ok(logged) = events.try_recv() {
            out.push(logged.event);
        }
        out
    }

    fn tags(events: &[SessionEvent]) -> Vec<String> {
        events.iter().map(|e| e.type_tag().to_string()).collect()
    }

    fn parked_a_card(events: &[SessionEvent]) -> bool {
        tags(events).iter().any(|t| t == "permission_request")
    }

    fn ladder_request(
        tool_call: serde_json::Value,
        opts: serde_json::Value,
    ) -> RequestPermissionRequest {
        serde_json::from_value(json!({
            "sessionId": "s",
            "toolCall": tool_call,
            "options": opts,
        }))
        .expect("valid permission request")
    }

    fn dsh_session() -> (Arc<Session>, mpsc::Receiver<InboxMsg>) {
        let created = SessionStore::new().create(
            "/tmp/w".to_string(),
            "http://x".to_string(),
            None,
            "dsh".to_string(),
            None,
        );
        created
            .0
            .set_policy(crate::approval::ApprovalPolicy::Writes);
        created
    }

    #[tokio::test]
    async fn a_read_auto_allows_under_writes_with_no_card() {
        let (session, _inbox) = dsh_session();
        let (_backlog, mut events) = session.subscribe(None);
        let request = ladder_request(
            json!({"toolCallId": "tc-r", "kind": "read", "title": "Read notes"}),
            json!([
                {"optionId": "once", "name": "Allow once", "kind": "allow_once"},
                {"optionId": "always", "name": "Always", "kind": "allow_always"},
                {"optionId": "no", "name": "Reject", "kind": "reject_once"}
            ]),
        );

        let response = request_permission(&session, &request).await;
        match response.outcome {
            RequestPermissionOutcome::Selected(chosen) => assert_eq!(
                chosen.option_id.0.to_string(),
                "once",
                "a read the writes ladder never asks about auto-allows the allow-once option"
            ),
            other => panic!("expected an auto-allow selection, got {other:?}"),
        }
        assert!(
            !parked_a_card(&drain_events(&mut events)),
            "an auto-allowed read parks no card"
        );
    }

    #[tokio::test]
    async fn an_other_kind_parks_under_writes() {
        let (session, _inbox) = dsh_session();
        let (_backlog, mut events) = session.subscribe(None);
        let request = ladder_request(
            json!({"toolCallId": "tc-o", "kind": "other", "title": "Do a thing"}),
            json!([
                {"optionId": "once", "name": "Allow once", "kind": "allow_once"},
                {"optionId": "no", "name": "Reject", "kind": "reject_once"}
            ]),
        );

        let handler = request_permission(&session, &request);
        let answer = async {
            while !session.has_pending_permission() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            assert!(session.resolve_permission("tc-o", PermissionReply::Once));
        };
        let (response, ()) = tokio::join!(handler, answer);

        assert!(
            matches!(response.outcome, RequestPermissionOutcome::Selected(_)),
            "the answered card selects an option"
        );
        assert!(
            parked_a_card(&drain_events(&mut events)),
            "a side-effecting Other kind the ladder cannot classify parks a card under writes"
        );
    }

    #[tokio::test]
    async fn a_request_after_stop_is_rejected_not_auto_allowed() {
        let (session, _inbox) = dsh_session();
        let (_backlog, mut events) = session.subscribe(None);
        session.aborted.store(true, Ordering::SeqCst);
        let request = ladder_request(
            json!({"toolCallId": "tc-a", "kind": "read", "title": "Read notes"}),
            json!([
                {"optionId": "once", "name": "Allow once", "kind": "allow_once"},
                {"optionId": "no", "name": "Reject", "kind": "reject_once"}
            ]),
        );

        let response = request_permission(&session, &request).await;
        match response.outcome {
            RequestPermissionOutcome::Selected(chosen) => assert_eq!(
                chosen.option_id.0.to_string(),
                "no",
                "after Stop even a read is rejected, never auto-allowed"
            ),
            other => panic!("expected the reject option, got {other:?}"),
        }
        assert!(
            drain_events(&mut events).is_empty(),
            "a request refused after Stop parks no card"
        );
    }

    #[tokio::test]
    async fn an_auto_allow_with_no_allow_once_option_parks_a_card() {
        let (session, _inbox) = dsh_session();
        let (_backlog, mut events) = session.subscribe(None);
        let request = ladder_request(
            json!({"toolCallId": "tc-d", "kind": "read", "title": "Read notes"}),
            json!([
                {"optionId": "always", "name": "Always", "kind": "allow_always"},
                {"optionId": "no", "name": "Reject", "kind": "reject_once"}
            ]),
        );

        let handler = request_permission(&session, &request);
        let answer = async {
            while !session.has_pending_permission() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            assert!(session.resolve_permission("tc-d", PermissionReply::Reject));
        };
        let (response, ()) = tokio::join!(handler, answer);

        assert!(
            matches!(response.outcome, RequestPermissionOutcome::Selected(chosen) if chosen.option_id.0.to_string() == "no"),
            "the person's reject is honored through the parked card"
        );
        assert!(
            parked_a_card(&drain_events(&mut events)),
            "when the ladder does not ask but the harness offers no allow-once, the call is shown as a card rather than allow-always with no person behind it"
        );
    }

    fn usage_update(used: u64) -> SessionUpdate {
        serde_json::from_value(json!({"sessionUpdate": "usage_update", "used": used, "size": 100}))
            .expect("valid usage update")
    }

    fn plan_update(steps: usize) -> SessionUpdate {
        let entries: Vec<_> = (0..steps)
            .map(|i| json!({"content": format!("step {i}"), "priority": "medium", "status": "pending"}))
            .collect();
        serde_json::from_value(json!({"sessionUpdate": "plan", "entries": entries}))
            .expect("valid plan update")
    }

    fn mode_update(mode: &str) -> SessionUpdate {
        serde_json::from_value(
            json!({"sessionUpdate": "current_mode_update", "currentModeId": mode}),
        )
        .expect("valid mode update")
    }

    fn carrier_raw<'a>(events: &'a [SessionEvent], tag: &str) -> Option<&'a serde_json::Value> {
        events.iter().find_map(|event| match event {
            SessionEvent::Unrecognized(carrier) if carrier.type_tag == tag => Some(&carrier.raw),
            _ => None,
        })
    }

    #[test]
    fn high_churn_carriers_coalesce_to_the_latest_and_do_not_cross_turns() {
        let (session, _inbox) = dsh_session();
        let (_backlog, mut events) = session.subscribe(None);
        let sink = TurnSink::new(session.clone());
        let turn = MessageId("turn-1".to_string());

        sink.begin_turn();
        for used in [1u64, 2, 3] {
            sink.pump(&usage_update(used), &turn);
        }
        for steps in [1usize, 2] {
            sink.pump(&plan_update(steps), &turn);
        }
        sink.pump(&mode_update("plan"), &turn);

        let before = drain_events(&mut events);
        assert_eq!(
            tags(&before),
            vec!["acp_current_mode_update"],
            "a non-high-churn carrier is emitted at once; usage and plan are held for the turn boundary"
        );

        sink.flush();
        let after = drain_events(&mut events);
        assert_eq!(
            tags(&after),
            vec!["acp_plan", "acp_usage_update"],
            "the flush emits one carrier per high-churn tag, in deterministic sorted order"
        );
        assert_eq!(
            carrier_raw(&after, "acp_usage_update")
                .and_then(|raw| raw.get("used"))
                .and_then(serde_json::Value::as_u64),
            Some(3),
            "the surviving usage carrier is the latest revision, not the first"
        );
        assert_eq!(
            carrier_raw(&after, "acp_plan")
                .and_then(|raw| raw.get("entries"))
                .and_then(serde_json::Value::as_array)
                .map(Vec::len),
            Some(2),
            "the surviving plan carrier is the latest revision"
        );

        sink.pump(&usage_update(9), &turn);
        sink.begin_turn();
        let carried = drain_events(&mut events);
        assert_eq!(
            tags(&carried),
            vec!["acp_usage_update"],
            "a carrier pumped after a turn's flush is emitted at the next boundary, never dropped"
        );
        assert_eq!(
            carrier_raw(&carried, "acp_usage_update")
                .and_then(|raw| raw.get("used"))
                .and_then(serde_json::Value::as_u64),
            Some(9),
            "the straggler that reaches the next boundary is the last one pumped"
        );

        let next_turn = MessageId("turn-2".to_string());
        sink.pump(&usage_update(11), &next_turn);
        sink.flush();
        let second = drain_events(&mut events);
        assert_eq!(
            carrier_raw(&second, "acp_usage_update")
                .and_then(|raw| raw.get("used"))
                .and_then(serde_json::Value::as_u64),
            Some(11),
            "the next turn's carrier is its own latest, so a carrier never crosses into the wrong turn's content"
        );
        assert!(
            drain_events(&mut events).is_empty(),
            "each boundary drains its buffer; nothing lingers to leak into a later turn"
        );
    }

    #[tokio::test]
    async fn an_operator_block_rule_denies_a_dsh_request() {
        let ruleset = crate::rules::Ruleset::from_json(
            r#"{"rules":[{"id":"no-exec","tool":"execute","verdict":"block","why":"no shells on the harness path"}]}"#,
        )
        .expect("valid ruleset");
        let store = SessionStore::new().with_rules(ruleset);
        let (session, _inbox) = store.create(
            "/tmp/w".to_string(),
            "http://x".to_string(),
            None,
            "dsh".to_string(),
            None,
        );
        session.set_policy(crate::approval::ApprovalPolicy::Writes);
        let (_backlog, mut events) = session.subscribe(None);
        let request = ladder_request(
            json!({"toolCallId": "tc-x", "kind": "execute", "title": "Run script"}),
            json!([
                {"optionId": "once", "name": "Allow once", "kind": "allow_once"},
                {"optionId": "no", "name": "Reject", "kind": "reject_once"}
            ]),
        );

        let response = request_permission(&session, &request).await;
        match response.outcome {
            RequestPermissionOutcome::Selected(chosen) => assert_eq!(
                chosen.option_id.0.to_string(),
                "no",
                "an operator rule that blocks the ACP kind vocabulary denies the call via the reject option"
            ),
            other => panic!("expected a reject selection, got {other:?}"),
        }
        assert!(
            !parked_a_card(&drain_events(&mut events)),
            "a rule-blocked call is denied outright, never parked as a card"
        );
    }

    #[tokio::test]
    async fn a_declared_read_is_gated_by_whether_its_location_leaves_the_workspace() {
        let (session, _inbox) = dsh_session();
        let (_backlog, mut events) = session.subscribe(None);

        let inside = ladder_request(
            json!({
                "toolCallId": "tc-in",
                "kind": "read",
                "title": "Read",
                "locations": [{"path": "/tmp/w/notes.txt"}]
            }),
            json!([
                {"optionId": "once", "name": "Allow once", "kind": "allow_once"},
                {"optionId": "no", "name": "Reject", "kind": "reject_once"}
            ]),
        );
        match request_permission(&session, &inside).await.outcome {
            RequestPermissionOutcome::Selected(chosen) => assert_eq!(
                chosen.option_id.0.to_string(),
                "once",
                "a declared read whose location stays in the workspace auto-allows under writes"
            ),
            other => panic!("expected an auto-allow selection, got {other:?}"),
        }
        assert!(
            !parked_a_card(&drain_events(&mut events)),
            "the inside read parks no card"
        );

        let outside = ladder_request(
            json!({
                "toolCallId": "tc-out",
                "kind": "read",
                "title": "Read",
                "locations": [{"path": "/etc/passwd"}]
            }),
            json!([
                {"optionId": "once", "name": "Allow once", "kind": "allow_once"},
                {"optionId": "no", "name": "Reject", "kind": "reject_once"}
            ]),
        );
        let handler = request_permission(&session, &outside);
        let answer = async {
            while !session.has_pending_permission() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            assert!(session.resolve_permission("tc-out", PermissionReply::Once));
        };
        let (_response, ()) = tokio::join!(handler, answer);
        assert!(
            parked_a_card(&drain_events(&mut events)),
            "a declared read whose location leaves the workspace is side-effecting under writes and parks"
        );
    }

    async fn fake_agent<T>(transport: T)
    where
        T: ConnectTo<Agent> + 'static,
    {
        fn text_chunk(text: &str) -> SessionUpdate {
            serde_json::from_value(json!({
                "sessionUpdate":"agent_message_chunk",
                "content":{"type":"text","text":text}
            }))
            .expect("valid chunk")
        }
        fn tool_completed(id: &str, title: &str) -> SessionUpdate {
            serde_json::from_value(json!({
                "sessionUpdate":"tool_call",
                "toolCallId":id,
                "title":title,
                "status":"completed"
            }))
            .expect("valid tool call")
        }

        let _ = Agent
            .builder()
            .name("fake-dsh")
            .on_receive_request(
                async move |request: InitializeRequest, responder, _cx| {
                    responder.respond(
                        InitializeResponse::new(request.protocol_version)
                            .agent_capabilities(AgentCapabilities::new()),
                    )
                },
                agent_client_protocol::on_receive_request!(),
            )
            .on_receive_request(
                async move |_request: NewSessionRequest, responder, _cx| {
                    responder.respond(NewSessionResponse::new("sess-fake"))
                },
                agent_client_protocol::on_receive_request!(),
            )
            .on_receive_request(
                async move |request: PromptRequest, responder, cx: ConnectionTo<Client>| {
                    let id = request.session_id.clone();
                    cx.send_notification(SessionNotification::new(id.clone(), text_chunk("hi")))?;
                    cx.send_notification(SessionNotification::new(
                        id,
                        tool_completed("tc-9", "Read file"),
                    ))?;
                    responder.respond(PromptResponse::new(AcpStop::EndTurn))
                },
                agent_client_protocol::on_receive_request!(),
            )
            .on_receive_dispatch(
                async move |message: agent_client_protocol::Dispatch, cx: ConnectionTo<Client>| {
                    message.respond_with_error(
                        agent_client_protocol::util::internal_error("unhandled"),
                        cx,
                    )
                },
                agent_client_protocol::on_receive_dispatch!(),
            )
            .connect_to(transport)
            .await;
    }

    #[tokio::test]
    async fn a_dsh_session_streams_a_turn_end_to_end() {
        let ws = temp_workspace();
        let root = ws.root();
        let store = SessionStore::new();
        let (session, inbox) = store.create_owned(
            None,
            root.to_string_lossy().to_string(),
            "http://x".to_string(),
            None,
            "dsh".to_string(),
            None,
        );
        session.set_policy(crate::approval::ApprovalPolicy::Writes);
        let (_backlog, mut events) = session.subscribe(None);
        assert!(session.enqueue("hello".to_string()));

        let (client_io, agent_io) = tokio::io::duplex(1 << 16);
        let (client_read, client_write) = tokio::io::split(client_io);
        let (agent_read, agent_write) = tokio::io::split(agent_io);
        let client_transport = ByteStreams::new(client_write.compat_write(), client_read.compat());
        let agent_transport = ByteStreams::new(agent_write.compat_write(), agent_read.compat());

        let client = run_client(session.clone(), inbox, client_transport, root);
        let agent = fake_agent(agent_transport);
        let control = async {
            let mut tags = Vec::new();
            while let Some(logged) = events.recv().await {
                if let SessionEvent::MessageDelta(delta) = &logged.event {
                    assert_eq!(delta.text, "hi", "the agent's answer chunk reached the log");
                }
                let tag = logged.event.type_tag().to_string();
                let done = tag == "done";
                tags.push(tag);
                if done {
                    break;
                }
            }
            session.shutdown();
            tags
        };

        let settled = tokio::time::timeout(Duration::from_secs(10), async {
            tokio::select! {
                both = async { tokio::join!(client, control) } => both,
                _ = agent => unreachable!("the fake agent must not exit before the client closes"),
            }
        })
        .await
        .expect("the dsh session settled within the timeout");

        let (client_result, tags) = settled;
        client_result.expect("the client ran to a clean close");
        for expected in [
            "turn_accepted",
            "message_start",
            "message_delta",
            "tool_call_start",
            "tool_call_end",
            "message_end",
            "done",
        ] {
            assert!(
                tags.contains(&expected.to_string()),
                "the driver must emit {expected}; saw {tags:?}"
            );
        }
    }
}
