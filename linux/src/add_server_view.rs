//! One guided "Add a server" flow (WHK-1578 Part 1).
//!
//! It replaces four separate entry points: discovery, pair a Whelk Server, the
//! seat join, and the manual add. One Settings action opens it. The flow leads
//! with discovery, then a pasted code or link, then an address. Each path
//! folds the logic that already exists: `discovery::sweep` and `sweep_lan` for
//! the scan, `pairing_view` for a roster code, `seat_view` for a seat invite,
//! and `reach` plus `ServerStore` for the manual add.

use std::cell::RefCell;
use std::rc::Rc;

use gtk4::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::*;

use crate::window::App;

/// Each manual by-address kind. Whelk Server is first; a cloud provider is a
/// badged opt-in. The model cannot change the host: it comes from the person.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    WhelkServer,
    Runtime,
    Cloud,
    OpenRouter,
    Agent,
}

impl Kind {
    fn all() -> [Kind; 5] {
        [
            Kind::WhelkServer,
            Kind::Runtime,
            Kind::Cloud,
            Kind::OpenRouter,
            Kind::Agent,
        ]
    }

    fn label(self) -> &'static str {
        match self {
            Kind::WhelkServer => "A Whelk Server",
            Kind::Runtime => "A local runtime",
            Kind::Cloud => "A cloud provider: Anthropic",
            Kind::OpenRouter => "A cloud provider: OpenRouter",
            Kind::Agent => "Another agent backend",
        }
    }

    fn detail(self) -> &'static str {
        match self {
            Kind::WhelkServer => {
                "Your agents and connectors at one address. A choice, not a requirement."
            }
            Kind::Runtime => "LM Studio, Ollama, mlx-lm, vLLM or llama.cpp, reached directly.",
            Kind::Cloud => "Anthropic (Claude). Your prompts go to Anthropic, badged on each turn.",
            Kind::OpenRouter => "OpenRouter. Your prompts go to OpenRouter, badged on each turn.",
            Kind::Agent => "An OpenCode or ACP agent backend, reached at an address.",
        }
    }

    fn wire(self) -> &'static str {
        match self {
            Kind::WhelkServer => crate::setup::KIND_WHELK_HUB,
            Kind::Runtime => crate::setup::KIND_OPENAI_COMPAT,
            Kind::Cloud => crate::setup::KIND_ANTHROPIC,
            Kind::OpenRouter => crate::setup::KIND_OPENAI_COMPAT,
            Kind::Agent => crate::setup::KIND_OPENCODE,
        }
    }

    fn needs_address(self) -> bool {
        !matches!(self, Kind::Cloud | Kind::OpenRouter)
    }

    fn is_hub(self) -> bool {
        matches!(self, Kind::WhelkServer)
    }

    fn placeholder(self) -> &'static str {
        match self {
            Kind::WhelkServer => "mac-studio.local:41235",
            Kind::Runtime => "localhost:1234",
            Kind::Agent => "localhost:4096",
            Kind::Cloud | Kind::OpenRouter => "",
        }
    }

    fn cloud_base(self) -> &'static str {
        match self {
            Kind::OpenRouter => "https://openrouter.ai/api/v1",
            _ => "https://api.anthropic.com",
        }
    }
}

pub fn present(app: &Rc<App>, parent: &adw::ApplicationWindow) {
    present_with(app, parent, None);
}

/// The flow with a code already pasted, for a `whelk://pair` or `whelk://seat`
/// link. It reads the code at once and routes to the matching path.
pub fn present_with(app: &Rc<App>, parent: &adw::ApplicationWindow, initial: Option<&str>) {
    let window = adw::Window::new();
    window.set_transient_for(Some(parent));
    window.set_modal(true);
    window.set_title(Some("Add a server"));
    window.set_default_size(560, 640);

    let body = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
    body.set_margin_top(16);
    body.set_margin_bottom(16);
    body.set_margin_start(16);
    body.set_margin_end(16);

    let intro = line(
        "Find a server on your network, paste a code or link, or type an address. Whelk Server is \
         a choice, not a requirement. Nothing leaves this machine until you test an address you \
         name.",
        false,
    );
    body.append(&intro);

    network_section(app, &window, &body);
    code_section(app, parent, &window, &body, initial);
    address_section(app, &window, &body);

    let close = gtk4::Button::with_label("Close");
    close.set_halign(gtk4::Align::End);
    {
        let window = window.clone();
        close.connect_clicked(move |_| window.close());
    }
    body.append(&close);

    let scroll = gtk4::ScrolledWindow::new();
    scroll.set_child(Some(&body));
    scroll.set_vexpand(true);

    let layout = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    layout.append(&adw::HeaderBar::new());
    layout.append(&scroll);
    window.set_content(Some(&layout));
    window.present();
}

