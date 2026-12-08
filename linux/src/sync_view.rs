use std::cell::RefCell;
use std::rc::Rc;
use std::sync::mpsc;
use std::time::Duration;

use gtk4::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::*;

use whelk_core::codec::hex_encode;
use whelk_sync_fold::link::{
    holder_code, holder_deliver, holder_offer, joiner_begin, joiner_code, joiner_receive, LinkError,
};
use whelk_sync_fold::{sync_all, FoldError};

use crate::key::{device_key_bytes, mint_sync_key, server_key, store_sync_key, sync_key_bytes};
use crate::store::{Server, Store};
use crate::window::{redraw_transcripts, seat_aware, App};

pub(crate) const HEADING: &str = "Cross-device sync";
pub(crate) const SYNC_ENABLED_KEY: &str = "sync_enabled";
pub(crate) const SYNC_INVITE_DISMISSED_KEY: &str = "sync_invite_dismissed";

const POLL: Duration = Duration::from_millis(120);

pub(crate) fn section(app: &Rc<App>) -> gtk4::Box {
    let body = gtk4::Box::new(gtk4::Orientation::Vertical, 8);

    body.append(&note(
        "Sync moves your chat history, settings and presets between your own devices. \
         It runs over a Whelk Server you run.",
    ));
    body.append(&note(
        "The key stays on your devices, so the server holds only ciphertext and cannot read \
         any of it. A server's address, its key and this device's private-network key stay \
         on this device.",
    ));

    let hubs = app.hubs();
    if hubs.is_empty() {
        body.append(&note(
            "Add a Whelk Server first. Sync moves your history, settings and presets through a \
             server you run.",
        ));
        return body;
    }

    let picker = (hubs.len() > 1).then(|| {
        let names: Vec<String> = hubs
            .iter()
            .map(|hub| format!("{} · {}", hub.name, hub.base_url))
            .collect();
        let picker =
            gtk4::DropDown::from_strings(&names.iter().map(String::as_str).collect::<Vec<_>>());
        body.append(&group_label("Server"));
        body.append(&picker);
        picker
    });

    let selected_hub: Rc<dyn Fn() -> Server> = {
        let hubs = hubs.clone();
        let picker = picker.clone();
        Rc::new(move || {
            let index = picker.as_ref().map(|p| p.selected() as usize).unwrap_or(0);
            hubs.get(index).cloned().unwrap_or_else(|| hubs[0].clone())
        })
    };

    let toggle_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let toggle_label = gtk4::Label::new(Some(
        "Sync my history, settings and presets across my devices",
    ));
    toggle_label.add_css_class("whelk-prose");
    toggle_label.set_xalign(0.0);
    toggle_label.set_hexpand(true);
    toggle_row.append(&toggle_label);
    let toggle = gtk4::Switch::new();
    toggle.set_valign(gtk4::Align::Center);
    toggle.set_active(is_enabled(app));
    toggle_row.append(&toggle);
    body.append(&toggle_row);

    let status = gtk4::Label::new(None);
    status.add_css_class("whelk-prose");
    status.set_wrap(true);
    status.set_xalign(0.0);
    status.set_text(&status_line(app));
    body.append(&status);
    app.set_sync_screen_status(Some(status.clone()));

    let failure = gtk4::Label::new(None);
    failure.add_css_class("whelk-failure");
    failure.set_wrap(true);
    failure.set_xalign(0.0);
    failure.set_visible(false);
    body.append(&failure);

    let actions = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let link = gtk4::Button::with_label("Link a device");
    let sync_now = gtk4::Button::with_label("Sync now");
    actions.append(&link);
    actions.append(&sync_now);
    body.append(&actions);

    {
        let (app, status) = (app.clone(), status.clone());
        toggle.connect_active_notify(move |switch| {
            let on = switch.is_active();
            let has_key = matches!(sync_key_bytes(), Ok(Some(_)));
            if should_mint_on_enable(on, has_key) {
                let hex = mint_sync_key();
                let _ = store_sync_key(&hex);
            }
            let value = if on { "1" } else { "" };
            let _ = app.set_setting(SYNC_ENABLED_KEY, value);
            status.set_text(&status_line(&app));
            app.start_sync_realtime();
        });
    }

    {
        let (app, selected_hub, status) = (app.clone(), selected_hub.clone(), status.clone());
        link.connect_clicked(move |button| {
            let Some(window) = button.root().and_downcast::<gtk4::Window>() else {
                return;
            };
            let server = selected_hub();
            let after = {
                let (app, status) = (app.clone(), status.clone());
                let refresh: Rc<dyn Fn()> = Rc::new(move || {
                    status.set_text(&status_line(&app));
                    app.start_sync_realtime();
                });
                refresh
            };
            present_link(&app, &window, server, after);
        });
    }

    {
        let (app, selected_hub, status, failure) = (
            app.clone(),
            selected_hub.clone(),
            status.clone(),
            failure.clone(),
        );
        sync_now.connect_clicked(move |button| {
            failure.set_visible(false);
            let sync_key = match sync_key_bytes() {
                Ok(Some(key)) => key,
                Ok(None) => {
                    report(
                        &failure,
                        "This device holds no sync key yet.",
                        "Link a device to share the key, then sync.",
                    );
                    return;
                }
                Err(error) => {
                    report(&failure, &error.to_string(), "Sync did not run.");
                    return;
                }
            };
            let device = match device_id() {
                Ok(device) => device,
                Err(sentence) => {
                    report(&failure, &sentence, "Sync did not run.");
                    return;
                }
            };
            let server = selected_hub();
            let (base_url, token, member) = endpoint(&app, &server);
            let path = app.database_path();
            let record_key = app.record_key();

            button.set_sensitive(false);
            status.set_text("Syncing your history…");

            let (sender, receiver) = mpsc::channel::<Result<(), String>>();
            std::thread::spawn(move || {
                let outcome = run_sync(
                    &path,
                    &record_key,
                    &base_url,
                    token.as_deref(),
                    member.as_deref(),
                    &sync_key,
                    &device,
                );
                let _ = sender.send(outcome);
            });

            let (app, status, failure, button) =
                (app.clone(), status.clone(), failure.clone(), button.clone());
            gtk4::glib::timeout_add_local(POLL, move || {
                let outcome = match receiver.try_recv() {
                    Ok(outcome) => outcome,
                    Err(mpsc::TryRecvError::Empty) => return gtk4::glib::ControlFlow::Continue,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        Err("Sync did not finish, and nothing changed. Try again.".to_string())
                    }
                };
                button.set_sensitive(true);
                match outcome {
                    Ok(()) => {
                        status.set_text("Your devices are up to date.");
                        crate::theme::apply_appearance(
                            <crate::theme::Appearance as crate::theme::AppearanceExt>::from_wire(
                                app.setting(crate::settings_view::APPEARANCE_KEY)
                                    .unwrap_or_default()
                                    .as_deref(),
                            ),
                        );
                        crate::theme::apply_diff_palette(
                            app.setting(crate::settings_view::DIFF_PALETTE_KEY)
                                .unwrap_or_default(),
                        );
                        redraw_transcripts(&app);
                    }
                    Err(sentence) => {
                        report(&failure, &sentence, "Your history did not change.");
                        status.set_text(&status_line(&app));
                    }
                }
                gtk4::glib::ControlFlow::Break
            });
        });
    }

    body
}

