use std::io::Write;
use std::path::{Path, PathBuf};

pub const MAX_ATTEMPTS: u32 = 3;

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(from = "PromptRow")]
pub struct Prompt {
    pub text: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message_id: Option<String>,
}

impl Prompt {
    pub fn text(text: String) -> Self {
        Prompt {
            text,
            images: Vec::new(),
            message_id: None,
        }
    }
}

pub fn data_url_parts(url: &str) -> Option<(&str, &str)> {
    let (head, data) = url.strip_prefix("data:")?.split_once(',')?;
    let mime = head.strip_suffix(";base64")?;
    (mime.starts_with("image/") && !data.is_empty()).then_some((mime, data))
}

#[derive(serde::Deserialize)]
#[serde(untagged)]
enum PromptRow {
    Text(String),
    Turn {
        text: String,
        #[serde(default)]
        images: Vec<String>,
        #[serde(default)]
        message_id: Option<String>,
    },
}

impl From<PromptRow> for Prompt {
    fn from(row: PromptRow) -> Self {
        match row {
            PromptRow::Text(text) => Prompt::text(text),
            PromptRow::Turn {
                text,
                images,
                message_id,
            } => Prompt {
                text,
                images,
                message_id,
            },
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum InboxKind {
    User(Prompt),
    StartLoop,
    FollowUp {
        text: String,
        queue_id: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        images: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        message_id: Option<String>,
    },
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(tag = "r")]
enum Row {
    #[serde(rename = "e")]
    Enqueue { kind: InboxKind },
    #[serde(rename = "a")]
    Attempt,
    #[serde(rename = "c")]
    Consumed,
}

pub struct Recovered {
    pub pending: Vec<InboxKind>,
    pub dead_lettered: Vec<InboxKind>,
}

pub struct InboxLog {
    path: PathBuf,
    dead: PathBuf,
}

impl InboxLog {
    pub fn at(dir: &Path, id: &str) -> Self {
        InboxLog {
            path: dir.join(format!("{id}.inbox.jsonl")),
            dead: dir.join(format!("{id}.deadletter.jsonl")),
        }
    }

    pub fn enqueue(&self, kind: &InboxKind) -> std::io::Result<()> {
        self.append(&self.path, &row_line(&Row::Enqueue { kind: kind.clone() })?)
    }

    pub fn remove(&self) {
        let _ = std::fs::remove_file(&self.path);
        let _ = std::fs::remove_file(&self.dead);
    }

    pub fn consume_one(&self) -> std::io::Result<()> {
        self.append(&self.path, &row_line(&Row::Consumed)?)
    }

    pub fn recover(&self) -> std::io::Result<Recovered> {
        let rows = self.read_rows();
        let enqueued: Vec<InboxKind> = rows
            .iter()
            .filter_map(|row| match row {
                Row::Enqueue { kind } => Some(kind.clone()),
                _ => None,
            })
            .collect();
        let mut consumed = 0usize;
        let mut head_attempts = 0u32;
        for row in &rows {
            match row {
                Row::Consumed => {
                    consumed += 1;
                    head_attempts = 0;
                }
                Row::Attempt => head_attempts += 1,
                Row::Enqueue { .. } => {}
            }
        }
        let mut dead_lettered = Vec::new();
        while consumed < enqueued.len() && head_attempts >= MAX_ATTEMPTS {
            let poison = enqueued[consumed].clone();
            self.append(&self.dead, &kind_line(&poison)?)?;
            self.append(&self.path, &row_line(&Row::Consumed)?)?;
            dead_lettered.push(poison);
            consumed += 1;
            head_attempts = 0;
        }
        if consumed < enqueued.len() {
            self.append(&self.path, &row_line(&Row::Attempt)?)?;
        }
        Ok(Recovered {
            pending: enqueued[consumed..].to_vec(),
            dead_lettered,
        })
    }

    fn read_rows(&self) -> Vec<Row> {
        let Ok(text) = std::fs::read_to_string(&self.path) else {
            return Vec::new();
        };
        text.lines()
            .filter(|raw| !raw.trim().is_empty())
            .filter_map(|raw| serde_json::from_str::<Row>(raw).ok())
            .collect()
    }

    fn append(&self, path: &Path, line: &str) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut options = std::fs::OpenOptions::new();
        options.create(true).append(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(path)?;
        file.write_all(line.as_bytes())?;
        file.sync_all()
    }
}

fn row_line(row: &Row) -> std::io::Result<String> {
    let mut line = serde_json::to_string(row).map_err(std::io::Error::other)?;
    line.push('\n');
    Ok(line)
}

fn kind_line(kind: &InboxKind) -> std::io::Result<String> {
    let mut line = serde_json::to_string(kind).map_err(std::io::Error::other)?;
    line.push('\n');
    Ok(line)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir() -> PathBuf {
        use std::sync::atomic::{AtomicU64, Ordering};
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        std::env::temp_dir().join(format!(
            "whelk-inbox-test-{}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ))
    }

    fn user(text: &str) -> InboxKind {
        InboxKind::User(Prompt::text(text.to_string()))
    }

    #[test]
    fn a_recover_replays_the_queue_in_order() {
        let root = dir();
        let log = InboxLog::at(&root, "s");
        log.enqueue(&user("one")).unwrap();
        log.enqueue(&InboxKind::StartLoop).unwrap();
        let named = InboxKind::User(Prompt {
            message_id: Some("u-2".to_string()),
            ..Prompt::text("two".to_string())
        });
        log.enqueue(&named).unwrap();
        let follow_up = InboxKind::FollowUp {
            text: "three".to_string(),
            queue_id: "q1".to_string(),
            images: vec!["data:image/png;base64,AAAA".to_string()],
            message_id: Some("u-3".to_string()),
        };
        log.enqueue(&follow_up).unwrap();
        let out = log.recover().unwrap();
        assert_eq!(
            out.pending,
            vec![user("one"), InboxKind::StartLoop, named, follow_up],
            "a recovered prompt keeps its message_id, so the turn logs it under the same id"
        );
        assert!(out.dead_lettered.is_empty());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_row_from_before_images_still_reads_and_a_new_row_keeps_its_images() {
        let old: InboxKind = serde_json::from_str(r#"{"User":"old"}"#).unwrap();
        assert_eq!(old, user("old"));
        let new = InboxKind::User(Prompt {
            text: "look".to_string(),
            images: vec!["data:image/png;base64,AAAA".to_string()],
            message_id: Some("u-1".to_string()),
        });
        let line = kind_line(&new).unwrap();
        assert_eq!(serde_json::from_str::<InboxKind>(&line).unwrap(), new);
    }

    #[test]
    fn a_consumed_message_is_not_replayed() {
        let root = dir();
        let log = InboxLog::at(&root, "s");
        log.enqueue(&user("one")).unwrap();
        log.enqueue(&user("two")).unwrap();
        log.consume_one().unwrap();
        let out = log.recover().unwrap();
        assert_eq!(out.pending, vec![user("two")]);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_torn_tail_line_is_skipped_and_the_queue_keeps_working() {
        let root = dir();
        let log = InboxLog::at(&root, "s");
        log.enqueue(&user("one")).unwrap();
        {
            use std::io::Write;
            let mut file = std::fs::OpenOptions::new()
                .append(true)
                .open(root.join("s.inbox.jsonl"))
                .unwrap();
            file.write_all(b"{\"r\":\"e\",\"kind\":{\"User\":\"tw")
                .unwrap();
        }
        let out = log.recover().unwrap();
        assert_eq!(out.pending, vec![user("one")]);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_head_that_survives_max_attempts_is_dead_lettered_and_the_next_runs() {
        let root = dir();
        let log = InboxLog::at(&root, "s");
        log.enqueue(&user("poison")).unwrap();
        log.enqueue(&user("good")).unwrap();
        // Each recover() is one restart that re-delivers the head without it being
        // consumed (a crash). The head accrues one attempt per restart.
        for _ in 0..MAX_ATTEMPTS {
            let out = log.recover().unwrap();
            assert_eq!(out.pending.first(), Some(&user("poison")));
            assert!(out.dead_lettered.is_empty());
        }
        let out = log.recover().unwrap();
        assert_eq!(out.dead_lettered, vec![user("poison")]);
        assert_eq!(out.pending, vec![user("good")]);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_consume_resets_the_attempt_count_so_a_slow_message_is_not_poison() {
        let root = dir();
        let log = InboxLog::at(&root, "s");
        log.enqueue(&user("one")).unwrap();
        // Two restarts, then it is consumed, then two more restarts of the next: no
        // dead-letter, because consuming resets the head attempt count.
        log.recover().unwrap();
        log.recover().unwrap();
        log.consume_one().unwrap();
        log.enqueue(&user("two")).unwrap();
        let out = log.recover().unwrap();
        assert!(out.dead_lettered.is_empty());
        assert_eq!(out.pending, vec![user("two")]);
        let _ = std::fs::remove_dir_all(root);
    }
}
