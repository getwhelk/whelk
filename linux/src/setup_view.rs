use std::cell::RefCell;
use std::rc::Rc;

use gtk4::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::*;

use crate::setup::{Hub, SetupState};
use crate::store::Server;
use crate::window::App;

type Redraw = Rc<dyn Fn()>;

pub fn present(app: &Rc<App>, parent: &adw::ApplicationWindow, done: impl Fn() + Clone + 'static) {
    let state = Rc::new(RefCell::new(SetupState::default()));

    let window = adw::Window::builder()
        .transient_for(parent)
        .modal(true)
        .title("Welcome to Whelk")
        .default_width(560)
        .default_height(620)
        .build();

    let heading = gtk4::Label::new(None);
    heading.add_css_class("whelk-title");
    heading.set_xalign(0.0);
    heading.set_wrap(true);

    let body = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
    body.set_vexpand(true);

    let failure = gtk4::Label::new(None);
    failure.add_css_class("whelk-failure");
    failure.set_wrap(true);
    failure.set_xalign(0.0);

    let back = gtk4::Button::with_label("Back");
    let next = gtk4::Button::with_label("Continue");
    next.add_css_class("whelk-send");

    let buttons = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    buttons.set_halign(gtk4::Align::End);
    buttons.append(&back);
    buttons.append(&next);

    let scroll = gtk4::ScrolledWindow::new();
    scroll.set_child(Some(&body));
    scroll.set_vexpand(true);

    let content = gtk4::Box::new(gtk4::Orientation::Vertical, 16);
    content.add_css_class("whelk-content");
    content.set_margin_top(20);
    content.set_margin_bottom(20);
    content.set_margin_start(24);
    content.set_margin_end(24);
    content.append(&heading);
    content.append(&scroll);
    content.append(&failure);
    content.append(&buttons);

    let layout = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    layout.append(&adw::HeaderBar::new());
    layout.append(&content);
    window.set_content(Some(&layout));

    let self_reference: Rc<RefCell<Option<Redraw>>> = Rc::new(RefCell::new(None));

    let redraw: Redraw = {
        let (state, body, heading, back, next, self_reference, app, parent) = (
            state.clone(),
            body.clone(),
            heading.clone(),
            back.clone(),
            next.clone(),
            self_reference.clone(),
            app.clone(),
            parent.clone(),
        );
        Rc::new(move || {
            while let Some(child) = body.first_child() {
                body.remove(&child);
            }
            let step = state.borrow().step;
            heading.set_text(state.borrow().step_title());
            back.set_sensitive(!state.borrow().is_first_step());
            next.set_label(if state.borrow().is_last_step() {
                "Start chatting"
            } else {
                "Continue"
            });
            next.set_sensitive(state.borrow().can_advance());
            let again = self_reference.borrow().clone();
            match step {
                crate::setup::WELCOME_STEP => welcome_step(&body),
                crate::setup::ANSWER_STEP => match &again {
                    Some(again) => answer_step(&body, &state, again, &app, &parent),
                    None => debug_assert!(false, "the setup flow drew before it could redraw"),
                },
                _ => review_step(&body, &state),
            }
        })
    };
    *self_reference.borrow_mut() = Some(redraw.clone());
    redraw();

    {
        let (state, redraw) = (state.clone(), redraw.clone());
        back.connect_clicked(move |_| {
            state.borrow_mut().retreat();
            redraw();
        });
    }

    {
        let (app, state, redraw, window, failure) = (
            app.clone(),
            state.clone(),
            redraw.clone(),
            window.clone(),
            failure.clone(),
        );
        next.connect_clicked(move |_| {
            if !state.borrow().is_last_step() {
                state.borrow_mut().advance();
                redraw();
                return;
            }
            if let Err(sentence) = finish(&app, &state.borrow()) {
                failure.set_text(&sentence);
                return;
            }
            window.close();
        });
    }

    {
        let done = done.clone();
        window.connect_close_request(move |_| {
            done();
            gtk4::glib::Propagation::Proceed
        });
    }

    window.present();
}

fn finish(app: &Rc<App>, state: &SetupState) -> Result<(), String> {
    complete_setup(app, state)?;
    for written in state.written_servers() {
        write_server(app, written)?;
    }
    Ok(())
}