fn present_link(app: &Rc<App>, parent: &gtk4::Window, server: Server, after: Rc<dyn Fn()>) {
    let window = adw::Window::new();
    window.set_transient_for(Some(parent));
    window.set_modal(true);
    window.set_title(Some("Link a device"));
    window.set_default_size(520, 460);

    let body = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
    body.set_margin_top(16);
    body.set_margin_bottom(16);
    body.set_margin_start(16);
    body.set_margin_end(16);

    let intro = gtk4::Label::new(Some(
        "Link another of your devices so your history, settings and presets sync to it. One device shows a code and \
         the other types it. Compare the six-digit code on both before the key moves. The key \
         never leaves your devices, and the server cannot read it.",
    ));
    intro.add_css_class("whelk-prose");
    intro.set_wrap(true);
    intro.set_xalign(0.0);
    body.append(&intro);

    let choice = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let show = gtk4::Button::with_label("Show a code");
    let enter = gtk4::Button::with_label("Enter a code");
    choice.append(&show);
    choice.append(&enter);
    body.append(&choice);

    let stage = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
    body.append(&stage);

    let close = gtk4::Button::with_label("Close");
    close.set_halign(gtk4::Align::End);
    body.append(&close);

    {
        let (app, server, stage, after) =
            (app.clone(), server.clone(), stage.clone(), after.clone());
        show.connect_clicked(move |_| start_holder(&app, &server, &stage, after.clone()));
    }
    {
        let (app, server, stage, after) =
            (app.clone(), server.clone(), stage.clone(), after.clone());
        enter.connect_clicked(move |_| start_joiner(&app, &server, &stage, after.clone()));
    }
    {
        let window = window.clone();
        close.connect_clicked(move |_| window.close());
    }

    window.set_content(Some(&body));
    window.present();
}

