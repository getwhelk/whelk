mod chat_wire;

use chat_wire::{failure, fixture, text};
use serde_json::{json, Value};
use whelk_core::client_failure::{
    client_failure_error_json, server_sentence_in, ClientFailure, UnreachableCause,
};

fn cause(wire: &str) -> UnreachableCause {
    match wire {
        "refused" => UnreachableCause::Refused,
        "unknown_host" => UnreachableCause::UnknownHost,
        "timed_out" => UnreachableCause::TimedOut,
        _ => UnreachableCause::NoNetwork,
    }
}

fn client_failure(value: &Value) -> ClientFailure {
    let (kind, fields) = value.as_object().unwrap().iter().next().unwrap();
    let address = || text(&fields["address"]).unwrap();
    match kind.as_str() {
        "chat" => ClientFailure::Chat {
            failure: failure(fields),
        },
        "not_speaking_sse" => ClientFailure::NotSpeakingSse,
        "frame_too_large" => ClientFailure::FrameTooLarge,
        "server_answer_unreadable" => ClientFailure::ServerAnswerUnreadable,
        "cleartext_to_public_host" => ClientFailure::CleartextToPublicHost,
        "ambiguous_host_literal" => ClientFailure::AmbiguousHostLiteral,
        "agent_unreachable" => ClientFailure::AgentUnreachable {
            address: address(),
            seconds: fields["seconds"].as_u64().unwrap() as u32,
            cause: cause(fields["cause"].as_str().unwrap()),
        },
        "agent_answered_without_session" => ClientFailure::AgentAnsweredWithoutSession,
        "protocol_mismatch" => ClientFailure::ProtocolMismatch {
            address: address(),
            hub: fields["hub"].as_u64().map(|it| it as u32),
            client: fields["client"].as_u64().unwrap() as u32,
        },
        "server_refused" => ClientFailure::ServerRefused {
            said: text(&fields["said"]).unwrap(),
        },
        "rate_limited" => ClientFailure::RateLimited {
            resets_at: fields["resets_at"].as_i64(),
        },
        other => panic!("unknown failure {other}"),
    }
}

#[test]
fn every_client_failure_classifies_as_the_fixture_says() {
    let cases = fixture("client-failures.json")["failures"].clone();
    for case in cases.as_array().unwrap() {
        let json = client_failure_error_json(client_failure(&case["failure"]), Some("a-1".into()));
        let mut error: Value = serde_json::from_str(&json).unwrap();
        assert!(error["message"].as_str().is_some_and(|it| !it.is_empty()));
        error.as_object_mut().unwrap().remove("message");
        let mut expected = case["expected"].clone();
        expected["message_id"] = json!("a-1");
        assert_eq!(error, expected, "{}", case["failure"]);
    }
}

#[test]
fn the_server_sentence_reads_each_shape_a_server_answers_in() {
    let cases = fixture("client-failures.json")["server_sentences"].clone();
    for case in cases.as_array().unwrap() {
        assert_eq!(
            server_sentence_in(text(&case["body"])),
            text(&case["said"]),
            "{}",
            case["body"]
        );
    }
}
