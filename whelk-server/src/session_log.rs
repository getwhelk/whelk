use crate::session::{LoggedEvent, ScheduleSpec, Seq};
use std::collections::HashSet;
use std::io::Write;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct HostedRecord {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_by: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub child_tools: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub child_connectors: Option<Vec<String>>,
    pub workspace: String,
    pub model_endpoint: String,
    #[serde(default)]
    pub proxied: bool,
    pub model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub system_prompt: Option<String>,
    pub policy: String,
    pub created_at_ms: i64,
    pub hosted_at_ms: i64,
    #[serde(default = "minus_one")]
    pub acked_seq: Seq,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schedule: Option<ScheduleSpec>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub personal: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub harness: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub share: Option<String>,
}

pub const PERSIST_PERSONAL_SETTING: &str = "WHELK_SERVER_PERSIST_PERSONAL_SESSIONS";

pub fn persist_personal_from_env() -> Result<bool, String> {
    persist_personal(crate::config::setting("PERSIST_PERSONAL_SESSIONS").as_deref())
}

pub fn persist_personal(raw: Option<&str>) -> Result<bool, String> {
    match raw.map(str::trim) {
        None | Some("") | Some("false") => Ok(false),
        Some("true") => Ok(true),
        Some(other) => Err(format!(
            "{PERSIST_PERSONAL_SETTING} is {other:?}, and it must be true or false. Fix it in server.env, or remove it to keep personal sessions in memory only."
        )),
    }
}

fn minus_one() -> Seq {
    -1
}

#[derive(Debug, serde::Serialize, serde::Deserialize)]
struct Line {
    seq: Seq,
    at: i64,
    event: whelk_core::event::SessionEvent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Retention {
    pub forever: bool,
    pub keep_days: u32,
    pub keep_mb: u64,
}

impl Default for Retention {
    fn default() -> Self {
        Retention {
            forever: false,
            keep_days: 30,
            keep_mb: 512,
        }
    }
}

impl Retention {
    pub fn from_env() -> Self {
        let mut retention = Retention::default();
        if let Some(mode) = crate::config::setting("SESSION_RETENTION") {
            match mode.trim().to_ascii_lowercase().as_str() {
                "forever" => retention.forever = true,
                "pulled" | "" => {}
                other => crate::log_warn!(
                    "WHELK_SERVER_SESSION_RETENTION is {other:?}; the choices are pulled and forever, so pulled is in effect"
                ),
            }
        }
        if let Some(days) =
            crate::config::setting("SESSION_KEEP_DAYS").and_then(|v| v.trim().parse().ok())
        {
            retention.keep_days = days;
        }
        if let Some(mb) =
            crate::config::setting("SESSION_KEEP_MB").and_then(|v| v.trim().parse().ok())
        {
            retention.keep_mb = mb;
        }
        retention
    }
}

#[derive(Debug, Clone)]
pub struct SessionLogDir {
    root: PathBuf,
}

impl SessionLogDir {
    pub fn from_env() -> Self {
        let root = crate::config::setting("SESSIONS_DIR")
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
            .map(|value| crate::session::expand_workspace(&value))
            .unwrap_or_else(default_root);
        SessionLogDir { root }
    }

    pub fn at(root: impl Into<PathBuf>) -> Self {
        SessionLogDir { root: root.into() }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    fn meta_path(&self, id: &str) -> PathBuf {
        self.root.join(format!("{id}.meta.json"))
    }

    fn log_path(&self, id: &str) -> PathBuf {
        self.root.join(format!("{id}.jsonl"))
    }

    fn transcript_path(&self, id: &str) -> PathBuf {
        self.root.join(format!("{id}.transcript.json"))
    }

    pub fn write_transcript(
        &self,
        id: &str,
        transcript: &[crate::session::TranscriptMsg],
    ) -> std::io::Result<()> {
        let json = serde_json::to_string(transcript).map_err(std::io::Error::other)?;
        crate::licensing::write_private(&self.transcript_path(id), &json)
    }

    pub fn read_transcript(&self, id: &str) -> Vec<crate::session::TranscriptMsg> {
        std::fs::read_to_string(self.transcript_path(id))
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    pub fn write_record(&self, record: &HostedRecord) -> std::io::Result<()> {
        let json = serde_json::to_string_pretty(record).map_err(std::io::Error::other)?;
        crate::licensing::write_private(&self.meta_path(&record.id), &json)
    }

    pub fn read_record(&self, id: &str) -> Option<HostedRecord> {
        let text = std::fs::read_to_string(self.meta_path(id)).ok()?;
        match serde_json::from_str::<HostedRecord>(&text) {
            Ok(record) => Some(record),
            Err(why) => {
                crate::log_warn!("session {id}: its record on disk could not be read ({why}); it is left as it is");
                None
            }
        }
    }

    pub fn append(&self, id: &str, logged: &LoggedEvent) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.root)?;
        let mut file = open_append(&self.log_path(id))?;
        file.write_all(line(logged)?.as_bytes())
    }