enum HolderStep {
    Id(String),
    Code(String),
    Delivered,
    Failed(String),
}

fn start_holder(app: &Rc<App>, server: &Server, stage: &gtk4::Box, after: Rc<dyn Fn()>) {
    clear(stage);

    let sync_key = match ensure_sync_key() {
        Ok(key) => key,
        Err(sentence) => {
            stage.append(&line(&sentence, true));
            return;
        }
    };
    let (base_url, token, member) = endpoint(app, server);

    let status = line("Opening a link on your server…", false);
    stage.append(&status);

    let id_prompt = line(
        "Open Whelk on your other device, choose Enter a code, and scan this QR code or type the id.",
        false,
    );
    id_prompt.set_visible(false);
    stage.append(&id_prompt);

    let id_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let id_value = mono_value("");
    id_value.set_hexpand(true);
    let copy = gtk4::Button::with_label("Copy");
    copy.set_valign(gtk4::Align::Center);
    id_row.append(&id_value);
    id_row.append(&copy);
    id_row.set_visible(false);
    stage.append(&id_row);

    let qr_slot = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    qr_slot.set_visible(false);
    stage.append(&qr_slot);

    let code_note = line("Check this code is the same on your other device.", false);
    code_note.set_visible(false);
    stage.append(&code_note);

    let code_value = mono_value("");
    code_value.set_visible(false);
    stage.append(&code_value);

    let confirm = gtk4::Button::with_label("Codes match");
    confirm.set_halign(gtk4::Align::Start);
    confirm.set_visible(false);
    stage.append(&confirm);

    let id_cell = Rc::new(RefCell::new(String::new()));
    {
        let id_cell = id_cell.clone();
        copy.connect_clicked(move |button| {
            let id = id_cell.borrow().clone();
            if id.is_empty() {
                return;
            }
            button.display().clipboard().set_text(&id);
            button.set_label("Copied");
        });
    }

    let (sender, receiver) = mpsc::channel::<HolderStep>();
    let (confirm_sender, confirm_receiver) = mpsc::channel::<()>();
    std::thread::spawn(move || {
        let holder = match holder_offer(&base_url, token.as_deref(), member.as_deref()) {
            Ok(holder) => holder,
            Err(error) => {
                let _ = sender.send(HolderStep::Failed(link_sentence(&error)));
                return;
            }
        };
        let _ = sender.send(HolderStep::Id(holder.id().to_string()));
        let code = match holder_code(&holder, &base_url, token.as_deref(), member.as_deref()) {
            Ok(code) => code,
            Err(error) => {
                let _ = sender.send(HolderStep::Failed(link_sentence(&error)));
                return;
            }
        };
        let _ = sender.send(HolderStep::Code(code));
        if confirm_receiver.recv().is_err() {
            return;
        }
        match holder_deliver(
            &holder,
            &base_url,
            token.as_deref(),
            member.as_deref(),
            &sync_key,
        ) {
            Ok(()) => {
                let _ = sender.send(HolderStep::Delivered);
            }
            Err(error) => {
                let _ = sender.send(HolderStep::Failed(link_sentence(&error)));
            }
        }
    });

    {
        let confirm_sender = confirm_sender.clone();
        confirm.connect_clicked(move |button| {
            button.set_sensitive(false);
            let _ = confirm_sender.send(());
        });
    }

    gtk4::glib::timeout_add_local(POLL, move || {
        let step = match receiver.try_recv() {
            Ok(step) => step,
            Err(mpsc::TryRecvError::Empty) => return gtk4::glib::ControlFlow::Continue,
            Err(mpsc::TryRecvError::Disconnected) => {
                return gtk4::glib::ControlFlow::Break;
            }
        };
        match step {
            HolderStep::Id(id) => {
                *id_cell.borrow_mut() = id.clone();
                id_value.set_text(&id);
                qr_slot.append(&crate::approve_partner_view::qr_area(&id));
                qr_slot.set_visible(true);
                id_prompt.set_visible(true);
                id_row.set_visible(true);
                status.set_text("Waiting for your other device.");
                gtk4::glib::ControlFlow::Continue
            }
            HolderStep::Code(code) => {
                qr_slot.set_visible(false);
                code_value.set_text(&code);
                code_note.set_visible(true);
                code_value.set_visible(true);
                confirm.set_visible(true);
                status.set_text("The devices agreed a code.");
                gtk4::glib::ControlFlow::Continue
            }
            HolderStep::Delivered => {
                confirm.set_visible(false);
                status.set_text("Your other device is linked. Use Sync now to catch it up.");
                after();
                gtk4::glib::ControlFlow::Break
            }
            HolderStep::Failed(sentence) => {
                status.set_text(&sentence);
                status.remove_css_class("whelk-prose");
                status.add_css_class("whelk-failure");
                gtk4::glib::ControlFlow::Break
            }
        }
    });
}

