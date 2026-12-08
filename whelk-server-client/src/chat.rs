use std::io::Read;
use std::sync::mpsc;

use whelk_core::chat_resume::{ChatResume, ResumeDecision, RESUMABLE_HEADER, TURN_HEADER};
use whelk_core::event::{ErrorCode, ErrorReason, Role};
use whelk_core::stream_decoder::{ChatStreamDecoder, TurnOutcome};

pub enum Update {
    Event(String),
    Answered(TurnAnswer),
    Queued,
    Reconnecting(u32),
    Done,
    Failed(String),
}

pub enum Progress {
    Events(Vec<String>),
    Reconnecting(u32),
}

pub enum Ending {
    Read,
    Gone,
    Failed(String),
    Abandoned,
}

pub struct Resume {
    pub endpoint: String,
    pub key: Option<String>,
    pub turn: String,
}

impl Resume {
    pub fn offered(
        endpoint: &str,
        key: Option<&str>,
        turn: &str,
        resumable: Option<&str>,
    ) -> Option<Resume> {
        (resumable == Some("1") && whelk_core::chat_resume::valid_turn_id(turn)).then(|| Resume {
            endpoint: endpoint.to_string(),
            key: key.map(str::to_string),
            turn: turn.to_string(),
        })
    }

    pub fn cancel(&self) {
        let mut request = ureq::delete(&format!(
            "{}/chat/turns/{}",
            whelk_core::address::chat_base(&self.endpoint),
            self.turn
        ));
        if let Some(key) = self.key.as_deref().filter(|key| !key.is_empty()) {
            request = request.header("Authorization", &format!("Bearer {key}"));
        }
        let _ = request.call();
    }

    fn open(&self, path: &str) -> Result<Box<dyn Read + Send>, (bool, String)> {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .build()
            .into();
        let mut request = agent.get(&format!(
            "{}/{path}",
            whelk_core::address::chat_base(&self.endpoint)
        ));
        if let Some(key) = self.key.as_deref().filter(|key| !key.is_empty()) {
            request = request.header("Authorization", &format!("Bearer {key}"));
        }
        let response = request.call().map_err(|error| (false, error.to_string()))?;
        match response.status().as_u16() {
            200 => Ok(Box::new(response.into_body().into_reader())),
            404 | 410 => Err((true, "the server no longer holds the answer".to_string())),
            status => Err((false, format!("http status: {status}"))),
        }
    }
}

pub fn turn_header(turn: &str) -> Option<(&'static str, &str)> {
    whelk_core::chat_resume::valid_turn_id(turn).then_some((TURN_HEADER, turn))
}

pub fn resumable_header() -> &'static str {
    RESUMABLE_HEADER
}

pub fn queued_sentence() -> &'static str {
    "Waiting for the network. This message sends when the server can be reached."
}

pub fn wait_label(label: whelk_core::waiting::WaitLabel) -> &'static str {
    use whelk_core::waiting::WaitLabel;
    match label {
        WaitLabel::Send => "Send",
        WaitLabel::Post => "Post",
        WaitLabel::Push => "Push",
        WaitLabel::OpenPr => "Open a PR",
        WaitLabel::Merge => "Merge",
        WaitLabel::Fetch => "Fetch",
        WaitLabel::Answer => "Answer",
        WaitLabel::Approve => "Approve",
    }
}

pub fn is_waiting_sentence(text: &str) -> bool {
    text == queued_sentence() || text.starts_with("The connection dropped. Reconnecting")
}

