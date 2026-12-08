use std::rc::Rc;

use gtk4::prelude::*;
use libadwaita as adw;
use whelk_core::session_panes::{
    session_panes_accent_owner, session_panes_close, session_panes_open_beside,
    session_panes_open_previous_beside, session_panes_resize, session_panes_shown, PaneSide,
    SessionPanes,
};

use super::pane_body::{self, PaneBody};
use super::{redraw_chips, render_transcript, submit, App};

const BESIDE: &str = "whelk-beside-transcript";
pub(super) const MINIMUM_PANE_WIDTH: f64 = 360.0;

pub(crate) struct PaneWidgets {
    sessions: gtk4::Paned,
    primary_transcript: gtk4::Box,
    primary_send: gtk4::Button,
    primary_header: PaneHeader,
    beside_header: PaneHeader,
    beside: gtk4::Box,
    beside_transcript: gtk4::Box,
    beside_send: gtk4::Button,
    beside_chips: gtk4::Box,
    beside_state: Rc<dyn Fn()>,
}

struct PaneHeader {
    row: gtk4::Box,
    title: gtk4::Label,
}

impl App {
    pub(crate) fn session_panes(&self) -> SessionPanes {
        SessionPanes {
            primary: self.selected.borrow().clone(),
            ..self.panes.borrow().clone()
        }
    }

    pub(crate) fn set_session_panes(&self, panes: SessionPanes) {
        self.selected.replace(panes.primary.clone());
        self.panes.replace(panes);
    }
}

pub(super) fn name_transcript(transcript: &gtk4::Box, side: PaneSide) {
    if side == PaneSide::Beside {
        transcript.set_widget_name(BESIDE);
    }
}

pub(super) fn focus(app: &App, side: Option<PaneSide>) {
    app.focused_pane.set(side);
    mark_accent(app);
}

fn mark_accent(app: &App) {
    let owner = session_panes_accent_owner(app.session_panes(), app.focused_pane.get(), true);
    if let Some(widgets) = app.pane_widgets.borrow().as_ref() {
        for (send, side) in [
            (&widgets.primary_send, PaneSide::Primary),
            (&widgets.beside_send, PaneSide::Beside),
        ] {
            let (on, off) = if owner == side {
                ("whelk-send", "whelk-send-quiet")
            } else {
                ("whelk-send-quiet", "whelk-send")
            };
            send.remove_css_class(off);
            send.add_css_class(on);
        }
    }
}

pub(super) fn transcripts_showing(app: &App, conversation_id: &str) -> Vec<gtk4::Box> {
    let panes = app.session_panes();
    let Some(widgets) = app.pane_widgets.borrow().as_ref().map(|widgets| {
        [
            (widgets.primary_transcript.clone(), PaneSide::Primary),
            (widgets.beside_transcript.clone(), PaneSide::Beside),
        ]
    }) else {
        return Vec::new();
    };
    widgets
        .into_iter()
        .filter(|(_, side)| conversation_for(&panes, *side).as_deref() == Some(conversation_id))
        .map(|(transcript, _)| transcript)
        .collect()
}

pub(super) fn side_of(transcript: &gtk4::Box) -> PaneSide {
    if transcript.widget_name() == BESIDE {
        PaneSide::Beside
    } else {
        PaneSide::Primary
    }
}

pub(super) fn conversation_for(panes: &SessionPanes, side: PaneSide) -> Option<String> {
    match side {
        PaneSide::Primary => panes.primary.clone(),
        PaneSide::Beside => panes.beside.clone(),
    }
}

pub(super) fn conversation_in(app: &App, transcript: &gtk4::Box) -> Option<String> {
    conversation_for(&app.session_panes(), side_of(transcript))
}

pub(super) fn shown(app: &App) -> Vec<String> {
    session_panes_shown(app.session_panes(), true)
}

pub(super) fn is_shown(app: &App, conversation_id: &str) -> bool {
    shown(app).iter().any(|id| id == conversation_id)
}

pub(super) fn open_beside(app: &Rc<App>, conversation_id: &str) {
    let panes = session_panes_open_beside(app.session_panes(), conversation_id.to_string(), None);
    app.set_session_panes(panes);
    refresh(app);
    render_primary(app);
}

pub(super) fn open_previous_beside(app: &Rc<App>) {
    app.set_session_panes(session_panes_open_previous_beside(
        app.session_panes(),
        None,
    ));
    refresh(app);
    render_primary(app);
}