enum JoinerStep {
    Code(String),
    Received(Vec<u8>),
    Failed(String),
}

fn start_joiner(app: &Rc<App>, server: &Server, stage: &gtk4::Box, after: Rc<dyn Fn()>) {
    clear(stage);

    let prompt = line(
        "Type or paste the id shown on your other device. This computer has no camera scan, so it cannot read the QR code.",
        false,
    );
    stage.append(&prompt);

    let entry = gtk4::Entry::new();
    entry.set_placeholder_text(Some("Link id from your other device"));
    stage.append(&entry);

    let go = gtk4::Button::with_label("Continue");
    go.set_halign(gtk4::Align::Start);
    stage.append(&go);

    let status = line("", false);
    status.set_visible(false);
    stage.append(&status);

    let code_note = line("Check this code is the same on your other device.", false);
    code_note.set_visible(false);
    stage.append(&code_note);

    let code_value = mono_value("");
    code_value.set_visible(false);
    stage.append(&code_value);

    let confirm = gtk4::Button::with_label("Codes match");
    confirm.set_halign(gtk4::Align::Start);
    confirm.set_visible(false);
    stage.append(&confirm);

    let (app, server) = (app.clone(), server.clone());
    go.connect_clicked(move |button| {
        let id = entry.text().trim().to_string();
        if id.is_empty() {
            status.set_text("Type the id from your other device.");
            status.set_visible(true);
            return;
        }
        button.set_sensitive(false);
        entry.set_sensitive(false);
        status.set_text("Linking with your other device…");
        status.set_visible(true);

        let (base_url, token, member) = endpoint(&app, &server);
        let (sender, receiver) = mpsc::channel::<JoinerStep>();
        let (confirm_sender, confirm_receiver) = mpsc::channel::<()>();
        std::thread::spawn(move || {
            let joiner = match joiner_begin(&base_url, token.as_deref(), member.as_deref(), &id) {
                Ok(joiner) => joiner,
                Err(error) => {
                    let _ = sender.send(JoinerStep::Failed(link_sentence(&error)));
                    return;
                }
            };
            let code = match joiner_code(&joiner, &base_url, token.as_deref(), member.as_deref()) {
                Ok(code) => code,
                Err(error) => {
                    let _ = sender.send(JoinerStep::Failed(link_sentence(&error)));
                    return;
                }
            };
            let _ = sender.send(JoinerStep::Code(code));
            if confirm_receiver.recv().is_err() {
                return;
            }
            match joiner_receive(&joiner, &base_url, token.as_deref(), member.as_deref()) {
                Ok(key) => {
                    let _ = sender.send(JoinerStep::Received(key));
                }
                Err(error) => {
                    let _ = sender.send(JoinerStep::Failed(link_sentence(&error)));
                }
            }
        });

        {
            let confirm_sender = confirm_sender.clone();
            confirm.connect_clicked(move |button| {
                button.set_sensitive(false);
                let _ = confirm_sender.send(());
            });
        }

        let (status, code_note, code_value, confirm, after) = (
            status.clone(),
            code_note.clone(),
            code_value.clone(),
            confirm.clone(),
            after.clone(),
        );
        gtk4::glib::timeout_add_local(POLL, move || {
            let step = match receiver.try_recv() {
                Ok(step) => step,
                Err(mpsc::TryRecvError::Empty) => return gtk4::glib::ControlFlow::Continue,
                Err(mpsc::TryRecvError::Disconnected) => {
                    return gtk4::glib::ControlFlow::Break;
                }
            };
            match step {
                JoinerStep::Code(code) => {
                    code_value.set_text(&code);
                    code_note.set_visible(true);
                    code_value.set_visible(true);
                    confirm.set_visible(true);
                    status.set_text("The devices agreed a code.");
                    gtk4::glib::ControlFlow::Continue
                }
                JoinerStep::Received(key) => {
                    confirm.set_visible(false);
                    match store_sync_key(&hex_encode(&key)) {
                        Ok(()) => {
                            status.set_text(
                                "This device is linked. Use Sync now to catch up your history, settings and presets.",
                            );
                            after();
                        }
                        Err(error) => {
                            status.set_text(&format!(
                                "The link finished but the key could not be stored on this device. \
                                 ({error}) Try again."
                            ));
                            status.remove_css_class("whelk-prose");
                            status.add_css_class("whelk-failure");
                        }
                    }
                    gtk4::glib::ControlFlow::Break
                }
                JoinerStep::Failed(sentence) => {
                    status.set_text(&sentence);
                    status.remove_css_class("whelk-prose");
                    status.add_css_class("whelk-failure");
                    gtk4::glib::ControlFlow::Break
                }
            }
        });
    });
}

