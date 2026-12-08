use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::Instant;

use bytes::Bytes;
use hyper::body::{Body, Frame, SizeHint};

use crate::lock::LockRecover;
use crate::log::Request;

pub struct Facts {
    pub record: Request,
    pub started: Instant,
    written: bool,
}

pub type Shared = Arc<Mutex<Facts>>;

tokio::task_local! {
    static FACTS: Shared;
}

pub fn start(method: &str, route: String) -> Shared {
    Arc::new(Mutex::new(Facts {
        record: Request {
            caller: "anonymous".into(),
            method: method.to_string(),
            route,
            ..Request::default()
        },
        started: Instant::now(),
        written: false,
    }))
}

pub async fn scope<F: std::future::Future>(facts: Shared, work: F) -> F::Output {
    FACTS.scope(facts, work).await
}

pub fn current() -> Option<Shared> {
    FACTS.try_with(Arc::clone).ok()
}

pub fn note(change: impl FnOnce(&mut Request)) {
    if let Some(facts) = current() {
        change(&mut facts.lock_recover().record);
    }
}

pub fn note_error(value: &serde_json::Value) {
    let message = match value.get("error") {
        Some(serde_json::Value::String(text)) => Some(text.clone()),
        Some(error) => error
            .get("message")
            .and_then(serde_json::Value::as_str)
            .map(str::to_string),
        None => None,
    };
    if let Some(message) = message {
        note(|record| record.error = Some(message));
    }
}

fn finish(facts: &Shared, ended: bool) {
    let mut facts = facts.lock_recover();
    if facts.written {
        return;
    }
    facts.written = true;
    facts.record.ended = ended;
    facts.record.duration_ms = facts.started.elapsed().as_millis() as u64;
    crate::log::request(&facts.record);
}

pub struct Logged<B> {
    inner: B,
    facts: Shared,
    length: Option<u64>,
    sent: u64,
}

impl<B: Body> Logged<B> {
    pub fn new(inner: B, facts: Shared, status: u16) -> Self {
        facts.lock_recover().record.status = status;
        let length = inner.size_hint().exact();
        Logged {
            inner,
            facts,
            length,
            sent: 0,
        }
    }
}

impl<B> Logged<B> {
    fn all_sent(&self) -> bool {
        self.length.is_some_and(|length| self.sent >= length)
    }
}

impl<B: Body<Data = Bytes> + Unpin> Body for Logged<B> {
    type Data = Bytes;
    type Error = B::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, B::Error>>> {
        let polled = Pin::new(&mut self.inner).poll_frame(cx);
        match &polled {
            Poll::Ready(None) => finish(&self.facts, true),
            Poll::Ready(Some(Err(_))) => finish(&self.facts, false),
            Poll::Ready(Some(Ok(frame))) => {
                let size = frame.data_ref().map_or(0, |data| data.len() as u64);
                self.sent += size;
                if self.inner.is_end_stream() || self.all_sent() {
                    finish(&self.facts, true);
                }
            }
            Poll::Pending => {}
        }
        polled
    }

    fn is_end_stream(&self) -> bool {
        self.inner.is_end_stream()
    }

    fn size_hint(&self) -> SizeHint {
        self.inner.size_hint()
    }
}

impl<B> Drop for Logged<B> {
    fn drop(&mut self) {
        let ended = self.all_sent();
        finish(&self.facts, ended);
    }
}

const USAGE_SCAN_LIMIT: usize = 1024 * 1024;

pub struct Usage<B> {
    inner: B,
    facts: Option<Shared>,
    line: Vec<u8>,
    whole: Vec<u8>,
    first_byte: bool,
    found: bool,
}

impl<B> Usage<B> {
    pub fn new(inner: B) -> Self {
        Usage {
            inner,
            facts: current(),
            line: Vec::new(),
            whole: Vec::new(),
            first_byte: false,
            found: false,
        }
    }

