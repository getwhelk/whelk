use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::Arc;

use gtk4::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::*;
use whelk_core::event::SessionEvent;
use whelk_server_client::session::AgentUpdate;
use whelk_server_client::{HubSessionSummary, HubStreamEnd};

use crate::window::App;

pub const READ_ONLY_SENTENCE: &str = "Read-only. You can follow this session, not prompt it.";
pub const NOT_A_WATCH_LINK: &str =
    "That is not a read-only session link. Paste the whole whelk://watch link after /watch.";
pub const NO_SERVER: &str =
    "This link is for a Whelk Server you have not added, or its owner stopped sharing it.";
pub const STOPPED_SHARING: &str = "The owner stopped sharing this session.";
const OWNER_WAITING: &str = "The owner has an approval to answer. Only the owner can answer it.";

struct Opened {
    base_url: String,
    token: Option<String>,
    summary: HubSessionSummary,
}

pub fn ended_sentence(transport: Option<&HubStreamEnd>) -> String {
    match transport {
        Some(HubStreamEnd::SessionGone { .. }) | None => STOPPED_SHARING.to_string(),
        Some(end) => whelk_server_client::sentence_for_end(end),
    }
}

pub fn present(app: &Rc<App>, anchor: &impl IsA<gtk4::Widget>, text: &str) {
    let window = adw::Window::builder()
        .title("Shared session")
        .default_width(760)
        .default_height(720)
        .build();
    if let Some(parent) = anchor.root().and_downcast::<gtk4::Window>() {
        window.set_transient_for(Some(&parent));
    }
    let title = adw::WindowTitle::new("Shared session", "Read-only");
    let header = adw::HeaderBar::new();
    header.set_title_widget(Some(&title));

    let body = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
    body.add_css_class("whelk-content");
    body.set_margin_top(20);
    body.set_margin_bottom(20);
    body.set_margin_start(24);
    body.set_margin_end(24);

    let read_only = sentence(READ_ONLY_SENTENCE, "whelk-prose");
    body.append(&read_only);
    let status = sentence("Opening the shared session\u{2026}", "whelk-prose");
    body.append(&status);
    let waiting = sentence(OWNER_WAITING, "whelk-prose");
    waiting.set_visible(false);
    body.append(&waiting);
    let failure = sentence("", "whelk-failure");
    body.append(&failure);
    let holder = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
    body.append(&holder);

    let scroll = gtk4::ScrolledWindow::new();
    scroll.set_child(Some(&body));
    scroll.set_vexpand(true);
    let layout = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    layout.append(&header);
    layout.append(&scroll);
    window.set_content(Some(&layout));
    window.present();

    let Some(link) = whelk_server_client::decode_watch_link(text.to_string()) else {
        status.set_visible(false);
        failure.set_text(NOT_A_WATCH_LINK);
        return;
    };
    if let Some(name) = &link.title {
        title.set_title(name);
        window.set_title(Some(name));
    }

    let stop = Arc::new(AtomicBool::new(false));
    {
        let stop = Arc::clone(&stop);
        window.connect_close_request(move |_| {
            stop.store(true, Ordering::Relaxed);
            gtk4::glib::Propagation::Proceed
        });
    }

    let candidates = candidates(app, &link.url);
    let share = link.share.clone();
    let (sender, receiver) = std::sync::mpsc::channel();
    {
        let share = share.clone();
        std::thread::spawn(move || {
            let opened = candidates.into_iter().find_map(|(base_url, token)| {
                whelk_server_client::watch_summary(&base_url, token.as_deref(), &share)
                    .ok()
                    .map(|summary| Opened {
                        base_url,
                        token,
                        summary,
                    })
            });
            let _ = sender.send(opened);
        });
    }

    let app = app.clone();
    let named = link.title.is_some();
    gtk4::glib::timeout_add_local(std::time::Duration::from_millis(40), move || {
        let opened = match receiver.try_recv() {
            Ok(opened) => opened,
            Err(std::sync::mpsc::TryRecvError::Empty) => return gtk4::glib::ControlFlow::Continue,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => None,
        };
        let Some(opened) = opened else {
            status.set_visible(false);
            failure.set_text(NO_SERVER);
            return gtk4::glib::ControlFlow::Break;
        };
        if !named {
            let name = crate::store::attach_session_title(
                &opened.summary.workspace,
                &opened.summary.session_id,
            );
            title.set_title(&name);
            window.set_title(Some(&name));
        }
        status.set_visible(false);
        let updates = start_tail(opened, share.clone(), Arc::clone(&stop));
        follow(
            &app,
            updates,
            holder.clone(),
            waiting.clone(),
            failure.clone(),
            scroll.clone(),
        );
        gtk4::glib::ControlFlow::Break
    });
}