pub fn post_when_reachable(
    make: &dyn Fn() -> ureq::RequestBuilder<ureq::typestate::WithBody>,
    body: &serde_json::Value,
    waiting: &mut dyn FnMut(bool) -> bool,
) -> Result<ureq::http::Response<ureq::Body>, Option<ureq::Error>> {
    let mut attempt = 0;
    loop {
        let error = match make().send_json(body) {
            Ok(response) => return Ok(response),
            Err(error) if offline(&error) => error,
            Err(error) => return Err(Some(error)),
        };
        let Some(wait) = whelk_core::chat_resume::queued_send_wait_millis(attempt) else {
            return Err(Some(error));
        };
        if !waiting(true) {
            return Err(None);
        }
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(wait);
        while std::time::Instant::now() < deadline {
            if !waiting(false) {
                return Err(None);
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        attempt += 1;
    }
}

fn offline(error: &ureq::Error) -> bool {
    use std::io::ErrorKind;
    match error {
        ureq::Error::HostNotFound | ureq::Error::Timeout(_) => true,
        ureq::Error::Io(error) => {
            matches!(
                error.kind(),
                ErrorKind::NetworkUnreachable
                    | ErrorKind::HostUnreachable
                    | ErrorKind::NetworkDown
                    | ErrorKind::NotConnected
                    | ErrorKind::TimedOut
            ) || error.to_string().starts_with("failed to lookup address")
        }
        _ => false,
    }
}

pub fn reconnecting_sentence(attempt: u32) -> String {
    format!(
        "The connection dropped. Reconnecting to the server to resume the answer (attempt {attempt})."
    )
}

pub fn read_answer(
    first: Box<dyn Read + Send>,
    resume: Option<Resume>,
    decoder: &ChatStreamDecoder,
    sink: &mut dyn FnMut(Progress) -> bool,
) -> Ending {
    let ending = follow_answer(first, resume.as_ref(), decoder, sink);
    if let (Ending::Abandoned, Some(resume)) = (&ending, &resume) {
        resume.cancel();
    }
    ending
}

fn follow_answer(
    first: Box<dyn Read + Send>,
    resume: Option<&Resume>,
    decoder: &ChatStreamDecoder,
    sink: &mut dyn FnMut(Progress) -> bool,
) -> Ending {
    let tracker = resume.map(|it| ChatResume::new(it.turn.clone()));
    let mut reader = first;
    loop {
        let (mut failure, clean) = match pump(&mut reader, decoder, tracker.as_ref(), sink) {
            Pumped::Abandoned => return Ending::Abandoned,
            Pumped::Ended if decoder.saw_done() || decoder.saw_finish_reason() => {
                return Ending::Read
            }
            Pumped::Ended => (String::new(), true),
            Pumped::Failed(error) => (error, false),
        };
        let (Some(tracker), Some(resume)) = (tracker.as_ref(), resume) else {
            return if clean {
                Ending::Read
            } else {
                Ending::Failed(failure)
            };
        };
        let mut clean = clean;
        reader = loop {
            let (path, attempt, after_millis) = match tracker.dropped(clean) {
                ResumeDecision::GiveUp if clean => return Ending::Read,
                ResumeDecision::GiveUp => return Ending::Failed(failure),
                ResumeDecision::Reconnect {
                    path,
                    attempt,
                    after_millis,
                } => (path, attempt, after_millis),
            };
            if !sink(Progress::Reconnecting(attempt)) {
                return Ending::Abandoned;
            }
            let deadline =
                std::time::Instant::now() + std::time::Duration::from_millis(after_millis);
            while std::time::Instant::now() < deadline {
                if !sink(Progress::Events(Vec::new())) {
                    return Ending::Abandoned;
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            match resume.open(&path) {
                Ok(reader) => break reader,
                Err((true, _)) => return Ending::Gone,
                Err((false, error)) => {
                    failure = error;
                    clean = false;
                }
            }
        };
    }
}

enum Pumped {
    Ended,
    Failed(String),
    Abandoned,
}

fn pump(
    reader: &mut Box<dyn Read + Send>,
    decoder: &ChatStreamDecoder,
    tracker: Option<&ChatResume>,
    sink: &mut dyn FnMut(Progress) -> bool,
) -> Pumped {
    let mut buffer = [0u8; 8192];
    loop {
        let read = match reader.read(&mut buffer) {
            Ok(0) => return Pumped::Ended,
            Ok(read) => read,
            Err(error) => return Pumped::Failed(error.to_string()),
        };
        if let Some(tracker) = tracker {
            tracker.received(read as u64);
        }
        if !sink(Progress::Events(decoder.push(buffer[..read].to_vec()))) {
            return Pumped::Abandoned;
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TurnAnswer {
    pub upstream: Option<String>,
    pub cloud: bool,
}

pub fn answer_from(exposure: Option<&str>, upstream: Option<&str>) -> Option<TurnAnswer> {
    let exposure = exposure?.trim();
    Some(TurnAnswer {
        upstream: upstream
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .map(str::to_string),
        cloud: exposure.eq_ignore_ascii_case("cloud"),
    })
}

#[allow(clippy::too_many_arguments)]
pub fn send(
    endpoint: String,
    model: String,
    key: Option<String>,
    message_id: String,
    system_prompt: Option<String>,
    messages: Vec<(Role, String)>,
    images: Vec<String>,
    conversation: String,
    dialect: String,
    reasoning_effort: Option<whelk_core::reasoning::ReasoningEffort>,
) -> mpsc::Receiver<Update> {
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let history: Vec<(String, String)> = messages
            .iter()
            .map(|(role, text)| {
                let role = if matches!(role, Role::User) {
                    "user"
                } else {
                    "assistant"
                };
                (role.to_string(), text.clone())
            })
            .collect();
        let body = whelk_core::openai_chat::history_body(
            &model,
            system_prompt.as_deref(),
            &history,
            &images,
            reasoning_effort,
            &dialect,
        );
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .build()
            .into();
        let make = || {
            let mut request = agent
                .post(&format!(
                    "{}/chat/completions",
                    whelk_core::address::chat_base(&endpoint)
                ))
                .header("X-Whelk-Conversation", &conversation);
            if let Some((zone, offset)) = crate::local_timezone() {
                request = request
                    .header("x-whelk-timezone", &zone)
                    .header("x-whelk-tz-offset-min", &offset.to_string());
            }
            if let Some((name, turn)) = turn_header(&message_id) {
                request = request.header(name, turn);
            }
            if let Some(key) = key.as_deref().filter(|key| !key.is_empty()) {
                request = request.header("Authorization", &format!("Bearer {key}"));
            }
            request
        };

        let decoder = ChatStreamDecoder::new(message_id.clone(), model.clone());
        let posted = post_when_reachable(&make, &body, &mut |queued| {
            !queued || sender.send(Update::Queued).is_ok()
        });
        let mut response = match posted {
            Ok(response) => response,
            Err(None) => return,
            Err(Some(error)) => {
                let (reason, code, sentence) = classify(&error, &endpoint);
                fail(
                    &sender,
                    &decoder,
                    reason,
                    code,
                    sentence,
                    Some(error.to_string()),
                );
                return;
            }
        };
        let status = response.status().as_u16();
        if status >= 400 {
            let body = response.body_mut().read_to_string().unwrap_or_default();
            let (reason, code, sentence) = classify_status(status, &body, &endpoint);
            fail(
                &sender,
                &decoder,
                reason,
                code,
                sentence,
                Some(format!("http status: {status}")),
            );
            return;
        }

        let header = |name: &str| {
            response
                .headers()
                .get(name)
                .and_then(|value| value.to_str().ok())
                .map(str::to_string)
        };
        if let Some(answer) = answer_from(
            header("x-whelk-exposure").as_deref(),
            header("x-whelk-upstream").as_deref(),
        ) {
            if sender.send(Update::Answered(answer)).is_err() {
                return;
            }
        }

        let resume = Resume::offered(
            &endpoint,
            key.as_deref(),
            &message_id,
            header(RESUMABLE_HEADER).as_deref(),
        );
        let ending = read_answer(
            Box::new(response.into_body().into_reader()),
            resume,
            &decoder,
            &mut |progress| match progress {
                Progress::Events(events) => send_all(&sender, events),
                Progress::Reconnecting(attempt) => {
                    sender.send(Update::Reconnecting(attempt)).is_ok()
                }
            },
        );
        match ending {
            Ending::Abandoned => return,
            Ending::Read => {}
            Ending::Gone => {
                if !send_all(&sender, decoder.finish_input()) {
                    return;
                }
                fail(
                    &sender,
                    &decoder,
                    ErrorReason::AnswerGone,
                    ErrorCode::Network,
                    whelk_core::event::sentence_for(ErrorReason::AnswerGone)
                        .unwrap_or_default()
                        .to_string(),
                    None,
                );
                return;
            }
            Ending::Failed(error) => {
                if !send_all(&sender, decoder.finish_input()) {
                    return;
                }
                fail(
                    &sender,
                    &decoder,
                    ErrorReason::ConnectionDropped,
                    ErrorCode::Network,
                    "The connection dropped mid-response. Your partial reply is saved.".to_string(),
                    Some(error),
                );
                return;
            }
        }
        if !send_all(&sender, decoder.finish_input()) {
            return;
        }

        match whelk_core::stream_decoder::turn_outcome(
            decoder.decoded_chunks(),
            decoder.saw_done(),
            decoder.saw_finish_reason(),
        ) {
            TurnOutcome::NotAChatStream => fail(
                &sender,
                &decoder,
                ErrorReason::NotAChatStream,
                ErrorCode::Decode,
                "The server answered but not with a chat stream. Double-check the address points at an OpenAI-compatible endpoint."
                    .to_string(),
                None,
            ),
            TurnOutcome::Dropped => fail(
                &sender,
                &decoder,
                ErrorReason::ConnectionDropped,
                ErrorCode::Network,
                "The connection dropped mid-response. Your partial reply is saved.".to_string(),
                None,
            ),
            TurnOutcome::Completed => {
                let _ = send_all(&sender, decoder.finish(TurnOutcome::Completed.as_finish().to_string()));
                let _ = sender.send(Update::Done);
            }
        }
    });
    receiver
}

fn classify(error: &ureq::Error, endpoint: &str) -> (ErrorReason, ErrorCode, String) {
    match error {
        ureq::Error::StatusCode(status) => classify_status(*status, "", endpoint),
        _ => (
            ErrorReason::ServerUnreachable,
            ErrorCode::Network,
            format!("Can't reach {endpoint}. Is it running, and is your VPN connected?"),
        ),
    }
}

pub fn classify_status(
    status: u16,
    body: &str,
    endpoint: &str,
) -> (ErrorReason, ErrorCode, String) {
    let said = server_sentence(body);
    match status {
        401 | 403 => (
            ErrorReason::ApiKeyRejected,
            ErrorCode::Auth,
            match &said {
                Some(said) => format!("{endpoint} refused the key: {said}"),
                None => format!("{endpoint} rejected the API key. Check it in server settings."),
            },
        ),
        404 => (
            ErrorReason::NoChatEndpoint,
            ErrorCode::Server,
            format!("No chat endpoint at {endpoint}. Is it an OpenAI-compatible server?"),
        ),
        429 => (
            ErrorReason::ServerErrorStatus,
            ErrorCode::RateLimited,
            match &said {
                Some(said) => format!("{endpoint} is rate-limiting requests: {said}"),
                None => format!(
                    "{endpoint} is rate-limiting requests (429). Wait a moment and send again."
                ),
            },
        ),
        500..=599 => (
            ErrorReason::ServerErrorStatus,
            ErrorCode::Server,
            match &said {
                Some(said) => format!("{endpoint} answered {status}: {said}"),
                None => format!(
                    "{endpoint} answered {status}. It is running and something in it failed; its own log says what."
                ),
            },
        ),
        _ => (
            ErrorReason::ServerErrorStatus,
            ErrorCode::Server,
            match &said {
                Some(said) => format!("{endpoint} answered {status}: {said}"),
                None => format!("{endpoint} answered {status}."),
            },
        ),
    }
}

pub fn server_sentence(body: &str) -> Option<String> {
    let text = body.trim();
    if text.is_empty() || text.len() > 2048 || text.starts_with('<') {
        return None;
    }
    let said = match serde_json::from_str::<serde_json::Value>(text) {
        Ok(value) => value
            .get("error")
            .and_then(|error| {
                error
                    .get("message")
                    .and_then(|m| m.as_str())
                    .or_else(|| error.as_str())
            })
            .map(str::to_string)?,
        Err(_) if text.starts_with('{') || text.starts_with('[') => return None,
        Err(_) => text.lines().next().unwrap_or_default().to_string(),
    };
    let said = said.trim().to_string();
    (said.contains(' ') && !said.starts_with('<')).then_some(said)
}

fn fail(
    sender: &mpsc::Sender<Update>,
    decoder: &ChatStreamDecoder,
    reason: ErrorReason,
    code: ErrorCode,
    fallback: String,
    underlying: Option<String>,
) {
    let event = whelk_core::event::error_event(
        reason,
        code,
        fallback.clone(),
        underlying,
        decoder.error_message_id(),
    );
    if let Ok(json) = serde_json::to_string(&event) {
        if !send_all(sender, vec![json]) {
            return;
        }
    }
    let _ = sender.send(Update::Failed(fallback));
    let _ = send_all(
        sender,
        decoder.finish(TurnOutcome::Dropped.as_finish().to_string()),
    );
    let _ = sender.send(Update::Done);
}

fn send_all(sender: &mpsc::Sender<Update>, events: Vec<String>) -> bool {
    for event in events {
        if sender.send(Update::Event(event)).is_err() {
            return false;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn types_from(receiver: mpsc::Receiver<Update>) -> Vec<String> {
        let mut kinds = Vec::new();
        while let Ok(update) = receiver.recv_timeout(std::time::Duration::from_secs(10)) {
            match update {
                Update::Event(json) => {
                    if let Ok(value) = serde_json::from_str::<serde_json::Value>(&json) {
                        if let Some(tag) = value.get("type").and_then(|it| it.as_str()) {
                            kinds.push(tag.to_string());
                        }
                    }
                }
                Update::Done => break,
                Update::Failed(_)
                | Update::Answered(_)
                | Update::Queued
                | Update::Reconnecting(_) => {}
            }
        }
        kinds
    }

    #[test]
    fn the_answers_head_says_whether_the_turn_left_the_network() {
        assert_eq!(
            answer_from(Some("cloud"), Some("anthropic")),
            Some(TurnAnswer {
                upstream: Some("anthropic".to_string()),
                cloud: true
            })
        );
        assert_eq!(
            answer_from(Some("local"), None),
            Some(TurnAnswer {
                upstream: None,
                cloud: false
            }),
            "a local turn is an answer too, so a badge from an earlier cloud turn comes down"
        );
        assert_eq!(
            answer_from(None, Some("box")),
            None,
            "a bare model server sends no exposure, and the status line says nothing"
        );
    }

    #[test]
    fn a_turn_sent_end_to_end_rests_on_an_accepted_tail() {
        let body = concat!(
            "data: {\"choices\":[{\"delta\":{\"content\":\"hi\"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n",
            "data: [DONE]\n\n",
        );
        let (base, _heard) = server_answering(body);
        let kinds = types_from(send(
            base,
            "m".to_string(),
            None,
            "a1".to_string(),
            None,
            vec![(Role::User, "hello".to_string())],
            Vec::new(),
            "c1".to_string(),
            "generic".to_string(),
            None,
        ));
        assert!(!kinds.is_empty(), "nothing arrived");
        let last = kinds.last().expect("a tail");
        assert!(
            whelk_core::log_repair::resting_tail_types()
                .iter()
                .any(|accepted| accepted == last),
            "the turn rests on {last:?}, which the fold does not accept. Got: {kinds:?}"
        );
    }

    #[test]
    fn a_stream_that_is_not_a_chat_stream_is_still_closed() {
        let (base, _heard) = server_answering("not an event stream at all\n");
        let kinds = types_from(send(
            base,
            "m".to_string(),
            None,
            "a1".to_string(),
            None,
            vec![(Role::User, "hello".to_string())],
            Vec::new(),
            "c1".to_string(),
            "generic".to_string(),
            None,
        ));
        assert!(kinds.contains(&"error".to_string()), "{kinds:?}");
        let last = kinds.last().expect("a tail");
        assert!(
            whelk_core::log_repair::resting_tail_types()
                .iter()
                .any(|accepted| accepted == last),
            "a failed turn rests on {last:?}. Got: {kinds:?}"
        );
    }

    fn server_answering(body: &'static str) -> (String, std::sync::mpsc::Receiver<String>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a port");
        let base = format!("http://{}", listener.local_addr().expect("an address"));
        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let Ok((mut socket, _)) = listener.accept() else {
                return;
            };
            use std::io::{Read, Write};
            let _ = socket.set_read_timeout(Some(std::time::Duration::from_secs(5)));
            let mut request = Vec::new();
            let mut scratch = [0u8; 512];
            let mut wanted: Option<usize> = None;
            loop {
                let read = socket.read(&mut scratch).unwrap_or(0);
                if read == 0 {
                    break;
                }
                request.extend_from_slice(&scratch[..read]);
                let text = String::from_utf8_lossy(&request);
                let Some(head_end) = text.find("\r\n\r\n") else {
                    continue;
                };
                if wanted.is_none() {
                    wanted = Some(
                        text[..head_end]
                            .lines()
                            .find_map(|line| {
                                let (name, value) = line.split_once(':')?;
                                name.eq_ignore_ascii_case("content-length")
                                    .then(|| value.trim().parse().ok())?
                            })
                            .unwrap_or(0),
                    );
                }
                if request.len() >= head_end + 4 + wanted.unwrap_or(0) {
                    break;
                }
            }
            let _ = sender.send(String::from_utf8_lossy(&request).to_string());
            let _ = socket.write_all(
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .as_bytes(),
            );
        });
        (base, receiver)
    }

    #[test]
    fn a_turn_sent_with_no_way_to_the_server_waits_in_the_queue() {
        let receiver = send(
            "http://whelk-test.invalid:1".to_string(),
            "m".to_string(),
            None,
            "a1".to_string(),
            None,
            vec![(Role::User, "hello".to_string())],
            Vec::new(),
            "c1".to_string(),
            "generic".to_string(),
            None,
        );
        let first = receiver
            .recv_timeout(std::time::Duration::from_secs(10))
            .expect("an update");
        assert!(matches!(first, Update::Queued), "the turn failed at once");
    }

    #[test]
    fn a_stream_cut_mid_reply_resumes_and_keeps_the_whole_answer() {
        let head = concat!(
            "data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"think\"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\"the first half, \"}}]}\n\ndata: {\"choi",
        );
        let rest = concat!(
            "ces\":[{\"delta\":{\"content\":\"and the rest.\"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n",
            "data: [DONE]\n\n",
        );
        let (base, heard) = crate::fake::chat_cut_mid_reply(head, rest);
        let receiver = send(
            base,
            "m".to_string(),
            Some("k".to_string()),
            "a1".to_string(),
            None,
            vec![(Role::User, "hello".to_string())],
            Vec::new(),
            "c1".to_string(),
            "generic".to_string(),
            None,
        );
        let mut events: Vec<whelk_core::event::SessionEvent> = Vec::new();
        let mut reconnected = false;
        while let Ok(update) = receiver.recv_timeout(std::time::Duration::from_secs(10)) {
            match update {
                Update::Event(json) => events.push(serde_json::from_str(&json).expect("an event")),
                Update::Reconnecting(_) => reconnected = true,
                Update::Done => break,
                Update::Queued => panic!("the server was reachable"),
                Update::Failed(said) => panic!("the turn failed: {said}"),
                Update::Answered(_) => {}
            }
        }
        let first = heard.recv().expect("the turn");
        assert!(
            first.contains("x-whelk-turn: a1") || first.contains("X-Whelk-Turn: a1"),
            "{first}"
        );
        let second = heard.recv().expect("a resume");
        assert!(
            second.starts_with(&format!("GET /v1/chat/turns/a1?since={} ", head.len())),
            "{second}"
        );
        assert!(
            second.contains("Bearer k"),
            "the resume carries the same credential"
        );
        assert!(
            reconnected,
            "the drop shows as reconnecting, not as an error"
        );

        let state = whelk_core::projection::reduce(&events);
        assert!(!state.is_streaming());
        let message = state.messages.last().expect("the answer");
        assert_eq!(message.text(), "the first half, and the rest.");
        assert!(
            !events
                .iter()
                .any(|event| matches!(event, whelk_core::event::SessionEvent::Error(_))),
            "{events:?}"
        );
    }

    #[test]
    fn the_system_prompt_leads_the_messages() {
        let (base, heard) = server_answering("data: [DONE]\n\n");
        let _ = send(
            base,
            "m".to_string(),
            None,
            "a1".to_string(),
            Some("be brief".to_string()),
            vec![(Role::User, "hello".to_string())],
            Vec::new(),
            "c1".to_string(),
            "generic".to_string(),
            None,
        );
        let request = heard
            .recv_timeout(std::time::Duration::from_secs(10))
            .expect("a request");
        let body = request.split("\r\n\r\n").nth(1).expect("a body");
        let sent: serde_json::Value = serde_json::from_str(body).expect("json");
        assert_eq!(sent["messages"][0]["role"], "system", "{sent}");
        assert_eq!(sent["messages"][0]["content"], "be brief");
        assert_eq!(sent["messages"][1]["role"], "user");
    }

    #[test]
    fn an_ollama_turn_asks_the_engine_to_keep_the_model_loaded() {
        let (base, heard) = server_answering("data: [DONE]\n\n");
        let _ = send(
            base,
            "m".to_string(),
            None,
            "a1".to_string(),
            None,
            vec![(Role::User, "hello".to_string())],
            Vec::new(),
            "c1".to_string(),
            "ollama".to_string(),
            None,
        );
        let request = heard
            .recv_timeout(std::time::Duration::from_secs(10))
            .expect("a request");
        let body = request.split("\r\n\r\n").nth(1).expect("a body");
        let sent: serde_json::Value = serde_json::from_str(body).expect("json");
        assert_eq!(sent["keep_alive"], "30m", "{sent}");
    }

    #[test]
    fn an_image_rides_the_turn_as_a_part() {
        let (base, heard) = server_answering("data: [DONE]\n\n");
        let _ = send(
            base,
            "m".to_string(),
            None,
            "a1".to_string(),
            None,
            vec![(Role::User, "what is this".to_string())],
            vec!["data:image/png;base64,AAAA".to_string()],
            "c1".to_string(),
            "generic".to_string(),
            None,
        );
        let request = heard
            .recv_timeout(std::time::Duration::from_secs(10))
            .expect("a request");
        let body = request.split("\r\n\r\n").nth(1).expect("a body");
        let sent: serde_json::Value = serde_json::from_str(body).expect("json");

        let parts = &sent["messages"][0]["content"];
        assert_eq!(parts[0]["type"], "text", "{sent}");
        assert_eq!(parts[0]["text"], "what is this");
        assert_eq!(parts[1]["type"], "image_url");
        assert_eq!(parts[1]["image_url"]["url"], "data:image/png;base64,AAAA");
    }

    #[test]
    fn a_turn_with_no_image_sends_plain_content() {
        let (base, heard) = server_answering("data: [DONE]\n\n");
        let _ = send(
            base,
            "m".to_string(),
            None,
            "a1".to_string(),
            None,
            vec![(Role::User, "hello".to_string())],
            Vec::new(),
            "c1".to_string(),
            "generic".to_string(),
            None,
        );
        let request = heard
            .recv_timeout(std::time::Duration::from_secs(10))
            .expect("a request");
        let body = request.split("\r\n\r\n").nth(1).expect("a body");
        let sent: serde_json::Value = serde_json::from_str(body).expect("json");

        assert_eq!(sent["messages"][0]["content"], "hello", "{sent}");
    }

    #[test]
    fn no_persona_sends_no_system_message() {
        for persona in [None, Some(String::new()), Some("   ".to_string())] {
            let (base, heard) = server_answering("data: [DONE]\n\n");
            let _ = send(
                base,
                "m".to_string(),
                None,
                "a1".to_string(),
                persona.clone(),
                vec![(Role::User, "hello".to_string())],
                Vec::new(),
                "c1".to_string(),
                "generic".to_string(),
                None,
            );
            let request = heard
                .recv_timeout(std::time::Duration::from_secs(10))
                .expect("a request");
            let body = request.split("\r\n\r\n").nth(1).expect("a body");
            let sent: serde_json::Value = serde_json::from_str(body).expect("json");
            assert_eq!(sent["messages"][0]["role"], "user", "{persona:?}: {sent}");
            assert_eq!(sent["messages"].as_array().unwrap().len(), 1, "{persona:?}");
        }
    }

    #[test]
    fn a_refusal_is_classified_rather_than_blamed_on_the_network() {
        let (reason, _, sentence) = classify(&ureq::Error::StatusCode(401), "http://box:1234");
        assert_eq!(reason, ErrorReason::ApiKeyRejected);
        assert!(sentence.contains("http://box:1234"), "{sentence}");

        let (reason, _, sentence) = classify(&ureq::Error::StatusCode(404), "http://box:1234");
        assert_eq!(reason, ErrorReason::NoChatEndpoint);
        assert!(sentence.contains("http://box:1234"), "{sentence}");
    }

    #[test]
    fn an_overloaded_or_broken_server_is_not_blamed_on_the_vpn() {
        let (reason, code, sentence) = classify_status(429, "", "http://box:1234");
        assert_eq!(reason, ErrorReason::ServerErrorStatus);
        assert_eq!(code, ErrorCode::RateLimited);
        assert!(
            sentence.contains("rate-limiting") && !sentence.contains("VPN"),
            "{sentence}"
        );

        let body =
            r#"{"error":{"message":"model qwen3 is not loaded","type":"invalid_request_error"}}"#;
        let (reason, code, sentence) = classify_status(503, body, "http://box:1234");
        assert_eq!(reason, ErrorReason::ServerErrorStatus);
        assert_eq!(code, ErrorCode::Server);
        assert!(
            sentence.contains("503") && sentence.contains("qwen3 is not loaded"),
            "{sentence}"
        );

        assert_eq!(server_sentence("<html>proxy</html>"), None);
        assert_eq!(server_sentence(r#"{"error":"unauthorized"}"#), None);
        assert_eq!(
            server_sentence(r#"{"error":"the seat is full."}"#).as_deref(),
            Some("the seat is full.")
        );
    }
}
