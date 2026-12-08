use super::tests::headless;
use super::{draw, App};
use crate::chat::Record;
use ratatui::backend::TestBackend;
use ratatui::Terminal;
use std::time::{Duration, Instant};

const MESSAGES: usize = 2_000;
const CONVERSATION: &str = "long";

fn report(case: &str, mut samples: Vec<Duration>) {
    samples.sort();
    let at =
        |fraction: f64| samples[((samples.len() as f64 * fraction).ceil() as usize).max(1) - 1];
    println!(
        "{case}: n={} p50 {:.2} ms, p90 {:.2} ms",
        samples.len(),
        at(0.5).as_secs_f64() * 1e3,
        at(0.9).as_secs_f64() * 1e3,
    );
}

fn long_log() -> Vec<(String, String, i64)> {
    let paragraph = "The record keeps every word of this reply. ".repeat(12);
    let mut rows = Vec::with_capacity(MESSAGES * 3 + 1);
    let mut push = |json: String| {
        let value: serde_json::Value = serde_json::from_str(&json).expect("an event");
        let kind = value["type"].as_str().expect("a type").to_string();
        let at = 1_700_000_000_000 + rows.len() as i64;
        rows.push((kind, json, at));
    };
    for index in 0..MESSAGES {
        let role = if index % 2 == 0 { "user" } else { "assistant" };
        push(format!(
            r#"{{"type":"message_start","message_id":"m{index}","role":"{role}"}}"#
        ));
        push(format!(
            r#"{{"type":"message_delta","message_id":"m{index}","channel":"text","text":"{paragraph}"}}"#
        ));
        push(format!(
            r#"{{"type":"message_end","message_id":"m{index}","stop_reason":"natural"}}"#
        ));
    }
    push(r#"{"type":"message_start","message_id":"live","role":"assistant"}"#.to_string());
    rows
}

fn seeded(name: &str) -> (App, std::path::PathBuf) {
    let directory = std::env::temp_dir().join(format!("whelk-tui-cost-{}", std::process::id()));
    std::fs::create_dir_all(&directory).expect("temp dir");
    let path = directory.join(format!("{name}.sqlite"));
    let _ = std::fs::remove_file(&path);
    let mut store = whelk_record::store::Store::open(&path, "test-key").expect("opens");
    store
        .create_conversation_with_events(
            &whelk_record::store::Conversation {
                id: CONVERSATION.to_string(),
                title: "A long conversation".to_string(),
                created_at: 1,
                updated_at: 1,
                pinned: false,
                server_id: None,
                model_id: None,
                system_prompt: None,
                reasoning_effort: None,
                preset_connector_ids: Vec::new(),
            },
            &long_log(),
        )
        .expect("seeds");
    let mut app = headless();
    app.record = Record { store };
    app.conversations = app.record.conversations().expect("readable");
    app.selected = 0;
    (app, path)
}

fn terminal() -> Terminal<TestBackend> {
    Terminal::new(TestBackend::new(120, 40)).expect("a test terminal")
}

fn frame(terminal: &mut Terminal<TestBackend>, app: &mut App) {
    terminal.draw(|frame| draw(frame, app)).expect("drew");
}

#[test]
#[ignore = "a timing: cargo test --release -p whelk-tui render_cost -- --ignored --nocapture --test-threads=1"]
fn launch_cost_to_the_first_frame_of_a_long_record() {
    let (mut app, path) = seeded("launch");
    let samples: Vec<Duration> = (0..10)
        .map(|_| {
            let started = Instant::now();
            let store = whelk_record::store::Store::open(&path, "test-key").expect("opens");
            app.record = Record { store };
            app.conversations = app.record.conversations().expect("readable");
            app.load_selected();
            frame(&mut terminal(), &mut app);
            started.elapsed()
        })
        .collect();
    report(
        "terminal: open the record and draw the first frame of 2000 messages",
        samples,
    );
}

#[test]
#[ignore = "a timing: cargo test --release -p whelk-tui render_cost -- --ignored --nocapture --test-threads=1"]
fn open_cost_of_a_two_thousand_message_conversation() {
    let (mut app, _) = seeded("open");
    let samples: Vec<Duration> = (0..10)
        .map(|_| {
            let started = Instant::now();
            app.load_selected();
            frame(&mut terminal(), &mut app);
            started.elapsed()
        })
        .collect();
    assert_eq!(app.transcript.messages.len(), MESSAGES + 1);
    report("terminal: open 2000 messages to the first frame", samples);
}

#[test]
#[ignore = "a timing: cargo test --release -p whelk-tui render_cost -- --ignored --nocapture --test-threads=1"]
fn wake_cost_while_a_reply_streams_into_a_long_conversation() {
    let (mut app, _) = seeded("wake");
    let mut screen = terminal();
    app.load_selected();
    frame(&mut screen, &mut app);
    let samples: Vec<Duration> = (0..400)
        .map(|index| {
            app.arriving.push(whelk_record::store::StoredEvent {
                seq: app.arriving.len() as i64,
                timestamp: 1_800_000_000_000 + index,
                payload:
                    r#"{"type":"message_delta","message_id":"live","channel":"text","text":"tok "}"#
                        .to_string(),
            });
            let started = Instant::now();
            app.refold(CONVERSATION);
            frame(&mut screen, &mut app);
            started.elapsed()
        })
        .collect();
    report(
        "terminal: one streamed delta to the frame, over 2000 messages",
        samples,
    );
}