fn finish_agent(app: &Rc<App>, state: &SetupState) -> Result<bool, String> {
    let Some(written) = state.agent_server() else {
        return Ok(false);
    };
    complete_setup(app, state)?;
    write_server(app, written)?;
    Ok(true)
}

fn complete_setup(app: &Rc<App>, state: &SetupState) -> Result<(), String> {
    app.set_setting(crate::window::SETTING_COMPLETED_SETUP_FLOW, "1")
        .map_err(|error| error.to_string())?;
    if let Some(choice) = state.approvals {
        app.set_setting(
            crate::setup::APPROVAL_POLICY_KEY,
            &crate::setup::approvals_stored(choice),
        )
        .map_err(|error| error.to_string())?;
    }
    Ok(())
}

fn write_server(app: &Rc<App>, written: crate::setup::WrittenServer) -> Result<(), String> {
    if let Some(refused) = app.add_refusal(written.kind, &written.base_url) {
        return Err(refused);
    }
    let id = crate::window::mint_server_id();
    if let Some(secret) = &written.api_key {
        crate::key::store_server_key(&id, secret).map_err(|error| error.to_string())?;
    }
    let server = Server {
        id,
        name: written.name,
        base_url: written.base_url,
        kind: written.kind.to_string(),
        dialect: written.dialect,
        default_model: None,
        has_api_key: written.api_key.is_some(),
        created_at: crate::window::now_ms_public(),
        workspace: None,
        cached_models_json: None,
        shared_from: None,
    };
    app.save_server(&server)
        .map_err(|error| error.to_string())?;
    crate::window::refresh_models(app, &server);
    Ok(())
}

fn welcome_step(body: &gtk4::Box) {
    body.append(&crate::tuck::figure(160));

    let claim = gtk4::Label::new(Some("Your AI, on your machines, in your record."));
    claim.add_css_class("whelk-title");
    claim.set_xalign(0.0);
    claim.set_wrap(true);
    claim.set_margin_top(10);
    body.append(&claim);

    let claim_detail = gtk4::Label::new(Some(
        "Ask anything, drive real work, keep every word of it. Whelk talks to the models you \
         choose, and the record stays on this machine unless you turn on sync.",
    ));
    claim_detail.add_css_class("whelk-prose");
    claim_detail.set_xalign(0.0);
    claim_detail.set_wrap(true);
    claim_detail.set_margin_top(6);
    body.append(&claim_detail);

    let rule = gtk4::Separator::new(gtk4::Orientation::Horizontal);
    rule.set_margin_top(14);
    rule.set_margin_bottom(4);
    body.append(&rule);

    for (title, detail) in [
        (
            "Answer with a model you run",
            "On this machine, a local runtime, or a badged cloud key. No server is required.",
        ),
        (
            "Add a server when you want",
            "A Whelk Server brings your agents and connectors. It is a choice, never a gate.",
        ),
        (
            "Your record stays here",
            "On this machine, until you turn on sync.",
        ),
    ] {
        let heading = gtk4::Label::new(Some(title));
        heading.add_css_class("whelk-prose");
        heading.set_xalign(0.0);
        heading.set_wrap(true);
        heading.set_margin_top(8);
        body.append(&heading);
        let under = gtk4::Label::new(Some(detail));
        under.add_css_class("whelk-prose");
        under.set_xalign(0.0);
        under.set_wrap(true);
        body.append(&under);
    }
    let footnote = gtk4::Label::new(Some(
        "No account at any step. Nothing leaves this machine until you test a server you named.",
    ));
    footnote.add_css_class("whelk-prose");
    footnote.set_xalign(0.0);
    footnote.set_wrap(true);
    footnote.set_margin_top(12);
    body.append(&footnote);
}