fn render_primary(app: &Rc<App>) {
    let primary = app
        .pane_widgets
        .borrow()
        .as_ref()
        .map(|widgets| widgets.primary_transcript.clone());
    if let Some(transcript) = primary {
        render_transcript(app, &transcript);
        let _ = transcript.activate_action("whelk.turn-state-changed", None);
    }
}

fn close(app: &Rc<App>, side: PaneSide) {
    app.set_session_panes(session_panes_close(app.session_panes(), side));
    refresh(app);
    if side == PaneSide::Primary {
        render_primary(app);
    }
}

pub(super) fn refresh(app: &Rc<App>) {
    let Some((sessions, beside_transcript, beside_chips, beside_state, titles)) =
        app.pane_widgets.borrow().as_ref().map(|widgets| {
            let panes = app.session_panes();
            let two = panes.beside.is_some();
            widgets.beside.set_visible(two);
            widgets.primary_header.row.set_visible(two);
            widgets.beside_header.row.set_visible(two);
            (
                widgets.sessions.clone(),
                widgets.beside_transcript.clone(),
                widgets.beside_chips.clone(),
                widgets.beside_state.clone(),
                [
                    (widgets.primary_header.title.clone(), panes.primary),
                    (widgets.beside_header.title.clone(), panes.beside),
                ],
            )
        })
    else {
        return;
    };
    for (label, id) in titles {
        label.set_text(&id.map(|id| title_of(app, &id)).unwrap_or_default());
    }
    place_divider(app, &sessions);
    let beside = app.session_panes().beside;
    if beside.is_some() {
        render_transcript(app, &beside_transcript);
    }
    redraw_chips(app, beside.as_deref(), &beside_chips);
    beside_state();
    mark_accent(app);
}

fn title_of(app: &App, conversation_id: &str) -> String {
    app.store
        .borrow()
        .conversations()
        .ok()
        .and_then(|rows| rows.into_iter().find(|row| row.id == conversation_id))
        .map(|row| row.title)
        .unwrap_or_default()
}

fn place_divider(app: &App, sessions: &gtk4::Paned) {
    let width = sessions.width();
    if width > 0 {
        sessions.set_position((app.panes.borrow().split * f64::from(width)).round() as i32);
    }
}

fn note_divider(app: &App, sessions: &gtk4::Paned) {
    let width = f64::from(sessions.width());
    if width <= 0.0 || app.panes.borrow().beside.is_none() {
        return;
    }
    let split = f64::from(sessions.position()) / width;
    let resized = session_panes_resize(app.session_panes(), split, width, MINIMUM_PANE_WIDTH);
    let clamped = (resized.split - split).abs() * width >= 1.0;
    app.set_session_panes(resized);
    if clamped {
        place_divider(app, sessions);
    }
}

fn header(app: &Rc<App>, side: PaneSide) -> PaneHeader {
    let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    row.add_css_class("whelk-pane-header");
    row.set_visible(false);
    let title = gtk4::Label::new(None);
    title.set_xalign(0.0);
    title.set_hexpand(true);
    title.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    row.append(&title);
    let close_button = gtk4::Button::from_icon_name("window-close-symbolic");
    close_button.set_tooltip_text(Some("Close this pane"));
    close_button.add_css_class("flat");
    {
        let app = app.clone();
        close_button.connect_clicked(move |_| close(&app, side));
    }
    row.append(&close_button);
    PaneHeader { row, title }
}

