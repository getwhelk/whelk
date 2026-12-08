use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::task::{Context, Poll};

use futures_executor::{LocalPool, LocalSpawner};
use futures_util::task::LocalSpawnExt;
use futures_util::StreamExt;
use serde_json::Value;

use super::session::{js_number, Task};
use super::*;

const WIRE: &str =
    include_str!("../../../WhelkKit/Tests/WhelkKitTests/Fixtures/wire/protocol.json");
const CONTRACT: &str = include_str!("../../../whelk-server/contract/emitted-events.json");

struct Yield(bool);

impl Future for Yield {
    type Output = ();

    fn poll(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<()> {
        if self.0 {
            return Poll::Ready(());
        }
        self.0 = true;
        context.waker().wake_by_ref();
        Poll::Pending
    }
}

struct TestRuntime {
    spawner: LocalSpawner,
    counter: Cell<u64>,
}

impl Runtime for TestRuntime {
    fn spawn(&self, task: Task) {
        self.spawner.spawn_local(task).expect("the pool is running");
    }

    fn sleep(&self, _: u64) -> Task {
        Box::pin(Yield(false))
    }

    fn random_hex(&self, bytes: usize) -> String {
        self.counter.set(self.counter.get() + 1);
        format!("{:0width$x}", self.counter.get(), width = bytes * 2)
    }
}

struct Fixed(bool);

impl Limiter for Fixed {
    async fn allows(&self, _: &str) -> Result<bool, String> {
        Ok(self.0)
    }
}

struct Env {
    runtime: Rc<TestRuntime>,
    objects: RefCell<HashMap<String, Rc<SessionCore>>>,
    limiter: Option<Fixed>,
}

impl Env {
    fn new(spawner: LocalSpawner) -> Self {
        Self {
            runtime: Rc::new(TestRuntime {
                spawner,
                counter: Cell::new(0),
            }),
            objects: RefCell::default(),
            limiter: None,
        }
    }

    async fn request(
        &self,
        method: &str,
        path: &str,
        body: Option<&str>,
        token: Option<&str>,
    ) -> Reply {
        let (path, query) = path.split_once('?').unwrap_or((path, ""));
        let authorization = token.map(|token| format!("Bearer {token}"));
        let request = Incoming {
            method,
            path,
            query: query
                .split('&')
                .filter_map(|pair| pair.split_once('='))
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            authorization: authorization.as_deref(),
            last_event_id: None,
            client_ip: None,
            body: body.unwrap_or("").as_bytes(),
        };
        let counter = self.runtime.counter.get();
        let suffix = move || format!("{:08x}-{:04x}", counter, counter);
        match serve(&request, self.limiter.as_ref(), suffix, 1_760_000_000)
            .await
            .expect("the route answers")
        {
            Decision::Reply(reply) => reply,
            Decision::Forward(name) => {
                let core = self
                    .objects
                    .borrow_mut()
                    .entry(name)
                    .or_insert_with(|| SessionCore::new(self.runtime.clone()))
                    .clone();
                core.handle(&request)
            }
        }
    }

    async fn get(&self, path: &str) -> Reply {
        self.request("GET", path, None, Some(TOKEN)).await
    }

    async fn post(&self, path: &str, body: &str) -> Reply {
        self.request("POST", path, Some(body), Some(TOKEN)).await
    }

    async fn session(&self) -> String {
        let body = json(&self.post("/session", "{}").await);
        body["session_id"].as_str().expect("an id").to_string()
    }
}

fn json(reply: &Reply) -> Value {
    match &reply.body {
        Body::Text(text) => serde_json::from_str(text).expect("the body is JSON"),
        _ => panic!("expected a JSON body"),
    }
}

fn header(reply: &Reply, name: &str) -> Option<&'static str> {
    reply
        .headers
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case(name))
        .map(|(_, value)| *value)
}

async fn read_events(reply: Reply, stop: impl Fn(&[Value]) -> bool) -> Vec<Value> {
    let Body::Events(mut frames) = reply.body else {
        panic!("expected an event stream");
    };
    let mut events = Vec::new();
    while let Some(frame) = frames.next().await {
        for line in frame.lines() {
            if let Some(data) = line.strip_prefix("data: ") {
                events.push(serde_json::from_str(data).expect("an event is JSON"));
            }
        }
        if stop(&events) {
            return events;
        }
    }
    events
}