fn answer_step(
    body: &gtk4::Box,
    state: &Rc<RefCell<SetupState>>,
    redraw: &Redraw,
    app: &Rc<App>,
    parent: &adw::ApplicationWindow,
) {
    let drawn = state.borrow().hub;
    let drawn_token = state.borrow().hub_token.clone();

    body.append(&note(
        "Pick how Whelk answers. No server is required. You can add one any time in settings.",
    ));

    let mut first: Option<gtk4::CheckButton> = None;

    body.append(&group_label("Whelk Server"));
    body.append(&note(
        "One address answers for every model, agent and connector you run. It is the recommended \
         path.",
    ));

    let pair = gtk4::Button::with_label("Scan or paste a code");
    pair.add_css_class("whelk-row");
    pair.set_halign(gtk4::Align::Start);
    {
        let (app, parent) = (app.clone(), parent.clone());
        pair.connect_clicked(move |_| crate::pairing_view::present_with(&app, &parent, None));
    }
    body.append(&pair);
    body.append(&note(
        "One door for a device you own and for an invite to another device. Scan the code, paste \
         it, or find a server on your network and type its address.",
    ));

    let rule = gtk4::Separator::new(gtk4::Orientation::Horizontal);
    rule.set_margin_top(8);
    rule.set_margin_bottom(4);
    body.append(&rule);
    body.append(&group_label("Other ways to answer"));

    for choice in Hub::fallbacks() {
        let button = radio(body, &mut first, choice.label(), drawn == Some(choice));
        body.append(&note(choice.detail()));
        let (state, redraw, choice) = (state.clone(), redraw.clone(), choice);
        button.connect_toggled(move |button| {
            if button.is_active() && state.borrow().hub != Some(choice) {
                state.borrow_mut().hub = Some(choice);
                redraw();
            }
        });
    }

    if drawn == Some(Hub::ProviderDirect) {
        address_block(body, state, redraw, drawn);
    }

    if drawn == Some(Hub::CloudKey) {
        let key = gtk4::PasswordEntry::new();
        key.set_placeholder_text(Some("Your Anthropic API key"));
        key.set_text(&drawn_token);
        {
            let state = state.clone();
            key.connect_changed(move |entry| {
                state.borrow_mut().hub_token = entry.text().to_string();
            });
        }
        body.append(&group_label("Anthropic API key"));
        body.append(&key);
        body.append(&note(
            "Whelk sends your prompts to Anthropic when you use this key. No Whelk service is in \
             the path. Switch to a local model or your own server any time in settings.",
        ));
    }

    body.append(&group_label("Agent backend"));
    body.append(&note(
        "An opencode or ACP agent backend, reached at an address. Whelk adds it and opens your \
         first chat.",
    ));

    let agent = gtk4::Entry::new();
    agent.set_placeholder_text(Some("http://mac-studio.local:4096"));
    agent.set_text(&state.borrow().agent_address);
    {
        let state = state.clone();
        agent.connect_changed(move |entry| {
            state.borrow_mut().agent_address = entry.text().to_string();
        });
    }
    body.append(&agent);

    let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
    let add = gtk4::Button::with_label("Add agent");
    add.add_css_class("whelk-send");
    let result = gtk4::Label::new(None);
    result.set_xalign(0.0);
    result.set_wrap(true);
    result.add_css_class("whelk-prose");
    row.append(&add);
    row.append(&result);
    body.append(&row);
    {
        let (app, state, result) = (app.clone(), state.clone(), result.clone());
        add.connect_clicked(move |button| match finish_agent(&app, &state.borrow()) {
            Ok(true) => {
                if let Some(root) = button.root() {
                    if let Ok(window) = root.downcast::<gtk4::Window>() {
                        window.close();
                    }
                }
            }
            Ok(false) => {
                let typed = state.borrow().agent_address.clone();
                result.set_text(&crate::reach::unreadable(
                    &typed,
                    "http://mac-studio.local:4096",
                ));
            }
            Err(sentence) => result.set_text(&sentence),
        });
    }
}

fn address_block(
    body: &gtk4::Box,
    state: &Rc<RefCell<SetupState>>,
    redraw: &Redraw,
    drawn: Option<Hub>,
) {
    let placeholder = match drawn {
        Some(Hub::ProviderDirect) => "localhost:1234",
        _ => "mac-studio.local:41235",
    };
    let address = gtk4::Entry::new();
    address.set_placeholder_text(Some(placeholder));
    address.set_text(&state.borrow().hub_address);
    {
        let state = state.clone();
        address.connect_changed(move |entry| {
            state.borrow_mut().hub_address = entry.text().to_string();
        });
    }
    body.append(&group_label("Address"));
    body.append(&address);
    scan_row(body, state, redraw);
    test_row(body, state, drawn);
}

