//! The client half of cross-device sync (WHK-123): the transport to a Whelk
//! Server's `/sync/*` routes, and a seal-then-push, pull-then-open engine over
//! `whelk_core::sync`. It moves sealed segments and carries the device link
//! handshake over the relay; the server holds ciphertext and opaque tags and never a key
//! (ADR-0084, ADR-0087). It is the one implementation the two Rust clients
//! share; the Swift and Kotlin clients hand-roll the same routes on their own
//! networking, because tenet 3 keeps third-party networking off those clients.
//!
//! What lives here is transport and crypto orchestration. Reading which local
//! events are not yet sealed, and folding opened segments back into the record,
//! belongs to each client's own record store and is not in this crate.

use whelk_core::sync::{
    sync_batch_route_missing, sync_open_segment, sync_seal_push, sync_space_id, SyncPlainSegment,
};

use crate::{
    delete_reading_refusals, encode, get, post_reading_refusals, put_reading_refusals, refusal,
    refusal_for_route, status_agent, with_member_retry, HubStreamEnd,
};

pub use whelk_core::server_wire::StoredSegment;

/// A segment opened with the sync key: the recovered conversation and device
/// ids and the plaintext the writing device sealed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PulledSegment {
    pub conversation: String,
    pub device: String,
    pub seq: u64,
    pub plaintext: Vec<u8>,
}

/// A sync failure: either the server refused or was unreachable, or the 32-byte
/// sync key this device holds was the wrong length. A key of the wrong length
/// is a local fault, not the server's, so the two are kept apart.
#[derive(Debug)]
pub enum SyncError {
    Transport(HubStreamEnd),
    KeyInvalid,
}

impl From<HubStreamEnd> for SyncError {
    fn from(end: HubStreamEnd) -> Self {
        SyncError::Transport(end)
    }
}

/// Seals each `(seq, plaintext)` for one conversation on this device and posts
/// the segments to the key's space in batches. A server that answers 404 to
/// the batch route gets one post per segment. The server sees only opaque
/// routing. Stops at the first refusal. A retry after a partial push can
/// re-post segments under new cursors, so the record fold that consumes pulled
/// segments must dedupe by `(conversation, device, seq)`.
#[allow(clippy::too_many_arguments)]
pub fn push_events(
    base_url: &str,
    token: Option<&str>,
    member: Option<&str>,
    sync_key: &[u8],
    conversation: &str,
    device: &str,
    events: &[(u64, Vec<u8>)],
) -> Result<(), SyncError> {
    let space = sync_space_id(sync_key.to_vec()).ok_or(SyncError::KeyInvalid)?;
    let plain = events
        .iter()
        .map(|(seq, plaintext)| SyncPlainSegment {
            seq: *seq,
            plaintext: plaintext.clone(),
        })
        .collect();
    let push = sync_seal_push(
        sync_key.to_vec(),
        conversation.to_string(),
        device.to_string(),
        plain,
    )
    .ok_or(SyncError::KeyInvalid)?;
    let mut batch_route = true;
    for batch in &push.batches {
        if batch_route && post_batch(base_url, token, member, &space, &batch.body)? {
            continue;
        }
        batch_route = false;
        for segment in &batch.segments {
            post_segment(
                base_url,
                token,
                member,
                &space,
                &push.route.conversation_tag,
                &push.route.device_tag,
                segment.seq,
                &segment.sealed,
            )?;
        }
    }
    Ok(())
}

/// Lists the key's space from `since` and opens each segment. A segment that
/// does not open under this key (a wrong key, or tampering) is left out rather
/// than failing the page, because the store is untrusted store-and-forward.
/// Returns the opened segments and the cursor to ask from next.
pub fn pull_since(
    base_url: &str,
    token: Option<&str>,
    member: Option<&str>,
    sync_key: &[u8],
    since: u64,
    limit: usize,
    wait_ms: u64,
) -> Result<(Vec<PulledSegment>, u64), SyncError> {
    let space = sync_space_id(sync_key.to_vec()).ok_or(SyncError::KeyInvalid)?;
    let (stored, next) = list_segments(base_url, token, member, &space, since, limit, wait_ms)?;
    let opened = stored
        .into_iter()
        .filter_map(|segment| {
            sync_open_segment(
                sync_key.to_vec(),
                segment.conversation_tag,
                segment.device_tag,
                segment.seq,
                segment.sealed,
            )
            .map(|opened| PulledSegment {
                conversation: opened.conversation,
                device: opened.device,
                seq: segment.seq,
                plaintext: opened.plaintext,
            })
        })
        .collect();
    Ok((opened, next))
}

