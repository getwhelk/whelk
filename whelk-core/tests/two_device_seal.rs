use serde_json::Value;
use whelk_core::codec::hex_decode;
use whelk_core::seal::*;

const FIXTURE: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../WhelkKit/Tests/WhelkKitTests/Fixtures/wire/two-device-seal.json"
));

fn fixture() -> Value {
    serde_json::from_str(FIXTURE).expect("the fixture is JSON")
}

fn text(value: &Value, key: &str) -> String {
    value[key].as_str().expect(key).to_string()
}

fn rows() -> Vec<SealedRow> {
    fixture()["rows"]
        .as_array()
        .expect("rows")
        .iter()
        .map(|row| SealedRow {
            seq: row["seq"].as_u64().expect("seq"),
            timestamp: row["timestamp"].as_i64().expect("timestamp"),
            type_tag: text(row, "type"),
            payload: text(row, "event"),
            chain: text(row, "chain"),
            device: text(row, "device"),
        })
        .collect()
}

struct Device {
    secret: Vec<u8>,
    seal: Seal,
    head: String,
}

fn devices() -> Vec<Device> {
    fixture()["devices"]
        .as_array()
        .expect("devices")
        .iter()
        .map(|device| Device {
            secret: hex_decode(&text(device, "secret_key")).expect("hex"),
            head: text(device, "head"),
            seal: Seal {
                seq: device["seal"]["seq"].as_u64().expect("seq"),
                chain: text(&device["seal"], "chain"),
                device: text(device, "device"),
                signature: text(&device["seal"], "signature"),
            },
        })
        .collect()
}

#[test]
fn the_fixture_holds_two_devices_that_share_three_seqs() {
    let rows = rows();
    assert_eq!(rows.len(), 12, "the two-device seal fixture changed");
    assert_eq!(devices().len(), 2);
    let shared = rows
        .iter()
        .filter(|row| {
            rows.iter()
                .any(|other| other.seq == row.seq && other.device != row.device)
        })
        .count();
    assert_eq!(shared, 6);
}

#[test]
fn each_devices_chain_is_its_own_rows_alone() {
    let rows = rows();
    assert_eq!(verify_chain(rows.clone()), SealState::Intact);
    for device in devices() {
        let own: Vec<SealedRow> = rows
            .iter()
            .filter(|row| row.device == device.seal.device)
            .cloned()
            .collect();
        let stored: Vec<String> = own.iter().map(|row| row.chain.clone()).collect();
        assert_eq!(chain_for(own), stored);
    }
}

#[test]
fn each_device_seals_the_head_of_its_own_rows() {
    let rows = rows();
    for device in devices() {
        assert_eq!(
            seal_head_for(rows.clone(), device.seal.device.clone()),
            Some(device.head.clone())
        );
        assert_eq!(device.seal.chain, device.head);
        assert_eq!(
            seal_rows(rows.clone(), device.secret.clone()),
            Some(device.seal.clone())
        );
    }
}

#[test]
fn the_conversation_verifies_on_both_devices() {
    let rows = rows();
    for device in devices() {
        assert_eq!(
            verify_seal(rows.clone(), device.seal.clone()),
            SignatureState::Signed
        );
        let mut reversed = rows.clone();
        reversed.reverse();
        reversed.sort_by_key(|row| row.seq);
        assert_eq!(
            verify_seal(reversed, device.seal),
            SignatureState::Signed,
            "a seal does not depend on how the two devices' rows interleave"
        );
    }
}

#[test]
fn the_head_of_the_whole_conversation_is_not_what_either_device_signs() {
    let rows = rows();
    let whole = text(&fixture(), "whole_conversation_head");
    assert_eq!(chain_for(rows).pop(), Some(whole.clone()));
    for device in devices() {
        assert_ne!(device.head, whole);
        assert_eq!(
            verify_head(device.seal.device, whole.clone(), device.seal.signature),
            SignatureState::Forged
        );
    }
}
