use std::rc::Rc;

use gtk4::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::*;

use crate::seat::{
    self, SEAT_CLOCK_KEY, SEAT_DEVICE_KEY, SEAT_HOLDER_KEY, SEAT_LEASE_KEY, SEAT_SERVER_KEY,
};
use crate::window::App;

pub fn section(app: &Rc<App>) -> gtk4::Box {
    let body = gtk4::Box::new(gtk4::Orientation::Vertical, 8);

    let rows = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
    let warning = gtk4::Label::new(None);
    warning.add_css_class("whelk-failure");
    warning.set_wrap(true);
    warning.set_xalign(0.0);
    warning.set_visible(false);

    let caution = gtk4::Label::new(None);
    caution.add_css_class("whelk-failure");
    caution.set_wrap(true);
    caution.set_xalign(0.0);
    caution.set_visible(false);

    let failure = gtk4::Label::new(None);
    failure.add_css_class("whelk-failure");
    failure.set_wrap(true);
    failure.set_xalign(0.0);
    failure.set_visible(false);

    let invite = gtk4::Button::with_label("Invite someone to your server");
    invite.set_visible(!app.hubs().is_empty());
    let leave = gtk4::Button::with_label("Leave");

    let draw: Rc<dyn Fn()> = {
        let (app, rows, warning, caution, leave) = (
            app.clone(),
            rows.clone(),
            warning.clone(),
            caution.clone(),
            leave.clone(),
        );
        Rc::new(move || {
            while let Some(child) = rows.first_child() {
                rows.remove(&child);
            }
            let device_key = stored(&app, SEAT_DEVICE_KEY);
            let lease = stored(&app, SEAT_LEASE_KEY);

            let now = now_seconds();
            let highest_seen = stored(&app, SEAT_CLOCK_KEY)
                .and_then(|value| value.parse::<i64>().ok())
                .unwrap_or(0);
            let _ = app.set_setting(SEAT_CLOCK_KEY, &seat::bump(highest_seen, now).to_string());

            let report =
                seat::roster_report(lease.as_deref(), device_key.as_deref(), now, highest_seen);
            for line in report_lines(&report) {
                let label = gtk4::Label::new(Some(&line));
                label.set_wrap(true);
                label.set_xalign(0.0);
                label.add_css_class(if report.is_failure() {
                    "whelk-failure"
                } else {
                    "whelk-prose"
                });
                rows.append(&label);
            }
            match &report.warning {
                Some(text) => {
                    warning.set_text(text);
                    warning.set_visible(true);
                }
                None => warning.set_visible(false),
            }
            match &report.caution {
                Some(text) => {
                    caution.set_text(text);
                    caution.set_visible(true);
                }
                None => caution.set_visible(false),
            }
            leave.set_visible(report.has_seat());
        })
    };
    draw();

    body.append(&rows);
    body.append(&warning);
    body.append(&caution);
    body.append(&failure);
    body.append(&invite);
    body.append(&leave);

    let note = gtk4::Label::new(Some(
        "A seat on a shared server is free. Your seat is checked on this device. \
         Whelk asks only the server that issued it for a renewal, when Whelk starts.",
    ));
    note.add_css_class("whelk-meta");
    note.set_wrap(true);
    note.set_xalign(0.0);
    body.append(&note);

    {
        let app = app.clone();
        invite.connect_clicked(move |button| {
            let Some(window) = button.root().and_downcast::<gtk4::Window>() else {
                return;
            };
            crate::invite_view::present(&app, &window);
        });
    }

    {
        let (app, draw, failure) = (app.clone(), draw.clone(), failure.clone());
        leave.connect_clicked(move |button| {
            let Some(window) = button.root().and_downcast::<gtk4::Window>() else {
                return;
            };
            let ask = adw::MessageDialog::new(
                Some(&window),
                Some("Leave this seat?"),
                Some(
                    "Whelk keeps working. Your seat is off on this device until you join \
                     again.",
                ),
            );
            ask.add_response("cancel", "Cancel");
            ask.add_response("leave", "Leave");
            ask.set_response_appearance("leave", adw::ResponseAppearance::Destructive);
            ask.set_default_response(Some("cancel"));
            ask.set_close_response("cancel");
            let (app, draw, failure) = (app.clone(), draw.clone(), failure.clone());
            ask.connect_response(None, move |_, response| {
                if response != "leave" {
                    return;
                }
                let mut trouble = None;
                for key in [
                    SEAT_LEASE_KEY,
                    SEAT_DEVICE_KEY,
                    SEAT_SERVER_KEY,
                    SEAT_HOLDER_KEY,
                ] {
                    if let Err(error) = app.set_setting(key, "") {
                        trouble = Some(error.to_string());
                    }
                }
                match trouble {
                    None => {
                        failure.set_visible(false);
                        draw();
                    }
                    Some(error) => {
                        failure.set_text(&format!(
                            "Your seat was not fully removed from this device, so it may still \
                             hold it. ({error})"
                        ));
                        failure.set_visible(true);
                    }
                }
            });
            ask.present();
        });
    }

    body
}