    fn saw(&mut self, bytes: &[u8]) {
        let Some(facts) = self.facts.clone() else {
            return;
        };
        if !self.first_byte && !bytes.is_empty() {
            self.first_byte = true;
            let mut facts = facts.lock_recover();
            facts.record.ttft_ms = Some(facts.started.elapsed().as_millis() as u64);
        }
        if self.whole.len() < USAGE_SCAN_LIMIT {
            self.whole.extend_from_slice(bytes);
        }
        for byte in bytes {
            if *byte == b'\n' {
                let line = std::mem::take(&mut self.line);
                self.scan(&line);
            } else if self.line.len() < USAGE_SCAN_LIMIT {
                self.line.push(*byte);
            }
        }
    }

    fn scan(&mut self, line: &[u8]) {
        let text = String::from_utf8_lossy(line);
        let text = text.trim();
        let text = text.strip_prefix("data:").map(str::trim).unwrap_or(text);
        if !text.contains("\"usage\"") {
            return;
        }
        if let Ok(value) = serde_json::from_str::<serde_json::Value>(text) {
            self.take_usage(&value);
        }
    }

    fn take_usage(&mut self, value: &serde_json::Value) {
        let Some(usage) = value.get("usage").filter(|usage| usage.is_object()) else {
            return;
        };
        let count = |names: &[&str]| {
            names
                .iter()
                .find_map(|name| usage.get(*name).and_then(serde_json::Value::as_u64))
        };
        let tokens_in = count(&["prompt_tokens", "input_tokens"]);
        let tokens_out = count(&["completion_tokens", "output_tokens"]);
        if tokens_in.is_none() && tokens_out.is_none() {
            return;
        }
        self.found = true;
        if let Some(facts) = &self.facts {
            let mut facts = facts.lock_recover();
            facts.record.tokens_in = tokens_in.or(facts.record.tokens_in);
            facts.record.tokens_out = tokens_out.or(facts.record.tokens_out);
        }
    }

    fn ended(&mut self) {
        if !self.line.is_empty() {
            let line = std::mem::take(&mut self.line);
            self.scan(&line);
        }
        if !self.found {
            if let Ok(value) = serde_json::from_slice::<serde_json::Value>(&self.whole) {
                self.take_usage(&value);
            }
        }
        self.whole = Vec::new();
    }
}

impl<B: Body<Data = Bytes> + Unpin> Body for Usage<B> {
    type Data = Bytes;
    type Error = B::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, B::Error>>> {
        let polled = Pin::new(&mut self.inner).poll_frame(cx);
        match &polled {
            Poll::Ready(Some(Ok(frame))) => {
                if let Some(data) = frame.data_ref() {
                    let data = data.clone();
                    self.saw(&data);
                }
                if self.inner.is_end_stream() {
                    self.ended();
                }
            }
            Poll::Ready(None) => self.ended(),
            _ => {}
        }
        polled
    }

    fn is_end_stream(&self) -> bool {
        self.inner.is_end_stream()
    }

