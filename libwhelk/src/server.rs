use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub use whelk_core::event::{
    Channel, ErrorReason, PermissionRequest, Role, SessionError, SessionEvent, StopReason,
};
pub use whelk_server_client::chat::TurnAnswer;
pub use whelk_server_client::HubStreamEnd as ServerError;

use whelk_core::session_tail::TailStopReason;
use whelk_server_client::chat::Update;
use whelk_server_client::session::{self, AgentUpdate};

pub const FROM_START: i64 = session::FRESH;

#[derive(Debug, Clone)]
pub struct Server {
    base_url: String,
    token: Option<String>,
}

#[derive(Debug, Clone)]
pub struct WorkRequest {
    workspace: String,
    model: String,
    prompt: String,
    system_prompt: Option<String>,
    policy: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Work {
    server: Server,
    id: String,
    cursor: Arc<Mutex<i64>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Model {
    pub id: String,
    pub cloud: bool,
}

#[derive(Debug, Clone)]
pub struct ChatRequest {
    model: String,
    system: Option<String>,
    messages: Vec<(Role, String)>,
    images: Vec<String>,
    conversation: Option<String>,
}

pub struct Chat {
    updates: Receiver<Update>,
    finished: bool,
    answer: Option<TurnAnswer>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ChatResult {
    pub text: String,
    pub stop_reason: Option<StopReason>,
    pub error: Option<SessionError>,
    pub answered_by: Option<TurnAnswer>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct WorkResult {
    pub text: String,
    pub stop_reason: Option<StopReason>,
    pub error: Option<SessionError>,
}

/// A remote coding run: the server clones a repo, runs its agent on its own
/// hosted model in an ephemeral sandbox, and returns the edited tree as a
/// diff. The server never pushes.
#[derive(Debug, Clone)]
pub struct Run {
    server: Server,
    id: String,
    cursor: Arc<Mutex<i64>>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct RunResult {
    pub diff: String,
    /// One of `done`, `budget`, `time`, `error`.
    pub stop_reason: String,
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    pub iterations: u64,
    pub error: Option<SessionError>,
}

pub struct Follow {
    updates: Receiver<AgentUpdate>,
    written: Sender<bool>,
    pending: VecDeque<String>,
    finished: bool,
    cursor: Arc<Mutex<i64>>,
    stop: Arc<AtomicBool>,
}

impl Server {
    pub fn new(base_url: impl Into<String>, token: Option<String>) -> Self {
        Server {
            base_url: base_url.into(),
            token: token.filter(|token| !token.trim().is_empty()),
        }
    }

    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    pub fn start_work(&self, request: &WorkRequest) -> Result<Work, ServerError> {
        let id = whelk_server_client::create_session_with_policy(
            &self.base_url,
            self.token(),
            None,
            &request.workspace,
            &request.model,
            None,
            request.system_prompt.as_deref(),
            request.policy.as_deref(),
            whelk_core::server_kind::session_path(whelk_core::server_kind::KIND_WHELK_HUB),
        )?;
        let work = self.resume(id, FROM_START);
        if let Err(refused) = work.send(&request.prompt) {
            let _ = work.end();
            return Err(refused);
        }
        Ok(work)
    }

    /// Start a remote coding run from a config: `{ git, clone?, mcp?,
    /// egress_allowlist?, model?, agent?, platform?, task, budget }`. The server clones
    /// the repo, arms an unattended loop, and runs its own agent on its own
    /// hosted model. The caller follows the run and reads the result.
    pub fn start_run(&self, config: &serde_json::Value) -> Result<Run, ServerError> {
        let mut session_body = serde_json::Map::new();
        for key in [
            "git",
            "clone",
            "mcp",
            "egress_allowlist",
            "model",
            "model_endpoint",
            "agent",
            "platform",
        ] {
            if let Some(value) = config.get(key) {
                session_body.insert(key.to_string(), value.clone());
            }
        }
        let id = whelk_server_client::create_run(
            &self.base_url,
            self.token(),
            None,
            &serde_json::Value::Object(session_body),
            whelk_core::server_kind::session_path(whelk_core::server_kind::KIND_WHELK_HUB),
        )?;
        let run = Run {
            server: self.clone(),
            id,
            cursor: Arc::new(Mutex::new(FROM_START)),
        };
        let budget = config.get("budget");
        let field = |name: &str| budget.and_then(|b| b.get(name)).and_then(|v| v.as_u64());
        let max_iterations = field("max_iterations").unwrap_or(0) as u32;
        let task = config.get("task").and_then(|v| v.as_str()).unwrap_or("");
        if let Err(refused) = whelk_server_client::arm_run_loop(
            &self.base_url,
            self.token(),
            None,
            &run.id,
            task,
            max_iterations,
            field("max_spend_micros"),
            field("max_tokens"),
        ) {
            let _ = run.end();
            return Err(refused);
        }
        Ok(run)
    }

    pub fn models(&self) -> Result<Vec<Model>, ServerError> {
        Ok(
            whelk_server_client::served_routes_probe(&self.base_url, self.token())?
                .into_iter()
                .map(|served| Model {
                    id: served.id,
                    cloud: served.cloud,
                })
                .collect(),
        )
    }

    pub fn chat(&self, request: &ChatRequest) -> Chat {
        let id = format!("{:x}", now_nanos());
        let updates = whelk_server_client::chat::send(
            self.base_url.clone(),
            request.model.clone(),
            self.token.clone(),
            format!("a{id}"),
            request.system.clone(),
            request.messages.clone(),
            request.images.clone(),
            request
                .conversation
                .clone()
                .unwrap_or_else(|| format!("libwhelk-{id}")),
            "generic".to_string(),
            None,
        );
        Chat {
            updates,
            finished: false,
            answer: None,
        }
    }

    pub fn resume(&self, id: impl Into<String>, cursor: i64) -> Work {
        Work {
            server: self.clone(),
            id: id.into(),
            cursor: Arc::new(Mutex::new(cursor)),
        }
    }

    fn token(&self) -> Option<&str> {
        self.token.as_deref()
    }
}

impl WorkRequest {
    pub fn new(
        workspace: impl Into<String>,
        model: impl Into<String>,
        prompt: impl Into<String>,
    ) -> Self {
        WorkRequest {
            workspace: workspace.into(),
            model: model.into(),
            prompt: prompt.into(),
            system_prompt: None,
            policy: None,
        }
    }

    pub fn system_prompt(mut self, prompt: impl Into<String>) -> Self {
        self.system_prompt = Some(prompt.into());
        self
    }

    pub fn policy(mut self, policy: impl Into<String>) -> Self {
        self.policy = Some(policy.into());
        self
    }
}

impl ChatRequest {
    pub fn new(model: impl Into<String>) -> Self {
        ChatRequest {
            model: model.into(),
            system: None,
            messages: Vec::new(),
            images: Vec::new(),
            conversation: None,
        }
    }

    pub fn system(mut self, prompt: impl Into<String>) -> Self {
        self.system = Some(prompt.into());
        self
    }

    pub fn user(mut self, text: impl Into<String>) -> Self {
        self.messages.push((Role::User, text.into()));
        self
    }

    pub fn assistant(mut self, text: impl Into<String>) -> Self {
        self.messages.push((Role::Assistant, text.into()));
        self
    }

    pub fn image(mut self, data_url: impl Into<String>) -> Self {
        self.images.push(data_url.into());
        self
    }

    pub fn conversation(mut self, id: impl Into<String>) -> Self {
        self.conversation = Some(id.into());
        self
    }
}

impl Chat {
    pub fn answered_by(&self) -> Option<&TurnAnswer> {
        self.answer.as_ref()
    }

    pub fn result(mut self) -> ChatResult {
        let mut transcript = Transcript::default();
        for event in self.by_ref() {
            transcript.record(&event);
        }
        ChatResult {
            text: transcript.text,
            stop_reason: transcript.stop_reason,
            error: transcript.error,
            answered_by: self.answer,
        }
    }
}

impl Iterator for Chat {
    type Item = SessionEvent;

    fn next(&mut self) -> Option<Self::Item> {
        while !self.finished {
            match self.updates.recv() {
                Ok(Update::Event(json)) => {
                    if let Ok(event) = serde_json::from_str::<SessionEvent>(&json) {
                        return Some(event);
                    }
                }
                Ok(Update::Answered(answer)) => self.answer = Some(answer),
                Ok(Update::Failed(_) | Update::Queued | Update::Reconnecting(_)) => {}
                Ok(Update::Done) | Err(_) => self.finished = true,
            }
        }
        None
    }
}

impl Work {
    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn cursor(&self) -> i64 {
        *self
            .cursor
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn send(&self, text: &str) -> Result<(), ServerError> {
        whelk_server_client::send_turn(
            &self.server.base_url,
            self.server.token(),
            None,
            &self.id,
            text,
            &[],
            None,
        )
        .map(|_| ())
    }

    pub fn set_model(&self, model: &str) -> Result<(), ServerError> {
        whelk_server_client::set_session_model(
            &self.server.base_url,
            self.server.token(),
            None,
            &self.id,
            model,
        )
    }

    pub fn follow(&self) -> Follow {
        let (updates, receiver) = channel();
        let (written, written_receiver) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let server = self.server.clone();
        let id = self.id.clone();
        let since = self.cursor();
        let driver_stop = Arc::clone(&stop);
        std::thread::spawn(move || {
            session::drive_until(
                server.base_url,
                server.token,
                None,
                id,
                since,
                updates,
                written_receiver,
                now_millis,
                driver_stop,
            );
        });
        Follow {
            updates: receiver,
            written,
            pending: VecDeque::new(),
            finished: false,
            cursor: Arc::clone(&self.cursor),
            stop,
        }
    }

    pub fn answer(&self, request_id: &str, option_id: &str) -> Result<(), ServerError> {
        whelk_server_client::answer_permission(
            &self.server.base_url,
            self.server.token(),
            None,
            &self.id,
            request_id,
            option_id,
        )
    }

    pub fn cancel(&self) -> Result<(), ServerError> {
        whelk_server_client::abort_turn(&self.server.base_url, self.server.token(), None, &self.id)
    }

    pub fn end(&self) -> Result<(), ServerError> {
        whelk_server_client::end_session(&self.server.base_url, self.server.token(), None, &self.id)
            .map(|_| ())
    }
}

/// Map the loop's exit to the four run stop reasons the contract names.
fn run_stop_reason(last_exit: Option<&str>) -> String {
    match last_exit {
        Some("done") => "done",
        Some("budget_exhausted" | "spend_exhausted") => "budget",
        Some("timed_out") => "time",
        _ => "error",
    }
    .to_string()
}

impl Run {
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Follow the run's events as they arrive, for observable progress.
    pub fn follow(&self) -> Follow {
        let (updates, receiver) = channel();
        let (written, written_receiver) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let server = self.server.clone();
        let id = self.id.clone();
        let since = *self.cursor.lock().unwrap_or_else(|p| p.into_inner());
        let driver_stop = Arc::clone(&stop);
        std::thread::spawn(move || {
            session::drive_until(
                server.base_url,
                server.token,
                None,
                id,
                since,
                updates,
                written_receiver,
                now_millis,
                driver_stop,
            );
        });
        Follow {
            updates: receiver,
            written,
            pending: VecDeque::new(),
            finished: false,
            cursor: Arc::clone(&self.cursor),
            stop,
        }
    }

    /// Cancel the run. The loop ends and the sandbox is torn down.
    pub fn cancel(&self) -> Result<(), ServerError> {
        whelk_server_client::abort_turn(&self.server.base_url, self.server.token(), None, &self.id)
    }

    /// End the session: drop the grants, tear the sandbox down, sweep the clone.
    pub fn end(&self) -> Result<(), ServerError> {
        whelk_server_client::end_session(&self.server.base_url, self.server.token(), None, &self.id)
            .map(|_| ())
    }

    /// The run's current result: the diff, the metering and the stop reason.
    pub fn result(&self) -> Result<RunResult, ServerError> {
        let status = whelk_server_client::loop_status_raw(
            &self.server.base_url,
            self.server.token(),
            None,
            &self.id,
        )?;
        let number = |key: &str| status.get(key).and_then(|v| v.as_u64()).unwrap_or(0);
        let diff =
            whelk_server_client::diff(&self.server.base_url, self.server.token(), None, &self.id)?;
        Ok(RunResult {
            diff,
            stop_reason: run_stop_reason(status.get("last_exit").and_then(|v| v.as_str())),
            prompt_tokens: number("prompt_tokens"),
            completion_tokens: number("completion_tokens"),
            iterations: number("iterations"),
            error: None,
        })
    }

    /// Wait for the unattended loop to finish, then read the result. The
    /// session is left open, so the caller ends it when it is done.
    pub fn wait_result(&self) -> Result<RunResult, ServerError> {
        loop {
            let status = whelk_server_client::loop_status_raw(
                &self.server.base_url,
                self.server.token(),
                None,
                &self.id,
            )?;
            let active = status
                .get("active")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let ended = status.get("last_exit").and_then(|v| v.as_str()).is_some();
            if !active && ended {
                break;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        self.result()
    }

    /// Wait for the run to finish, read the result, then end the session. The
    /// server never pushes.
    pub fn into_result(self) -> Result<RunResult, ServerError> {
        let result = self.wait_result();
        let _ = self.end();
        result
    }
}

impl Follow {
    pub fn result(self) -> Result<WorkResult, ServerError> {
        let mut transcript = Transcript::default();
        for event in self {
            transcript.record(&event?);
        }
        Ok(WorkResult {
            text: transcript.text,
            stop_reason: transcript.stop_reason,
            error: transcript.error,
        })
    }

    fn next_update(&mut self) -> Option<Result<(), ServerError>> {
        match self.updates.recv() {
            Ok(AgentUpdate::Write { events, cursor }) => {
                self.pending.extend(events);
                if let Some(cursor) = cursor {
                    *self
                        .cursor
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner()) = cursor;
                }
                let _ = self.written.send(true);
                Some(Ok(()))
            }
            Ok(AgentUpdate::Reconnecting { .. } | AgentUpdate::Connected) => Some(Ok(())),
            Ok(AgentUpdate::Stopped { transport, tail }) => {
                self.finished = true;
                Some(Err(stopped(transport, tail)))
            }
            Err(_) => {
                self.finished = true;
                None
            }
        }
    }
}

impl Iterator for Follow {
    type Item = Result<SessionEvent, ServerError>;

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            if let Some(json) = self.pending.pop_front() {
                let Ok(event) = serde_json::from_str::<SessionEvent>(&json) else {
                    self.finished = true;
                    return Some(Err(ServerError::ServerAnswerUnreadable));
                };
                if matches!(event, SessionEvent::Done) {
                    self.finished = true;
                    self.pending.clear();
                }
                return Some(Ok(event));
            }
            if self.finished {
                self.stop.store(true, Ordering::Relaxed);
                return None;
            }
            match self.next_update()? {
                Ok(()) => continue,
                Err(end) => return Some(Err(end)),
            }
        }
    }
}

impl Drop for Follow {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

#[derive(Default)]
struct Transcript {
    assistant: Vec<String>,
    text: String,
    stop_reason: Option<StopReason>,
    error: Option<SessionError>,
}

impl Transcript {
    fn record(&mut self, event: &SessionEvent) {
        match event {
            SessionEvent::MessageStart(start) if start.role == Role::Assistant => {
                self.assistant.push(start.message_id.0.clone());
            }
            SessionEvent::MessageDelta(delta)
                if delta.channel == Channel::Text
                    && self.assistant.contains(&delta.message_id.0) =>
            {
                self.text.push_str(&delta.text);
            }
            SessionEvent::MessageEnd(end) if self.assistant.contains(&end.message_id.0) => {
                self.stop_reason = Some(end.stop_reason);
            }
            SessionEvent::Error(error) => self.error = Some(error.clone()),
            _ => {}
        }
    }
}

fn stopped(transport: Option<ServerError>, tail: Option<TailStopReason>) -> ServerError {
    match (transport, tail) {
        (Some(end), _) if end != ServerError::Closed => end,
        (_, Some(TailStopReason::HubUnreachable)) => ServerError::Unreachable {
            detail: TailStopReason::HubUnreachable.sentence().to_string(),
        },
        (_, Some(_)) => ServerError::ServerAnswerUnreadable,
        (end, None) => end.unwrap_or(ServerError::Closed),
    }
}

fn now_nanos() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos())
        .unwrap_or(0)
}

fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as u64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    use whelk_server_client::fake::{Answer, FakeHub};

    fn turn() -> Vec<serde_json::Value> {
        vec![
            serde_json::json!({"type": "message_start", "message_id": "u1", "role": "user"}),
            serde_json::json!({"type": "message_delta", "message_id": "u1", "channel": "text", "text": "list the files"}),
            serde_json::json!({"type": "message_end", "message_id": "u1", "stop_reason": "natural"}),
            serde_json::json!({"type": "message_start", "message_id": "a1", "role": "assistant"}),
            serde_json::json!({"type": "message_delta", "message_id": "a1", "channel": "reasoning", "text": "think"}),
            serde_json::json!({"type": "message_delta", "message_id": "a1", "channel": "text", "text": "Two "}),
            serde_json::json!({"type": "message_delta", "message_id": "a1", "channel": "text", "text": "files."}),
            serde_json::json!({"type": "message_end", "message_id": "a1", "stop_reason": "natural"}),
            serde_json::json!({"type": "done"}),
            serde_json::json!({"type": "message_start", "message_id": "a2", "role": "assistant"}),
        ]
    }

    #[test]
    fn a_work_session_starts_with_the_prompt_as_its_first_turn() {
        let hub = FakeHub::whelk_server(&["whelk/code"], turn());
        let server = Server::new(hub.base_url(), Some("token".to_string()));

        let work = server
            .start_work(
                &WorkRequest::new("~/src/app", "whelk/code", "list the files").policy("writes"),
            )
            .expect("starts");

        assert_eq!(work.id(), "ses_1");
        let created = hub
            .wait_for(Duration::from_secs(5), |seen| seen.route() == "/session")
            .expect("a session was created");
        assert_eq!(created.json()["workspace"], "~/src/app");
        assert_eq!(created.json()["model"], "whelk/code");
        assert_eq!(created.json()["policy"], "writes");
        let turn = hub
            .wait_for(Duration::from_secs(5), |seen| {
                seen.route() == "/session/ses_1/message"
            })
            .expect("the prompt was sent");
        assert_eq!(turn.json()["text"], "list the files");
    }

    #[test]
    fn following_a_session_ends_at_the_end_of_its_turn() {
        let hub = FakeHub::whelk_server(&["whelk/code"], turn());
        let work = Server::new(hub.base_url(), None).resume("ses_1", FROM_START);

        let tags: Vec<String> = work
            .follow()
            .map(|event| event.expect("decodes").type_tag().to_string())
            .collect();

        assert_eq!(tags.len(), 9);
        assert_eq!(tags.last().map(String::as_str), Some("done"));
    }

    #[test]
    fn the_result_is_the_assistant_text_and_its_stop_reason() {
        let hub = FakeHub::whelk_server(&["whelk/code"], turn());
        let work = Server::new(hub.base_url(), None).resume("ses_1", FROM_START);

        let result = work.follow().result().expect("a result");

        assert_eq!(result.text, "Two files.");
        assert_eq!(result.stop_reason, Some(StopReason::Natural));
        assert_eq!(result.error, None);
    }

    #[test]
    fn a_turn_that_failed_carries_the_error_in_its_result() {
        let hub = FakeHub::whelk_server(
            &["whelk/code"],
            vec![
                serde_json::json!({"type": "error", "code": "server", "message": "The model stopped answering."}),
                serde_json::json!({"type": "done"}),
            ],
        );
        let work = Server::new(hub.base_url(), None).resume("ses_1", FROM_START);

        let result = work.follow().result().expect("a result");

        assert_eq!(
            result.error.map(|error| error.message),
            Some("The model stopped answering.".to_string())
        );
    }

    #[test]
    fn cancel_stops_the_turn_and_end_tears_the_session_down() {
        let hub = FakeHub::start(|seen| match (seen.method.as_str(), seen.route()) {
            ("POST", "/session/ses_1/abort") => Answer::ok(serde_json::json!({})),
            ("DELETE", "/session/ses_1") => Answer::ok(serde_json::json!({"torn_down": true})),
            _ => Answer::Json(404, serde_json::json!({"error": "no route"})),
        });
        let work =
            Server::new(hub.base_url(), Some("token".to_string())).resume("ses_1", FROM_START);

        work.cancel().expect("cancels");
        work.end().expect("ends");

        let routes: Vec<String> = hub
            .seen()
            .iter()
            .map(|seen| seen.route().to_string())
            .collect();
        assert_eq!(routes, ["/session/ses_1/abort", "/session/ses_1"]);
    }

    #[test]
    fn a_second_follow_starts_where_the_first_ended() {
        let hub = FakeHub::whelk_server(&["whelk/code"], turn());
        let work = Server::new(hub.base_url(), None).resume("ses_1", FROM_START);

        work.follow().result().expect("a result");
        let ended_at = work.cursor();
        let _second = work.follow();

        assert!(
            ended_at >= 9,
            "the cursor reached the done event, at {ended_at}"
        );
        let resumed = hub
            .wait_for(Duration::from_secs(5), |seen| {
                seen.route() == "/events" && seen.query("since").as_deref() != Some("-1")
            })
            .expect("the second follow subscribed");
        assert_eq!(resumed.query("since"), Some(ended_at.to_string()));
    }

    #[test]
    fn a_prompt_the_server_refused_leaves_no_session_behind() {
        let hub = FakeHub::start(|seen| match (seen.method.as_str(), seen.route()) {
            ("GET", "/app") => {
                Answer::ok(serde_json::json!({"protocol": whelk_server_client::PROTOCOL}))
            }
            ("POST", "/session") => Answer::ok(serde_json::json!({"session_id": "ses_1"})),
            ("DELETE", "/session/ses_1") => Answer::ok(serde_json::json!({"torn_down": true})),
            _ => Answer::Json(500, serde_json::json!({"error": "the model is not loaded"})),
        });
        let server = Server::new(hub.base_url(), None);

        let refused = server
            .start_work(&WorkRequest::new("~", "whelk/code", "hello"))
            .expect_err("refused");

        assert_eq!(refused.said().as_deref(), Some("the model is not loaded"));
        assert!(hub
            .wait_for(Duration::from_secs(5), |seen| seen.method == "DELETE")
            .is_some());
    }

    #[test]
    fn an_undecodable_stream_is_not_called_unreachable() {
        assert_eq!(
            stopped(None, Some(TailStopReason::UndecodableFrame)),
            ServerError::ServerAnswerUnreadable
        );
        assert!(matches!(
            stopped(None, Some(TailStopReason::HubUnreachable)),
            ServerError::Unreachable { .. }
        ));
        assert_eq!(
            stopped(Some(ServerError::FrameTooLarge), None),
            ServerError::FrameTooLarge
        );
    }

    #[test]
    fn a_server_that_refuses_the_token_says_so() {
        let hub =
            FakeHub::start(|_| Answer::Json(401, serde_json::json!({"error": "unauthorized"})));
        let work =
            Server::new(hub.base_url(), Some("wrong".to_string())).resume("ses_1", FROM_START);

        let refused = work.cancel().expect_err("refused");

        assert_eq!(refused.reason(), Some(ErrorReason::ApiKeyRejected));
    }

    fn chat_hub() -> FakeHub {
        FakeHub::start(|seen| {
            match (seen.method.as_str(), seen.route()) {
            ("POST", "/v1/chat/completions") => Answer::Stream {
                frames: vec![
                    "data: {\"choices\":[{\"index\":0,\"delta\":{\"role\":\"assistant\",\"content\":\"Hi \"}}]}\n\n".to_string(),
                    "data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"there.\"},\"finish_reason\":\"stop\"}]}\n\n".to_string(),
                    "data: [DONE]\n\n".to_string(),
                ],
                hold: Duration::from_millis(0),
            },
            ("GET", "/v1/models") => Answer::ok(serde_json::json!({
                "data": [
                    { "id": "whelk/code", "whelk_exposure": "local" },
                    { "id": "lmstudio/qwen", "whelk_exposure": "local" },
                    { "id": "anthropic/claude", "whelk_exposure": "cloud" },
                ]
            })),
            _ => Answer::Json(404, serde_json::json!({ "error": "no route" })),
        }
        })
    }

    #[test]
    fn a_chat_streams_the_answer_and_its_result() {
        let hub = chat_hub();
        let server = Server::new(hub.base_url(), Some("token".to_string()));

        let result = server
            .chat(
                &ChatRequest::new("whelk/code")
                    .system("Review the diff.")
                    .user("diff --git a b"),
            )
            .result();

        assert_eq!(result.text, "Hi there.");
        assert_eq!(result.stop_reason, Some(StopReason::Natural));
        assert_eq!(result.error, None);
        let sent = hub
            .wait_for(Duration::from_secs(5), |seen| {
                seen.route() == "/v1/chat/completions"
            })
            .expect("a completion was asked for");
        assert_eq!(sent.bearer.as_deref(), Some("token"));
        let body = sent.json();
        assert_eq!(body["model"], "whelk/code");
        assert_eq!(body["stream"], true);
        assert_eq!(body["messages"][0]["role"], "system");
        assert_eq!(body["messages"][0]["content"], "Review the diff.");
        assert_eq!(body["messages"][1]["content"], "diff --git a b");
    }

    #[test]
    fn a_chat_the_server_refuses_carries_the_error() {
        let hub =
            FakeHub::start(|_| Answer::Json(401, serde_json::json!({ "error": "unauthorized" })));

        let result = Server::new(hub.base_url(), Some("wrong".to_string()))
            .chat(&ChatRequest::new("whelk/code").user("hello"))
            .result();

        let error = result.error.expect("an error");
        assert_eq!(error.message_key, Some(ErrorReason::ApiKeyRejected));
        assert!(result.text.is_empty());
    }

    #[test]
    fn the_models_include_the_routes_and_say_which_leave_the_network() {
        let hub = chat_hub();

        let models = Server::new(hub.base_url(), None).models().expect("models");

        assert_eq!(
            models,
            vec![
                Model {
                    id: "whelk/code".to_string(),
                    cloud: false
                },
                Model {
                    id: "lmstudio/qwen".to_string(),
                    cloud: false
                },
                Model {
                    id: "anthropic/claude".to_string(),
                    cloud: true
                },
            ]
        );
    }
}
