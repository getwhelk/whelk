use std::sync::{Arc, Mutex};
use std::time::Duration;

use whelk_core::event::{SessionEvent, ToolCallId, ToolCallOutput};

use crate::lock::LockRecover;
use crate::session::Session;

pub const FLUSH_EVERY: Duration = Duration::from_millis(250);

#[derive(Clone, Default)]
pub struct LiveOutput {
    pending: Arc<Mutex<Vec<u8>>>,
}

impl LiveOutput {
    pub fn sink(&self) -> whelk_tools::OutputSink {
        let pending = self.pending.clone();
        whelk_tools::OutputSink(Arc::new(move |bytes: &[u8]| {
            pending.lock_recover().extend_from_slice(bytes)
        }))
    }

    pub fn take(&self, finished: bool) -> Option<String> {
        let mut pending = self.pending.lock_recover();
        let end = match std::str::from_utf8(&pending) {
            Ok(_) => pending.len(),
            Err(e) if e.error_len().is_none() && !finished => e.valid_up_to(),
            Err(_) => pending.len(),
        };
        if end == 0 {
            return None;
        }
        let chunk: Vec<u8> = pending.drain(..end).collect();
        Some(String::from_utf8_lossy(&chunk).into_owned())
    }

    pub fn emit(&self, session: &Session, tool_call_id: &ToolCallId, finished: bool) {
        if let Some(text) = self.take(finished) {
            session.emit(SessionEvent::ToolCallOutput(ToolCallOutput {
                tool_call_id: tool_call_id.clone(),
                text,
            }));
        }
    }

    pub fn spawn_flusher(&self, session: Arc<Session>, tool_call_id: ToolCallId) -> Flusher {
        let live = self.clone();
        Flusher(Some(tokio::spawn(async move {
            let mut every = tokio::time::interval(FLUSH_EVERY);
            loop {
                every.tick().await;
                live.emit(&session, &tool_call_id, false);
            }
        })))
    }

    pub async fn finish(&self, mut flusher: Flusher, session: &Session, tool_call_id: &ToolCallId) {
        if let Some(handle) = flusher.0.take() {
            handle.abort();
            let _ = handle.await;
        }
        self.emit(session, tool_call_id, true);
    }
}

pub struct Flusher(Option<tokio::task::JoinHandle<()>>);

impl Drop for Flusher {
    fn drop(&mut self) {
        if let Some(handle) = self.0.take() {
            handle.abort();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fed(bytes: &[u8]) -> LiveOutput {
        let live = LiveOutput::default();
        (live.sink().0)(bytes);
        live
    }

    #[test]
    fn a_take_drains_what_arrived() {
        let live = fed(b"one\ntwo\n");
        assert_eq!(live.take(false).as_deref(), Some("one\ntwo\n"));
        assert_eq!(live.take(false), None);
    }

    #[test]
    fn a_character_split_across_reads_waits_for_its_second_half() {
        let e_acute = "é".as_bytes();
        let live = fed(&[b'a', e_acute[0]]);
        assert_eq!(live.take(false).as_deref(), Some("a"));
        (live.sink().0)(&e_acute[1..]);
        assert_eq!(live.take(false).as_deref(), Some("é"));
    }

    #[test]
    fn the_last_take_flushes_an_incomplete_character_as_a_replacement() {
        let live = fed(&[b'a', 0xC3]);
        assert_eq!(live.take(true).as_deref(), Some("a\u{FFFD}"));
    }
}
