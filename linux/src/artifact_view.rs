use gtk4::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::*;
use std::rc::Rc;
use webkit6::prelude::WebViewExt;

use crate::window::App;

const FILTER_ID: &str = "whelk-artifact-block-all";

pub fn present(app: &Rc<App>, parent: &adw::ApplicationWindow) {
    let window = adw::Window::builder()
        .transient_for(parent)
        .modal(true)
        .title("Artifacts")
        .default_width(720)
        .default_height(620)
        .build();

    let body = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
    body.add_css_class("whelk-content");
    body.set_margin_top(20);
    body.set_margin_bottom(20);
    body.set_margin_start(24);
    body.set_margin_end(24);

    let documents = crate::document_view::gallery(app, window.upcast_ref());
    let has_documents = documents.is_some();
    if let Some(documents) = documents {
        body.append(&documents);
    }
    let artifacts = app.artifacts();
    if artifacts.is_empty() {
        if !has_documents {
            body.append(&empty_state());
        }
    } else {
        let list = gtk4::ListBox::new();
        list.add_css_class("whelk-list");
        list.set_selection_mode(gtk4::SelectionMode::None);
        for artifact in &artifacts {
            let label = gtk4::Label::new(Some(&artifact.title));
            label.set_xalign(0.0);
            label.set_ellipsize(gtk4::pango::EllipsizeMode::End);
            let row = gtk4::Button::builder().child(&label).build();
            row.add_css_class("whelk-row");
            row.set_halign(gtk4::Align::Fill);
            let (app, html, title) = (app.clone(), artifact.html.clone(), artifact.title.clone());
            let parent = window.clone();
            row.connect_clicked(move |_| {
                parent.set_sensitive(false);
                present_one(&app, parent.upcast_ref(), &title, &html);
                parent.set_sensitive(true);
            });
            list.append(&row);
        }
        let scroll = gtk4::ScrolledWindow::new();
        scroll.set_child(Some(&list));
        scroll.set_vexpand(true);
        body.append(&scroll);
    }

    let close = gtk4::Button::with_label("Done");
    close.add_css_class("whelk-send");
    {
        let window = window.clone();
        close.connect_clicked(move |_| window.close());
    }
    body.append(&close);

    let content = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    content.append(&adw::HeaderBar::new());
    content.append(&body);
    window.set_content(Some(&content));
    window.present();
}

fn present_one(app: &Rc<App>, parent: &gtk4::Window, title: &str, html: &str) {
    let window = adw::Window::builder()
        .transient_for(parent)
        .modal(true)
        .title(title)
        .default_width(900)
        .default_height(700)
        .build();

    let body = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    body.append(&adw::HeaderBar::new());
    let placeholder = note("Preparing the isolation that keeps this preview off the network.");
    body.append(&placeholder);
    window.set_content(Some(&body));
    window.present();

    let html = html.to_string();
    let filled = body.clone();
    prepare_filter(app, move |filter| {
        filled.remove(&placeholder);
        match filter.and_then(|filter| isolated_view(&filter, &html)) {
            Ok(view) => {
                let notice = gtk4::Label::new(Some("This preview cannot reach the network."));
                notice.add_css_class("whelk-prose");
                notice.set_xalign(0.0);
                notice.set_margin_start(20);
                notice.set_margin_end(20);
                notice.set_margin_top(8);
                notice.set_margin_bottom(8);
                filled.append(&notice);

                view.set_vexpand(true);
                filled.append(&view);
            }
            Err(sentence) => {
                filled.append(&note(&sentence));
            }
        }
    });
}

type FilterReady = Box<dyn FnOnce(Result<webkit6::UserContentFilter, String>)>;

