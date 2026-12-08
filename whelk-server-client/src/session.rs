use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Arc;

use whelk_core::event::{AgentBoundary, SessionEvent};
use whelk_core::session_tail::{SessionTail, TailDecision, REPLAY_FROM_START};

use crate::{HubStreamEnd, HubUpdate};

pub enum AgentUpdate {
    Write {
        events: Vec<String>,
        cursor: Option<i64>,
    },
    Stopped {
        transport: Option<HubStreamEnd>,
        tail: Option<whelk_core::session_tail::TailStopReason>,
    },
    Reconnecting {
        failures: u32,
        after_millis: u64,
    },
    Connected,
}

fn ends_the_session(end: &HubStreamEnd) -> bool {
    matches!(
        end,
        HubStreamEnd::SessionGone { .. }
            | HubStreamEnd::TokenRefused { .. }
            | HubStreamEnd::SeatRequired { .. }
            | HubStreamEnd::ProtocolSkew { .. }
    )
}

#[allow(clippy::too_many_arguments)]
pub fn drive(
    base_url: String,
    token: Option<String>,
    member: Option<String>,
    session_id: String,
    since: i64,
    updates: Sender<AgentUpdate>,
    written: std::sync::mpsc::Receiver<bool>,
    now_millis: impl Fn() -> u64 + Send + 'static,
) {
    drive_until(
        base_url,
        token,
        member,
        session_id,
        since,
        updates,
        written,
        now_millis,
        Arc::new(AtomicBool::new(false)),
    );
}

#[allow(clippy::too_many_arguments)]
pub fn drive_until(
    base_url: String,
    token: Option<String>,
    member: Option<String>,
    session_id: String,
    since: i64,
    updates: Sender<AgentUpdate>,
    written: std::sync::mpsc::Receiver<bool>,
    now_millis: impl Fn() -> u64 + Send + 'static,
    stop: Arc<AtomicBool>,
) {
    let source = Source::Session {
        id: session_id,
        member,
    };
    run_tail(
        base_url, token, source, since, updates, written, now_millis, stop,
    );
}

#[allow(clippy::too_many_arguments)]
pub fn watch_until(
    base_url: String,
    token: Option<String>,
    share: String,
    since: i64,
    updates: Sender<AgentUpdate>,
    written: std::sync::mpsc::Receiver<bool>,
    now_millis: impl Fn() -> u64 + Send + 'static,
    stop: Arc<AtomicBool>,
) {
    run_tail(
        base_url,
        token,
        Source::Watch { share },
        since,
        updates,
        written,
        now_millis,
        stop,
    );
}

#[derive(Clone)]
enum Source {
    Session { id: String, member: Option<String> },
    Watch { share: String },
}

#[allow(clippy::too_many_arguments)]
fn run_tail(
    base_url: String,
    token: Option<String>,
    source: Source,
    since: i64,
    updates: Sender<AgentUpdate>,
    written: std::sync::mpsc::Receiver<bool>,
    now_millis: impl Fn() -> u64 + Send + 'static,
    stop: Arc<AtomicBool>,
) {
    let tail = SessionTail::new(since, now_millis());
    let mut reconnecting = false;
    let ack = {
        let (base, token, source) = (base_url.clone(), token.clone(), source.clone());
        move |seq: i64| {
            if let Source::Session { id, member } = &source {
                let _ = crate::ack_session(&base, token.as_deref(), member.as_deref(), id, seq);
            }
        }
    };
    loop {
        let (frames, frame_receiver) = std::sync::mpsc::channel();
        let (base, token, source) = (base_url.clone(), token.clone(), source.clone());
        let cursor = tail.cursor();
        let subscription_stop = Arc::clone(&stop);
        std::thread::spawn(move || match source {
            Source::Session { id, member } => crate::subscribe_until(
                &base,
                token.as_deref(),
                member.as_deref(),
                &id,
                Some(cursor),
                frames,
                &subscription_stop,
            ),
            Source::Watch { share } => crate::watch_until(
                &base,
                token.as_deref(),
                &share,
                Some(cursor),
                frames,
                &subscription_stop,
            ),
        });

        let mut ended: Option<HubStreamEnd> = None;
        while let Ok(update) = frame_receiver.recv() {
            match update {
                HubUpdate::Opened => {
                    if std::mem::take(&mut reconnecting)
                        && updates.send(AgentUpdate::Connected).is_err()
                    {
                        return;
                    }
                }
                HubUpdate::Events(events) => {
                    for (event, seq) in events {
                        let decision = tail.received(event, seq, now_millis());
                        if !act(&decision, &updates, &written, &tail, &now_millis, &ack) {
                            return;
                        }
                    }
                }
                HubUpdate::Ended(end) => {
                    ended = Some(end);
                    break;
                }
            }
        }

        if stop.load(Ordering::Relaxed) {
            return;
        }
        if ended.as_ref().is_some_and(ends_the_session) {
            let _ = updates.send(AgentUpdate::Stopped {
                transport: ended,
                tail: None,
            });
            return;
        }
        let decision = match &ended {
            Some(HubStreamEnd::Closed) | None => tail.stream_ended(now_millis()),
            Some(_) => tail.transport_failed(now_millis()),
        };
        match decision {
            TailDecision::Stop { reason } => {
                let _ = updates.send(AgentUpdate::Stopped {
                    transport: ended,
                    tail: Some(reason),
                });
                return;
            }
            TailDecision::Reconnect { after_millis, .. } => {
                reconnecting = true;
                let failures = tail.failures();
                if updates
                    .send(AgentUpdate::Reconnecting {
                        failures,
                        after_millis,
                    })
                    .is_err()
                {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(after_millis));
            }
            other => {
                if !act(&other, &updates, &written, &tail, &now_millis, &ack) {
                    return;
                }
            }
        }
    }
}

