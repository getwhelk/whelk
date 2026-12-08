use whelk_core::{
    tail_ends_on_refusal, tail_stopped_event_json, SessionTail, TailDecision, TailStopReason,
    REPLAY_FROM_START,
};

const DELTA: &str = r#"{"type":"message_delta","message_id":"m1","channel":"text","text":"Hello"}"#;
const MESSAGE_END: &str = r#"{"type":"message_end","message_id":"m1","stop_reason":"natural"}"#;
const DONE: &str = r#"{"type":"done"}"#;
const PERMISSION: &str = r#"{"type":"permission_request","request_id":"p1","tool_call_id":"t1","title":"Run rm -rf build?","options":[{"id":"allow","label":"Allow","kind":"allow"}]}"#;

fn tail() -> SessionTail {
    SessionTail::new(REPLAY_FROM_START, 0)
}

fn flushed(decision: &TailDecision) -> usize {
    match decision {
        TailDecision::Flush { events_json, .. } => events_json.len(),
        other => panic!("expected a flush, got {other:?}"),
    }
}

#[test]
fn a_settle_event_is_written_at_once() {
    for settle in [MESSAGE_END, DONE, PERMISSION] {
        let tail = tail();
        let decision = tail.received(settle.to_string(), Some(0), 0);
        assert_eq!(flushed(&decision), 1, "{settle} should flush on arrival");
    }
}

#[test]
fn an_ordinary_event_waits_for_the_timer() {
    let tail = tail();
    assert_eq!(
        tail.received(DELTA.to_string(), Some(0), 0),
        TailDecision::Idle
    );
    assert_eq!(tail.pending_count(), 1);

    assert_eq!(
        tail.received(DELTA.to_string(), Some(1), 31),
        TailDecision::Idle
    );
    assert_eq!(tail.pending_count(), 2);

    let decision = tail.received(DELTA.to_string(), Some(2), 32);
    assert_eq!(flushed(&decision), 3);
}

#[test]
fn progress_resets_the_reconnect_budget() {
    let tail = tail();
    for round in 0..20 {
        let at = round * 100;
        let decision = tail.received(DELTA.to_string(), Some(round as i64), at);
        if let TailDecision::Flush { .. } = decision {
            tail.write_succeeded(at);
        }
        match tail.transport_failed(at) {
            TailDecision::Reconnect { .. } => {}
            other => panic!("round {round}: a delivering tail must reconnect, got {other:?}"),
        }
    }
}

#[test]
fn a_server_that_stays_down_past_three_attempts_is_still_followed_from_the_cursor() {
    let tail = tail();
    tail.received(MESSAGE_END.to_string(), Some(9), 0);
    tail.write_succeeded(1);
    for attempt in 1..=8 {
        match tail.transport_failed(2) {
            TailDecision::Reconnect { since, .. } => assert_eq!(since, 9, "attempt {attempt}"),
            other => panic!("attempt {attempt} must reconnect, got {other:?}"),
        }
    }
    assert_eq!(tail.failures(), 8);
    let decision = tail.received(DONE.to_string(), Some(10), 3);
    assert!(matches!(
        decision,
        TailDecision::Flush {
            cursor: Some(10),
            ..
        }
    ));
    tail.write_succeeded(4);
    assert_eq!(tail.cursor(), 10);
    assert_eq!(tail.failures(), 0);
}

