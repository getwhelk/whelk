use serde_json::{json, Value};
use whelk_core::*;

fn samples() -> Vec<SessionEvent> {
    vec![
        SessionEvent::MessageStart(MessageStart {
            message_id: "m1".into(),
            role: Role::Assistant,
            model: Some("qwen3-30b".into()),
            server: None,
            supersedes: None,
            access: None,
        }),
        SessionEvent::MessageStart(MessageStart {
            message_id: "m9".into(),
            role: Role::User,
            model: None,
            server: None,
            supersedes: Some("m2".into()),
            access: None,
        }),
        SessionEvent::MessageDelta(MessageDelta {
            message_id: "m1".into(),
            channel: Channel::Text,
            text: "Hello".into(),
            output_tokens: None,
        }),
        SessionEvent::MessageDelta(MessageDelta {
            message_id: "m1".into(),
            channel: Channel::Reasoning,
            text: "thinking…".into(),
            output_tokens: None,
        }),
        SessionEvent::MessageEnd(MessageEnd {
            message_id: "m1".into(),
            stop_reason: StopReason::Natural,
            usage: Some(TokenUsage {
                prompt_tokens: Some(12),
                completion_tokens: Some(345),
                total_tokens: Some(357),
            }),
        }),
        SessionEvent::MessageEnd(MessageEnd {
            message_id: "m1".into(),
            stop_reason: StopReason::Cancelled,
            usage: None,
        }),
        SessionEvent::ToolCallStart(ToolCallStart {
            tool_call_id: "t1".into(),
            message_id: "m1".into(),
            name: "get_weather".into(),
            source: None,
            access: None,
        }),
        SessionEvent::ToolCallStart(ToolCallStart {
            tool_call_id: "t2".into(),
            message_id: "m1".into(),
            name: "github.list_prs".into(),
            source: Some(ToolSource {
                connector_id: "github".into(),
                badged: true,
                tier: None,
            }),
            access: None,
        }),
        SessionEvent::ToolCallUpdate(ToolCallUpdate {
            tool_call_id: "t1".into(),
            arguments_fragment: "{\"city\":\"Por".into(),
        }),
        SessionEvent::ToolCallEnd(ToolCallEnd {
            tool_call_id: "t1".into(),
            status: ToolCallStatus::Completed,
            result: None,
            parts: None,
            model_view: None,
        }),
        SessionEvent::PermissionRequest(PermissionRequest {
            request_id: "p1".into(),
            tool_call_id: Some("t1".into()),
            title: "Run `rm -rf build`?".into(),
            detail: Some("in ~/Projects/whelk".into()),
            options: vec![
                PermissionOption {
                    id: "allow".into(),
                    label: "Allow".into(),
                    kind: PermissionOptionKind::Allow,
                },
                PermissionOption {
                    id: "deny".into(),
                    label: "Deny".into(),
                    kind: PermissionOptionKind::Deny,
                },
            ],
            kind: None,
            patterns: None,
            always_scope: None,
            working_directory: None,
            agent: None,
            reversibility: None,
            anchor: None,
        }),
        SessionEvent::Error(SessionError {
            code: ErrorCode::Network,
            message: "Can't reach your server — is your VPN connected?".into(),
            underlying: Some("NSURLErrorDomain -1004".into()),
            message_id: Some("m1".into()),
            retry_after: None,
            message_key: None,
            message_args: None,
        }),
        SessionEvent::Done,
        SessionEvent::AgentBoundary(AgentBoundary {
            armed: true,
            harness: Some("opencode".into()),
            host: Some("http://gpu-box:41234".into()),
            workspace: Some("~/whelk".into()),
            session_id: Some("sess_123".into()),
            seeded_from_transcript: true,
        }),
        SessionEvent::AgentBoundary(AgentBoundary {
            armed: false,
            harness: None,
            host: None,
            workspace: None,
            session_id: None,
            seeded_from_transcript: false,
        }),
        SessionEvent::PermissionResolved(PermissionResolved {
            request_id: PermissionRequestId("p1".into()),
            resolution: PermissionResolution::Withdrawn,
        }),
    ]
}

