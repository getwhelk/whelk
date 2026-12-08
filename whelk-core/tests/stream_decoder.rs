use whelk_core::{ChatStreamDecoder, SseParser};

const CHUNKS: &[&str] = &[
    r#"{"model":"m","choices":[{"index":0,"delta":{"role":"assistant","content":"Sh"},"finish_reason":null}]}"#,
    r#"{"model":"m","choices":[{"index":0,"delta":{"content":"ells"},"finish_reason":null}]}"#,
    r#"{"model":"m","choices":[{"index":0,"delta":{},"finish_reason":"stop"}]}"#,
    r#"{"model":"m","choices":[],"usage":{"prompt_tokens":9,"completion_tokens":2,"total_tokens":11}}"#,
    "[DONE]",
];

fn wire() -> Vec<u8> {
    let mut s = String::new();
    for c in CHUNKS {
        s.push_str("data: ");
        s.push_str(c);
        s.push_str("\n\n");
    }
    s.into_bytes()
}

fn decode(batch: usize) -> Vec<String> {
    let decoder = ChatStreamDecoder::new("asst-1".into(), "requested".into());
    let bytes = wire();
    let mut out = Vec::new();
    if batch == 0 {
        out.extend(decoder.push(bytes));
    } else {
        for chunk in bytes.chunks(batch) {
            out.extend(decoder.push(chunk.to_vec()));
        }
    }
    out.extend(decoder.finish_input());
    out.extend(decoder.finish("completed".into()));
    out
}

#[test]
fn chunking_is_invariant() {
    let whole = decode(0);
    assert!(whole.len() >= 4, "expected start + deltas + end + done");
    assert!(
        whole.iter().all(|line| !line.is_empty()),
        "every event encodes"
    );

    for batch in [1, 2, 3, 7, 13, 64] {
        assert_eq!(decode(batch), whole, "batch size {batch} diverged");
    }
}

#[test]
fn accessors_track_the_stream() {
    let decoder = ChatStreamDecoder::new("asst-1".into(), "requested".into());
    assert_eq!(decoder.decoded_chunks(), 0);
    assert!(decoder.error_message_id().is_none());

    let _ = decoder.push(wire());
    let _ = decoder.finish_input();
    assert!(
        decoder.decoded_chunks() >= 3,
        "content + finish + usage chunks"
    );
    assert!(decoder.saw_done(), "[DONE] was in the stream");
    assert!(decoder.saw_finish_reason(), "a finish_reason arrived");
    assert_eq!(
        decoder.error_message_id().as_deref(),
        Some("asst-1"),
        "a message started, so errors attach to it",
    );
}

#[test]
fn unrecognized_outcome_is_treated_as_failed() {
    let decoder = ChatStreamDecoder::new("asst-1".into(), "requested".into());
    let _ = decoder.push(wire());
    let _ = decoder.finish_input();
    let terminal = decoder.finish("garbage".into());
    assert!(
        terminal.iter().any(|line| line.contains("\"error\"")),
        "unrecognized outcome should stamp messageEnd as errored: {terminal:?}",
    );
}

#[test]
fn silent_stream_decodes_nothing() {
    let decoder = ChatStreamDecoder::new("asst-1".into(), "requested".into());
    let out = decoder.push(b"data: not-a-chunk\n\n".to_vec());
    assert!(out.is_empty(), "junk lines produce no events");
    assert_eq!(decoder.decoded_chunks(), 0);
    assert!(!decoder.saw_done());

    let mut parser = SseParser::new();
    assert_eq!(parser.feed(b"data: not-a-chunk\n\n").len(), 1);
}

