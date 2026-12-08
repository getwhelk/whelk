use std::rc::Rc;

use gtk4::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::*;
use whelk_server_client::traces::{self, RunTrace};
use whelk_server_client::{list_sessions, HubSessionSummary};

use crate::window::App;

const READING: &str = "Reading the sessions…";

fn run<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static, done: impl Fn(T) + 'static) {
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = sender.send(work());
    });
    gtk4::glib::timeout_add_local(std::time::Duration::from_millis(60), move || match receiver
        .try_recv()
    {
        Ok(answer) => {
            done(answer);
            gtk4::glib::ControlFlow::Break
        }
        Err(std::sync::mpsc::TryRecvError::Empty) => gtk4::glib::ControlFlow::Continue,
        Err(std::sync::mpsc::TryRecvError::Disconnected) => gtk4::glib::ControlFlow::Break,
    });
}

fn clear(container: &gtk4::Box) {
    while let Some(child) = container.first_child() {
        container.remove(&child);
    }
}

fn group_label(text: &str) -> gtk4::Label {
    let label = gtk4::Label::new(Some(&text.to_uppercase()));
    label.add_css_class("whelk-label");
    label.set_xalign(0.0);
    label.set_margin_top(8);
    label
}

fn line(text: &str, failed: bool) -> gtk4::Label {
    let label = gtk4::Label::new(Some(text));
    label.add_css_class(if failed {
        "whelk-failure"
    } else {
        "whelk-prose"
    });
    label.set_xalign(0.0);
    label.set_wrap(true);
    label
}

fn mono(text: &str) -> gtk4::Label {
    let label = gtk4::Label::new(Some(text));
    label.add_css_class("whelk-mono");
    label.set_xalign(0.0);
    label.set_wrap(true);
    label
}

fn say(status: &gtk4::Label, text: &str, failed: bool) {
    status.set_text(text);
    if failed {
        status.add_css_class("whelk-failure");
    } else {
        status.remove_css_class("whelk-failure");
    }
}

fn failed(status: &gtk4::Label, end: &whelk_server_client::HubStreamEnd) {
    say(status, &whelk_server_client::sentence_for_end(end), true);
}

fn page() -> gtk4::Box {
    let body = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
    body.set_margin_top(16);
    body.set_margin_bottom(16);
    body.set_margin_start(16);
    body.set_margin_end(16);
    body
}

fn window_with(
    parent: &gtk4::Window,
    title: &str,
    body: &gtk4::Box,
    status: &gtk4::Label,
) -> adw::Window {
    let window = adw::Window::new();
    window.set_transient_for(Some(parent));
    window.set_modal(true);
    window.set_title(Some(title));
    window.set_default_size(720, 680);
    let scroller = gtk4::ScrolledWindow::new();
    scroller.set_child(Some(body));
    scroller.set_vexpand(true);
    let footer = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    footer.set_margin_start(16);
    footer.set_margin_end(16);
    footer.set_margin_bottom(12);
    status.set_hexpand(true);
    let close = gtk4::Button::with_label("Close");
    footer.append(status);
    footer.append(&close);
    {
        let window = window.clone();
        close.connect_clicked(move |_| window.close());
    }
    let layout = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    layout.append(&adw::HeaderBar::new());
    layout.append(&scroller);
    layout.append(&footer);
    window.set_content(Some(&layout));
    window
}

pub fn present(app: &Rc<App>, parent: &gtk4::Window) {
    let Some(server) = app.hubs().into_iter().next() else {
        return;
    };
    let base_url = server.base_url.clone();
    let token = whelk_record::key::server_key(&server.id).ok().flatten();
    let body = page();
    let status = line(READING, false);
    let window = window_with(parent, "Run traces", &body, &status);
    draw_list(&body, &status, &base_url, &token);
    window.present();
}

