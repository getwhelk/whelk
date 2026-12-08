use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Arc;

use whelk_core::event::{ErrorCode, ErrorReason};
use whelk_core::stream_decoder::ChatStreamDecoder;
use whelk_server_client::chat::{Ending, Progress};

pub enum TurnUpdate {
    Events(Vec<String>),
    /// The answer's head, before its first byte: which upstream the server
    /// chose and whether that step leaves the network (RD-912).
    Answered(TurnAnswer),
    Queued,
    Reconnecting(u32),
    Done,
}

/// What the server said about the turn beside the answer: `X-Whelk-Upstream`
/// and `X-Whelk-Exposure`. A server that sends neither (a bare model server)
/// answers nothing here, and the badge stays as the roster says.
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

fn send_events(updates: &Sender<TurnUpdate>, events: Vec<String>) -> bool {
    events.is_empty() || updates.send(TurnUpdate::Events(events)).is_ok()
}

fn fail(
    decoder: &ChatStreamDecoder,
    updates: &Sender<TurnUpdate>,
    reason: ErrorReason,
    code: ErrorCode,
    fallback: String,
    underlying: Option<String>,
) {
    let event = whelk_core::event::error_event(
        reason,
        code,
        fallback,
        underlying,
        decoder.error_message_id(),
    );
    if let Ok(json) = serde_json::to_string(&event) {
        if !send_events(updates, vec![json]) {
            return;
        }
    }
    let _ = send_events(updates, decoder.finish("failed".to_string()));
    let _ = updates.send(TurnUpdate::Done);
}

pub fn turn_body(
    model: &str,
    messages: &[(String, String)],
    images: &[String],
    reasoning_effort: Option<whelk_core::reasoning::ReasoningEffort>,
    dialect: &str,
) -> serde_json::Value {
    whelk_core::openai_chat::history_body(model, None, messages, images, reasoning_effort, dialect)
}

pub struct Turn {
    pub endpoint: String,
    pub api_key: Option<String>,
    pub model: String,
    pub messages: Vec<(String, String)>,
    pub images: Vec<String>,
    /// Sent as `X-Whelk-Conversation`, so a Whelk Server keeps this
    /// conversation on one upstream across turns (RD-895).
    pub conversation_id: String,
    pub dialect: String,
    pub turn_id: String,
    pub reasoning_effort: Option<whelk_core::reasoning::ReasoningEffort>,
}

