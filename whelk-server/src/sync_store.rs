use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ring::rand::{SecureRandom, SystemRandom};
use serde::{Deserialize, Serialize};

use crate::lock::LockRecover;

pub const MAX_SEALED_CHARS: usize = 700_000;
pub const MAX_PAGE: usize = 500;
pub const PAGE_BYTES: u64 = 8 * 1024 * 1024;
pub const LINK_LIFETIME: Duration = Duration::from_secs(600);
pub const MAX_OPEN_LINKS: usize = 256;
pub const MAX_LINK_DATA_CHARS: usize = 512;
pub const LINK_SLOTS: [&str; 4] = ["commitment", "holder", "joiner", "wrapped"];
const LINK_ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
const LINK_ID_LEN: usize = 8;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Segment {
    pub conversation: String,
    pub device: String,
    pub seq: u64,
    pub sealed: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredSegment {
    pub cursor: u64,
    #[serde(flatten)]
    pub segment: Segment,
}

pub fn valid_space(space: &str) -> bool {
    valid_tag(space)
}

fn valid_tag(tag: &str) -> bool {
    tag.len() == 64 && tag.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn valid_base64(text: &str) -> bool {
    !text.is_empty()
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'='))
}

pub fn segment_problem(segment: &Segment) -> Option<&'static str> {
    if !valid_tag(&segment.conversation) {
        return Some("conversation must be the 64 hex character tag that sync_route derives");
    }
    if !valid_tag(&segment.device) {
        return Some("device must be the 64 hex character tag that sync_route derives");
    }
    if segment.sealed.len() > MAX_SEALED_CHARS || !valid_base64(&segment.sealed) {
        return Some("sealed must be base64 of at most 700000 characters");
    }
    None
}

#[derive(Debug, PartialEq, Eq)]
pub enum StoreError {
    Io,
    Full,
    Held,
}

impl StoreError {
    pub fn sentence(&self) -> &'static str {
        match self {
            StoreError::Io => "the server could not read or write its sync store. The operator can find the reason in the server log",
            StoreError::Full => "the sync store on this server is full. The operator can raise WHELK_SYNC_MAX_BYTES or free disk space",
            StoreError::Held => "another Whelk Server process holds this sync store. The operator must stop it or give this server its own WHELK_SYNC_ROOT",
        }
    }
}

fn io_failure(what: String) -> StoreError {
    crate::log_warn!("sync store: {what}");
    StoreError::Io
}

struct Index {
    offsets: Vec<u64>,
    end: u64,
}

#[derive(Default)]
struct StoreState {
    lock: Option<std::fs::File>,
    used: u64,
    spaces: HashMap<String, Index>,
    wakers: HashMap<String, Arc<tokio::sync::Notify>>,
}

#[derive(Clone)]
pub struct SyncStore {
    root: PathBuf,
    max_bytes: Option<u64>,
    state: Arc<Mutex<StoreState>>,
}

impl SyncStore {
    pub fn from_env() -> Self {
        let root = std::env::var("WHELK_SYNC_ROOT")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(default_root);
        let max_bytes = std::env::var("WHELK_SYNC_MAX_BYTES")
            .ok()
            .filter(|v| !v.trim().is_empty())
            .and_then(|v| match v.trim().parse() {
                Ok(max) => Some(max),
                Err(_) => {
                    crate::log_warn!(
                        "WHELK_SYNC_MAX_BYTES is {v:?}, which is not a whole number of bytes, so the sync store has no limit. Write the limit in bytes, for example 10000000000"
                    );
                    None
                }
            });
        SyncStore::with_root(root).max_bytes(max_bytes)
    }

    pub fn with_root(root: impl Into<PathBuf>) -> Self {
        SyncStore {
            root: root.into(),
            max_bytes: None,
            state: Arc::new(Mutex::new(StoreState::default())),
        }
    }

    pub fn max_bytes(mut self, max_bytes: Option<u64>) -> Self {
        self.max_bytes = max_bytes;
        self
    }

    fn path(&self, space: &str) -> PathBuf {
        self.root.join(format!("{space}.jsonl"))
    }

