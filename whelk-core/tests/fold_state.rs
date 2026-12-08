use std::collections::{BTreeMap, BTreeSet};

use whelk_core::event::*;
use whelk_core::outbox::OutboxState;
use whelk_core::projection::*;

const FIXTURE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../WhelkKit/Tests/WhelkKitTests/Fixtures/wire/fold-state.json"
);

fn canonical() -> TranscriptState {
    TranscriptState {
        messages: vec![TranscriptMessage {
            id: MessageId("m1".into()),
            role: Role::Assistant,
            model: Some("qwen3".into()),
            server: Some("http://hub.local:41235".into()),
            supersedes: Some(MessageId("m0".into())),
            segments: vec![
                Segment::Text("an answer".into()),
                Segment::Reasoning("some thinking".into()),
                Segment::ToolCall(ToolCallView {
                    id: ToolCallId("t1".into()),
                    name: "read_file".into(),
                    arguments: "{\"path\":\"a.txt\"}".into(),
                    status: Some(ToolCallStatus::Completed),
                    result: Some("the bytes".into()),
                    parts: vec![ToolResultPart::Text {
                        text: "a part".into(),
                    }],
                    model_view: Some(ModelView {
                        fields: vec!["items.title".into()],
                        file: Some(".whelk/results/s1/t1.txt".into()),
                        redacted: vec![Redacted {
                            rule: "github-token".into(),
                            count: 1,
                        }],
                    }),
                    source: Some(ToolSource {
                        connector_id: "github".into(),
                        badged: true,
                        tier: None,
                    }),
                    live_output: String::new(),
                    children: Vec::new(),
                    revision: 0,
                }),
            ],
            stop_reason: Some(StopReason::Natural),
            usage: Some(TokenUsage {
                prompt_tokens: Some(11),
                completion_tokens: Some(22),
                total_tokens: Some(33),
            }),
            error: Some(SessionError {
                code: ErrorCode::RateLimited,
                message: "a sentence a reader still renders".into(),
                underlying: Some("429".into()),
                message_id: Some(MessageId("m1".into())),
                retry_after: Some(30),
                message_key: Some(ErrorReason::RateLimited),
                message_args: Some(BTreeMap::from([("seconds".to_string(), "30".to_string())])),
            }),
            started_at_ms: Some(1_700_000_000_000),
            first_delta_at_ms: Some(1_700_000_000_500),
            ended_at_ms: Some(1_700_000_001_000),
            output_tokens: Some(42),
            mentions: vec![ContextSnapshot {
                message_id: MessageId("m1".into()),
                mention: "@src".into(),
                root: Some("/w".into()),
                text: "the injected text".into(),
                files: vec![SnapshotFile {
                    path: "a.txt".into(),
                    bytes: 12,
                    truncated: true,
                }],
                limit: SnapshotLimit::Bytes,
                access: None,
            }],
        }],
        boundaries: vec![TranscriptBoundary {
            armed: true,
            harness: Some("whelk_daemon".into()),
            host: Some("http://hub.local:41235".into()),
            workspace: Some("/w".into()),
            session_id: Some("s1".into()),
            seeded_from_transcript: true,
            after_message_count: 1,
        }],
        turn_error: Some(SessionError {
            code: ErrorCode::Server,
            message: "the turn failed".into(),
            underlying: Some("500".into()),
            message_id: None,
            retry_after: Some(5),
            message_key: Some(ErrorReason::Unknown),
            message_args: Some(BTreeMap::from([(
                "host".to_string(),
                "hub.local".to_string(),
            )])),
        }),
        pending_permission: Some(PermissionRequest {
            request_id: PermissionRequestId("p1".into()),
            tool_call_id: Some(ToolCallId("t1".into())),
            title: "Read a.txt".into(),
            detail: Some("outside the workspace".into()),
            options: vec![PermissionOption {
                id: PermissionOptionId("allow".into()),
                label: "Allow".into(),
                kind: PermissionOptionKind::Allow,
            }],
            kind: Some("read".into()),
            patterns: Some(vec!["*.txt".into()]),
            always_scope: Some(vec!["repo".into()]),
            working_directory: Some("/w".into()),
            agent: Some("claude".into()),
            reversibility: None,
            anchor: None,
        }),
        queued_prompts: vec![QueuedPrompt {
            id: QueueId("q1".into()),
            text: "later".into(),
            reason: QueueReason::FollowUp,
            not_before: Some(1_700_000_001),
            state: OutboxState::Failed,
        }],
        phase: SessionPhase::AwaitingApproval,
        councils: vec![CouncilView {
            council_id: "c1".into(),
            seats: vec![
                CouncilSeat {
                    server: "gpu-box".into(),
                    model: "qwen3-30b".into(),
                    exposure: Some("local".into()),
                },
                CouncilSeat {
                    server: "anthropic".into(),
                    model: "claude".into(),
                    exposure: Some("cloud".into()),
                },
            ],
            chairman: Some("gpu-box".into()),
            opinions: vec![CouncilColumn {
                server: "http://hub.local:41235".into(),
                message_id: MessageId("m1".into()),
            }],
            rankings: vec![CouncilRanking {
                ranker: "gpu-box".into(),
                ranked: vec!["anthropic".into(), "gpu-box".into()],
            }],
            synthesis: None,
            reviewed: true,
            done: true,
        }],
    }
}

