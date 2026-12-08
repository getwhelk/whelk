use std::cell::RefCell;
use std::rc::Rc;

use gtk4::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::*;
use whelk_server_client::tools::{self, ReviewedTool, ToolReview};

use crate::window::App;

enum Edit {
    Enabled(bool),
    Describe(String),
    Rollback(i64),
}

#[derive(Clone)]
struct Pane {
    base_url: String,
    token: Option<String>,
    review: Rc<RefCell<ToolReview>>,
    selected: Rc<RefCell<Option<String>>>,
    list: gtk4::Box,
    detail: gtk4::Box,
    leaflet: adw::Leaflet,
    status: gtk4::Label,
}

pub fn present(app: &Rc<App>, parent: &gtk4::Window) {
    let Some(server) = app.hubs().into_iter().next() else {
        return;
    };
    let window = adw::Window::new();
    window.set_transient_for(Some(parent));
    window.set_modal(true);
    window.set_title(Some("Tools"));
    window.set_default_size(860, 640);

    let list = column();
    let detail = column();
    let leaflet = adw::Leaflet::new();
    leaflet.set_can_navigate_back(true);
    leaflet.append(&scrolled(&list, 320));
    leaflet.append(&scrolled(&detail, 420));
    let status = line("Reading the tools\u{2026}", false);

    let pane = Pane {
        base_url: server.base_url.clone(),
        token: whelk_record::key::server_key(&server.id).ok().flatten(),
        review: Rc::default(),
        selected: Rc::default(),
        list,
        detail,
        leaflet: leaflet.clone(),
        status: status.clone(),
    };

    let body = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
    body.append(&leaflet);
    leaflet.set_vexpand(true);
    let footer = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    footer.set_margin_start(16);
    footer.set_margin_end(16);
    footer.set_margin_bottom(12);
    status.set_hexpand(true);
    footer.append(&status);
    let refresh = gtk4::Button::with_label("Refresh");
    let close = gtk4::Button::with_label("Close");
    footer.append(&refresh);
    footer.append(&close);
    body.append(&footer);
    {
        let window = window.clone();
        close.connect_clicked(move |_| window.close());
    }
    {
        let pane = pane.clone();
        refresh.connect_clicked(move |_| load(&pane));
    }
    load(&pane);
    window.set_content(Some(&body));
    window.present();
}

fn column() -> gtk4::Box {
    let column = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
    column.set_margin_top(16);
    column.set_margin_bottom(16);
    column.set_margin_start(16);
    column.set_margin_end(16);
    column
}

fn scrolled(child: &gtk4::Box, width: i32) -> gtk4::ScrolledWindow {
    let scroller = gtk4::ScrolledWindow::new();
    scroller.set_child(Some(child));
    scroller.set_min_content_width(width);
    scroller.set_hexpand(true);
    scroller
}

fn load(pane: &Pane) {
    let (base_url, token) = (pane.base_url.clone(), pane.token.clone());
    let pane = pane.clone();
    run(
        move || {
            tools::tool_review(&base_url, token.as_deref())
                .map_err(|end| whelk_server_client::sentence_for_end(&end))
        },
        move |answer| match answer {
            Ok(review) => {
                *pane.review.borrow_mut() = review;
                pane.status.set_text("");
                pane.status.remove_css_class("whelk-failure");
                draw(&pane);
            }
            Err(said) => fail(&pane, &said),
        },
    );
}

fn send(pane: &Pane, name: String, edit: Edit) {
    let (base_url, token) = (pane.base_url.clone(), pane.token.clone());
    pane.status.set_text("Sending the change\u{2026}");
    let pane = pane.clone();
    run(
        move || {
            let token = token.as_deref();
            match edit {
                Edit::Enabled(on) => tools::set_tool(&base_url, token, &name, on),
                Edit::Describe(text) => tools::describe_tool(&base_url, token, &name, &text),
                Edit::Rollback(version) => tools::rollback_tool(&base_url, token, &name, version),
            }
            .map_err(|end| whelk_server_client::sentence_for_end(&end))
        },
        move |answer| match answer {
            Ok(tool) => {
                pane.status.set_text(&format!("Saved {}.", tool.name));
                pane.status.remove_css_class("whelk-failure");
                tools::replace(&mut pane.review.borrow_mut(), tool);
                draw(&pane);
            }
            Err(said) => fail(&pane, &said),
        },
    );
}

fn fail(pane: &Pane, said: &str) {
    pane.status.set_text(said);
    pane.status.add_css_class("whelk-failure");
}

fn run<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
    done: impl Fn(Result<T, String>) + 'static,
) {
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = sender.send(work());
    });
    gtk4::glib::timeout_add_local(std::time::Duration::from_millis(60), move || {
        let answer = match receiver.try_recv() {
            Ok(answer) => answer,
            Err(std::sync::mpsc::TryRecvError::Empty) => return gtk4::glib::ControlFlow::Continue,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                Err("The server did not answer. Is it still reachable?".to_string())
            }
        };
        done(answer);
        gtk4::glib::ControlFlow::Break
    });
}

fn clear(container: &gtk4::Box) {
    while let Some(child) = container.first_child() {
        container.remove(&child);
    }
}

