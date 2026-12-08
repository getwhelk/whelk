use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bytes::Bytes;
use http_body_util::{BodyExt, StreamBody};
use hyper::body::{Body, Frame};
use tokio::sync::watch;
use tokio_stream::wrappers::ReceiverStream;

use crate::http::ResponseBody;
use crate::lock::LockRecover;

pub const RETENTION: Duration = Duration::from_secs(10 * 60);
pub const MAX_TURN_BYTES: usize = 16 * 1024 * 1024;
pub const MAX_HELD_BYTES: usize = 64 * 1024 * 1024;
pub const MAX_HELD_TURNS: usize = 256;

type TurnKey = (String, String);

pub struct HeldTurns {
    limits: Limits,
    turns: Mutex<HashMap<TurnKey, Arc<Held>>>,
}

#[derive(Clone, Copy)]
struct Limits {
    retention: Duration,
    turn_bytes: usize,
    held_bytes: usize,
    turns: usize,
}

struct Held {
    started: Instant,
    bytes: Mutex<Vec<u8>>,
    progress: watch::Sender<Progress>,
    cancel: tokio::sync::Notify,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Progress {
    len: usize,
    ended: Option<Instant>,
    dropped: bool,
}

impl Held {
    fn progress(&self) -> Progress {
        *self.progress.borrow()
    }

    fn expired(&self, retention: Duration) -> bool {
        let progress = self.progress();
        progress.dropped || progress.ended.is_some_and(|at| at.elapsed() > retention)
    }
}

impl Default for HeldTurns {
    fn default() -> Self {
        Self::with_limits(RETENTION, MAX_TURN_BYTES, MAX_HELD_BYTES, MAX_HELD_TURNS)
    }
}

impl HeldTurns {
    pub fn with_limits(
        retention: Duration,
        turn_bytes: usize,
        held_bytes: usize,
        turns: usize,
    ) -> Self {
        HeldTurns {
            limits: Limits {
                retention,
                turn_bytes,
                held_bytes,
                turns,
            },
            turns: Mutex::new(HashMap::new()),
        }
    }

    pub fn caller_key(bearer: Option<&str>) -> String {
        whelk_core::sha256::hex_digest(bearer.unwrap_or_default().as_bytes())
    }

    pub fn admit(self: &Arc<Self>, caller: String, turn: String) -> Option<Admitted> {
        let key = (caller, turn);
        let held = self.admit_key(key.clone())?;
        Some(Admitted {
            turns: Arc::clone(self),
            key,
            held,
        })
    }

    pub fn resume(&self, caller: &str, turn: &str, since: usize) -> Option<ResponseBody> {
        let key = (caller.to_string(), turn.to_string());
        let held = {
            let mut turns = self.turns.lock_recover();
            turns.retain(|_, held| !held.expired(self.limits.retention));
            turns.get(&key).cloned()?
        };
        (since <= held.progress().len).then(|| follow(held, since))
    }

    pub fn cancel(&self, caller: &str, turn: &str) -> bool {
        let key = (caller.to_string(), turn.to_string());
        let Some(held) = self.turns.lock_recover().remove(&key) else {
            return false;
        };
        held.cancel.notify_one();
        true
    }

    fn admit_key(&self, key: TurnKey) -> Option<Arc<Held>> {
        let mut turns = self.turns.lock_recover();
        turns.retain(|_, held| !held.expired(self.limits.retention));
        if turns.contains_key(&key) {
            return None;
        }
        while turns.len() >= self.limits.turns || self.held_bytes(&turns) >= self.limits.held_bytes
        {
            let oldest = turns
                .iter()
                .filter(|(_, held)| held.progress().ended.is_some())
                .min_by_key(|(_, held)| held.started)
                .map(|(key, _)| key.clone())?;
            turns.remove(&oldest);
        }
        let (progress, _) = watch::channel(Progress {
            len: 0,
            ended: None,
            dropped: false,
        });
        let held = Arc::new(Held {
            started: Instant::now(),
            bytes: Mutex::new(Vec::new()),
            progress,
            cancel: tokio::sync::Notify::new(),
        });
        turns.insert(key, Arc::clone(&held));
        Some(held)
    }

