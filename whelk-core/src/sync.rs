use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, CHACHA20_POLY1305, NONCE_LEN};
use ring::hkdf;
use ring::rand::{SecureRandom, SystemRandom};
use sha2::{Digest, Sha256};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use x25519_dalek::{PublicKey, StaticSecret};

pub const SYNC_KEY_LEN: usize = 32;
const SEGMENT_INFO: &[u8] = b"whelk-sync-v1/segment";
const CODE_INFO: &[u8] = b"whelk-sync-v1/link-code";
const WRAP_INFO: &[u8] = b"whelk-sync-v1/link-wrap";
const COMMIT_INFO: &[u8] = b"whelk-sync-v1/link-commit";
const SPACE_INFO: &[u8] = b"whelk-sync-v1/space";
const ROUTE_CONVERSATION_INFO: &[u8] = b"whelk-sync-v1/route/conversation";
const ROUTE_DEVICE_INFO: &[u8] = b"whelk-sync-v1/route/device";

struct Len32;

impl hkdf::KeyType for Len32 {
    fn len(&self) -> usize {
        32
    }
}

fn expand(secret: &[u8], salt: &[u8], info: &[&[u8]]) -> [u8; 32] {
    let prk = hkdf::Salt::new(hkdf::HKDF_SHA256, salt).extract(secret);
    let okm = prk
        .expand(info, Len32)
        .expect("32 bytes is a valid HKDF-SHA256 length");
    let mut out = [0u8; 32];
    okm.fill(&mut out)
        .expect("the buffer matches the requested length");
    out
}

fn aead_key(bytes: &[u8; 32]) -> LessSafeKey {
    LessSafeKey::new(UnboundKey::new(&CHACHA20_POLY1305, bytes).expect("a 32-byte key"))
}

fn key32(bytes: &[u8]) -> Option<[u8; 32]> {
    bytes.try_into().ok()
}

fn framed(fields: &[&[u8]]) -> Vec<u8> {
    let mut out = Vec::new();
    for field in fields {
        out.extend_from_slice(&(field.len() as u64).to_be_bytes());
        out.extend_from_slice(field);
    }
    out
}

fn seal_random(key: &LessSafeKey, aad: &[u8], plaintext: Vec<u8>) -> Option<Vec<u8>> {
    let mut nonce = [0u8; NONCE_LEN];
    SystemRandom::new().fill(&mut nonce).ok()?;
    let mut body = plaintext;
    key.seal_in_place_append_tag(
        Nonce::assume_unique_for_key(nonce),
        Aad::from(aad),
        &mut body,
    )
    .ok()?;
    let mut sealed = nonce.to_vec();
    sealed.extend_from_slice(&body);
    Some(sealed)
}

