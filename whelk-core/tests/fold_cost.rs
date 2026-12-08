use std::time::{Duration, Instant};
use whelk_core::projection::{FoldPatch, TimedEvent, TranscriptFolder};

const PARAGRAPH: &str = "The record keeps every word of this reply. ";

fn row(json: String) -> TimedEvent {
    TimedEvent {
        timestamp_ms: Some(1_700_000_000_000),
        event_json: json,
    }
}

fn long_transcript(messages: usize) -> Vec<TimedEvent> {
    let paragraph = PARAGRAPH.repeat(12);
    let mut log = Vec::with_capacity(messages * 3 + 1);
    for index in 0..messages {
        let role = if index % 2 == 0 { "user" } else { "assistant" };
        log.push(row(format!(
            r#"{{"type":"message_start","message_id":"m{index}","role":"{role}"}}"#
        )));
        log.push(row(format!(
            r#"{{"type":"message_delta","message_id":"m{index}","channel":"text","text":"{paragraph}"}}"#
        )));
        log.push(row(format!(
            r#"{{"type":"message_end","message_id":"m{index}","stop_reason":"natural"}}"#
        )));
    }
    log.push(row(
        r#"{"type":"message_start","message_id":"live","role":"assistant"}"#.to_string(),
    ));
    log
}

fn delta() -> TimedEvent {
    row(
        r#"{"type":"message_delta","message_id":"live","channel":"text","text":"tok "}"#
            .to_string(),
    )
}

fn patch_bytes(patch: &FoldPatch) -> usize {
    patch.state_json.len() + patch.append_json.as_ref().map_or(0, String::len)
}

fn report(case: &str, mut samples: Vec<Duration>, bytes: &[usize]) {
    samples.sort();
    let at =
        |fraction: f64| samples[((samples.len() as f64 * fraction).ceil() as usize).max(1) - 1];
    let mut sizes = bytes.to_vec();
    sizes.sort();
    let size = sizes
        .get(sizes.len() / 2)
        .map(|size| format!(", patch p50 {size} bytes"))
        .unwrap_or_default();
    println!(
        "{case}: n={} p50 {:.1} us, p90 {:.1} us{size}",
        samples.len(),
        at(0.5).as_secs_f64() * 1e6,
        at(0.9).as_secs_f64() * 1e6,
    );
}

fn timed_deltas(folder: &TranscriptFolder, count: usize) -> (Vec<Duration>, Vec<usize>) {
    (0..count)
        .map(|_| {
            let started = Instant::now();
            let patch = folder.apply(vec![delta()]).expect("the delta folds");
            (started.elapsed(), patch_bytes(&patch))
        })
        .unzip()
}

#[test]
#[ignore = "a timing: cargo test --release -p whelk-core --test fold_cost -- --ignored --nocapture --test-threads=1"]
fn open_cost_of_a_long_transcript() {
    let log = long_transcript(2_000);
    let (samples, bytes): (Vec<Duration>, Vec<usize>) = (0..20)
        .map(|_| {
            let folder = TranscriptFolder::new();
            let started = Instant::now();
            let patch = folder.apply(log.clone()).expect("the log folds");
            (started.elapsed(), patch_bytes(&patch))
        })
        .unzip();
    report("open: full fold of 2000 messages", samples, &bytes);
}

#[test]
#[ignore = "a timing: cargo test --release -p whelk-core --test fold_cost -- --ignored --nocapture --test-threads=1"]
fn per_batch_cost_on_a_long_transcript() {
    let folder = TranscriptFolder::new();
    folder.apply(long_transcript(2_000));
    let (samples, bytes) = timed_deltas(&folder, 400);
    report("stream: one delta over 2000 messages", samples, &bytes);
}

#[test]
#[ignore = "a timing: cargo test --release -p whelk-core --test fold_cost -- --ignored --nocapture --test-threads=1"]
fn per_flush_cost_late_in_a_long_reply() {
    let folder = TranscriptFolder::new();
    folder.apply(long_transcript(200));
    let twenty_kb = "tok ".repeat(5_000);
    folder.apply(vec![row(format!(
        r#"{{"type":"message_delta","message_id":"live","channel":"text","text":"{twenty_kb}"}}"#
    ))]);
    let (samples, bytes) = timed_deltas(&folder, 400);
    report("stream: one delta late in a 20 KB reply", samples, &bytes);
}

fn answer_with_code(bytes: usize) -> String {
    let block = format!(
        "{}\n\n```rust\nfn main() {{\n    let total: u64 = (1..=10).sum();\n    println!(\"{{total}}\");\n}}\n```\n\n",
        PARAGRAPH.repeat(6)
    );
    block.repeat(bytes / block.len() + 1)[..bytes].to_string()
}

#[test]
#[ignore = "a timing: cargo test --release -p whelk-core --test fold_cost -- --ignored --nocapture --test-threads=1"]
fn markdown_parse_cost_of_a_20_kb_answer_with_code() {
    let answer = answer_with_code(20_000);
    let samples: Vec<Duration> = (0..200)
        .map(|_| {
            let started = Instant::now();
            let blocks = whelk_core::markdown::parse_blocks(answer.clone());
            let spent = started.elapsed();
            assert!(!blocks.is_empty());
            spent
        })
        .collect();
    report(
        "markdown: parse_blocks of a 20 KB answer with code",
        samples,
        &[],
    );
}

#[test]
#[ignore = "a timing: cargo test --release -p whelk-core --test fold_cost -- --ignored --nocapture --test-threads=1"]
fn markdown_parse_cost_over_a_streamed_20_kb_answer() {
    let answer = answer_with_code(20_000);
    let flushes = 200;
    let step = answer.len() / flushes;
    let started = Instant::now();
    for flush in 1..=flushes {
        let end = (flush * step).min(answer.len());
        whelk_core::markdown::parse_blocks(answer[..end].to_string());
    }
    let total = started.elapsed();
    println!(
        "markdown: re-parse on each of {flushes} flushes of a 20 KB answer: total {:.1} ms",
        total.as_secs_f64() * 1e3
    );
    let stream = whelk_core::markdown::MarkdownStream::new();
    let mut closed = Vec::new();
    let started = Instant::now();
    for flush in 1..=flushes {
        let end = (flush * step).min(answer.len());
        let chunks = stream.advance(answer[..end].to_string());
        closed.extend(whelk_core::markdown::parse_blocks(chunks.closed));
        whelk_core::markdown::parse_blocks(chunks.open);
    }
    println!(
        "markdown: parse only the open block on each of {flushes} flushes: total {:.1} ms",
        started.elapsed().as_secs_f64() * 1e3
    );
}
