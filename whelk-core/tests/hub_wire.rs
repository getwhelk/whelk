mod chat_wire;

use std::collections::HashMap;

use chat_wire::{fixture, request_json, text};
use serde_json::{json, Value};
use whelk_core::client_failure::ClientFailure;
use whelk_core::hub_wire::*;

fn string(value: &Value) -> String {
    text(value).unwrap()
}

fn call(name: &str, args: &Value) -> HubCall {
    let session = || string(&args["session_id"]);
    match name {
        "handshake" => hub_handshake_call(),
        "mint" => {
            let ask = &args["ask"];
            hub_mint_call(
                HubSessionAsk {
                    workspace: string(&ask["workspace"]),
                    model: string(&ask["model"]),
                    model_endpoint: text(&ask["model_endpoint"]),
                    system_prompt: text(&ask["system_prompt"]),
                    policy: text(&ask["policy"]),
                    mcp_servers: serde_json::from_value(ask["mcp_servers"].clone()).unwrap(),
                    skills: ask
                        .get("skills")
                        .and_then(|value| serde_json::from_value(value.clone()).ok())
                        .unwrap_or_default(),
                    git: None,
                },
                string(&args["path"]),
            )
        }
        "events" => hub_events_call(session(), args["since"].as_i64()),
        "message" => hub_message_call(
            session(),
            string(&args["text"]),
            text(&args["queue_id"]),
            text(&args["message_id"]),
            serde_json::from_value(args["images"].clone()).unwrap(),
            args["timeout_seconds"].as_u64().unwrap() as u32,
        ),
        "model" => hub_model_call(session(), string(&args["model"])),
        "permission" => hub_permission_call(
            session(),
            string(&args["request_id"]),
            string(&args["option_id"]),
        ),
        "abort" => hub_abort_call(session()),
        "change_diff" => hub_change_diff_call(session(), string(&args["path"])),
        "write_changes" => hub_write_changes_call(
            session(),
            string(&args["action"]),
            serde_json::from_value::<HashMap<String, String>>(args["fields"].clone()).unwrap(),
        ),
        "rewind" => hub_rewind_call(session(), args["index"].as_i64().unwrap()),
        "start_loop" => hub_start_loop_call(
            session(),
            string(&args["prompt"]),
            args["max_iterations"].as_u64().unwrap() as u32,
            text(&args["done_marker"]),
            args["max_spend_micros"].as_u64().unwrap(),
        ),
        "verdict" => hub_verdict_call(
            session(),
            string(&args["message_id"]),
            string(&args["verdict"]),
            text(&args["correction"]),
        ),
        "stop_loop" => hub_stop_loop_call(session()),
        "set_connector" => hub_set_connector_call(
            session(),
            string(&args["connector_id"]),
            args["enabled"].as_bool().unwrap(),
        ),
        "connector_access" => {
            hub_connector_access_call(string(&args["connector_id"]), string(&args["access"]))
        }
        "mentions" => hub_mentions_call(session(), string(&args["prefix"])),
        "rollback_tool" => {
            hub_rollback_tool_call(string(&args["name"]), args["version"].as_i64().unwrap())
        }
        other => panic!("no call {other}"),
    }
}

#[test]
fn every_hub_call_builds_the_request_the_fixture_says() {
    let fixture = fixture("hub-wire.json");
    let base = string(&fixture["base_url"]);
    let bearer = text(&fixture["bearer"]);
    let cases = fixture["calls"].as_array().unwrap();
    assert_eq!(cases.len(), 17);
    for case in cases {
        let built = call(case["call"].as_str().unwrap(), &case["args"]);
        let timeout = built.timeout_seconds;
        let mut got = request_json(Some(hub_wire_request(base.clone(), built, bearer.clone())));
        got["timeout_seconds"] = json!(timeout);
        assert_eq!(got, case["expected"], "{}", case["call"]);
    }
}

#[test]
fn the_handshake_reads_each_shape_and_checks_the_protocol() {
    let fixture = fixture("hub-wire.json");
    for case in fixture["handshakes"].as_array().unwrap() {
        let handshake = hub_handshake(
            case["status"].as_u64().unwrap() as u16,
            string(&case["body"]),
        );
        assert_eq!(
            serde_json::to_value(&handshake).unwrap(),
            case["expected"],
            "{}",
            case["body"]
        );
        let refused = hub_incompatibility(handshake, "mini.local:8787".into());
        assert_eq!(refused.is_none(), case["compatible"].as_bool().unwrap());
    }
}

#[test]
fn a_403_is_a_seat_refusal_only_when_the_server_names_a_seat() {
    let fixture = fixture("hub-wire.json");
    for case in fixture["refusals"].as_array().unwrap() {
        let failure = hub_refusal(
            case["status"].as_u64().unwrap() as u16,
            string(&case["body"]),
        );
        let kind = match failure {
            ClientFailure::ServerRefused { .. } => "server_refused",
            ClientFailure::Chat { .. } => "http",
            other => panic!("unexpected {other:?}"),
        };
        assert_eq!(kind, case["expected"].as_str().unwrap(), "{}", case["body"]);
    }
}

#[test]
fn a_refusal_retries_with_the_member_only_when_it_differs() {
    let fixture = fixture("hub-wire.json");
    for case in fixture["retries"].as_array().unwrap() {
        assert_eq!(
            hub_retry_bearer(
                case["status"].as_u64().unwrap() as u16,
                text(&case["token"]),
                text(&case["member"]),
            ),
            text(&case["bearer"]),
            "{case}"
        );
    }
}