fn test_row(body: &gtk4::Box, state: &Rc<RefCell<SetupState>>, drawn: Option<Hub>) {
    let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
    let button = gtk4::Button::with_label("Test");
    button.add_css_class("whelk-row");
    let result = gtk4::Label::new(None);
    result.set_xalign(0.0);
    result.set_wrap(true);
    result.add_css_class("whelk-prose");
    row.append(&button);
    row.append(&result);
    body.append(&row);

    let placeholder = "mac-studio.local:41235";
    let is_hub = drawn.and_then(|hub| hub.server_kind()) == Some(crate::setup::KIND_WHELK_HUB);
    let (state, result_label) = (state.clone(), result.clone());
    button.connect_clicked(move |button| {
        let typed = state.borrow().hub_address.clone();
        let Some(base_url) = crate::address::usable(&typed) else {
            result_label.set_text(&crate::reach::unreadable(&typed, placeholder));
            return;
        };
        let token = state.borrow().hub_token.clone();
        button.set_sensitive(false);
        result_label.set_text("Testing");
        let (sender, receiver) = std::sync::mpsc::channel::<Option<crate::reach::Reached>>();
        std::thread::spawn(move || {
            let token = (!token.is_empty()).then_some(token);
            let answered = if is_hub {
                crate::reach::test_hub(&base_url, token.as_deref())
            } else {
                crate::reach::test_server(&base_url, token.as_deref())
            };
            let _ = sender.send(answered);
        });
        let (button, result_label) = (button.clone(), result_label.clone());
        gtk4::glib::timeout_add_local(std::time::Duration::from_millis(120), move || {
            let answered = match receiver.try_recv() {
                Ok(answered) => answered,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    button.set_sensitive(true);
                    result_label.set_text(crate::reach::no_answer());
                    return gtk4::glib::ControlFlow::Break;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    return gtk4::glib::ControlFlow::Continue
                }
            };
            button.set_sensitive(true);
            result_label.set_text(&match answered {
                Some(reached) => crate::reach::sentence(&reached),
                None => crate::reach::no_answer().to_string(),
            });
            gtk4::glib::ControlFlow::Break
        });
    });
}

fn scan_row(body: &gtk4::Box, state: &Rc<RefCell<SetupState>>, redraw: &Redraw) {
    let found = gtk4::Box::new(gtk4::Orientation::Vertical, 8);

    let button = gtk4::Button::with_label("Look for servers on your network");
    button.add_css_class("whelk-row");
    button.set_halign(gtk4::Align::Start);
    body.append(&button);
    body.append(&found);

    let (state, redraw, found) = (state.clone(), redraw.clone(), found.clone());
    button.connect_clicked(move |button| {
        button.set_sensitive(false);
        while let Some(child) = found.first_child() {
            found.remove(&child);
        }
        found.append(&note("Looking for servers on your network…"));

        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut answered = crate::discovery::sweep(
                crate::discovery::THIS_MACHINE,
                &crate::discovery::http_probe,
                &crate::discovery::http_identity,
            );
            for candidate in crate::discovery::sweep_lan() {
                if !answered
                    .iter()
                    .any(|found| found.base_url == candidate.base_url)
                {
                    answered.push(candidate);
                }
            }
            let _ = sender.send(answered);
        });

        let (state, redraw, found, button) =
            (state.clone(), redraw.clone(), found.clone(), button.clone());
        gtk4::glib::timeout_add_local(std::time::Duration::from_millis(60), move || {
            let answered = match receiver.try_recv() {
                Ok(answered) => answered,
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    return gtk4::glib::ControlFlow::Continue
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    button.set_sensitive(true);
                    return gtk4::glib::ControlFlow::Break;
                }
            };
            while let Some(child) = found.first_child() {
                found.remove(&child);
            }
            button.set_sensitive(true);
            if answered.is_empty() {
                found.append(&note(
                    "No server answered on your network. Type an address above, or start your \
                     server and look again.",
                ));
                return gtk4::glib::ControlFlow::Break;
            }
            for candidate in answered {
                let base_url = candidate.base_url.clone();
                let pick = gtk4::Button::with_label(&candidate.name);
                pick.add_css_class("whelk-row");
                pick.set_halign(gtk4::Align::Start);
                let (state, redraw) = (state.clone(), redraw.clone());
                pick.connect_clicked(move |_| {
                    state.borrow_mut().hub_address = base_url.clone();
                    redraw();
                });
                found.append(&pick);
            }
            gtk4::glib::ControlFlow::Break
        });
    });
}