// MARK: On your network

fn network_section(app: &Rc<App>, window: &adw::Window, body: &gtk4::Box) {
    body.append(&heading("On your network"));
    body.append(&note(
        "Whelk looks on this machine and your network for a Whelk Server and for LM Studio, \
         Ollama, mlx-lm, vLLM, llama.cpp and Open WebUI on their usual ports. A server on another \
         machine needs its address below.",
    ));

    let found = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
    let scan = gtk4::Button::with_label("Look for servers");
    scan.set_halign(gtk4::Align::Start);
    body.append(&scan);
    body.append(&found);

    let (app, window, found) = (app.clone(), window.clone(), found.clone());
    scan.connect_clicked(move |scan| {
        scan.set_sensitive(false);
        while let Some(child) = found.first_child() {
            found.remove(&child);
        }
        found.append(&note("Looking for servers\u{2026}"));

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

        let (app, window, found, scan) = (app.clone(), window.clone(), found.clone(), scan.clone());
        gtk4::glib::timeout_add_local(std::time::Duration::from_millis(60), move || {
            let answered = match receiver.try_recv() {
                Ok(answered) => answered,
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    return gtk4::glib::ControlFlow::Continue
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    scan.set_sensitive(true);
                    return gtk4::glib::ControlFlow::Break;
                }
            };
            while let Some(child) = found.first_child() {
                found.remove(&child);
            }
            scan.set_sensitive(true);
            if answered.is_empty() {
                found.append(&note(
                    "No server answered on this machine or your network. Type an address below, \
                     or start your server and look again.",
                ));
                return gtk4::glib::ControlFlow::Break;
            }
            for candidate in answered {
                let pick = gtk4::Button::with_label(&candidate.name);
                pick.add_css_class("whelk-row");
                pick.set_halign(gtk4::Align::Fill);
                let (app, window, candidate) = (app.clone(), window.clone(), candidate.clone());
                pick.connect_clicked(move |_| match save_discovered(&app, &candidate) {
                    Ok(()) => window.close(),
                    Err(sentence) => present_notice(&window, &sentence),
                });
                found.append(&pick);
            }
            gtk4::glib::ControlFlow::Break
        });
    });
}

fn save_discovered(app: &Rc<App>, candidate: &crate::discovery::Candidate) -> Result<(), String> {
    let server = crate::store::Server {
        id: crate::window::mint_server_id(),
        name: candidate.name.clone(),
        base_url: candidate.base_url.clone(),
        kind: candidate.kind.clone(),
        dialect: "generic".to_string(),
        default_model: None,
        has_api_key: false,
        workspace: None,
        cached_models_json: None,
        shared_from: None,
        created_at: crate::window::now_ms_public(),
    };
    app.save_server(&server).map_err(|error| {
        format!(
            "Whelk could not add {} to this machine. Try again. ({error})",
            candidate.name
        )
    })?;
    crate::window::refresh_models(app, &server);
    Ok(())
}

// MARK: Have a code?

