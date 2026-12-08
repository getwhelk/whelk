use std::rc::Rc;

use gtk4::prelude::*;
use whelk_server_client::move_offer::{has_local_server, MoveOffer, SENTENCE};

use super::{redraw_transcripts, App, TurnAnswer};
use crate::store::Server;

pub(super) fn wanted(
    offer: &MoveOffer,
    answer: Option<&TurnAnswer>,
    bound: Option<&Server>,
    servers: &[Server],
) -> bool {
    let answered_by_cloud = match answer {
        Some(answer) => answer.cloud,
        None => bound.is_some_and(|server| server.kind == crate::setup::KIND_ANTHROPIC),
    };
    offer.shows(
        answered_by_cloud,
        has_local_server(servers.iter().map(|server| server.kind.as_str())),
    )
}

pub(super) fn row(app: &Rc<App>, conversation_id: &str) -> Option<gtk4::Box> {
    if app.turn_is_running(conversation_id) {
        return None;
    }
    let answer = app.answered.borrow().get(conversation_id).cloned();
    let bound = app.server_for(conversation_id).ok().flatten();
    let servers = app.store.borrow().servers().ok()?;
    if !wanted(
        &app.move_offer.borrow(),
        answer.as_ref(),
        bound.as_ref(),
        &servers,
    ) {
        return None;
    }
    let column = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
    column.set_widget_name("move-offer");
    let label = gtk4::Label::new(Some(SENTENCE));
    label.add_css_class("whelk-meta");
    label.set_wrap(true);
    label.set_xalign(0.0);
    column.append(&label);

    let actions = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let add = gtk4::Button::with_label("Add a server");
    {
        let column = column.clone();
        add.connect_clicked(move |_| {
            let _ = column.activate_action("whelk.open-servers", None);
        });
    }
    let later = gtk4::Button::with_label("Not now");
    {
        let app = app.clone();
        later.connect_clicked(move |_| {
            app.move_offer.borrow_mut().dismiss();
            redraw_transcripts(&app);
        });
    }
    actions.append(&add);
    actions.append(&later);
    column.append(&actions);
    Some(column)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn server(kind: &str) -> Server {
        Server {
            id: "s1".into(),
            name: "Server".into(),
            base_url: "http://127.0.0.1:1234".into(),
            kind: kind.into(),
            dialect: String::new(),
            default_model: None,
            has_api_key: false,
            workspace: None,
            cached_models_json: None,
            shared_from: None,
            created_at: 0,
        }
    }

    fn cloud_answer() -> TurnAnswer {
        TurnAnswer {
            upstream: Some("Anthropic".into()),
            cloud: true,
        }
    }

    #[test]
    fn a_cloud_answer_with_no_local_server_shows_the_offer() {
        let cloud_key = server(crate::setup::KIND_ANTHROPIC);
        assert!(wanted(
            &MoveOffer::default(),
            Some(&cloud_answer()),
            Some(&cloud_key),
            std::slice::from_ref(&cloud_key),
        ));
        assert!(wanted(
            &MoveOffer::default(),
            None,
            Some(&cloud_key),
            std::slice::from_ref(&cloud_key),
        ));
    }

    #[test]
    fn dismissing_hides_the_offer() {
        let cloud_key = server(crate::setup::KIND_ANTHROPIC);
        let mut offer = MoveOffer::default();
        offer.dismiss();
        assert!(!wanted(
            &offer,
            Some(&cloud_answer()),
            Some(&cloud_key),
            std::slice::from_ref(&cloud_key),
        ));
    }

    #[test]
    fn a_configured_local_server_hides_the_offer() {
        let cloud_key = server(crate::setup::KIND_ANTHROPIC);
        let runtime = server("openai_compat");
        assert!(!wanted(
            &MoveOffer::default(),
            Some(&cloud_answer()),
            Some(&cloud_key),
            &[cloud_key.clone(), runtime],
        ));
    }

    #[test]
    fn a_local_answer_shows_no_offer() {
        let local = TurnAnswer {
            upstream: None,
            cloud: false,
        };
        assert!(!wanted(&MoveOffer::default(), Some(&local), None, &[]));
    }
}
