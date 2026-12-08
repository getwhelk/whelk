use super::*;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::Arc;
use whelk_server_client::session::AgentUpdate;
use whelk_server_client::{HubSessionSummary, HubStreamEnd};

pub(crate) const READ_ONLY_SENTENCE: &str =
    "Read-only. You can follow this session, not prompt it.";
const LEAVE_SENTENCE: &str = "Type /watch or press Esc to stop watching.";
const NOT_A_WATCH_LINK: &str =
    "That is not a read-only session link. Paste the whole whelk://watch link after /watch.";
const NO_SERVER: &str =
    "This link is for a Whelk Server you have not added, or its owner stopped sharing it.";
const STOPPED_SHARING: &str = "The owner stopped sharing this session.";
pub(crate) const SHARED_SENTENCE: &str =
    "Copied the read-only link. Anyone with a seat on this server who has it can follow this session.";
pub(crate) const UNSHARED_SENTENCE: &str =
    "Stopped sharing. The old link no longer opens this session.";

pub(crate) struct Watching {
    pub(crate) title: String,
    events: Vec<whelk_core::event::SessionEvent>,
    opening: Option<Receiver<Result<Opened, String>>>,
    updates: Option<Receiver<AgentUpdate>>,
    written: Option<Sender<bool>>,
    stop: Arc<AtomicBool>,
    pub(crate) awaiting_owner: bool,
}

pub(crate) struct Opened {
    base_url: String,
    token: Option<String>,
    share: String,
    summary: HubSessionSummary,
}

pub(crate) type ShareResult = (String, Result<Option<String>, HubStreamEnd>);

impl Drop for Watching {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl App {
    pub(crate) fn watch_command(&mut self, args: &str) {
        if args.is_empty() {
            if self.watching.is_some() {
                self.stop_watching();
            } else {
                self.notice = Some((NOT_A_WATCH_LINK.to_string(), true));
            }
            return;
        }
        let Some(link) = whelk_server_client::decode_watch_link(args.to_string()) else {
            self.notice = Some((NOT_A_WATCH_LINK.to_string(), true));
            return;
        };
        let servers: Vec<(String, Option<String>)> = crate::arm::agent_servers(&self.record.store)
            .unwrap_or_default()
            .into_iter()
            .filter(|server| server.kind == whelk_record::store::KIND_WHELK_HUB)
            .map(|server| {
                let member = if server.has_api_key {
                    whelk_record::key::server_key(&server.id).ok().flatten()
                } else {
                    None
                };
                let token = crate::arm::seat_aware(&self.record.store, &server.id, member);
                (server.base_url, token)
            })
            .collect();
        let order = whelk_server_client::watch_servers(
            link.url.clone(),
            servers.iter().map(|(url, _)| url.clone()).collect(),
        );
        let candidates: Vec<(String, Option<String>)> = order
            .into_iter()
            .filter_map(|url| servers.iter().find(|(known, _)| *known == url).cloned())
            .collect();
        let (sender, receiver) = std::sync::mpsc::channel();
        let share = link.share.clone();
        std::thread::spawn(move || {
            let opened = candidates.into_iter().find_map(|(base_url, token)| {
                whelk_server_client::watch_summary(&base_url, token.as_deref(), &share)
                    .ok()
                    .map(|summary| Opened {
                        base_url,
                        token,
                        share: share.clone(),
                        summary,
                    })
            });
            let _ = sender.send(opened.ok_or_else(|| NO_SERVER.to_string()));
        });
        self.watching = Some(Watching {
            title: link.title.unwrap_or_default(),
            events: Vec::new(),
            opening: Some(receiver),
            updates: None,
            written: None,
            stop: Arc::new(AtomicBool::new(false)),
            awaiting_owner: false,
        });
        self.notice = Some(("Opening the shared session...".to_string(), false));
    }

    pub(crate) fn drain_watch(&mut self) -> bool {
        let Some(watching) = &mut self.watching else {
            return false;
        };
        if let Some(opening) = &watching.opening {
            return match opening.try_recv() {
                Ok(Ok(opened)) => {
                    self.start_watch_tail(opened);
                    true
                }
                Ok(Err(sentence)) => {
                    self.watching = None;
                    self.load_selected();
                    self.notice = Some((sentence, true));
                    true
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => false,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.watching = None;
                    self.load_selected();
                    self.notice = Some((NO_SERVER.to_string(), true));
                    true
                }
            };
        }
        let mut changed = false;
        let mut ended: Option<String> = None;
        while let Some(update) = watching.updates.as_ref().and_then(|it| it.try_recv().ok()) {
            match update {
                AgentUpdate::Write { events, .. } => {
                    watching.events.extend(
                        events
                            .iter()
                            .filter_map(|json| serde_json::from_str(json).ok()),
                    );
                    if let Some(written) = &watching.written {
                        let _ = written.send(true);
                    }
                    changed = true;
                }
                AgentUpdate::Stopped { transport, .. } => {
                    ended = Some(match transport {
                        Some(HubStreamEnd::SessionGone { .. }) => STOPPED_SHARING.to_string(),
                        Some(end) => whelk_server_client::sentence_for_end(&end),
                        None => STOPPED_SHARING.to_string(),
                    });
                    watching.updates = None;
                    watching.written = None;
                    changed = true;
                    break;
                }
                _ => {}
            }
        }
        if changed {
            self.show_watched();
        }
        if let Some(sentence) = ended {
            self.notice = Some((format!("{sentence} {LEAVE_SENTENCE}"), true));
        }
        changed
    }