pub fn open_join(app: &Rc<App>, parent: &gtk4::Window, prefill: &str) {
    present_join(app, parent, Rc::new(|| {}), prefill);
}

fn present_join(app: &Rc<App>, parent: &gtk4::Window, draw: Rc<dyn Fn()>, prefill: &str) {
    let window = adw::Window::new();
    window.set_transient_for(Some(parent));
    window.set_modal(true);
    window.set_title(Some("Join a server"));
    window.set_default_size(520, 380);

    let body = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
    body.set_margin_top(16);
    body.set_margin_bottom(16);
    body.set_margin_start(16);
    body.set_margin_end(16);

    let intro = gtk4::Label::new(Some(
        "Join a server. A seat is free. Paste the whelk://seat link it gave you, or pick a \
         paired server and type the invite code. Nothing but the request leaves this device.",
    ));
    intro.set_wrap(true);
    intro.set_xalign(0.0);
    intro.add_css_class("whelk-prose");
    body.append(&intro);

    let hubs = app.hubs();
    let report = gtk4::Box::new(gtk4::Orientation::Vertical, 6);

    let picker = (!hubs.is_empty()).then(|| {
        let names: Vec<String> = hubs
            .iter()
            .map(|hub| format!("{} · {}", hub.name, hub.base_url))
            .collect();
        let picker =
            gtk4::DropDown::from_strings(&names.iter().map(String::as_str).collect::<Vec<_>>());
        body.append(&label("Whelk Server"));
        body.append(&picker);
        picker
    });

    let code = gtk4::Entry::new();
    code.set_placeholder_text(Some("Invite code or whelk://seat link"));
    if !prefill.is_empty() {
        code.set_text(prefill);
    }
    body.append(&label("Invite code or link"));
    body.append(&code);

    let holder = gtk4::Entry::new();
    holder.set_placeholder_text(Some("Your name"));
    body.append(&label("Your name"));
    body.append(&holder);

    let redeem = gtk4::Button::with_label("Join this server");
    body.append(&redeem);
    body.append(&report);

    let close = gtk4::Button::with_label("Close");
    close.set_halign(gtk4::Align::End);
    body.append(&close);

    {
        let (app, draw, report, code, holder, picker, redeem, hubs) = (
            app.clone(),
            draw.clone(),
            report.clone(),
            code.clone(),
            holder.clone(),
            picker.clone(),
            redeem.clone(),
            hubs.clone(),
        );
        let handle = redeem.clone();
        handle.connect_clicked(move |_| {
            while let Some(child) = report.first_child() {
                report.remove(&child);
            }
            let entered = code.text().trim().to_string();
            let name = holder.text().trim().to_string();
            if name.is_empty() {
                report.append(&line(
                    "Enter the invite code and your name, then join.",
                    true,
                ));
                return;
            }
            let hub = picker
                .as_ref()
                .and_then(|picker| hubs.get(picker.selected() as usize).cloned());
            let prepared = match prepare(&app, &entered, hub.as_ref()) {
                Ok(prepared) => prepared,
                Err(sentence) => {
                    report.append(&line(&sentence, true));
                    return;
                }
            };

            redeem.set_sensitive(false);
            report.append(&line("Reading your seat…", false));

            let (sender, receiver) = std::sync::mpsc::channel();
            {
                let (base_url, token, invite, name) = (
                    prepared.base_url.clone(),
                    prepared.token.clone(),
                    prepared.code.clone(),
                    name.clone(),
                );
                std::thread::spawn(move || {
                    let _ = sender.send(redeem_seat(&base_url, token.as_deref(), &invite, &name));
                });
            }

            let (app, draw, report, code, holder, redeem) = (
                app.clone(),
                draw.clone(),
                report.clone(),
                code.clone(),
                holder.clone(),
                redeem.clone(),
            );
            let server_id = prepared.server_id.clone();
            gtk4::glib::timeout_add_local(std::time::Duration::from_millis(60), move || {
                let outcome = match receiver.try_recv() {
                    Ok(outcome) => outcome,
                    Err(std::sync::mpsc::TryRecvError::Empty) => {
                        return gtk4::glib::ControlFlow::Continue
                    }
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => JoinOutcome::Failed(
                        "Whelk could not finish reading your seat. Try again.".to_string(),
                    ),
                };
                while let Some(child) = report.first_child() {
                    report.remove(&child);
                }
                redeem.set_sensitive(true);
                match outcome {
                    JoinOutcome::Joined {
                        lease,
                        device_key,
                        holder: who,
                    } => {
                        let mut trouble = None;
                        let writes = [
                            (SEAT_LEASE_KEY, lease.as_str()),
                            (SEAT_DEVICE_KEY, device_key.as_deref().unwrap_or_default()),
                            (SEAT_SERVER_KEY, server_id.as_str()),
                            (SEAT_HOLDER_KEY, who.as_str()),
                        ];
                        for (key, value) in writes {
                            if let Err(error) = app.set_setting(key, value) {
                                trouble = Some(error.to_string());
                            }
                        }
                        let now = now_seconds();
                        let seen = stored(&app, SEAT_CLOCK_KEY)
                            .and_then(|value| value.parse::<i64>().ok())
                            .unwrap_or(0);
                        let _ = app.set_setting(SEAT_CLOCK_KEY, &seat::bump(seen, now).to_string());
                        match trouble {
                            None => {
                                code.set_text("");
                                holder.set_text("");
                                report.append(&line("Your seat is ready.", false));
                                draw();
                            }
                            Some(error) => report.append(&line(
                                &format!(
                                    "Your seat could not be saved to this device. Try again. \
                                     ({error})"
                                ),
                                true,
                            )),
                        }
                    }
                    JoinOutcome::Failed(sentence) => report.append(&line(&sentence, true)),
                }
                gtk4::glib::ControlFlow::Break
            });
        });
    }

    {
        let window = window.clone();
        close.connect_clicked(move |_| window.close());
    }

    window.set_content(Some(&body));
    window.present();
}

