use std::rc::Rc;

use gtk4::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::*;
use whelk_server_client::agents::{self as client, Agent, Habit};
use whelk_server_client::connector_setup::MemoryEntry;

use crate::window::App;

const READING: &str = "Reading the agents…";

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
    let window = window_with(parent, "Agents", &body, &status);
    draw_list(&body, &status, &base_url, &token);
    window.present();
}

fn draw_list(body: &gtk4::Box, status: &gtk4::Label, base_url: &str, token: &Option<String>) {
    let (body, status) = (body.clone(), status.clone());
    let (base_url, token) = (base_url.to_string(), token.clone());
    let work = {
        let (base_url, token) = (base_url.clone(), token.clone());
        move || client::agents(&base_url, token.as_deref())
    };
    run(work, move |result| {
        clear(&body);
        match result {
            Ok(agents) => {
                say(&status, "", false);
                body.append(&group_label("Agents"));
                body.append(&line(
                    "Each agent keeps its own instructions, memory and habits on this server.",
                    false,
                ));
                if agents.is_empty() {
                    body.append(&line("No agents on this server yet.", false));
                }
                for agent in &agents {
                    body.append(&agent_row(agent, &base_url, &token));
                }
                body.append(&add_row(&body, &status, &base_url, &token));
            }
            Err(end) => failed(&status, &end),
        }
    });
}

fn agent_row(agent: &Agent, base_url: &str, token: &Option<String>) -> gtk4::Box {
    let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    row.add_css_class("whelk-row");
    let name = gtk4::Label::new(Some(&format!(
        "{}{}",
        if agent.mascot.is_empty() {
            String::new()
        } else {
            format!("{} ", agent.mascot)
        },
        agent.name
    )));
    name.set_xalign(0.0);
    name.set_hexpand(true);
    row.append(&name);
    let manage = gtk4::Button::with_label("Manage");
    let (base_url, token, id, title) = (
        base_url.to_string(),
        token.clone(),
        agent.id.clone(),
        agent.name.clone(),
    );
    manage.connect_clicked(move |button| {
        if let Some(parent) = button.root().and_downcast::<gtk4::Window>() {
            present_detail(&parent, &base_url, &token, &id, &title);
        }
    });
    row.append(&manage);
    row
}

fn add_row(
    list_body: &gtk4::Box,
    status: &gtk4::Label,
    base_url: &str,
    token: &Option<String>,
) -> gtk4::Box {
    let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    row.add_css_class("whelk-row");
    let entry = gtk4::Entry::new();
    entry.set_placeholder_text(Some("New agent name"));
    entry.set_hexpand(true);
    row.append(&entry);
    let add = gtk4::Button::with_label("Add agent");
    let (list_body, status) = (list_body.clone(), status.clone());
    let (base_url, token) = (base_url.to_string(), token.clone());
    add.connect_clicked(move |_| {
        let name = entry.text().trim().to_string();
        if name.is_empty() {
            return;
        }
        let (base_url, token) = (base_url.clone(), token.clone());
        let (list_body, status) = (list_body.clone(), status.clone());
        let work = {
            let (base_url, token) = (base_url.clone(), token.clone());
            move || client::create_agent(&base_url, token.as_deref(), &name, "", "")
        };
        run(work, move |result| match result {
            Ok(_) => draw_list(&list_body, &status, &base_url, &token),
            Err(end) => failed(&status, &end),
        });
    });
    row.append(&add);
    row
}