fn code_section(
    app: &Rc<App>,
    parent: &adw::ApplicationWindow,
    window: &adw::Window,
    body: &gtk4::Box,
    initial: Option<&str>,
) {
    body.append(&heading("Have a code?"));
    body.append(&note(
        "Paste the pairing code or whelk:// link another paired device shows. An invite to \
         someone's server works here too. Whelk tries the server's addresses in order and \
         connects to the first that answers.",
    ));

    let entry = gtk4::TextView::new();
    entry.set_wrap_mode(gtk4::WrapMode::WordChar);
    entry.set_justification(gtk4::Justification::Left);
    entry.set_hexpand(true);
    entry.add_css_class("whelk-mono");
    let scroller = gtk4::ScrolledWindow::new();
    scroller.set_child(Some(&entry));
    scroller.set_min_content_height(72);
    scroller.set_vexpand(false);
    scroller.set_hexpand(true);
    scroller.set_halign(gtk4::Align::Fill);
    body.append(&scroller);

    let report = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
    let read = gtk4::Button::with_label("Read the code");
    read.set_halign(gtk4::Align::Start);
    body.append(&read);
    body.append(&report);

    {
        let (app, parent, window, entry, report) = (
            app.clone(),
            parent.clone(),
            window.clone(),
            entry.clone(),
            report.clone(),
        );
        read.connect_clicked(move |_| {
            while let Some(child) = report.first_child() {
                report.remove(&child);
            }
            let buffer = entry.buffer();
            let raw = buffer
                .text(&buffer.start_iter(), &buffer.end_iter(), false)
                .trim()
                .to_string();
            if raw.is_empty() {
                report.append(&line("Paste a code or link first.", true));
                return;
            }
            route_code(&app, &parent, &window, &raw);
        });
    }

    body.append(&heading("Share this device's servers"));
    body.append(&note(
        "A code for another device to paste, or a phone to scan from its screen. It carries the \
         addresses and names of the servers here, and never a key: the other device is asked for \
         its own.",
    ));
    let share = gtk4::Button::with_label("Make a code");
    share.set_halign(gtk4::Align::Start);
    body.append(&share);
    let shared = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
    body.append(&shared);
    {
        let (app, shared) = (app.clone(), shared.clone());
        share.connect_clicked(move |_| {
            while let Some(child) = shared.first_child() {
                shared.remove(&child);
            }
            match crate::pairing_view::share_code(&app.all_servers()) {
                Ok(url) => {
                    let code = gtk4::Label::new(Some(&url));
                    code.add_css_class("whelk-mono");
                    code.set_wrap(true);
                    code.set_wrap_mode(gtk4::pango::WrapMode::WordChar);
                    code.set_selectable(true);
                    code.set_xalign(0.0);
                    shared.append(&code);
                    let copy = gtk4::Button::with_label("Copy");
                    copy.set_halign(gtk4::Align::Start);
                    {
                        let url = url.clone();
                        copy.connect_clicked(move |copy| copy.display().clipboard().set_text(&url));
                    }
                    shared.append(&copy);
                }
                Err(sentence) => shared.append(&line(&sentence, true)),
            }
        });
    }

    if let Some(initial) = initial {
        entry.buffer().set_text(initial);
        route_code(app, parent, window, initial.trim());
    }
}

/// A seat invite opens the seat join; anything else goes to the roster path,
/// which decodes it and says what is wrong when it cannot.
fn route_code(app: &Rc<App>, parent: &adw::ApplicationWindow, window: &adw::Window, raw: &str) {
    if whelk_core::seat_invite::decode_seat_invite(raw.to_string()).is_some() {
        window.close();
        crate::seat_view::open_join(app, parent.upcast_ref(), raw);
        return;
    }
    window.close();
    crate::pairing_view::present_with(app, parent, Some(raw));
}

// MARK: By address