fn has(kind: &'static str) -> impl Fn(&[Value]) -> bool {
    move |events| events.iter().any(|event| event["type"] == kind)
}

fn count(kind: &'static str, wanted: usize) -> impl Fn(&[Value]) -> bool {
    move |events| events.iter().filter(|event| event["type"] == kind).count() >= wanted
}

fn find<'a>(events: &'a [Value], kind: &str) -> &'a Value {
    events
        .iter()
        .find(|event| event["type"] == kind)
        .unwrap_or_else(|| panic!("no {kind} event"))
}

fn text_of(events: &[Value]) -> String {
    events
        .iter()
        .filter(|event| event["type"] == "message_delta")
        .filter_map(|event| event["text"].as_str())
        .collect()
}

fn contract() -> Value {
    serde_json::from_str(CONTRACT).expect("the contract is JSON")
}

fn replay_from_start() -> i64 {
    contract()["replay_from_start"].as_i64().expect("a cursor")
}

fn assert_contract(events: &[Value]) {
    let contract = contract();
    let may_emit = contract["may_emit"].as_array().expect("a list");
    assert!(!events.is_empty());
    for event in events {
        assert!(
            may_emit.contains(&event["type"]),
            "{} is not in may_emit",
            event["type"]
        );
    }
    assert_eq!(
        events.last().map(|event| event["type"].clone()),
        Some(contract["terminal_ordering"]["last_event"].clone())
    );
}

fn run<F: Future<Output = ()>>(test: impl FnOnce(Env) -> F) {
    let mut pool = LocalPool::new();
    let env = Env::new(pool.spawner());
    pool.run_until(test(env));
}

#[test]
fn no_token_is_refused() {
    run(|env| async move {
        assert_eq!(env.request("GET", "/app", None, None).await.status, 401);
    });
}

#[test]
fn a_wrong_token_is_refused() {
    run(|env| async move {
        assert_eq!(
            env.request("GET", "/app", None, Some("wrong")).await.status,
            401
        );
    });
}

#[test]
fn the_handshake_names_the_demo_hub_and_speaks_the_shared_protocol_number() {
    run(|env| async move {
        let body = json(&env.get("/app").await);
        let wire: Value = serde_json::from_str(WIRE).expect("the wire fixture is JSON");
        assert_eq!(body["name"], "whelk-demo-hub");
        assert_eq!(body["protocol"], wire["protocol"]);
        assert_eq!(wire["protocol"].as_u64(), Some(PROTOCOL));
    });
}

#[test]
fn it_lists_no_sessions_so_the_sidebar_reads_empty_rather_than_unreachable() {
    run(|env| async move {
        assert_eq!(
            json(&env.get("/sessions").await)["sessions"],
            serde_json::json!([])
        );
    });
}

#[test]
fn it_lists_a_model_in_the_real_servers_shape_so_a_paired_client_can_arm_a_session() {
    run(|env| async move {
        let body = json(&env.get("/v1/models").await);
        let ids: Vec<&str> = body["data"]
            .as_array()
            .expect("a list")
            .iter()
            .filter_map(|m| m["id"].as_str())
            .collect();
        assert_eq!(ids, ["whelk/demo"]);
        assert_eq!(body["data"][0]["whelk_exposure"], "local");
        assert!(body["data"][0].get("created").is_none());
    });
}

#[test]
fn it_serves_the_chat_demos_canned_reply_so_the_advertised_model_does_not_404() {
    run(|env| async move {
        let body = json(&env.post("/v1/chat/completions", "{}").await);
        assert_eq!(body["choices"][0]["message"]["role"], "assistant");
        assert!(body["choices"][0]["message"]["content"]
            .as_str()
            .expect("text")
            .contains("runs no model"));
    });
}