#[test]
fn round_trips_every_variant_through_json() {
    for event in samples() {
        let encoded = serde_json::to_string(&event).expect("encode");
        let decoded: SessionEvent = serde_json::from_str(&encoded).expect("decode");
        assert_eq!(
            decoded,
            event,
            "round-trip mismatch for {}",
            event.type_tag()
        );
    }
}

#[test]
fn samples_exercise_the_full_tag_vocabulary() {
    let events = samples();
    let mut tags: Vec<&str> = events.iter().map(SessionEvent::type_tag).collect();
    tags.sort_unstable();
    tags.dedup();
    assert_eq!(
        tags,
        [
            "agent_boundary",
            "done",
            "error",
            "message_delta",
            "message_end",
            "message_start",
            "permission_request",
            "permission_resolved",
            "tool_call_end",
            "tool_call_start",
            "tool_call_update",
        ]
    );
}

#[test]
fn wire_format_is_stable_golden_decode() {
    let json = r#"{"type":"message_delta","message_id":"m1","channel":"text","text":"Hi"}"#;
    let decoded: SessionEvent = serde_json::from_str(json).expect("decode");
    assert_eq!(
        decoded,
        SessionEvent::MessageDelta(MessageDelta {
            message_id: "m1".into(),
            channel: Channel::Text,
            text: "Hi".into(),
            output_tokens: None,
        })
    );
}