fn ends_a_turn(events_json: &[String]) -> bool {
    events_json.iter().any(|json| {
        serde_json::from_str::<serde_json::Value>(json)
            .ok()
            .and_then(|value| {
                value
                    .get("type")
                    .and_then(|t| t.as_str())
                    .map(str::to_string)
            })
            .is_some_and(|tag| tag == "done")
    })
}

fn act(
    decision: &TailDecision,
    updates: &Sender<AgentUpdate>,
    written: &std::sync::mpsc::Receiver<bool>,
    tail: &SessionTail,
    now_millis: &impl Fn() -> u64,
    ack: &impl Fn(i64),
) -> bool {
    match decision {
        TailDecision::Idle | TailDecision::Reconnect { .. } => true,
        TailDecision::Stop { reason } => {
            let _ = updates.send(AgentUpdate::Stopped {
                transport: None,
                tail: Some(*reason),
            });
            false
        }
        TailDecision::Flush {
            events_json,
            cursor,
        } => {
            if updates
                .send(AgentUpdate::Write {
                    events: events_json.clone(),
                    cursor: *cursor,
                })
                .is_err()
            {
                return false;
            }
            match written.recv() {
                Ok(true) => {
                    if let Some(cursor) = cursor.filter(|_| ends_a_turn(events_json)) {
                        ack(cursor);
                    }
                    let next = tail.write_succeeded(now_millis());
                    act(&next, updates, written, tail, now_millis, ack)
                }
                Ok(false) => {
                    let next = tail.write_failed(now_millis());
                    act(&next, updates, written, tail, now_millis, ack)
                }
                Err(_) => false,
            }
        }
    }
}

pub fn boundary(
    armed: bool,
    harness: Option<String>,
    session_id: Option<String>,
    host: Option<String>,
    workspace: Option<String>,
) -> SessionEvent {
    SessionEvent::AgentBoundary(AgentBoundary {
        armed,
        harness,
        host,
        workspace,
        session_id,
        seeded_from_transcript: false,
    })
}