    fn shown(&self) -> String {
        self.root.join("<space>.jsonl").display().to_string()
    }

    fn open_root(&self, state: &mut StoreState) -> Result<(), StoreError> {
        if state.lock.is_some() {
            return Ok(());
        }
        make_private_dir(&self.root)
            .map_err(|err| io_failure(format!("{} cannot be made: {err}", self.root.display())))?;
        let lock_path = self.root.join(".lock");
        let lock = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&lock_path)
            .map_err(|err| {
                io_failure(format!("{} cannot be opened: {err}", lock_path.display()))
            })?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(std::fs::TryLockError::WouldBlock) => {
                crate::log_warn!(
                    "sync store: {} is held by another process",
                    lock_path.display()
                );
                return Err(StoreError::Held);
            }
            Err(std::fs::TryLockError::Error(err)) => {
                return Err(io_failure(format!(
                    "{} cannot be locked: {err}. The filesystem must support file locks",
                    lock_path.display()
                )));
            }
        }
        state.used = self.used_bytes()?;
        state.lock = Some(lock);
        Ok(())
    }

    fn used_bytes(&self) -> Result<u64, StoreError> {
        let entries = std::fs::read_dir(&self.root).map_err(|err| {
            io_failure(format!("{} cannot be listed: {err}", self.root.display()))
        })?;
        let mut used = 0;
        for entry in entries.flatten() {
            if entry.path().extension().is_some_and(|ext| ext == "jsonl") {
                used += entry.metadata().map(|m| m.len()).unwrap_or(0);
            }
        }
        Ok(used)
    }

    pub fn active(&self) -> Result<bool, StoreError> {
        let entries = match std::fs::read_dir(&self.root) {
            Ok(entries) => entries,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(false),
            Err(err) => {
                return Err(io_failure(format!(
                    "{} cannot be listed: {err}",
                    self.root.display()
                )))
            }
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().is_some_and(|ext| ext == "jsonl")
                && entry.metadata().map(|m| m.len() > 0).unwrap_or(false)
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn scan(&self, space: &str) -> Result<Option<Index>, StoreError> {
        let path = self.path(space);
        let shown = self.shown();
        let file = match std::fs::File::open(&path) {
            Ok(file) => file,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(err) => return Err(io_failure(format!("{} cannot be read: {err}", shown))),
        };
        let mut reader = BufReader::new(file);
        let mut offsets = Vec::new();
        let mut end = 0u64;
        let mut line = Vec::new();
        loop {
            line.clear();
            let read = reader
                .read_until(b'\n', &mut line)
                .map_err(|err| io_failure(format!("{} cannot be read: {err}", shown)))?;
            if read == 0 {
                break;
            }
            if line.last() != Some(&b'\n') {
                crate::log_warn!(
                    "sync store: {} ended with {read} bytes of a line that was never written in full. They are cut off",
                    shown
                );
                std::fs::OpenOptions::new()
                    .write(true)
                    .open(&path)
                    .and_then(|file| file.set_len(end))
                    .map_err(|err| io_failure(format!("{} cannot be repaired: {err}", shown)))?;
                break;
            }
            offsets.push(end);
            end += read as u64;
        }
        Ok(Some(Index { offsets, end }))
    }

    fn index<'a>(
        &self,
        state: &'a mut StoreState,
        space: &str,
    ) -> Result<Option<&'a mut Index>, StoreError> {
        if !state.spaces.contains_key(space) {
            match self.scan(space)? {
                Some(index) => {
                    state.spaces.insert(space.to_string(), index);
                }
                None => return Ok(None),
            }
        }
        Ok(state.spaces.get_mut(space))
    }

    pub fn append(&self, space: &str, segment: Segment) -> Result<u64, StoreError> {
        self.append_batch(space, vec![segment])
            .map(|cursors| cursors[0])
    }

    /// The signal a waiting reader of `space` awaits. The store wakes it as soon
    /// as new ciphertext lands, so a device learns of a change in the time one
    /// request takes, not on a poll. The waker holds no segment and no key.
    pub fn waker(&self, space: &str) -> Arc<tokio::sync::Notify> {
        let mut state = self.state.lock_recover();
        state.wakers.entry(space.to_string()).or_default().clone()
    }

    fn wake(&self, state: &mut StoreState, space: &str) {
        if let Some(notify) = state.wakers.get(space) {
            notify.notify_waiters();
        }
    }

    pub fn append_batch(
        &self,
        space: &str,
        segments: Vec<Segment>,
    ) -> Result<Vec<u64>, StoreError> {
        let mut state = self.state.lock_recover();
        self.open_root(&mut state)?;
        let path = self.path(space);
        let shown = self.shown();
        let created = self.index(&mut state, space)?.is_none();
        let first = state
            .spaces
            .get(space)
            .map_or(0, |index| index.offsets.len()) as u64;
        let mut lines = String::new();
        let mut ends = Vec::with_capacity(segments.len());
        for (offset, segment) in segments.into_iter().enumerate() {
            let cursor = first + offset as u64;
            let line = serde_json::to_string(&StoredSegment { cursor, segment })
                .map_err(|err| io_failure(format!("a segment cannot be written as JSON: {err}")))?;
            lines.push_str(&line);
            lines.push('\n');
            ends.push(lines.len() as u64);
        }
        let len = lines.len() as u64;
        if self.max_bytes.is_some_and(|max| state.used + len > max) {
            return Err(StoreError::Full);
        }
        let mut file = open_private_append(&path)
            .map_err(|err| io_failure(format!("{} cannot be opened: {err}", shown)))?;
        let at = state.spaces.get(space).map_or(0, |index| index.end);
        let written = file
            .write_all(lines.as_bytes())
            .and_then(|()| file.sync_data());
        if let Err(err) = written {
            if file.set_len(at).is_err() {
                state.spaces.remove(space);
            }
            return Err(io_failure(format!("{} cannot be written: {err}", shown)));
        }
        let index = state.spaces.entry(space.to_string()).or_insert(Index {
            offsets: Vec::new(),
            end: 0,
        });
        let mut start = at;
        for end in &ends {
            index.offsets.push(start);
            start = at + end;
        }
        index.end = at + len;
        state.used += len;
        if created {
            sync_dir(&self.root).map_err(|err| {
                io_failure(format!("{} cannot be flushed: {err}", self.root.display()))
            })?;
        }
        self.wake(&mut state, space);
        Ok((first..first + ends.len() as u64).collect())
    }

    pub fn since(
        &self,
        space: &str,
        since: u64,
        limit: usize,
    ) -> Result<(Vec<StoredSegment>, u64), StoreError> {
        let (start, stop, next) = {
            let mut state = self.state.lock_recover();
            self.open_root(&mut state)?;
            let Some(index) = self.index(&mut state, space)? else {
                return Ok((Vec::new(), 0));
            };
            let total = index.offsets.len();
            let Some(first) = usize::try_from(since).ok().filter(|i| *i < total) else {
                return Ok((Vec::new(), since.min(total as u64)));
            };
            let start = index.offsets[first];
            let mut last = first;
            while last + 1 < total
                && last + 1 - first < limit.clamp(1, MAX_PAGE)
                && index.offsets[last + 1] - start < PAGE_BYTES
            {
                last += 1;
            }
            let stop = index.offsets.get(last + 1).copied().unwrap_or(index.end);
            (start, stop, (last + 1) as u64)
        };
        let path = self.path(space);
        let shown = self.shown();
        let mut file = std::fs::File::open(&path)
            .map_err(|err| io_failure(format!("{} cannot be read: {err}", shown)))?;
        let mut bytes = vec![0u8; (stop - start) as usize];
        file.seek(SeekFrom::Start(start))
            .and_then(|_| file.read_exact(&mut bytes))
            .map_err(|err| io_failure(format!("{} cannot be read: {err}", shown)))?;
        let page = bytes
            .split(|b| *b == b'\n')
            .filter(|line| !line.is_empty())
            .map(|line| {
                serde_json::from_slice::<StoredSegment>(line).map_err(|err| {
                    io_failure(format!(
                        "{} holds a line that is not a segment: {err}. The file is left as it is",
                        shown
                    ))
                })
            })
            .collect::<Result<Vec<_>, StoreError>>()?;
        Ok((page, next))
    }
}