fn log_that_folds_to_canonical() -> Vec<TimedEvent> {
    let at = |event: SessionEvent, ms: Option<i64>| TimedEvent {
        timestamp_ms: ms,
        event_json: serde_json::to_string(&event).expect("an event serializes"),
    };
    vec![
        at(
            SessionEvent::CouncilStart(CouncilStart {
                council_id: "c1".into(),
                seats: vec![
                    CouncilSeat {
                        server: "gpu-box".into(),
                        model: "qwen3-30b".into(),
                        exposure: Some("local".into()),
                    },
                    CouncilSeat {
                        server: "anthropic".into(),
                        model: "claude".into(),
                        exposure: Some("cloud".into()),
                    },
                ],
                review: true,
                chairman: Some("gpu-box".into()),
            }),
            None,
        ),
        at(
            SessionEvent::MessageStart(MessageStart {
                message_id: MessageId("m1".into()),
                role: Role::Assistant,
                model: Some("qwen3".into()),
                server: Some("http://hub.local:41235".into()),
                supersedes: Some(MessageId("m0".into())),
                access: None,
            }),
            Some(1_700_000_000_000),
        ),
        at(
            SessionEvent::MessageDelta(MessageDelta {
                message_id: MessageId("m1".into()),
                channel: Channel::Text,
                text: "an answer".into(),
                output_tokens: Some(42),
            }),
            Some(1_700_000_000_500),
        ),
        at(
            SessionEvent::MessageDelta(MessageDelta {
                message_id: MessageId("m1".into()),
                channel: Channel::Reasoning,
                text: "some thinking".into(),
                output_tokens: None,
            }),
            None,
        ),
        at(
            SessionEvent::ToolCallStart(ToolCallStart {
                tool_call_id: ToolCallId("t1".into()),
                message_id: MessageId("m1".into()),
                name: "read_file".into(),
                source: Some(ToolSource {
                    connector_id: "github".into(),
                    badged: true,
                    tier: None,
                }),
                access: None,
            }),
            None,
        ),
        at(
            SessionEvent::ToolCallUpdate(ToolCallUpdate {
                tool_call_id: ToolCallId("t1".into()),
                arguments_fragment: "{\"path\":\"a.txt\"}".into(),
            }),
            None,
        ),
        at(
            SessionEvent::ToolCallEnd(ToolCallEnd {
                tool_call_id: ToolCallId("t1".into()),
                status: ToolCallStatus::Completed,
                result: Some("the bytes".into()),
                parts: Some(vec![ToolResultPart::Text {
                    text: "a part".into(),
                }]),
                model_view: Some(ModelView {
                    fields: vec!["items.title".into()],
                    file: Some(".whelk/results/s1/t1.txt".into()),
                    redacted: vec![Redacted {
                        rule: "github-token".into(),
                        count: 1,
                    }],
                }),
            }),
            None,
        ),
        at(
            SessionEvent::MessageEnd(MessageEnd {
                message_id: MessageId("m1".into()),
                stop_reason: StopReason::Natural,
                usage: Some(TokenUsage {
                    prompt_tokens: Some(11),
                    completion_tokens: Some(22),
                    total_tokens: Some(33),
                }),
            }),
            Some(1_700_000_001_000),
        ),
        at(
            SessionEvent::Error(SessionError {
                code: ErrorCode::RateLimited,
                message: "a sentence a reader still renders".into(),
                underlying: Some("429".into()),
                message_id: Some(MessageId("m1".into())),
                retry_after: Some(30),
                message_key: Some(ErrorReason::RateLimited),
                message_args: Some(BTreeMap::from([("seconds".to_string(), "30".to_string())])),
            }),
            None,
        ),
        at(
            SessionEvent::ContextSnapshot(ContextSnapshot {
                message_id: MessageId("m1".into()),
                mention: "@src".into(),
                root: Some("/w".into()),
                text: "the injected text".into(),
                files: vec![SnapshotFile {
                    path: "a.txt".into(),
                    bytes: 12,
                    truncated: true,
                }],
                limit: SnapshotLimit::Bytes,
                access: None,
            }),
            None,
        ),
        at(
            SessionEvent::AgentBoundary(AgentBoundary {
                armed: true,
                harness: Some("whelk_daemon".into()),
                host: Some("http://hub.local:41235".into()),
                workspace: Some("/w".into()),
                session_id: Some("s1".into()),
                seeded_from_transcript: true,
            }),
            None,
        ),
        at(
            SessionEvent::Error(SessionError {
                code: ErrorCode::Server,
                message: "the turn failed".into(),
                underlying: Some("500".into()),
                message_id: None,
                retry_after: Some(5),
                message_key: Some(ErrorReason::Unknown),
                message_args: Some(BTreeMap::from([(
                    "host".to_string(),
                    "hub.local".to_string(),
                )])),
            }),
            None,
        ),
        at(
            SessionEvent::PromptQueued(PromptQueued {
                queue_id: QueueId("q1".into()),
                text: "later".into(),
                reason: QueueReason::FollowUp,
                not_before: Some(1_700_000_001),
            }),
            None,
        ),
        at(
            SessionEvent::PromptDequeued(PromptDequeued {
                queue_id: QueueId("q1".into()),
                outcome: QueueOutcome::Failed,
            }),
            None,
        ),
        at(
            SessionEvent::PermissionRequest(PermissionRequest {
                request_id: PermissionRequestId("p1".into()),
                tool_call_id: Some(ToolCallId("t1".into())),
                title: "Read a.txt".into(),
                detail: Some("outside the workspace".into()),
                options: vec![PermissionOption {
                    id: PermissionOptionId("allow".into()),
                    label: "Allow".into(),
                    kind: PermissionOptionKind::Allow,
                }],
                kind: Some("read".into()),
                patterns: Some(vec!["*.txt".into()]),
                always_scope: Some(vec!["repo".into()]),
                working_directory: Some("/w".into()),
                agent: Some("claude".into()),
                reversibility: None,
                anchor: None,
            }),
            None,
        ),
        at(
            SessionEvent::CouncilReview(CouncilReview {
                council_id: "c1".into(),
                rankings: vec![CouncilRanking {
                    ranker: "gpu-box".into(),
                    ranked: vec!["anthropic".into(), "gpu-box".into()],
                }],
            }),
            None,
        ),
        at(
            SessionEvent::CouncilEnd(CouncilEnd {
                council_id: "c1".into(),
            }),
            None,
        ),
    ]
}