/// Posts one sealed segment to a space. Answers the cursor the server assigned.
#[allow(clippy::too_many_arguments)]
pub fn post_segment(
    base_url: &str,
    token: Option<&str>,
    member: Option<&str>,
    space: &str,
    conversation_tag: &str,
    device_tag: &str,
    seq: u64,
    sealed: &[u8],
) -> Result<u64, HubStreamEnd> {
    let body = core_body(whelk_core::server_wire::sync_segment_call(
        space.to_string(),
        conversation_tag.to_string(),
        device_tag.to_string(),
        seq,
        sealed.to_vec(),
    ));
    let path = format!("sync/{}/segments", encode(space));
    let value = with_member_retry(base_url, token, member, |bearer| {
        post_reading_refusals(base_url, bearer, &path, &body)
    })?;
    whelk_core::server_wire::sync_cursor(value.to_string())
        .ok_or(HubStreamEnd::ServerAnswerUnreadable)
}

pub fn post_batch(
    base_url: &str,
    token: Option<&str>,
    member: Option<&str>,
    space: &str,
    body: &str,
) -> Result<bool, HubStreamEnd> {
    let path = format!("sync/{}/segments/batch", encode(space));
    let url = format!("{}/{path}", base_url.trim_end_matches('/'));
    with_member_retry(base_url, token, member, |bearer| {
        let mut request = status_agent()
            .post(&url)
            .header("Content-Type", "application/json");
        if let Some(bearer) = bearer.filter(|t| !t.trim().is_empty()) {
            request = request.header("Authorization", &format!("Bearer {bearer}"));
        }
        let mut response = request.send(body).map_err(refusal)?;
        let status = response.status().as_u16();
        if sync_batch_route_missing(status) {
            return Ok(false);
        }
        let value = response
            .body_mut()
            .read_json::<serde_json::Value>()
            .unwrap_or(serde_json::Value::Null);
        if (200..300).contains(&status) {
            return Ok(true);
        }
        Err(refusal_for_route(&path, status, &value))
    })
}

/// Reads a space from `since`, up to `limit` segments. Answers the page and the
/// cursor to ask from next. When `wait_ms` is more than zero, the server holds
/// the request open until new ciphertext lands or the wait ends, so a device
/// learns of a change in the time one request takes, not on a poll.
pub fn list_segments(
    base_url: &str,
    token: Option<&str>,
    member: Option<&str>,
    space: &str,
    since: u64,
    limit: usize,
    wait_ms: u64,
) -> Result<(Vec<StoredSegment>, u64), HubStreamEnd> {
    let path = format!(
        "sync/{}/segments?since={since}&limit={limit}&wait={wait_ms}",
        encode(space)
    );
    let body = with_member_retry(base_url, token, member, |bearer| {
        get(&status_agent(), base_url, bearer, &path)
    })?;
    let page =
        whelk_core::server_wire::sync_segments(body).ok_or(HubStreamEnd::ServerAnswerUnreadable)?;
    Ok((page.segments, page.next))
}

pub fn sync_activity(
    base_url: &str,
    token: Option<&str>,
    member: Option<&str>,
) -> Result<bool, HubStreamEnd> {
    let body = with_member_retry(base_url, token, member, |bearer| {
        get(&status_agent(), base_url, bearer, "sync/activity")
    })?;
    whelk_core::server_wire::sync_activity(body).ok_or(HubStreamEnd::ServerAnswerUnreadable)
}

fn core_body(call: whelk_core::hub_wire::HubCall) -> serde_json::Value {
    call.body
        .and_then(|body| serde_json::from_str(&body).ok())
        .unwrap_or(serde_json::Value::Null)
}

/// Opens a device link on the server and answers its id. The link relay holds
/// four write-once slots and lives ten minutes.
pub fn create_link(
    base_url: &str,
    token: Option<&str>,
    member: Option<&str>,
) -> Result<String, HubStreamEnd> {
    let value = with_member_retry(base_url, token, member, |bearer| {
        post_reading_refusals(base_url, bearer, "sync/links", &serde_json::json!({}))
    })?;
    whelk_core::server_wire::sync_link(value.to_string())
        .ok_or(HubStreamEnd::ServerAnswerUnreadable)
}

