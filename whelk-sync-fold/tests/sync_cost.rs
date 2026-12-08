use std::time::{Duration, Instant};
use whelk_record::store::{Conversation, RemoteEvent, Store};
use whelk_server_client::fake::FakeHub;
use whelk_sync_fold::sync_all;

const CATCH_UP: usize = 5_000;
const PAGE: usize = 500;
const DEVICE_KEY: [u8; 32] = [7u8; 32];
const SYNC_KEY: [u8; 32] = [3u8; 32];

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

fn store(name: &str) -> Store {
    let directory = std::env::temp_dir().join(format!("whelk-sync-cost-{}", std::process::id()));
    std::fs::create_dir_all(&directory).expect("temp dir");
    let path = directory.join(format!("{name}.sqlite"));
    let _ = std::fs::remove_file(&path);
    Store::open(&path, "test-key").expect("opens")
}

fn conversation(id: &str) -> Conversation {
    Conversation {
        id: id.to_string(),
        title: "Synced".to_string(),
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

fn delta(index: usize) -> String {
    format!(
        r#"{{"type":"message_delta","message_id":"m{}","channel":"text","text":"tok "}}"#,
        index / 3
    )
}

#[test]
#[ignore = "a timing: cargo test --release -p whelk-sync-fold --test sync_cost -- --ignored --nocapture --test-threads=1"]
fn page_apply_cost_of_a_five_thousand_event_catch_up() {
    let event = |index: usize| RemoteEvent {
        conversation_id: "c1".to_string(),
        device: "device-a".to_string(),
        seq: index as i64,
        timestamp: 1_700_000_000_000 + index as i64,
        event_type: "message_delta".to_string(),
        payload: delta(index),
        chain: "chain".to_string(),
    };
    let mut each = store("page-apply-each");
    let one_by_one: Vec<Duration> = (0..CATCH_UP / PAGE)
        .map(|page| {
            let started = Instant::now();
            for index in page * PAGE..(page + 1) * PAGE {
                each.apply_remote_events(&[event(index)]).expect("applies");
            }
            started.elapsed()
        })
        .collect();
    let mut paged = store("page-apply-page");
    let in_one: Vec<Duration> = (0..CATCH_UP / PAGE)
        .map(|page| {
            let events: Vec<RemoteEvent> = (page * PAGE..(page + 1) * PAGE).map(event).collect();
            let started = Instant::now();
            paged.apply_remote_events(&events).expect("applies");
            started.elapsed()
        })
        .collect();
    report(
        "sync: apply one 500-event page, one transaction per event",
        one_by_one,
    );
    report("sync: apply one 500-event page in one transaction", in_one);
}

#[test]
#[ignore = "a timing: cargo test --release -p whelk-sync-fold --test sync_cost -- --ignored --nocapture --test-threads=1"]
fn catch_up_cost_of_five_thousand_events_over_loopback() {
    catch_up("a server without the batch route", false);
    catch_up("a server with the batch route", true);
}

fn catch_up(server: &str, batch_route: bool) {
    let device = whelk_core::seal::device_public_key(DEVICE_KEY.to_vec()).expect("a device id");
    let mut pushes = Vec::new();
    let mut pulls = Vec::new();
    for run in 0..3 {
        let (hub, _) = FakeHub::sync_relay(batch_route);
        let mut author = store(&format!("author-{batch_route}-{run}"));
        author.adopt_device_key(Some(DEVICE_KEY.to_vec()));
        let rows: Vec<(String, String, i64)> = (0..CATCH_UP)
            .map(|index| {
                (
                    "message_delta".to_string(),
                    delta(index),
                    1_700_000_000_000 + index as i64,
                )
            })
            .collect();
        author
            .create_conversation_with_events(&conversation("c1"), &rows)
            .expect("seeds");
        let started = Instant::now();
        sync_all(
            &mut author,
            hub.base_url(),
            Some("tok"),
            None,
            &SYNC_KEY,
            &device,
        )
        .expect("the author pushes");
        pushes.push(started.elapsed());

        let mut reader = store(&format!("reader-{batch_route}-{run}"));
        let started = Instant::now();
        sync_all(
            &mut reader,
            hub.base_url(),
            Some("tok"),
            None,
            &SYNC_KEY,
            "device-b",
        )
        .expect("the reader pulls");
        pulls.push(started.elapsed());
        assert_eq!(reader.event_count("c1").expect("counts"), CATCH_UP);
    }
    report(&format!("sync: push 5000 events to {server}"), pushes);
    report(
        &format!("sync: pull and apply 5000 events from {server}"),
        pulls,
    );
}