#[test]
fn rust_decodes_canonical_swift_bytes() {
    let cases: &[(&str, SessionEvent)] = &[
        (
            r#"{"type":"message_start","message_id":"m1","role":"assistant","model":"qwen3-30b"}"#,
            SessionEvent::MessageStart(MessageStart {
                message_id: "m1".into(),
                role: Role::Assistant,
                model: Some("qwen3-30b".into()),
                server: None,
                supersedes: None,
                access: None,
            }),
        ),
        (
            r#"{"type":"message_end","message_id":"m1","stop_reason":"tool_use","usage":{"prompt_tokens":1,"completion_tokens":2,"total_tokens":3}}"#,
            SessionEvent::MessageEnd(MessageEnd {
                message_id: "m1".into(),
                stop_reason: StopReason::ToolUse,
                usage: Some(TokenUsage {
                    prompt_tokens: Some(1),
                    completion_tokens: Some(2),
                    total_tokens: Some(3),
                }),
            }),
        ),
        (
            r#"{"type":"tool_call_start","tool_call_id":"t1","message_id":"m1","name":"get_weather"}"#,
            SessionEvent::ToolCallStart(ToolCallStart {
                tool_call_id: "t1".into(),
                message_id: "m1".into(),
                name: "get_weather".into(),
                source: None,
                access: None,
            }),
        ),
        (
            r#"{"type":"tool_call_start","tool_call_id":"t2","message_id":"m1","name":"github.list_prs","source":{"connector_id":"github","badged":true}}"#,
            SessionEvent::ToolCallStart(ToolCallStart {
                tool_call_id: "t2".into(),
                message_id: "m1".into(),
                name: "github.list_prs".into(),
                source: Some(ToolSource {
                    connector_id: "github".into(),
                    badged: true,
                    tier: None,
                }),
                access: None,
            }),
        ),
        (
            r#"{"type":"tool_call_end","tool_call_id":"t1","status":"completed"}"#,
            SessionEvent::ToolCallEnd(ToolCallEnd {
                tool_call_id: "t1".into(),
                status: ToolCallStatus::Completed,
                result: None,
                parts: None,
                model_view: None,
            }),
        ),
        (
            r#"{"type":"error","code":"network","message":"boom","underlying":"NSURLErrorDomain -1004","message_id":"m1"}"#,
            SessionEvent::Error(SessionError {
                code: ErrorCode::Network,
                message: "boom".into(),
                underlying: Some("NSURLErrorDomain -1004".into()),
                message_id: Some("m1".into()),
                retry_after: None,
                message_key: None,
                message_args: None,
            }),
        ),
        (
            r#"{"type":"permission_request","request_id":"p1","tool_call_id":"t1","title":"Run?","options":[{"id":"allow","label":"Allow","kind":"allow_always"}]}"#,
            SessionEvent::PermissionRequest(PermissionRequest {
                request_id: "p1".into(),
                tool_call_id: Some("t1".into()),
                title: "Run?".into(),
                detail: None,
                options: vec![PermissionOption {
                    id: "allow".into(),
                    label: "Allow".into(),
                    kind: PermissionOptionKind::AllowAlways,
                }],
                kind: None,
                patterns: None,
                always_scope: None,
                working_directory: None,
                agent: None,
                reversibility: None,
                anchor: None,
            }),
        ),
        (r#"{"type":"done"}"#, SessionEvent::Done),
    ];
    for (bytes, expected) in cases {
        let decoded: SessionEvent = serde_json::from_str(bytes).expect("decode canonical bytes");
        assert_eq!(&decoded, expected, "decoding {bytes}");
    }
}

#[test]
fn wire_format_is_stable_golden_encode_keys() {
    let event = SessionEvent::MessageEnd(MessageEnd {
        message_id: "m1".into(),
        stop_reason: StopReason::ToolUse,
        usage: Some(TokenUsage {
            prompt_tokens: Some(1),
            completion_tokens: Some(2),
            total_tokens: Some(3),
        }),
    });
    let value: Value = serde_json::to_value(&event).expect("encode");
    assert_eq!(value["type"], json!("message_end"));
    assert_eq!(value["message_id"], json!("m1"));
    assert_eq!(value["stop_reason"], json!("tool_use"));
    assert_eq!(value["usage"]["prompt_tokens"], json!(1));
    assert_eq!(value["usage"]["completion_tokens"], json!(2));
    assert_eq!(value["usage"]["total_tokens"], json!(3));
}

#[test]
fn unknown_types_decode_to_unrecognized() {
    let json = r#"{"type":"holographic_frame","frame_id":"f1","payload":{"x":1}}"#;
    let decoded: SessionEvent = serde_json::from_str(json).expect("decode");
    let SessionEvent::Unrecognized(unknown) = &decoded else {
        panic!("expected an unrecognized event, got {decoded:?}");
    };
    assert_eq!(unknown.type_tag, "holographic_frame");
}

#[test]
fn an_unrecognized_event_re_encodes_verbatim() {
    let json = r#"{"type":"holographic_frame","frame_id":"f1","payload":{"x":1}}"#;
    let decoded: SessionEvent = serde_json::from_str(json).expect("decode");
    assert_eq!(
        serde_json::to_value(&decoded).unwrap(),
        json!({ "type": "holographic_frame", "frame_id": "f1", "payload": { "x": 1 } })
    );
    let round_tripped: SessionEvent =
        serde_json::from_str(&serde_json::to_string(&decoded).unwrap()).expect("re-decode");
    assert_eq!(round_tripped, decoded);
}

#[test]
fn message_start_server_round_trips() {
    let event = SessionEvent::MessageStart(MessageStart {
        message_id: "m1".into(),
        role: Role::Assistant,
        model: Some("qwen3-30b".into()),
        server: Some("mac-studio".into()),
        supersedes: None,
        access: None,
    });
    let value: Value = serde_json::to_value(&event).expect("encode");
    assert_eq!(
        value.get("server").and_then(Value::as_str),
        Some("mac-studio"),
        "server should be persisted: {value}"
    );
    let decoded: SessionEvent = serde_json::from_value(value).expect("decode");
    assert_eq!(decoded, event);

    let none = SessionEvent::MessageStart(MessageStart {
        message_id: "m1".into(),
        role: Role::Assistant,
        model: Some("qwen3-30b".into()),
        server: None,
        supersedes: None,
        access: None,
    });
    let value: Value = serde_json::to_value(&none).expect("encode");
    assert!(
        value.get("server").is_none(),
        "server should be omitted when None: {value}"
    );
}

#[test]
fn tool_call_source_round_trips() {
    let event = SessionEvent::ToolCallStart(ToolCallStart {
        tool_call_id: "t2".into(),
        message_id: "m1".into(),
        name: "github.list_prs".into(),
        source: Some(ToolSource {
            connector_id: "github".into(),
            badged: true,
            tier: None,
        }),
        access: None,
    });
    let value: Value = serde_json::to_value(&event).expect("encode");
    assert_eq!(value["source"]["connector_id"], json!("github"));
    assert_eq!(value["source"]["badged"], json!(true));
    let decoded: SessionEvent = serde_json::from_value(value).expect("decode");
    assert_eq!(decoded, event);

    let local = SessionEvent::ToolCallStart(ToolCallStart {
        tool_call_id: "t1".into(),
        message_id: "m1".into(),
        name: "read_file".into(),
        source: None,
        access: None,
    });
    let value: Value = serde_json::to_value(&local).expect("encode");
    assert!(
        value.get("source").is_none(),
        "source should be omitted when None: {value}"
    );
}

#[test]
fn absent_optionals_are_omitted_not_null() {
    let event = SessionEvent::MessageEnd(MessageEnd {
        message_id: "m1".into(),
        stop_reason: StopReason::Cancelled,
        usage: None,
    });
    let value: Value = serde_json::to_value(&event).expect("encode");
    let obj = value.as_object().unwrap();
    assert!(
        !obj.contains_key("usage"),
        "nil usage should be omitted: {value}"
    );
    assert_eq!(
        obj.len(),
        3,
        "expected only type/message_id/stop_reason: {value}"
    );
}

#[test]
fn shared_wire_fixtures_round_trip_and_match_canonical_bytes() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../WhelkKit/Tests/WhelkKitTests/Fixtures/wire/samples.jsonl"
    );
    let content = std::fs::read_to_string(path)
        .unwrap_or_else(|e| panic!("read shared wire fixtures at {path}: {e}"));
    let lines: Vec<&str> = content.lines().filter(|l| !l.trim().is_empty()).collect();
    assert_eq!(lines.len(), 51, "fixture line count drifted");

    let mut with_retry_after = 0;

    for line in lines {
        let event: SessionEvent =
            serde_json::from_str(line).unwrap_or_else(|e| panic!("decode {line}: {e}"));
        if let SessionEvent::Error(error) = &event {
            if error.retry_after.is_some() {
                with_retry_after += 1;
            }
        }
        let reencoded: Value = serde_json::to_value(&event).expect("encode");
        let canonical: Value = serde_json::from_str(line).unwrap();
        assert_eq!(
            reencoded, canonical,
            "round-trip diverged from canonical bytes: {line}"
        );
    }

    assert!(
        with_retry_after > 0,
        "no error sample populates retry_after, so the field round-trips as null and proves nothing"
    );
}

