use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::runner::CompleteOut;
use crate::types::ChatMessage;

/// A content-addressed store of chat generations. It keys each generation by
/// the model id, the item id, the exact messages sent, and the sampling, so a
/// re-run that changes only a grader or a criterion reuses the generation and
/// pays no model call again. A change to the model, the item, or the sampling
/// gives a new key, so only the affected entries regenerate (WHK-1550). The
/// store holds the model's reply to a private prompt, so it lives under the
/// corpus root, outside any git tree, with the same 0700/0600 modes as the
/// rest of the corpus.
pub struct GenCache {
    dir: PathBuf,
    model: String,
}

fn set_mode(path: &Path, mode: u32) {
    if let Ok(meta) = std::fs::metadata(path) {
        let mut perms = meta.permissions();
        perms.set_mode(mode);
        let _ = std::fs::set_permissions(path, perms);
    }
}

impl GenCache {
    pub fn new(dir: PathBuf, model: &str) -> Self {
        let _ = std::fs::create_dir_all(&dir);
        set_mode(&dir, 0o700);
        GenCache {
            dir,
            model: model.to_string(),
        }
    }

    pub fn key(&self, item_id: &str, messages: &[ChatMessage]) -> String {
        let mut hasher = Sha256::new();
        hasher.update(self.model.as_bytes());
        hasher.update([0]);
        hasher.update(item_id.as_bytes());
        hasher.update([0]);
        hasher.update(
            serde_json::to_string(messages)
                .unwrap_or_default()
                .as_bytes(),
        );
        hasher.update(b"\0temperature=0");
        hasher
            .finalize()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    }

    fn path(&self, item_id: &str, messages: &[ChatMessage]) -> PathBuf {
        self.dir
            .join(format!("{}.json", self.key(item_id, messages)))
    }

    pub fn get(&self, item_id: &str, messages: &[ChatMessage]) -> Option<CompleteOut> {
        let text = std::fs::read_to_string(self.path(item_id, messages)).ok()?;
        let value: serde_json::Value = serde_json::from_str(&text).ok()?;
        let content = value
            .get("content")
            .and_then(|c| c.as_str())
            .map(str::to_string);
        Some(CompleteOut {
            content,
            tool_calls: None,
        })
    }

    pub fn put(&self, item_id: &str, messages: &[ChatMessage], out: &CompleteOut) {
        let value = serde_json::json!({
            "model": self.model,
            "itemId": item_id,
            "content": out.content,
        });
        let path = self.path(item_id, messages);
        if std::fs::write(&path, serde_json::to_string(&value).unwrap_or_default()).is_ok() {
            set_mode(&path, 0o600);
        }
    }

    /// Read from the cache, or call `complete` and store the result. A cache
    /// miss or a model error leaves no entry behind.
    pub fn complete_cached<F>(
        &self,
        item_id: &str,
        messages: &[ChatMessage],
        complete: F,
    ) -> Result<CompleteOut, String>
    where
        F: FnOnce() -> Result<CompleteOut, String>,
    {
        if let Some(hit) = self.get(item_id, messages) {
            return Ok(hit);
        }
        let fresh = complete()?;
        self.put(item_id, messages, &fresh);
        Ok(fresh)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn messages(text: &str) -> Vec<ChatMessage> {
        vec![ChatMessage::text("user", text)]
    }

    fn out(content: &str) -> CompleteOut {
        CompleteOut {
            content: Some(content.to_string()),
            tool_calls: None,
        }
    }

    #[test]
    fn a_second_call_with_the_same_inputs_reads_from_the_cache() {
        let dir = tempfile::tempdir().unwrap();
        let cache = GenCache::new(dir.path().to_path_buf(), "m1");
        let msgs = messages("hello");

        let mut calls = 0;
        let first = cache
            .complete_cached("item-1", &msgs, || {
                calls += 1;
                Ok(out("hi"))
            })
            .unwrap();
        assert_eq!(first.content.as_deref(), Some("hi"));
        assert_eq!(calls, 1);

        let second = cache
            .complete_cached("item-1", &msgs, || {
                calls += 1;
                Ok(out("SHOULD NOT RUN"))
            })
            .unwrap();
        assert_eq!(
            second.content.as_deref(),
            Some("hi"),
            "the cached reply, not a new call"
        );
        assert_eq!(calls, 1, "the second call did not reach the model");
    }

    #[test]
    fn the_model_the_item_and_the_messages_each_change_the_key() {
        let dir = tempfile::tempdir().unwrap();
        let m1 = GenCache::new(dir.path().to_path_buf(), "m1");
        let m2 = GenCache::new(dir.path().to_path_buf(), "m2");
        let base = m1.key("item-1", &messages("a"));
        assert_ne!(
            base,
            m2.key("item-1", &messages("a")),
            "model changes the key"
        );
        assert_ne!(
            base,
            m1.key("item-2", &messages("a")),
            "item changes the key"
        );
        assert_ne!(
            base,
            m1.key("item-1", &messages("b")),
            "messages change the key"
        );
        assert_eq!(
            base,
            m1.key("item-1", &messages("a")),
            "same inputs, same key"
        );
    }

    #[test]
    fn a_miss_for_one_item_does_not_disturb_another() {
        let dir = tempfile::tempdir().unwrap();
        let cache = GenCache::new(dir.path().to_path_buf(), "m1");
        cache.put("item-1", &messages("a"), &out("one"));
        assert_eq!(
            cache
                .get("item-1", &messages("a"))
                .unwrap()
                .content
                .as_deref(),
            Some("one")
        );
        assert!(cache.get("item-2", &messages("a")).is_none());
        assert!(cache.get("item-1", &messages("b")).is_none());
    }
}
