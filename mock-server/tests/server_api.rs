mod support;

use std::thread;
use std::time::Duration;

use serde_json::{json, Value};
use support::{events_until, Mock};

const TOKEN: &str = "dev-token";

fn contract() -> Value {
    serde_json::from_str(include_str!(
        "../../whelk-server/contract/emitted-events.json"
    ))
    .expect("the contract is JSON")
}

fn fixture(name: &str) -> Value {
    let text = match name {
        "protocol" => {
            include_str!("../../WhelkKit/Tests/WhelkKitTests/Fixtures/wire/protocol.json")
        }
        "mcp" => include_str!("../../WhelkKit/Tests/WhelkKitTests/Fixtures/wire/mcp-servers.json"),
        "archive" => include_str!("../../libwhelk/fixtures/archive/reference.json"),
        _ => unreachable!("no fixture named {name}"),
    };
    serde_json::from_str(text).expect("each fixture is JSON")
}

fn hub() -> Mock {
    Mock::start(
        "server",
        &["--alias", "Run the tests=!test", "--output-step", "10"],
    )
}

fn session(mock: &Mock) -> String {
    let answer = mock.request(
        "POST",
        "/session",
        Some(TOKEN),
        Some(json!({ "workspace": "~/whelk" })),
    );
    answer.body["session_id"]
        .as_str()
        .expect("a session id")
        .to_string()
}

fn post(mock: &Mock, id: &str, text: &str) -> Value {
    mock.request(
        "POST",
        &format!("/session/{id}/message"),
        Some(TOKEN),
        Some(json!({ "text": text })),
    )
    .body
}

fn events(mock: &Mock, id: &str, timeout_ms: u64, dones: usize) -> Vec<Value> {
    let since = contract()["replay_from_start"]
        .as_i64()
        .expect("a replay cursor");
    let lines = mock.stream_lines(&format!("/events?session={id}&since={since}"), Some(TOKEN));
    events_until(&lines, Duration::from_millis(timeout_ms), dones)
}

fn types(events: &[Value]) -> Vec<String> {
    events
        .iter()
        .map(|it| it["type"].as_str().unwrap_or_default().to_string())
        .collect()
}

fn assert_in_contract(events: &[Value]) {
    let contract = contract();
    let may_emit = contract["may_emit"].as_array().expect("a list");
    for event in events {
        assert!(
            may_emit.contains(&event["type"]),
            "{} is not in the contract",
            event["type"]
        );
    }
}

fn answer_card(mock: &Mock, id: &str, card: &Value, option: &str) {
    let request_id = card["request_id"].as_str().expect("a request id");
    mock.request(
        "POST",
        &format!("/session/{id}/permissions/{request_id}"),
        Some(TOKEN),
        Some(json!({ "option_id": option })),
    );
}

#[test]
fn a_request_with_no_token_is_refused() {
    let mock = hub();
    assert_eq!(mock.request("GET", "/app", None, None).status, 401);
    assert_eq!(mock.request("GET", "/app", Some("wrong"), None).status, 401);
}

#[test]
fn a_blank_workspace_is_refused_matching_the_real_server() {
    let mock = hub();
    for body in [json!({}), json!({ "workspace": "   " })] {
        assert_eq!(
            mock.request("POST", "/session", Some(TOKEN), Some(body))
                .status,
            400
        );
    }
}

#[test]
fn every_event_the_mock_emits_is_one_the_contract_lists() {
    let mock = hub();
    let id = session(&mock);
    post(&mock, &id, "!notool hello");
    let emitted = events(&mock, &id, 8000, 1);
    assert!(!emitted.is_empty());
    assert_in_contract(&emitted);
}

