use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::Arc;
use std::time::Duration;

use whelk_core::sync_status::{
    sync_advance, sync_begin, sync_status, SyncEvent, SyncPhase, SyncStatus,
};
use whelk_server_client::sync::SyncError;
use whelk_sync_fold::{pull_wait, push_all, FoldError};

use crate::store::Store;

const DESKTOP_WAIT_MS: u64 = 2_000;
const DRAIN: Duration = Duration::from_millis(120);

pub(crate) struct SyncInputs {
    pub path: std::path::PathBuf,
    pub record_key: String,
    pub base_url: String,
    pub token: Option<String>,
    pub member: Option<String>,
    pub sync_key: Vec<u8>,
    pub device: String,
}

pub(crate) struct SyncRealtime {
    stop: Arc<AtomicBool>,
}

impl SyncRealtime {
    pub(crate) fn start(inputs: SyncInputs, on_update: Rc<dyn Fn(SyncStatus)>) -> Self {
        let (sender, receiver) = mpsc::channel::<SyncStatus>();
        let stop = Arc::new(AtomicBool::new(false));
        let worker_stop = stop.clone();
        std::thread::spawn(move || run(inputs, &worker_stop, &sender));
        gtk4::glib::timeout_add_local(DRAIN, move || {
            let mut last = None;
            loop {
                match receiver.try_recv() {
                    Ok(status) => last = Some(status),
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        if let Some(status) = last {
                            on_update(status);
                        }
                        return gtk4::glib::ControlFlow::Break;
                    }
                }
            }
            if let Some(status) = last {
                on_update(status);
            }
            gtk4::glib::ControlFlow::Continue
        });
        SyncRealtime { stop }
    }
}

impl Drop for SyncRealtime {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn run(inputs: SyncInputs, stop: &AtomicBool, sender: &mpsc::Sender<SyncStatus>) {
    let mut facts = sync_advance(sync_begin(), SyncEvent::Started);
    let _ = sender.send(sync_status(facts.clone()));
    while !stop.load(Ordering::Relaxed) {
        let mut store = match Store::open(&inputs.path, &inputs.record_key) {
            Ok(store) => store,
            Err(error) => {
                facts = sync_advance(
                    facts,
                    SyncEvent::Failed {
                        sentence: format!(
                            "This device's record could not be opened for sync. ({error}) Try again."
                        ),
                    },
                );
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
                sleep_backoff(stop, facts.attempt);
            }
            Err(StepError::Failed(sentence)) => {
                facts = sync_advance(facts, SyncEvent::Failed { sentence });
                let _ = sender.send(sync_status(facts.clone()));
                sleep_backoff(stop, facts.attempt);
            }
        }
    }
}

enum StepError {
    Offline,
    Failed(String),
}

fn step(store: &mut Store, inputs: &SyncInputs) -> Result<u32, StepError> {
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
        DESKTOP_WAIT_MS,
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
    StepError::Failed(crate::sync_view::fold_sentence(&error))
}

fn sleep_backoff(stop: &AtomicBool, attempt: u32) {
    let total = whelk_core::sync_realtime::sync_reconnect_backoff_ms(attempt);
    let mut slept = 0u64;
    while slept < total && !stop.load(Ordering::Relaxed) {
        let step = total.saturating_sub(slept).min(200);
        std::thread::sleep(Duration::from_millis(step));
        slept += step;
    }
}

pub(crate) fn badge_label(status: &SyncStatus) -> String {
    match status.phase {
        SyncPhase::Stopped => "SYNC OFF".to_string(),
        SyncPhase::Idle if status.pending_to_send > 0 => {
            format!("SYNC {} TO SEND", status.pending_to_send)
        }
        SyncPhase::Idle => "SYNCED".to_string(),
        SyncPhase::Syncing => "SYNCING".to_string(),
        SyncPhase::Offline => "SYNC OFFLINE".to_string(),
        SyncPhase::Error => "SYNC FAILED".to_string(),
    }
}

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

fn relative_time(secs: i64) -> String {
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

fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}
