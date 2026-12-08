use crate::window::App;
use gtk4::prelude::*;
use std::rc::Rc;

pub(crate) const HEADING: &str = "Private network";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Work {
    Join,
    Leave,
    Open,
}

pub(crate) const NO_SERVER: &str =
    "Add a Whelk Server first. A private network is one your server hands out addresses on.";

fn waiting(work: Work) -> &'static str {
    match work {
        Work::Join => "Asking your server for an address.",
        Work::Leave => "Leaving the private network.",
        Work::Open => "Asking your router to open the port.",
    }
}

pub(crate) fn waiting_for(action: whelk_core::composer::NetAction) -> &'static str {
    match action {
        whelk_core::composer::NetAction::Join => waiting(Work::Join),
        whelk_core::composer::NetAction::Leave => waiting(Work::Leave),
        _ => waiting(Work::Open),
    }
}

pub(crate) fn section(app: &Rc<App>) -> gtk4::Box {
    let body = gtk4::Box::new(gtk4::Orientation::Vertical, 8);

    body.append(&note(
        "One address for this machine on a network only your own devices are on. \
         Your server hands it out, and the key stays on this machine.",
    ));

    body.append(&note(
        "Do not run this and Tailscale on the same machine. Both hand out addresses from \
         100.64.0.0/10, so whichever route wins takes the other network with it, and the \
         failure looks like Tailscale breaking.",
    ));

    let status = gtk4::Label::new(None);
    status.add_css_class("whelk-prose");
    status.set_wrap(true);
    status.set_xalign(0.0);
    status.set_text(&sentence(&crate::overlay::state()));
    body.append(&status);

    let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let join = gtk4::Button::with_label("Join");
    let leave = gtk4::Button::with_label("Leave");
    let open = gtk4::Button::with_label("Open the port");
    row.append(&join);
    row.append(&leave);
    row.append(&open);
    body.append(&row);

    let buttons = [join.clone(), leave.clone(), open.clone()];
    for (button, work) in [
        (join.clone(), Work::Join),
        (leave.clone(), Work::Leave),
        (open.clone(), Work::Open),
    ] {
        let app = app.clone();
        let status = status.clone();
        let buttons = buttons.clone();
        button.connect_clicked(move |_| {
            for it in &buttons {
                it.set_sensitive(false);
            }
            status.set_text(waiting(work));
            let Some(inputs) = crate::overlay::inputs(&app) else {
                status.set_text(NO_SERVER);
                for it in &buttons {
                    it.set_sensitive(true);
                }
                return;
            };
            let (sender, receiver) = std::sync::mpsc::channel::<String>();
            std::thread::spawn(move || {
                let said = match work {
                    Work::Join => sentence(&crate::overlay::join_with(&inputs)),
                    Work::Leave => sentence(&crate::overlay::leave_with(&inputs)),
                    Work::Open => crate::overlay::open_port_with(&inputs),
                };
                let _ = sender.send(said);
            });
            let (status, buttons) = (status.clone(), buttons.clone());
            gtk4::glib::timeout_add_local(std::time::Duration::from_millis(120), move || {
                let said = match receiver.try_recv() {
                    Ok(said) => said,
                    Err(std::sync::mpsc::TryRecvError::Empty) => {
                        return gtk4::glib::ControlFlow::Continue
                    }
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        "That did not finish, and nothing changed. Try again.".to_string()
                    }
                };
                status.set_text(&said);
                for it in &buttons {
                    it.set_sensitive(true);
                }
                gtk4::glib::ControlFlow::Break
            });
        });
    }

    body
}

pub(crate) fn sentence(state: &whelk_server_client::overlay::OverlayState) -> String {
    use whelk_server_client::overlay::OverlayState;
    match state {
        OverlayState::Off => {
            "Not on a private network. Joining asks your server for an address.".to_string()
        }
        OverlayState::Joined {
            address, endpoint, ..
        } => {
            format!("On, as {address}. This machine reaches your server at {endpoint}.")
        }
        OverlayState::Reported { sentence } => sentence.clone(),
        OverlayState::Refused { sentence } => sentence.clone(),
    }
}

fn note(text: &str) -> gtk4::Label {
    let label = gtk4::Label::new(Some(text));
    label.add_css_class("whelk-secondary");
    label.set_wrap(true);
    label.set_xalign(0.0);
    label
}

#[cfg(test)]
mod tests {
    use super::*;
    use whelk_server_client::overlay::OverlayState;

    #[test]
    fn every_state_says_what_it_means_without_naming_a_key() {
        for state in [
            OverlayState::Off,
            OverlayState::Joined {
                address: "100.64.0.2".into(),
                endpoint: "server.example:51820".into(),
                server_public_key: "xTIBA5rboUvnH4htodjb6e697QjLERt1NAB4mZqp8Dg=".into(),
                reach: "lan".into(),
            },
            OverlayState::Reported {
                sentence: "NAT-PMP opened 51820".into(),
            },
            OverlayState::Refused {
                sentence: "the server could not be asked".into(),
            },
        ] {
            let said = sentence(&state);
            assert!(!said.is_empty());
            assert!(
                !said.contains("PrivateKey") && !said.contains('='),
                "a status line never carries a key: {said}"
            );
        }
    }

    #[test]
    fn the_joined_sentence_names_the_address_and_the_server() {
        let said = sentence(&OverlayState::Joined {
            address: "100.64.0.2".into(),
            endpoint: "server.example:51820".into(),
            server_public_key: "xTIBA5rboUvnH4htodjb6e697QjLERt1NAB4mZqp8Dg=".into(),
            reach: "lan".into(),
        });
        assert!(said.contains("100.64.0.2"));
        assert!(said.contains("server.example:51820"));
    }
}
