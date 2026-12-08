use std::rc::Rc;

use gtk4::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::*;

use whelk_record::archive::{
    import_sentence, stamped_name, EXPORT, EXPORT_DONE, EXPORT_LOST, EXPORT_TITLE, EXPORT_WARNING,
    FOOTER, IMPORT, IMPORT_FAILED, IMPORT_MESSAGE, IMPORT_TITLE, PASSPHRASE, PASSPHRASE_AGAIN,
    PASSPHRASE_MISMATCH, PASSPHRASE_REQUIRED, UNREADABLE,
};

pub use whelk_record::archive::{plaintext, write, ArchiveFailure, ImportCount, HEADING};

pub fn section(app: &Rc<crate::window::App>) -> gtk4::Box {
    let body = gtk4::Box::new(gtk4::Orientation::Vertical, 8);

    let note = gtk4::Label::new(Some(FOOTER));
    note.set_wrap(true);
    note.set_xalign(0.0);
    note.add_css_class("whelk-prose");
    body.append(&note);

    let result = gtk4::Label::new(None);
    result.set_wrap(true);
    result.set_xalign(0.0);
    result.set_visible(false);

    let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let export_button = gtk4::Button::with_label(EXPORT);
    let import_button = gtk4::Button::with_label(IMPORT);
    row.append(&export_button);
    row.append(&import_button);
    body.append(&row);
    body.append(&result);

    {
        let (app, result, ex, im) = (
            app.clone(),
            result.clone(),
            export_button.clone(),
            import_button.clone(),
        );
        export_button.connect_clicked(move |button| {
            let Some(window) = button.root().and_downcast::<gtk4::Window>() else {
                return;
            };
            let (app, ex, im) = (app.clone(), ex.clone(), im.clone());
            let (result, said) = (result.clone(), result.clone());
            let parent = window.clone();
            ask_passphrase(&window, Ask::Export, &said, move |passphrase| {
                let (app, result, ex, im) = (app.clone(), result.clone(), ex.clone(), im.clone());
                let chooser = gtk4::FileDialog::builder()
                    .title(EXPORT)
                    .modal(true)
                    .initial_name(stamped_name(&app.today_stamp()))
                    .build();
                chooser.save(Some(&parent), gtk4::gio::Cancellable::NONE, move |answer| {
                    let Ok(file) = answer else {
                        return;
                    };
                    let Some(path) = file.path() else {
                        return;
                    };
                    ex.set_sensitive(false);
                    im.set_sensitive(false);
                    say(&result, whelk_record::archive::EXPORT_WORKING, false);
                    seal_off_the_loop(&app, &passphrase, &path, &result, &ex, &im);
                });
            });
        });
    }

    {
        let (app, result, ex, im) = (
            app.clone(),
            result.clone(),
            export_button.clone(),
            import_button.clone(),
        );
        import_button.connect_clicked(move |button| {
            let Some(window) = button.root().and_downcast::<gtk4::Window>() else {
                return;
            };
            let archives_only = gtk4::FileFilter::new();
            archives_only.set_name(Some("Whelk archives"));
            archives_only.add_pattern("*.whelkarchive");
            let filters = gtk4::gio::ListStore::new::<gtk4::FileFilter>();
            filters.append(&archives_only);
            let chooser = gtk4::FileDialog::builder()
                .title(IMPORT)
                .modal(true)
                .filters(&filters)
                .default_filter(&archives_only)
                .build();
            let (app, result, parent, ex, im) = (
                app.clone(),
                result.clone(),
                window.clone(),
                ex.clone(),
                im.clone(),
            );
            chooser.open(Some(&window), gtk4::gio::Cancellable::NONE, move |answer| {
                let Ok(file) = answer else {
                    return;
                };
                let Some(path) = file.path() else {
                    return;
                };
                let (app, ex, im) = (app.clone(), ex.clone(), im.clone());
                let (result, said) = (result.clone(), result.clone());
                ask_passphrase(&parent, Ask::Import, &said, move |passphrase| {
                    let sealed = match std::fs::read(&path) {
                        Ok(bytes) => bytes,
                        Err(_) => {
                            say(&result, UNREADABLE, true);
                            return;
                        }
                    };
                    ex.set_sensitive(false);
                    im.set_sensitive(false);
                    say(&result, whelk_record::archive::IMPORT_WORKING, false);
                    open_off_the_loop(&app, sealed, &passphrase, &result, &ex, &im);
                });
            });
        });
    }

    body
}