#[test]
fn only_an_answer_that_ends_the_session_ends_the_tail() {
    assert!(tail_ends_on_refusal(401, None));
    assert!(tail_ends_on_refusal(404, None));
    assert!(tail_ends_on_refusal(403, None));
    assert!(tail_ends_on_refusal(
        403,
        Some(r#"{"error":"No seat is free on this server."}"#.to_string())
    ));
    assert!(!tail_ends_on_refusal(
        403,
        Some(r#"{"error":"This workspace is not on your roster."}"#.to_string())
    ));
    for status in [408, 409, 429, 500, 502, 503, 504] {
        assert!(
            !tail_ends_on_refusal(status, None),
            "{status} is worth a retry"
        );
    }
}

#[test]
fn a_clean_stream_end_is_a_reconnect_not_an_ending() {
    let tail = tail();
    match tail.stream_ended(0) {
        TailDecision::Reconnect { since, .. } => assert_eq!(since, REPLAY_FROM_START),
        other => panic!("expected a reconnect, got {other:?}"),
    }
}

#[test]
fn the_cursor_advances_only_on_a_written_batch() {
    let tail = tail();
    tail.received(MESSAGE_END.to_string(), Some(7), 0);
    assert_eq!(
        tail.cursor(),
        REPLAY_FROM_START,
        "receiving seq 7 must not move the cursor: nothing is written yet"
    );

    tail.write_succeeded(1);
    assert_eq!(tail.cursor(), 7, "the write is what moves it");
}

#[test]
fn a_reconnect_resumes_from_what_was_written() {
    let tail = tail();
    tail.received(MESSAGE_END.to_string(), Some(4), 0);
    tail.write_succeeded(1);
    tail.received(DELTA.to_string(), Some(5), 2);
    tail.received(DELTA.to_string(), Some(6), 3);

    match tail.transport_failed(4) {
        TailDecision::Reconnect { since, .. } => {
            assert_eq!(since, 4, "resume from the written cursor, not from seq 6")
        }
        other => panic!("expected a reconnect, got {other:?}"),
    }
}

#[test]
fn a_transport_failure_drops_the_batch_and_a_write_failure_keeps_it() {
    let dropped = tail();
    dropped.received(DELTA.to_string(), Some(1), 0);
    dropped.received(DELTA.to_string(), Some(2), 0);
    assert_eq!(dropped.pending_count(), 2);
    dropped.transport_failed(0);
    assert_eq!(dropped.pending_count(), 0, "the hub will resend these");

    let refused = tail();
    refused.received(MESSAGE_END.to_string(), Some(1), 0);
    assert_eq!(refused.pending_count(), 1);
    refused.write_failed(0);
    assert_eq!(refused.pending_count(), 1, "dropping these loses them");
}

#[test]
fn writes_that_never_start_working_stop_the_tail() {
    let tail = tail();
    let mut last = TailDecision::Idle;
    for seq in 0..600 {
        if let TailDecision::Flush { .. } =
            tail.received(DELTA.to_string(), Some(seq), seq as u64 * 100)
        {
            last = tail.write_failed(seq as u64 * 100);
        }
        if matches!(last, TailDecision::Stop { .. }) {
            break;
        }
    }
    assert_eq!(
        last,
        TailDecision::Stop {
            reason: TailStopReason::WritesFailing
        }
    );
}

#[test]
fn a_frame_that_is_not_an_event_stops_the_tail_rather_than_being_guessed_at() {
    let tail = tail();
    assert_eq!(
        tail.received("{\"type\":".to_string(), Some(0), 0),
        TailDecision::Stop {
            reason: TailStopReason::UndecodableFrame
        }
    );
}

#[test]
fn a_stopped_tail_stays_stopped() {
    let tail = tail();
    tail.received("{\"type\":".to_string(), Some(0), 0);
    let stop = TailDecision::Stop {
        reason: TailStopReason::UndecodableFrame,
    };
    assert_eq!(tail.received(DELTA.to_string(), Some(0), 999), stop);
    assert_eq!(tail.stream_ended(999), stop);
    assert_eq!(tail.transport_failed(999), stop);
    assert_eq!(tail.write_succeeded(999), stop);
    assert_eq!(tail.write_failed(999), stop);
}

#[test]
fn a_recovering_store_clears_the_failure_count() {
    let tail = tail();
    tail.transport_failed(0);
    tail.transport_failed(0);
    tail.transport_failed(0);
    tail.received(MESSAGE_END.to_string(), Some(1), 0);
    tail.write_succeeded(1);
    for attempt in 1..=3 {
        match tail.transport_failed(2) {
            TailDecision::Reconnect { .. } => {}
            other => panic!("attempt {attempt} should reconnect after recovery, got {other:?}"),
        }
    }
}

#[test]
fn a_batch_with_no_seq_leaves_the_cursor_alone() {
    let tail = SessionTail::new(11, 0);
    tail.received(MESSAGE_END.to_string(), None, 0);
    tail.write_succeeded(1);
    assert_eq!(tail.cursor(), 11);
}

#[test]
fn the_flushed_events_round_trip_the_wire_format() {
    let tail = tail();
    let decision = tail.received(PERMISSION.to_string(), Some(0), 0);
    match decision {
        TailDecision::Flush {
            events_json,
            cursor,
        } => {
            assert_eq!(cursor, Some(0));
            let parsed: serde_json::Value = serde_json::from_str(&events_json[0]).unwrap();
            assert_eq!(parsed["type"], "permission_request");
            assert_eq!(parsed["request_id"], "p1");
        }
        other => panic!("expected a flush, got {other:?}"),
    }
}

#[test]
fn an_event_arriving_during_a_write_is_not_lost() {
    let tail = tail();

    let decision = tail.received(MESSAGE_END.to_string(), Some(1), 0);
    assert_eq!(flushed(&decision), 1);

    assert_eq!(
        tail.received(DELTA.to_string(), Some(2), 0),
        TailDecision::Idle
    );
    assert_eq!(
        tail.received(DELTA.to_string(), Some(3), 0),
        TailDecision::Idle
    );
    assert_eq!(tail.pending_count(), 3);

    tail.write_succeeded(1);
    assert_eq!(
        tail.pending_count(),
        2,
        "the two events that arrived mid-write must still be pending"
    );
    assert_eq!(
        tail.cursor(),
        1,
        "the cursor covers what was written, not what was received"
    );

    let decision = tail.received(DONE.to_string(), Some(4), 2);
    assert_eq!(flushed(&decision), 3, "the two survivors plus the new one");
    tail.write_succeeded(3);
    assert_eq!(tail.cursor(), 4);
    assert_eq!(tail.pending_count(), 0);
}

#[test]
fn a_refused_write_re_hands_the_whole_batch() {
    let tail = tail();
    let decision = tail.received(MESSAGE_END.to_string(), Some(1), 0);
    assert_eq!(flushed(&decision), 1);
    tail.write_failed(0);
    tail.received(DELTA.to_string(), Some(2), 0);
    let decision = tail.received(DONE.to_string(), Some(3), 1);
    assert_eq!(flushed(&decision), 3);
    tail.write_succeeded(2);
    assert_eq!(tail.cursor(), 3);
    assert_eq!(tail.pending_count(), 0);
}

#[test]
fn the_raw_frame_keeps_a_field_a_narrower_client_would_drop() {
    let raw =
        r#"{"type":"agent_telemetry","message_id":"m1","provenance":"server-side","note":"keep"}"#;

    #[derive(serde::Deserialize, serde::Serialize)]
    struct NarrowClientEvent {
        #[serde(rename = "type")]
        type_tag: String,
        message_id: String,
    }

    let narrow: NarrowClientEvent = serde_json::from_str(raw).unwrap();
    let reencoded = serde_json::to_string(&narrow).unwrap();
    let buggy = tail();
    match buggy.received(reencoded, Some(0), 100) {
        TailDecision::Flush { events_json, .. } => assert!(
            !events_json[0].contains("provenance"),
            "decoding a frame into a narrower client type and re-encoding drops the field: {}",
            events_json[0]
        ),
        other => panic!("expected a flush, got {other:?}"),
    }

    let fixed = tail();
    match fixed.received(raw.to_string(), Some(0), 100) {
        TailDecision::Flush { events_json, .. } => {
            let parsed: serde_json::Value = serde_json::from_str(&events_json[0]).unwrap();
            assert_eq!(
                parsed["provenance"], "server-side",
                "handing the tail the raw wire frame keeps a field the client type never models, \
                 so the record is faithful to the wire"
            );
            assert_eq!(parsed["note"], "keep");
        }
        other => panic!("expected a flush, got {other:?}"),
    }
}

#[test]
fn every_stop_reason_records_a_person_facing_event_that_offers_reattach() {
    for reason in [
        TailStopReason::HubUnreachable,
        TailStopReason::WritesFailing,
        TailStopReason::UndecodableFrame,
    ] {
        let json = tail_stopped_event_json(reason);
        let value: serde_json::Value =
            serde_json::from_str(&json).expect("the stop record is a wire event");
        assert_eq!(
            value["type"], "error",
            "{reason:?}: a stopped tail leaves an error the person reads, not a silent return"
        );
        assert_eq!(
            value["message_key"], "armed_tail_stopped",
            "{reason:?}: the record is keyed so every client renders localized copy"
        );
        assert_eq!(
            value["message_args"]["reason"],
            reason.wire(),
            "{reason:?}: the record says which of the three typed reasons stopped the tail"
        );
        let event: whelk_core::event::SessionEvent =
            serde_json::from_str(&json).expect("the stop record decodes into the shared model");
        let whelk_core::event::SessionEvent::Error(error) = event else {
            panic!("{reason:?}: expected an error event");
        };
        assert_eq!(error.display_message(), reason.sentence());
    }

    let sentences: Vec<&str> = [
        TailStopReason::HubUnreachable,
        TailStopReason::WritesFailing,
        TailStopReason::UndecodableFrame,
    ]
    .into_iter()
    .map(TailStopReason::sentence)
    .collect();
    assert!(
        sentences[0].contains("Open it again"),
        "the unreachable stop offers to reconnect: {}",
        sentences[0]
    );
    assert_eq!(
        sentences
            .iter()
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        3,
        "each of the three reasons reads differently, so the person learns which one stopped it"
    );
}

#[test]
fn a_tail_backs_off_to_a_ceiling_and_never_stops() {
    let tail = tail();
    let delays: Vec<u64> = (0..12)
        .map(|_| match tail.transport_failed(0) {
            TailDecision::Reconnect { after_millis, .. } => after_millis,
            other => panic!("a tail never stops on an unreachable server: {other:?}"),
        })
        .collect();
    assert_eq!(&delays[..4], &[300, 600, 1_200, 2_400]);
    assert!(delays.windows(2).all(|pair| pair[0] <= pair[1]));
    assert_eq!(
        *delays.last().expect("twelve"),
        whelk_core::session_tail::MAX_RECONNECT_DELAY_MILLIS
    );
    assert_eq!(tail.failures(), 12);
}

#[test]
fn an_event_after_failures_resets_the_backoff() {
    let tail = tail();
    for _ in 0..5 {
        let _ = tail.stream_ended(0);
    }
    let _ = tail.received(r#"{"type":"done"}"#.to_string(), Some(1), 0);
    assert_eq!(tail.failures(), 0);
    assert!(matches!(
        tail.transport_failed(0),
        TailDecision::Reconnect {
            after_millis: 300,
            ..
        }
    ));
}