fn address_section(app: &Rc<App>, window: &adw::Window, body: &gtk4::Box) {
    body.append(&heading("By address"));
    body.append(&note(
        "A Whelk Server, a local runtime you run, a cloud provider you point Whelk at, or another \
         agent backend. Whelk Server is a choice, not a requirement.",
    ));

    let chosen = Rc::new(RefCell::new(Kind::WhelkServer));
    let rows = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
    body.append(&rows);

    let address = gtk4::Entry::new();
    address.set_placeholder_text(Some(Kind::WhelkServer.placeholder()));
    let address_label = heading("Address");
    let key = gtk4::PasswordEntry::new();
    key.set_placeholder_text(Some("Optional key or token"));
    let key_label = heading("Key");
    let cloud_note = note(
        "Whelk sends your prompts to Anthropic when you use this key. No Whelk service is in the \
         path. Switch to a local model or your own server any time.",
    );

    let result = gtk4::Label::new(None);
    result.add_css_class("whelk-prose");
    result.set_wrap(true);
    result.set_xalign(0.0);

    let test = gtk4::Button::with_label("Test");
    let add = gtk4::Button::with_label("Add this server");
    add.add_css_class("whelk-send");
    let buttons = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    buttons.append(&test);
    buttons.append(&add);

    body.append(&address_label);
    body.append(&address);
    body.append(&key_label);
    body.append(&key);
    body.append(&cloud_note);
    body.append(&buttons);
    body.append(&result);

    let refresh: Rc<dyn Fn()> = {
        let (chosen, address, address_label, cloud_note) = (
            chosen.clone(),
            address.clone(),
            address_label.clone(),
            cloud_note.clone(),
        );
        Rc::new(move || {
            let kind = *chosen.borrow();
            let needs = kind.needs_address();
            address.set_visible(needs);
            address_label.set_visible(needs);
            if needs {
                address.set_placeholder_text(Some(kind.placeholder()));
            }
            cloud_note.set_visible(matches!(kind, Kind::Cloud | Kind::OpenRouter));
        })
    };

    let mut first: Option<gtk4::CheckButton> = None;
    for kind in Kind::all() {
        let button = gtk4::CheckButton::with_label(kind.label());
        match &first {
            Some(group) => button.set_group(Some(group)),
            None => first = Some(button.clone()),
        }
        button.set_active(kind == Kind::WhelkServer);
        let refused = app.kind_refusal(kind.wire());
        button.set_sensitive(refused.is_none());
        rows.append(&button);
        rows.append(&note(refused.as_deref().unwrap_or(kind.detail())));
        let (chosen, refresh) = (chosen.clone(), refresh.clone());
        button.connect_toggled(move |button| {
            if button.is_active() {
                *chosen.borrow_mut() = kind;
                refresh();
            }
        });
    }
    refresh();

    {
        let (chosen, address, key, result, test) = (
            chosen.clone(),
            address.clone(),
            key.clone(),
            result.clone(),
            test.clone(),
        );
        let handle = test.clone();
        handle.connect_clicked(move |_| {
            let kind = *chosen.borrow();
            let typed = address.text().to_string();
            let token = key.text().to_string();
            run_test(kind, &typed, &token, &result, &test);
        });
    }

    {
        let (app, window, chosen, address, key, result) = (
            app.clone(),
            window.clone(),
            chosen.clone(),
            address.clone(),
            key.clone(),
            result.clone(),
        );
        add.connect_clicked(move |_| {
            let kind = *chosen.borrow();
            let typed = address.text().to_string();
            let token = key.text().to_string();
            match save_typed(&app, kind, &typed, &token) {
                Ok(()) => window.close(),
                Err(sentence) => result.set_text(&sentence),
            }
        });
    }
}

fn run_test(kind: Kind, typed: &str, token: &str, result: &gtk4::Label, test: &gtk4::Button) {
    let base_url = if kind.needs_address() {
        let Some(base_url) = crate::address::usable(typed) else {
            result.set_text(&crate::reach::unreadable(typed, kind.placeholder()));
            return;
        };
        base_url
    } else {
        kind.cloud_base().to_string()
    };
    let token = token.trim().to_string();
    let is_hub = kind.is_hub();
    let exposure = whelk_core::exposure::warning_for(&base_url);
    test.set_sensitive(false);
    result.set_text("Testing");
    let probe_url = base_url.clone();
    let (sender, receiver) = std::sync::mpsc::channel::<Option<crate::reach::Reached>>();
    std::thread::spawn(move || {
        let token = (!token.is_empty()).then_some(token);
        let answered = if is_hub {
            crate::reach::test_hub(&probe_url, token.as_deref())
        } else {
            crate::reach::test_server(&probe_url, token.as_deref())
        };
        let _ = sender.send(answered);
    });
    let (result, test) = (result.clone(), test.clone());
    gtk4::glib::timeout_add_local(std::time::Duration::from_millis(120), move || {
        let answered = match receiver.try_recv() {
            Ok(answered) => answered,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                test.set_sensitive(true);
                result.set_text(crate::reach::no_answer());
                return gtk4::glib::ControlFlow::Break;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => return gtk4::glib::ControlFlow::Continue,
        };
        test.set_sensitive(true);
        let mut said = match answered {
            Some(reached) => crate::reach::sentence(&reached),
            None => crate::reach::no_answer().to_string(),
        };
        if let Some(warning) = exposure {
            said.push(' ');
            said.push_str(warning);
        }
        result.set_text(&said);
        gtk4::glib::ControlFlow::Break
    });
}

