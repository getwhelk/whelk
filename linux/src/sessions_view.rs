use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk4::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::*;

pub fn present(
    parent: &adw::ApplicationWindow,
    base_url: String,
    token: Option<String>,
    member: Option<String>,
    attach: impl Fn(&whelk_server_client::HubSessionSummary) -> Result<(), String> + 'static,
) {
    let window = adw::Window::builder()
        .transient_for(parent)
        .modal(true)
        .title("Sessions on your server")
        .default_width(620)
        .default_height(600)
        .build();

    let body = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
    body.add_css_class("whelk-content");
    body.set_margin_top(20);
    body.set_margin_bottom(20);
    body.set_margin_start(24);
    body.set_margin_end(24);

    let intro = gtk4::Label::new(Some(
        "Live sessions on the Whelk Server you run. Pick one to attach this device to it. \
         Attaching replays the session here. Your other devices keep their own record.",
    ));
    intro.add_css_class("whelk-prose");
    intro.set_xalign(0.0);
    intro.set_wrap(true);
    body.append(&intro);

    let failure = gtk4::Label::new(None);
    failure.add_css_class("whelk-failure");
    failure.set_wrap(true);
    failure.set_xalign(0.0);
    body.append(&failure);

    let empty = crate::tuck::figure(120);
    empty.set_visible(false);
    body.append(&empty);

    let status = gtk4::Label::new(Some("Reading your server's sessions…"));
    status.add_css_class("whelk-meta");
    status.set_xalign(0.0);
    body.append(&status);

    let list = gtk4::ListBox::new();
    list.set_selection_mode(gtk4::SelectionMode::None);
    body.append(&list);

    let notice = gtk4::Label::new(None);
    notice.add_css_class("whelk-prose");
    notice.set_wrap(true);
    notice.set_xalign(0.0);
    body.append(&notice);
    let link = gtk4::Label::new(None);
    link.add_css_class("whelk-meta");
    link.add_css_class("monospace");
    link.set_selectable(true);
    link.set_wrap(true);
    link.set_wrap_mode(gtk4::pango::WrapMode::Char);
    link.set_xalign(0.0);
    link.set_visible(false);
    body.append(&link);
    let sharer = Rc::new(Sharer {
        base_url: base_url.clone(),
        token: token.clone(),
        member: member.clone(),
        notice,
        failure: failure.clone(),
        link,
    });

    let rows: Rc<RefCell<Vec<whelk_server_client::HubSessionSummary>>> =
        Rc::new(RefCell::new(Vec::new()));

    {
        let (rows, failure, window) = (rows.clone(), failure.clone(), window.clone());
        list.connect_row_activated(move |_list, row| {
            let index = row.index();
            if index < 0 {
                return;
            }
            let summaries = rows.borrow();
            let Some(summary) = summaries.get(index as usize) else {
                return;
            };
            match attach(summary) {
                Ok(()) => window.close(),
                Err(sentence) => failure.set_text(&sentence),
            }
        });
    }

    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = sender.send(whelk_server_client::list_session_groups(
            &base_url,
            token.as_deref(),
            member.as_deref(),
        ));
    });
    {
        let (list, rows, status, failure, empty, sharer) = (
            list.clone(),
            rows.clone(),
            status.clone(),
            failure.clone(),
            empty.clone(),
            sharer.clone(),
        );
        gtk4::glib::timeout_add_local(std::time::Duration::from_millis(40), move || {
            let answer = match receiver.try_recv() {
                Ok(answer) => answer,
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    return gtk4::glib::ControlFlow::Continue;
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    status.set_text("");
                    failure.set_text("Whelk could not read the sessions. Try again.");
                    return gtk4::glib::ControlFlow::Break;
                }
            };
            status.set_text("");
            match answer {
                Ok(groups) => {
                    if groups.is_empty() {
                        empty.set_visible(true);
                        status.set_text("No live sessions on your server yet.");
                    }
                    // Flatten the groups into display order: each session, then
                    // its subagents. The flat order keeps the row index mapping
                    // to the right summary when a row is activated.
                    let mut flat: Vec<(whelk_server_client::HubSessionSummary, bool)> = Vec::new();
                    for group in groups {
                        flat.push((group.session, false));
                        for child in group.children {
                            flat.push((child, true));
                        }
                    }
                    while let Some(child) = list.first_child() {
                        list.remove(&child);
                    }
                    for (summary, is_child) in &flat {
                        list.append(&session_row(summary, *is_child, &sharer));
                    }
                    *rows.borrow_mut() = flat.into_iter().map(|(summary, _)| summary).collect();
                }
                Err(end) => failure.set_text(&whelk_server_client::sentence_for_end(&end)),
            }
            gtk4::glib::ControlFlow::Break
        });
    }

    let scroll = gtk4::ScrolledWindow::new();
    scroll.set_child(Some(&body));
    scroll.set_vexpand(true);
    let layout = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    layout.append(&adw::HeaderBar::new());
    layout.append(&scroll);
    window.set_content(Some(&layout));
    window.present();
}

fn status_word(status: &str) -> &'static str {
    match status {
        "waiting_for_you" => "waiting for you",
        "working" => "working",
        "done" => "done",
        _ => "idle",
    }
}