struct Prepared {
    base_url: String,
    token: Option<String>,
    server_id: String,
    code: String,
}

#[derive(Debug, PartialEq, Eq)]
enum JoinTarget {
    Manual,
    Invite {
        base_url: String,
        code: String,
        existing_id: Option<String>,
    },
}

fn resolve_join(entered: &str, existing: &[(String, String)]) -> JoinTarget {
    let Some(invite) = whelk_core::seat_invite::decode_seat_invite(entered.to_string()) else {
        return JoinTarget::Manual;
    };
    let base_url = invite.url.trim().to_string();
    let existing_id = existing
        .iter()
        .find(|(address, _)| address.trim() == base_url)
        .map(|(_, id)| id.clone());
    JoinTarget::Invite {
        base_url,
        code: invite.code,
        existing_id,
    }
}

fn prepare(
    app: &Rc<App>,
    entered: &str,
    hub: Option<&crate::store::Server>,
) -> Result<Prepared, String> {
    let existing: Vec<(String, String)> = app
        .all_servers()
        .into_iter()
        .map(|server| (server.base_url, server.id))
        .collect();
    match resolve_join(entered, &existing) {
        JoinTarget::Invite {
            base_url,
            code,
            existing_id,
        } => {
            let server_id = existing_id
                .clone()
                .unwrap_or_else(|| crate::window::mint_id("srv"));
            let use_token = whelk_record::key::server_key(&server_id).ok().flatten();
            if existing_id.is_none() {
                let server = crate::store::Server {
                    id: server_id.clone(),
                    name: base_url.clone(),
                    base_url: base_url.clone(),
                    kind: crate::setup::KIND_WHELK_HUB.to_string(),
                    dialect: "generic".to_string(),
                    default_model: None,
                    has_api_key: use_token.is_some(),
                    workspace: None,
                    cached_models_json: None,
                    shared_from: None,
                    created_at: now_seconds(),
                };
                app.save_server(&server).map_err(|error| {
                    format!(
                        "Whelk could not add the server to this device. Try again. \
                         ({error})"
                    )
                })?;
            }
            Ok(Prepared {
                base_url,
                token: use_token,
                server_id,
                code,
            })
        }
        JoinTarget::Manual => {
            let hub = hub.ok_or_else(|| {
                "Choose a paired server, or paste the whelk://seat link from your invite."
                    .to_string()
            })?;
            if entered.is_empty() {
                return Err("Enter the invite code and your name, then join.".to_string());
            }
            Ok(Prepared {
                base_url: hub.base_url.clone(),
                token: whelk_record::key::server_key(&hub.id).ok().flatten(),
                server_id: hub.id.clone(),
                code: entered.to_string(),
            })
        }
    }
}