    fn size_hint(&self) -> SizeHint {
        self.inner.size_hint()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use http_body_util::{BodyExt, Full, StreamBody};

    type Chunk = Result<Frame<Bytes>, std::convert::Infallible>;
    type Chunks = StreamBody<tokio_stream::Iter<std::vec::IntoIter<Chunk>>>;

    fn chunks(parts: &[&str]) -> Chunks {
        let frames: Vec<Chunk> = parts
            .iter()
            .map(|part| Ok(Frame::data(Bytes::from(part.to_string()))))
            .collect();
        StreamBody::new(tokio_stream::iter(frames))
    }

    async fn drained<B: Body<Data = Bytes> + Unpin>(body: B)
    where
        B::Error: std::fmt::Debug,
    {
        let _ = body.collect().await.unwrap();
    }

    #[tokio::test]
    async fn a_streamed_answer_gives_its_tokens_and_its_first_byte() {
        let facts = start("POST", "/v1/chat/completions".into());
        scope(facts.clone(), async {
            drained(Usage::new(chunks(&[
                "data: {\"choices\":[{\"delta\":{\"content\":\"hi\"}}]}\n\nda",
                "ta: {\"choices\":[],\"usage\":{\"prompt_tokens\":12,\"completion_tokens\":3}}\n\n",
                "data: [DONE]\n\n",
            ])))
            .await;
        })
        .await;
        let record = facts.lock_recover().record.clone();
        assert_eq!(record.tokens_in, Some(12));
        assert_eq!(record.tokens_out, Some(3));
        assert!(record.ttft_ms.is_some());
    }

    #[tokio::test]
    async fn a_held_answer_gives_its_tokens_after_its_reader_drops() {
        let facts = start("POST", "/v1/chat/completions".into());
        let turns = Arc::new(crate::held_turn::HeldTurns::default());
        let live = scope(facts.clone(), async {
            turns
                .admit("caller".into(), "t-1".into())
                .expect("admitted")
                .hold(Usage::new(chunks(&[
                    "data: {\"choices\":[{\"delta\":{\"content\":\"hi\"}}]}\n\n",
                    "data: {\"choices\":[],\"usage\":{\"prompt_tokens\":12,\"completion_tokens\":3}}\n\n",
                    "data: [DONE]\n\n",
                ])))
        })
        .await;
        drop(live);
        for _ in 0..50 {
            tokio::task::yield_now().await;
        }
        let record = facts.lock_recover().record.clone();
        assert_eq!(record.tokens_in, Some(12));
        assert_eq!(record.tokens_out, Some(3));
        assert!(record.ttft_ms.is_some());
    }

    #[tokio::test]
    async fn a_whole_answer_gives_its_tokens() {
        let facts = start("POST", "/v1/embeddings".into());
        scope(facts.clone(), async {
            drained(Usage::new(Full::new(Bytes::from(
                "{\"data\":[],\"usage\":{\"prompt_tokens\":7,\"total_tokens\":7}}",
            ))))
            .await;
        })
        .await;
        let record = facts.lock_recover().record.clone();
        assert_eq!(record.tokens_in, Some(7));
        assert_eq!(record.tokens_out, None);
    }

    #[tokio::test]
    async fn a_body_read_to_its_end_is_written_once_as_ended() {
        let facts = start("GET", "/app".into());
        let logged = Logged::new(chunks(&["{}"]), facts.clone(), 200);
        drained(logged).await;
        let facts = facts.lock_recover();
        assert!(facts.written);
        assert!(facts.record.ended);
        assert_eq!(facts.record.status, 200);
    }

    #[tokio::test]
    async fn a_body_of_known_length_sent_whole_is_ended_though_never_polled_to_its_end() {
        let facts = start("GET", "/backups/paired/app/one.sealed".into());
        let mut logged = Logged::new(Full::new(Bytes::from("abc")), facts.clone(), 200);
        let _ = logged.frame().await;
        drop(logged);
        assert!(facts.lock_recover().record.ended);
    }

    #[tokio::test]
    async fn a_body_dropped_before_its_end_is_written_as_not_ended() {
        let facts = start("GET", "/session/a/events".into());
        drop(Logged::new(chunks(&["a", "b"]), facts.clone(), 200));
        let facts = facts.lock_recover();
        assert!(facts.written);
        assert!(!facts.record.ended);
    }

    #[test]
    fn an_error_body_names_what_failed() {
        let facts = start("POST", "/v1/chat/completions".into());
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        rt.block_on(scope(facts.clone(), async {
            note_error(&serde_json::json!({ "error": { "message": "no upstream answered" } }));
        }));
        assert_eq!(
            facts.lock_recover().record.error.as_deref(),
            Some("no upstream answered")
        );
    }
}
