//! The cross-device sync fold (WHK-123). It moves a person's chat history,
//! settings and presets between their own devices through a server they run:
//! it pushes this device's writes, then pulls the key's space and applies every
//! other device's writes into the record. The server holds ciphertext and
//! opaque tags and never a key (ADR-0084, ADR-0087).
//!
//! It is the one place that links the record (`whelk-record`) and the sync
//! transport (`whelk-server-client`), so the two Rust clients fold the same way.
//! Apple and Android hold the same fold over their own record store and the
//! per-client transport, because tenet 3 keeps that networking off them.

pub mod link;

use serde::{Deserialize, Serialize};
use whelk_core::field_sync::{
    decode_field_write, encode_field_write, sync_fields_unpushed, FieldWrite, FIELDS_CONVERSATION,
};
use whelk_core::sync::sync_space_id;
use whelk_record::store::{RemoteEvent, Store, StoreError};
use whelk_server_client::sync::{pull_since, push_events, SyncError};

const PAGE: usize = 500;

#[derive(Debug)]
pub enum FoldError {
    Sync(SyncError),
    Store(StoreError),
}

impl From<SyncError> for FoldError {
    fn from(error: SyncError) -> Self {
        FoldError::Sync(error)
    }
}

impl From<StoreError> for FoldError {
    fn from(error: StoreError) -> Self {
        FoldError::Store(error)
    }
}

/// The sealed content of one synced event. The conversation, device and seq
/// travel as the segment's routing and are not repeated here. `chain` is the
/// author device's seal head, so the receiving device stores it as written and
/// verify_chain holds across devices (the seal chains per device).
#[derive(Serialize, Deserialize)]
struct Body {
    t: i64,
    #[serde(rename = "type")]
    type_tag: String,
    payload: String,
    chain: String,
}

/// Pushes this device's un-pushed events for every conversation, then pulls the
/// key's space and applies every remote event into the record. Idempotent: a
/// re-run syncs only what is new. `device` is this device's public key, the tag
/// its own events carry (`whelk_core::seal::device_public_key`).
pub fn sync_all(
    store: &mut Store,
    base_url: &str,
    token: Option<&str>,
    member: Option<&str>,
    sync_key: &[u8],
    device: &str,
) -> Result<(), FoldError> {
    let space = sync_space_id(sync_key.to_vec()).ok_or(FoldError::Sync(SyncError::KeyInvalid))?;
    store.note_sync_fields_as(device)?;
    push_fields(store, base_url, token, member, sync_key, device, &space)?;
    for conversation in store.conversations()? {
        push_conversation(
            store,
            base_url,
            token,
            member,
            sync_key,
            device,
            &space,
            &conversation.id,
        )?;
    }
    pull_space(store, base_url, token, member, sync_key, &space)?;
    Ok(())
}

pub fn sync_activity(
    base_url: &str,
    token: Option<&str>,
    member: Option<&str>,
) -> Result<bool, FoldError> {
    whelk_server_client::sync::sync_activity(base_url, token, member)
        .map_err(|end| FoldError::Sync(SyncError::from(end)))
}

/// What one near-realtime step did: how many remote events it folded in, and
/// how many local writes still wait to send after it pushed. The client reads
/// the counts into the shared sync-status model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WatchOutcome {
    pub applied: u32,
    pub pending_to_send: u32,
}