#[test]
fn it_streams_the_chat_reply_when_asked_to_stream() {
    run(|env| async move {
        let reply = env.post("/v1/chat/completions", r#"{"stream":true}"#).await;
        assert_eq!(header(&reply, "content-type"), Some("text/event-stream"));
        assert!(matches!(reply.body, Body::Frames(_)));
    });
}

#[test]
fn a_session_is_created_with_a_demo_shaped_id() {
    run(|env| async move {
        assert!(env.session().await.starts_with("ses_demo_"));
    });
}

#[test]
fn a_session_id_of_another_shape_is_not_found() {
    run(|env| async move {
        assert_eq!(env.get("/session/ses_other_1").await.status, 404);
        assert_eq!(env.get("/events?session=ses_other_1").await.status, 404);
    });
}

#[test]
fn a_session_reports_itself() {
    run(|env| async move {
        let id = env.session().await;
        let info = json(&env.get(&format!("/session/{id}")).await);
        assert_eq!(info["session_id"], id.as_str());
        assert_eq!(info["model"], "whelk/demo");
        assert_eq!(info["awaiting_you"], false);
        assert_eq!(info["turns"], 0);
    });
}

#[test]
fn the_scripted_turn_streams_asks_permission_and_completes_when_allowed() {
    run(|env| async move {
        let id = env.session().await;
        let events_path = format!("/events?session={id}&since={}", replay_from_start());
        let stream = env.get(&events_path).await;
        env.post(&format!("/session/{id}/message"), r#"{"text":"show me"}"#)
            .await;
        let until_permission = read_events(stream, has("permission_request")).await;
        let permission = find(&until_permission, "permission_request");
        let options: Vec<&str> = permission["options"]
            .as_array()
            .expect("a list")
            .iter()
            .filter_map(|o| o["id"].as_str())
            .collect();
        assert_eq!(options, ["once", "always", "reject"]);
        assert!(until_permission
            .iter()
            .any(|event| event["type"] == "tool_call_start"));
        assert_eq!(
            json(&env.get(&format!("/session/{id}")).await)["awaiting_you"],
            true
        );

        let request_id = permission["request_id"].as_str().expect("an id");
        let answered = env
            .post(
                &format!("/session/{id}/permissions/{request_id}"),
                r#"{"option_id":"once"}"#,
            )
            .await;
        assert_eq!(answered.status, 200);

        let events = read_events(env.get(&events_path).await, has("done")).await;
        let tool_end = find(&events, "tool_call_end");
        assert_eq!(tool_end["status"], "completed");
        assert!(tool_end["result"]
            .as_str()
            .expect("a listing")
            .contains("record.md"));
        assert!(text_of(&events).contains("scripted"));
        assert!(text_of(&events).contains("your hardware"));
        assert_eq!(find(&events, "message_end")["stop_reason"], "natural");
        assert_contract(&events);
        assert!(!events.iter().any(|event| event["role"] == "user"));
    });
}

#[test]
fn a_denied_permission_cancels_the_tool_and_says_so() {
    run(|env| async move {
        let id = env.session().await;
        let stream = env.get(&format!("/events?session={id}&since=-1")).await;
        env.post(&format!("/session/{id}/message"), r#"{"text":"show me"}"#)
            .await;
        let until_permission = read_events(stream, has("permission_request")).await;
        let request_id = find(&until_permission, "permission_request")["request_id"]
            .as_str()
            .expect("an id")
            .to_string();
        env.post(
            &format!("/session/{id}/permissions/{request_id}"),
            r#"{"option_id":"reject"}"#,
        )
        .await;
        let events = read_events(
            env.get(&format!("/events?session={id}&since=-1")).await,
            has("done"),
        )
        .await;
        assert_eq!(find(&events, "tool_call_end")["status"], "cancelled");
        assert!(text_of(&events).contains("did not run"));
    });
}

#[test]
fn aborting_at_the_permission_card_terminates_the_tool_call() {
    run(|env| async move {
        let id = env.session().await;
        let events_path = format!("/events?session={id}&since={}", replay_from_start());
        let stream = env.get(&events_path).await;
        env.post(&format!("/session/{id}/message"), r#"{"text":"show me"}"#)
            .await;
        read_events(stream, has("permission_request")).await;
        env.post(&format!("/session/{id}/abort"), "{}").await;
        let events = read_events(env.get(&events_path).await, has("done")).await;
        assert_eq!(find(&events, "tool_call_end")["status"], "cancelled");
        assert_eq!(
            find(&events, "permission_resolved")["resolution"],
            "turn_ended"
        );
        let position = |kind: &str| events.iter().position(|event| event["type"] == kind);
        assert!(position("permission_resolved") < position("tool_call_end"));
        assert_eq!(find(&events, "message_end")["stop_reason"], "cancelled");
        assert_contract(&events);
    });
}

#[test]
fn a_delete_at_the_permission_card_tears_the_session_down_the_same_way() {
    run(|env| async move {
        let id = env.session().await;
        let events_path = format!("/events?session={id}&since=-1");
        let stream = env.get(&events_path).await;
        env.post(&format!("/session/{id}/message"), "{}").await;
        read_events(stream, has("permission_request")).await;
        let deleted = env
            .request("DELETE", &format!("/session/{id}"), None, Some(TOKEN))
            .await;
        assert_eq!(json(&deleted)["torn_down"], true);
        let events = read_events(env.get(&events_path).await, has("done")).await;
        assert_eq!(
            find(&events, "permission_resolved")["resolution"],
            "turn_ended"
        );
        assert_contract(&events);
    });
}

#[test]
fn a_message_typed_at_the_permission_card_runs_as_the_next_turn() {
    run(|env| async move {
        let id = env.session().await;
        let events_path = format!("/events?session={id}&since={}", replay_from_start());
        let stream = env.get(&events_path).await;
        env.post(&format!("/session/{id}/message"), r#"{"text":"show me"}"#)
            .await;
        let until_permission = read_events(stream, has("permission_request")).await;
        let first = find(&until_permission, "permission_request")["request_id"]
            .as_str()
            .expect("an id")
            .to_string();
        let second = json(
            &env.post(
                &format!("/session/{id}/message"),
                r#"{"text":"what is this?"}"#,
            )
            .await,
        );
        assert_eq!(second, serde_json::json!({"ok": true}));
        env.post(
            &format!("/session/{id}/permissions/{first}"),
            r#"{"option_id":"reject"}"#,
        )
        .await;
        let until_second =
            read_events(env.get(&events_path).await, count("permission_request", 2)).await;
        let second_permission = until_second
            .iter()
            .rfind(|event| event["type"] == "permission_request")
            .expect("a second card")["request_id"]
            .as_str()
            .expect("an id")
            .to_string();
        env.post(
            &format!("/session/{id}/permissions/{second_permission}"),
            r#"{"option_id":"reject"}"#,
        )
        .await;
        let all = read_events(env.get(&events_path).await, count("done", 2)).await;
        assert_eq!(
            all.iter()
                .filter(|event| event["type"] == "message_start")
                .count(),
            2
        );
        assert_eq!(
            all.iter().filter(|event| event["type"] == "done").count(),
            2
        );
    });
}

#[test]
fn an_answer_to_an_unknown_permission_conflicts() {
    run(|env| async move {
        let id = env.session().await;
        let reply = env
            .post(
                &format!("/session/{id}/permissions/perm_unknown"),
                r#"{"option_id":"once"}"#,
            )
            .await;
        assert_eq!(reply.status, 409);
    });
}

#[test]
fn a_reconnect_with_a_cursor_replays_only_what_follows_it() {
    run(|env| async move {
        let id = env.session().await;
        let stream = env.get(&format!("/events?session={id}&since=-1")).await;
        env.post(&format!("/session/{id}/message"), r#"{"text":"show me"}"#)
            .await;
        let seen = read_events(stream, has("permission_request")).await.len();
        let replayed = read_events(
            env.get(&format!("/events?session={id}&since=0")).await,
            has("permission_request"),
        )
        .await;
        assert_eq!(replayed.len(), seen - 1);
    });
}

#[test]
fn a_client_over_the_limit_gets_429_before_the_auth_check() {
    run(|mut env| async move {
        env.limiter = Some(Fixed(false));
        let reply = env.request("GET", "/sessions", None, None).await;
        assert_eq!(reply.status, 429);
        assert_eq!(header(&reply, "retry-after"), Some("10"));
        assert_eq!(
            json(&reply)["error"],
            "Too many requests from this address. Wait 10 seconds and try again."
        );
    });
}

#[test]
fn a_client_under_the_limit_passes_through_to_the_route() {
    run(|mut env| async move {
        env.limiter = Some(Fixed(true));
        assert_eq!(env.get("/sessions").await.status, 200);
    });
}

#[test]
fn a_cursor_reads_as_a_javascript_number() {
    assert_eq!(js_number("-1"), -1.0);
    assert_eq!(js_number(" 7 "), 7.0);
    assert_eq!(js_number(""), 0.0);
    assert_eq!(js_number("0x10"), 16.0);
    assert_eq!(js_number("1e2"), 100.0);
    assert!(js_number("seven").is_nan());
    assert!(js_number("inf").is_nan());
    assert!(!js_number("Infinity").is_finite());
}
