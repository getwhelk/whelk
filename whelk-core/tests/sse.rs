use whelk_core::{ServerSentEvent, SseParser, MAX_FRAME_BYTES};

fn parse(text: &str, chunk_size: usize) -> Vec<ServerSentEvent> {
    let bytes = text.as_bytes();
    let mut parser = SseParser::new();
    let mut events = Vec::new();
    let mut start = 0;
    while start < bytes.len() {
        let end = (start + chunk_size).min(bytes.len());
        events.extend(parser.feed(&bytes[start..end]));
        start = end;
    }
    events.extend(parser.finish());
    events
}

fn parse_whole(text: &str) -> Vec<ServerSentEvent> {
    parse(text, usize::MAX)
}

fn datas(events: &[ServerSentEvent]) -> Vec<&str> {
    events.iter().map(|e| e.data.as_str()).collect()
}

#[test]
fn crlf_cr_and_lf_terminators_are_equivalent() {
    let lf = parse_whole("data: a\n\ndata: b\n\n");
    let crlf = parse_whole("data: a\r\n\r\ndata: b\r\n\r\n");
    let cr = parse_whole("data: a\r\rdata: b\r\r");
    assert_eq!(datas(&lf), vec!["a", "b"]);
    assert_eq!(crlf, lf);
    assert_eq!(cr, lf);
}

#[test]
fn crlf_split_across_chunk_boundary_is_one_terminator() {
    let mut parser = SseParser::new();
    let events = parser.feed("data: a\r".as_bytes());
    assert!(events.is_empty());
    let mut events = parser.feed("\n\r\ndata: b\r\n\r\n".as_bytes());
    events.extend(parser.finish());
    assert_eq!(datas(&events), vec!["a", "b"]);
}

#[test]
fn multi_byte_utf8_split_across_chunks_survives() {
    assert_eq!(datas(&parse("data: whélk — 🐚\n\n", 1)), vec!["whélk — 🐚"]);
}

#[test]
fn multiple_data_lines_join_with_newline() {
    assert_eq!(
        datas(&parse_whole("data: line1\ndata: line2\n\n")),
        vec!["line1\nline2"]
    );
}

#[test]
fn comment_lines_are_ignored() {
    let events = parse_whole(": keep-alive\n\ndata: a\n: ping\ndata: b\n\n");
    assert_eq!(datas(&events), vec!["a\nb"]);
}

#[test]
fn exactly_one_leading_space_is_stripped_from_values() {
    assert_eq!(datas(&parse_whole("data:x\n\n")), vec!["x"]);
    assert_eq!(datas(&parse_whole("data: x\n\n")), vec!["x"]);
    assert_eq!(datas(&parse_whole("data:  x\n\n")), vec![" x"]);
}

#[test]
fn field_name_with_no_colon_is_a_field_with_empty_value() {
    assert_eq!(datas(&parse_whole("data\n\n")), vec![""]);
}

#[test]
fn event_type_applies_to_its_event_only_then_resets() {
    let events = parse_whole("event: delta\ndata: a\n\ndata: b\n\n");
    let types: Vec<Option<&str>> = events.iter().map(|e| e.event.as_deref()).collect();
    assert_eq!(types, vec![Some("delta"), None]);
}

#[test]
fn blank_line_without_data_dispatches_nothing_but_resets_event_type() {
    let events = parse_whole("event: orphan\n\ndata: a\n\n");
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].event, None);
    assert_eq!(events[0].data, "a");
}

#[test]
fn id_persists_across_events_retry_parses_digits_only() {
    let events = parse_whole("id: 42\nretry: 3000\ndata: a\n\nretry: 3s\ndata: b\n\n");
    let ids: Vec<Option<&str>> = events.iter().map(|e| e.last_event_id.as_deref()).collect();
    assert_eq!(ids, vec![Some("42"), Some("42")]);
    let retries: Vec<Option<i64>> = events.iter().map(|e| e.retry).collect();
    assert_eq!(retries, vec![Some(3000), Some(3000)]);
}

#[test]
fn unknown_fields_are_ignored() {
    assert_eq!(datas(&parse_whole("whelk: shell\ndata: a\n\n")), vec!["a"]);
}