/// Writes one slot of a link. The slots fill in order: `commitment`, `holder`,
/// `joiner`, `wrapped`. Each is write-once.
pub fn put_slot(
    base_url: &str,
    token: Option<&str>,
    member: Option<&str>,
    link: &str,
    slot: &str,
    data: &[u8],
) -> Result<(), HubStreamEnd> {
    let body = core_body(whelk_core::server_wire::sync_put_slot_call(
        link.to_string(),
        slot.to_string(),
        data.to_vec(),
    ));
    let path = format!("sync/links/{}/{}", encode(link), encode(slot));
    with_member_retry(base_url, token, member, |bearer| {
        put_reading_refusals(base_url, bearer, &path, &body)
    })
    .map(|_| ())
}

/// Reads one slot of a link. `None` until the other device writes it.
pub fn get_slot(
    base_url: &str,
    token: Option<&str>,
    member: Option<&str>,
    link: &str,
    slot: &str,
) -> Result<Option<Vec<u8>>, HubStreamEnd> {
    let path = format!("sync/links/{}/{}", encode(link), encode(slot));
    let body = with_member_retry(base_url, token, member, |bearer| {
        get(&status_agent(), base_url, bearer, &path)
    })?;
    match whelk_core::server_wire::sync_slot(body) {
        whelk_core::server_wire::SlotAnswer::Filled { data } => Ok(Some(data)),
        whelk_core::server_wire::SlotAnswer::Empty => Ok(None),
        whelk_core::server_wire::SlotAnswer::Unreadable => {
            Err(HubStreamEnd::ServerAnswerUnreadable)
        }
    }
}