pub const SHARED_SENTENCE: &str =
    "Copied the read-only link. Anyone with a seat on this server who has it can follow this session.";
pub const UNSHARED_SENTENCE: &str = "Stopped sharing. The old link no longer opens this session.";

struct Sharer {
    base_url: String,
    token: Option<String>,
    member: Option<String>,
    notice: gtk4::Label,
    failure: gtk4::Label,
    link: gtk4::Label,
}

pub fn share_label(shared: bool) -> &'static str {
    if shared {
        "Stop sharing"
    } else {
        "Share read-only link"
    }
}

fn meta_text(summary: &whelk_server_client::HubSessionSummary, shared: bool) -> String {
    format!(
        "{}  {}  {} turns{}",
        status_word(&summary.status),
        summary.model,
        summary.turns,
        if shared { "  shared" } else { "" }
    )
}

fn share_button(
    summary: &whelk_server_client::HubSessionSummary,
    meta: &gtk4::Label,
    sharer: &Rc<Sharer>,
) -> gtk4::Button {
    let shared = Rc::new(Cell::new(summary.shared));
    let button = gtk4::Button::with_label(share_label(summary.shared));
    button.add_css_class("flat");
    button.set_valign(gtk4::Align::Center);
    let (sharer, meta, summary) = (sharer.clone(), meta.clone(), summary.clone());
    button.connect_clicked(move |button| {
        button.set_sensitive(false);
        let turn_on = !shared.get();
        let (base, token, member) = (
            sharer.base_url.clone(),
            sharer.token.clone(),
            sharer.member.clone(),
        );
        let (session_id, title) = (
            summary.session_id.clone(),
            crate::store::attach_session_title(&summary.workspace, &summary.session_id),
        );
        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let answer = if turn_on {
                whelk_server_client::share_session(
                    &base,
                    token.as_deref(),
                    member.as_deref(),
                    &session_id,
                )
                .map(|share| {
                    Some(whelk_server_client::encode_watch_link(
                        whelk_server_client::WatchLink {
                            url: base.clone(),
                            share,
                            title: Some(title),
                        },
                    ))
                })
            } else {
                whelk_server_client::unshare_session(
                    &base,
                    token.as_deref(),
                    member.as_deref(),
                    &session_id,
                )
                .map(|_| None)
            };
            let _ = sender.send(answer);
        });
        let (button, sharer, meta, shared, summary) = (
            button.clone(),
            sharer.clone(),
            meta.clone(),
            shared.clone(),
            summary.clone(),
        );
        gtk4::glib::timeout_add_local(std::time::Duration::from_millis(40), move || {
            let answer = match receiver.try_recv() {
                Ok(answer) => answer,
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    return gtk4::glib::ControlFlow::Continue;
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    button.set_sensitive(true);
                    return gtk4::glib::ControlFlow::Break;
                }
            };
            button.set_sensitive(true);
            match answer {
                Ok(link) => {
                    shared.set(link.is_some());
                    button.set_label(share_label(link.is_some()));
                    meta.set_text(&meta_text(&summary, link.is_some()));
                    sharer.failure.set_text("");
                    match link {
                        Some(link) => {
                            button.display().clipboard().set_text(&link);
                            sharer.notice.set_text(SHARED_SENTENCE);
                            sharer.link.set_text(&link);
                            sharer.link.set_visible(true);
                        }
                        None => {
                            sharer.notice.set_text(UNSHARED_SENTENCE);
                            sharer.link.set_visible(false);
                        }
                    }
                }
                Err(end) => sharer
                    .failure
                    .set_text(&whelk_server_client::sentence_for_end(&end)),
            }
            gtk4::glib::ControlFlow::Break
        });
    });
    button
}

fn session_row(
    summary: &whelk_server_client::HubSessionSummary,
    is_child: bool,
    sharer: &Rc<Sharer>,
) -> gtk4::ListBoxRow {
    let row = gtk4::ListBoxRow::new();
    row.set_activatable(true);
    row.add_css_class("whelk-row");

    let column = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
    column.set_margin_top(8);
    column.set_margin_bottom(8);
    column.set_margin_start(if is_child { 28 } else { 8 });
    column.set_margin_end(8);

    let name = crate::store::attach_session_title(&summary.workspace, &summary.session_id);
    let title = gtk4::Label::new(Some(&if is_child {
        format!("subagent  ·  {name}")
    } else {
        name
    }));
    title.add_css_class("whelk-title");
    title.set_xalign(0.0);
    column.append(&title);

    let meta_label = gtk4::Label::new(Some(&meta_text(summary, summary.shared)));
    meta_label.add_css_class("whelk-meta");
    meta_label.set_xalign(0.0);
    column.append(&meta_label);
    column.set_hexpand(true);

    let line = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    line.append(&column);
    line.append(&share_button(summary, &meta_label, sharer));
    row.set_child(Some(&line));
    row
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_share_control_names_the_next_action() {
        assert_eq!(share_label(false), "Share read-only link");
        assert_eq!(share_label(true), "Stop sharing");
    }
}
