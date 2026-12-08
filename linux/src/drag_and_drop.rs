use std::path::PathBuf;

use gtk4::prelude::*;
use whelk_core::composer_drop::{
    classify_dropped_item, dragged_link, insert_dropped_text, DroppedItem,
};

#[derive(Debug, Default, PartialEq, Eq)]
pub struct ComposerDrops {
    pub attachments: Vec<PathBuf>,
    pub text: Vec<String>,
}

pub fn sort_drops(items: Vec<String>) -> ComposerDrops {
    let mut drops = ComposerDrops::default();
    for item in items {
        match classify_dropped_item(item.clone()) {
            DroppedItem::Attachment => {
                if let Some(path) = gtk4::gio::File::for_uri(item.trim()).path() {
                    drops.attachments.push(path);
                }
            }
            DroppedItem::ComposerText => drops.text.push(item),
            DroppedItem::Ignored => {}
        }
    }
    drops
}

pub fn insert_at_chars(text: &str, start: i32, end: i32, dropped: &str) -> (String, i32) {
    let byte_at = |chars: i32| {
        text.char_indices()
            .nth(chars.max(0) as usize)
            .map(|(offset, _)| offset)
            .unwrap_or(text.len()) as u32
    };
    let edit = insert_dropped_text(
        text.to_string(),
        byte_at(start),
        byte_at(end),
        dropped.to_string(),
    );
    let caret = edit.text[..edit.caret as usize].chars().count() as i32;
    (edit.text, caret)
}

pub fn dragged_content(text: &str) -> gtk4::gdk::ContentProvider {
    let plain = gtk4::gdk::ContentProvider::for_value(&text.to_value());
    match dragged_link(text.to_string()) {
        Some(link) => {
            let uri_list = gtk4::glib::Bytes::from_owned(format!("{link}\r\n").into_bytes());
            gtk4::gdk::ContentProvider::new_union(&[
                gtk4::gdk::ContentProvider::for_bytes("text/uri-list", &uri_list),
                plain,
            ])
        }
        None => plain,
    }
}

pub fn drag_text_out(widget: &impl IsA<gtk4::Widget>, text: &str) {
    let source = gtk4::DragSource::new();
    source.set_actions(gtk4::gdk::DragAction::COPY);
    let text = text.to_string();
    source.connect_prepare(move |_, _, _| Some(dragged_content(&text)));
    widget.add_controller(source);
}

pub fn dropped_items(value: &gtk4::glib::Value) -> Vec<String> {
    if let Ok(list) = value.get::<gtk4::gdk::FileList>() {
        return list
            .files()
            .iter()
            .map(|file| file.uri().to_string())
            .collect();
    }
    if let Ok(file) = value.get::<gtk4::gio::File>() {
        return vec![file.uri().to_string()];
    }
    value
        .get::<String>()
        .map(|text| vec![text])
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dropped_file_stays_an_attachment_and_a_web_link_or_text_goes_into_the_composer() {
        let drops = sort_drops(vec![
            "file:///tmp/notes.md".to_string(),
            "https://getwhelk.com/docs".to_string(),
            "Review WHK-1430".to_string(),
            "   ".to_string(),
        ]);
        assert_eq!(drops.attachments, vec![PathBuf::from("/tmp/notes.md")]);
        assert_eq!(
            drops.text,
            vec![
                "https://getwhelk.com/docs".to_string(),
                "Review WHK-1430".to_string()
            ]
        );
    }

    #[test]
    fn dropped_text_goes_in_at_the_caret_counted_in_characters() {
        assert_eq!(
            insert_at_chars("read this", 4, 4, "https://a.b"),
            ("read https://a.b this".to_string(), 16)
        );
        assert_eq!(
            insert_at_chars("café old", 5, 8, "new"),
            ("café new".to_string(), 8)
        );
    }

    #[test]
    fn a_lone_web_address_drags_as_a_link_and_prose_drags_as_text_only() {
        assert_eq!(
            dragged_link("https://getwhelk.com".to_string()),
            Some("https://getwhelk.com".to_string())
        );
        assert_eq!(dragged_link("see https://getwhelk.com".to_string()), None);
    }
}
