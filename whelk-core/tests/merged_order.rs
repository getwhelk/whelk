use serde_json::Value;
use whelk_core::merge::*;
use whelk_core::projection::*;

const FIXTURE: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../WhelkKit/Tests/WhelkKitTests/Fixtures/wire/merged-order.json"
));

fn fixture() -> Value {
    serde_json::from_str(FIXTURE).expect("the fixture is JSON")
}

fn rows() -> Vec<MergeEntry> {
    fixture()["rows"]
        .as_array()
        .expect("rows")
        .iter()
        .map(|row| MergeEntry {
            device: row["device"].as_str().expect("device").to_string(),
            seq: row["seq"].as_u64().expect("seq"),
            timestamp: row["timestamp"].as_i64().expect("timestamp"),
            event_json: row["event"].as_str().expect("event").to_string(),
        })
        .collect()
}

fn keys(entries: &[MergeEntry]) -> Vec<(String, u64)> {
    entries.iter().map(|e| (e.device.clone(), e.seq)).collect()
}

fn expected() -> Vec<(String, u64)> {
    fixture()["merged"]
        .as_array()
        .expect("merged")
        .iter()
        .map(|key| {
            (
                key["device"].as_str().expect("device").to_string(),
                key["seq"].as_u64().expect("seq"),
            )
        })
        .collect()
}

#[test]
fn the_fixture_holds_one_seq_written_by_two_devices() {
    let rows = rows();
    assert_eq!(rows.len(), 12);
    let colliding = rows
        .iter()
        .filter(|row| {
            rows.iter()
                .any(|o| o.seq == row.seq && o.device != row.device)
        })
        .count();
    assert_eq!(colliding, 6);
}

#[test]
fn merge_log_reads_the_fixture_in_the_shared_order_whatever_the_arrival_order() {
    let forward = rows();
    assert_eq!(keys(&merge_log(forward.clone())), expected());
    let mut backward = forward;
    backward.reverse();
    assert_eq!(keys(&merge_log(backward)), expected());
}

#[test]
fn the_store_order_names_the_merge_keys_in_the_merge_order() {
    assert_eq!(MERGE_ORDER_SQL, "seq, device");
    assert_eq!(merge_order_sql(), MERGE_ORDER_SQL);
}

#[test]
fn the_merged_log_folds_to_the_fixture_messages() {
    let merged = merge_log(rows());
    let state = fold_state(
        merged
            .into_iter()
            .map(|entry| TimedEvent {
                timestamp_ms: Some(entry.timestamp),
                event_json: entry.event_json,
            })
            .collect(),
    )
    .expect("the merged log folds");
    let ids: Vec<String> = state.messages.iter().map(|m| m.id.0.clone()).collect();
    let want: Vec<String> = fixture()["messages"]
        .as_array()
        .expect("messages")
        .iter()
        .map(|id| id.as_str().expect("id").to_string())
        .collect();
    assert_eq!(ids, want);
}