#[test]
fn unknown_events_round_trip_verbatim() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../WhelkKit/Tests/WhelkKitTests/Fixtures/wire/unknown-events.jsonl"
    );
    let text = std::fs::read_to_string(path).expect("shared unknown-event fixtures");
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    assert_eq!(lines.len(), 5, "unknown-event fixture line count drifted");

    for line in lines {
        let decoded: SessionEvent = serde_json::from_str(line).expect("decode");
        assert!(
            matches!(decoded, SessionEvent::Unrecognized(_)),
            "this build now recognizes {line}, so it is no longer an unknown-event case"
        );
        let before: serde_json::Value = serde_json::from_str(line).unwrap();
        let after: serde_json::Value =
            serde_json::from_str(&serde_json::to_string(&decoded).unwrap()).unwrap();
        assert_eq!(before, after, "fields were lost re-encoding {line}");
    }
}

#[test]
fn unknown_tool_result_kind_degrades_to_text() {
    let part: ToolResultPart =
        serde_json::from_str(r#"{"kind":"future-thing","text":"still readable"}"#).unwrap();
    assert_eq!(
        part,
        ToolResultPart::Text {
            text: "still readable".to_string()
        }
    );

    let event: SessionEvent = serde_json::from_str(
        r#"{"type":"tool_call_end","tool_call_id":"t1","status":"completed","parts":[{"kind":"future-thing","text":"x"}]}"#,
    )
    .unwrap();
    match event {
        SessionEvent::ToolCallEnd(end) => {
            assert_eq!(end.parts.unwrap().len(), 1);
        }
        other => panic!("expected tool_call_end, got {other:?}"),
    }
}

#[test]
fn known_tool_result_kind_still_validates() {
    let bad = serde_json::from_str::<ToolResultPart>(r#"{"kind":"diff","path":"a.swift"}"#);
    assert!(bad.is_err(), "a diff part with no diff must not decode");
}

#[test]
fn image_tool_result_part_round_trips() {
    let line = r#"{"kind":"image","media_type":"image/png","data":"iVBORw0KGgo="}"#;
    let part: ToolResultPart = serde_json::from_str(line).unwrap();
    assert_eq!(
        part,
        ToolResultPart::Image {
            media_type: "image/png".to_string(),
            data: "iVBORw0KGgo=".to_string(),
        }
    );
    let reencoded: Value = serde_json::to_value(&part).unwrap();
    assert_eq!(reencoded, serde_json::from_str::<Value>(line).unwrap());

    let missing =
        serde_json::from_str::<ToolResultPart>(r#"{"kind":"image","media_type":"image/png"}"#);
    assert!(
        missing.is_err(),
        "an image part with no data must not decode"
    );
}

#[test]
fn the_shared_fixture_covers_every_event_type() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../WhelkKit/Tests/WhelkKitTests/Fixtures/wire/samples.jsonl"
    );
    let content = std::fs::read_to_string(path)
        .unwrap_or_else(|e| panic!("read shared wire fixtures at {path}: {e}"));

    let expected: std::collections::BTreeSet<&str> = [
        "message_start",
        "message_delta",
        "message_end",
        "tool_call_start",
        "tool_call_update",
        "tool_call_output",
        "tool_call_end",
        "child_session_start",
        "child_session_end",
        "child_session_waiting",
        "permission_request",
        "permission_resolved",
        "error",
        "done",
        "agent_boundary",
        "prompt_queued",
        "prompt_dequeued",
        "turn_accepted",
        "context_snapshot",
        "verdict",
        "card_edit",
        "hunk_reverted",
        "council_start",
        "council_review",
        "council_end",
    ]
    .into_iter()
    .collect();
    let seen: std::collections::BTreeSet<String> = content
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|line| {
            let value: Value = serde_json::from_str(line).expect("fixture line is JSON");
            value["type"]
                .as_str()
                .expect("every line has a type tag")
                .to_string()
        })
        .collect();
    let seen: std::collections::BTreeSet<&str> = seen.iter().map(String::as_str).collect();
    assert_eq!(
        seen, expected,
        "the fixture no longer covers every event type"
    );
}

