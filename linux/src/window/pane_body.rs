use std::cell::RefCell;
use std::rc::Rc;

use gtk4::prelude::*;
use libadwaita as adw;
use whelk_core::session_panes::PaneSide;

use super::{
    choose_mention, move_picker, offer_mentions, panes, redraw_chips, take_attachment, take_drops,
    App,
};
use crate::composer::Composer;

pub(crate) struct PaneBody {
    pub(super) root: gtk4::Box,
    pub(super) transcript: gtk4::Box,
    pub(super) entry: Composer,
    pub(super) send: gtk4::Button,
    pub(super) chips: gtk4::Box,
}

pub(super) fn build(app: &Rc<App>, window: &adw::ApplicationWindow, side: PaneSide) -> PaneBody {
    let transcript = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
    panes::name_transcript(&transcript, side);
    app.transcripts.borrow_mut().push(transcript.clone());
    transcript.add_css_class("whelk-content");
    transcript.set_margin_top(16);
    transcript.set_margin_bottom(16);
    transcript.set_margin_start(20);
    transcript.set_margin_end(20);
    super::rows::install(app, &transcript);

    let entry = Composer::new();
    entry.set_placeholder_text(Some("Message"));

    let send = gtk4::Button::with_label("Send");
    send.add_css_class("whelk-send");

    let attach = gtk4::Button::from_icon_name("mail-attachment-symbolic");
    attach.set_tooltip_text(Some("Attach a file"));

    let mic = crate::speech::dictation_button(&entry);
    let meeting = crate::speech::meeting_button(&entry);

    let toolbar = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    toolbar.add_css_class("whelk-composer-toolbar");
    toolbar.append(&attach);
    toolbar.append(&mic);
    toolbar.append(&meeting);
    let spacer = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
    spacer.set_hexpand(true);
    toolbar.append(&spacer);
    toolbar.append(&send);

    let composer = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
    composer.add_css_class("whelk-composer");
    composer.set_margin_top(10);
    composer.set_margin_bottom(10);
    composer.set_margin_start(20);
    composer.set_margin_end(20);
    composer.append(entry.widget());
    composer.append(&toolbar);

    let chips = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    chips.set_margin_start(20);
    chips.set_margin_end(20);
    chips.set_visible(false);

    let root = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    root.append(&transcript);
    root.append(&chips);
    root.append(&composer);

    mention_picker(app, &entry, &transcript);
    attach_files(app, window, &attach, &chips, &transcript);
    take_dropped(app, &root, &entry, &chips, &transcript);
    claim_accent_on_focus(app, &entry, side);

    PaneBody {
        root,
        transcript,
        entry,
        send,
        chips,
    }
}

fn mention_picker(app: &Rc<App>, entry: &Composer, transcript: &gtk4::Box) {
    let list = gtk4::ListBox::new();
    list.add_css_class("whelk-picker");
    list.set_selection_mode(gtk4::SelectionMode::Browse);
    let scroll = gtk4::ScrolledWindow::new();
    scroll.set_child(Some(&list));
    scroll.set_min_content_height(180);
    scroll.set_max_content_height(240);
    let note = gtk4::Label::new(None);
    note.set_xalign(0.0);
    note.add_css_class("whelk-secondary");
    note.set_margin_start(8);
    note.set_margin_bottom(4);
    note.set_visible(false);
    let body = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    body.append(&scroll);
    body.append(&note);
    let popover = gtk4::Popover::new();
    popover.set_child(Some(&body));
    popover.set_parent(entry.widget());
    popover.set_position(gtk4::PositionType::Top);
    popover.set_autohide(false);
    popover.set_has_arrow(false);

    let asked = Rc::new(RefCell::new(String::new()));
    let offer: Rc<dyn Fn(&Composer)> = {
        let (app, transcript, popover, list, note) = (
            app.clone(),
            transcript.clone(),
            popover.clone(),
            list.clone(),
            note.clone(),
        );
        Rc::new(move |entry| {
            let shown = panes::conversation_in(&app, &transcript);
            offer_mentions(&app, shown, entry, &popover, &list, &note, &asked);
        })
    };
    {
        let offer = offer.clone();
        entry.connect_changed(move |entry| offer(entry));
    }
    entry.connect_cursor_moved(move |entry| offer(entry));

    let keys = gtk4::EventControllerKey::new();
    keys.set_propagation_phase(gtk4::PropagationPhase::Capture);
    {
        let (popover, list, entry) = (popover.clone(), list.clone(), entry.clone());
        keys.connect_key_pressed(move |_, key, _, _| {
            if !popover.is_visible() {
                return gtk4::glib::Propagation::Proceed;
            }
            match key {
                gtk4::gdk::Key::Down => move_picker(&list, 1),
                gtk4::gdk::Key::Up => move_picker(&list, -1),
                gtk4::gdk::Key::Tab => choose_mention(&entry, &popover, &list),
                gtk4::gdk::Key::Escape => popover.popdown(),
                _ => return gtk4::glib::Propagation::Proceed,
            }
            gtk4::glib::Propagation::Stop
        });
    }
    entry.add_controller(keys);

    let entry = entry.clone();
    list.connect_row_activated(move |list, _| choose_mention(&entry, &popover, list));
}

fn attach_files(
    app: &Rc<App>,
    window: &adw::ApplicationWindow,
    attach: &gtk4::Button,
    chips: &gtk4::Box,
    transcript: &gtk4::Box,
) {
    let (app, window, chips, transcript) = (
        app.clone(),
        window.clone(),
        chips.clone(),
        transcript.clone(),
    );
    attach.connect_clicked(move |_| {
        let dialog = gtk4::FileDialog::new();
        dialog.set_title("Attach a file");
        let (app, chips, transcript) = (app.clone(), chips.clone(), transcript.clone());
        dialog.open(Some(&window), gtk4::gio::Cancellable::NONE, move |result| {
            let Ok(file) = result else { return };
            let Some(path) = file.path() else { return };
            let shown = panes::conversation_in(&app, &transcript);
            take_attachment(&app, shown.as_deref(), &path);
            redraw_chips(&app, shown.as_deref(), &chips);
        });
    });
}

fn take_dropped(
    app: &Rc<App>,
    root: &gtk4::Box,
    entry: &Composer,
    chips: &gtk4::Box,
    transcript: &gtk4::Box,
) {
    let (app, entry, chips, transcript) = (
        app.clone(),
        entry.clone(),
        chips.clone(),
        transcript.clone(),
    );
    let drop = gtk4::DropTarget::new(
        gtk4::gdk::FileList::static_type(),
        gtk4::gdk::DragAction::COPY,
    );
    drop.set_types(&[
        gtk4::gdk::FileList::static_type(),
        gtk4::gio::File::static_type(),
        String::static_type(),
    ]);
    drop.connect_drop(move |_, value, _, _| {
        let shown = panes::conversation_in(&app, &transcript);
        take_drops(&app, shown.as_deref(), &entry, &chips, value)
    });
    root.add_controller(drop);
}

fn claim_accent_on_focus(app: &Rc<App>, entry: &Composer, side: PaneSide) {
    let focus = gtk4::EventControllerFocus::new();
    {
        let app = app.clone();
        focus.connect_enter(move |_| panes::focus(&app, Some(side)));
    }
    {
        let app = app.clone();
        focus.connect_leave(move |_| {
            if app.focused_pane.get() == Some(side) {
                panes::focus(&app, None);
            }
        });
    }
    entry.add_controller(focus);
}