#[test]
fn the_fixture_is_what_the_fold_produces() {
    let written = std::fs::read_to_string(FIXTURE)
        .unwrap_or_else(|error| panic!("read the fold-state fixture at {FIXTURE}: {error}"));
    let committed: serde_json::Value = serde_json::from_str(&written).expect("the fixture is JSON");
    let folded = fold_state(log_that_folds_to_canonical()).expect("the fold answers");
    let produced = serde_json::to_value(&folded).expect("the folded state serializes");
    assert_eq!(
        produced, committed,
        "the fold's output no longer matches the committed fixture. Regenerate it \
         and land the Swift and Kotlin halves in the same change: a field only \
         this side names is one the other two drop in silence."
    );
    let expected = serde_json::to_value(canonical()).expect("the canonical state serializes");
    assert_eq!(
        produced, expected,
        "canonical() is the expected value, and the fold no longer produces it"
    );
}

#[test]
fn the_fixture_leaves_no_field_at_its_default() {
    let value = serde_json::to_value(canonical()).expect("serializes");
    let state = value.as_object().expect("an object");
    for key in [
        "messages",
        "boundaries",
        "turn_error",
        "pending_permission",
        "queued_prompts",
        "phase",
    ] {
        assert!(state.contains_key(key), "the fixture omits {key}");
    }

    let message = state["messages"][0].as_object().expect("a message");
    for key in [
        "id",
        "role",
        "model",
        "server",
        "supersedes",
        "segments",
        "stop_reason",
        "usage",
        "error",
        "started_at_ms",
        "first_delta_at_ms",
        "ended_at_ms",
        "output_tokens",
        "mentions",
    ] {
        assert!(message.contains_key(key), "the message omits {key}");
    }

    let segments = state["messages"][0]["segments"]
        .as_array()
        .expect("segments");
    let found: BTreeSet<&str> = segments
        .iter()
        .map(|segment| {
            let object = segment.as_object().expect("a tagged segment");
            assert_eq!(object.len(), 1, "one variant per segment");
            object.keys().next().expect("the tag").as_str()
        })
        .collect();
    assert_eq!(
        found,
        SEGMENT_TAGS.iter().copied().collect::<BTreeSet<_>>(),
        "the fixture must carry one of every Segment variant. A client that \
         names all but one decodes that one into nothing and shows a turn with \
         a hole in it."
    );
}