#[test]
fn an_unknown_error_reason_decodes_rather_than_failing() {
    let line = r#"{"type":"error","code":"server","message":"Something the future said.","message_key":"a_reason_from_a_newer_build"}"#;
    let event: SessionEvent = serde_json::from_str(line).expect("unknown reason must still decode");
    let SessionEvent::Error(error) = event else {
        panic!("expected an error event");
    };
    assert_eq!(error.message_key, Some(ErrorReason::Unknown));
    assert_eq!(error.message, "Something the future said.");
}

#[test]
fn a_reason_and_its_arguments_round_trip() {
    let line = r#"{"type":"error","code":"decode","message":"m","message_key":"frame_too_large","message_args":{"megabytes":"8"}}"#;
    let event: SessionEvent = serde_json::from_str(line).unwrap();
    let SessionEvent::Error(ref error) = event else {
        panic!("expected an error event");
    };
    assert_eq!(error.message_key, Some(ErrorReason::FrameTooLarge));
    assert_eq!(
        error.message_args.as_ref().unwrap().get("megabytes"),
        Some(&"8".to_string())
    );
    let reencoded: Value = serde_json::to_value(&event).unwrap();
    let canonical: Value = serde_json::from_str(line).unwrap();
    assert_eq!(reencoded, canonical);
}

