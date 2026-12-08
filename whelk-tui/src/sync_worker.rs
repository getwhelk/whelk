use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;

use whelk_core::sync_status::{
    sync_advance, sync_begin, sync_status, SyncEvent, SyncPhase, SyncStatus,
};
use whelk_server_client::sync::SyncError;
use whelk_sync_fold::{pull_wait, push_all, FoldError};

const TERMINAL_WAIT_MS: u64 = 2_000;

pub(crate) struct SyncInputs {
    pub base_url: String,
    pub token: Option<String>,
    pub member: Option<String>,
    pub sync_key: Vec<u8>,
    pub device: String,
}

pub(crate) struct SyncWorker {
    status: SyncStatus,
    updates: Receiver<SyncStatus>,
    stop: Arc<AtomicBool>,
}

impl SyncWorker {
    pub(crate) fn start(inputs: SyncInputs) -> Self {
        let (sender, updates) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let worker_stop = stop.clone();
        std::thread::spawn(move || {
            let mut facts = sync_advance(sync_begin(), SyncEvent::Started);
            let _ = sender.send(sync_status(facts.clone()));
            while !worker_stop.load(Ordering::Relaxed) {
                let mut store = match open_store(&inputs.device) {
                    Ok(store) => store,
                    Err(sentence) => {
                        facts = sync_advance(facts, SyncEvent::Failed { sentence });
                        let _ = sender.send(sync_status(facts.clone()));
                        return;
                    }
                };
                facts = sync_advance(facts, SyncEvent::FlightBegan);
                let _ = sender.send(sync_status(facts.clone()));
                match step(&mut store, &inputs) {
                    Ok(pending) => {
                        facts = sync_advance(
                            facts,
                            SyncEvent::CaughtUp {
                                at_secs: now_secs(),
                                pending_to_send: pending,
                            },
                        );
                        let _ = sender.send(sync_status(facts.clone()));
                    }
                    Err(StepError::Offline) => {
                        facts = sync_advance(facts, SyncEvent::Unreachable);
                        let _ = sender.send(sync_status(facts.clone()));
                        sleep_backoff(&worker_stop, facts.attempt);
                    }
                    Err(StepError::Failed(sentence)) => {
                        facts = sync_advance(facts, SyncEvent::Failed { sentence });
                        let _ = sender.send(sync_status(facts.clone()));
                        sleep_backoff(&worker_stop, facts.attempt);
                    }
                }
            }
        });
        SyncWorker {
            status: sync_status(sync_begin()),
            updates,
            stop,
        }
    }

    pub(crate) fn drain(&mut self) -> bool {
        let mut changed = false;
        while let Ok(status) = self.updates.try_recv() {
            self.status = status;
            changed = true;
        }
        changed
    }

    pub(crate) fn status(&self) -> &SyncStatus {
        &self.status
    }
}

impl Drop for SyncWorker {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// The short phase word for the status line and the overlay heading.
pub(crate) fn phase_word(status: &SyncStatus) -> &'static str {
    match status.phase {
        SyncPhase::Stopped => "off",
        SyncPhase::Idle => "up to date",
        SyncPhase::Syncing => "syncing",
        SyncPhase::Offline => "offline",
        SyncPhase::Error => "failed",
    }
}

/// One compact word for the footer: "sync: up to date", or a count when writes
/// wait to send.
pub(crate) fn footer_label(status: &SyncStatus) -> String {
    if status.phase == SyncPhase::Idle && status.pending_to_send > 0 {
        return format!("sync: {} to send", status.pending_to_send);
    }
    format!("sync: {}", phase_word(status))
}

/// The full status, as lines for the sync overlay: the phase, the last
/// successful sync, the pending queue, and the reason on a failure.
pub(crate) fn status_sentences(status: &SyncStatus) -> Vec<String> {
    let mut lines = Vec::new();
    lines.push(match status.phase {
        SyncPhase::Stopped => "Sync is off.".to_string(),
        SyncPhase::Idle => "Up to date.".to_string(),
        SyncPhase::Syncing => "Syncing now.".to_string(),
        SyncPhase::Offline => {
            "Offline. This device cannot reach your server. It resumes when the server is back."
                .to_string()
        }
        SyncPhase::Error => status
            .error
            .clone()
            .unwrap_or_else(|| "The last sync failed. It retries on its own.".to_string()),
    });
    if let Some(secs) = status.last_synced_at_secs {
        lines.push(format!("Last synced {}.", relative_time(secs)));
    }
    if status.pending_to_send > 0 {
        lines.push(format!("{} waiting to send.", status.pending_to_send));
    }
    if status.pending_to_apply > 0 {
        lines.push(format!("{} waiting to apply.", status.pending_to_apply));
    }
    lines
}

pub(crate) fn relative_time(secs: i64) -> String {
    let delta = now_secs().saturating_sub(secs).max(0);
    if delta < 10 {
        "just now".to_string()
    } else if delta < 60 {
        format!("{delta}s ago")
    } else if delta < 3_600 {
        format!("{}m ago", delta / 60)
    } else if delta < 86_400 {
        format!("{}h ago", delta / 3_600)
    } else {
        format!("{}d ago", delta / 86_400)
    }
}

enum StepError {
    Offline,
    Failed(String),
}

fn step(store: &mut whelk_record::store::Store, inputs: &SyncInputs) -> Result<u32, StepError> {
    let pending = push_all(
        store,
        &inputs.base_url,
        inputs.token.as_deref(),
        inputs.member.as_deref(),
        &inputs.sync_key,
        &inputs.device,
    )
    .map_err(classify)?;
    pull_wait(
        store,
        &inputs.base_url,
        inputs.token.as_deref(),
        inputs.member.as_deref(),
        &inputs.sync_key,
        TERMINAL_WAIT_MS,
    )
    .map_err(classify)?;
    Ok(pending)
}

fn classify(error: FoldError) -> StepError {
    if let FoldError::Sync(SyncError::Transport(whelk_server_client::HubStreamEnd::Unreachable {
        ..
    })) = &error
    {
        return StepError::Offline;
    }
    StepError::Failed(crate::ui::fold_sentence(error))
}

fn open_store(device: &str) -> Result<whelk_record::store::Store, String> {
    let path = whelk_record::record_path();
    let key = whelk_record::key::database_key().map_err(|error| error.to_string())?;
    let mut store =
        whelk_record::store::Store::open(&path, &key).map_err(|error| error.to_string())?;
    store.adopt_device_key(whelk_record::key::device_key_bytes().ok());
    let _ = device;
    Ok(store)
}

fn sleep_backoff(stop: &AtomicBool, attempt: u32) {
    let total = whelk_core::sync_realtime::sync_reconnect_backoff_ms(attempt);
    let mut slept = 0u64;
    while slept < total && !stop.load(Ordering::Relaxed) {
        let step = total.saturating_sub(slept).min(200);
        std::thread::sleep(std::time::Duration::from_millis(step));
        slept += step;
    }
}

fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}
