use std::time::{Duration, Instant};
use whelk_record::store::{Conversation, Store};

const EVENTS: usize = 10_000;
const DEVICE_KEY: [u8; 32] = [7u8; 32];

fn report(case: &str, mut samples: Vec<Duration>) {
    samples.sort();
    let at =
        |fraction: f64| samples[((samples.len() as f64 * fraction).ceil() as usize).max(1) - 1];
    println!(
        "{case}: n={} p50 {:.1} us, p90 {:.1} us",
        samples.len(),
        at(0.5).as_secs_f64() * 1e6,
        at(0.9).as_secs_f64() * 1e6,
    );
}

fn record_path(name: &str) -> std::path::PathBuf {
    let directory = std::env::temp_dir().join(format!("whelk-record-cost-{}", std::process::id()));
    std::fs::create_dir_all(&directory).expect("temp dir");
    let path = directory.join(format!("{name}.sqlite"));
    let _ = std::fs::remove_file(&path);
    path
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

fn delta_event(message: usize) -> (String, String) {
    (
        "message_delta".to_string(),
        format!(
            r#"{{"type":"message_delta","message_id":"m{message}","channel":"text","text":"tok "}}"#
        ),
    )
}

fn seeded(name: &str, events: usize) -> (Store, std::path::PathBuf) {
    let path = record_path(name);
    let mut store = Store::open(&path, "test-key").expect("opens");
    store.adopt_device_key(Some(DEVICE_KEY.to_vec()));
    let rows: Vec<(String, String, i64)> = (0..events)
        .map(|index| {
            let (kind, payload) = delta_event(index / 3);
            (kind, payload, 1_700_000_000_000 + index as i64)
        })
        .collect();
    store
        .create_conversation_with_events(&conversation("long"), &rows)
        .expect("seeds");
    (store, path)
}

#[test]
#[ignore = "a timing: cargo test --release -p whelk-record --test append_cost -- --ignored --nocapture --test-threads=1"]
fn append_cost_at_ten_thousand_events() {
    let (mut store, _) = seeded("append", EVENTS);
    let samples: Vec<Duration> = (0..200)
        .map(|index| {
            let (kind, payload) = delta_event(EVENTS + index);
            let started = Instant::now();
            store
                .append("long", &kind, 1_800_000_000_000, &payload)
                .expect("appends");
            started.elapsed()
        })
        .collect();
    report("record: one append at 10k events", samples);
}

#[test]
#[ignore = "a timing: cargo test --release -p whelk-record --test append_cost -- --ignored --nocapture --test-threads=1"]
fn batch_append_cost_at_ten_thousand_events() {
    let (mut store, _) = seeded("batch", EVENTS);
    let batch: Vec<(String, String)> = (0..32).map(delta_event).collect();
    let samples: Vec<Duration> = (0..50)
        .map(|_| {
            let started = Instant::now();
            store
                .append_batch("long", 1_800_000_000_000, &batch)
                .expect("appends");
            started.elapsed()
        })
        .collect();
    report("record: a 32-event append_batch at 10k events", samples);
}

#[test]
#[ignore = "a timing: cargo test --release -p whelk-record --test append_cost -- --ignored --nocapture --test-threads=1"]
fn open_cost_of_a_ten_thousand_event_record() {
    let (store, path) = seeded("open", EVENTS);
    drop(store);
    let open: Vec<Duration> = (0..10)
        .map(|_| {
            let started = Instant::now();
            let store = Store::open(&path, "test-key").expect("opens");
            let spent = started.elapsed();
            drop(store);
            spent
        })
        .collect();
    report("record: open the record file", open);
    let store = Store::open(&path, "test-key").expect("opens");
    let read: Vec<Duration> = (0..20)
        .map(|_| {
            let started = Instant::now();
            let events = store.events("long").expect("reads");
            let spent = started.elapsed();
            assert_eq!(events.len(), EVENTS);
            spent
        })
        .collect();
    report("record: read 10k events of one conversation", read);
    let verify: Vec<Duration> = (0..20)
        .map(|_| {
            let started = Instant::now();
            store.seal_state("long").expect("verifies");
            started.elapsed()
        })
        .collect();
    report("record: verify the seal chain of 10k events", verify);
    store
        .seal_conversation("long", &DEVICE_KEY)
        .expect("seals")
        .expect("a head");
    let twice: Vec<Duration> = (0..20)
        .map(|_| {
            let started = Instant::now();
            store.seal_state("long").expect("verifies");
            store.seal_signature_state("long").expect("verifies");
            started.elapsed()
        })
        .collect();
    report(
        "record: check the chain, then the signature (two reads)",
        twice,
    );
    let once: Vec<Duration> = (0..20)
        .map(|_| {
            let started = Instant::now();
            store.seal_report("long").expect("verifies");
            started.elapsed()
        })
        .collect();
    report(
        "record: check the chain and the signature in one pass",
        once,
    );
}