#[test]
fn error_reason_vocabulary_matches_the_shared_file() {
    fn wire(reason: ErrorReason) -> Option<&'static str> {
        match reason {
            ErrorReason::InvalidBaseUrl => Some("invalid_base_url"),
            ErrorReason::ApiKeyRejected => Some("api_key_rejected"),
            ErrorReason::NoChatEndpoint => Some("no_chat_endpoint"),
            ErrorReason::ServerErrorStatus => Some("server_error_status"),
            ErrorReason::ModelSlowToRespond => Some("model_slow_to_respond"),
            ErrorReason::ConnectionDropped => Some("connection_dropped"),
            ErrorReason::TransportSecurityBlocked => Some("transport_security_blocked"),
            ErrorReason::ServerUnreachable => Some("server_unreachable"),
            ErrorReason::NotAChatStream => Some("not_a_chat_stream"),
            ErrorReason::FrameTooLarge => Some("frame_too_large"),
            ErrorReason::NoNetworkPath => Some("no_network_path"),
            ErrorReason::CleartextToPublicHost => Some("cleartext_to_public_host"),
            ErrorReason::AmbiguousHostLiteral => Some("ambiguous_host_literal"),
            ErrorReason::AgentRefused => Some("agent_refused"),
            ErrorReason::AgentUnknownHost => Some("agent_unknown_host"),
            ErrorReason::AgentTimedOut => Some("agent_timed_out"),
            ErrorReason::AgentNoNetwork => Some("agent_no_network"),
            ErrorReason::ProtocolHubBehind => Some("protocol_hub_behind"),
            ErrorReason::ProtocolHubUnknownVersion => Some("protocol_hub_unknown_version"),
            ErrorReason::ProtocolClientBehind => Some("protocol_client_behind"),
            ErrorReason::RateLimited => Some("rate_limited"),
            ErrorReason::RateLimitedUntil => Some("rate_limited_until"),
            ErrorReason::TurnCutOff => Some("turn_cut_off"),
            ErrorReason::TurnNeverStarted => Some("turn_never_started"),
            ErrorReason::StreamUnreadable => Some("stream_unreadable"),
            ErrorReason::OnDeviceInterrupted => Some("on_device_interrupted"),
            ErrorReason::OnDeviceUnavailable => Some("on_device_unavailable"),
            ErrorReason::NoServer => Some("no_server"),
            ErrorReason::OnDeviceNotDownloaded => Some("on_device_not_downloaded"),
            ErrorReason::OnDeviceTooLong => Some("on_device_too_long"),
            ErrorReason::AgentReportedError => Some("agent_reported_error"),
            ErrorReason::AgentServerReportedError => Some("agent_server_reported_error"),
            ErrorReason::CloudModelReportedError => Some("cloud_model_reported_error"),
            ErrorReason::AgentAnsweredWithoutSession => Some("agent_answered_without_session"),
            ErrorReason::ServerFailedUnclassified => Some("server_failed_unclassified"),
            ErrorReason::CloudFailedUnclassified => Some("cloud_failed_unclassified"),
            ErrorReason::AgentFailedUnclassified => Some("agent_failed_unclassified"),
            ErrorReason::ServerSaid => Some("server_said"),
            ErrorReason::SeatRequired => Some("seat_required"),
            ErrorReason::ServerAnswerUnreadable => Some("server_answer_unreadable"),
            ErrorReason::ArmedTailStopped => Some("armed_tail_stopped"),
            ErrorReason::AnswerGone => Some("answer_gone"),
            ErrorReason::UpstreamRetrying => Some("upstream_retrying"),
            ErrorReason::AgentSendFailed => Some("agent_send_failed"),
            ErrorReason::AgentAnswerFailed => Some("agent_answer_failed"),
            ErrorReason::AgentMissingBackend => Some("agent_missing_backend"),
            ErrorReason::RecordWriteRefused => Some("record_write_refused"),
            ErrorReason::SshUnreachable => Some("ssh_unreachable"),
            ErrorReason::SshKeyRejected => Some("ssh_key_rejected"),
            ErrorReason::SshHostKeyChanged => Some("ssh_host_key_changed"),
            ErrorReason::PiLaunchFailed => Some("pi_launch_failed"),
            ErrorReason::SshConnectionDropped => Some("ssh_connection_dropped"),
            ErrorReason::NoModelKnown => Some("no_model_known"),
            ErrorReason::ConnectorOff => Some("connector_off"),
            ErrorReason::Unknown => None,
        }
    }

    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../WhelkKit/Tests/WhelkKitTests/Fixtures/wire/error-reasons.txt"
    );
    let text = std::fs::read_to_string(path).expect("error-reasons.txt is readable");
    let expected: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .collect();

    for value in &expected {
        let json = format!("\"{value}\"");
        let reason: ErrorReason = serde_json::from_str(&json).expect("a listed reason decodes");
        assert_ne!(
            reason,
            ErrorReason::Unknown,
            "{value} is in the shared file and this build does not know it"
        );
        assert_eq!(
            wire(reason),
            Some(*value),
            "{value} decoded to a reason that re-encodes differently"
        );
    }

    assert_eq!(
        expected.len(),
        54,
        "the shared reason list changed; update every client and this count together"
    );
}