fn seal_off_the_loop(
    app: &Rc<crate::window::App>,
    passphrase: &str,
    path: &std::path::Path,
    result: &gtk4::Label,
    export_button: &gtk4::Button,
    import_button: &gtk4::Button,
) {
    let plaintext = match app.archive_bytes() {
        Ok(bytes) => bytes,
        Err(failure) => {
            done(
                result,
                &failure.to_string(),
                true,
                export_button,
                import_button,
            );
            return;
        }
    };
    let (passphrase, path) = (passphrase.to_string(), path.to_path_buf());
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let sealed = crate::seal::seal(&plaintext, &passphrase);
        let _ = sender.send(sealed.and_then(|bytes| {
            std::fs::write(&path, &bytes)
                .map_err(|_| crate::seal::SealFailure::WrongPassphraseOrDamaged)
        }));
    });
    let (result, ex, im) = (result.clone(), export_button.clone(), import_button.clone());
    gtk4::glib::timeout_add_local(std::time::Duration::from_millis(80), move || {
        match receiver.try_recv() {
            Ok(Ok(())) => done(&result, EXPORT_DONE, false, &ex, &im),
            Ok(Err(failure)) => done(&result, &failure.to_string(), true, &ex, &im),
            Err(std::sync::mpsc::TryRecvError::Empty) => return gtk4::glib::ControlFlow::Continue,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                done(&result, EXPORT_LOST, true, &ex, &im)
            }
        }
        gtk4::glib::ControlFlow::Break
    });
}

fn open_off_the_loop(
    app: &Rc<crate::window::App>,
    sealed: Vec<u8>,
    passphrase: &str,
    result: &gtk4::Label,
    export_button: &gtk4::Button,
    import_button: &gtk4::Button,
) {
    let passphrase = passphrase.to_string();
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = sender.send(crate::seal::open(&sealed, &passphrase));
    });
    let (app, result, ex, im) = (
        app.clone(),
        result.clone(),
        export_button.clone(),
        import_button.clone(),
    );
    gtk4::glib::timeout_add_local(std::time::Duration::from_millis(80), move || {
        let opened = match receiver.try_recv() {
            Ok(opened) => opened,
            Err(std::sync::mpsc::TryRecvError::Empty) => return gtk4::glib::ControlFlow::Continue,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                done(&result, IMPORT_FAILED, true, &ex, &im);
                return gtk4::glib::ControlFlow::Break;
            }
        };
        match opened
            .map_err(ArchiveFailure::Seal)
            .and_then(|plaintext| app.write_archive(&plaintext))
        {
            Ok(count) => {
                done(&result, &import_sentence(&count), false, &ex, &im);
                if let Some(window) = result.root().and_downcast::<gtk4::Window>() {
                    let _ = window.activate_action("whelk.conversations-changed", None);
                    let _ = window.activate_action("whelk.roster-changed", None);
                }
            }
            Err(failure) => done(&result, &failure.to_string(), true, &ex, &im),
        }
        gtk4::glib::ControlFlow::Break
    });
}

fn done(
    label: &gtk4::Label,
    text: &str,
    failure: bool,
    export_button: &gtk4::Button,
    import_button: &gtk4::Button,
) {
    say(label, text, failure);
    export_button.set_sensitive(true);
    import_button.set_sensitive(true);
}

fn say(label: &gtk4::Label, text: &str, failure: bool) {
    label.set_text(text);
    label.remove_css_class("whelk-failure");
    label.remove_css_class("whelk-meta");
    label.add_css_class(if failure {
        "whelk-failure"
    } else {
        "whelk-meta"
    });
    label.set_visible(true);
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Ask {
    Export,
    Import,
}

fn ask_passphrase(
    parent: &gtk4::Window,
    ask: Ask,
    result: &gtk4::Label,
    then: impl Fn(String) + 'static,
) {
    let exporting = ask == Ask::Export;
    let dialog = adw::MessageDialog::new(
        Some(parent),
        Some(if exporting {
            EXPORT_TITLE
        } else {
            IMPORT_TITLE
        }),
        Some(if exporting {
            EXPORT_WARNING
        } else {
            IMPORT_MESSAGE
        }),
    );
    let fields = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
    let first = gtk4::PasswordEntry::new();
    first.set_show_peek_icon(true);
    first.set_placeholder_text(Some(PASSPHRASE));
    fields.append(&first);
    let again = gtk4::PasswordEntry::new();
    if exporting {
        again.set_show_peek_icon(true);
        again.set_placeholder_text(Some(PASSPHRASE_AGAIN));
        fields.append(&again);
    }
    dialog.set_extra_child(Some(&fields));
    dialog.add_response("cancel", "Cancel");
    dialog.add_response("go", if exporting { "Export" } else { "Import" });
    dialog.set_default_response(Some("go"));
    dialog.set_close_response("cancel");

    let result = result.clone();
    dialog.connect_response(None, move |_, response| {
        if response != "go" {
            return;
        }
        let passphrase = first.text().to_string();
        if passphrase.is_empty() {
            say(&result, PASSPHRASE_REQUIRED, true);
            return;
        }
        if exporting && passphrase != again.text() {
            say(&result, PASSPHRASE_MISMATCH, true);
            return;
        }
        then(passphrase);
    });
    dialog.present();
}