pub(super) fn install(
    app: &Rc<App>,
    window: &adw::ApplicationWindow,
    primary: PaneBody,
) -> gtk4::Paned {
    let primary_header = header(app, PaneSide::Primary);
    primary.root.prepend(&primary_header.row);

    let beside_header = header(app, PaneSide::Beside);
    let body = pane_body::build(app, window, PaneSide::Beside);
    body.root.add_css_class("whelk-pane");
    body.root.set_visible(false);
    body.root.prepend(&beside_header.row);

    let beside_state: Rc<dyn Fn()> = {
        let (app, send, typed) = (app.clone(), body.send.clone(), body.entry.clone());
        Rc::new(move || {
            let running = app
                .session_panes()
                .beside
                .is_some_and(|id| app.turn_is_running(&id) || app.agent_turn_is_running(&id));
            let stops = running && typed.text().trim().is_empty();
            send.set_label(if stops { "Stop" } else { "Send" });
        })
    };
    {
        let state = beside_state.clone();
        body.entry.connect_changed(move |_| state());
    }
    {
        let (app, entry, transcript, chips, state) = (
            app.clone(),
            body.entry.clone(),
            body.transcript.clone(),
            body.chips.clone(),
            beside_state.clone(),
        );
        body.send
            .connect_clicked(move |_| submit(&app, &entry, &transcript, &chips, &state, true));
    }
    {
        let (app, transcript, chips, state) = (
            app.clone(),
            body.transcript.clone(),
            body.chips.clone(),
            beside_state.clone(),
        );
        body.entry
            .connect_activate(move |entry| submit(&app, entry, &transcript, &chips, &state, false));
    }

    let sessions = gtk4::Paned::new(gtk4::Orientation::Horizontal);
    sessions.add_css_class("whelk-sessions");
    sessions.set_start_child(Some(&primary.root));
    sessions.set_end_child(Some(&body.root));
    sessions.set_resize_start_child(true);
    sessions.set_resize_end_child(true);
    sessions.set_shrink_start_child(false);
    sessions.set_shrink_end_child(false);
    {
        let app = app.clone();
        sessions.connect_position_notify(move |sessions| note_divider(&app, sessions));
    }

    *app.pane_widgets.borrow_mut() = Some(PaneWidgets {
        sessions: sessions.clone(),
        primary_transcript: primary.transcript,
        primary_send: primary.send,
        primary_header,
        beside_header,
        beside: body.root,
        beside_transcript: body.transcript,
        beside_send: body.send,
        beside_chips: body.chips,
        beside_state,
    });
    sessions
}

pub(super) fn refresh_beside(app: &Rc<App>) {
    let beside = app.pane_widgets.borrow().as_ref().map(|widgets| {
        (
            widgets.beside_state.clone(),
            widgets.beside_transcript.clone(),
        )
    });
    if let Some((state, transcript)) = beside {
        state();
        if app.session_panes().beside.is_some() {
            super::follow_ups::drain(app, &transcript);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use whelk_core::session_panes::{session_panes_forget, session_panes_select};

    fn app() -> Rc<App> {
        let path =
            std::env::temp_dir().join(format!("whelk-panes-{}.db", super::super::mint_id("t")));
        let store = crate::store::Store::open(&path, "test-key").expect("a store");
        App::new(store, path, "test-key".to_string())
    }

    #[test]
    fn each_pane_reads_its_own_session() {
        let app = app();
        app.set_session_panes(session_panes_select(
            app.session_panes(),
            Some("plan".into()),
        ));
        assert_eq!(
            conversation_for(&app.session_panes(), PaneSide::Primary).as_deref(),
            Some("plan")
        );
        assert_eq!(
            conversation_for(&app.session_panes(), PaneSide::Beside),
            None
        );

        app.set_session_panes(session_panes_open_beside(
            app.session_panes(),
            "build".into(),
            None,
        ));
        assert_eq!(app.selected.borrow().as_deref(), Some("plan"));
        assert_eq!(
            conversation_for(&app.session_panes(), PaneSide::Beside).as_deref(),
            Some("build")
        );
        assert!(is_shown(&app, "plan") && is_shown(&app, "build"));
    }

    #[test]
    fn closing_the_first_pane_moves_the_second_into_the_primary() {
        let app = app();
        app.set_session_panes(session_panes_select(
            app.session_panes(),
            Some("plan".into()),
        ));
        app.set_session_panes(session_panes_open_beside(
            app.session_panes(),
            "build".into(),
            None,
        ));
        app.set_session_panes(session_panes_close(app.session_panes(), PaneSide::Primary));
        assert_eq!(app.selected.borrow().as_deref(), Some("build"));
        assert!(!is_shown(&app, "plan"));
    }

    #[test]
    fn the_shortcut_opens_the_session_shown_before_and_a_delete_closes_its_pane() {
        let app = app();
        app.set_session_panes(session_panes_select(
            app.session_panes(),
            Some("plan".into()),
        ));
        app.set_session_panes(session_panes_select(
            app.session_panes(),
            Some("build".into()),
        ));
        app.set_session_panes(session_panes_open_previous_beside(
            app.session_panes(),
            None,
        ));
        assert_eq!(app.session_panes().beside.as_deref(), Some("plan"));

        app.set_session_panes(session_panes_forget(app.session_panes(), "plan".into()));
        assert_eq!(app.session_panes().beside, None);
        assert_eq!(app.selected.borrow().as_deref(), Some("build"));
    }
}