#[test]
fn a_delegate_call_starts_children_on_the_call_and_each_child_opens_as_its_own_session() {
    let mock = Mock::start("server", &["--delegate-step", "50"]);
    let id = session(&mock);
    post(&mock, &id, "!delegate audit the repo");
    let emitted = events(&mock, &id, 15000, 1);
    assert_in_contract(&emitted);
    let call = emitted
        .iter()
        .find(|it| it["type"] == "tool_call_start" && it["name"] == "delegate")
        .expect("a delegate call");
    let starts: Vec<&Value> = emitted
        .iter()
        .filter(|it| it["type"] == "child_session_start")
        .collect();
    let ends: Vec<&Value> = emitted
        .iter()
        .filter(|it| it["type"] == "child_session_end")
        .collect();
    assert_eq!(starts.len(), 2);
    assert!(starts
        .iter()
        .all(|it| it["tool_call_id"] == call["tool_call_id"]));
    let started: Vec<&Value> = starts.iter().map(|it| &it["session_id"]).collect();
    let ended: Vec<&Value> = ends.iter().map(|it| &it["session_id"]).collect();
    assert_eq!(started, ended);
    assert!(ends.iter().all(|it| it["status"] == "completed"));

    let child = events(
        &mock,
        starts[0]["session_id"].as_str().expect("an id"),
        8000,
        1,
    );
    let text: String = child
        .iter()
        .filter(|it| it["type"] == "message_delta")
        .filter_map(|it| it["text"].as_str())
        .collect();
    assert!(text.contains(starts[0]["prompt"].as_str().expect("a prompt")));
    assert!(text.contains(ends[0]["answer"].as_str().expect("an answer")));
}

#[test]
fn a_test_run_streams_its_output_on_the_call_before_the_call_ends() {
    let mock = hub();
    let id = session(&mock);
    post(&mock, &id, "!test run the record tests");
    let asked = events(&mock, &id, 3000, 1);
    let card = asked
        .iter()
        .find(|it| it["type"] == "permission_request")
        .expect("a card")
        .clone();
    assert_eq!(card["detail"], "cargo test --workspace");
    answer_card(&mock, &id, &card, "once");
    let emitted = events(&mock, &id, 15000, 1);
    assert_in_contract(&emitted);
    let kinds = types(&emitted);
    let outputs: Vec<&Value> = emitted
        .iter()
        .filter(|it| it["type"] == "tool_call_output")
        .collect();
    let end = kinds
        .iter()
        .position(|it| it == "tool_call_end")
        .expect("the call ends");
    assert!(!outputs.is_empty());
    assert!(outputs
        .iter()
        .all(|it| it["tool_call_id"] == card["tool_call_id"]));
    assert!(
        kinds
            .iter()
            .rposition(|it| it == "tool_call_output")
            .expect("output")
            < end
    );
    assert_eq!(emitted[end]["status"], "completed");
}

#[test]
fn a_mid_turn_steer_answers_ok_and_runs_as_the_next_turn_echoing_no_user_event() {
    let mock = hub();
    let id = session(&mock);
    post(&mock, &id, "!notool check the system");
    thread::sleep(Duration::from_millis(100));
    let steer = post(&mock, &id, "!notool actually, stop");
    assert_eq!(steer, contract()["responses"]["message"]);

    let emitted = events(&mock, &id, 6000, 2);
    assert!(!emitted.iter().any(|it| it["role"] == "user"));
    assert!(!emitted
        .iter()
        .any(|it| it.to_string().contains("actually, stop")));
    let kinds = types(&emitted);
    assert_eq!(kinds.iter().filter(|it| *it == "turn_accepted").count(), 2);
    assert_eq!(kinds.iter().filter(|it| *it == "done").count(), 2);
}

#[test]
fn an_aliased_phrase_runs_the_test_suite_and_streams_its_output_after_the_approval() {
    let mock = hub();
    let id = session(&mock);
    post(&mock, &id, "Run the tests");
    let parked = events(&mock, &id, 1500, 1);
    let card = parked
        .iter()
        .find(|it| it["type"] == "permission_request")
        .expect("a card")
        .clone();
    assert_eq!(card["detail"], "cargo test --workspace");
    answer_card(&mock, &id, &card, "once");
    let emitted = events(&mock, &id, 8000, 1);
    assert_in_contract(&emitted);
    let output: Vec<&Value> = emitted
        .iter()
        .filter(|it| it["type"] == "tool_call_output")
        .collect();
    assert!(output.len() > 1);
    let kinds = types(&emitted);
    let last_output = kinds
        .iter()
        .rposition(|it| it == "tool_call_output")
        .expect("output");
    assert!(
        last_output
            < kinds
                .iter()
                .position(|it| it == "tool_call_end")
                .expect("the call ends")
    );
    let text: String = output.iter().filter_map(|it| it["text"].as_str()).collect();
    assert!(text.contains("214 passed"));
}