#[test]
fn incomplete_event_at_eof_is_discarded_per_spec() {
    assert!(parse_whole("data: never-terminated").is_empty());
    assert!(parse_whole("data: a\n").is_empty());
}

#[test]
fn leading_bom_is_stripped_even_split_across_chunks() {
    let payload = "data: a\n\n";
    let mut whole = vec![0xEF, 0xBB, 0xBF];
    whole.extend_from_slice(payload.as_bytes());
    let mut parser = SseParser::new();
    let mut events = parser.feed(&whole);
    events.extend(parser.finish());
    assert_eq!(datas(&events), vec!["a"]);

    let mut parser = SseParser::new();
    let mut events = parser.feed(&[0xEF]);
    events.extend(parser.feed(&[0xBB]));
    let mut rest = vec![0xBF];
    rest.extend_from_slice(payload.as_bytes());
    events.extend(parser.feed(&rest));
    events.extend(parser.finish());
    assert_eq!(datas(&events), vec!["a"]);
}

#[test]
fn empty_feed_calls_are_harmless() {
    let mut parser = SseParser::new();
    assert!(parser.feed(&[]).is_empty());
    assert_eq!(datas(&parser.feed("data: a\n\n".as_bytes())), vec!["a"]);
    assert!(parser.feed(&[]).is_empty());
}

const STREAMS: &[&str] = &[
    "event: message_start\ndata: {\"id\":\"1\"}\n\nevent: delta\ndata: hi\ndata: there\n\ndata: [DONE]\n\n",
    "data: whélk — 🐚\n\n: heartbeat\n\nid: 7\nretry: 500\ndata: a\r\ndata: b\r\n\r\n",
    "data: only\n\n",
];

#[test]
fn chunk_size_never_changes_the_result() {
    for stream in STREAMS {
        let whole = parse_whole(stream);
        for chunk in [1usize, 2, 3, 7, 16, 64, 1024] {
            assert_eq!(
                parse(stream, chunk),
                whole,
                "stream {stream:?} at chunk {chunk}"
            );
        }
    }
}

#[test]
fn an_unterminated_frame_stops_rather_than_growing() {
    let mut parser = SseParser::new();
    let chunk = vec![b'x'; 1024 * 1024];
    let mut fed = 0usize;
    while !parser.overflowed() {
        parser.feed(&chunk);
        fed += chunk.len();
        assert!(
            fed <= whelk_core::sse::MAX_FRAME_BYTES * 2,
            "the parser never stopped accumulating"
        );
    }
    assert!(parser.feed(&chunk).is_empty());
    assert!(parser.overflowed());
}

#[test]
fn an_ordinary_stream_never_reaches_the_cap() {
    let mut parser = SseParser::new();
    let frame = b"data: {\"choices\":[{\"delta\":{\"content\":\"hello\"}}]}\n\n";
    for _ in 0..20_000 {
        parser.feed(frame);
    }
    assert!(
        !parser.overflowed(),
        "a real stream must never trip the cap"
    );
}

#[test]
fn many_short_data_lines_with_no_blank_line_still_trip_the_bound() {
    let mut parser = SseParser::new();
    let line = "data: aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\n";
    let chunk: String = line.repeat((1 << 20) / line.len());
    for _ in 0..=(2 * MAX_FRAME_BYTES / chunk.len()) {
        let events = parser.feed(chunk.as_bytes());
        assert!(
            events.is_empty(),
            "no frame is complete, so none may be emitted"
        );
        if parser.overflowed() {
            break;
        }
    }
    assert!(
        parser.overflowed(),
        "a frame made of many short data lines must trip the bound"
    );
    assert!(parser.feed(b"data: a\n\n").is_empty());
    assert!(parser.finish().is_empty());
}

#[test]
fn a_long_stream_of_complete_frames_never_trips_the_bound() {
    let mut parser = SseParser::new();
    let mut dispatched = 0;
    let frame = "data: ".to_string() + &"x".repeat(4096) + "\n\n";
    for _ in 0..(4 * MAX_FRAME_BYTES / frame.len()) {
        dispatched += parser.feed(frame.as_bytes()).len();
        assert!(
            !parser.overflowed(),
            "a well-formed stream must never overrun"
        );
    }
    assert!(
        dispatched > 0,
        "the frames must actually have been dispatched"
    );
}
