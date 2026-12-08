use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::rc::Rc;

use gtk4::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::*;

use crate::window::App;

use crate::window::ArmedSession as Armed;

/// The start-a-council picker (WHK-608): pick the endpoints, turn peer review
/// on or off, name the chairman, and see the N times spend and N times egress
/// before the council runs.
pub fn present(app: &Rc<App>, transcript: &gtk4::Box, conversation_id: &str, prompt: String) {
    let Some(parent) = transcript
        .root()
        .and_then(|root| root.downcast::<adw::ApplicationWindow>().ok())
    else {
        return;
    };
    let armed = app.armed_session(conversation_id);
    let Some(armed) = armed else {
        crate::window::present_notice_in(
            transcript,
            "Arm a workspace on a Whelk Server to start a council.",
        );
        return;
    };

    let window = adw::Window::builder()
        .transient_for(&parent)
        .modal(true)
        .title("Start a council")
        .default_width(460)
        .default_height(560)
        .build();

    let body = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
    body.add_css_class("whelk-content");
    body.set_margin_top(20);
    body.set_margin_bottom(20);
    body.set_margin_start(24);
    body.set_margin_end(24);

    let loading = gtk4::Label::new(Some("Reading the endpoints\u{2026}"));
    loading.add_css_class("whelk-meta");
    loading.set_xalign(0.0);
    body.append(&loading);
    window.set_content(Some(&body));
    window.present();

    let armed = Rc::new(armed);
    let (sender, receiver) = std::sync::mpsc::channel();
    {
        let base_url = armed.base_url.clone();
        let token = armed.token.clone();
        let member = armed.member.clone();
        let session_id = armed.session_id.clone();
        std::thread::spawn(move || {
            let seats = whelk_server_client::council_seats(
                &base_url,
                token.as_deref(),
                member.as_deref(),
                &session_id,
            )
            .unwrap_or_default();
            let _ = sender.send(seats);
        });
    }

    let app = app.clone();
    let transcript = transcript.clone();
    let prompt = Rc::new(prompt);
    gtk4::glib::timeout_add_local(
        std::time::Duration::from_millis(100),
        move || match receiver.try_recv() {
            Ok(seats) => {
                body.remove(&loading);
                build_form(&app, &window, &body, &transcript, &armed, &prompt, seats);
                gtk4::glib::ControlFlow::Break
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => gtk4::glib::ControlFlow::Continue,
            Err(_) => gtk4::glib::ControlFlow::Break,
        },
    );
}

#[allow(clippy::too_many_arguments)]
fn build_form(
    app: &Rc<App>,
    window: &adw::Window,
    body: &gtk4::Box,
    transcript: &gtk4::Box,
    armed: &Rc<Armed>,
    prompt: &Rc<String>,
    seats: Vec<whelk_server_client::CouncilSeatOption>,
) {
    let selected: Rc<RefCell<BTreeSet<String>>> = Rc::new(RefCell::new(BTreeSet::new()));
    let review = Rc::new(Cell::new(false));
    let chairman: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
    let seats = Rc::new(seats);

    if seats.is_empty() {
        let empty = gtk4::Label::new(Some("This server has no endpoints to fan to."));
        empty.add_css_class("whelk-meta");
        empty.set_xalign(0.0);
        body.append(&empty);
    }

    let cost = gtk4::Label::new(None);
    cost.add_css_class("whelk-meta");
    cost.set_xalign(0.0);

    let update_cost = {
        let selected = selected.clone();
        let review = review.clone();
        let chairman = chairman.clone();
        let seats = seats.clone();
        let cost = cost.clone();
        Rc::new(move || {
            let picked = selected.borrow();
            let cloud = seats
                .iter()
                .filter(|seat| {
                    picked.contains(&seat.server) && seat.exposure.eq_ignore_ascii_case("cloud")
                })
                .count() as u32;
            let rollup = whelk_core::spend::council_cost(
                picked.len() as u32,
                cloud,
                review.get(),
                chairman.borrow().is_some(),
            );
            cost.set_text(&format!(
                "{} model calls, {} of {} leaving the perimeter.",
                rollup.call_multiplier, rollup.cloud_seats, rollup.seats
            ));
        })
    };

    let seats_box = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
    for seat in seats.iter() {
        let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        let check = gtk4::CheckButton::new();
        check.set_sensitive(!seat.models.is_empty());
        row.append(&check);
        let name = gtk4::Label::new(Some(&seat.server));
        name.add_css_class("whelk-mono");
        name.set_xalign(0.0);
        name.set_hexpand(true);
        row.append(&name);
        let badge = gtk4::Label::new(Some(&seat.exposure.to_uppercase()));
        badge.add_css_class("whelk-mono");
        badge.add_css_class("whelk-meta");
        if seat.exposure.eq_ignore_ascii_case("cloud") {
            badge.add_css_class("whelk-work");
        }
        row.append(&badge);
        seats_box.append(&row);

        let server = seat.server.clone();
        let selected = selected.clone();
        let chairman = chairman.clone();
        let update_cost = update_cost.clone();
        check.connect_toggled(move |check| {
            let mut picked = selected.borrow_mut();
            if check.is_active() {
                picked.insert(server.clone());
                if chairman.borrow().is_none() {
                    *chairman.borrow_mut() = Some(server.clone());
                }
            } else {
                picked.remove(&server);
                if chairman.borrow().as_deref() == Some(server.as_str()) {
                    *chairman.borrow_mut() = picked.iter().next().cloned();
                }
            }
            drop(picked);
            update_cost();
        });
    }
    body.append(&seats_box);

    let review_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let review_label = gtk4::Label::new(Some("Peer review"));
    review_label.set_xalign(0.0);
    review_label.set_hexpand(true);
    review_row.append(&review_label);
    let review_switch = gtk4::Switch::new();
    review_row.append(&review_switch);
    body.append(&review_row);
    {
        let review = review.clone();
        let update_cost = update_cost.clone();
        review_switch.connect_active_notify(move |switch| {
            review.set(switch.is_active());
            update_cost();
        });
    }

    update_cost();
    body.append(&cost);

    let actions = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    actions.set_halign(gtk4::Align::End);
    let cancel = gtk4::Button::with_label("Cancel");
    {
        let window = window.clone();
        cancel.connect_clicked(move |_| window.close());
    }
    actions.append(&cancel);
    let start = gtk4::Button::with_label("Start");
    start.add_css_class("suggested-action");
    {
        let app = app.clone();
        let window = window.clone();
        let transcript = transcript.clone();
        let armed = armed.clone();
        let prompt = prompt.clone();
        let seats = seats.clone();
        let selected = selected.clone();
        let review = review.clone();
        let chairman = chairman.clone();
        start.connect_clicked(move |_| {
            let picked = selected.borrow();
            if picked.is_empty() || prompt.trim().is_empty() {
                crate::window::present_notice_in(
                    &transcript,
                    "Pick at least one endpoint, and type a prompt first.",
                );
                return;
            }
            let picks: Vec<whelk_server_client::HubCouncilSeat> = seats
                .iter()
                .filter(|seat| picked.contains(&seat.server))
                .filter_map(|seat| {
                    seat.models
                        .first()
                        .map(|model| whelk_server_client::HubCouncilSeat {
                            server: seat.server.clone(),
                            model: model.clone(),
                        })
                })
                .collect();
            drop(picked);
            let base_url = armed.base_url.clone();
            let token = armed.token.clone();
            let member = armed.member.clone();
            let session_id = armed.session_id.clone();
            let prompt = prompt.to_string();
            let review = review.get();
            let chairman = chairman.borrow().clone();
            std::thread::spawn(move || {
                let _ = whelk_server_client::start_council(
                    &base_url,
                    token.as_deref(),
                    member.as_deref(),
                    &session_id,
                    &prompt,
                    picks,
                    review,
                    chairman,
                );
            });
            let _ = app;
            window.close();
        });
    }
    actions.append(&start);
    body.append(&actions);
}