/// One near-realtime step: push this device's pending writes, catch up on
/// everything already waiting, then hold one long-poll open for the next change
/// and fold it in. The caller runs this in a loop; each call returns as soon as
/// a change lands or the long-poll ends, so a change on one device reaches
/// another in the time one request takes. `wait_ms` is the long-poll wait; pass
/// zero for a prompt push-and-drain with no wait, which the caller does right
/// after a local write.
pub fn watch_once(
    store: &mut Store,
    base_url: &str,
    token: Option<&str>,
    member: Option<&str>,
    sync_key: &[u8],
    device: &str,
    wait_ms: u64,
) -> Result<WatchOutcome, FoldError> {
    let space = sync_space_id(sync_key.to_vec()).ok_or(FoldError::Sync(SyncError::KeyInvalid))?;
    store.note_sync_fields_as(device)?;
    push_fields(store, base_url, token, member, sync_key, device, &space)?;
    for conversation in store.conversations()? {
        push_conversation(
            store,
            base_url,
            token,
            member,
            sync_key,
            device,
            &space,
            &conversation.id,
        )?;
    }
    let mut applied = pull_space(store, base_url, token, member, sync_key, &space)?;
    if wait_ms > 0 {
        let page = pull_page(store, base_url, token, member, sync_key, &space, wait_ms)?;
        applied += page.applied;
    }
    Ok(WatchOutcome {
        applied,
        pending_to_send: pending_to_send(store, sync_key, device)?,
    })
}

/// Pushes this device's pending writes and answers how many still wait after.
/// A client calls this the moment it writes locally, so a change leaves the
/// device at once rather than on the next pull. Pushing and pulling are separate
/// requests, so this runs while a long-poll pull is open.
pub fn push_all(
    store: &mut Store,
    base_url: &str,
    token: Option<&str>,
    member: Option<&str>,
    sync_key: &[u8],
    device: &str,
) -> Result<u32, FoldError> {
    let space = sync_space_id(sync_key.to_vec()).ok_or(FoldError::Sync(SyncError::KeyInvalid))?;
    store.note_sync_fields_as(device)?;
    push_fields(store, base_url, token, member, sync_key, device, &space)?;
    for conversation in store.conversations()? {
        push_conversation(
            store,
            base_url,
            token,
            member,
            sync_key,
            device,
            &space,
            &conversation.id,
        )?;
    }
    pending_to_send(store, sync_key, device)
}

/// Catches up on everything already waiting, then holds one long-poll open for
/// the next change and folds it in. A client runs this in a tight loop, so an
/// inbound change lands in the time one request takes, not on a poll. Answers
/// how many remote events it folded in.
pub fn pull_wait(
    store: &mut Store,
    base_url: &str,
    token: Option<&str>,
    member: Option<&str>,
    sync_key: &[u8],
    wait_ms: u64,
) -> Result<u32, FoldError> {
    let space = sync_space_id(sync_key.to_vec()).ok_or(FoldError::Sync(SyncError::KeyInvalid))?;
    let mut applied = pull_space(store, base_url, token, member, sync_key, &space)?;
    if wait_ms > 0 {
        let page = pull_page(store, base_url, token, member, sync_key, &space, wait_ms)?;
        applied += page.applied;
    }
    Ok(applied)
}

/// How many local writes wait to send: this device's sealed rows past each
/// conversation's push marker, plus its un-pushed settings and presets. The
/// client shows this as the send side of the pending queue.
pub fn pending_to_send(store: &Store, sync_key: &[u8], device: &str) -> Result<u32, FoldError> {
    let space = sync_space_id(sync_key.to_vec()).ok_or(FoldError::Sync(SyncError::KeyInvalid))?;
    let field_marker = format!("sync.fields.pushed.{space}");
    let pushed_through: u64 = store
        .setting(&field_marker)?
        .and_then(|value| value.parse().ok())
        .unwrap_or(0);
    let ledger = store
        .setting(whelk_record::store::SYNC_FIELDS_KEY)?
        .unwrap_or_default();
    let mut pending = sync_fields_unpushed(ledger, device.to_string(), pushed_through).len() as u32;
    for conversation in store.conversations()? {
        let marker = format!("sync.pushed.{space}.{}", conversation.id);
        let conversation_through: i64 = store
            .setting(&marker)?
            .and_then(|value| value.parse().ok())
            .unwrap_or(-1);
        pending += store
            .sealed_rows_after(&conversation.id, device, conversation_through)?
            .len() as u32;
    }
    Ok(pending)
}