fn decode(name: &str, case: &Value) -> Value {
    let body = string(&case["body"]);
    let value = |it: Option<Value>| it.unwrap_or(Value::Null);
    match name {
        "session_id" => json!(hub_session_id(body)),
        "images_withheld" => json!(hub_images_withheld(body)),
        "auth_url" => json!(hub_auth_url(body, string(&case["base_url"]))),
        "checkpoints" => value(hub_checkpoints(body).map(|it| serde_json::to_value(it).unwrap())),
        "connectors" => value(hub_connectors(body).map(|it| serde_json::to_value(it).unwrap())),
        "mentions" => serde_json::to_value(hub_mentions(body)).unwrap(),
        "mcp_servers" => value(hub_mcp_servers(body).map(|it| serde_json::to_value(it).unwrap())),
        "brought" => value(hub_brought(body).map(|it| serde_json::to_value(it).unwrap())),
        "loop_status" => value(hub_loop_status(body).map(|it| serde_json::to_value(it).unwrap())),
        "sessions" => value(hub_sessions(body).map(|it| serde_json::to_value(it).unwrap())),
        "vitals" => value(hub_vitals(body).map(|it| serde_json::to_value(it).unwrap())),
        "digest" => value(hub_digest(body).map(|it| serde_json::to_value(it).unwrap())),
        "away" => value(hub_away(body).map(|it| serde_json::to_value(it).unwrap())),
        "tool_review" => value(hub_tool_review(body).map(|it| serde_json::to_value(it).unwrap())),
        other => panic!("no decoder {other}"),
    }
}

#[test]
fn the_away_call_carries_the_since_the_device_keeps() {
    let call = hub_away_call(Some(1_794_530_000_000));
    assert_eq!(call.path, "away");
    assert_eq!(call.query.len(), 1);
    assert_eq!(call.query[0].name, "since");
    assert_eq!(call.query[0].value, "1794530000000");
    assert!(hub_away_call(None).query.is_empty());
}

#[test]
fn every_hub_answer_decodes_as_the_fixture_says() {
    let fixture = fixture("hub-wire.json");
    for (name, cases) in fixture["decodes"].as_object().unwrap() {
        for case in cases.as_array().unwrap() {
            assert_eq!(
                decode(name, case),
                case["expected"],
                "{name}: {}",
                case["body"]
            );
        }
    }
}

fn bytes(base64: &Value) -> Vec<u8> {
    whelk_core::codec::base64_decode(
        base64.as_str().unwrap(),
        whelk_core::codec::Alphabet::Standard,
    )
    .unwrap()
}

fn server_call(name: &str, args: &Value) -> HubCall {
    use whelk_core::server_wire::*;
    match name {
        "seat_accept" => seat_accept_call(string(&args["code"]), string(&args["sub"])),
        "partner_grant" => partner_grant_call(
            string(&args["partner"]),
            serde_json::from_value(args["allowed_models"].clone()).unwrap(),
            args["rate_per_min"].as_i64().unwrap(),
            args["expires_seconds"].as_i64().unwrap(),
            args["renewable"].as_bool().unwrap(),
        ),
        "revoke_partner_grant" => revoke_partner_grant_call(string(&args["id"])),
        "sync_segment" => sync_segment_call(
            string(&args["space"]),
            string(&args["conversation_tag"]),
            string(&args["device_tag"]),
            args["seq"].as_u64().unwrap(),
            bytes(&args["sealed_base64"]),
        ),
        "sync_list" => sync_list_call(
            string(&args["space"]),
            args["since"].as_u64().unwrap(),
            args["limit"].as_u64().unwrap() as u32,
        ),
        "sync_put_slot" => sync_put_slot_call(
            string(&args["link"]),
            string(&args["slot"]),
            bytes(&args["data_base64"]),
        ),
        other => panic!("no server call {other}"),
    }
}

#[test]
fn every_seat_and_sync_call_builds_the_request_the_fixture_says() {
    let fixture = fixture("hub-wire.json");
    let base = string(&fixture["base_url"]);
    let bearer = text(&fixture["bearer"]);
    for case in fixture["server_calls"].as_array().unwrap() {
        let built = server_call(case["call"].as_str().unwrap(), &case["args"]);
        let timeout = built.timeout_seconds;
        let mut got = request_json(Some(hub_wire_request(base.clone(), built, bearer.clone())));
        got["timeout_seconds"] = json!(timeout);
        assert_eq!(got, case["expected"], "{}", case["call"]);
    }
}

#[test]
fn every_seat_and_sync_answer_decodes_as_the_fixture_says() {
    use whelk_core::server_wire::*;
    let fixture = fixture("hub-wire.json");
    for (name, cases) in fixture["server_decodes"].as_object().unwrap() {
        for case in cases.as_array().unwrap() {
            let body = string(&case["body"]);
            let got = match name.as_str() {
                "seat_lease" => json!(seat_lease(body)),
                "license_info" => serde_json::to_value(license_info(body)).unwrap(),
                "served_models" => serde_json::to_value(served_models(body)).unwrap(),
                "renewable_grants" => serde_json::to_value(renewable_grants(body)).unwrap(),
                "sync_cursor" => json!(sync_cursor(body)),
                "sync_slot" => serde_json::to_value(sync_slot(body)).unwrap(),
                "sync_segments" => serde_json::to_value(sync_segments(body)).unwrap(),
                other => panic!("no decoder {other}"),
            };
            assert_eq!(got, case["expected"], "{name}: {}", case["body"]);
        }
    }
    for case in fixture["seat_warning_days"].as_array().unwrap() {
        assert_eq!(
            json!(seat_warning_days(
                case["exp"].as_i64().unwrap(),
                case["now"].as_i64().unwrap()
            )),
            case["expected"]
        );
    }
}