fn review_step(body: &gtk4::Box, state: &Rc<RefCell<SetupState>>) {
    for row in state.borrow().summary() {
        let line = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        line.add_css_class("whelk-row");

        let term = gtk4::Label::new(Some(&row.term));
        term.add_css_class("whelk-label");
        term.set_xalign(0.0);
        term.set_width_chars(16);

        let detail = gtk4::Label::new(Some(&row.detail));
        detail.add_css_class("whelk-prose");
        detail.set_xalign(0.0);
        detail.set_hexpand(true);
        detail.set_wrap(true);

        line.append(&term);
        line.append(&detail);
        body.append(&line);

        if !row.applied {
            body.append(&note("Recorded here. Whelk does not apply this yet."));
        }
    }
    body.append(&note(
        "Approvals, the default model and routing use the recommended defaults. Change them any \
         time in settings.",
    ));
}

fn radio(
    body: &gtk4::Box,
    first: &mut Option<gtk4::CheckButton>,
    label: &str,
    active: bool,
) -> gtk4::CheckButton {
    let button = gtk4::CheckButton::with_label(label);
    match first {
        Some(group) => button.set_group(Some(group)),
        None => *first = Some(button.clone()),
    }
    button.set_active(active);
    body.append(&button);
    button
}

fn group_label(text: &str) -> gtk4::Label {
    let label = gtk4::Label::new(Some(&text.to_uppercase()));
    label.add_css_class("whelk-label");
    label.set_xalign(0.0);
    label.set_margin_top(8);
    label
}

pub(crate) fn mark_area(size: i32, form: whelk_core::mark::MarkForm) -> gtk4::DrawingArea {
    let area = gtk4::DrawingArea::new();
    area.set_content_width(size);
    area.set_content_height(size);
    area.set_halign(gtk4::Align::Center);
    area.add_css_class("whelk-mark");
    area.update_property(&[gtk4::accessible::Property::Label("Whelk")]);
    let points: std::rc::Rc<Vec<whelk_core::mark::MarkPoint>> =
        std::rc::Rc::new(whelk_core::mark::mark_path(form));
    area.set_draw_func(move |area, cairo, width, height| {
        if points.len() < 2 {
            return;
        }
        let side = f64::from(width.min(height));
        let origin_x = (f64::from(width) - side) / 2.0;
        let origin_y = (f64::from(height) - side) / 2.0;
        for (index, point) in points.iter().enumerate() {
            let (x, y) = (origin_x + point.x * side, origin_y + point.y * side);
            if index == 0 {
                cairo.move_to(x, y);
            } else {
                cairo.line_to(x, y);
            }
        }
        let accent = area.color();
        cairo.set_source_rgba(
            f64::from(accent.red()),
            f64::from(accent.green()),
            f64::from(accent.blue()),
            f64::from(accent.alpha()),
        );
        cairo.set_line_width((side / 48.0).max(1.0));
        cairo.set_line_cap(gtk4::cairo::LineCap::Round);
        cairo.set_line_join(gtk4::cairo::LineJoin::Round);
        let _ = cairo.stroke();
    });
    area
}

fn note(text: &str) -> gtk4::Label {
    let label = gtk4::Label::new(Some(text));
    label.add_css_class("whelk-meta");
    label.set_xalign(0.0);
    label.set_wrap(true);
    label
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_gated_step_is_drawn_with_its_redraw() {
        let flow = include_str!("setup.rs");
        let view = include_str!("setup_view.rs");

        let gate = flow
            .split("pub fn can_advance")
            .nth(1)
            .expect("can_advance is where the gates live");
        let body = gate.split('}').next().unwrap_or_default();
        let gated: Vec<&str> = body
            .lines()
            .filter(|line| line.contains("_STEP =>"))
            .map(|line| line.split_whitespace().next().unwrap_or_default())
            .filter(|name| name.ends_with("_STEP"))
            .collect();
        assert!(
            !gated.is_empty(),
            "no gated step was found, so this check would pass on anything"
        );

        for step in gated {
            let arm = view
                .split(&format!("crate::setup::{step} =>"))
                .nth(1)
                .unwrap_or_else(|| panic!("{step} is gated and nothing in the view draws it"));
            let head: String = arm.chars().take(200).collect();
            assert!(
                head.contains("again"),
                "{step} is gated, so its draw must take the redraw. Continue reads \
                 can_advance() only when the step is drawn, so without it the button \
                 stays dead after the person answers.\nDraw arm was:\n{head}"
            );
        }
    }
}