fn run_sync(
    path: &std::path::Path,
    record_key: &str,
    base_url: &str,
    token: Option<&str>,
    member: Option<&str>,
    sync_key: &[u8],
    device: &str,
) -> Result<(), String> {
    let mut store = Store::open(path, record_key).map_err(|error| {
        format!("Whelk could not open the record on this device to sync. ({error}) Try again.")
    })?;
    sync_all(&mut store, base_url, token, member, sync_key, device)
        .map_err(|error| fold_sentence(&error))
}

fn ensure_sync_key() -> Result<Vec<u8>, String> {
    match sync_key_bytes() {
        Ok(Some(key)) => Ok(key),
        Ok(None) => {
            let hex = mint_sync_key();
            store_sync_key(&hex).map_err(|error| {
                format!("Whelk could not store the sync key on this device. ({error}) Try again.")
            })?;
            sync_key_bytes()
                .map_err(|error| error.to_string())?
                .ok_or_else(|| "The sync key could not be read after it was stored.".to_string())
        }
        Err(error) => Err(error.to_string()),
    }
}

fn endpoint(app: &Rc<App>, server: &Server) -> (String, Option<String>, Option<String>) {
    let member = if server.has_api_key {
        server_key(&server.id).ok().flatten()
    } else {
        None
    };
    let token = seat_aware(app, &server.id, member.clone());
    (server.base_url.clone(), token, member)
}

fn device_id() -> Result<String, String> {
    let bytes = device_key_bytes().map_err(|error| error.to_string())?;
    whelk_core::seal::device_public_key(bytes)
        .ok_or_else(|| "This device's key could not be read, so sync did not run.".to_string())
}

fn should_mint_on_enable(turning_on: bool, has_key: bool) -> bool {
    turning_on && !has_key
}

pub(crate) fn is_enabled(app: &Rc<App>) -> bool {
    app.setting(SYNC_ENABLED_KEY).ok().flatten().as_deref() == Some("1")
}