fn save_typed(app: &Rc<App>, kind: Kind, typed: &str, token: &str) -> Result<(), String> {
    let base_url = if kind.needs_address() {
        crate::address::usable(typed)
            .ok_or_else(|| crate::reach::unreadable(typed, kind.placeholder()))?
    } else {
        kind.cloud_base().to_string()
    };
    if let Some(refused) = app.add_refusal(kind.wire(), &base_url) {
        return Err(refused);
    }
    let key = token.trim();
    if matches!(kind, Kind::Cloud | Kind::OpenRouter) && key.is_empty() {
        return Err(
            "A cloud provider needs your own API key. Paste it in the key field.".to_string(),
        );
    }
    let id = crate::window::mint_server_id();
    if !key.is_empty() {
        crate::key::store_server_key(&id, key).map_err(|error| {
            format!("Whelk could not store the key on this machine. Try again. ({error})")
        })?;
    }
    let name = match kind {
        Kind::Cloud => "Anthropic (Claude, cloud)".to_string(),
        Kind::OpenRouter => "OpenRouter (cloud)".to_string(),
        _ => base_url.clone(),
    };
    let server = crate::store::Server {
        id,
        name,
        base_url,
        kind: kind.wire().to_string(),
        dialect: "generic".to_string(),
        default_model: None,
        has_api_key: !key.is_empty(),
        workspace: None,
        cached_models_json: None,
        shared_from: None,
        created_at: crate::window::now_ms_public(),
    };
    app.save_server(&server)
        .map_err(|error| format!("Whelk could not add the server to this machine. ({error})"))?;
    crate::window::refresh_models(app, &server);
    Ok(())
}

fn present_notice(parent: &adw::Window, sentence: &str) {
    let dialog = adw::MessageDialog::new(Some(parent), Some("Whelk"), Some(sentence));
    dialog.add_response("ok", "Close");
    dialog.set_default_response(Some("ok"));
    dialog.set_close_response("ok");
    dialog.present();
}

fn heading(text: &str) -> gtk4::Label {
    let label = gtk4::Label::new(Some(text));
    label.add_css_class("whelk-group-label");
    label.set_xalign(0.0);
    label.set_margin_top(8);
    label
}

fn note(text: &str) -> gtk4::Label {
    let label = gtk4::Label::new(Some(text));
    label.add_css_class("whelk-meta");
    label.set_xalign(0.0);
    label.set_wrap(true);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_kind_knows_how_it_is_reached_and_what_it_stores() {
        assert_eq!(Kind::all()[0], Kind::WhelkServer, "Whelk Server is first");
        assert!(Kind::WhelkServer.is_hub());
        assert!(Kind::WhelkServer.needs_address());
        assert_eq!(Kind::WhelkServer.wire(), crate::setup::KIND_WHELK_HUB);

        assert!(!Kind::Runtime.is_hub());
        assert!(Kind::Runtime.needs_address());
        assert_eq!(Kind::Runtime.wire(), crate::setup::KIND_OPENAI_COMPAT);

        assert!(
            !Kind::Cloud.needs_address(),
            "a cloud provider is a fixed host"
        );
        assert_eq!(Kind::Cloud.wire(), crate::setup::KIND_ANTHROPIC);
        assert_eq!(Kind::Cloud.cloud_base(), "https://api.anthropic.com");

        assert!(!Kind::OpenRouter.needs_address());
        assert_eq!(Kind::OpenRouter.wire(), crate::setup::KIND_OPENAI_COMPAT);
        assert_eq!(
            Kind::OpenRouter.cloud_base(),
            "https://openrouter.ai/api/v1"
        );

        assert_eq!(Kind::Agent.wire(), crate::setup::KIND_OPENCODE);
        assert!(Kind::Agent.needs_address());
    }
}