pub const FRESH: i64 = REPLAY_FROM_START;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_server_that_does_not_answer_is_retried_with_a_visible_backoff() {
        let (updates, received) = std::sync::mpsc::channel();
        let (_written, written) = std::sync::mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let stopping = Arc::clone(&stop);
        let driver = std::thread::spawn(move || {
            drive_until(
                "http://127.0.0.1:9".to_string(),
                None,
                None,
                "ses_1".to_string(),
                FRESH,
                updates,
                written,
                || 0,
                stopping,
            )
        });
        let waits: Vec<(u32, u64)> = (0..4)
            .map(
                |_| match received.recv_timeout(std::time::Duration::from_secs(20)) {
                    Ok(AgentUpdate::Reconnecting {
                        failures,
                        after_millis,
                    }) => (failures, after_millis),
                    Ok(AgentUpdate::Stopped { .. }) => {
                        panic!("a dropped server never ends the session")
                    }
                    _ => panic!("expected a reconnecting update"),
                },
            )
            .collect();
        assert_eq!(waits, vec![(1, 300), (2, 600), (3, 1_200), (4, 2_400)]);
        stop.store(true, Ordering::Relaxed);
        drop(received);
        let _ = driver.join();
    }

    fn fake_watch_server() -> (String, Arc<std::sync::Mutex<Vec<String>>>) {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let base = format!("http://{}", listener.local_addr().expect("addr"));
        let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
        let log = Arc::clone(&seen);
        std::thread::spawn(move || {
            for (served, stream) in listener.incoming().enumerate() {
                let Ok(mut stream) = stream else { return };
                let mut head = Vec::new();
                let mut byte = [0u8; 1];
                while !head.ends_with(b"\r\n\r\n") && stream.read(&mut byte).unwrap_or(0) == 1 {
                    head.push(byte[0]);
                }
                let line = String::from_utf8_lossy(&head)
                    .lines()
                    .next()
                    .unwrap_or_default()
                    .to_string();
                if let Ok(mut lines) = log.lock() {
                    lines.push(line);
                }
                let answer = if served == 0 {
                    "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\nid: 0\ndata: {\"type\":\"done\"}\n\n".to_string()
                } else {
                    let body = r#"{"error":"no session is shared under this link. The owner may have stopped sharing it."}"#;
                    format!(
                        "HTTP/1.1 404 Not Found\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                        body.len()
                    )
                };
                let _ = stream.write_all(answer.as_bytes());
            }
        });
        (base, seen)
    }

    #[test]
    fn a_watcher_follows_without_acking_and_stops_when_the_link_is_revoked() {
        let (base, seen) = fake_watch_server();
        let (updates, received) = std::sync::mpsc::channel();
        let (wrote, written) = std::sync::mpsc::channel();
        let driver = std::thread::spawn(move || {
            watch_until(
                base,
                Some("lease".to_string()),
                "shr_abc".to_string(),
                FRESH,
                updates,
                written,
                || 0,
                Arc::new(AtomicBool::new(false)),
            )
        });
        let mut stopped = None;
        while let Ok(update) = received.recv_timeout(std::time::Duration::from_secs(20)) {
            match update {
                AgentUpdate::Write { .. } => wrote.send(true).expect("answer the write"),
                AgentUpdate::Stopped { transport, .. } => {
                    stopped = Some(transport);
                    break;
                }
                _ => {}
            }
        }
        let _ = driver.join();
        assert!(
            matches!(
                &stopped,
                Some(Some(HubStreamEnd::SessionGone { said: Some(said) })) if said.contains("stopped sharing")
            ),
            "a revoked link ends the watch with the server's sentence: {stopped:?}"
        );
        let lines = seen.lock().map(|lines| lines.clone()).unwrap_or_default();
        assert!(
            lines[0].starts_with("GET /watch/shr_abc/events?since=-1 "),
            "{lines:?}"
        );
        assert!(
            lines.iter().all(|line| line.starts_with("GET /watch/")),
            "a watcher only reads, and never acks: {lines:?}"
        );
    }

    #[test]
    fn only_an_answer_that_ends_the_session_stops_following_it() {
        assert!(ends_the_session(&HubStreamEnd::SessionGone { said: None }));
        assert!(ends_the_session(&HubStreamEnd::TokenRefused { said: None }));
        assert!(!ends_the_session(&HubStreamEnd::Closed));
        assert!(!ends_the_session(&HubStreamEnd::Unreachable {
            detail: "refused".to_string()
        }));
        assert!(!ends_the_session(&HubStreamEnd::ServerErrorStatus {
            status: 502
        }));
    }

    #[test]
    fn the_rust_driver_and_the_app_tails_end_on_the_same_answers() {
        let bodies = [
            None,
            Some(r#"{"error":"No seat is free on this server."}"#),
            Some(r#"{"error":"This workspace is not on your roster."}"#),
        ];
        for status in [401, 403, 404, 408, 409, 429, 500, 502, 503] {
            for body in bodies {
                let value = body
                    .and_then(|body| serde_json::from_str(body).ok())
                    .unwrap_or(serde_json::Value::Null);
                assert_eq!(
                    ends_the_session(&crate::refusal_from_response(status, &value)),
                    whelk_core::session_tail::tail_ends_on_refusal(
                        status,
                        body.map(str::to_string)
                    ),
                    "{status} {body:?}"
                );
            }
        }
    }

    #[test]
    fn a_fresh_session_replays_from_the_start() {
        assert_eq!(FRESH, -1);
        assert_ne!(FRESH, 0, "zero skips the server's first event");
    }

    #[test]
    fn a_boundary_is_the_apps_own_event() {
        let armed = boundary(
            true,
            Some("whelk_daemon".to_string()),
            Some("ses_1".to_string()),
            Some("http://hub.local:41235".to_string()),
            Some("~".to_string()),
        );
        let SessionEvent::AgentBoundary(inner) = &armed else {
            panic!("not a boundary");
        };
        assert!(inner.armed);
        assert_eq!(inner.harness.as_deref(), Some("whelk_daemon"));
        assert_eq!(inner.session_id.as_deref(), Some("ses_1"));
        assert_eq!(inner.host.as_deref(), Some("http://hub.local:41235"));
        assert_eq!(inner.workspace.as_deref(), Some("~"));
        assert!(
            !inner.seeded_from_transcript,
            "arming is not carrying a transcript into a session"
        );

        let encoded = serde_json::to_string(&armed).expect("encodes");
        let decoded: SessionEvent = serde_json::from_str(&encoded).expect("decodes");
        assert_eq!(decoded, armed);
    }

    #[test]
    fn disarming_writes_the_matching_divider() {
        let disarmed = boundary(false, None, None, None, None);
        let SessionEvent::AgentBoundary(inner) = &disarmed else {
            panic!("not a boundary");
        };
        assert!(!inner.armed);
        assert_eq!(inner.harness, None);
    }
}