fn draw(pane: &Pane) {
    clear(&pane.list);
    let review = pane.review.borrow().clone();
    for (title, on) in [("Off", false), ("On", true)] {
        let group: Vec<&ReviewedTool> = review.tools.iter().filter(|t| t.enabled == on).collect();
        if group.is_empty() {
            continue;
        }
        pane.list.append(&label(title));
        for tool in group {
            pane.list.append(&tool_button(pane, tool));
        }
    }
    if !review.sources.is_empty() {
        pane.list.append(&label("OpenAPI sources"));
        for source in &review.sources {
            let drafting = if source.drafting {
                " Your model is drafting the descriptions."
            } else {
                ""
            };
            pane.list.append(&line(
                &format!("{} at {}.{drafting}", source.title, source.base_url),
                false,
            ));
        }
    }
    pane.list.append(&line(tools::RULE, false));
    let selected = pane.selected.borrow().clone();
    match selected.and_then(|name| review.tools.iter().find(|t| t.name == name).cloned()) {
        Some(tool) => draw_detail(pane, &tool),
        None => {
            clear(&pane.detail);
            pane.detail.append(&line(
                "Review a tool, edit what it tells the model, and turn it on.",
                false,
            ));
        }
    }
}

fn tool_button(pane: &Pane, tool: &ReviewedTool) -> gtk4::Button {
    let content = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
    let name = gtk4::Label::new(Some(&tool.name));
    name.set_xalign(0.0);
    name.add_css_class("whelk-mono");
    let origin = gtk4::Label::new(Some(&tools::origin_label(tool)));
    origin.set_xalign(0.0);
    origin.add_css_class("whelk-meta");
    content.append(&name);
    content.append(&origin);
    let button = gtk4::Button::new();
    button.set_child(Some(&content));
    button.add_css_class("flat");
    let (pane, chosen) = (pane.clone(), tool.name.clone());
    button.connect_clicked(move |_| {
        *pane.selected.borrow_mut() = Some(chosen.clone());
        draw(&pane);
        if let Some(detail) = pane.leaflet.last_child() {
            pane.leaflet.set_visible_child(&detail);
        }
    });
    button
}

fn draw_detail(pane: &Pane, tool: &ReviewedTool) {
    clear(&pane.detail);
    if pane.leaflet.is_folded() {
        let back = gtk4::Button::with_label("Back");
        back.set_halign(gtk4::Align::Start);
        let leaflet = pane.leaflet.clone();
        back.connect_clicked(move |_| {
            leaflet.navigate(adw::NavigationDirection::Back);
        });
        pane.detail.append(&back);
    }
    let name = gtk4::Label::new(Some(&tool.name));
    name.set_xalign(0.0);
    name.add_css_class("whelk-mono");
    pane.detail.append(&name);

    let toggle = gtk4::CheckButton::with_label("On for Work sessions");
    toggle.set_active(tool.enabled);
    {
        let (pane, tool_name) = (pane.clone(), tool.name.clone());
        toggle.connect_toggled(move |check| {
            send(&pane, tool_name.clone(), Edit::Enabled(check.is_active()));
        });
    }
    pane.detail.append(&toggle);
    pane.detail.append(&line(tools::LADDER_NOTE, false));

    pane.detail.append(&label("What the model reads"));
    let buffer = gtk4::TextBuffer::new(None);
    buffer.set_text(&tool.description);
    let editor = gtk4::TextView::with_buffer(&buffer);
    editor.set_wrap_mode(gtk4::WrapMode::WordChar);
    editor.set_size_request(-1, 120);
    pane.detail.append(&editor);
    let save = gtk4::Button::with_label("Save as a new version");
    save.set_halign(gtk4::Align::Start);
    {
        let (pane, tool_name) = (pane.clone(), tool.name.clone());
        save.connect_clicked(move |_| {
            let text = buffer
                .text(&buffer.start_iter(), &buffer.end_iter(), false)
                .to_string();
            if !text.trim().is_empty() {
                send(&pane, tool_name.clone(), Edit::Describe(text));
            }
        });
    }
    pane.detail.append(&save);

    pane.detail.append(&label("Versions"));
    for version in tool.versions.iter().rev() {
        let heading = gtk4::Label::new(Some(&tools::version_heading(version)));
        heading.set_xalign(0.0);
        heading.add_css_class("whelk-meta");
        pane.detail.append(&heading);
        for change in &version.diff {
            let (op, said) = (&change.op, &change.text);
            let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
            let mark = gtk4::Label::new(Some(tools::diff_marker(op)));
            mark.add_css_class("whelk-mono");
            match op.as_str() {
                tools::ADDED => mark.add_css_class("whelk-added"),
                tools::REMOVED => mark.add_css_class("whelk-removed"),
                _ => mark.add_css_class("whelk-meta"),
            }
            row.append(&mark);
            row.append(&line(said, false));
            pane.detail.append(&row);
        }
        if version.text != tool.description {
            let back = gtk4::Button::with_label("Roll back to this version");
            back.set_halign(gtk4::Align::Start);
            pane.detail.append(&back);
            let (pane, tool_name, to) = (pane.clone(), tool.name.clone(), version.version);
            back.connect_clicked(move |_| send(&pane, tool_name.clone(), Edit::Rollback(to)));
        }
    }
}

fn label(text: &str) -> gtk4::Label {
    let label = gtk4::Label::new(Some(text));
    label.add_css_class("whelk-group-label");
    label.set_xalign(0.0);
    label
}

fn line(text: &str, failure: bool) -> gtk4::Label {
    let label = gtk4::Label::new(Some(text));
    label.set_wrap(true);
    label.set_xalign(0.0);
    label.add_css_class(if failure {
        "whelk-failure"
    } else {
        "whelk-prose"
    });
    label
}