pub fn run_turn(
    turn: Turn,
    updates: Sender<TurnUpdate>,
    decoder: Arc<ChatStreamDecoder>,
    stop: Arc<AtomicBool>,
) {
    let Turn {
        endpoint,
        api_key,
        model,
        messages,
        images,
        conversation_id,
        dialect,
        turn_id,
        reasoning_effort,
    } = turn;
    let (endpoint, model) = (endpoint.as_str(), model.as_str());
    let api_key = api_key.as_deref();

    let body = turn_body(model, &messages, &images, reasoning_effort, &dialect);

    let url = format!("{}/chat/completions", crate::address::chat_base(endpoint));
    let make = || {
        let mut request = ureq::post(&url)
            .header("Content-Type", "application/json")
            .header("X-Whelk-Conversation", &conversation_id);
        if let Some((zone, offset)) = whelk_server_client::local_timezone() {
            request = request
                .header("x-whelk-timezone", &zone)
                .header("x-whelk-tz-offset-min", &offset.to_string());
        }
        if let Some((name, turn)) = whelk_server_client::chat::turn_header(&turn_id) {
            request = request.header(name, turn);
        }
        if let Some(key) = api_key.filter(|k| !k.trim().is_empty()) {
            request = request.header("Authorization", &format!("Bearer {key}"));
        }
        request
    };

    let posted = whelk_server_client::chat::post_when_reachable(&make, &body, &mut |queued| {
        !stop.load(Ordering::Relaxed) && (!queued || updates.send(TurnUpdate::Queued).is_ok())
    });
    let response = match posted {
        Ok(response) => response,
        Err(None) => return,
        Err(Some(error)) => {
            fail(
                &decoder,
                &updates,
                ErrorReason::ServerUnreachable,
                ErrorCode::Network,
                format!("Can't reach {endpoint}. Is it running, and is your VPN connected?"),
                Some(error.to_string()),
            );
            return;
        }
    };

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
        if updates.send(TurnUpdate::Answered(answer)).is_err() {
            return;
        }
    }

    let resume = whelk_server_client::chat::Resume::offered(
        endpoint,
        api_key,
        &turn_id,
        header(whelk_server_client::chat::resumable_header()).as_deref(),
    );
    let ending = whelk_server_client::chat::read_answer(
        Box::new(response.into_body().into_reader()),
        resume,
        &decoder,
        &mut |progress| {
            if stop.load(Ordering::Relaxed) {
                return false;
            }
            match progress {
                Progress::Events(events) => send_events(&updates, events),
                Progress::Reconnecting(attempt) => {
                    updates.send(TurnUpdate::Reconnecting(attempt)).is_ok()
                }
            }
        },
    );
    let lost = match ending {
        Ending::Abandoned => return,
        Ending::Read => None,
        Ending::Gone => Some((ErrorReason::AnswerGone, None)),
        Ending::Failed(error) => Some((ErrorReason::ConnectionDropped, Some(error))),
    };
    if let Some((reason, underlying)) = lost {
        if !send_events(&updates, decoder.finish_input()) {
            return;
        }
        fail(
            &decoder,
            &updates,
            reason,
            ErrorCode::Network,
            whelk_core::event::sentence_for(reason)
                .unwrap_or_default()
                .to_string(),
            underlying,
        );
        return;
    }

    if !send_events(&updates, decoder.finish_input()) {
        return;
    }

    match whelk_core::stream_decoder::turn_outcome(
        decoder.decoded_chunks(),
        decoder.saw_done(),
        decoder.saw_finish_reason(),
    ) {
        whelk_core::stream_decoder::TurnOutcome::NotAChatStream => {
            fail(
                &decoder,
                &updates,
                ErrorReason::NotAChatStream,
                ErrorCode::Decode,
                "The server answered but not with a chat stream. Double-check the address points at an OpenAI-compatible endpoint."
                    .to_string(),
                None,
            );
        }
        whelk_core::stream_decoder::TurnOutcome::Dropped => {
            fail(
                &decoder,
                &updates,
                ErrorReason::ConnectionDropped,
                ErrorCode::Network,
                "The connection dropped mid-response. Your partial reply is saved.".to_string(),
                None,
            );
        }
        whelk_core::stream_decoder::TurnOutcome::Completed => {
            let _ = send_events(&updates, decoder.finish("completed".to_string()));
            let _ = updates.send(TurnUpdate::Done);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use whelk_core::event::SessionEvent;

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
            answer_from(Some("local"), Some(" ")),
            Some(TurnAnswer {
                upstream: None,
                cloud: false
            }),
            "a local turn is an answer too, so a badge from an earlier cloud turn comes down"
        );
        assert_eq!(
            answer_from(None, Some("box")),
            None,
            "a bare model server sends no exposure, and the roster's word stands"
        );
    }

    #[test]
    fn a_turn_cut_mid_reply_resumes_and_keeps_the_whole_answer() {
        let head = concat!(
            "data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"think\"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\"kept before, \"}}]}\n\ndata: {\"choi",
        );
        let rest = concat!(
            "ces\":[{\"delta\":{\"content\":\"and after.\"},\"finish_reason\":\"stop\"}]}\n\n",
            "data: [DONE]\n\n",
        );
        let (endpoint, heard) = whelk_server_client::fake::chat_cut_mid_reply(head, rest);
        let (updates, receiver) = std::sync::mpsc::channel();
        run_turn(
            Turn {
                endpoint,
                api_key: Some("k".to_string()),
                model: "m".to_string(),
                messages: vec![("user".to_string(), "hello".to_string())],
                images: Vec::new(),
                conversation_id: "c-1".to_string(),
                dialect: "generic".to_string(),
                turn_id: "m-1-a".to_string(),
                reasoning_effort: None,
            },
            updates,
            Arc::new(ChatStreamDecoder::new("m-1-a".to_string(), "m".to_string())),
            Arc::new(AtomicBool::new(false)),
        );
        let mut events = Vec::new();
        let mut reconnected = false;
        for update in receiver.try_iter() {
            match update {
                TurnUpdate::Events(batch) => events.extend(batch),
                TurnUpdate::Reconnecting(_) => reconnected = true,
                TurnUpdate::Answered(_) | TurnUpdate::Queued | TurnUpdate::Done => {}
            }
        }
        assert!(reconnected, "the drop shows as reconnecting");
        let _ = heard.recv();
        let resumed = heard.recv().expect("a resume");
        assert!(
            resumed.starts_with(&format!("GET /v1/chat/turns/m-1-a?since={} ", head.len())),
            "{resumed}"
        );
        let decoded: Vec<SessionEvent> = events
            .iter()
            .map(|line| serde_json::from_str(line).expect("decodable"))
            .collect();
        assert!(!decoded
            .iter()
            .any(|event| matches!(event, SessionEvent::Error(_))));
        let state = whelk_core::projection::reduce(&decoded);
        assert!(!state.is_streaming());
        assert_eq!(
            state.messages.last().map(|message| message.text()),
            Some("kept before, and after.".to_string())
        );
    }

    #[test]
    fn stopping_a_turn_closes_it_and_keeps_what_arrived() {
        let decoder = ChatStreamDecoder::new("m-1".to_string(), "a-model".to_string());
        let mut log: Vec<String> = decoder
            .push(b"data: {\"choices\":[{\"delta\":{\"content\":\"half an ans\"}}]}\n\n".to_vec());
        let decode = |lines: &[String]| -> Vec<SessionEvent> {
            lines
                .iter()
                .map(|line| serde_json::from_str(line).expect("the decoder emits decodable events"))
                .collect()
        };
        let open = whelk_core::projection::reduce(&decode(&log));
        assert!(
            open.is_streaming(),
            "without the tail the turn reads as still going, which is the bug"
        );

        log.extend(decoder.finish_input());
        log.extend(decoder.finish("cancelled".to_string()));

        let stopped = whelk_core::projection::reduce(&decode(&log));
        assert!(!stopped.is_streaming(), "a stopped turn has to be closed");
        assert_eq!(
            stopped.messages.last().map(|message| message.text()),
            Some("half an ans".to_string()),
            "the part that arrived stays, because it happened"
        );
    }

    fn messages(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs
            .iter()
            .map(|(role, text)| (role.to_string(), text.to_string()))
            .collect()
    }

    fn parts(body: &serde_json::Value, index: usize) -> &Vec<serde_json::Value> {
        body["messages"][index]["content"]
            .as_array()
            .unwrap_or_else(|| panic!("message {index} has no parts: {body}"))
    }

    #[test]
    fn an_image_only_turn_carries_one_user_message_with_the_image() {
        let body = turn_body(
            "llava",
            &messages(&[("user", "")]),
            &["data:image/png;base64,AAAA".to_string()],
            None,
            "generic",
        );

        assert_eq!(body["messages"].as_array().map(Vec::len), Some(1));
        assert_eq!(body["messages"][0]["role"], "user");

        let content = parts(&body, 0);
        assert_eq!(content.len(), 1, "an empty text part was sent: {body}");
        assert_eq!(content[0]["type"], "image_url");
        assert_eq!(content[0]["image_url"]["url"], "data:image/png;base64,AAAA");
    }

    #[test]
    fn text_and_an_image_ride_together() {
        let body = turn_body(
            "llava",
            &messages(&[("user", "what is this?")]),
            &["data:image/png;base64,AAAA".to_string()],
            None,
            "generic",
        );
        let content = parts(&body, 0);
        assert_eq!(content.len(), 2);
        assert_eq!(content[0]["type"], "text");
        assert_eq!(content[0]["text"], "what is this?");
        assert_eq!(content[1]["type"], "image_url");
    }

    #[test]
    fn the_image_goes_on_the_user_turn_not_the_last_one() {
        let body = turn_body(
            "llava",
            &messages(&[
                ("user", "hello"),
                ("assistant", "hi"),
                ("user", "and this?"),
                ("assistant", "thinking"),
            ]),
            &["data:image/png;base64,AAAA".to_string()],
            None,
            "generic",
        );

        assert!(
            body["messages"][3]["content"].is_string(),
            "the assistant message carries parts: {body}"
        );
        let content = parts(&body, 2);
        assert_eq!(body["messages"][2]["role"], "user");
        assert!(content.iter().any(|part| part["type"] == "image_url"));
    }

    #[test]
    fn a_turn_carries_the_engine_hints_of_its_dialect() {
        let history = messages(&[("user", "hello")]);
        let ollama = turn_body("qwen", &history, &[], None, "ollama");
        assert_eq!(ollama["keep_alive"], "30m");
        let llama = turn_body("qwen", &history, &[], None, "llama_cpp");
        assert_eq!(llama["cache_prompt"], true);
        let generic = turn_body("qwen", &history, &[], None, "generic");
        assert!(generic.get("keep_alive").is_none() && generic.get("cache_prompt").is_none());
    }

    #[test]
    fn a_turn_without_images_stays_a_string() {
        let body = turn_body(
            "qwen",
            &messages(&[("user", "hello")]),
            &[],
            None,
            "generic",
        );
        assert_eq!(body["messages"][0]["content"], "hello");
    }

    #[test]
    fn history_with_no_user_turn_attaches_nothing() {
        let body = turn_body(
            "llava",
            &messages(&[("system", "be brief"), ("assistant", "hi")]),
            &["data:image/png;base64,AAAA".to_string()],
            None,
            "generic",
        );
        for index in 0..2 {
            assert!(
                body["messages"][index]["content"].is_string(),
                "an image was attached to message {index}: {body}"
            );
        }
    }

    #[test]
    fn a_system_prompt_leads_the_messages() {
        let body = turn_body(
            "qwen",
            &messages(&[("system", "be brief"), ("user", "hello")]),
            &[],
            None,
            "generic",
        );
        assert_eq!(body["messages"][0]["role"], "system");
        assert_eq!(body["messages"][0]["content"], "be brief");
        assert_eq!(body["messages"][1]["role"], "user");
    }

    #[test]
    fn a_system_prompt_does_not_take_the_image_parts() {
        let body = turn_body(
            "llava",
            &messages(&[("system", "be brief"), ("user", "what is this?")]),
            &["data:image/png;base64,AAAA".to_string()],
            None,
            "generic",
        );
        assert!(
            body["messages"][0]["content"].is_string(),
            "the system message carries parts: {body}"
        );
        let parts = parts(&body, 1);
        assert!(parts.iter().any(|part| part["type"] == "image_url"));
    }
}