/// Closes a link. Idempotent: a link the server no longer holds answers the
/// same way.
pub fn close_link(
    base_url: &str,
    token: Option<&str>,
    member: Option<&str>,
    link: &str,
) -> Result<(), HubStreamEnd> {
    let path = format!("sync/links/{}", encode(link));
    with_member_retry(base_url, token, member, |bearer| {
        delete_reading_refusals(base_url, bearer, &path)
    })
    .map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::{Answer, FakeHub, Seen};
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};
    use whelk_core::sync::{sync_link_new, sync_route, SyncLinkRole};

    const SLOTS: [&str; 4] = ["commitment", "holder", "joiner", "wrapped"];

    #[derive(Default)]
    struct Relay {
        links: HashMap<String, [Option<String>; 4]>,
        next_link: u64,
    }

    fn sync_fake() -> FakeHub {
        let state = Arc::new(Mutex::new(Relay::default()));
        FakeHub::start(move |seen: &Seen| {
            let mut relay = state.lock().unwrap();
            let route = seen.route().to_string();
            let parts: Vec<&str> = route.trim_matches('/').split('/').collect();
            match (seen.method.as_str(), parts.as_slice()) {
                ("POST", ["sync", "links"]) => {
                    let id = format!("L{}", relay.next_link);
                    relay.next_link += 1;
                    relay.links.insert(id.clone(), Default::default());
                    Answer::Json(201, serde_json::json!({ "link": id }))
                }
                ("PUT", ["sync", "links", id, slot]) => {
                    let index = SLOTS.iter().position(|s| s == slot);
                    let data = seen.json()["data"].as_str().map(str::to_string);
                    match (relay.links.get_mut(*id), index, data) {
                        (Some(slots), Some(index), Some(data)) => {
                            if slots[index].is_some() {
                                Answer::Json(409, serde_json::json!({ "error": "already written" }))
                            } else if index > 0 && slots[index - 1].is_none() {
                                Answer::Json(409, serde_json::json!({ "error": "out of order" }))
                            } else {
                                slots[index] = Some(data);
                                Answer::Json(202, serde_json::json!({}))
                            }
                        }
                        (None, _, _) => {
                            Answer::Json(404, serde_json::json!({ "error": "no such link" }))
                        }
                        _ => Answer::Json(400, serde_json::json!({ "error": "bad slot" })),
                    }
                }
                ("GET", ["sync", "links", id, slot]) => {
                    let index = SLOTS.iter().position(|s| s == slot);
                    match (relay.links.get(*id), index) {
                        (Some(slots), Some(index)) => {
                            Answer::Json(200, serde_json::json!({ "data": slots[index] }))
                        }
                        (None, _) => {
                            Answer::Json(404, serde_json::json!({ "error": "no such link" }))
                        }
                        _ => Answer::Json(400, serde_json::json!({ "error": "bad slot" })),
                    }
                }
                ("DELETE", ["sync", "links", id]) => {
                    relay.links.remove(*id);
                    Answer::Json(202, serde_json::json!({}))
                }
                _ => Answer::Json(404, serde_json::json!({ "error": "no such route" })),
            }
        })
    }

    #[test]
    fn events_seal_push_pull_and_open_back_to_their_ids() {
        let (hub, _) = FakeHub::sync_relay(true);
        let key = vec![7u8; 32];
        push_events(
            hub.base_url(),
            Some("tok"),
            None,
            &key,
            "c1",
            "dev-a",
            &[(1, b"hello".to_vec()), (2, b"world".to_vec())],
        )
        .expect("pushed");

        let seen_post = hub
            .seen()
            .into_iter()
            .find(|s| s.method == "POST" && s.route().ends_with("/segments/batch"))
            .expect("a batch was posted");
        let posted = seen_post.json()["segments"][0].clone();
        let route = sync_route(key.clone(), "c1".into(), "dev-a".into()).unwrap();
        assert_eq!(
            posted["conversation"].as_str(),
            Some(route.conversation_tag.as_str()),
            "the wire carries the opaque route tag"
        );
        assert_ne!(
            posted["conversation"].as_str(),
            Some("c1"),
            "the wire never carries the real conversation id"
        );

        let (opened, next) =
            pull_since(hub.base_url(), Some("tok"), None, &key, 0, 500, 0).expect("pulled");
        assert_eq!(next, 2);
        assert_eq!(opened.len(), 2);
        assert_eq!(
            (opened[0].conversation.as_str(), opened[0].device.as_str()),
            ("c1", "dev-a")
        );
        assert_eq!(opened[0].plaintext, b"hello");
        assert_eq!(opened[1].plaintext, b"world");
    }

    fn posts(hub: &FakeHub) -> Vec<String> {
        hub.seen()
            .into_iter()
            .filter(|seen| seen.method == "POST")
            .map(|seen| {
                seen.route()
                    .rsplit('/')
                    .next()
                    .unwrap_or_default()
                    .to_string()
            })
            .collect()
    }

    fn numbered(count: u64) -> Vec<(u64, Vec<u8>)> {
        (1..=count)
            .map(|seq| (seq, format!("event {seq}").into_bytes()))
            .collect()
    }

    #[test]
    fn twelve_hundred_events_go_up_in_three_requests() {
        let (hub, _) = FakeHub::sync_relay(true);
        let key = vec![4u8; 32];
        push_events(
            hub.base_url(),
            Some("tok"),
            None,
            &key,
            "c1",
            "dev-a",
            &numbered(1_200),
        )
        .expect("pushed");
        assert_eq!(posts(&hub), ["batch", "batch", "batch"]);
        let (opened, next) =
            pull_since(hub.base_url(), Some("tok"), None, &key, 0, 500, 0).expect("pulled");
        assert_eq!(next, 500);
        assert_eq!(opened[0].plaintext, b"event 1");
    }

    #[test]
    fn a_server_without_the_batch_route_gets_one_post_per_segment() {
        let (hub, _) = FakeHub::sync_relay(false);
        let key = vec![4u8; 32];
        push_events(
            hub.base_url(),
            Some("tok"),
            None,
            &key,
            "c1",
            "dev-a",
            &numbered(3),
        )
        .expect("pushed through the fallback");
        assert_eq!(posts(&hub), ["batch", "segments", "segments", "segments"]);
        let (opened, next) =
            pull_since(hub.base_url(), Some("tok"), None, &key, 0, 500, 0).expect("pulled");
        assert_eq!(next, 3);
        let seqs: Vec<u64> = opened.iter().map(|segment| segment.seq).collect();
        assert_eq!(seqs, [1, 2, 3]);
    }

    #[test]
    fn a_page_from_a_cursor_carries_only_the_tail() {
        let (hub, _) = FakeHub::sync_relay(true);
        let key = vec![9u8; 32];
        push_events(
            hub.base_url(),
            Some("tok"),
            None,
            &key,
            "c1",
            "dev-a",
            &[(1, b"a".to_vec()), (2, b"b".to_vec()), (3, b"c".to_vec())],
        )
        .expect("pushed");
        let (tail, next) =
            pull_since(hub.base_url(), Some("tok"), None, &key, 2, 500, 0).expect("pulled");
        assert_eq!(next, 3);
        assert_eq!(tail.len(), 1);
        assert_eq!(tail[0].plaintext, b"c");
    }

    #[test]
    fn a_segment_that_does_not_open_is_left_out_not_fatal() {
        let (hub, _) = FakeHub::sync_relay(true);
        let key = vec![1u8; 32];
        let space = sync_space_id(key.clone()).unwrap();
        let route = sync_route(key.clone(), "c1".into(), "dev-a".into()).unwrap();
        push_events(
            hub.base_url(),
            Some("tok"),
            None,
            &key,
            "c1",
            "dev-a",
            &[(1, b"real".to_vec())],
        )
        .expect("pushed the real segment");
        post_segment(
            hub.base_url(),
            Some("tok"),
            None,
            &space,
            &route.conversation_tag,
            &route.device_tag,
            2,
            b"not a sealed segment",
        )
        .expect("posted a junk blob into the same space");
        let (opened, next) =
            pull_since(hub.base_url(), Some("tok"), None, &key, 0, 500, 0).expect("pulled");
        assert_eq!(next, 2);
        assert_eq!(
            opened.len(),
            1,
            "the junk segment is skipped, the real one opens"
        );
        assert_eq!(opened[0].plaintext, b"real");
    }

    #[test]
    fn two_devices_link_through_the_relay_and_move_the_key() {
        let hub = sync_fake();
        let link = create_link(hub.base_url(), Some("tok"), None).expect("a link");
        let holder = sync_link_new(SyncLinkRole::Holder).unwrap();
        let joiner = sync_link_new(SyncLinkRole::Joiner).unwrap();

        put_slot(
            hub.base_url(),
            Some("tok"),
            None,
            &link,
            "commitment",
            &joiner.commitment().unwrap(),
        )
        .expect("commitment written");
        put_slot(
            hub.base_url(),
            Some("tok"),
            None,
            &link,
            "holder",
            &holder.public_key().unwrap(),
        )
        .expect("holder written");

        let holder_public = get_slot(hub.base_url(), Some("tok"), None, &link, "holder")
            .expect("read holder")
            .expect("holder is written");
        let on_joiner = joiner.accept_holder(holder_public).unwrap();
        put_slot(
            hub.base_url(),
            Some("tok"),
            None,
            &link,
            "joiner",
            &joiner.public_key().unwrap(),
        )
        .expect("joiner written");

        let joiner_public = get_slot(hub.base_url(), Some("tok"), None, &link, "joiner")
            .expect("read joiner")
            .expect("joiner is written");
        let commitment = get_slot(hub.base_url(), Some("tok"), None, &link, "commitment")
            .expect("read commitment")
            .expect("commitment is written");
        let on_holder = holder.accept_joiner(joiner_public, commitment).unwrap();
        assert_eq!(on_holder, on_joiner, "both devices show the same code");

        let sync_key = vec![5u8; 32];
        put_slot(
            hub.base_url(),
            Some("tok"),
            None,
            &link,
            "wrapped",
            &holder.wrap(sync_key.clone()).unwrap(),
        )
        .expect("wrapped written");
        let wrapped = get_slot(hub.base_url(), Some("tok"), None, &link, "wrapped")
            .expect("read wrapped")
            .expect("wrapped is written");
        assert_eq!(joiner.unwrap(wrapped), Ok(sync_key));

        close_link(hub.base_url(), Some("tok"), None, &link).expect("closed");
        assert!(
            get_slot(hub.base_url(), Some("tok"), None, &link, "wrapped").is_err(),
            "a closed link no longer answers its slots"
        );
    }

    #[test]
    fn a_slot_is_none_until_written() {
        let hub = sync_fake();
        let link = create_link(hub.base_url(), Some("tok"), None).expect("a link");
        assert_eq!(
            get_slot(hub.base_url(), Some("tok"), None, &link, "commitment"),
            Ok(None)
        );
    }
}