enum JoinOutcome {
    Joined {
        lease: String,
        device_key: Option<String>,
        holder: String,
    },
    Failed(String),
}

fn redeem_seat(base_url: &str, token: Option<&str>, invite: &str, holder: &str) -> JoinOutcome {
    let lease = match seat::accept_seat(base_url, token, invite, holder) {
        Ok(lease) => lease,
        Err(error) => {
            return JoinOutcome::Failed(whelk_server_client::join_failure_sentence(&error))
        }
    };
    JoinOutcome::Joined {
        device_key: seat::fetch_device_key(base_url, Some(&lease)),
        lease,
        holder: holder.to_string(),
    }
}

pub fn renew_on_startup(app: &Rc<App>) {
    if stored(app, SEAT_LEASE_KEY).is_none() {
        return;
    }
    let (Some(server_id), Some(holder)) =
        (stored(app, SEAT_SERVER_KEY), stored(app, SEAT_HOLDER_KEY))
    else {
        return;
    };
    let Some(hub) = app
        .all_servers()
        .into_iter()
        .find(|server| server.id == server_id)
    else {
        return;
    };

    let base_url = hub.base_url.clone();
    let lease = stored(app, SEAT_LEASE_KEY);
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = sender.send(seat::renew_seat(&base_url, lease.as_deref(), &holder));
    });

    let app = app.clone();
    gtk4::glib::timeout_add_local(
        std::time::Duration::from_millis(200),
        move || match receiver.try_recv() {
            Ok(Ok(fresh)) => {
                if app.set_setting(SEAT_LEASE_KEY, &fresh).is_ok() {
                    let now = now_seconds();
                    let seen = stored(&app, SEAT_CLOCK_KEY)
                        .and_then(|value| value.parse::<i64>().ok())
                        .unwrap_or(0);
                    let _ = app.set_setting(SEAT_CLOCK_KEY, &seat::bump(seen, now).to_string());
                }
                gtk4::glib::ControlFlow::Break
            }
            Ok(Err(_)) => gtk4::glib::ControlFlow::Break,
            Err(std::sync::mpsc::TryRecvError::Empty) => gtk4::glib::ControlFlow::Continue,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => gtk4::glib::ControlFlow::Break,
        },
    );
}