fn sentence(text: &str, class: &str) -> gtk4::Label {
    let label = gtk4::Label::new(Some(text));
    label.add_css_class(class);
    label.set_wrap(true);
    label.set_xalign(0.0);
    label
}

fn candidates(app: &App, link_url: &str) -> Vec<(String, Option<String>)> {
    let servers: Vec<(String, Option<String>)> = app
        .hubs()
        .into_iter()
        .map(|server| {
            let member = if server.has_api_key {
                crate::key::server_key(&server.id).ok().flatten()
            } else {
                None
            };
            let token = crate::window::seat_aware(app, &server.id, member);
            (server.base_url, token)
        })
        .collect();
    whelk_server_client::watch_servers(
        link_url.to_string(),
        servers.iter().map(|(url, _)| url.clone()).collect(),
    )
    .into_iter()
    .filter_map(|url| servers.iter().find(|(known, _)| *known == url).cloned())
    .collect()
}

struct Tail {
    updates: Receiver<AgentUpdate>,
    written: std::sync::mpsc::Sender<bool>,
}

fn start_tail(opened: Opened, share: String, stop: Arc<AtomicBool>) -> Tail {
    let (updates, from_tail) = std::sync::mpsc::channel();
    let (written, to_tail) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        whelk_server_client::session::watch_until(
            opened.base_url,
            opened.token,
            share,
            whelk_server_client::session::FRESH,
            updates,
            to_tail,
            || {
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|it| it.as_millis() as u64)
                    .unwrap_or(0)
            },
            stop,
        );
    });
    Tail {
        updates: from_tail,
        written,
    }
}

fn follow(
    app: &Rc<App>,
    tail: Tail,
    holder: gtk4::Box,
    waiting: gtk4::Label,
    failure: gtk4::Label,
    scroll: gtk4::ScrolledWindow,
) {
    let events: Rc<RefCell<Vec<SessionEvent>>> = Rc::new(RefCell::new(Vec::new()));
    let app = app.clone();
    gtk4::glib::timeout_add_local(std::time::Duration::from_millis(60), move || {
        let mut changed = false;
        loop {
            match tail.updates.try_recv() {
                Ok(AgentUpdate::Write { events: batch, .. }) => {
                    events.borrow_mut().extend(
                        batch
                            .iter()
                            .filter_map(|json| serde_json::from_str::<SessionEvent>(json).ok()),
                    );
                    let _ = tail.written.send(true);
                    changed = true;
                }
                Ok(AgentUpdate::Stopped { transport, .. }) => {
                    failure.set_text(&ended_sentence(transport.as_ref()));
                    waiting.set_visible(false);
                    return gtk4::glib::ControlFlow::Break;
                }
                Ok(_) => {}
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    return gtk4::glib::ControlFlow::Break;
                }
            }
        }
        if changed {
            let at_end = {
                let adjustment = scroll.vadjustment();
                adjustment.upper() - (adjustment.value() + adjustment.page_size()) < 48.0
            };
            let mut state = whelk_core::projection::reduce(&events.borrow());
            waiting.set_visible(state.pending_permission.take().is_some());
            crate::window::render_watched(&app, &holder, &state);
            if at_end {
                let scroll = scroll.clone();
                gtk4::glib::idle_add_local_once(move || {
                    let adjustment = scroll.vadjustment();
                    adjustment.set_value(adjustment.upper() - adjustment.page_size());
                });
            }
        }
        gtk4::glib::ControlFlow::Continue
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_revoked_link_reads_as_the_owner_stopping() {
        assert_eq!(
            ended_sentence(Some(&HubStreamEnd::SessionGone { said: None })),
            STOPPED_SHARING
        );
        assert_eq!(ended_sentence(None), STOPPED_SHARING);
        assert_ne!(
            ended_sentence(Some(&HubStreamEnd::TokenRefused { said: None })),
            STOPPED_SHARING,
            "a refused credential says what is wrong, not that sharing stopped"
        );
    }

    #[test]
    fn the_sentences_name_the_link_and_the_limit() {
        assert!(NOT_A_WATCH_LINK.contains("whelk://watch"));
        assert!(READ_ONLY_SENTENCE.starts_with("Read-only."));
        assert!(!NO_SERVER.contains('\u{2014}'));
    }
}