    pub fn rewrite(&self, id: &str, log: &[LoggedEvent]) -> std::io::Result<()> {
        let mut text = String::new();
        for logged in log {
            text.push_str(&line(logged)?);
        }
        crate::licensing::write_private(&self.log_path(id), &text)
    }

    pub fn read_log(&self, id: &str) -> Vec<LoggedEvent> {
        let Ok(text) = std::fs::read_to_string(self.log_path(id)) else {
            return Vec::new();
        };
        let mut out: Vec<LoggedEvent> = Vec::new();
        let mut skipped = 0usize;
        for raw in text.lines() {
            if raw.trim().is_empty() {
                continue;
            }
            match serde_json::from_str::<Line>(raw) {
                Ok(row) if out.last().is_none_or(|last| row.seq > last.seq) => {
                    out.push(LoggedEvent {
                        seq: row.seq,
                        at: row.at,
                        event: row.event,
                    });
                }
                _ => skipped += 1,
            }
        }
        if skipped > 0 {
            crate::log_warn!("session {id}: {skipped} line(s) of its log on disk could not be read and were skipped");
        }
        out
    }

    pub fn records(&self) -> Vec<HostedRecord> {
        let Ok(entries) = std::fs::read_dir(&self.root) else {
            return Vec::new();
        };
        let mut ids: Vec<String> = entries
            .filter_map(|entry| entry.ok())
            .filter_map(|entry| {
                let name = entry.file_name().to_string_lossy().to_string();
                name.strip_suffix(".meta.json").map(str::to_string)
            })
            .collect();
        ids.sort();
        let mut records: Vec<HostedRecord> =
            ids.iter().filter_map(|id| self.read_record(id)).collect();
        records.sort_by_key(|record| record.hosted_at_ms);
        records
    }

    pub fn remove(&self, id: &str) {
        let _ = std::fs::remove_file(self.meta_path(id));
        let _ = std::fs::remove_file(self.log_path(id));
        let _ = std::fs::remove_file(self.transcript_path(id));
        crate::inbox_log::InboxLog::at(&self.root, id).remove();
    }

    pub fn log_bytes(&self, id: &str) -> u64 {
        std::fs::metadata(self.log_path(id))
            .map(|meta| meta.len())
            .unwrap_or(0)
    }

    fn tail(&self, id: &str) -> Option<(Seq, i64)> {
        self.read_log(id).last().map(|last| (last.seq, last.at))
    }

    pub fn idle_before(&self, cutoff_ms: i64, protected: &HashSet<String>) -> Vec<String> {
        self.records()
            .into_iter()
            .filter(|record| !protected.contains(&record.id))
            .filter(|record| {
                let last_at = self
                    .tail(&record.id)
                    .map(|(_, at)| at)
                    .unwrap_or(record.hosted_at_ms);
                last_at < cutoff_ms
            })
            .map(|record| record.id)
            .collect()
    }

    pub fn sweep(
        &self,
        retention: Retention,
        now_ms: i64,
        protected: &HashSet<String>,
    ) -> Vec<String> {
        if retention.forever {
            return Vec::new();
        }
        struct Candidate {
            id: String,
            last_at: i64,
            bytes: u64,
        }
        let mut candidates: Vec<Candidate> = Vec::new();
        let mut total_bytes = 0u64;
        for record in self.records() {
            let bytes = self.log_bytes(&record.id);
            total_bytes += bytes;
            if protected.contains(&record.id) || record.schedule.is_some() {
                continue;
            }
            let Some((last_seq, last_at)) = self.tail(&record.id) else {
                candidates.push(Candidate {
                    id: record.id.clone(),
                    last_at: record.hosted_at_ms,
                    bytes,
                });
                continue;
            };
            if record.acked_seq >= last_seq {
                candidates.push(Candidate {
                    id: record.id.clone(),
                    last_at,
                    bytes,
                });
            }
        }
        candidates.sort_by_key(|candidate| candidate.last_at);
        let keep_ms = i64::from(retention.keep_days) * 86_400_000;
        let cap_bytes = retention.keep_mb.saturating_mul(1_000_000);
        let mut removed = Vec::new();
        let mut remaining: Vec<Candidate> = Vec::new();
        for candidate in candidates {
            if now_ms.saturating_sub(candidate.last_at) > keep_ms {
                total_bytes = total_bytes.saturating_sub(candidate.bytes);
                self.remove(&candidate.id);
                removed.push(candidate.id);
            } else {
                remaining.push(candidate);
            }
        }
        for candidate in remaining {
            if total_bytes <= cap_bytes {
                break;
            }
            total_bytes = total_bytes.saturating_sub(candidate.bytes);
            self.remove(&candidate.id);
            removed.push(candidate.id);
        }
        removed
    }
}

fn line(logged: &LoggedEvent) -> std::io::Result<String> {
    let row = Line {
        seq: logged.seq,
        at: logged.at,
        event: logged.event.clone(),
    };
    let mut text = serde_json::to_string(&row).map_err(std::io::Error::other)?;
    text.push('\n');
    Ok(text)
}

fn open_append(path: &Path) -> std::io::Result<std::fs::File> {
    let mut options = std::fs::OpenOptions::new();
    options.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)
}