    fn held_bytes(&self, turns: &HashMap<TurnKey, Arc<Held>>) -> usize {
        turns.values().map(|held| held.progress().len).sum()
    }

    fn forget(&self, key: &TurnKey, held: &Arc<Held>) {
        let mut turns = self.turns.lock_recover();
        if turns
            .get(key)
            .is_some_and(|current| Arc::ptr_eq(current, held))
        {
            turns.remove(key);
        }
    }

    async fn pump<B>(&self, held: &Held, mut upstream: B)
    where
        B: Body<Data = Bytes> + Unpin,
        B::Error: std::fmt::Display,
    {
        loop {
            let frame = tokio::select! {
                frame = upstream.frame() => frame,
                _ = held.cancel.notified() => {
                    held.progress.send_modify(|progress| progress.dropped = true);
                    return;
                }
            };
            let chunk = match frame {
                Some(Ok(frame)) => match frame.into_data() {
                    Ok(data) => data,
                    Err(_) => continue,
                },
                Some(Err(err)) => {
                    crate::log_warn!("a held chat answer stopped upstream: {err}");
                    break;
                }
                None => break,
            };
            let len = {
                let mut bytes = held.bytes.lock_recover();
                if bytes.len() + chunk.len() > self.limits.turn_bytes {
                    crate::log_warn!(
                        "a held chat answer passed {} bytes, so this server stopped holding it",
                        self.limits.turn_bytes
                    );
                    held.progress
                        .send_modify(|progress| progress.dropped = true);
                    return;
                }
                bytes.extend_from_slice(&chunk);
                bytes.len()
            };
            held.progress.send_modify(|progress| progress.len = len);
        }
        held.progress
            .send_modify(|progress| progress.ended = Some(Instant::now()));
    }
}

pub struct Admitted {
    turns: Arc<HeldTurns>,
    key: TurnKey,
    held: Arc<Held>,
}

impl Admitted {
    pub fn hold<B>(self, upstream: B) -> ResponseBody
    where
        B: Body<Data = Bytes> + Send + Unpin + 'static,
        B::Error: std::fmt::Display,
    {
        let Admitted { turns, key, held } = self;
        let pump = Arc::clone(&held);
        tokio::spawn(async move {
            turns.pump(&pump, upstream).await;
            if pump.progress().dropped {
                turns.forget(&key, &pump);
            }
        });
        follow(held, 0)
    }
}

fn follow(held: Arc<Held>, since: usize) -> ResponseBody {
    let (send, receive) = tokio::sync::mpsc::channel::<Result<Frame<Bytes>, std::io::Error>>(8);
    tokio::spawn(async move {
        let mut progress = held.progress.subscribe();
        let mut offset = since;
        loop {
            let now = *progress.borrow_and_update();
            if now.dropped {
                let _ = send
                    .send(Err(std::io::Error::other(
                        "this server stopped holding the answer",
                    )))
                    .await;
                return;
            }
            if offset < now.len {
                let chunk = Bytes::copy_from_slice(&held.bytes.lock_recover()[offset..now.len]);
                offset = now.len;
                if send.send(Ok(Frame::data(chunk))).await.is_err() {
                    return;
                }
                continue;
            }
            if now.ended.is_some() || progress.changed().await.is_err() {
                return;
            }
        }
    });
    StreamBody::new(ReceiverStream::new(receive)).boxed()
}

#[cfg(test)]
mod tests {
    use super::*;

    type Chunk = Result<Frame<Bytes>, std::io::Error>;
    type Feed = tokio::sync::mpsc::Sender<Chunk>;
    type Upstream = StreamBody<ReceiverStream<Chunk>>;

    fn upstream() -> (Feed, Upstream) {
        let (send, receive) = tokio::sync::mpsc::channel(16);
        (send, StreamBody::new(ReceiverStream::new(receive)))
    }

    async fn say(feed: &Feed, text: &str) {
        feed.send(Ok(Frame::data(Bytes::from(text.to_string()))))
            .await
            .expect("the pump is listening");
    }

    async fn read_all(body: ResponseBody) -> String {
        let bytes = body.collect().await.expect("a whole body").to_bytes();
        String::from_utf8(bytes.to_vec()).expect("text")
    }

