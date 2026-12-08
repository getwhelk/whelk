use std::cell::RefCell;
use std::rc::Rc;

use gtk4::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::*;

use crate::window::App;

pub fn present(app: &Rc<App>, parent: &adw::ApplicationWindow, conversation_id: &str) {
    let server = app
        .server_for_public(conversation_id)
        .or_else(|| app.server().ok().flatten());
    let models: Vec<String> = server
        .as_ref()
        .map(|server| server.cached_models())
        .unwrap_or_default();

    let current_model = app.conversation_model(conversation_id);
    let current_effort = app
        .store
        .borrow()
        .conversation_by_id(conversation_id)
        .ok()
        .flatten()
        .and_then(|row| row.reasoning_effort);

    let chosen_model: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(current_model.clone()));
    let chosen_effort: Rc<RefCell<String>> = Rc::new(RefCell::new(
        current_effort.unwrap_or_else(|| "medium".to_string()),
    ));

    let window = adw::Window::builder()
        .transient_for(parent)
        .modal(true)
        .title("Model")
        .default_width(460)
        .default_height(520)
        .build();

    let body = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
    body.add_css_class("whelk-content");
    body.set_margin_top(20);
    body.set_margin_bottom(20);
    body.set_margin_start(24);
    body.set_margin_end(24);

    let effort_section = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
    effort_section.append(&group_label("Effort"));
    let mut effort_first: Option<gtk4::CheckButton> = None;
    for level in ["low", "medium", "high"] {
        let button = gtk4::CheckButton::with_label(match level {
            "low" => "Low",
            "high" => "High",
            _ => "Medium",
        });
        match &effort_first {
            Some(first) => button.set_group(Some(first)),
            None => effort_first = Some(button.clone()),
        }
        button.set_active(chosen_effort.borrow().as_str() == level);
        let chosen_effort = chosen_effort.clone();
        button.connect_toggled(move |button| {
            if button.is_active() {
                *chosen_effort.borrow_mut() = level.to_string();
            }
        });
        effort_section.append(&button);
    }

    body.append(&group_label("Model"));
    let model_group = gtk4::Box::new(gtk4::Orientation::Vertical, 2);

    let automatic = gtk4::CheckButton::with_label("Automatic");
    automatic.set_active(chosen_model.borrow().is_none());
    {
        let (chosen_model, effort_section) = (chosen_model.clone(), effort_section.clone());
        automatic.connect_toggled(move |button| {
            if button.is_active() {
                *chosen_model.borrow_mut() = None;
                update_effort_visibility(&effort_section, &None);
            }
        });
    }
    model_group.append(&automatic);

    let mut listed: Vec<String> = models.clone();
    if let Some(model) = chosen_model.borrow().clone() {
        if !listed.iter().any(|id| id == &model) {
            listed.insert(0, model);
        }
    }
    for id in listed {
        let button = gtk4::CheckButton::with_label(&id);
        button.set_group(Some(&automatic));
        button.set_active(chosen_model.borrow().as_deref() == Some(id.as_str()));
        let (chosen_model, effort_section) = (chosen_model.clone(), effort_section.clone());
        button.connect_toggled(move |button| {
            if button.is_active() {
                *chosen_model.borrow_mut() = Some(id.clone());
                update_effort_visibility(&effort_section, &Some(id.clone()));
            }
        });
        model_group.append(&button);
    }
    body.append(&model_group);

    update_effort_visibility(&effort_section, &chosen_model.borrow());
    body.append(&effort_section);

    let save = gtk4::Button::with_label("Save");
    save.add_css_class("whelk-send");
    save.set_halign(gtk4::Align::Start);
    save.set_margin_top(8);
    {
        let app = app.clone();
        let window = window.clone();
        let conversation_id = conversation_id.to_string();
        let chosen_model = chosen_model.clone();
        let chosen_effort = chosen_effort.clone();
        save.connect_clicked(move |_| {
            let model = chosen_model.borrow().clone();
            let reasoning = model
                .as_deref()
                .map(|model| whelk_core::reasoning::is_reasoning_model(model.to_string()))
                .unwrap_or(false);
            let effort = reasoning
                .then(|| {
                    whelk_core::reasoning::reasoning_effort_from_wire(
                        chosen_effort.borrow().clone(),
                    )
                })
                .flatten()
                .map(whelk_core::reasoning::reasoning_effort_openai);
            {
                let store = app.store.borrow();
                let _ = store.set_model_id(&conversation_id, model.as_deref());
                let _ = store.set_reasoning_effort(&conversation_id, effort.as_deref());
            }
            app.refresh_model_badge();
            window.close();
        });
    }

    body.append(&save);

    let scroll = gtk4::ScrolledWindow::new();
    scroll.set_child(Some(&body));
    scroll.set_vexpand(true);
    let layout = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    layout.append(&adw::HeaderBar::new());
    layout.append(&scroll);
    window.set_content(Some(&layout));
    window.present();
}

fn update_effort_visibility(section: &gtk4::Box, model: &Option<String>) {
    let reasoning = model
        .as_deref()
        .map(|model| whelk_core::reasoning::is_reasoning_model(model.to_string()))
        .unwrap_or(false);
    section.set_visible(reasoning);
}

fn group_label(text: &str) -> gtk4::Label {
    let label = gtk4::Label::new(Some(&text.to_uppercase()));
    label.add_css_class("whelk-label");
    label.set_xalign(0.0);
    label.set_margin_top(8);
    label
}
