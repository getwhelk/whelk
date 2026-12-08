use std::rc::Rc;

use gtk4::prelude::*;

use crate::window::App;

pub fn present(app: &Rc<App>, main: &libadwaita::ApplicationWindow) {
    if let Some(existing) = app.quick_chat.borrow().as_ref() {
        existing.present();
        return;
    }
    let window = build(app, main);
    window.present();
    *app.quick_chat.borrow_mut() = Some(window);
}

fn build(app: &Rc<App>, main: &libadwaita::ApplicationWindow) -> gtk4::Window {
    let window = gtk4::Window::new();
    window.set_title(Some("Whelk"));
    window.set_default_size(420, 520);
    window.set_application(main.application().as_ref());
    window.set_transient_for(Some(main));

    let transcript = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
    transcript.set_margin_top(12);
    transcript.set_margin_bottom(12);
    transcript.set_margin_start(14);
    transcript.set_margin_end(14);

    crate::window::install_transcript(app, &transcript);

    let entry = crate::window::Composer::new();
    entry.set_placeholder_text(Some("Message"));

    let send = gtk4::Button::with_label("Send");
    send.add_css_class("whelk-send");

    let composer = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    composer.add_css_class("whelk-composer");
    composer.set_margin_top(10);
    composer.set_margin_bottom(10);
    composer.set_margin_start(14);
    composer.set_margin_end(14);
    composer.append(entry.widget());
    composer.append(&send);

    let arm = gtk4::Button::with_label("Add a workspace");
    arm.set_tooltip_text(Some(
        "Choose the agent server, the workspace and the approval rung for a Work task.",
    ));
    arm.set_visible(!app.agent_servers().is_empty());
    arm.set_halign(gtk4::Align::End);
    arm.set_margin_top(8);
    arm.set_margin_end(14);
    {
        let (app, main, transcript) = (app.clone(), main.clone(), transcript.clone());
        arm.connect_clicked(move |_| arm_quick_chat(&app, &main, &transcript));
    }

    let layout = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    layout.append(&arm);
    layout.append(&transcript);
    layout.append(&composer);
    window.set_child(Some(&layout));

    app.transcripts.borrow_mut().push(transcript.clone());
    crate::window::render_transcript(app, &transcript);

    {
        let (app, transcript, entry) = (app.clone(), transcript.clone(), entry.clone());
        send.connect_clicked(move |_| submit(&app, &transcript, &entry));
    }
    {
        let (app, transcript) = (app.clone(), transcript.clone());
        entry.connect_activate(move |entry| submit(&app, &transcript, entry));
    }

    let controller = gtk4::EventControllerKey::new();
    {
        let window = window.clone();
        controller.connect_key_pressed(move |_, key, _, _| {
            if key == gtk4::gdk::Key::Escape {
                window.close();
                return gtk4::glib::Propagation::Stop;
            }
            gtk4::glib::Propagation::Proceed
        });
    }
    window.add_controller(controller);

    {
        let app = app.clone();
        window.connect_close_request(move |_| {
            *app.quick_chat.borrow_mut() = None;
            gtk4::glib::Propagation::Proceed
        });
    }

    window
}

fn arm_quick_chat(app: &Rc<App>, main: &libadwaita::ApplicationWindow, transcript: &gtk4::Box) {
    let selected = app.selected.borrow().clone();
    let Some(id) = selected.or_else(|| quick_chat_conversation(app)) else {
        return;
    };
    *app.selected.borrow_mut() = Some(id.clone());
    crate::window::render_transcript(app, transcript);
    let (held_app, held_transcript) = (app.clone(), transcript.clone());
    let held_id = id.clone();
    crate::arm_view::present(app, main, &id, move |choice| {
        crate::window::arm_with(&held_app, &held_transcript, &held_id, choice)
    });
}

fn submit(app: &Rc<App>, transcript: &gtk4::Box, entry: &crate::window::Composer) {
    let text = entry.text().to_string();
    if text.trim().is_empty() {
        return;
    }
    if let Some(id) = app.selected.borrow().clone() {
        if app.turn_is_running(&id) {
            crate::window::present_notice_in(
                transcript,
                "This chat is answering. Wait for it, or stop it in Whelk.",
            );
            return;
        }
    }
    if app.selected.borrow().is_none() {
        if let Ok(None) = app.server() {
            crate::window::present_notice_in(
                transcript,
                "No server yet. Open Whelk and add one from the Servers button.",
            );
            return;
        }
        let Some(id) = quick_chat_conversation(app) else {
            crate::window::present_notice_in(
                transcript,
                "The quick chat could not open a chat. Open Whelk and start one there.",
            );
            return;
        };
        *app.selected.borrow_mut() = Some(id);
        crate::window::render_transcript(app, transcript);
    }
    crate::window::send_message(app, transcript, entry, text);
}

/// The conversation the quick chat continues when none is selected: the one
/// it opened last time, or a new one it remembers, the way the menu bar chat
/// on a Mac keeps its own.
fn quick_chat_conversation(app: &Rc<App>) -> Option<String> {
    let remembered = app.setting(SETTING_QUICK_CHAT_CONVERSATION).ok().flatten();
    if let Some(id) = remembered {
        let exists = app
            .store
            .borrow()
            .conversations()
            .ok()?
            .into_iter()
            .any(|row| row.id == id);
        if exists {
            return Some(id);
        }
    }
    let now = crate::window::now_ms_public();
    let conversation = crate::store::Conversation {
        id: crate::window::mint_id("conv"),
        title: "Quick chat".to_string(),
        created_at: now,
        updated_at: now,
        pinned: false,
        server_id: None,
        model_id: app
            .server()
            .ok()
            .flatten()
            .and_then(|row| row.default_model),
        system_prompt: None,
        reasoning_effort: None,
        preset_connector_ids: Vec::new(),
    };
    app.store.borrow().create_conversation(&conversation).ok()?;
    let _ = app.set_setting(SETTING_QUICK_CHAT_CONVERSATION, &conversation.id);
    Some(conversation.id)
}

const SETTING_QUICK_CHAT_CONVERSATION: &str = "quick_chat_conversation_id";

#[cfg(test)]
mod tests {
    #[test]
    fn the_quick_chat_writes_through_the_main_window_path() {
        let whole = include_str!("quick_chat.rs");
        let source = &whole[..whole.find("#[cfg(test)]").expect("a test module")];

        assert!(
            source.contains("crate::window::send_message("),
            "the quick chat must send through the main window's path"
        );
        assert!(
            source.contains("crate::window::render_transcript("),
            "the quick chat must draw with the main window's renderer"
        );

        assert!(
            source.contains("app.turn_is_running("),
            "the quick chat must refuse while a turn is running"
        );
        assert!(
            source.contains("app.selected.borrow().is_none()"),
            "the quick chat must refuse with nothing selected"
        );
        assert!(
            source.contains("crate::arm_view::present("),
            "the quick chat must offer the arming target and the approval rung"
        );
        assert!(
            source.contains("set_transient_for("),
            "the quick chat must be transient for the main window"
        );

        for forbidden in ["parse_command", "append_batch", "ChatStreamDecoder"] {
            assert!(
                !source.contains(forbidden),
                "the quick chat names {forbidden}, which belongs to the one send path it shares"
            );
        }
    }
}