#[test]
fn every_snapshot_sample_accounts_for_the_text_it_injected() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../WhelkKit/Tests/WhelkKitTests/Fixtures/wire/samples.jsonl"
    );
    let text = std::fs::read_to_string(path).expect("the shared fixture");
    let mut checked = 0;
    for line in text.lines().filter(|line| !line.trim().is_empty()) {
        let value: Value = serde_json::from_str(line).expect("fixture line is JSON");
        if value["type"] != "context_snapshot" {
            continue;
        }
        let injected = value["text"].as_str().expect("text is a string").len();
        let counted: u64 = value["files"]
            .as_array()
            .expect("files is an array")
            .iter()
            .map(|file| file["bytes"].as_u64().expect("bytes is a number"))
            .sum();
        assert_eq!(
            counted as usize, injected,
            "the file byte counts do not add up to the injected text: {line}"
        );
        checked += 1;
    }
    assert!(
        checked >= 3,
        "the fixture stopped carrying snapshot samples, so this checks nothing"
    );
}

#[test]
fn unknown_values_decode_to_their_named_event_with_the_unknown_arm() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../WhelkKit/Tests/WhelkKitTests/Fixtures/wire/unknown-values.jsonl"
    );
    let text = std::fs::read_to_string(path).expect("shared unknown-value fixtures");
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    assert_eq!(lines.len(), 5, "unknown-value fixture line count drifted");
    for line in lines {
        let decoded: SessionEvent = serde_json::from_str(line).expect("decode");
        match decoded {
            SessionEvent::MessageStart(start) => assert_eq!(start.role, Role::Unknown),
            SessionEvent::MessageDelta(delta) => assert_eq!(delta.channel, Channel::Unknown),
            SessionEvent::MessageEnd(end) => assert_eq!(end.stop_reason, StopReason::Unknown),
            SessionEvent::ToolCallEnd(end) => assert_eq!(end.status, ToolCallStatus::Unknown),
            SessionEvent::Error(error) => assert_eq!(error.code, ErrorCode::Unknown),
            other => panic!("{line} decoded as {other:?}, not its named event"),
        }
    }
}
