use std::cell::Cell;

use gtk4::glib;
use gtk4::prelude::*;
use gtk4::subclass::prelude::*;

/// What a transcript ListView row stands for. The model is heterogeneous: one
/// head row of notices, one row per message, and one footer row of the turn
/// indicator, the follow-ups and the pending permission. The factory reads the
/// kind to build the right widget.
pub(crate) mod kind {
    pub const HEAD: u32 = 0;
    pub const MESSAGE: u32 = 1;
    pub const FOOTER: u32 = 2;
}

mod imp {
    use super::*;

    #[derive(Default, glib::Properties)]
    #[properties(wrapper_type = super::RowItem)]
    pub struct RowItem {
        #[property(get, set)]
        pub kind: Cell<u32>,
        /// The message index for a MESSAGE row; unused for HEAD and FOOTER.
        #[property(get, set)]
        pub index: Cell<u32>,
        /// A generation that bumps when the row must rebuild. The ListStore
        /// holds the same object across a splice, so the factory compares the
        /// generation it last bound against this one to decide whether to
        /// rebuild the widget or leave it in place (the streaming tail).
        #[property(get, set)]
        pub generation: Cell<u64>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for RowItem {
        const NAME: &'static str = "WhelkRowItem";
        type Type = super::RowItem;
    }

    #[glib::derived_properties]
    impl ObjectImpl for RowItem {}
}

glib::wrapper! {
    pub struct RowItem(ObjectSubclass<imp::RowItem>);
}

impl RowItem {
    pub(crate) fn new(kind: u32, index: u32, generation: u64) -> Self {
        glib::Object::builder()
            .property("kind", kind)
            .property("index", index)
            .property("generation", generation)
            .build()
    }
}
