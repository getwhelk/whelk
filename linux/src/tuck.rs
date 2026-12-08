use gtk4::prelude::*;

const LIGHT: &[u8] = include_bytes!("../../brand/tuck-light.svg");
const DARK: &[u8] = include_bytes!("../../brand/tuck-dark.svg");

pub const FIRST_ANSWER_KEY: &str = "first_answer_message_id";
pub const FIRST_ANSWER_SENTENCE: &str = "First answer, from a model you run.";

thread_local! {
    static TEXTURES: std::cell::RefCell<[Option<gtk4::gdk::Texture>; 2]> =
        const { std::cell::RefCell::new([None, None]) };
}

fn texture(dark: bool) -> Option<gtk4::gdk::Texture> {
    TEXTURES.with(|cache| {
        let mut cache = cache.borrow_mut();
        let slot = &mut cache[usize::from(dark)];
        if slot.is_none() {
            let bytes = gtk4::glib::Bytes::from_static(if dark { DARK } else { LIGHT });
            *slot = gtk4::gdk::Texture::from_bytes(&bytes).ok();
        }
        slot.clone()
    })
}

pub fn figure(width: i32) -> gtk4::Picture {
    let manager = libadwaita::StyleManager::default();
    let shown = texture(manager.is_dark());
    let height = shown
        .as_ref()
        .filter(|it| it.width() > 0)
        .map_or(width, |it| width * it.height() / it.width());
    let picture = gtk4::Picture::builder()
        .accessible_role(gtk4::AccessibleRole::Presentation)
        .can_shrink(true)
        .content_fit(gtk4::ContentFit::Contain)
        .halign(gtk4::Align::Center)
        .width_request(width)
        .height_request(height)
        .build();
    picture.set_paintable(shown.as_ref());
    let weak = picture.downgrade();
    let handler = manager.connect_dark_notify(move |manager| {
        if let Some(picture) = weak.upgrade() {
            picture.set_paintable(texture(manager.is_dark()).as_ref());
        }
    });
    let handler = std::cell::Cell::new(Some(handler));
    picture.connect_destroy(move |_| {
        if let Some(handler) = handler.take() {
            libadwaita::StyleManager::default().disconnect(handler);
        }
    });
    picture
}

pub fn empty_state(width: i32, sentence: &str) -> gtk4::Box {
    let column = gtk4::Box::new(gtk4::Orientation::Vertical, 10);
    column.set_margin_top(16);
    column.set_margin_bottom(16);
    column.append(&figure(width));
    let label = gtk4::Label::new(Some(sentence));
    label.add_css_class("whelk-prose");
    label.set_wrap(true);
    label.set_justify(gtk4::Justification::Center);
    label.set_halign(gtk4::Align::Center);
    column.append(&label);
    column
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_drawings_are_the_generated_pair() {
        let light = std::str::from_utf8(LIGHT).expect("utf-8");
        let dark = std::str::from_utf8(DARK).expect("utf-8");
        assert!(light.starts_with("<svg") && dark.starts_with("<svg"));
        assert_ne!(light, dark);
    }
}