/// The content filter, compiled by WebKit and handed back on the main loop.
/// This used to spin `MainContext::iteration` on the main thread to block
/// on the save, which dispatched every other pending handler in the
/// meantime (RD-838). A callback and a two-second deadline replace the spin;
/// whichever fires first answers, once.
fn prepare_filter(
    app: &Rc<App>,
    on_ready: impl FnOnce(Result<webkit6::UserContentFilter, String>) + 'static,
) {
    let directory = app.filter_directory();
    let Some(path) = directory.to_str() else {
        on_ready(Err(unreadable_sentence("its path is not text")));
        return;
    };
    let store = webkit6::UserContentFilterStore::new(path);
    let rules = whelk_core::artifact::artifact_block_rules();
    let bytes = gtk4::glib::Bytes::from(rules.as_bytes());

    let once: Rc<std::cell::RefCell<Option<FilterReady>>> =
        Rc::new(std::cell::RefCell::new(Some(Box::new(on_ready))));
    let deadline = {
        let once = once.clone();
        gtk4::glib::timeout_add_local_once(std::time::Duration::from_secs(2), move || {
            if let Some(answer) = once.borrow_mut().take() {
                answer(Err(unreadable_sentence("WebKit did not answer in time")));
            }
        })
    };
    store.save(
        FILTER_ID,
        &bytes,
        gtk4::gio::Cancellable::NONE,
        move |result| {
            if let Some(answer) = once.borrow_mut().take() {
                deadline.remove();
                answer(result.map_err(|error| unreadable_sentence(error.message())));
            }
        },
    );
}

fn isolated_view(
    filter: &webkit6::UserContentFilter,
    html: &str,
) -> Result<webkit6::WebView, String> {
    let manager = webkit6::UserContentManager::new();
    manager.add_filter(filter);

    let session = webkit6::NetworkSession::new_ephemeral();
    session.set_itp_enabled(true);
    let view = webkit6::WebView::builder()
        .user_content_manager(&manager)
        .network_session(&session)
        .build();

    if let Some(settings) = WebViewExt::settings(&view) {
        settings.set_enable_javascript(true);
        settings.set_enable_write_console_messages_to_stdout(false);
        settings.set_enable_developer_extras(false);
    }

    view.load_html(html, None);
    Ok(view)
}

fn empty_state() -> gtk4::Box {
    let column = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
    column.set_valign(gtk4::Align::Center);
    column.set_vexpand(true);
    column.set_margin_start(20);
    column.set_margin_end(20);
    let icon = gtk4::Image::from_icon_name("view-grid-symbolic");
    icon.set_pixel_size(48);
    icon.set_halign(gtk4::Align::Center);
    column.append(&icon);
    let title = gtk4::Label::new(Some("No artifacts yet"));
    title.add_css_class("whelk-prose");
    title.set_halign(gtk4::Align::Center);
    column.append(&title);
    let description = gtk4::Label::new(Some(
        "When a reply contains an HTML block, it appears here and renders in a preview that never \
         reaches the network.",
    ));
    description.add_css_class("whelk-meta");
    description.set_wrap(true);
    description.set_justify(gtk4::Justification::Center);
    description.set_halign(gtk4::Align::Center);
    column.append(&description);
    column
}

fn note(text: &str) -> gtk4::Label {
    let label = gtk4::Label::new(Some(text));
    label.add_css_class("whelk-prose");
    label.set_xalign(0.0);
    label.set_wrap(true);
    label.set_margin_start(20);
    label.set_margin_end(20);
    label
}

fn unreadable_sentence(why: &str) -> String {
    format!(
        "This artifact was not rendered, because the isolation that keeps it off \
         the network could not be prepared ({why}). Nothing was loaded."
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_filter_is_the_shared_rule() {
        let rules = whelk_core::artifact::artifact_block_rules();
        assert!(rules.contains(r#""url-filter":".*""#), "{rules}");
        assert!(rules.contains(r#""type":"block""#), "{rules}");
    }

    #[test]
    fn the_failure_sentence_does_not_offer_to_render() {
        let sentence = super::unreadable_sentence("the directory is read-only");
        assert!(sentence.contains("was not rendered"), "{sentence}");
        assert!(sentence.contains("read-only"), "{sentence}");
        assert!(sentence.contains("Nothing was loaded"), "{sentence}");
    }
}