pub(crate) fn invite_banner(app: &Rc<App>, window: &adw::ApplicationWindow) -> gtk4::Box {
    let banner = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
    banner.set_margin_top(8);
    banner.set_margin_bottom(8);
    banner.set_margin_start(12);
    banner.set_margin_end(12);
    banner.set_visible(false);

    let dismissed = app
        .setting(SYNC_INVITE_DISMISSED_KEY)
        .ok()
        .flatten()
        .as_deref()
        == Some("1");
    let Some(server) = app.hubs().into_iter().next() else {
        return banner;
    };
    if is_enabled(app) || dismissed {
        return banner;
    }

    let title = gtk4::Label::new(None);
    title.add_css_class("whelk-prose");
    title.set_xalign(0.0);
    title.set_wrap(true);
    let body = gtk4::Label::new(None);
    body.add_css_class("whelk-prose");
    body.set_xalign(0.0);
    body.set_wrap(true);
    let actions = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let action = gtk4::Button::new();
    action.add_css_class("suggested-action");
    let dismiss = gtk4::Button::with_label("Not now");
    actions.append(&action);
    actions.append(&dismiss);
    banner.append(&title);
    banner.append(&body);
    banner.append(&actions);

    {
        let (app, banner) = (app.clone(), banner.clone());
        dismiss.connect_clicked(move |_| {
            let _ = app.set_setting(SYNC_INVITE_DISMISSED_KEY, "1");
            banner.set_visible(false);
        });
    }

    let (base_url, token, member) = endpoint(app, &server);
    let (sender, receiver) = mpsc::channel::<Option<bool>>();
    std::thread::spawn(move || {
        let active =
            whelk_sync_fold::sync_activity(&base_url, token.as_deref(), member.as_deref()).ok();
        let _ = sender.send(active);
    });

    let app = app.clone();
    let window = window.clone();
    let banner_poll = banner.clone();
    gtk4::glib::timeout_add_local(POLL, move || {
        let active = match receiver.try_recv() {
            Ok(value) => value,
            Err(mpsc::TryRecvError::Empty) => return gtk4::glib::ControlFlow::Continue,
            Err(mpsc::TryRecvError::Disconnected) => return gtk4::glib::ControlFlow::Break,
        };
        if is_enabled(&app) {
            return gtk4::glib::ControlFlow::Break;
        }
        match active {
            Some(true) => {
                title.set_text("Join your sync circle");
                body.set_text(
                    "Another of your devices already syncs chats through this server. Link this \
                     device to share its history, sealed end to end.",
                );
                action.set_label("Link a device");
                let (app2, window2, server2, banner2) = (
                    app.clone(),
                    window.clone(),
                    server.clone(),
                    banner_poll.clone(),
                );
                action.connect_clicked(move |_| {
                    banner2.set_visible(false);
                    present_link(&app2, window2.upcast_ref(), server2.clone(), Rc::new(|| {}));
                });
                banner_poll.set_visible(true);
            }
            Some(false) => {
                title.set_text("Sync across your devices");
                body.set_text(
                    "Keep chats, settings and presets in step across your own devices, sealed end \
                     to end through the server you run.",
                );
                action.set_label("Turn on sync");
                let (app2, banner2) = (app.clone(), banner_poll.clone());
                action.connect_clicked(move |_| {
                    if !matches!(sync_key_bytes(), Ok(Some(_))) {
                        let hex = mint_sync_key();
                        let _ = store_sync_key(&hex);
                    }
                    let _ = app2.set_setting(SYNC_ENABLED_KEY, "1");
                    app2.refresh_sync_badge();
                    banner2.set_visible(false);
                });
                banner_poll.set_visible(true);
            }
            None => {}
        }
        gtk4::glib::ControlFlow::Break
    });

    banner
}

fn status_line(app: &Rc<App>) -> String {
    if !is_enabled(app) {
        return "Sync is off. Turn it on to move your history, settings and presets between your \
                devices."
            .to_string();
    }
    if matches!(sync_key_bytes(), Ok(Some(_))) {
        "Sync is on. Use Sync now to catch up your devices.".to_string()
    } else {
        "Sync is on. Link a device to share the key, then your history, settings and presets sync."
            .to_string()
    }
}

pub(crate) fn fold_sentence(error: &FoldError) -> String {
    use whelk_server_client::sync::SyncError;
    use whelk_server_client::HubStreamEnd;
    match error {
        FoldError::Sync(SyncError::Transport(end)) => match end {
            HubStreamEnd::TokenRefused { .. } => "This device's access to your server expired, or \
                 the server was set up again. Add the server again in Settings, then sync."
                .to_string(),
            HubStreamEnd::SeatRequired { .. } => "The server says this device needs a seat to \
                 sync, but sync is free. Check the server's roster."
                .to_string(),
            HubStreamEnd::ServerErrorStatus { status } => format!(
                "Your server refused the sync and answered {status}. Check the server, then try \
                 again."
            ),
            HubStreamEnd::Unreachable { .. } => {
                "Whelk could not reach your server. Check it is running, then try again."
                    .to_string()
            }
            _ => "Whelk could not finish syncing with your server. Try again.".to_string(),
        },
        FoldError::Sync(SyncError::KeyInvalid) => "This device's sync key is the wrong length, so \
             it cannot sync. Link this device again to receive a valid key."
            .to_string(),
        FoldError::Store(error) => {
            format!("This device's record could not be read for sync. Try again. ({error})")
        }
    }
}