fn default_root() -> PathBuf {
    std::env::var("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("."))
        .join(".whelk")
        .join("sessions")
}

#[cfg(test)]
mod tests {
    use super::*;
    use whelk_core::event::SessionEvent;

    struct Scratch(PathBuf);
    impl Scratch {
        fn new(label: &str) -> Self {
            let root = std::env::temp_dir().join(format!(
                "whelk-session-log-{label}-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_nanos())
                    .unwrap_or_default()
            ));
            Scratch(root)
        }
    }
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn record(id: &str, hosted_at_ms: i64) -> HostedRecord {
        HostedRecord {
            id: id.to_string(),
            created_by: None,
            parent_id: None,
            child_tools: None,
            child_connectors: None,
            workspace: "/w".into(),
            model_endpoint: "http://x/v1".into(),
            proxied: true,
            model: "m".into(),
            system_prompt: None,
            policy: "writes".into(),
            created_at_ms: hosted_at_ms,
            hosted_at_ms,
            acked_seq: -1,
            schedule: None,
            personal: false,
            agent: None,
            harness: None,
            share: None,
        }
    }

    fn done(seq: Seq, at: i64) -> LoggedEvent {
        LoggedEvent {
            seq,
            at,
            event: SessionEvent::Done,
        }
    }

    #[test]
    fn a_record_keeps_its_harness_and_a_record_without_one_reads_as_none() {
        let mut with_harness = record("ses_1", 10);
        with_harness.harness = Some("dsh".to_string());
        let text = serde_json::to_string(&with_harness).expect("serialize");
        let back: HostedRecord = serde_json::from_str(&text).expect("deserialize");
        assert_eq!(back.harness.as_deref(), Some("dsh"));

        let text = serde_json::to_string(&record("ses_2", 10)).expect("serialize");
        assert!(
            !text.contains("harness"),
            "a record with no harness omits the field"
        );
        let old = r#"{"id":"ses_3","workspace":"/w","model_endpoint":"http://x/v1","model":"m","policy":"writes","created_at_ms":1,"hosted_at_ms":1}"#;
        let back: HostedRecord = serde_json::from_str(old).expect("an older record");
        assert_eq!(back.harness, None);
    }

    #[test]
    fn the_persistence_switch_is_off_unless_it_says_true() {
        assert_eq!(persist_personal(None), Ok(false));
        assert_eq!(persist_personal(Some(" ")), Ok(false));
        assert_eq!(persist_personal(Some("false")), Ok(false));
        assert_eq!(persist_personal(Some(" true ")), Ok(true));
        for refused in ["yes", "1", "on", "True", "TRUE"] {
            let why = persist_personal(Some(refused)).expect_err("not true or false");
            assert!(why.contains(PERSIST_PERSONAL_SETTING), "{why}");
            assert!(why.contains("true or false"), "{why}");
        }
    }

    #[test]
    fn a_log_round_trips_with_its_positions_and_moments() {
        let scratch = Scratch::new("round-trip");
        let dir = SessionLogDir::at(&scratch.0);
        dir.write_record(&record("ses_1", 10)).expect("meta");
        dir.append("ses_1", &done(0, 100)).expect("append");
        dir.append("ses_1", &done(1, 200)).expect("append");

        let back = dir.read_log("ses_1");
        assert_eq!(back.len(), 2);
        assert_eq!((back[0].seq, back[0].at), (0, 100));
        assert_eq!((back[1].seq, back[1].at), (1, 200));
        assert_eq!(dir.records().len(), 1);
        assert_eq!(dir.read_record("ses_1").expect("meta back").model, "m");
    }

    #[test]
    fn a_half_written_tail_costs_one_event_and_not_the_session() {
        let scratch = Scratch::new("tail");
        let dir = SessionLogDir::at(&scratch.0);
        dir.append("ses_1", &done(0, 1)).expect("append");
        dir.append("ses_1", &done(1, 2)).expect("append");
        let path = scratch.0.join("ses_1.jsonl");
        let mut text = std::fs::read_to_string(&path).unwrap();
        text.push_str("{\"seq\":2,\"at\":3,\"eve");
        std::fs::write(&path, text).unwrap();

        let back = dir.read_log("ses_1");
        assert_eq!(back.iter().map(|e| e.seq).collect::<Vec<_>>(), vec![0, 1]);
    }

    #[test]
    fn the_managed_window_names_every_idle_log_pulled_or_not_and_spares_the_protected() {
        let scratch = Scratch::new("managed-window");
        let dir = SessionLogDir::at(&scratch.0);
        let day = 86_400_000i64;
        for (id, at) in [("ses_old", 0), ("ses_kept", 0), ("ses_new", 39 * day)] {
            dir.write_record(&record(id, 0)).unwrap();
            dir.append(id, &done(0, at)).unwrap();
        }
        dir.write_record(&record("ses_empty", 0)).unwrap();
        let protected: HashSet<String> = ["ses_kept".to_string()].into();
        let mut idle = dir.idle_before(30 * day, &protected);
        idle.sort();
        assert_eq!(idle, vec!["ses_empty".to_string(), "ses_old".to_string()]);
    }

    #[test]
    fn a_pulled_log_past_its_days_is_swept_and_an_unpulled_one_is_kept() {
        let scratch = Scratch::new("sweep-age");
        let dir = SessionLogDir::at(&scratch.0);
        let day = 86_400_000i64;
        let mut pulled = record("ses_1", 0);
        pulled.acked_seq = 1;
        dir.write_record(&pulled).unwrap();
        dir.append("ses_1", &done(0, 0)).unwrap();
        dir.append("ses_1", &done(1, day)).unwrap();
        let unpulled = record("ses_2", 0);
        dir.write_record(&unpulled).unwrap();
        dir.append("ses_2", &done(0, 0)).unwrap();

        let removed = dir.sweep(Retention::default(), 40 * day, &HashSet::new());
        assert_eq!(removed, vec!["ses_1".to_string()]);
        assert!(
            dir.read_record("ses_2").is_some(),
            "unpulled: the owner has not read it, so it stays"
        );

        let none = dir.sweep(
            Retention {
                forever: true,
                ..Retention::default()
            },
            400 * day,
            &HashSet::new(),
        );
        assert!(none.is_empty(), "forever means forever");
    }

    #[test]
    fn the_size_cap_takes_the_oldest_pulled_logs_first_and_never_a_protected_one() {
        let scratch = Scratch::new("sweep-size");
        let dir = SessionLogDir::at(&scratch.0);
        for (id, at) in [("ses_1", 1), ("ses_2", 2), ("ses_3", 3)] {
            let mut rec = record(id, at);
            rec.acked_seq = 0;
            dir.write_record(&rec).unwrap();
            dir.append(id, &done(0, at)).unwrap();
        }
        let protected: HashSet<String> = ["ses_1".to_string()].into_iter().collect();
        let removed = dir.sweep(
            Retention {
                forever: false,
                keep_days: 3650,
                keep_mb: 0,
            },
            10,
            &protected,
        );
        assert_eq!(removed, vec!["ses_2".to_string(), "ses_3".to_string()]);
        assert!(
            dir.read_record("ses_1").is_some(),
            "a live loop or schedule is never swept"
        );
    }

    #[test]
    fn a_scheduled_record_is_never_swept() {
        let scratch = Scratch::new("sweep-schedule");
        let dir = SessionLogDir::at(&scratch.0);
        let mut rec = record("ses_1", 0);
        rec.acked_seq = 0;
        rec.schedule = Some(ScheduleSpec {
            interval: std::time::Duration::from_secs(60),
            prompt: "go".into(),
            max_iterations: 1,
            done_marker: None,
            allowed_tools: None,
            allowed_connectors: None,
            spend_cap_micros: 0,
            playbook: None,
        });
        dir.write_record(&rec).unwrap();
        dir.append("ses_1", &done(0, 0)).unwrap();
        assert!(dir
            .sweep(Retention::default(), i64::MAX / 2, &HashSet::new())
            .is_empty());
        assert_eq!(
            dir.read_record("ses_1").unwrap().schedule.unwrap().prompt,
            "go",
            "the schedule rides in the record, so a restart re-arms it"
        );
    }
}