fn push_fields(
    store: &Store,
    base_url: &str,
    token: Option<&str>,
    member: Option<&str>,
    sync_key: &[u8],
    device: &str,
    space: &str,
) -> Result<(), FoldError> {
    let marker = format!("sync.fields.pushed.{space}");
    let pushed_through: u64 = store
        .setting(&marker)?
        .and_then(|value| value.parse().ok())
        .unwrap_or(0);
    let ledger = store
        .setting(whelk_record::store::SYNC_FIELDS_KEY)?
        .unwrap_or_default();
    let writes = sync_fields_unpushed(ledger, device.to_string(), pushed_through);
    let Some(highest) = writes.iter().map(|write| write.seq).max() else {
        return Ok(());
    };
    let events: Vec<(u64, Vec<u8>)> = writes
        .into_iter()
        .map(|write| (write.seq, encode_field_write(write)))
        .collect();
    push_events(
        base_url,
        token,
        member,
        sync_key,
        FIELDS_CONVERSATION,
        device,
        &events,
    )?;
    store.set_setting(&marker, &highest.to_string())?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn push_conversation(
    store: &Store,
    base_url: &str,
    token: Option<&str>,
    member: Option<&str>,
    sync_key: &[u8],
    device: &str,
    space: &str,
    conversation: &str,
) -> Result<(), FoldError> {
    let marker = format!("sync.pushed.{space}.{conversation}");
    let pushed_through: i64 = store
        .setting(&marker)?
        .and_then(|value| value.parse().ok())
        .unwrap_or(-1);
    let mut events: Vec<(u64, Vec<u8>)> = Vec::new();
    let mut highest = pushed_through;
    for row in store.sealed_rows_after(conversation, device, pushed_through)? {
        let body = Body {
            t: row.timestamp,
            type_tag: row.type_tag.clone(),
            payload: row.payload.clone(),
            chain: row.chain.clone(),
        };
        if let Ok(bytes) = serde_json::to_vec(&body) {
            events.push((row.seq, bytes));
            highest = highest.max(row.seq as i64);
        }
    }
    if events.is_empty() {
        return Ok(());
    }
    push_events(
        base_url,
        token,
        member,
        sync_key,
        conversation,
        device,
        &events,
    )?;
    store.set_setting(&marker, &highest.to_string())?;
    Ok(())
}

fn pull_space(
    store: &mut Store,
    base_url: &str,
    token: Option<&str>,
    member: Option<&str>,
    sync_key: &[u8],
    space: &str,
) -> Result<u32, FoldError> {
    let mut applied = 0;
    loop {
        let page = pull_page(store, base_url, token, member, sync_key, space, 0)?;
        applied += page.applied;
        if !page.more {
            break;
        }
    }
    Ok(applied)
}

struct PagedPull {
    applied: u32,
    more: bool,
}

/// Pulls one page from the cursor and folds it into the record. `wait_ms` turns
/// the read into a long-poll, so the server answers as soon as new ciphertext
/// lands rather than on a poll. `more` is true when a full page came back, so
/// the caller pulls again at once to catch up.
fn pull_page(
    store: &mut Store,
    base_url: &str,
    token: Option<&str>,
    member: Option<&str>,
    sync_key: &[u8],
    space: &str,
    wait_ms: u64,
) -> Result<PagedPull, FoldError> {
    let cursor_key = format!("sync.cursor.{space}");
    let cursor: u64 = store
        .setting(&cursor_key)?
        .and_then(|value| value.parse().ok())
        .unwrap_or(0);
    let (segments, next) = pull_since(base_url, token, member, sync_key, cursor, PAGE, wait_ms)?;
    let count = segments.len();
    if count == 0 {
        if next != cursor {
            store.set_setting(&cursor_key, &next.to_string())?;
        }
        return Ok(PagedPull {
            applied: 0,
            more: false,
        });
    }
    let mut fields: Vec<FieldWrite> = Vec::new();
    let mut events = Vec::new();
    for segment in segments {
        if segment.conversation == FIELDS_CONVERSATION {
            fields.extend(decode_field_write(
                segment.plaintext,
                segment.device,
                segment.seq,
            ));
            continue;
        }
        if let Ok(body) = serde_json::from_slice::<Body>(&segment.plaintext) {
            events.push(RemoteEvent {
                conversation_id: segment.conversation,
                device: segment.device,
                seq: segment.seq as i64,
                timestamp: body.t,
                event_type: body.type_tag,
                payload: body.payload,
                chain: body.chain,
            });
        }
    }
    store.apply_remote_events(&events)?;
    if !fields.is_empty() {
        store.merge_sync_fields(fields)?;
    }
    store.set_setting(&cursor_key, &next.to_string())?;
    Ok(PagedPull {
        applied: count as u32,
        more: count >= PAGE && next != cursor,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};
    use whelk_core::seal::{device_public_key, SealState};
    use whelk_server_client::fake::FakeHub;

    const KEY_A: [u8; 32] = [7u8; 32];
    const SYNC_KEY: [u8; 32] = [3u8; 32];

    fn store(name: &str) -> Store {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
        let directory = std::env::temp_dir().join(format!("whelk-fold-{}", std::process::id()));
        std::fs::create_dir_all(&directory).expect("temp dir");
        let path = directory.join(format!("{name}-{unique}.sqlite"));
        let _ = std::fs::remove_file(&path);
        Store::open(&path, "test-key").expect("opens")
    }

    fn conversation(id: &str) -> whelk_record::store::Conversation {
        whelk_record::store::Conversation {
            id: id.into(),
            title: "Kept".into(),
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

    // A conversation with no title, so a test that counts pushed segments is not
    // changed by the title field write that a titled conversation now syncs.
    fn untitled(id: &str) -> whelk_record::store::Conversation {
        whelk_record::store::Conversation {
            title: String::new(),
            ..conversation(id)
        }
    }

    fn sync_hub() -> FakeHub {
        FakeHub::sync_relay(true).0
    }

    fn count(hub: &FakeHub, from: usize, method: &str) -> usize {
        hub.seen()[from..]
            .iter()
            .filter(|it| it.method == method)
            .count()
    }

    #[test]
    fn a_catch_up_of_twelve_hundred_events_takes_three_posts_and_three_reads() {
        let hub = sync_hub();
        let device_a = device_public_key(KEY_A.to_vec()).expect("a device id");
        let mut a = store("batched-a");
        a.adopt_device_key(Some(KEY_A.to_vec()));
        let rows: Vec<(String, String, i64)> = (0..1_200)
            .map(|index| ("message_delta".into(), format!("e{index}"), 1_700 + index))
            .collect();
        a.create_conversation_with_events(&untitled("c1"), &rows)
            .expect("seeds");
        sync_all(
            &mut a,
            hub.base_url(),
            Some("tok"),
            None,
            &SYNC_KEY,
            &device_a,
        )
        .expect("device a pushes");
        assert_eq!(count(&hub, 0, "POST"), 3, "three batches of 500 or fewer");

        let mut b = store("batched-b");
        let before = hub.seen().len();
        sync_all(
            &mut b,
            hub.base_url(),
            Some("tok"),
            None,
            &SYNC_KEY,
            "device-b",
        )
        .expect("device b catches up");
        assert_eq!(
            count(&hub, before, "GET"),
            3,
            "three pages, and the short last page ends the catch-up with no extra read"
        );
        assert_eq!(b.event_count("c1").expect("counts"), 1_200);
    }

    #[test]
    fn a_device_that_changes_keys_re_pushes_its_history_into_the_new_space() {
        use whelk_core::sync::sync_space_id;
        const KEY_ONE: [u8; 32] = [3u8; 32];
        const KEY_TWO: [u8; 32] = [4u8; 32];
        let (hub, spaces) = FakeHub::sync_relay(false);
        let device = device_public_key(KEY_A.to_vec()).expect("a device id");

        let mut a = store("switch");
        a.adopt_device_key(Some(KEY_A.to_vec()));
        a.create_conversation(&untitled("c1"))
            .expect("conversation");
        a.append("c1", "message_delta", 1_700, "hello")
            .expect("append");

        sync_all(&mut a, hub.base_url(), Some("tok"), None, &KEY_ONE, &device)
            .expect("sync under key one");
        sync_all(&mut a, hub.base_url(), Some("tok"), None, &KEY_TWO, &device)
            .expect("sync under key two");

        let held = spaces.lock().unwrap();
        let space_one = sync_space_id(KEY_ONE.to_vec()).expect("space one");
        let space_two = sync_space_id(KEY_TWO.to_vec()).expect("space two");
        assert_eq!(
            held.get(&space_one).map(Vec::len),
            Some(1),
            "pushed to key one"
        );
        assert_eq!(
            held.get(&space_two).map(Vec::len),
            Some(1),
            "the same history re-pushes into key two's space"
        );
    }

    #[test]
    fn a_conversation_written_on_one_device_folds_onto_another() {
        let hub = sync_hub();
        let device_a = device_public_key(KEY_A.to_vec()).expect("a device id");

        let mut a = store("device-a");
        a.adopt_device_key(Some(KEY_A.to_vec()));
        a.create_conversation(&conversation("c1"))
            .expect("conversation");
        a.append("c1", "message_delta", 1_700, "hello")
            .expect("append");
        a.append("c1", "done", 1_700, "{}").expect("append");

        sync_all(
            &mut a,
            hub.base_url(),
            Some("tok"),
            None,
            &SYNC_KEY,
            &device_a,
        )
        .expect("device a syncs");

        let mut b = store("device-b");
        sync_all(
            &mut b,
            hub.base_url(),
            Some("tok"),
            None,
            &SYNC_KEY,
            "device-b",
        )
        .expect("device b syncs");

        let rows = b.sealed_rows("c1").expect("b has the conversation");
        assert_eq!(rows.len(), 2, "both events folded onto device b");
        assert_eq!(rows[0].payload, "hello");
        assert!(rows.iter().all(|row| row.device == device_a));
        assert_eq!(
            b.seal_state("c1").expect("state"),
            SealState::Intact,
            "the author device's chain verifies on the receiving device"
        );

        let again = sync_all(
            &mut b,
            hub.base_url(),
            Some("tok"),
            None,
            &SYNC_KEY,
            "device-b",
        );
        assert!(again.is_ok(), "a second sync is idempotent");
        assert_eq!(b.sealed_rows("c1").expect("rows").len(), 2, "no duplicates");
    }

    #[test]
    fn watch_once_pushes_catches_up_and_reports_the_send_queue() {
        let hub = sync_hub();
        let device_a = device_public_key(KEY_A.to_vec()).expect("a device id");

        let mut a = store("watch-a");
        a.adopt_device_key(Some(KEY_A.to_vec()));
        a.create_conversation(&conversation("c1"))
            .expect("conversation");
        a.append("c1", "message_delta", 1_700, "hello")
            .expect("append");
        a.append("c1", "done", 1_700, "{}").expect("append");

        assert!(
            pending_to_send(&a, &SYNC_KEY, &device_a).expect("pending") >= 2,
            "the two unpushed events wait to send before the first watch step"
        );

        let outcome = watch_once(
            &mut a,
            hub.base_url(),
            Some("tok"),
            None,
            &SYNC_KEY,
            &device_a,
            0,
        )
        .expect("device a watch step");
        assert_eq!(
            outcome.pending_to_send, 0,
            "after the push nothing waits to send on device a"
        );

        let mut b = store("watch-b");
        let outcome = watch_once(
            &mut b,
            hub.base_url(),
            Some("tok"),
            None,
            &SYNC_KEY,
            "device-b",
            0,
        )
        .expect("device b watch step");
        assert!(
            outcome.applied >= 2,
            "device b folds in the events device a wrote"
        );
        assert_eq!(b.sealed_rows("c1").expect("rows").len(), 2);

        let again = watch_once(
            &mut b,
            hub.base_url(),
            Some("tok"),
            None,
            &SYNC_KEY,
            "device-b",
            0,
        )
        .expect("a second watch step is idempotent");
        assert_eq!(again.applied, 0, "nothing new to fold on the second step");
        assert_eq!(b.sealed_rows("c1").expect("rows").len(), 2, "no duplicates");
    }

    fn preset(id: &str, name: &str) -> whelk_record::store::Preset {
        whelk_record::store::Preset {
            id: id.into(),
            name: name.into(),
            system_prompt: "Be brief.".into(),
            server_id: Some("local-server".into()),
            model_id: Some("qwen".into()),
            connector_ids: vec!["github".into()],
            author: None,
            created_at: 1_700,
            origin: Some("hand_made".into()),
            fingerprint: None,
            signed_by: None,
            signature: None,
            exported_at: None,
        }
    }

    fn sync(store: &mut Store, hub: &FakeHub, device: &str) {
        sync_all(store, hub.base_url(), Some("tok"), None, &SYNC_KEY, device).expect("syncs");
    }

    #[test]
    fn settings_and_presets_follow_the_newest_write_across_devices() {
        const KEY_B: [u8; 32] = [8u8; 32];
        let hub = sync_hub();
        let device_a = device_public_key(KEY_A.to_vec()).expect("a device id");
        let device_b = device_public_key(KEY_B.to_vec()).expect("b device id");

        let mut a = store("fields-a");
        a.adopt_device_key(Some(KEY_A.to_vec()));
        a.set_setting("appearance", "dark").expect("setting");
        a.set_setting("lastUsedServerID", "server-a")
            .expect("setting");
        a.upsert_preset(&preset("p1", "Reviewer")).expect("preset");
        sync(&mut a, &hub, &device_a);

        let mut b = store("fields-b");
        b.adopt_device_key(Some(KEY_B.to_vec()));
        sync(&mut b, &hub, &device_b);
        assert_eq!(b.setting("appearance").unwrap().as_deref(), Some("dark"));
        assert_eq!(
            b.setting("lastUsedServerID").unwrap(),
            None,
            "a device-local setting stays"
        );
        let arrived = b.presets().expect("presets");
        assert_eq!(arrived.len(), 1);
        assert_eq!(arrived[0].name, "Reviewer");
        assert_eq!(
            arrived[0].server_id, None,
            "a server choice stays on its device"
        );

        a.set_setting("appearance", "paper").expect("older edit");
        std::thread::sleep(std::time::Duration::from_millis(5));
        b.set_setting("appearance", "system").expect("newer edit");
        b.upsert_preset(&preset("p1", "Critic")).expect("rename");
        sync(&mut a, &hub, &device_a);
        sync(&mut b, &hub, &device_b);
        sync(&mut a, &hub, &device_a);
        assert_eq!(a.setting("appearance").unwrap().as_deref(), Some("system"));
        assert_eq!(b.setting("appearance").unwrap().as_deref(), Some("system"));
        assert_eq!(a.presets().unwrap()[0].name, "Critic");
        assert_eq!(
            a.presets().unwrap()[0].server_id.as_deref(),
            Some("local-server")
        );

        b.remove_preset("p1").expect("remove");
        sync(&mut b, &hub, &device_b);
        sync(&mut a, &hub, &device_a);
        assert!(
            a.presets().unwrap().is_empty(),
            "a removal reaches every device"
        );
    }
}