fn link_sentence(error: &LinkError) -> String {
    match error {
        LinkError::Transport(_) => {
            "Whelk could not reach your server to link. Check the server and try again.".to_string()
        }
        LinkError::Crypto => "The secure link could not be set up. Try again.".to_string(),
        LinkError::OutOfOrder => {
            "The pairing steps arrived out of order. Start again on both devices.".to_string()
        }
        LinkError::TimedOut => {
            "The other device did not answer in time. Start again on both devices.".to_string()
        }
    }
}

fn clear(stage: &gtk4::Box) {
    while let Some(child) = stage.first_child() {
        stage.remove(&child);
    }
}

fn report(failure: &gtk4::Label, mechanism: &str, consequence: &str) {
    failure.set_text(&format!("{mechanism} {consequence}"));
    failure.set_visible(true);
}

fn group_label(text: &str) -> gtk4::Label {
    let label = gtk4::Label::new(Some(&text.to_uppercase()));
    label.add_css_class("whelk-label");
    label.set_xalign(0.0);
    label.set_margin_top(8);
    label
}

fn mono_value(text: &str) -> gtk4::Label {
    let label = gtk4::Label::new(Some(text));
    label.add_css_class("whelk-mono");
    label.set_selectable(true);
    label.set_xalign(0.0);
    label.set_wrap(true);
    label
}

fn note(text: &str) -> gtk4::Label {
    let label = gtk4::Label::new(Some(text));
    label.add_css_class("whelk-secondary");
    label.set_wrap(true);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fold_sentence_names_the_cause_and_never_names_a_key_or_a_host() {
        use whelk_server_client::sync::SyncError;
        use whelk_server_client::HubStreamEnd;
        let token = fold_sentence(&FoldError::Sync(SyncError::Transport(
            HubStreamEnd::TokenRefused { said: None },
        )));
        assert!(token.contains("Add the server again"), "{token}");
        let unreachable = fold_sentence(&FoldError::Sync(SyncError::Transport(
            HubStreamEnd::Unreachable {
                detail: String::new(),
            },
        )));
        assert!(unreachable.contains("could not reach"), "{unreachable}");
        assert_ne!(
            token, unreachable,
            "a token refusal and an unreachable server read differently"
        );
        let store = whelk_record::store::StoreError::KeyRejected;
        let detail = store.to_string();
        let said = fold_sentence(&FoldError::Store(store));
        assert!(
            said.contains(&detail) && !said.contains("could not reach"),
            "a record failure keeps its detail and never reads as unreachable: {said}"
        );
        for error in [
            FoldError::Sync(SyncError::KeyInvalid),
            FoldError::Store(whelk_record::store::StoreError::KeyRejected),
            FoldError::Sync(SyncError::Transport(HubStreamEnd::TokenRefused {
                said: None,
            })),
        ] {
            let said = fold_sentence(&error);
            assert!(!said.is_empty());
            assert!(!said.contains('='));
        }
    }

    #[test]
    fn turning_sync_on_mints_a_key_only_when_the_device_has_none() {
        assert!(should_mint_on_enable(true, false), "a first enable mints");
        assert!(
            !should_mint_on_enable(true, true),
            "an enable with a key keeps it"
        );
        assert!(
            !should_mint_on_enable(false, false),
            "turning off mints nothing"
        );
    }

    #[test]
    fn link_sentences_say_what_to_do_and_never_name_a_key() {
        for error in [
            LinkError::Crypto,
            LinkError::OutOfOrder,
            LinkError::TimedOut,
        ] {
            let said = link_sentence(&error);
            assert!(said.ends_with("Try again.") || said.ends_with("on both devices."));
            assert!(!said.contains('='));
        }
    }
}