    async fn settle() {
        for _ in 0..20 {
            tokio::task::yield_now().await;
        }
    }

    #[tokio::test]
    async fn the_answer_keeps_filling_after_the_reader_drops_and_resumes_by_offset() {
        let turns = Arc::new(HeldTurns::default());
        let (feed, body) = upstream();
        let live = turns
            .admit("caller".into(), "t-1".into())
            .expect("admitted")
            .hold(body);
        say(&feed, "data: one\n\n").await;
        settle().await;
        drop(live);

        say(&feed, "data: two\n\n").await;
        say(&feed, "data: [DONE]\n\n").await;
        drop(feed);
        settle().await;

        let rest = turns.resume("caller", "t-1", 11).expect("still held");
        assert_eq!(read_all(rest).await, "data: two\n\ndata: [DONE]\n\n");
    }

    #[tokio::test]
    async fn a_cancelled_answer_stops_reading_the_upstream_and_is_gone() {
        let turns = Arc::new(HeldTurns::default());
        let (feed, body) = upstream();
        let live = turns
            .admit("c".into(), "t-1".into())
            .expect("admitted")
            .hold(body);
        say(&feed, "data: one\n\n").await;
        settle().await;

        assert!(!turns.cancel("other", "t-1"), "only the caller cancels");
        assert!(turns.cancel("c", "t-1"));
        settle().await;

        assert!(feed.is_closed(), "the upstream connection is dropped");
        assert!(live.collect().await.is_err());
        assert!(turns.resume("c", "t-1", 0).is_none());
    }

    #[tokio::test]
    async fn another_credential_cannot_read_the_answer() {
        let turns = Arc::new(HeldTurns::default());
        let (feed, body) = upstream();
        let _live = turns
            .admit(HeldTurns::caller_key(Some("mine")), "t-1".into())
            .expect("admitted")
            .hold(body);
        say(&feed, "data: secret\n\n").await;
        drop(feed);
        settle().await;

        assert!(turns
            .resume(&HeldTurns::caller_key(Some("theirs")), "t-1", 0)
            .is_none());
        assert!(turns
            .resume(&HeldTurns::caller_key(Some("mine")), "t-1", 0)
            .is_some());
    }

    #[tokio::test]
    async fn an_ended_answer_is_gone_after_the_retention() {
        let turns = Arc::new(HeldTurns::with_limits(Duration::ZERO, 1024, 4096, 4));
        let (feed, body) = upstream();
        let _live = turns
            .admit("c".into(), "t-1".into())
            .expect("admitted")
            .hold(body);
        say(&feed, "data: x\n\n").await;
        drop(feed);
        settle().await;
        tokio::time::sleep(Duration::from_millis(5)).await;

        assert!(turns.resume("c", "t-1", 0).is_none());
    }

    #[tokio::test]
    async fn an_answer_over_the_turn_cap_is_not_held() {
        let turns = Arc::new(HeldTurns::with_limits(RETENTION, 8, 4096, 4));
        let (feed, body) = upstream();
        let live = turns
            .admit("c".into(), "t-1".into())
            .expect("admitted")
            .hold(body);
        say(&feed, "data: far too long\n\n").await;
        settle().await;

        assert!(
            live.collect().await.is_err(),
            "the reader is told the hold stopped"
        );
        assert!(turns.resume("c", "t-1", 0).is_none());
    }

    #[tokio::test]
    async fn a_full_server_evicts_the_oldest_ended_answer_and_never_a_running_one() {
        let turns = Arc::new(HeldTurns::with_limits(RETENTION, 1024, 4096, 2));
        let (ended, body) = upstream();
        let _a = turns
            .admit("c".into(), "a".into())
            .expect("admitted")
            .hold(body);
        drop(ended);
        let (_running, body) = upstream();
        let _b = turns
            .admit("c".into(), "b".into())
            .expect("admitted")
            .hold(body);
        settle().await;

        assert!(turns.admit("c".into(), "c".into()).is_some());
        assert!(turns.resume("c", "a", 0).is_none());
        assert!(turns.resume("c", "b", 0).is_some());
        assert!(
            turns.admit("c".into(), "d".into()).is_none(),
            "two running answers fill the server, so a third is passed through unheld"
        );
    }
}