#[test]
fn a_rejected_card_ends_the_call_cancelled_and_the_turn_ends_naturally() {
    let mock = hub();
    let id = session(&mock);
    post(&mock, &id, "check the system");
    let parked = events(&mock, &id, 1500, 1);
    let card = parked
        .iter()
        .find(|it| it["type"] == "permission_request")
        .expect("a card")
        .clone();
    answer_card(&mock, &id, &card, "reject");
    let emitted = events(&mock, &id, 8000, 1);
    let end = emitted
        .iter()
        .find(|it| it["type"] == "tool_call_end")
        .expect("the call ends");
    assert_eq!(end["status"], "cancelled");
    let last_end = emitted
        .iter()
        .rfind(|it| it["type"] == "message_end")
        .expect("the message ends");
    assert_eq!(last_end["stop_reason"], "natural");
}

#[test]
fn the_permission_card_carries_the_contracts_fields_and_options() {
    let mock = hub();
    let id = session(&mock);
    post(&mock, &id, "check the system");
    let emitted = events(&mock, &id, 3000, 1);
    let card = emitted
        .iter()
        .find(|it| it["type"] == "permission_request")
        .expect("a card");
    let contract = contract();
    for field in contract["permission_request"]["required"]
        .as_array()
        .expect("a list")
    {
        assert!(
            card.get(field.as_str().expect("a name")).is_some(),
            "the card has no {field}"
        );
    }
    assert_eq!(card["options"], contract["permission_request"]["options"]);
    assert_eq!(emitted[0]["type"], "turn_accepted");
}

#[test]
fn an_abort_with_a_card_up_resolves_it_as_turn_ended_and_delete_says_torn_down() {
    let mock = hub();
    let id = session(&mock);
    post(&mock, &id, "check the system");
    events(&mock, &id, 2000, 1);
    let aborted = mock.request("POST", &format!("/session/{id}/abort"), Some(TOKEN), None);
    let contract = contract();
    assert_eq!(aborted.body, contract["responses"]["permissions"]);
    let emitted = events(&mock, &id, 1500, 1);
    let resolved = emitted
        .iter()
        .find(|it| it["type"] == "permission_resolved")
        .expect("a resolution");
    assert_eq!(resolved["resolution"], "turn_ended");
    assert_eq!(emitted.last().expect("events")["type"], "done");

    let shown = mock
        .request("GET", &format!("/session/{id}"), Some(TOKEN), None)
        .body;
    for field in contract["responses"]["session"]["fields"]
        .as_array()
        .expect("a list")
    {
        assert!(
            shown.get(field.as_str().expect("a name")).is_some(),
            "the session has no {field}"
        );
    }
    let gone = mock.request("DELETE", &format!("/session/{id}"), Some(TOKEN), None);
    assert_eq!(gone.body, json!({ "torn_down": true }));
    assert_eq!(
        mock.request("GET", &format!("/session/{id}"), Some(TOKEN), None)
            .status,
        404
    );
}

#[test]
fn the_mock_never_streams_the_arm_boundary_and_done_is_the_last_event() {
    let mock = hub();
    let id = session(&mock);
    post(&mock, &id, "!notool hello");
    let emitted = events(&mock, &id, 8000, 1);
    assert!(!emitted.iter().any(|it| it["type"] == "agent_boundary"));
    assert_eq!(
        emitted.last().expect("events")["type"],
        contract()["terminal_ordering"]["last_event"]
    );
}

#[test]
fn a_scripted_error_ends_the_message_with_an_error_and_then_done() {
    let mock = hub();
    let id = session(&mock);
    post(&mock, &id, "!error");
    let emitted = events(&mock, &id, 3000, 1);
    assert_eq!(
        types(&emitted),
        [
            "turn_accepted",
            "message_start",
            "error",
            "message_end",
            "done"
        ]
    );
    assert_eq!(emitted[3]["stop_reason"], "error");
}

#[test]
fn the_handshake_answers_the_shared_protocol_number() {
    let mock = hub();
    let answer = mock.request("GET", "/app", Some(TOKEN), None);
    assert_eq!(answer.status, 200);
    assert_eq!(answer.body["protocol"], fixture("protocol")["protocol"]);
    assert_eq!(answer.body["name"], "whelk-mock-server-api");
}

