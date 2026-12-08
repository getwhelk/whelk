use std::rc::Rc;

use gtk4::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::*;

use crate::window::App;

pub fn present(app: &Rc<App>, parent: &gtk4::Window) {
    let hubs = app.hubs();
    let Some(server) = hubs.into_iter().next() else {
        return;
    };
    let base_url = server.base_url.clone();
    let token = whelk_record::key::server_key(&server.id).ok().flatten();

    let window = adw::Window::new();
    window.set_transient_for(Some(parent));
    window.set_modal(true);
    window.set_title(Some("Invite someone to your server"));
    window.set_default_size(520, 600);

    let body = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
    body.set_margin_top(16);
    body.set_margin_bottom(16);
    body.set_margin_start(16);
    body.set_margin_end(16);

    let report = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
    report.append(&line("Making the invite\u{2026}", false));
    body.append(&report);

    let close = gtk4::Button::with_label("Close");
    close.set_halign(gtk4::Align::End);
    body.append(&close);
    {
        let window = window.clone();
        close.connect_clicked(move |_| window.close());
    }

    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = sender.send(make(&base_url, token.as_deref()));
    });
    gtk4::glib::timeout_add_local(std::time::Duration::from_millis(60), move || {
        let answer = match receiver.try_recv() {
            Ok(answer) => answer,
            Err(std::sync::mpsc::TryRecvError::Empty) => return gtk4::glib::ControlFlow::Continue,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => Err(failure_sentence()),
        };
        while let Some(child) = report.first_child() {
            report.remove(&child);
        }
        match answer {
            Ok(made) => show_invite(&report, &made),
            Err(sentence) => report.append(&line(&sentence, true)),
        }
        gtk4::glib::ControlFlow::Break
    });

    window.set_content(Some(&body));
    window.present();
}

pub(crate) fn make(
    base_url: &str,
    token: Option<&str>,
) -> Result<whelk_server_client::SeatInviteMade, String> {
    whelk_server_client::make_seat_invite(base_url, token).map_err(|end| {
        end.said()
            .unwrap_or_else(|| whelk_server_client::sentence_for_end(&end))
    })
}

fn failure_sentence() -> String {
    "Whelk could not make an invite. Check that your Whelk Server is reachable, then try again."
        .to_string()
}

fn show_invite(report: &gtk4::Box, made: &whelk_server_client::SeatInviteMade) {
    report.append(&line(
        "Send this code, link or QR to the person you invite. Anyone who holds it can join \
         your server, so send it only to them.",
        false,
    ));
    report.append(&crate::approve_partner_view::qr_area(&made.link));
    report.append(&label("Invite code"));
    report.append(&selectable(&made.code));
    report.append(&label("Invite link"));
    report.append(&selectable(&made.link));
    let copy = gtk4::Button::with_label("Copy the invite link");
    {
        let link = made.link.clone();
        copy.connect_clicked(move |button| button.display().clipboard().set_text(&link));
    }
    report.append(&copy);
}

fn selectable(text: &str) -> gtk4::Label {
    let label = gtk4::Label::new(Some(text));
    label.set_wrap(true);
    label.set_wrap_mode(gtk4::pango::WrapMode::Char);
    label.set_xalign(0.0);
    label.set_selectable(true);
    label.add_css_class("whelk-mono");
    label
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

#[cfg(test)]
mod tests {
    use whelk_server_client::fake::{Answer, FakeHub};

    #[test]
    fn the_invite_shows_the_code_the_server_made_and_a_link_that_carries_it() {
        let hub = FakeHub::start(|seen| match seen.route() {
            "/roster/invite" => {
                Answer::ok(serde_json::json!({ "code": "invite-xyz", "sub": null }))
            }
            _ => Answer::ok(serde_json::json!({})),
        });
        let made = super::make(hub.base_url(), None).expect("an invite");
        assert_eq!(made.code, "invite-xyz");
        let decoded = whelk_core::seat_invite::decode_seat_invite(made.link).expect("a link");
        assert_eq!(decoded.code, "invite-xyz");
        assert_eq!(decoded.url, hub.base_url());
    }

    #[test]
    fn a_server_that_refuses_the_invite_says_why() {
        let hub = FakeHub::start(|_| {
            Answer::Json(
                403,
                serde_json::json!({ "error": "this key cannot make invites." }),
            )
        });
        let sentence = super::make(hub.base_url(), Some("member")).expect_err("a refusal");
        assert!(!sentence.is_empty());
    }
}