#[cfg(unix)]
fn make_private_dir(path: &std::path::Path) -> std::io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(path)
}

#[cfg(not(unix))]
fn make_private_dir(path: &std::path::Path) -> std::io::Result<()> {
    std::fs::create_dir_all(path)
}

#[cfg(unix)]
fn sync_dir(path: &std::path::Path) -> std::io::Result<()> {
    std::fs::File::open(path)?.sync_all()
}

#[cfg(not(unix))]
fn sync_dir(_path: &std::path::Path) -> std::io::Result<()> {
    Ok(())
}

#[cfg(unix)]
fn open_private_append(path: &std::path::Path) -> std::io::Result<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .open(path)
}

#[cfg(not(unix))]
fn open_private_append(path: &std::path::Path) -> std::io::Result<std::fs::File> {
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
}

fn default_root() -> PathBuf {
    std::env::var("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("."))
        .join(".whelk")
        .join("sync")
}

#[derive(Debug, PartialEq, Eq)]
pub enum LinkError {
    Unknown,
    Full,
    UnknownSlot,
    OutOfOrder,
    AlreadyWritten,
    BadData,
    NoRandom,
}

impl LinkError {
    pub fn sentence(&self) -> &'static str {
        match self {
            LinkError::Unknown => "this link does not exist or has expired. Start the link again on the device that holds the sync key",
            LinkError::Full => "this server has too many open links. Wait ten minutes, then try again",
            LinkError::UnknownSlot => "the slot must be commitment, holder, joiner or wrapped",
            LinkError::OutOfOrder => "this step comes too early. The link steps go commitment, holder, joiner, wrapped",
            LinkError::AlreadyWritten => "this step of the link is already written. Start the link again",
            LinkError::BadData => "data must be base64 of at most 512 characters",
            LinkError::NoRandom => "the server could not make a random link id. Try again",
        }
    }
}