    fn start_watch_tail(&mut self, opened: Opened) {
        let Some(watching) = &mut self.watching else {
            return;
        };
        if watching.title.trim().is_empty() {
            watching.title = super::transcript::workspace_name(&opened.summary.workspace);
        }
        let (updates, from_tail) = std::sync::mpsc::channel();
        let (written, to_tail) = std::sync::mpsc::channel();
        let stop = Arc::clone(&watching.stop);
        let Opened {
            base_url,
            token,
            share,
            ..
        } = opened;
        std::thread::spawn(move || {
            whelk_server_client::session::watch_until(
                base_url,
                token,
                share,
                whelk_server_client::session::FRESH,
                updates,
                to_tail,
                || now_ms() as u64,
                stop,
            );
        });
        watching.opening = None;
        watching.updates = Some(from_tail);
        watching.written = Some(written);
        let title = watching.title.clone();
        self.clear_transcript_caches();
        self.show_watched();
        self.notice = Some((format!("Watching {title}. {READ_ONLY_SENTENCE}"), false));
    }

    pub(crate) fn show_watched(&mut self) {
        let Some(watching) = &mut self.watching else {
            return;
        };
        let mut state = whelk_core::projection::reduce(&watching.events);
        watching.awaiting_owner = state.pending_permission.take().is_some();
        self.transcript = state;
    }

    pub(crate) fn stop_watching(&mut self) {
        if self.watching.take().is_none() {
            return;
        }
        self.clear_transcript_caches();
        self.load_selected();
        self.notice = Some(("Stopped watching.".to_string(), false));
    }

    fn clear_transcript_caches(&mut self) {
        self.arriving.clear();
        self.responding_option = None;
        self.transcript_scroll = None;
        self.tool_focus = None;
        self.approval_focus = false;
        self.tool_cards.borrow_mut().clear();
        self.transcript_rows.borrow_mut().clear();
        self.live = None;
    }

    pub(crate) fn share_selected_session(&mut self, share: bool) {
        let Some(Overlay::Sessions(panel)) = &self.overlay else {
            return;
        };
        if panel.loading.is_some() || panel.sharing.is_some() {
            return;
        }
        let Some(row) = panel.rows.get(panel.selected).cloned() else {
            return;
        };
        let Some(server) = crate::arm::hub(&self.record.store).ok().flatten() else {
            self.notice = Some((crate::arm::ArmError::NoHub.to_string(), true));
            return;
        };
        let member = if server.has_api_key {
            whelk_record::key::server_key(&server.id).ok().flatten()
        } else {
            None
        };
        let token = crate::arm::seat_aware(&self.record.store, &server.id, member.clone());
        let base = server.base_url.clone();
        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let answer = if share {
                whelk_server_client::share_session(
                    &base,
                    token.as_deref(),
                    member.as_deref(),
                    &row.session_id,
                )
                .map(|share| {
                    Some(whelk_server_client::encode_watch_link(
                        whelk_server_client::WatchLink {
                            url: base.clone(),
                            share,
                            title: Some(super::transcript::workspace_name(&row.workspace))
                                .filter(|title| !title.is_empty()),
                        },
                    ))
                })
            } else {
                whelk_server_client::unshare_session(
                    &base,
                    token.as_deref(),
                    member.as_deref(),
                    &row.session_id,
                )
                .map(|_| None)
            };
            let _ = sender.send((row.session_id, answer));
        });
        if let Some(Overlay::Sessions(panel)) = &mut self.overlay {
            panel.sharing = Some(receiver);
        }
    }

    pub(crate) fn drain_sharing(&mut self) -> bool {
        let Some(Overlay::Sessions(panel)) = &mut self.overlay else {
            return false;
        };
        let Some(receiver) = &panel.sharing else {
            return false;
        };
        let (session_id, answer) = match receiver.try_recv() {
            Ok(result) => result,
            Err(std::sync::mpsc::TryRecvError::Empty) => return false,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                panel.sharing = None;
                return true;
            }
        };
        panel.sharing = None;
        match answer {
            Ok(link) => {
                let shared = link.is_some();
                if let Some(row) = panel
                    .rows
                    .iter_mut()
                    .find(|row| row.session_id == session_id)
                {
                    row.shared = shared;
                }
                match &link {
                    Some(link) => {
                        let _ = std::io::Write::write_all(
                            &mut std::io::stdout(),
                            super::transcript::osc52_copy(link).as_bytes(),
                        );
                        panel.notice = Some((SHARED_SENTENCE.to_string(), false));
                    }
                    None => panel.notice = Some((UNSHARED_SENTENCE.to_string(), false)),
                }
                panel.link = link;
            }
            Err(end) => {
                panel.notice = Some((whelk_server_client::sentence_for_end(&end), true));
            }
        }
        true
    }
}

#[cfg(test)]
pub(crate) fn watching_for_test(title: &str, events: &[&str]) -> Watching {
    Watching {
        title: title.to_string(),
        events: events
            .iter()
            .map(|json| serde_json::from_str(json).expect("a wire event"))
            .collect(),
        opening: None,
        updates: None,
        written: None,
        stop: Arc::new(AtomicBool::new(false)),
        awaiting_owner: false,
    }
}

#[cfg(test)]
pub(crate) fn share_answer_for_test(session_id: &str, link: Option<&str>) -> Receiver<ShareResult> {
    let (sender, receiver) = std::sync::mpsc::channel();
    let _ = sender.send((session_id.to_string(), Ok(link.map(str::to_string))));
    receiver
}