const SEGMENT_TAGS: &[&str] = &["Text", "Reasoning", "ToolCall"];

fn segment_tag(segment: &Segment) -> &'static str {
    match segment {
        Segment::Text(_) => "Text",
        Segment::Reasoning(_) => "Reasoning",
        Segment::ToolCall(_) => "ToolCall",
    }
}

#[test]
fn every_segment_variant_has_a_tag_in_the_list() {
    let samples = [
        Segment::Text(String::new()),
        Segment::Reasoning(String::new()),
        Segment::ToolCall(ToolCallView {
            id: ToolCallId("t".into()),
            name: String::new(),
            arguments: String::new(),
            status: None,
            result: None,
            parts: Vec::new(),
            model_view: None,
            source: None,
            live_output: String::new(),
            children: Vec::new(),
            revision: 0,
        }),
    ];
    assert_eq!(
        samples.iter().map(segment_tag).collect::<BTreeSet<_>>(),
        SEGMENT_TAGS.iter().copied().collect::<BTreeSet<_>>(),
        "SEGMENT_TAGS and the variants have drifted"
    );
}

#[test]
fn the_fixture_round_trips_through_this_core() {
    let written = std::fs::read_to_string(FIXTURE).expect("read the fixture");
    let decoded: TranscriptState = serde_json::from_str(&written).expect("decode the fixture");
    let re_encoded = serde_json::to_value(&decoded).expect("re-encode");
    let committed: serde_json::Value = serde_json::from_str(&written).expect("the fixture is JSON");
    assert_eq!(
        re_encoded, committed,
        "decoding and re-encoding the fixture changed it"
    );
}