#[test]
fn sse_frame_decoder_returns_data_payloads() {
    let decoder = whelk_core::SseFrameDecoder::new();
    let frames = decoder.push(b"data: {\"type\":\"done\"}\n\n".to_vec());
    assert_eq!(frames.len(), 1);
    assert_eq!(frames[0].data, r#"{"type":"done"}"#);
}

#[test]
fn sse_frame_decoder_buffers_a_split_frame() {
    let decoder = whelk_core::SseFrameDecoder::new();
    assert!(decoder.push(b"data: {\"type\":\"mes".to_vec()).is_empty());
    let frames = decoder.push(b"sage_end\"}\n\n".to_vec());
    assert_eq!(frames.len(), 1);
    assert_eq!(frames[0].data, r#"{"type":"message_end"}"#);
}

#[test]
fn sse_frame_decoder_discards_an_unterminated_final_frame() {
    let decoder = whelk_core::SseFrameDecoder::new();
    assert!(decoder
        .push(b"data: {\"type\":\"done\"}\n".to_vec())
        .is_empty());
    assert!(decoder.finish().is_empty());
}

#[test]
fn sse_frame_decoder_resolves_a_held_back_carriage_return_at_eof() {
    let decoder = whelk_core::SseFrameDecoder::new();
    assert!(decoder
        .push(b"data: {\"type\":\"done\"}\r\r".to_vec())
        .is_empty());
    let flushed = decoder.finish();
    assert_eq!(flushed.len(), 1);
    assert_eq!(flushed[0].data, r#"{"type":"done"}"#);
}

#[test]
fn sse_frame_decoder_joins_multi_line_data() {
    let decoder = whelk_core::SseFrameDecoder::new();
    let frames = decoder.push(b"data: line one\ndata: line two\n\n".to_vec());
    assert_eq!(frames.len(), 1);
    assert_eq!(frames[0].data, "line one\nline two");
}

#[test]
fn sse_frame_decoder_carries_the_event_id_as_a_cursor() {
    let decoder = whelk_core::SseFrameDecoder::new();
    let frames = decoder.push(b"id: 42\ndata: {\"type\":\"done\"}\n\n".to_vec());
    assert_eq!(frames.len(), 1);
    assert_eq!(frames[0].id.as_deref(), Some("42"));
}

#[test]
fn sse_frame_decoder_id_persists_until_the_stream_changes_it() {
    let decoder = whelk_core::SseFrameDecoder::new();
    let frames = decoder.push(b"id: 7\ndata: one\n\ndata: two\n\nid: 9\ndata: three\n\n".to_vec());
    let ids: Vec<Option<&str>> = frames.iter().map(|f| f.id.as_deref()).collect();
    assert_eq!(ids, vec![Some("7"), Some("7"), Some("9")]);
}

#[test]
fn sse_frame_decoder_reports_no_id_when_the_stream_sets_none() {
    let decoder = whelk_core::SseFrameDecoder::new();
    let frames = decoder.push(b"data: {\"type\":\"done\"}\n\n".to_vec());
    assert!(frames[0].id.is_none());
}

#[test]
fn the_overrun_sentence_matches_the_shared_fixture() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../WhelkKit/Tests/WhelkKitTests/Fixtures/wire/overflow-message.txt"
    );
    let expected = std::fs::read_to_string(path)
        .unwrap_or_else(|e| panic!("read the shared overrun sentence at {path}: {e}"))
        .trim()
        .to_string();

    let decoder = ChatStreamDecoder::new("m1".into(), "model".into());
    let chunk = vec![b'a'; 1 << 20];
    let mut events: Vec<String> = Vec::new();
    for _ in 0..=(whelk_core::sse::MAX_FRAME_BYTES / chunk.len()) {
        events.extend(decoder.push(chunk.clone()));
    }

    let message = events
        .iter()
        .find_map(|line| {
            let value: serde_json::Value = serde_json::from_str(line).ok()?;
            if value.get("type")?.as_str()? != "error" {
                return None;
            }
            value.get("message")?.as_str().map(str::to_string)
        })
        .expect("the overrun must produce an error event");
    assert_eq!(message, expected);
}