fn present_detail(
    parent: &gtk4::Window,
    base_url: &str,
    token: &Option<String>,
    id: &str,
    title: &str,
) {
    let base_url = base_url.to_string();
    let token = token.clone();
    let id = id.to_string();
    let body = page();
    let status = line(READING, false);
    let window = window_with(parent, title, &body, &status);
    draw_detail(&body, &status, &base_url, &token, &id);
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
    let work = {
        let (base_url, token, id) = (base_url.clone(), token.clone(), id.clone());
        move || {
            (
                client::agents(&base_url, token.as_deref()),
                client::agent_memory(&base_url, token.as_deref(), &id),
                client::habits(&base_url, token.as_deref(), &id),
            )
        }
    };
    run(work, move |(agents, memory, habits)| {
        clear(&body);
        let agent = agents
            .ok()
            .and_then(|list| list.into_iter().find(|a| a.id == id));
        let soul = agent.map(|a| a.soul).unwrap_or_default();
        say(&status, "", false);
        body.append(&instructions_card(&soul, &base_url, &token, &id, &status));
        body.append(&group_label("Habits"));
        match habits {
            Ok(habits) if habits.is_empty() => body.append(&line("No habits yet.", false)),
            Ok(habits) => {
                for habit in &habits {
                    body.append(&habit_row(habit, &body, &status, &base_url, &token, &id));
                }
            }
            Err(end) => failed(&status, &end),
        }
        body.append(&group_label("Memory"));
        match memory {
            Ok(memory) if memory.is_empty() => body.append(&line("No memory yet.", false)),
            Ok(memory) => {
                for entry in &memory {
                    body.append(&memory_row(entry, &body, &status, &base_url, &token, &id));
                }
            }
            Err(end) => failed(&status, &end),
        }
        body.append(&add_memory_row(&body, &status, &base_url, &token, &id));
    });
}

fn instructions_card(
    soul: &str,
    base_url: &str,
    token: &Option<String>,
    id: &str,
    status: &gtk4::Label,
) -> gtk4::Box {
    let card = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
    card.add_css_class("whelk-row");
    card.append(&group_label("Instructions"));
    let view = gtk4::TextView::new();
    view.set_wrap_mode(gtk4::WrapMode::Word);
    view.buffer().set_text(soul);
    let framed = gtk4::ScrolledWindow::new();
    framed.set_min_content_height(120);
    framed.set_child(Some(&view));
    card.append(&framed);
    let save = gtk4::Button::with_label("Save instructions");
    let (base_url, token, id, status) = (
        base_url.to_string(),
        token.clone(),
        id.to_string(),
        status.clone(),
    );
    save.connect_clicked(move |_| {
        let buffer = view.buffer();
        let text = buffer
            .text(&buffer.start_iter(), &buffer.end_iter(), false)
            .to_string();
        let (base_url, token, id, status) =
            (base_url.clone(), token.clone(), id.clone(), status.clone());
        let work = {
            let (base_url, token, id) = (base_url.clone(), token.clone(), id.clone());
            move || client::update_soul(&base_url, token.as_deref(), &id, &text)
        };
        run(work, move |result| match result {
            Ok(_) => say(&status, "Saved the instructions.", false),
            Err(end) => failed(&status, &end),
        });
    });
    card.append(&save);
    card
}

fn habit_row(
    habit: &Habit,
    detail_body: &gtk4::Box,
    status: &gtk4::Label,
    base_url: &str,
    token: &Option<String>,
    id: &str,
) -> gtk4::Box {
    let row = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
    row.add_css_class("whelk-row");
    row.append(&line(
        &format!("{} — {}", habit.prompt, habit.cadence.line()),
        false,
    ));
    if let Some(outcome) = habit.outcome_line() {
        row.append(&line(outcome, false));
    }
    let actions = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let run_now = gtk4::Button::with_label("Run now");
    let pause = gtk4::Button::with_label(if habit.paused { "Resume" } else { "Pause" });
    let forget = gtk4::Button::with_label("Forget");
    actions.append(&run_now);
    actions.append(&pause);
    actions.append(&forget);
    row.append(&actions);

    let habit_id = habit.id.clone();
    let paused = habit.paused;
    {
        let (base_url, token, id, hid, status) = (
            base_url.to_string(),
            token.clone(),
            id.to_string(),
            habit_id.clone(),
            status.clone(),
        );
        run_now.connect_clicked(move |_| {
            let (base_url, token, id, hid, status) = (
                base_url.clone(),
                token.clone(),
                id.clone(),
                hid.clone(),
                status.clone(),
            );
            let work = {
                let (base_url, token, id, hid) =
                    (base_url.clone(), token.clone(), id.clone(), hid.clone());
                move || client::run_habit(&base_url, token.as_deref(), &id, &hid)
            };
            run(work, move |result| match result {
                Ok(()) => say(&status, "Running the habit now.", false),
                Err(end) => failed(&status, &end),
            });
        });
    }
    {
        let (base_url, token, id, hid, status, detail_body) = (
            base_url.to_string(),
            token.clone(),
            id.to_string(),
            habit_id.clone(),
            status.clone(),
            detail_body.clone(),
        );
        pause.connect_clicked(move |_| {
            let (base_url, token, id, hid, status, detail_body) = (
                base_url.clone(),
                token.clone(),
                id.clone(),
                hid.clone(),
                status.clone(),
                detail_body.clone(),
            );
            let work = {
                let (base_url, token, id, hid) =
                    (base_url.clone(), token.clone(), id.clone(), hid.clone());
                move || client::pause_habit(&base_url, token.as_deref(), &id, &hid, !paused)
            };
            run(work, move |result| match result {
                Ok(()) => draw_detail(&detail_body, &status, &base_url, &token, &id),
                Err(end) => failed(&status, &end),
            });
        });
    }
    {
        let (base_url, token, id, hid, status, detail_body) = (
            base_url.to_string(),
            token.clone(),
            id.to_string(),
            habit_id.clone(),
            status.clone(),
            detail_body.clone(),
        );
        forget.connect_clicked(move |_| {
            let (base_url, token, id, hid, status, detail_body) = (
                base_url.clone(),
                token.clone(),
                id.clone(),
                hid.clone(),
                status.clone(),
                detail_body.clone(),
            );
            let work = {
                let (base_url, token, id, hid) =
                    (base_url.clone(), token.clone(), id.clone(), hid.clone());
                move || client::forget_habit(&base_url, token.as_deref(), &id, &hid)
            };
            run(work, move |result| match result {
                Ok(()) => draw_detail(&detail_body, &status, &base_url, &token, &id),
                Err(end) => failed(&status, &end),
            });
        });
    }
    row
}