#[test]
fn a_stored_archive_replays_as_a_session_event_for_event() {
    let mock = hub();
    let archive = fixture("archive");
    let answer = mock.request(
        "POST",
        "/session/import",
        Some(TOKEN),
        Some(json!({ "archive": archive })),
    );
    assert_eq!(answer.status, 200);
    assert_eq!(answer.body["session_id"], archive["session"]["id"]);
    let rows = archive["events"].as_array().expect("a list");
    assert_eq!(answer.body["events"], rows.len());
    let id = answer.body["session_id"].as_str().expect("an id");
    let replayed = events(&mock, id, 1500, usize::MAX);
    let expected: Vec<String> = rows
        .iter()
        .map(|row| row["event"]["type"].as_str().expect("a type").to_string())
        .collect();
    assert_eq!(types(&replayed), expected);
    assert_in_contract(&replayed);
    let described = mock
        .request("GET", &format!("/session/{id}"), Some(TOKEN), None)
        .body;
    assert_eq!(described["model"], archive["session"]["model"]);
}

#[test]
fn something_that_is_not_an_archive_is_refused_by_name() {
    let mock = hub();
    let answer = mock.request(
        "POST",
        "/session/import",
        Some(TOKEN),
        Some(json!({ "archive": { "version": 9 } })),
    );
    assert_eq!(answer.status, 400);
    assert!(answer.body["error"]
        .as_str()
        .expect("an error")
        .contains("archive"));
}

fn hex(ch: char) -> String {
    ch.to_string().repeat(64)
}

fn seg(seq: i64, sealed: &str) -> Value {
    json!({ "conversation": hex('1'), "device": hex('2'), "seq": seq, "sealed": sealed })
}

#[test]
fn sync_segments_store_by_cursor_and_page_from_a_since_cursor() {
    let mock = hub();
    let space = hex('a');
    for seq in 1..=3 {
        let answer = mock.request(
            "POST",
            &format!("/sync/{space}/segments"),
            Some(TOKEN),
            Some(seg(seq, "AAAA")),
        );
        assert_eq!(answer.status, 201);
        assert_eq!(answer.body["cursor"], seq - 1);
    }
    let all = mock
        .request(
            "GET",
            &format!("/sync/{space}/segments?since=0"),
            Some(TOKEN),
            None,
        )
        .body;
    assert_eq!(all["next"], 3);
    let seqs: Vec<&Value> = all["segments"]
        .as_array()
        .expect("a list")
        .iter()
        .map(|it| &it["seq"])
        .collect();
    assert_eq!(seqs, [&json!(1), &json!(2), &json!(3)]);
    let tail = mock
        .request(
            "GET",
            &format!("/sync/{space}/segments?since=2"),
            Some(TOKEN),
            None,
        )
        .body;
    assert_eq!(tail["segments"].as_array().expect("a list").len(), 1);
    assert_eq!(tail["segments"][0]["cursor"], 2);
    assert_eq!(tail["next"], 3);
    let page = mock
        .request(
            "GET",
            &format!("/sync/{space}/segments?since=0&limit=2"),
            Some(TOKEN),
            None,
        )
        .body;
    assert_eq!(page["next"], 2);
    assert_eq!(
        mock.request(
            "GET",
            &format!("/sync/{space}/segments?since=x"),
            Some(TOKEN),
            None
        )
        .status,
        400
    );
}

#[test]
fn a_batch_of_sync_segments_takes_the_next_cursors_in_one_request() {
    let mock = hub();
    let space = hex('c');
    let path = format!("/sync/{space}/segments/batch");
    let batch = |segments: Value| {
        mock.request(
            "POST",
            &path,
            Some(TOKEN),
            Some(json!({ "segments": segments })),
        )
    };
    let answer = batch(json!([seg(1, "AAAA"), seg(2, "AAAA"), seg(3, "AAAA")]));
    assert_eq!(answer.status, 201);
    assert_eq!(answer.body["cursors"], json!([0, 1, 2]));
    let mut short = seg(5, "AAAA");
    short["device"] = json!("short");
    assert_eq!(batch(json!([seg(4, "AAAA"), short])).status, 400);
    assert_eq!(batch(json!([])).status, 400);
    let all = mock
        .request("GET", &format!("/sync/{space}/segments"), Some(TOKEN), None)
        .body;
    let seqs: Vec<&Value> = all["segments"]
        .as_array()
        .expect("a list")
        .iter()
        .map(|it| &it["seq"])
        .collect();
    assert_eq!(seqs, [&json!(1), &json!(2), &json!(3)]);
}

