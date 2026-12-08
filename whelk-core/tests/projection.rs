use whelk_core::*;

fn m(id: &str) -> MessageId {
    id.into()
}

fn start(id: &str, role: Role) -> SessionEvent {
    SessionEvent::MessageStart(MessageStart {
        message_id: m(id),
        role,
        model: None,
        server: None,
        supersedes: None,
        access: None,
    })
}

fn start_superseding(id: &str, role: Role, old: &str) -> SessionEvent {
    SessionEvent::MessageStart(MessageStart {
        message_id: m(id),
        role,
        model: None,
        server: None,
        supersedes: Some(m(old)),
        access: None,
    })
}

fn delta(id: &str, channel: Channel, text: &str) -> SessionEvent {
    SessionEvent::MessageDelta(MessageDelta {
        message_id: m(id),
        channel,
        text: text.into(),
        output_tokens: None,
    })
}

fn end(id: &str, reason: StopReason) -> SessionEvent {
    SessionEvent::MessageEnd(MessageEnd {
        message_id: m(id),
        stop_reason: reason,
        usage: None,
    })
}

fn permission(id: &str, tool_call_id: Option<&str>) -> SessionEvent {
    SessionEvent::PermissionRequest(PermissionRequest {
        request_id: id.into(),
        tool_call_id: tool_call_id.map(Into::into),
        title: "Allow bash?".into(),
        detail: Some("uname -a".into()),
        options: vec![
            PermissionOption {
                id: "once".into(),
                label: "Allow once".into(),
                kind: PermissionOptionKind::Allow,
            },
            PermissionOption {
                id: "always".into(),
                label: "Always allow".into(),
                kind: PermissionOptionKind::AllowAlways,
            },
            PermissionOption {
                id: "reject".into(),
                label: "Don't allow".into(),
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
    })
}

#[test]
fn text_deltas_coalesce_into_one_segment() {
    let state = reduce(&[
        start("m1", Role::Assistant),
        delta("m1", Channel::Text, "a"),
        delta("m1", Channel::Text, "b"),
        delta("m1", Channel::Text, "c"),
    ]);
    assert_eq!(
        state.messages[0].segments,
        vec![Segment::Text("abc".into())]
    );
}

#[test]
fn reasoning_then_text_produces_ordered_separate_segments() {
    let state = reduce(&[
        start("m1", Role::Assistant),
        delta("m1", Channel::Reasoning, "hmm "),
        delta("m1", Channel::Reasoning, "ok"),
        delta("m1", Channel::Text, "Hi"),
    ]);
    assert_eq!(
        state.messages[0].segments,
        vec![
            Segment::Reasoning("hmm ok".into()),
            Segment::Text("Hi".into())
        ]
    );
    assert_eq!(state.messages[0].reasoning_text(), "hmm ok");
    assert_eq!(state.messages[0].text(), "Hi");
}

#[test]
fn tool_call_lifecycle_args_accumulate_status_lands() {
    let state = reduce(&[
        start("m1", Role::Assistant),
        SessionEvent::ToolCallStart(ToolCallStart {
            tool_call_id: "t1".into(),
            message_id: m("m1"),
            name: "get_tide".into(),
            source: None,
            access: None,
        }),
        SessionEvent::ToolCallUpdate(ToolCallUpdate {
            tool_call_id: "t1".into(),
            arguments_fragment: "{\"a\":".into(),
        }),
        SessionEvent::ToolCallUpdate(ToolCallUpdate {
            tool_call_id: "t1".into(),
            arguments_fragment: "1}".into(),
        }),
        SessionEvent::ToolCallEnd(ToolCallEnd {
            tool_call_id: "t1".into(),
            status: ToolCallStatus::Completed,
            result: None,
            parts: None,
            model_view: None,
        }),
    ]);
    match &state.messages[0].segments[0] {
        Segment::ToolCall(view) => {
            assert_eq!(view.name, "get_tide");
            assert_eq!(view.arguments, "{\"a\":1}");
            assert_eq!(view.status, Some(ToolCallStatus::Completed));
            assert_eq!(
                view.source, None,
                "a local tool call has no connector source"
            );
        }
        other => panic!("expected toolCall segment, got {other:?}"),
    }
}

#[test]
fn connector_tool_call_carries_source_into_the_view() {
    let state = reduce(&[
        start("m1", Role::Assistant),
        SessionEvent::ToolCallStart(ToolCallStart {
            tool_call_id: "t1".into(),
            message_id: m("m1"),
            name: "github.list_prs".into(),
            source: Some(ToolSource {
                connector_id: "github".into(),
                badged: true,
                tier: None,
            }),
            access: None,
        }),
    ]);
    match &state.messages[0].segments[0] {
        Segment::ToolCall(view) => {
            assert_eq!(
                view.source,
                Some(ToolSource {
                    connector_id: "github".into(),
                    badged: true,
                    tier: None,
                })
            );
        }
        other => panic!("expected toolCall segment, got {other:?}"),
    }
}

#[test]
fn streaming_flags_on_at_assistant_start_off_at_done() {
    let mut events = vec![
        start("m1", Role::Assistant),
        delta("m1", Channel::Text, "…"),
    ];
    let mid = reduce(&events);
    assert!(mid.is_streaming());
    assert!(mid.messages[0].is_streaming());

    events.push(end("m1", StopReason::Natural));
    events.push(SessionEvent::Done);
    let after = reduce(&events);
    assert!(!after.is_streaming());
    assert!(!after.messages[0].is_streaming());
}

#[test]
fn errors_attach_to_their_message_pre_start_errors_are_turn_errors() {
    let attached = reduce(&[
        start("m1", Role::Assistant),
        delta("m1", Channel::Text, "partial"),
        SessionEvent::Error(SessionError {
            code: ErrorCode::Network,
            message: "dropped".into(),
            underlying: None,
            message_id: Some(m("m1")),
            retry_after: None,
            message_key: None,
            message_args: None,
        }),
        end("m1", StopReason::Error),
        SessionEvent::Done,
    ]);
    assert_eq!(
        attached.messages[0].error.as_ref().map(|e| e.code),
        Some(ErrorCode::Network)
    );
    assert_eq!(attached.messages[0].text(), "partial");
    assert_eq!(attached.turn_error, None);

    let pre_start = reduce(&[
        SessionEvent::Error(SessionError {
            code: ErrorCode::Network,
            message: "unreachable".into(),
            underlying: None,
            message_id: None,
            retry_after: None,
            message_key: None,
            message_args: None,
        }),
        SessionEvent::Done,
    ]);
    assert_eq!(
        pre_start.turn_error.as_ref().map(|e| e.message.as_str()),
        Some("unreachable")
    );
    assert!(pre_start.messages.is_empty());
}

#[test]
fn supersedes_hides_the_replaced_message() {
    let state = reduce(&[
        start("m1", Role::Assistant),
        delta("m1", Channel::Text, "first try"),
        end("m1", StopReason::Natural),
        SessionEvent::Done,
        start_superseding("m2", Role::Assistant, "m1"),
        delta("m2", Channel::Text, "second try"),
        end("m2", StopReason::Natural),
        SessionEvent::Done,
    ]);
    assert_eq!(
        state
            .messages
            .iter()
            .map(|m| m.id.clone())
            .collect::<Vec<_>>(),
        vec![m("m2")]
    );
    assert_eq!(state.messages[0].text(), "second try");
}

#[test]
fn an_arm_boundary_folds_to_an_ordered_divider() {
    let state = reduce(&[
        start("m1", Role::User),
        end("m1", StopReason::Natural),
        SessionEvent::AgentBoundary(AgentBoundary {
            armed: true,
            harness: Some("opencode".into()),
            host: Some("http://gpu-box:41234".into()),
            workspace: Some("~/whelk".into()),
            session_id: Some("sess_1".into()),
            seeded_from_transcript: true,
        }),
        start("m2", Role::Assistant),
        end("m2", StopReason::Natural),
    ]);
    assert_eq!(state.boundaries.len(), 1);
    let boundary = &state.boundaries[0];
    assert!(boundary.armed);
    assert_eq!(boundary.harness.as_deref(), Some("opencode"));
    assert_eq!(boundary.workspace.as_deref(), Some("~/whelk"));
    assert_eq!(boundary.session_id.as_deref(), Some("sess_1"));
    assert!(boundary.seeded_from_transcript);
    assert_eq!(boundary.after_message_count, 1);
}

#[test]
fn a_boundary_position_shifts_when_an_earlier_message_is_superseded() {
    let state = reduce(&[
        start("m1", Role::User),
        start_superseding("m2", Role::User, "m1"),
        SessionEvent::AgentBoundary(AgentBoundary {
            armed: false,
            harness: None,
            host: None,
            workspace: None,
            session_id: None,
            seeded_from_transcript: false,
        }),
    ]);
    assert_eq!(
        state
            .messages
            .iter()
            .map(|m| m.id.clone())
            .collect::<Vec<_>>(),
        vec![m("m2")]
    );
    assert_eq!(state.boundaries[0].after_message_count, 1);
}

#[test]
fn a_new_turn_clears_the_previous_turn_error() {
    let state = reduce(&[
        SessionEvent::Error(SessionError {
            code: ErrorCode::Network,
            message: "unreachable".into(),
            underlying: None,
            message_id: None,
            retry_after: None,
            message_key: None,
            message_args: None,
        }),
        SessionEvent::Done,
        start("m2", Role::Assistant),
    ]);
    assert_eq!(state.turn_error, None);
    assert!(state.is_streaming());
}

#[test]
fn unrecognized_events_are_inert() {
    let state = reduce(&[SessionEvent::Unrecognized(UnrecognizedEvent::tagged(
        "from_the_future",
    ))]);
    assert_eq!(state, TranscriptState::default());
}

#[test]
fn total_usage_sums_across_messages() {
    let state = reduce(&[
        start("m1", Role::Assistant),
        SessionEvent::MessageEnd(MessageEnd {
            message_id: m("m1"),
            stop_reason: StopReason::Natural,
            usage: Some(TokenUsage {
                prompt_tokens: Some(10),
                completion_tokens: Some(20),
                total_tokens: Some(30),
            }),
        }),
        start("m2", Role::Assistant),
        SessionEvent::MessageEnd(MessageEnd {
            message_id: m("m2"),
            stop_reason: StopReason::Natural,
            usage: Some(TokenUsage {
                prompt_tokens: Some(5),
                completion_tokens: Some(7),
                total_tokens: Some(12),
            }),
        }),
    ]);
    let total = state.total_usage();
    assert_eq!(total.prompt_tokens, Some(15));
    assert_eq!(total.completion_tokens, Some(27));
    assert_eq!(total.total_tokens, Some(42));
}

#[test]
fn a_permission_request_surfaces_as_pending_state() {
    let state = reduce(&[
        start("m1", Role::Assistant),
        permission("per_1", Some("c1")),
    ]);
    assert_eq!(
        state
            .pending_permission
            .as_ref()
            .map(|p| p.request_id.clone()),
        Some("per_1".into())
    );
    assert_eq!(
        state.pending_permission.as_ref().map(|p| p.options.len()),
        Some(3)
    );
}

#[test]
fn the_pending_permission_clears_when_its_tool_call_ends() {
    let state = reduce(&[
        start("m1", Role::Assistant),
        SessionEvent::ToolCallStart(ToolCallStart {
            tool_call_id: "c1".into(),
            message_id: m("m1"),
            name: "bash".into(),
            source: None,
            access: None,
        }),
        permission("per_1", Some("c1")),
        SessionEvent::ToolCallEnd(ToolCallEnd {
            tool_call_id: "c1".into(),
            status: ToolCallStatus::Completed,
            result: None,
            parts: None,
            model_view: None,
        }),
    ]);
    assert_eq!(state.pending_permission, None);
}

#[test]
fn a_non_tool_bound_permission_clears_when_the_turn_resumes_streaming() {
    let state = reduce(&[
        start("m1", Role::Assistant),
        permission("per_1", None),
        delta("m1", Channel::Text, "resumed"),
    ]);
    assert_eq!(state.pending_permission, None);
}

#[test]
fn a_steer_while_the_ask_is_parked_does_not_dismiss_the_banner() {
    let state = reduce(&[
        start("m1", Role::Assistant),
        permission("per_1", Some("c1")),
        start("u1", Role::User),
        delta("u1", Channel::Text, "also check the tides"),
        end("u1", StopReason::Natural),
    ]);
    assert!(state.pending_permission.is_some());
}

#[test]
fn the_pending_permission_clears_when_the_turn_ends() {
    let state = reduce(&[
        start("m1", Role::Assistant),
        permission("per_1", Some("c1")),
        SessionEvent::Done,
    ]);
    assert_eq!(state.pending_permission, None);
}

fn untimed(lines: Vec<String>) -> Vec<TimedEvent> {
    lines
        .into_iter()
        .map(|event_json| TimedEvent {
            timestamp_ms: None,
            event_json,
        })
        .collect()
}

#[test]
fn fold_event_log_matches_reduce_then_fails_all_or_nothing() {
    let events = vec![
        start("m1", Role::Assistant),
        delta("m1", Channel::Reasoning, "hmm "),
        delta("m1", Channel::Text, "Hello"),
        end("m1", StopReason::Natural),
        SessionEvent::Done,
    ];
    let json_lines: Vec<String> = events
        .iter()
        .map(|e| serde_json::to_string(e).unwrap())
        .collect();

    let bridged: TranscriptState =
        serde_json::from_str(&fold_event_log(untimed(json_lines.clone()))).expect("valid JSON");
    assert_eq!(
        bridged,
        reduce(&events),
        "FFI bridge diverged from reduce()"
    );
    assert_eq!(bridged.messages[0].text(), "Hello");
    assert_eq!(bridged.messages[0].reasoning_text(), "hmm ");
    assert!(!bridged.is_streaming());

    let mut with_junk = json_lines;
    with_junk.insert(2, "{ not json".to_string());
    assert_eq!(
        fold_event_log(untimed(with_junk)),
        "",
        "a row that is not JSON refuses the whole fold, distinguishably from an empty log"
    );
}

#[test]
fn a_withdrawn_permission_stops_being_pending() {
    use whelk_core::event::{PermissionResolution, PermissionResolved};

    let request = PermissionRequest {
        request_id: PermissionRequestId("p1".into()),
        tool_call_id: None,
        title: "Run?".into(),
        detail: None,
        options: vec![],
        kind: None,
        patterns: None,
        always_scope: None,
        working_directory: None,
        agent: None,
        reversibility: None,
        anchor: None,
    };
    let state = reduce(&[
        SessionEvent::PermissionRequest(request),
        SessionEvent::PermissionResolved(PermissionResolved {
            request_id: PermissionRequestId("p1".into()),
            resolution: PermissionResolution::Withdrawn,
        }),
    ]);
    assert!(state.pending_permission.is_none());
}

#[test]
fn a_stale_resolution_leaves_a_newer_ask_alone() {
    use whelk_core::event::{PermissionResolution, PermissionResolved};

    let ask = |id: &str| PermissionRequest {
        request_id: PermissionRequestId(id.into()),
        tool_call_id: None,
        title: "Run?".into(),
        detail: None,
        options: vec![],
        kind: None,
        patterns: None,
        always_scope: None,
        working_directory: None,
        agent: None,
        reversibility: None,
        anchor: None,
    };
    let state = reduce(&[
        SessionEvent::PermissionRequest(ask("old")),
        SessionEvent::PermissionRequest(ask("new")),
        SessionEvent::PermissionResolved(PermissionResolved {
            request_id: PermissionRequestId("old".into()),
            resolution: PermissionResolution::Withdrawn,
        }),
    ]);
    assert_eq!(
        state.pending_permission.map(|p| p.request_id.0),
        Some("new".to_string())
    );
}

fn accepted(model: Option<&str>) -> SessionEvent {
    SessionEvent::TurnAccepted(TurnAccepted {
        model: model.map(str::to_string),
    })
}

#[test]
fn a_turn_state_covers_accept_through_done() {
    assert_eq!(reduce(&[]).phase, SessionPhase::Idle);
    assert!(!reduce(&[]).phase.is_running());

    let state = reduce(&[accepted(Some("qwen3-30b"))]);
    assert_eq!(
        state.phase,
        SessionPhase::Accepted {
            model: Some("qwen3-30b".into())
        }
    );
    assert!(state.phase.is_running());
    assert!(!state.is_streaming());

    let state = reduce(&[accepted(Some("qwen3-30b")), start("m1", Role::Assistant)]);
    assert_eq!(state.phase, SessionPhase::Streaming);
    assert!(state.is_streaming());

    let state = reduce(&[
        accepted(Some("qwen3-30b")),
        start("m1", Role::Assistant),
        SessionEvent::Done,
    ]);
    assert_eq!(state.phase, SessionPhase::Idle);
    assert!(!state.phase.is_running());
}

#[test]
fn a_pending_question_parks_the_turn() {
    let ask = SessionEvent::PermissionRequest(PermissionRequest {
        request_id: "p1".into(),
        tool_call_id: None,
        title: "Run it?".into(),
        detail: None,
        options: vec![],
        kind: None,
        patterns: None,
        always_scope: None,
        working_directory: None,
        agent: None,
        reversibility: None,
        anchor: None,
    });
    let state = reduce(&[
        accepted(Some("m")),
        start("m1", Role::Assistant),
        ask.clone(),
    ]);
    assert_eq!(state.phase, SessionPhase::AwaitingApproval);
    assert!(state.phase.is_running(), "a parked turn has not ended");

    let ended = reduce(&[
        accepted(Some("m")),
        start("m1", Role::Assistant),
        ask,
        SessionEvent::Done,
    ]);
    assert_eq!(ended.phase, SessionPhase::Idle);
}

#[test]
fn an_acceptance_during_a_stream_is_ignored() {
    let state = reduce(&[
        accepted(Some("a")),
        start("m1", Role::Assistant),
        accepted(Some("b")),
    ]);
    assert_eq!(state.phase, SessionPhase::Streaming);
}

#[test]
fn an_acceptance_without_a_model_is_still_accepted() {
    assert_eq!(
        reduce(&[accepted(None)]).phase,
        SessionPhase::Accepted { model: None }
    );
}

fn splice(held: &mut TranscriptState, patch: FoldPatch) -> String {
    let tail: TranscriptState = serde_json::from_str(&patch.state_json).expect("valid JSON");
    TranscriptPatch {
        keep_messages: patch.keep_messages as usize,
        append: patch
            .append_json
            .map(|json| serde_json::from_str(&json).expect("valid append JSON")),
        state: tail,
    }
    .apply_to(held);
    serde_json::to_string(held).expect("encodes")
}

#[test]
fn folding_in_batches_equals_folding_the_whole_log() {
    let log = sample_log();

    for split in 0..=log.len() {
        let folder = TranscriptFolder::new();
        let mut held = TranscriptState::default();
        let first: Vec<String> = log[..split].to_vec();
        let rest: Vec<String> = log[split..].to_vec();
        splice(&mut held, folder.apply(untimed(first)).expect("readable"));
        let incremental = splice(&mut held, folder.apply(untimed(rest)).expect("readable"));
        let whole = fold_event_log(untimed(log.clone()));
        assert_eq!(
            incremental, whole,
            "batching at {split} produced a different transcript"
        );
    }
}

#[test]
fn folding_one_event_at_a_time_equals_folding_the_whole_log() {
    let log = sample_log();
    let folder = TranscriptFolder::new();
    let mut held = TranscriptState::default();
    let mut last = String::new();
    for line in &log {
        last = splice(
            &mut held,
            folder.apply(untimed(vec![line.clone()])).expect("readable"),
        );
    }
    assert_eq!(last, fold_event_log(untimed(log)));
}

#[test]
fn an_unreadable_batch_changes_nothing() {
    let log = sample_log();
    let folder = TranscriptFolder::new();
    let mut held = TranscriptState::default();
    let good = splice(
        &mut held,
        folder.apply(untimed(log.clone())).expect("readable"),
    );

    assert_eq!(folder.apply(untimed(vec!["{not json".to_string()])), None);
    assert_eq!(
        splice(&mut held, folder.apply(Vec::new()).expect("readable")),
        good
    );
}

fn sample_log() -> Vec<String> {
    [
        r#"{"type":"agent_boundary","armed":true,"harness":"whelk_daemon","host":"h","workspace":"/w","session_id":"s1","seeded_from_transcript":false}"#,
        r#"{"type":"message_start","message_id":"u1","role":"user"}"#,
        r#"{"type":"message_delta","message_id":"u1","channel":"text","text":"do a thing"}"#,
        r#"{"type":"message_end","message_id":"u1","stop_reason":"natural"}"#,
        r#"{"type":"message_start","message_id":"a1","role":"assistant","model":"m"}"#,
        r#"{"type":"message_delta","message_id":"a1","channel":"text","text":"one "}"#,
        r#"{"type":"message_delta","message_id":"a1","channel":"text","text":"moment"}"#,
        r#"{"type":"tool_call_start","message_id":"a1","tool_call_id":"t1","name":"bash","arguments":"{}"}"#,
        r#"{"type":"permission_request","request_id":"p1","tool_call_id":"t1","title":"Run it?","options":[{"id":"allow","label":"Allow","kind":"allow"}]}"#,
        r#"{"type":"permission_resolved","request_id":"p1","resolution":"answered_elsewhere"}"#,
        r#"{"type":"tool_call_end","message_id":"a1","tool_call_id":"t1","status":"completed","output":"done"}"#,
        r#"{"type":"message_end","message_id":"a1","stop_reason":"natural"}"#,
        r#"{"type":"done"}"#,
        r#"{"type":"message_start","message_id":"a2","role":"assistant","model":"m","supersedes":"a1"}"#,
        r#"{"type":"message_delta","message_id":"a2","channel":"text","text":"second try"}"#,
        r#"{"type":"message_end","message_id":"a2","stop_reason":"natural"}"#,
        r#"{"type":"done"}"#,
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

fn timed(at: i64, event: &SessionEvent) -> TimedEvent {
    TimedEvent {
        timestamp_ms: Some(at),
        event_json: serde_json::to_string(event).unwrap(),
    }
}

#[test]
fn a_message_carries_the_time_of_its_first_event() {
    let events = [
        start("m1", Role::Assistant),
        delta("m1", Channel::Text, "Hello"),
        end("m1", StopReason::Natural),
    ];
    let log = vec![
        timed(1_700_000_000_000, &events[0]),
        timed(1_700_000_030_000, &events[1]),
        timed(1_700_000_120_000, &events[2]),
    ];

    let state: TranscriptState = serde_json::from_str(&fold_event_log(log)).expect("valid JSON");
    assert_eq!(state.messages[0].started_at_ms, Some(1_700_000_000_000));
}

#[test]
fn every_message_keeps_its_own_time() {
    let events = [
        start("u1", Role::User),
        end("u1", StopReason::Natural),
        start("a1", Role::Assistant),
        end("a1", StopReason::Natural),
    ];
    let log = vec![
        timed(1_000, &events[0]),
        timed(1_100, &events[1]),
        timed(2_000, &events[2]),
        timed(2_500, &events[3]),
    ];

    let state: TranscriptState = serde_json::from_str(&fold_event_log(log)).expect("valid JSON");
    assert_eq!(state.messages[0].started_at_ms, Some(1_000));
    assert_eq!(state.messages[1].started_at_ms, Some(2_000));
}

#[test]
fn a_fold_with_no_times_reports_none() {
    let state = reduce(&[start("m1", Role::Assistant), end("m1", StopReason::Natural)]);
    assert_eq!(state.messages[0].started_at_ms, None);

    let bridged: TranscriptState =
        serde_json::from_str(&fold_event_log(untimed(vec![serde_json::to_string(
            &start("m1", Role::Assistant),
        )
        .unwrap()])))
        .expect("valid JSON");
    assert_eq!(bridged.messages[0].started_at_ms, None);
}

#[test]
fn a_time_survives_folding_one_event_at_a_time() {
    let events = [
        start("m1", Role::Assistant),
        delta("m1", Channel::Text, "Hello"),
        end("m1", StopReason::Natural),
    ];
    let log = vec![
        timed(1_700_000_000_000, &events[0]),
        timed(1_700_000_030_000, &events[1]),
        timed(1_700_000_120_000, &events[2]),
    ];

    let folder = TranscriptFolder::new();
    let mut held = TranscriptState::default();
    let mut last = String::new();
    for row in &log {
        last = splice(
            &mut held,
            folder.apply(vec![row.clone()]).expect("readable"),
        );
    }
    let incremental: TranscriptState = serde_json::from_str(&last).expect("valid JSON");
    let whole: TranscriptState = serde_json::from_str(&fold_event_log(log)).expect("valid JSON");

    assert_eq!(
        incremental.messages[0].started_at_ms,
        Some(1_700_000_000_000)
    );
    assert_eq!(incremental, whole);
}

#[test]
fn a_message_with_no_start_event_has_no_time() {
    let events = [delta("m1", Channel::Text, "Hello"), SessionEvent::Done];
    let log = vec![timed(5_000, &events[0]), timed(6_000, &events[1])];

    let state: TranscriptState = serde_json::from_str(&fold_event_log(log)).expect("valid JSON");
    assert!(
        state.messages.is_empty(),
        "a delta for an unknown message must not invent one"
    );
}

#[test]
fn a_streamed_turn_records_its_first_delta_its_end_and_its_live_tokens() {
    let delta_tokens = |id: &str, text: &str, tokens: Option<u32>| {
        SessionEvent::MessageDelta(MessageDelta {
            message_id: m(id),
            channel: Channel::Text,
            text: text.into(),
            output_tokens: tokens,
        })
    };
    let events = [
        start("a1", Role::Assistant),
        delta_tokens("a1", "Hel", Some(3)),
        delta_tokens("a1", "lo", Some(7)),
        end("a1", StopReason::Natural),
    ];
    let log = vec![
        timed(1_000, &events[0]),
        timed(1_200, &events[1]),
        timed(1_400, &events[2]),
        timed(1_700, &events[3]),
    ];

    let state: TranscriptState = serde_json::from_str(&fold_event_log(log)).expect("valid JSON");
    let message = &state.messages[0];
    assert_eq!(message.started_at_ms, Some(1_000));
    assert_eq!(
        message.first_delta_at_ms,
        Some(1_200),
        "the first delta sets the time to first token, and a later delta does not move it"
    );
    assert_eq!(message.ended_at_ms, Some(1_700));
    assert_eq!(
        message.output_tokens,
        Some(7),
        "the latest cumulative output-token count wins for the live reading"
    );
}

#[test]
fn a_turn_before_its_first_token_has_a_start_but_no_first_delta() {
    let events = [start("a1", Role::Assistant)];
    let log = vec![timed(1_000, &events[0])];
    let state: TranscriptState = serde_json::from_str(&fold_event_log(log)).expect("valid JSON");
    let message = &state.messages[0];
    assert_eq!(message.started_at_ms, Some(1_000));
    assert_eq!(
        message.first_delta_at_ms, None,
        "before the first token there is only a processing state, timed from the start"
    );
    assert_eq!(message.ended_at_ms, None);
    assert!(message.is_streaming());
}
