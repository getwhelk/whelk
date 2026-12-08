#![allow(dead_code)]

use serde_json::{json, Value};
use whelk_core::openai_chat::{ChatFailure, TransportFailure, WireRequest};

pub fn fixture(name: &str) -> Value {
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../WhelkKit/Tests/WhelkKitTests/Fixtures/wire")
        .join(name);
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

pub fn text(value: &Value) -> Option<String> {
    value.as_str().map(str::to_string)
}

pub fn request_json(request: Option<WireRequest>) -> Value {
    let Some(request) = request else {
        return Value::Null;
    };
    let headers: serde_json::Map<String, Value> = request
        .headers
        .into_iter()
        .map(|header| (header.name, Value::String(header.value)))
        .collect();
    let mut out = json!({ "url": request.url, "method": request.method, "headers": headers });
    if let Some(body) = request.body {
        out["body"] = serde_json::from_str(&body).unwrap();
    }
    out
}

pub fn transport_kind(wire: &str) -> TransportFailure {
    match wire {
        "timed_out" => TransportFailure::TimedOut,
        "connection_lost" => TransportFailure::ConnectionLost,
        "cannot_connect" => TransportFailure::CannotConnect,
        "unknown_host" => TransportFailure::UnknownHost,
        "offline" => TransportFailure::Offline,
        "transport_security" => TransportFailure::TransportSecurity,
        _ => TransportFailure::Other,
    }
}

pub fn failure(value: &Value) -> ChatFailure {
    let (kind, fields) = value.as_object().unwrap().iter().next().unwrap();
    match kind.as_str() {
        "http" => ChatFailure::Http {
            status: fields["status"].as_u64().unwrap() as u16,
            body: fields["body"].as_str().unwrap().as_bytes().to_vec(),
            retry_after: text(&fields["retry_after"]),
            now_seconds: fields["now_seconds"].as_i64().unwrap_or_default(),
        },
        "transport" => ChatFailure::Transport {
            kind: transport_kind(fields["kind"].as_str().unwrap()),
            detail: text(&fields["detail"]).unwrap(),
        },
        "connectivity_timeout" => ChatFailure::ConnectivityTimeout {
            seconds: fields["seconds"].as_u64().unwrap() as u32,
        },
        "invalid_base_url" => ChatFailure::InvalidBaseUrl {
            raw: text(&fields["raw"]).unwrap(),
        },
        _ => ChatFailure::Unclassified {
            detail: text(&fields["detail"]).unwrap(),
        },
    }
}

pub fn assert_failure(case: &Value, classify: impl Fn(ChatFailure, Option<String>, u32) -> String) {
    let attempts = case["attempts"].as_u64().unwrap() as u32;
    let mut error: Value = serde_json::from_str(&classify(
        failure(&case["failure"]),
        Some("a-1".into()),
        attempts,
    ))
    .unwrap();
    error.as_object_mut().unwrap().remove("message");
    let mut expected = case["expected"].clone();
    expected["message_id"] = json!("a-1");
    assert_eq!(error, expected, "{}", case["failure"]);
}

pub fn ending(lines: &[String]) -> (Value, Value, Value) {
    let events: Vec<Value> = lines
        .iter()
        .map(|it| serde_json::from_str(it).unwrap())
        .collect();
    let find = |kind: &str, key: &str| {
        events
            .iter()
            .find(|it| it["type"] == kind)
            .map(|it| it[key].clone())
            .unwrap_or(Value::Null)
    };
    (
        find("error", "message_key"),
        find("message_end", "stop_reason"),
        events.last().unwrap()["type"].clone(),
    )
}