fn memory_row(
    entry: &MemoryEntry,
    detail_body: &gtk4::Box,
    status: &gtk4::Label,
    base_url: &str,
    token: &Option<String>,
    id: &str,
) -> gtk4::Box {
    let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    row.add_css_class("whelk-row");
    let text = gtk4::Label::new(Some(&entry.text));
    text.set_xalign(0.0);
    text.set_wrap(true);
    text.set_hexpand(true);
    row.append(&text);
    let forget = gtk4::Button::with_label("Forget");
    let (base_url, token, id, entry_id, status, detail_body) = (
        base_url.to_string(),
        token.clone(),
        id.to_string(),
        entry.id,
        status.clone(),
        detail_body.clone(),
    );
    forget.connect_clicked(move |_| {
        let (base_url, token, id, status, detail_body) = (
            base_url.clone(),
            token.clone(),
            id.clone(),
            status.clone(),
            detail_body.clone(),
        );
        let work = {
            let (base_url, token, id) = (base_url.clone(), token.clone(), id.clone());
            move || client::forget_memory(&base_url, token.as_deref(), &id, entry_id)
        };
        run(work, move |result| match result {
            Ok(()) => draw_detail(&detail_body, &status, &base_url, &token, &id),
            Err(end) => failed(&status, &end),
        });
    });
    row.append(&forget);
    row
}

fn add_memory_row(
    detail_body: &gtk4::Box,
    status: &gtk4::Label,
    base_url: &str,
    token: &Option<String>,
    id: &str,
) -> gtk4::Box {
    let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    row.add_css_class("whelk-row");
    let entry = gtk4::Entry::new();
    entry.set_placeholder_text(Some("Add a fact to remember"));
    entry.set_hexpand(true);
    row.append(&entry);
    let add = gtk4::Button::with_label("Remember");
    let (base_url, token, id, status, detail_body) = (
        base_url.to_string(),
        token.clone(),
        id.to_string(),
        status.clone(),
        detail_body.clone(),
    );
    add.connect_clicked(move |_| {
        let text = entry.text().trim().to_string();
        if text.is_empty() {
            return;
        }
        let (base_url, token, id, status, detail_body) = (
            base_url.clone(),
            token.clone(),
            id.clone(),
            status.clone(),
            detail_body.clone(),
        );
        let work = {
            let (base_url, token, id) = (base_url.clone(), token.clone(), id.clone());
            move || client::add_memory(&base_url, token.as_deref(), &id, &text)
        };
        run(work, move |result| match result {
            Ok(()) => draw_detail(&detail_body, &status, &base_url, &token, &id),
            Err(end) => failed(&status, &end),
        });
    });
    row.append(&add);
    row
}