fn stored(app: &Rc<App>, key: &str) -> Option<String> {
    app.setting(key)
        .ok()
        .flatten()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

fn now_seconds() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|since| since.as_secs() as i64)
        .unwrap_or(0)
}

fn report_lines(report: &seat::SeatReport) -> Vec<String> {
    if report.has_seat() || report.is_failure() {
        return report.lines.clone();
    }
    vec![
        "You have no seat on a server. Whelk works fully without one. If someone sent you an \
         invite, pair with their Whelk Server first, then join. A seat is free."
            .to_string(),
    ]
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
    use super::{redeem_seat, report_lines, resolve_join, JoinOutcome, JoinTarget};
    use whelk_core::seat_invite::{encode_seat_invite, SeatInvite};

    fn invite_link() -> String {
        encode_seat_invite(SeatInvite {
            url: "https://mac-mini.local:41235".into(),
            code: "invite-123".into(),
            label: Some("Acme".into()),
        })
    }

    #[test]
    fn a_bare_code_stays_on_the_manual_path() {
        assert_eq!(resolve_join("invite-123", &[]), JoinTarget::Manual);
        assert_eq!(resolve_join("", &[]), JoinTarget::Manual);
    }

    #[test]
    fn a_seat_link_carries_its_server_and_code() {
        let target = resolve_join(&invite_link(), &[]);
        assert_eq!(
            target,
            JoinTarget::Invite {
                base_url: "https://mac-mini.local:41235".into(),
                code: "invite-123".into(),
                existing_id: None,
            }
        );
    }

    #[test]
    fn a_link_for_a_paired_server_reuses_its_row() {
        let existing = vec![(
            "https://mac-mini.local:41235".to_string(),
            "srv-here".to_string(),
        )];
        let JoinTarget::Invite { existing_id, .. } = resolve_join(&invite_link(), &existing) else {
            panic!("a seat link must resolve to an invite target");
        };
        assert_eq!(
            existing_id,
            Some("srv-here".to_string()),
            "an invite for an address already on the roster keeps that row"
        );
    }

    #[test]
    fn joining_with_an_invite_returns_the_lease_the_server_gave() {
        use whelk_server_client::fake::{Answer, FakeHub};
        let hub = FakeHub::start(|seen| match seen.route() {
            "/seat/accept" => Answer::ok(serde_json::json!({ "lease": "lease-token" })),
            "/app" => Answer::ok(serde_json::json!({
                "name": "whelk-hub",
                "device_public_key": "server-device-key",
            })),
            _ => Answer::ok(serde_json::json!({})),
        });
        let JoinOutcome::Joined {
            lease,
            device_key,
            holder,
        } = redeem_seat(hub.base_url(), None, "invite-xyz", "sam")
        else {
            panic!("the join must succeed");
        };
        assert_eq!(lease, "lease-token");
        assert_eq!(holder, "sam");
        assert_eq!(
            device_key.as_deref(),
            Some("server-device-key"),
            "the join reads the server device key from the handshake, to verify the free seat"
        );
    }

    #[test]
    fn a_refused_invite_says_to_ask_for_a_new_one() {
        use whelk_server_client::fake::{Answer, FakeHub};
        let hub = FakeHub::start(|_| {
            Answer::Json(
                400,
                serde_json::json!({ "error": "that invite is not open on this server." }),
            )
        });
        let JoinOutcome::Failed(sentence) = redeem_seat(hub.base_url(), None, "old", "sam") else {
            panic!("a refused invite must fail");
        };
        assert!(sentence.contains("refused or has expired"), "{sentence}");
        assert!(sentence.contains("new invite"), "{sentence}");
    }

    #[test]
    fn a_device_with_no_seat_reads_the_free_sentence() {
        let absent = crate::seat::roster_report(None, None, 0, 0);
        let lines = report_lines(&absent);
        assert_eq!(lines.len(), 1);
        assert!(lines[0].contains("A seat is free"));
        assert!(!lines[0].contains("Enterprise"));
    }
}
