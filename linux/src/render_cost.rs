use crate::store::{Conversation, Store};
use crate::window::{render_transcript, App};
use gtk4::prelude::*;
use std::rc::Rc;
use std::time::{Duration, Instant};

const MESSAGES: usize = 2_000;
const LONG: &str = "long";
const OTHER: &str = "other";

fn report(case: &str, mut samples: Vec<Duration>) {
    samples.sort();
    let at =
        |fraction: f64| samples[((samples.len() as f64 * fraction).ceil() as usize).max(1) - 1];
    println!(
        "{case}: n={} p50 {:.1} ms, p90 {:.1} ms",
        samples.len(),
        at(0.5).as_secs_f64() * 1e3,
        at(0.9).as_secs_f64() * 1e3,
    );
}

fn conversation(id: &str) -> Conversation {
    Conversation {
        id: id.to_string(),
        title: "A long conversation".to_string(),
        created_at: 1,
        updated_at: 1,
        pinned: false,
        server_id: None,
        model_id: None,
        system_prompt: None,
        reasoning_effort: None,
        preset_connector_ids: Vec::new(),
    }
}

fn long_log() -> Vec<(String, String, i64)> {
    let paragraph = "The record keeps every word of this reply. ".repeat(12);
    let mut rows = Vec::with_capacity(MESSAGES * 3 + 1);
    let mut push = |kind: &str, json: String| {
        let at = 1_700_000_000_000 + rows.len() as i64;
        rows.push((kind.to_string(), json, at));
    };
    for index in 0..MESSAGES {
        let role = if index % 2 == 0 { "user" } else { "assistant" };
        push(
            "message_start",
            format!(r#"{{"type":"message_start","message_id":"m{index}","role":"{role}"}}"#),
        );
        push(
            "message_delta",
            format!(
                r#"{{"type":"message_delta","message_id":"m{index}","channel":"text","text":"{paragraph}"}}"#
            ),
        );
        push(
            "message_end",
            format!(r#"{{"type":"message_end","message_id":"m{index}","stop_reason":"natural"}}"#),
        );
    }
    push(
        "message_start",
        r#"{"type":"message_start","message_id":"live","role":"assistant"}"#.to_string(),
    );
    rows
}

fn record_path(name: &str) -> std::path::PathBuf {
    let directory = std::env::temp_dir().join(format!("whelk-linux-cost-{}", std::process::id()));
    std::fs::create_dir_all(&directory).expect("temp dir");
    let path = directory.join(format!("{name}.sqlite"));
    let _ = std::fs::remove_file(&path);
    path
}

fn seeded(name: &str) -> std::path::PathBuf {
    let path = record_path(name);
    let mut store = Store::open(&path, "test-key").expect("opens");
    store
        .create_conversation_with_events(&conversation(LONG), &long_log())
        .expect("seeds");
    store
        .create_conversation(&conversation(OTHER))
        .expect("writes");
    path
}

fn mounted() -> gtk4::Window {
    let window = gtk4::Window::new();
    window.set_default_size(900, 700);
    window.present();
    settle();
    window
}

fn stage(app: &Rc<App>, window: &gtk4::Window) -> gtk4::Box {
    let transcript = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
    crate::window::install_transcript(app, &transcript);
    window.set_child(Some(&transcript));
    settle();
    transcript
}

fn settle() {
    let context = gtk4::glib::MainContext::default();
    for _ in 0..10_000 {
        if !context.iteration(false) {
            return;
        }
    }
}

fn display() -> bool {
    if gtk4::init().is_ok() {
        return true;
    }
    println!("skipped: GTK found no display. Run it under xvfb-run or in a desktop session.");
    false
}

fn select(app: &Rc<App>, id: &str) {
    *app.selected.borrow_mut() = Some(id.to_string());
}

fn timed_render(app: &Rc<App>, transcript: &gtk4::Box) -> Duration {
    let started = Instant::now();
    render_transcript(app, transcript);
    settle();
    started.elapsed()
}

#[test]
#[ignore = "a timing: xvfb-run cargo test --release render_cost -- --ignored --nocapture --test-threads=1"]
fn render_cost_on_a_two_thousand_message_conversation() {
    if !display() {
        return;
    }
    let path = seeded("render");
    let window = mounted();

    let launch: Vec<Duration> = (0..5)
        .map(|_| {
            let started = Instant::now();
            let app = App::new(
                Store::open(&path, "test-key").expect("opens"),
                path.clone(),
                "test-key".to_string(),
            );
            select(&app, LONG);
            let transcript = stage(&app, &window);
            render_transcript(&app, &transcript);
            settle();
            started.elapsed()
        })
        .collect();
    report(
        "linux: open the record and draw 2000 messages to a frame",
        launch,
    );

    let app = App::new(
        Store::open(&path, "test-key").expect("opens"),
        path.clone(),
        "test-key".to_string(),
    );
    let transcript = stage(&app, &window);
    let open: Vec<Duration> = (0..5)
        .map(|_| {
            select(&app, OTHER);
            render_transcript(&app, &transcript);
            settle();
            select(&app, LONG);
            timed_render(&app, &transcript)
        })
        .collect();
    report("linux: open 2000 messages to a frame", open);

    let wake: Vec<Duration> = (0..20)
        .map(|_| {
            app.store
                .borrow_mut()
                .append(
                    LONG,
                    "message_delta",
                    1_800_000_000_000,
                    r#"{"type":"message_delta","message_id":"live","channel":"text","text":"tok "}"#,
                )
                .expect("appends");
            timed_render(&app, &transcript)
        })
        .collect();
    report(
        "linux: one streamed delta to a frame, over 2000 messages",
        wake,
    );

    let answer = "The record keeps every word of this reply.\n\n```rust\nfn main() {\n    let total: u64 = (1..=10).sum();\n}\n```\n\n".repeat(170);
    let step = answer.len() / 200;
    app.store
        .borrow_mut()
        .append(
            LONG,
            "message_start",
            1_800_000_000_000,
            r#"{"type":"message_start","message_id":"code","role":"assistant"}"#,
        )
        .expect("appends");
    let streamed: Vec<Duration> = (0..200)
        .map(|flush| {
            let text = &answer[flush * step..(flush + 1) * step];
            let payload = serde_json::json!({"type": "message_delta", "message_id": "code", "channel": "text", "text": text});
            app.store
                .borrow_mut()
                .append(LONG, "message_delta", 1_800_000_000_000, &payload.to_string())
                .expect("appends");
            timed_render(&app, &transcript)
        })
        .collect();
    report(
        "linux: one delta of a streamed 20 KB answer with code, to a frame",
        streamed,
    );
}
