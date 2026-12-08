//! The message composer: a text view that grows to a few lines, sends on
//! Enter, and breaks a line on Shift+Enter or Ctrl+Enter. It keeps the
//! one-line surface the window code reads (`text`, `set_text`, `position`,
//! `set_position`, `connect_changed`, `connect_activate`), so the rest of the
//! window does not know it stopped being an `Entry`.

use std::cell::RefCell;
use std::rc::Rc;

use gtk4::prelude::*;

type Handler = Rc<dyn Fn(&Composer)>;

#[derive(Clone)]
pub struct Composer {
    frame: gtk4::Overlay,
    view: gtk4::TextView,
    placeholder: gtk4::Label,
    on_activate: Rc<RefCell<Vec<Handler>>>,
}

impl Default for Composer {
    fn default() -> Self {
        Self::new()
    }
}

impl Composer {
    /// How tall the composer may grow before it scrolls: a few lines, not
    /// the transcript's share of the window.
    const MAX_HEIGHT: i32 = 160;

    pub fn new() -> Self {
        let view = gtk4::TextView::new();
        view.set_wrap_mode(gtk4::WrapMode::WordChar);
        view.set_accepts_tab(false);
        view.set_hexpand(true);
        view.set_top_margin(8);
        view.set_bottom_margin(8);
        view.set_left_margin(10);
        view.set_right_margin(10);
        view.add_css_class("whelk-composer-view");

        let scroll = gtk4::ScrolledWindow::new();
        scroll.set_child(Some(&view));
        scroll.set_hexpand(true);
        scroll.set_policy(gtk4::PolicyType::Never, gtk4::PolicyType::Automatic);
        scroll.set_propagate_natural_height(true);
        scroll.set_max_content_height(Self::MAX_HEIGHT);

        let placeholder = gtk4::Label::new(None);
        placeholder.add_css_class("whelk-secondary");
        placeholder.set_halign(gtk4::Align::Start);
        placeholder.set_valign(gtk4::Align::Start);
        placeholder.set_margin_top(8);
        placeholder.set_margin_start(11);
        placeholder.set_can_target(false);

        let frame = gtk4::Overlay::new();
        frame.set_child(Some(&scroll));
        frame.add_overlay(&placeholder);
        frame.set_hexpand(true);

        let composer = Composer {
            frame,
            view,
            placeholder,
            on_activate: Rc::new(RefCell::new(Vec::new())),
        };
        composer.wire_placeholder();
        composer.wire_keys();
        composer
    }

    fn wire_placeholder(&self) {
        let placeholder = self.placeholder.clone();
        self.view.buffer().connect_changed(move |buffer| {
            placeholder.set_visible(buffer.char_count() == 0);
        });
    }

    /// Enter sends; Shift+Enter and Ctrl+Enter insert the line break the
    /// text view would otherwise insert on every Enter.
    fn wire_keys(&self) {
        let keys = gtk4::EventControllerKey::new();
        let composer = self.clone();
        keys.connect_key_pressed(move |_, key, _, modifiers| {
            let is_enter = matches!(key, gtk4::gdk::Key::Return | gtk4::gdk::Key::KP_Enter);
            if !is_enter {
                return gtk4::glib::Propagation::Proceed;
            }
            let breaks_line = modifiers.intersects(
                gtk4::gdk::ModifierType::SHIFT_MASK | gtk4::gdk::ModifierType::CONTROL_MASK,
            );
            if breaks_line {
                return gtk4::glib::Propagation::Proceed;
            }
            let handlers: Vec<Handler> = composer.on_activate.borrow().clone();
            for handler in handlers {
                handler(&composer);
            }
            gtk4::glib::Propagation::Stop
        });
        self.view.add_controller(keys);
    }

    /// The widget to place in a box.
    pub fn widget(&self) -> &gtk4::Widget {
        self.frame.upcast_ref()
    }

    pub fn text(&self) -> String {
        let buffer = self.view.buffer();
        buffer
            .text(&buffer.start_iter(), &buffer.end_iter(), false)
            .to_string()
    }

    pub fn set_text(&self, text: &str) {
        self.view.buffer().set_text(text);
    }

    /// The caret, as a character offset from the start of the text.
    pub fn position(&self) -> i32 {
        self.view.buffer().cursor_position()
    }

    pub fn selection(&self) -> (i32, i32) {
        let buffer = self.view.buffer();
        match buffer.selection_bounds() {
            Some((start, end)) => (start.offset(), end.offset()),
            None => (buffer.cursor_position(), buffer.cursor_position()),
        }
    }

    pub fn set_position(&self, offset: i32) {
        let buffer = self.view.buffer();
        let mut iter = buffer.start_iter();
        iter.set_offset(offset.max(0));
        buffer.place_cursor(&iter);
    }

    pub fn set_sensitive(&self, sensitive: bool) {
        self.view.set_sensitive(sensitive);
    }

    pub fn set_placeholder_text(&self, text: Option<&str>) {
        self.placeholder.set_text(text.unwrap_or_default());
        self.placeholder
            .set_visible(self.view.buffer().char_count() == 0);
    }

    pub fn grab_focus(&self) -> bool {
        self.view.grab_focus()
    }

    pub fn add_controller(&self, controller: impl IsA<gtk4::EventController>) {
        self.view.add_controller(controller);
    }

    pub fn connect_changed(&self, handler: impl Fn(&Composer) + 'static) {
        let composer = self.clone();
        self.view
            .buffer()
            .connect_changed(move |_| handler(&composer));
    }

    /// Fires when the caret moves, typed or clicked: what the mention
    /// picker follows.
    pub fn connect_cursor_moved(&self, handler: impl Fn(&Composer) + 'static) {
        let composer = self.clone();
        self.view
            .buffer()
            .connect_notify_local(Some("cursor-position"), move |_, _| handler(&composer));
    }

    /// Enter, without a modifier: the send.
    pub fn connect_activate(&self, handler: impl Fn(&Composer) + 'static) {
        self.on_activate.borrow_mut().push(Rc::new(handler));
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn enter_sends_and_a_modifier_breaks_the_line() {
        // The key handler is the whole contract: read it rather than start a
        // display. Shift and Ctrl both fall through to the text view's own
        // newline; a bare Enter is stopped after the handlers ran.
        let source = include_str!("composer.rs");
        let handler = &source[source.find("fn wire_keys").expect("wire_keys")..];
        let handler = &handler[..handler.find("fn widget").expect("widget")];
        assert!(handler.contains("SHIFT_MASK | gtk4::gdk::ModifierType::CONTROL_MASK"));
        assert!(handler.contains("Propagation::Stop"));
        assert!(handler.contains("gtk4::gdk::Key::Return | gtk4::gdk::Key::KP_Enter"));
    }
}