fn draw_list(body: &gtk4::Box, status: &gtk4::Label, base_url: &str, token: &Option<String>) {
    let (body, status) = (body.clone(), status.clone());
    let (base_url, token) = (base_url.to_string(), token.clone());
    let work = {
        let (base_url, token) = (base_url.clone(), token.clone());
        move || list_sessions(&base_url, token.as_deref(), None)
    };
    run(work, move |result| {
        clear(&body);
        match result {
            Ok(sessions) => {
                say(&status, "", false);
                body.append(&group_label("Sessions"));
                body.append(&line(
                    "Pick a session to read its run trace: each turn, each tool call with its rung, and any revert.",
                    false,
                ));
                if sessions.is_empty() {
                    body.append(&line("No sessions on this server yet.", false));
                }
                for session in &sessions {
                    body.append(&session_row(session, &base_url, &token));
                }
            }
            Err(end) => failed(&status, &end),
        }
    });
}

fn session_row(session: &HubSessionSummary, base_url: &str, token: &Option<String>) -> gtk4::Box {
    let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    row.add_css_class("whelk-row");
    let label = gtk4::Label::new(Some(&format!("{}  {} turns", session.model, session.turns)));
    label.set_xalign(0.0);
    label.set_hexpand(true);
    row.append(&label);
    let open = gtk4::Button::with_label("Trace");
    let (base_url, token, id) = (
        base_url.to_string(),
        token.clone(),
        session.session_id.clone(),
    );
    open.connect_clicked(move |button| {
        if let Some(parent) = button.root().and_downcast::<gtk4::Window>() {
            present_detail(&parent, &base_url, &token, &id);
        }
    });
    row.append(&open);
    row
}

fn present_detail(parent: &gtk4::Window, base_url: &str, token: &Option<String>, id: &str) {
    let body = page();
    let status = line(READING, false);
    let window = window_with(parent, "Run trace", &body, &status);
    draw_detail(&body, &status, base_url, token, id);
    window.present();
}

fn draw_detail(
    body: &gtk4::Box,
    status: &gtk4::Label,
    base_url: &str,
    token: &Option<String>,
    id: &str,
) {
    let (body, status) = (body.clone(), status.clone());
    let (base_url, token, id) = (base_url.to_string(), token.clone(), id.to_string());
    let work = move || traces::trace(&base_url, token.as_deref(), &id);
    run(work, move |result| {
        clear(&body);
        match result {
            Ok(trace) => {
                say(&status, "", false);
                render_trace(&body, &trace);
            }
            Err(end) => failed(&status, &end),
        }
    });
}

fn render_trace(body: &gtk4::Box, trace: &RunTrace) {
    if trace.turns.is_empty() {
        body.append(&line("No turns yet.", false));
        return;
    }
    for (index, turn) in trace.turns.iter().enumerate() {
        let model = turn.model.as_deref().unwrap_or("?");
        let stop = turn.stop_reason.as_deref().unwrap_or("-");
        body.append(&group_label(&format!("Turn {}", index + 1)));
        let tokens = turn
            .total_tokens
            .map(|t| format!("{t} tokens"))
            .unwrap_or_else(|| "tokens unknown".to_string());
        body.append(&mono(&format!("{model} · {stop} · {tokens}")));
        for call in &turn.tool_calls {
            let rung = call.rung.as_deref().unwrap_or("-");
            let status = call.status.as_deref().unwrap_or("-");
            let duration = call
                .duration_ms
                .map(|d| format!("{d}ms"))
                .unwrap_or_else(|| "-".to_string());
            let approval = if call.approval_requested {
                " · approval"
            } else {
                ""
            };
            body.append(&mono(&format!(
                "  {} · {rung} · {status} · {duration}{approval}",
                call.name
            )));
        }
        for revert in &turn.reverts {
            body.append(&mono(&format!("  reverted {revert}")));
        }
        for error in &turn.errors {
            body.append(&line(&format!("  error: {error}"), true));
        }
    }
}