struct Link {
    created: Instant,
    slots: [Option<String>; 4],
}

#[derive(Clone, Default)]
pub struct LinkRelay {
    links: Arc<Mutex<HashMap<String, Link>>>,
}

fn slot_index(slot: &str) -> Result<usize, LinkError> {
    LINK_SLOTS
        .iter()
        .position(|name| *name == slot)
        .ok_or(LinkError::UnknownSlot)
}

impl LinkRelay {
    fn open_links(&self, now: Instant) -> std::sync::MutexGuard<'_, HashMap<String, Link>> {
        let mut links = self.links.lock_recover();
        links.retain(|_, link| now.duration_since(link.created) < LINK_LIFETIME);
        links
    }

    pub fn create(&self, now: Instant) -> Result<String, LinkError> {
        let mut links = self.open_links(now);
        if links.len() >= MAX_OPEN_LINKS {
            return Err(LinkError::Full);
        }
        let id = loop {
            let mut bytes = [0u8; LINK_ID_LEN];
            SystemRandom::new()
                .fill(&mut bytes)
                .map_err(|_| LinkError::NoRandom)?;
            let id: String = bytes
                .iter()
                .map(|b| LINK_ALPHABET[(b & 31) as usize] as char)
                .collect();
            if !links.contains_key(&id) {
                break id;
            }
        };
        links.insert(
            id.clone(),
            Link {
                created: now,
                slots: Default::default(),
            },
        );
        Ok(id)
    }

    pub fn put(&self, id: &str, slot: &str, data: &str, now: Instant) -> Result<(), LinkError> {
        let index = slot_index(slot)?;
        if data.len() > MAX_LINK_DATA_CHARS || !valid_base64(data) {
            return Err(LinkError::BadData);
        }
        let mut links = self.open_links(now);
        let link = links.get_mut(id).ok_or(LinkError::Unknown)?;
        if link.slots[index].is_some() {
            return Err(LinkError::AlreadyWritten);
        }
        if index > 0 && link.slots[index - 1].is_none() {
            return Err(LinkError::OutOfOrder);
        }
        link.slots[index] = Some(data.to_string());
        Ok(())
    }

    pub fn get(&self, id: &str, slot: &str, now: Instant) -> Result<Option<String>, LinkError> {
        let index = slot_index(slot)?;
        let links = self.open_links(now);
        let link = links.get(id).ok_or(LinkError::Unknown)?;
        Ok(link.slots[index].clone())
    }

    pub fn close(&self, id: &str, now: Instant) -> bool {
        self.open_links(now).remove(id).is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SPACE: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    const CONVERSATION: &str = "1111111111111111111111111111111111111111111111111111111111111111";
    const DEVICE: &str = "2222222222222222222222222222222222222222222222222222222222222222";

    fn segment(seq: u64) -> Segment {
        Segment {
            conversation: CONVERSATION.into(),
            device: DEVICE.into(),
            seq,
            sealed: "AAAA".into(),
        }
    }

    fn once_released<T>(mut op: impl FnMut() -> Result<T, StoreError>) -> Result<T, StoreError> {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            match op() {
                Err(StoreError::Held) if std::time::Instant::now() < deadline => {
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                other => return other,
            }
        }
    }

    fn root() -> PathBuf {
        use std::sync::atomic::{AtomicU64, Ordering};
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        std::env::temp_dir().join(format!(
            "whelk-sync-test-{}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ))
    }

    fn seqs(page: &[StoredSegment]) -> Vec<u64> {
        page.iter().map(|s| s.segment.seq).collect()
    }

    #[test]
    fn active_is_false_until_a_space_holds_a_segment() {
        let root = root();
        let store = SyncStore::with_root(&root);
        assert!(!store.active().unwrap());
        store.append(SPACE, segment(1)).unwrap();
        assert!(store.active().unwrap());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn segments_come_back_in_cursor_order_from_any_point() {
        let root = root();
        let store = SyncStore::with_root(&root);
        for seq in 1..=3 {
            assert_eq!(store.append(SPACE, segment(seq)).unwrap(), seq - 1);
        }
        let (all, next) = store.since(SPACE, 0, 100).unwrap();
        assert_eq!(seqs(&all), [1, 2, 3]);
        assert_eq!(next, 3);
        let (tail, next) = store.since(SPACE, 2, 100).unwrap();
        assert_eq!(tail[0].cursor, 2);
        assert_eq!(next, 3);
        let (none, next) = store.since(SPACE, 3, 100).unwrap();
        assert!(none.is_empty());
        assert_eq!(next, 3);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_batch_takes_the_next_cursors_in_order_and_reads_back_after_a_reopen() {
        let root = root();
        let store = SyncStore::with_root(&root);
        store.append(SPACE, segment(1)).unwrap();
        let cursors = store
            .append_batch(SPACE, (2..=4).map(segment).collect())
            .unwrap();
        assert_eq!(cursors, [1, 2, 3]);
        assert_eq!(store.append(SPACE, segment(5)).unwrap(), 4);
        let (page, next) = store.since(SPACE, 2, 10).unwrap();
        assert_eq!(seqs(&page), [3, 4, 5]);
        assert_eq!(next, 5);
        drop(store);
        let reopened = SyncStore::with_root(&root);
        let (all, _) = once_released(|| reopened.since(SPACE, 0, 10)).unwrap();
        assert_eq!(seqs(&all), [1, 2, 3, 4, 5]);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_reopened_store_reads_from_the_offsets_it_scanned() {
        let root = root();
        let store = SyncStore::with_root(&root);
        for seq in 1..=3 {
            store.append(SPACE, segment(seq)).unwrap();
        }
        drop(store);
        let reopened = SyncStore::with_root(&root);
        let (page, next) = once_released(|| reopened.since(SPACE, 1, 10)).unwrap();
        assert_eq!(page[0].cursor, 1);
        assert_eq!(seqs(&page), [2, 3]);
        assert_eq!(next, 3);
        assert_eq!(reopened.append(SPACE, segment(4)).unwrap(), 3);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_line_cut_off_by_a_crash_is_removed_and_the_space_keeps_working() {
        let root = root();
        let store = SyncStore::with_root(&root);
        store.append(SPACE, segment(1)).unwrap();
        drop(store);
        let path = root.join(format!("{SPACE}.jsonl"));
        let mut file = std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap();
        file.write_all(b"{\"cursor\":1,\"conver").unwrap();
        let reopened = SyncStore::with_root(&root);
        assert_eq!(
            once_released(|| reopened.append(SPACE, segment(2))).unwrap(),
            1
        );
        let (page, _) = reopened.since(SPACE, 0, 10).unwrap();
        assert_eq!(seqs(&page), [1, 2]);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_page_stops_at_the_count_limit_and_at_the_byte_budget() {
        let root = root();
        let store = SyncStore::with_root(&root);
        for seq in 0..5 {
            store.append(SPACE, segment(seq)).unwrap();
        }
        let (page, next) = store.since(SPACE, 0, 2).unwrap();
        assert_eq!(page.len(), 2);
        assert_eq!(next, 2);
        let big = "A".repeat(MAX_SEALED_CHARS);
        for seq in 5..20 {
            store
                .append(
                    SPACE,
                    Segment {
                        sealed: big.clone(),
                        ..segment(seq)
                    },
                )
                .unwrap();
        }
        let (page, next) = store.since(SPACE, 5, MAX_PAGE).unwrap();
        assert!(
            page.len() < 15,
            "{} segments of 700 KB fit one page",
            page.len()
        );
        assert!(!page.is_empty());
        assert_eq!(next, 5 + page.len() as u64);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_read_of_an_unknown_space_or_past_the_end_answers_the_end() {
        let root = root();
        let store = SyncStore::with_root(&root);
        store.append(SPACE, segment(1)).unwrap();
        assert_eq!(store.since(SPACE, 9, 10).unwrap(), (Vec::new(), 1));
        let unknown = "f".repeat(64);
        assert_eq!(store.since(&unknown, 0, 10).unwrap(), (Vec::new(), 0));
        assert!(!store.state.lock_recover().spaces.contains_key(&unknown));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn concurrent_appends_get_distinct_cursors_and_all_read_back() {
        let root = root();
        let store = SyncStore::with_root(&root);
        let threads: Vec<_> = (0..8)
            .map(|t| {
                let store = store.clone();
                std::thread::spawn(move || {
                    (0..10)
                        .map(|i| store.append(SPACE, segment(t * 10 + i)).unwrap())
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        let mut cursors: Vec<u64> = threads
            .into_iter()
            .flat_map(|t| t.join().unwrap())
            .collect();
        cursors.sort();
        assert_eq!(cursors, (0..80).collect::<Vec<_>>());
        let (page, _) = store.since(SPACE, 0, MAX_PAGE).unwrap();
        assert_eq!(page.len(), 80);
        assert!(page.iter().enumerate().all(|(i, s)| s.cursor == i as u64));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_full_store_refuses_the_write_and_keeps_what_it_has() {
        let root = root();
        let store = SyncStore::with_root(&root).max_bytes(Some(300));
        store.append(SPACE, segment(1)).unwrap();
        assert_eq!(store.append(SPACE, segment(2)), Err(StoreError::Full));
        let (page, _) = store.since(SPACE, 0, 10).unwrap();
        assert_eq!(seqs(&page), [1]);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_second_store_on_the_same_root_is_refused() {
        let root = root();
        let first = SyncStore::with_root(&root);
        first.append(SPACE, segment(1)).unwrap();
        let second = SyncStore::with_root(&root);
        assert_eq!(second.append(SPACE, segment(2)), Err(StoreError::Held));
        drop(first);
        assert!(once_released(|| second.append(SPACE, segment(2))).is_ok());
        let _ = std::fs::remove_dir_all(root);
    }

    #[cfg(unix)]
    #[test]
    fn the_store_directory_and_files_are_private() {
        use std::os::unix::fs::PermissionsExt;
        let root = root();
        let store = SyncStore::with_root(&root);
        store.append(SPACE, segment(1)).unwrap();
        let mode = |p: &std::path::Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&root), 0o700);
        assert_eq!(mode(&root.join(format!("{SPACE}.jsonl"))), 0o600);
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn a_waiter_wakes_as_soon_as_a_segment_lands() {
        let root = root();
        let store = SyncStore::with_root(&root);
        let notify = store.waker(SPACE);
        let notified = notify.notified();
        tokio::pin!(notified);
        notified.as_mut().enable();
        let appender = store.clone();
        tokio::task::spawn_blocking(move || appender.append(SPACE, segment(1)).unwrap())
            .await
            .unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(2), notified)
            .await
            .expect("the append wakes the waiter at once");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_space_is_64_lowercase_hex() {
        assert!(valid_space(SPACE));
        assert!(!valid_space(&SPACE.to_uppercase()));
        assert!(!valid_space("../etc"));
        assert!(!valid_space(&SPACE[..63]));
    }

    #[test]
    fn a_segment_with_a_bad_field_is_refused() {
        assert_eq!(segment_problem(&segment(1)), None);
        let named = Segment {
            device: "Pat's iPhone".into(),
            ..segment(1)
        };
        assert!(segment_problem(&named).is_some());
        let not_base64 = Segment {
            sealed: "not base64!".into(),
            ..segment(1)
        };
        assert!(segment_problem(&not_base64).is_some());
    }

    #[test]
    fn link_steps_go_in_order_and_each_is_written_once() {
        let relay = LinkRelay::default();
        let now = Instant::now();
        let id = relay.create(now).unwrap();
        assert_eq!(id.len(), LINK_ID_LEN);
        assert_eq!(
            relay.put(&id, "holder", "AA", now),
            Err(LinkError::OutOfOrder)
        );
        relay.put(&id, "commitment", "AA", now).unwrap();
        assert_eq!(
            relay.put(&id, "commitment", "BB", now),
            Err(LinkError::AlreadyWritten)
        );
        assert_eq!(
            relay.get(&id, "commitment", now).unwrap().as_deref(),
            Some("AA")
        );
        assert_eq!(relay.get(&id, "holder", now).unwrap(), None);
        relay.put(&id, "holder", "BB", now).unwrap();
        relay.put(&id, "joiner", "CC", now).unwrap();
        relay.put(&id, "wrapped", "DD", now).unwrap();
        assert!(relay.close(&id, now));
        assert_eq!(relay.get(&id, "wrapped", now), Err(LinkError::Unknown));
    }

    #[test]
    fn a_link_expires() {
        let relay = LinkRelay::default();
        let now = Instant::now();
        let id = relay.create(now).unwrap();
        let later = now + LINK_LIFETIME;
        assert_eq!(relay.get(&id, "commitment", later), Err(LinkError::Unknown));
    }

    #[test]
    fn a_link_refuses_bad_slots_and_data() {
        let relay = LinkRelay::default();
        let now = Instant::now();
        let id = relay.create(now).unwrap();
        assert_eq!(
            relay.put(&id, "other", "AA", now),
            Err(LinkError::UnknownSlot)
        );
        assert_eq!(
            relay.put(&id, "commitment", "no!", now),
            Err(LinkError::BadData)
        );
        let long = "A".repeat(MAX_LINK_DATA_CHARS + 1);
        assert_eq!(
            relay.put(&id, "commitment", &long, now),
            Err(LinkError::BadData)
        );
    }

    #[test]
    fn the_relay_refuses_new_links_when_full() {
        let relay = LinkRelay::default();
        let now = Instant::now();
        for _ in 0..MAX_OPEN_LINKS {
            relay.create(now).unwrap();
        }
        assert_eq!(relay.create(now), Err(LinkError::Full));
        assert!(relay.create(now + LINK_LIFETIME).is_ok());
    }
}