fn open_random(key: &LessSafeKey, aad: &[u8], sealed: &[u8]) -> Option<Vec<u8>> {
    if sealed.len() < NONCE_LEN {
        return None;
    }
    let (nonce, body) = sealed.split_at(NONCE_LEN);
    let nonce = Nonce::try_assume_unique_for_key(nonce).ok()?;
    let mut buffer = body.to_vec();
    let opened = key.open_in_place(nonce, Aad::from(aad), &mut buffer).ok()?;
    Some(opened.to_vec())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn route_tag(sync_key: &[u8; 32], info: &[u8], value: &str) -> String {
    hex(&expand(sync_key, &[], &[info, value.as_bytes()]))
}

#[derive(uniffi::Record, Clone, Debug, PartialEq, Eq)]
pub struct SyncRoute {
    pub conversation_tag: String,
    pub device_tag: String,
}

#[derive(uniffi::Record, Clone, Debug, PartialEq, Eq)]
pub struct OpenedSegment {
    pub conversation: String,
    pub device: String,
    pub plaintext: Vec<u8>,
}

fn route_for(sync_key: &[u8; 32], conversation: &str, device: &str) -> SyncRoute {
    SyncRoute {
        conversation_tag: route_tag(sync_key, ROUTE_CONVERSATION_INFO, conversation),
        device_tag: route_tag(sync_key, ROUTE_DEVICE_INFO, device),
    }
}

#[uniffi::export]
pub fn sync_route(sync_key: Vec<u8>, conversation: String, device: String) -> Option<SyncRoute> {
    Some(route_for(&key32(&sync_key)?, &conversation, &device))
}

fn segment_key(sync_key: &[u8; 32], route: &SyncRoute) -> LessSafeKey {
    let info = framed(&[
        route.conversation_tag.as_bytes(),
        route.device_tag.as_bytes(),
    ]);
    aead_key(&expand(sync_key, &[], &[SEGMENT_INFO, &info]))
}

fn segment_aad(route: &SyncRoute, seq: u64) -> Vec<u8> {
    framed(&[
        route.conversation_tag.as_bytes(),
        route.device_tag.as_bytes(),
        &seq.to_be_bytes(),
    ])
}

fn unframed(bytes: &[u8]) -> Option<Vec<&[u8]>> {
    let mut fields = Vec::new();
    let mut rest = bytes;
    while !rest.is_empty() {
        let (len, tail) = rest.split_at_checked(8)?;
        let len = usize::try_from(u64::from_be_bytes(len.try_into().ok()?)).ok()?;
        let (field, tail) = tail.split_at_checked(len)?;
        fields.push(field);
        rest = tail;
    }
    Some(fields)
}

#[uniffi::export]
pub fn sync_seal_segment(
    sync_key: Vec<u8>,
    conversation: String,
    device: String,
    seq: u64,
    plaintext: Vec<u8>,
) -> Option<Vec<u8>> {
    let key = key32(&sync_key)?;
    let route = route_for(&key, &conversation, &device);
    let sealing = segment_key(&key, &route);
    seal_for(&sealing, &route, &conversation, &device, seq, &plaintext)
}

fn seal_for(
    sealing: &LessSafeKey,
    route: &SyncRoute,
    conversation: &str,
    device: &str,
    seq: u64,
    plaintext: &[u8],
) -> Option<Vec<u8>> {
    let inner = framed(&[conversation.as_bytes(), device.as_bytes(), plaintext]);
    seal_random(sealing, &segment_aad(route, seq), inner)
}

#[uniffi::export]
pub fn sync_open_segment(
    sync_key: Vec<u8>,
    conversation_tag: String,
    device_tag: String,
    seq: u64,
    sealed: Vec<u8>,
) -> Option<OpenedSegment> {
    let key = key32(&sync_key)?;
    let route = SyncRoute {
        conversation_tag,
        device_tag,
    };
    let inner = open_random(
        &segment_key(&key, &route),
        &segment_aad(&route, seq),
        &sealed,
    )?;
    let [conversation, device, plaintext] = unframed(&inner)?[..] else {
        return None;
    };
    let conversation = String::from_utf8(conversation.to_vec()).ok()?;
    let device = String::from_utf8(device.to_vec()).ok()?;
    if route_for(&key, &conversation, &device) != route {
        return None;
    }
    Some(OpenedSegment {
        conversation,
        device,
        plaintext: plaintext.to_vec(),
    })
}

#[uniffi::export]
pub fn sync_space_id(sync_key: Vec<u8>) -> Option<String> {
    let key = key32(&sync_key)?;
    let id = expand(&key, &[], &[SPACE_INFO]);
    Some(hex(&id))
}

pub const SYNC_BATCH_MAX_SEGMENTS: usize = 500;
pub const SYNC_BATCH_MAX_BYTES: usize = 1_000_000;
const SYNC_BATCH_FRAME: &str = r#"{"segments":[]}"#;

#[derive(uniffi::Record, Clone, Debug, PartialEq, Eq)]
pub struct SyncPlainSegment {
    pub seq: u64,
    pub plaintext: Vec<u8>,
}

#[derive(uniffi::Record, Clone, Debug, PartialEq, Eq)]
pub struct SyncSealedSegment {
    pub seq: u64,
    pub sealed: Vec<u8>,
}

#[derive(uniffi::Record, Clone, Debug, PartialEq, Eq)]
pub struct SyncBatch {
    pub body: String,
    pub segments: Vec<SyncSealedSegment>,
}

#[derive(uniffi::Record, Clone, Debug, PartialEq, Eq)]
pub struct SyncPush {
    pub route: SyncRoute,
    pub batches: Vec<SyncBatch>,
}

#[uniffi::export]
pub fn sync_seal_push(
    sync_key: Vec<u8>,
    conversation: String,
    device: String,
    events: Vec<SyncPlainSegment>,
) -> Option<SyncPush> {
    let key = key32(&sync_key)?;
    let route = route_for(&key, &conversation, &device);
    let sealing = segment_key(&key, &route);
    let sealed = events
        .into_iter()
        .map(|event| {
            seal_for(
                &sealing,
                &route,
                &conversation,
                &device,
                event.seq,
                &event.plaintext,
            )
            .map(|sealed| SyncSealedSegment {
                seq: event.seq,
                sealed,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    let batches = sync_batches(&route, sealed);
    Some(SyncPush { route, batches })
}

#[uniffi::export]
pub fn sync_batch_route_missing(status: u16) -> bool {
    status == 404
}

fn sync_batch_entry(route: &SyncRoute, segment: &SyncSealedSegment) -> String {
    format!(
        r#"{{"conversation":"{}","device":"{}","seq":{},"sealed":"{}"}}"#,
        route.conversation_tag,
        route.device_tag,
        segment.seq,
        crate::codec::base64_encode(&segment.sealed, crate::codec::Alphabet::Standard)
    )
}

fn sync_batches(route: &SyncRoute, sealed: Vec<SyncSealedSegment>) -> Vec<SyncBatch> {
    let mut batches = Vec::new();
    let mut entries: Vec<String> = Vec::new();
    let mut segments = Vec::new();
    let mut size = SYNC_BATCH_FRAME.len();
    for segment in sealed {
        let entry = sync_batch_entry(route, &segment);
        let grown = size + entry.len() + usize::from(!entries.is_empty());
        let full = entries.len() == SYNC_BATCH_MAX_SEGMENTS || grown > SYNC_BATCH_MAX_BYTES;
        if !entries.is_empty() && full {
            batches.push(sync_batch(&mut entries, &mut segments));
            size = SYNC_BATCH_FRAME.len() + entry.len();
        } else {
            size = grown;
        }
        entries.push(entry);
        segments.push(segment);
    }
    if !entries.is_empty() {
        batches.push(sync_batch(&mut entries, &mut segments));
    }
    batches
}

fn sync_batch(entries: &mut Vec<String>, segments: &mut Vec<SyncSealedSegment>) -> SyncBatch {
    SyncBatch {
        body: format!(r#"{{"segments":[{}]}}"#, std::mem::take(entries).join(",")),
        segments: std::mem::take(segments),
    }
}

#[derive(uniffi::Enum, Clone, Copy, PartialEq, Eq, Debug)]
pub enum SyncLinkRole {
    Holder,
    Joiner,
}

#[derive(uniffi::Enum, Clone, Copy, PartialEq, Eq, Debug)]
pub enum SyncLinkPhase {
    Unbound,
    Committed,
    Bound,
    Wrapped,
}

#[derive(uniffi::Error, Clone, Copy, PartialEq, Eq, Debug)]
pub enum SyncLinkError {
    WrongRole,
    WrongStep,
    BadKey,
    BadCommitment,
}

impl std::fmt::Display for SyncLinkError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let text = match self {
            SyncLinkError::WrongRole => "this role cannot take this step",
            SyncLinkError::WrongStep => "the pairing is not at this step",
            SyncLinkError::BadKey => "the key does not pass its check",
            SyncLinkError::BadCommitment => "the key does not match the commitment",
        };
        f.write_str(text)
    }
}

impl std::error::Error for SyncLinkError {}

struct Peer {
    shared: [u8; 32],
    transcript: Vec<u8>,
    public: [u8; 32],
}

#[derive(uniffi::Object)]
pub struct SyncLink {
    role: SyncLinkRole,
    secret: StaticSecret,
    public: [u8; 32],
    peer: Mutex<Option<Peer>>,
    delivered: AtomicBool,
}

fn commitment_of(public: &[u8; 32]) -> Vec<u8> {
    let mut hasher = Sha256::new();
    hasher.update(COMMIT_INFO);
    hasher.update(public);
    hasher.finalize().to_vec()
}

#[uniffi::export]
pub fn sync_link_new(role: SyncLinkRole) -> Option<Arc<SyncLink>> {
    let mut bytes = [0u8; 32];
    SystemRandom::new().fill(&mut bytes).ok()?;
    Some(Arc::new(SyncLink::from_secret(role, bytes)))
}

impl SyncLink {
    fn from_secret(role: SyncLinkRole, bytes: [u8; 32]) -> Self {
        let secret = StaticSecret::from(bytes);
        let public = *PublicKey::from(&secret).as_bytes();
        SyncLink {
            role,
            secret,
            public,
            peer: Mutex::new(None),
            delivered: AtomicBool::new(false),
        }
    }

    fn peer(&self) -> std::sync::MutexGuard<'_, Option<Peer>> {
        self.peer
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn require(&self, role: SyncLinkRole) -> Result<(), SyncLinkError> {
        (self.role == role)
            .then_some(())
            .ok_or(SyncLinkError::WrongRole)
    }

    fn bind(&self, peer_public: &[u8]) -> Result<String, SyncLinkError> {
        let mut slot = self.peer();
        if slot.is_some() {
            return Err(SyncLinkError::WrongStep);
        }
        let peer = key32(peer_public).ok_or(SyncLinkError::BadKey)?;
        let shared = self.secret.diffie_hellman(&PublicKey::from(peer));
        if !shared.was_contributory() {
            return Err(SyncLinkError::BadKey);
        }
        let (first, second) = if self.public <= peer {
            (self.public, peer)
        } else {
            (peer, self.public)
        };
        let transcript = [first, second].concat();
        let bytes = expand(shared.as_bytes(), &transcript, &[CODE_INFO]);
        let value = u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) % 1_000_000;
        *slot = Some(Peer {
            shared: *shared.as_bytes(),
            transcript,
            public: peer,
        });
        Ok(format!("{value:06}"))
    }

    fn wrap_key(peer: &Peer, sender: &[u8; 32]) -> LessSafeKey {
        aead_key(&expand(
            &peer.shared,
            &peer.transcript,
            &[WRAP_INFO, sender],
        ))
    }
}

#[uniffi::export]
impl SyncLink {
    pub fn role(&self) -> SyncLinkRole {
        self.role
    }

    pub fn phase(&self) -> SyncLinkPhase {
        if self.delivered.load(Ordering::Acquire) {
            return SyncLinkPhase::Wrapped;
        }
        if self.peer().is_some() {
            return SyncLinkPhase::Bound;
        }
        match self.role {
            SyncLinkRole::Holder => SyncLinkPhase::Unbound,
            SyncLinkRole::Joiner => SyncLinkPhase::Committed,
        }
    }

    pub fn commitment(&self) -> Result<Vec<u8>, SyncLinkError> {
        self.require(SyncLinkRole::Joiner)?;
        Ok(commitment_of(&self.public))
    }

    pub fn public_key(&self) -> Result<Vec<u8>, SyncLinkError> {
        match self.role {
            SyncLinkRole::Holder => Ok(self.public.to_vec()),
            SyncLinkRole::Joiner => {
                if self.peer().is_some() {
                    Ok(self.public.to_vec())
                } else {
                    Err(SyncLinkError::WrongStep)
                }
            }
        }
    }

    pub fn accept_holder(&self, holder_public: Vec<u8>) -> Result<String, SyncLinkError> {
        self.require(SyncLinkRole::Joiner)?;
        self.bind(&holder_public)
    }

    pub fn accept_joiner(
        &self,
        joiner_public: Vec<u8>,
        joiner_commitment: Vec<u8>,
    ) -> Result<String, SyncLinkError> {
        self.require(SyncLinkRole::Holder)?;
        let peer = key32(&joiner_public).ok_or(SyncLinkError::BadKey)?;
        if commitment_of(&peer) != joiner_commitment {
            return Err(SyncLinkError::BadCommitment);
        }
        self.bind(&joiner_public)
    }

    pub fn wrap(&self, sync_key: Vec<u8>) -> Result<Vec<u8>, SyncLinkError> {
        self.require(SyncLinkRole::Holder)?;
        key32(&sync_key).ok_or(SyncLinkError::BadKey)?;
        let wrapped = {
            let slot = self.peer();
            let peer = slot.as_ref().ok_or(SyncLinkError::WrongStep)?;
            seal_random(&Self::wrap_key(peer, &self.public), &self.public, sync_key)
                .ok_or(SyncLinkError::BadKey)?
        };
        self.delivered.store(true, Ordering::Release);
        Ok(wrapped)
    }

    pub fn unwrap(&self, wrapped: Vec<u8>) -> Result<Vec<u8>, SyncLinkError> {
        self.require(SyncLinkRole::Joiner)?;
        let opened = {
            let slot = self.peer();
            let peer = slot.as_ref().ok_or(SyncLinkError::WrongStep)?;
            let opened = open_random(&Self::wrap_key(peer, &peer.public), &peer.public, &wrapped)
                .ok_or(SyncLinkError::BadKey)?;
            if opened.len() != SYNC_KEY_LEN {
                return Err(SyncLinkError::BadKey);
            }
            opened
        };
        self.delivered.store(true, Ordering::Release);
        Ok(opened)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(fill: u8) -> Vec<u8> {
        vec![fill; 32]
    }

    fn seal(sync_key: u8, conversation: &str, device: &str, seq: u64, body: &[u8]) -> Vec<u8> {
        sync_seal_segment(
            key(sync_key),
            conversation.into(),
            device.into(),
            seq,
            body.to_vec(),
        )
        .unwrap()
    }

    fn open(
        sync_key: u8,
        conversation: &str,
        device: &str,
        seq: u64,
        sealed: Vec<u8>,
    ) -> Option<Vec<u8>> {
        let route = sync_route(key(sync_key), conversation.into(), device.into()).unwrap();
        let opened = sync_open_segment(
            key(sync_key),
            route.conversation_tag,
            route.device_tag,
            seq,
            sealed,
        )?;
        assert_eq!(opened.conversation, conversation);
        assert_eq!(opened.device, device);
        Some(opened.plaintext)
    }

    #[test]
    fn a_route_hides_the_ids_and_is_stable_per_key() {
        let route = sync_route(key(7), "c1".into(), "Pat's iPhone".into()).unwrap();
        assert_eq!(route.conversation_tag.len(), 64);
        assert!(!route.device_tag.contains("iPhone"));
        assert_ne!(route.conversation_tag, route.device_tag);
        assert_eq!(
            sync_route(key(7), "c1".into(), "Pat's iPhone".into()),
            Some(route.clone())
        );
        assert_ne!(
            sync_route(key(8), "c1".into(), "Pat's iPhone".into())
                .unwrap()
                .conversation_tag,
            route.conversation_tag
        );
        let same_value = sync_route(key(7), "x".into(), "x".into()).unwrap();
        assert_ne!(same_value.conversation_tag, same_value.device_tag);
    }

    #[test]
    fn a_segment_whose_inner_ids_disagree_with_its_route_is_refused() {
        let k = [7u8; 32];
        let route = route_for(&k, "c1", "dev-a");
        let inner = framed(&[b"c2", b"dev-a", b"x"]);
        let sealed = seal_random(&segment_key(&k, &route), &segment_aad(&route, 1), inner).unwrap();
        assert_eq!(
            sync_open_segment(
                k.to_vec(),
                route.conversation_tag,
                route.device_tag,
                1,
                sealed
            ),
            None
        );
    }

    #[test]
    fn a_space_id_is_stable_hex_and_differs_by_key() {
        let a = sync_space_id(key(7)).unwrap();
        assert_eq!(a.len(), 64);
        assert!(a
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()));
        assert_eq!(sync_space_id(key(7)).unwrap(), a);
        assert_ne!(sync_space_id(key(8)).unwrap(), a);
        assert_eq!(sync_space_id(vec![7; 16]), None);
    }

    #[test]
    fn a_segment_opens_with_the_same_key_and_routing() {
        let sealed = seal(7, "c1", "dev-a", 4, b"hello");
        assert!(!sealed.windows(5).any(|w| w == b"hello"));
        assert_eq!(open(7, "c1", "dev-a", 4, sealed), Some(b"hello".to_vec()));
    }

    #[test]
    fn a_segment_refuses_another_key_or_moved_routing() {
        let sealed = seal(7, "c1", "dev-a", 4, b"hello");
        assert_eq!(open(8, "c1", "dev-a", 4, sealed.clone()), None);
        assert_eq!(open(7, "c2", "dev-a", 4, sealed.clone()), None);
        assert_eq!(open(7, "c1", "dev-b", 4, sealed.clone()), None);
        assert_eq!(open(7, "c1", "dev-a", 5, sealed.clone()), None);
        let mut tampered = sealed.clone();
        let last = tampered.len() - 1;
        tampered[last] ^= 1;
        assert_eq!(open(7, "c1", "dev-a", 4, tampered), None);
        let mut nonce_moved = sealed;
        nonce_moved[0] ^= 1;
        assert_eq!(open(7, "c1", "dev-a", 4, nonce_moved), None);
        assert_eq!(open(7, "c1", "dev-a", 4, vec![0; 5]), None);
    }

    #[test]
    fn a_nul_in_a_field_cannot_move_a_segment_to_another_route() {
        let sealed = seal(7, "a\0b", "c", 1, b"x");
        assert_eq!(open(7, "a", "b\0c", 1, sealed), None);
    }

    #[test]
    fn resealing_the_same_seq_never_repeats_a_ciphertext() {
        let first = seal(7, "c1", "dev-a", 1, b"same");
        let second = seal(7, "c1", "dev-a", 1, b"same");
        assert_ne!(first, second);
        assert_ne!(first[..NONCE_LEN], second[..NONCE_LEN]);
        assert_eq!(open(7, "c1", "dev-a", 1, second), Some(b"same".to_vec()));
    }

    #[test]
    fn two_devices_seal_under_different_keys() {
        let a = segment_key(&[7; 32], &route_for(&[7; 32], "c1", "dev-a"));
        let b = segment_key(&[7; 32], &route_for(&[7; 32], "c1", "dev-b"));
        let sealed = seal_random(&a, b"", b"x".to_vec()).unwrap();
        assert!(open_random(&b, b"", &sealed).is_none());
        assert!(open_random(&a, b"", &sealed).is_some());
    }

    #[test]
    fn a_short_key_is_refused_rather_than_padded() {
        assert_eq!(
            sync_seal_segment(vec![1; 16], "c".into(), "d".into(), 1, vec![1]),
            None
        );
    }

    fn holder() -> SyncLink {
        SyncLink::from_secret(SyncLinkRole::Holder, [0x11; 32])
    }

    fn joiner() -> SyncLink {
        SyncLink::from_secret(SyncLinkRole::Joiner, [0x22; 32])
    }

    fn linked() -> (SyncLink, SyncLink, String, String) {
        let (h, j) = (holder(), joiner());
        let commitment = j.commitment().unwrap();
        let on_joiner = j.accept_holder(h.public_key().unwrap()).unwrap();
        let on_holder = h
            .accept_joiner(j.public_key().unwrap(), commitment)
            .unwrap();
        (h, j, on_holder, on_joiner)
    }

    #[test]
    fn both_devices_show_the_same_code_and_move_the_key() {
        let (h, j, on_holder, on_joiner) = linked();
        assert_eq!(on_holder, on_joiner);
        assert_eq!(on_holder.len(), 6);
        let wrapped = h.wrap(key(0x5a)).unwrap();
        assert_eq!(j.unwrap(wrapped), Ok(key(0x5a)));
    }

    #[test]
    fn the_phase_advances_through_the_handshake() {
        let (h, j) = (holder(), joiner());
        assert_eq!(h.phase(), SyncLinkPhase::Unbound);
        assert_eq!(j.phase(), SyncLinkPhase::Committed);
        let commitment = j.commitment().unwrap();
        j.accept_holder(h.public_key().unwrap()).unwrap();
        h.accept_joiner(j.public_key().unwrap(), commitment)
            .unwrap();
        assert_eq!(h.phase(), SyncLinkPhase::Bound);
        assert_eq!(j.phase(), SyncLinkPhase::Bound);
        let wrapped = h.wrap(key(0x5a)).unwrap();
        assert_eq!(h.phase(), SyncLinkPhase::Wrapped);
        j.unwrap(wrapped).unwrap();
        assert_eq!(j.phase(), SyncLinkPhase::Wrapped);
    }

    #[test]
    fn a_step_out_of_order_names_the_fault() {
        assert_eq!(holder().wrap(key(0x5a)), Err(SyncLinkError::WrongStep));
        assert_eq!(joiner().unwrap(vec![0; 60]), Err(SyncLinkError::WrongStep));
        assert_eq!(joiner().wrap(key(0x5a)), Err(SyncLinkError::WrongRole));
        assert_eq!(holder().commitment(), Err(SyncLinkError::WrongRole));
        assert_eq!(joiner().public_key(), Err(SyncLinkError::WrongStep));
    }

    #[test]
    fn a_fresh_link_mints_its_own_secret() {
        let a = sync_link_new(SyncLinkRole::Holder).unwrap();
        let b = sync_link_new(SyncLinkRole::Holder).unwrap();
        assert_ne!(a.public_key(), b.public_key());
        assert_eq!(a.role(), SyncLinkRole::Holder);
    }

    #[test]
    fn the_joiner_hides_its_key_until_the_holder_has_sent_one() {
        let (h, j) = (holder(), joiner());
        assert_eq!(j.public_key(), Err(SyncLinkError::WrongStep));
        assert!(j.commitment().is_ok());
        assert_eq!(h.commitment(), Err(SyncLinkError::WrongRole));
        j.accept_holder(h.public_key().unwrap()).unwrap();
        assert!(j.public_key().is_ok());
    }

    #[test]
    fn a_key_chosen_after_the_commitment_never_shows_a_code_on_the_holder() {
        let commitment = joiner().commitment().unwrap();
        for fill in 0x30..0x40 {
            let relay = SyncLink::from_secret(SyncLinkRole::Holder, [fill; 32]);
            assert_eq!(
                holder().accept_joiner(relay.public_key().unwrap(), commitment.clone()),
                Err(SyncLinkError::BadCommitment)
            );
        }
    }

    #[test]
    fn a_link_binds_one_peer_and_wraps_only_to_it() {
        let (h, _j, _, _) = linked();
        let other = SyncLink::from_secret(SyncLinkRole::Joiner, [0x44; 32]);
        let other_commitment = other.commitment().unwrap();
        other.accept_holder(h.public_key().unwrap()).unwrap();
        assert_eq!(
            h.accept_joiner(other.public_key().unwrap(), other_commitment),
            Err(SyncLinkError::WrongStep)
        );
        let wrapped = h.wrap(key(0x5a)).unwrap();
        assert_eq!(other.unwrap(wrapped), Err(SyncLinkError::BadKey));
    }

    #[test]
    fn a_link_refuses_to_wrap_before_it_is_bound() {
        assert_eq!(holder().wrap(key(0x5a)), Err(SyncLinkError::WrongStep));
        assert_eq!(joiner().unwrap(vec![0; 60]), Err(SyncLinkError::WrongStep));
    }

    #[test]
    fn each_role_refuses_the_other_roles_calls() {
        let (h, j, _, _) = linked();
        assert_eq!(j.wrap(key(0x5a)), Err(SyncLinkError::WrongRole));
        assert_eq!(
            h.unwrap(h.wrap(key(0x5a)).unwrap()),
            Err(SyncLinkError::WrongRole)
        );
        assert_eq!(
            holder().accept_holder(joiner_public()),
            Err(SyncLinkError::WrongRole)
        );
    }

    fn joiner_public() -> Vec<u8> {
        PublicKey::from(&StaticSecret::from([0x22; 32]))
            .as_bytes()
            .to_vec()
    }

    #[test]
    fn a_short_or_low_order_peer_key_is_refused() {
        assert_eq!(
            joiner().accept_holder(vec![1; 31]),
            Err(SyncLinkError::BadKey)
        );
        assert_eq!(
            joiner().accept_holder(vec![0; 32]),
            Err(SyncLinkError::BadKey)
        );
    }

    fn plain(count: u64, size: usize) -> Vec<SyncPlainSegment> {
        (1..=count)
            .map(|seq| SyncPlainSegment {
                seq,
                plaintext: vec![b'x'; size],
            })
            .collect()
    }

    #[test]
    fn a_push_seals_each_event_so_it_opens_under_its_route() {
        let push = sync_seal_push(key(3), "c1".into(), "dev".into(), plain(3, 4)).unwrap();
        assert_eq!(push.batches.len(), 1);
        let batch = &push.batches[0];
        let body: serde_json::Value = serde_json::from_str(&batch.body).unwrap();
        let rows = body["segments"].as_array().unwrap();
        assert_eq!(rows.len(), 3);
        for (row, segment) in rows.iter().zip(&batch.segments) {
            assert_eq!(row["conversation"], push.route.conversation_tag.as_str());
            assert_eq!(row["device"], push.route.device_tag.as_str());
            assert_eq!(row["seq"], segment.seq);
            assert_eq!(
                open(3, "c1", "dev", segment.seq, segment.sealed.clone()),
                Some(b"xxxx".to_vec())
            );
        }
    }

    #[test]
    fn a_push_splits_at_the_segment_count_and_the_byte_budget() {
        let counted = sync_seal_push(key(3), "c1".into(), "dev".into(), plain(1_001, 1)).unwrap();
        let sizes: Vec<usize> = counted.batches.iter().map(|b| b.segments.len()).collect();
        assert_eq!(sizes, vec![500, 500, 1]);

        let large = sync_seal_push(key(3), "c1".into(), "dev".into(), plain(5, 300_000)).unwrap();
        assert!(large.batches.len() > 1);
        assert!(large
            .batches
            .iter()
            .all(|batch| batch.body.len() <= SYNC_BATCH_MAX_BYTES));
        let seqs: Vec<u64> = large
            .batches
            .iter()
            .flat_map(|batch| batch.segments.iter().map(|s| s.seq))
            .collect();
        assert_eq!(seqs, vec![1, 2, 3, 4, 5]);
    }

    #[test]
    fn an_empty_push_has_no_batch_and_a_short_key_has_no_push() {
        let push = sync_seal_push(key(3), "c1".into(), "dev".into(), Vec::new()).unwrap();
        assert!(push.batches.is_empty());
        assert!(sync_seal_push(vec![1; 3], "c1".into(), "dev".into(), plain(1, 1)).is_none());
    }

    #[test]
    fn only_a_404_sends_the_client_back_to_one_post_per_segment() {
        assert!(sync_batch_route_missing(404));
        for status in [200, 201, 400, 401, 403, 405, 413, 500, 507] {
            assert!(!sync_batch_route_missing(status));
        }
    }
}