#[test]
fn a_bad_space_or_a_bad_segment_field_is_refused() {
    let mock = hub();
    assert_eq!(
        mock.request("GET", "/sync/NOTHEX/segments", Some(TOKEN), None)
            .status,
        400
    );
    let mut bad = seg(1, "AAAA");
    bad["conversation"] = json!("short");
    let answer = mock.request(
        "POST",
        &format!("/sync/{}/segments", hex('b')),
        Some(TOKEN),
        Some(bad),
    );
    assert_eq!(answer.status, 400);
}

#[test]
fn the_link_relay_fills_four_slots_in_order_write_once_then_closes() {
    let mock = hub();
    let created = mock.request("POST", "/sync/links", Some(TOKEN), None);
    assert_eq!(created.status, 201);
    let link = created.body["link"].as_str().expect("a link").to_string();
    assert_eq!(created.body["expires_in"], 600);
    let put = |slot: &str, data: &str| {
        mock.request(
            "PUT",
            &format!("/sync/links/{link}/{slot}"),
            Some(TOKEN),
            Some(json!({ "data": data })),
        )
        .status
    };
    assert_eq!(put("holder", "QQ"), 409);
    assert_eq!(put("commitment", "QQ"), 202);
    assert_eq!(put("commitment", "RR"), 409);
    let got = mock
        .request(
            "GET",
            &format!("/sync/links/{link}/commitment"),
            Some(TOKEN),
            None,
        )
        .body;
    assert_eq!(got["data"], "QQ");
    let empty = mock
        .request(
            "GET",
            &format!("/sync/links/{link}/holder"),
            Some(TOKEN),
            None,
        )
        .body;
    assert!(empty["data"].is_null());
    assert_eq!(put("holder", "SS"), 202);
    assert_eq!(put("joiner", "TT"), 202);
    assert_eq!(put("wrapped", "UU"), 202);
    assert_eq!(
        mock.request("DELETE", &format!("/sync/links/{link}"), Some(TOKEN), None)
            .status,
        202
    );
    assert_eq!(
        mock.request(
            "GET",
            &format!("/sync/links/{link}/wrapped"),
            Some(TOKEN),
            None
        )
        .status,
        404
    );
}

#[test]
fn the_named_mcp_servers_are_the_shared_fixtures_listing() {
    let mock = hub();
    let answer = mock.request("GET", "/mcp/servers", Some(TOKEN), None);
    assert_eq!(answer.status, 200);
    assert_eq!(answer.body, fixture("mcp")["listing"]);
    let bare = Mock::start("server", &["--no-mcp-servers"]);
    assert_eq!(
        bare.request("GET", "/mcp/servers", Some(TOKEN), None).body,
        json!({ "servers": [] })
    );
}

#[test]
fn a_session_takes_the_named_mcp_servers_it_may_hold_and_refuses_the_rest_by_name() {
    let mock = hub();
    let open = |names: Value| {
        mock.request(
            "POST",
            "/session",
            Some(TOKEN),
            Some(json!({ "workspace": "~/whelk", "mcp_servers": names })),
        )
    };
    let mcp = fixture("mcp");
    let taken = open(mcp["mcp_servers"].clone());
    assert_eq!(taken.status, 200);
    assert_eq!(taken.body["mcp_servers"], mcp["mcp_servers"]);
    let unknown = open(json!(["ghost"]));
    assert_eq!(unknown.status, 400);
    assert!(unknown.body["error"]
        .as_str()
        .expect("an error")
        .contains("`ghost`"));
    let unready = open(json!(["notes"]));
    assert_eq!(unready.status, 400);
    assert!(unready.body["error"]
        .as_str()
        .expect("an error")
        .contains("NOTES_TOKEN"));
}

#[test]
fn a_malformed_alias_is_refused_by_name_at_start() {
    let status = std::process::Command::new(env!("CARGO_BIN_EXE_whelk-mock"))
        .args(["server", "--port", "0", "--alias", "no-equals-sign"])
        .output()
        .expect("the binary runs");
    assert_eq!(status.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&status.stderr).contains("--alias takes"));
}
