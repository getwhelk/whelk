use std::cell::RefCell;
use std::rc::Rc;

use gtk4::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::*;

use crate::store::Preset;
use crate::window::App;

type Redraw = Rc<dyn Fn()>;

pub fn section(app: &Rc<App>) -> gtk4::Box {
    let outer = gtk4::Box::new(gtk4::Orientation::Vertical, 12);

    let failure = gtk4::Label::new(None);
    failure.add_css_class("whelk-failure");
    failure.set_wrap(true);
    failure.set_xalign(0.0);

    let list = gtk4::Box::new(gtk4::Orientation::Vertical, 12);

    let self_reference: Rc<RefCell<Option<Redraw>>> = Rc::new(RefCell::new(None));
    let redraw: Redraw = {
        let (app, list, failure) = (app.clone(), list.clone(), failure.clone());
        let self_reference = Rc::downgrade(&self_reference);
        Rc::new(move || {
            let again = self_reference
                .upgrade()
                .and_then(|cell| cell.borrow().clone());
            while let Some(child) = list.first_child() {
                list.remove(&child);
            }
            failure.set_text("");
            match app.presets() {
                Err(error) => failure.set_text(&error.to_string()),
                Ok(presets) if presets.is_empty() => list.append(&note("No presets yet.")),
                Ok(presets) => {
                    for preset in presets {
                        let Some(again) = again.clone() else {
                            debug_assert!(false, "the presets list drew with no way to redraw");
                            continue;
                        };
                        list.append(&preset_row(&app, &preset, &again, &failure));
                    }
                }
            }
        })
    };
    *self_reference.borrow_mut() = Some(redraw.clone());
    redraw();

    let name_entry = gtk4::Entry::new();
    name_entry.set_placeholder_text(Some("Name, for example Reviewer"));
    let prompt_entry = gtk4::Entry::new();
    prompt_entry.set_placeholder_text(Some("System prompt"));
    let add = gtk4::Button::with_label("Add preset");
    add.add_css_class("whelk-send");
    let import = gtk4::Button::with_label("Import a preset file");

    {
        let (app, name_entry, prompt_entry, redraw, failure) = (
            app.clone(),
            name_entry.clone(),
            prompt_entry.clone(),
            redraw.clone(),
            failure.clone(),
        );
        add.connect_clicked(move |_| {
            let name = name_entry.text().trim().to_string();
            if name.is_empty() {
                return;
            }
            let now = crate::window::now_ms_public();
            let preset = Preset {
                id: format!("preset-{now}"),
                name,
                system_prompt: prompt_entry.text().to_string(),
                server_id: None,
                model_id: None,
                connector_ids: Vec::new(),
                author: None,
                created_at: now,
                origin: Some(whelk_core::preset::preset_origin_wire(
                    whelk_core::preset::PresetOrigin::HandMade,
                )),
                fingerprint: None,
                signed_by: None,
                signature: None,
                exported_at: None,
            };
            if let Err(error) = app.save_preset(&preset) {
                failure.set_text(&error.to_string());
                return;
            }
            name_entry.set_text("");
            prompt_entry.set_text("");
            redraw();
        });
    }

    {
        let (app, redraw, failure) = (app.clone(), redraw.clone(), failure.clone());
        import.connect_clicked(move |button| {
            let Some(window) = button.root().and_downcast::<gtk4::Window>() else {
                return;
            };
            let presets_only = gtk4::FileFilter::new();
            presets_only.set_name(Some("Whelk presets"));
            presets_only.add_pattern("*.whelkpreset");
            presets_only.add_mime_type("application/json");
            let filters = gtk4::gio::ListStore::new::<gtk4::FileFilter>();
            filters.append(&presets_only);
            let chooser = gtk4::FileDialog::builder()
                .title("Import a preset")
                .modal(true)
                .filters(&filters)
                .default_filter(&presets_only)
                .build();
            let (app, redraw, failure) = (app.clone(), redraw.clone(), failure.clone());
            chooser.open(Some(&window), gtk4::gio::Cancellable::NONE, move |answer| {
                let Ok(file) = answer else {
                    return;
                };
                let Some(path) = file.path() else {
                    return;
                };
                let Ok(text) = std::fs::read_to_string(&path) else {
                    failure.set_text(
                        "That file could not be read. A preset is a text file Whelk wrote.",
                    );
                    return;
                };
                match app.import_preset(&text, whelk_core::preset::PresetOrigin::Url) {
                    Ok(()) => {
                        failure.set_text("");
                        redraw();
                    }
                    Err(crate::window::PresetImportFailure::Format(
                        whelk_core::preset::PresetProblem::UnsupportedVersion { version },
                    )) => {
                        failure.set_text(&format!(
                            "That preset was written by a newer version of Whelk (format \
                             {version}). Update Whelk to read it."
                        ));
                    }
                    Err(crate::window::PresetImportFailure::Format(
                        whelk_core::preset::PresetProblem::Malformed,
                    )) => {
                        failure.set_text("That file is not a Whelk preset.");
                    }
                    Err(crate::window::PresetImportFailure::Store(error)) => {
                        failure.set_text(&format!("That preset could not be saved: {error}"));
                    }
                }
            });
        });
    }

    let form = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    name_entry.set_hexpand(true);
    prompt_entry.set_hexpand(true);
    form.append(&name_entry);
    form.append(&prompt_entry);
    form.append(&add);
    form.append(&import);

    outer.append(&list);
    outer.append(&group_label("New preset"));
    outer.append(&form);
    outer.append(&failure);
    outer
}

fn preset_row(app: &Rc<App>, preset: &Preset, redraw: &Redraw, failure: &gtk4::Label) -> gtk4::Box {
    let row = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
    row.add_css_class("whelk-row");

    let name = gtk4::Label::new(Some(&preset.name));
    name.add_css_class("whelk-prose");
    name.set_xalign(0.0);
    row.append(&name);

    if let Some(author) = &preset.author {
        let by = gtk4::Label::new(Some(&format!("by {author}")));
        by.add_css_class("whelk-meta");
        by.set_xalign(0.0);
        row.append(&by);
    }

    let (sentence, is_failure) = provenance(preset);
    let note = gtk4::Label::new(Some(&sentence));
    note.add_css_class(if is_failure {
        "whelk-failure"
    } else {
        "whelk-meta"
    });
    note.set_wrap(true);
    note.set_xalign(0.0);
    row.append(&note);

    if let Some(fingerprint) = &preset.fingerprint {
        let value = gtk4::Label::new(Some(&short_fingerprint(fingerprint)));
        value.add_css_class("whelk-mono");
        value.set_xalign(0.0);
        row.append(&value);
    }

    let start = gtk4::Button::with_label("Start a chat");
    {
        let (app, preset) = (app.clone(), preset.clone());
        start.connect_clicked(move |button| match app.start_from_preset(&preset) {
            Ok(id) => {
                app.open_conversation(&id, false);
                if let Some(window) = button.root().and_downcast::<gtk4::Window>() {
                    window.close();
                }
            }
            Err(_) => button.set_label("Could not start one"),
        });
    }

    let actions = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    actions.append(&start);

    let edit = gtk4::Button::with_label("Edit");
    {
        let (app, preset, redraw) = (app.clone(), preset.clone(), redraw.clone());
        edit.connect_clicked(move |button| {
            let redraw = redraw.clone();
            let Some(window) = button.root().and_downcast::<gtk4::Window>() else {
                return;
            };
            present_edit(&app, &window, &preset, redraw.clone());
        });
    }
    actions.append(&edit);

    let delete = gtk4::Button::with_label("Delete");
    {
        let (app, preset, redraw, failure) =
            (app.clone(), preset.clone(), redraw.clone(), failure.clone());
        delete.connect_clicked(move |button| {
            let Some(window) = button.root().and_downcast::<gtk4::Window>() else {
                return;
            };
            let ask = adw::MessageDialog::new(
                Some(&window),
                Some("Delete this preset?"),
                Some(&format!(
                    "{} will be removed. Chats already started from it keep their own copy of \
                     its prompt.",
                    preset.name
                )),
            );
            ask.add_response("cancel", "Cancel");
            ask.add_response("delete", "Delete it");
            ask.set_response_appearance("delete", adw::ResponseAppearance::Destructive);
            ask.set_default_response(Some("cancel"));
            ask.set_close_response("cancel");
            let (app, preset, redraw, failure) =
                (app.clone(), preset.clone(), redraw.clone(), failure.clone());
            ask.connect_response(None, move |_, response| {
                if response != "delete" {
                    return;
                }
                match app.forget_preset(&preset.id) {
                    Ok(()) => redraw(),
                    Err(error) => {
                        failure.set_text(&format!("That preset was not deleted: {error}"))
                    }
                }
            });
            ask.present();
        });
    }
    actions.append(&delete);

    let share = gtk4::Button::with_label("Export");
    {
        let (app, preset, redraw, failure) =
            (app.clone(), preset.clone(), redraw.clone(), failure.clone());
        share.connect_clicked(move |button| {
            let Some(window) = button.root().and_downcast::<gtk4::Window>() else {
                return;
            };
            let text = match app.export_preset(&preset) {
                Ok(text) => text,
                Err(error) => {
                    failure.set_text(&format!("That preset could not be exported: {error}"));
                    return;
                }
            };
            let chooser = gtk4::FileDialog::builder()
                .title("Export a preset")
                .modal(true)
                .initial_name(format!("{}.whelkpreset", preset.name))
                .build();
            let (redraw, failure) = (redraw.clone(), failure.clone());
            chooser.save(Some(&window), gtk4::gio::Cancellable::NONE, move |answer| {
                let Ok(file) = answer else {
                    return;
                };
                let Some(path) = file.path() else {
                    return;
                };
                match std::fs::write(&path, text.as_bytes()) {
                    Ok(()) => {
                        failure.set_text("");
                        redraw();
                    }
                    Err(_) => failure.set_text(
                        "That preset could not be written there. Try somewhere you can write to.",
                    ),
                }
            });
        });
    }
    actions.append(&share);
    row.append(&actions);
    row
}

fn present_edit(app: &Rc<App>, parent: &gtk4::Window, preset: &Preset, redraw: Rc<dyn Fn()>) {
    let dialog = adw::Window::builder()
        .transient_for(parent)
        .modal(true)
        .title("Edit preset")
        .default_width(520)
        .build();

    let body = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
    body.add_css_class("whelk-content");
    body.set_margin_top(20);
    body.set_margin_bottom(20);
    body.set_margin_start(24);
    body.set_margin_end(24);

    let name_entry = gtk4::Entry::new();
    name_entry.set_text(&preset.name);
    body.append(&group_label("Name"));
    body.append(&name_entry);

    let prompt_view = gtk4::TextView::new();
    prompt_view.set_wrap_mode(gtk4::WrapMode::Word);
    prompt_view.add_css_class("whelk-field");
    prompt_view.set_size_request(-1, 96);
    prompt_view.buffer().set_text(&preset.system_prompt);
    body.append(&group_label("System prompt"));
    body.append(&prompt_view);

    let model_entry = gtk4::Entry::new();
    model_entry.set_text(preset.model_id.as_deref().unwrap_or_default());
    model_entry.set_placeholder_text(Some("A model id, as the picker shows it"));
    body.append(&group_label("Model"));
    body.append(&model_entry);
    body.append(&note(
        "Advisory. A preset names a model rather than a server, because the server it was \
         written on does not exist here.",
    ));

    let connectors_entry = gtk4::Entry::new();
    connectors_entry.set_text(&preset.connector_ids.join(", "));
    connectors_entry.set_placeholder_text(Some("repo, fetch"));
    body.append(&group_label("Connectors"));
    body.append(&connectors_entry);
    body.append(&note(
        "Connector ids the server knows, separated by commas.",
    ));

    let failure = gtk4::Label::new(None);
    failure.add_css_class("whelk-failure");
    failure.set_wrap(true);
    failure.set_xalign(0.0);
    body.append(&failure);

    let save = gtk4::Button::with_label("Save");
    save.add_css_class("whelk-send");
    {
        let (app, preset, redraw) = (app.clone(), preset.clone(), redraw.clone());
        let (name_entry, prompt_view, model_entry, connectors_entry, failure, dialog) = (
            name_entry.clone(),
            prompt_view.clone(),
            model_entry.clone(),
            connectors_entry.clone(),
            failure.clone(),
            dialog.clone(),
        );
        save.connect_clicked(move |_| {
            let name = name_entry.text().trim().to_string();
            if name.is_empty() {
                failure.set_text("A preset needs a name.");
                return;
            }
            let buffer = prompt_view.buffer();
            let prompt = buffer
                .text(&buffer.start_iter(), &buffer.end_iter(), false)
                .to_string();
            let model = model_entry.text().trim().to_string();
            let edited = Preset {
                name,
                system_prompt: prompt,
                model_id: Some(model).filter(|model| !model.is_empty()),
                connector_ids: connectors_entry
                    .text()
                    .split(',')
                    .map(|id| id.trim().to_string())
                    .filter(|id| !id.is_empty())
                    .collect(),
                ..preset.clone()
            };
            match app.save_preset(&edited) {
                Ok(()) => {
                    redraw();
                    dialog.close();
                }
                Err(error) => failure.set_text(&error.to_string()),
            }
        });
    }
    body.append(&save);

    dialog.set_content(Some(&body));
    dialog.present();
}

fn provenance(preset: &Preset) -> (String, bool) {
    let shared = whelk_core::preset::SharedPreset {
        version: 1,
        name: preset.name.clone(),
        system_prompt: preset.system_prompt.clone(),
        model_id: preset.model_id.clone(),
        connector_ids: preset.connector_ids.clone(),
        author: preset.author.clone(),
        origin: preset.origin.clone(),
        fingerprint: preset.fingerprint.clone(),
        signed_by: preset.signed_by.clone(),
        signature: preset.signature.clone(),
        exported_at: preset.exported_at.unwrap_or(0),
    };
    let status = whelk_core::preset::check_preset_provenance(
        shared,
        Vec::new(),
        std::sync::Arc::new(NoVerifier),
    );
    match status {
        whelk_core::preset::ProvenanceStatus::Unrecorded => (
            "No fingerprint was recorded, so nothing here can say whether this was edited."
                .to_string(),
            false,
        ),
        whelk_core::preset::ProvenanceStatus::Altered => (
            "This does not match its fingerprint. It was edited after it was written, or damaged \
             on the way here."
                .to_string(),
            true,
        ),
        whelk_core::preset::ProvenanceStatus::Intact => (
            if preset.origin.as_deref()
                == Some(&whelk_core::preset::preset_origin_wire(
                    whelk_core::preset::PresetOrigin::HandMade,
                ))
            {
                "Written on this device.".to_string()
            } else {
                "Matches its fingerprint, so an edited copy can be told from the original."
                    .to_string()
            },
            false,
        ),
        whelk_core::preset::ProvenanceStatus::Signed { by } => (
            format!("Signed by {by}, and it matches its fingerprint."),
            false,
        ),
        whelk_core::preset::ProvenanceStatus::SignatureRejected => (
            "Its signature could not be read, so nothing here vouches for who wrote it."
                .to_string(),
            true,
        ),
    }
}

struct NoVerifier;

impl whelk_core::signature::SignatureVerifier for NoVerifier {
    fn verify(&self, _message: Vec<u8>, _signature: Vec<u8>, _public_key: Vec<u8>) -> bool {
        false
    }
}

fn short_fingerprint(fingerprint: &str) -> String {
    let chars: Vec<char> = fingerprint.chars().collect();
    if chars.len() <= 16 {
        return fingerprint.to_string();
    }
    let head: String = chars[..8].iter().collect();
    let tail: String = chars[chars.len() - 8..].iter().collect();
    format!("{head}…{tail}")
}

fn group_label(text: &str) -> gtk4::Label {
    let label = gtk4::Label::new(Some(&text.to_uppercase()));
    label.add_css_class("whelk-label");
    label.set_xalign(0.0);
    label.set_margin_top(8);
    label
}

fn note(text: &str) -> gtk4::Label {
    let label = gtk4::Label::new(Some(text));
    label.add_css_class("whelk-meta");
    label.set_xalign(0.0);
    label.set_wrap(true);
    label
}

#[cfg(test)]
mod tests {
    use super::*;

    fn intact(origin: whelk_core::preset::PresetOrigin) -> Preset {
        let shared = whelk_core::preset::SharedPreset {
            version: 1,
            name: "Reviewer".to_string(),
            system_prompt: "Be exact.".to_string(),
            model_id: None,
            connector_ids: Vec::new(),
            author: None,
            origin: Some(whelk_core::preset::preset_origin_wire(origin)),
            fingerprint: None,
            signed_by: None,
            signature: None,
            exported_at: 0,
        };
        let fingerprint = whelk_core::preset::preset_fingerprint(&shared);
        Preset {
            id: "p1".to_string(),
            name: shared.name.clone(),
            system_prompt: shared.system_prompt.clone(),
            server_id: None,
            model_id: None,
            connector_ids: Vec::new(),
            author: None,
            created_at: 1,
            origin: shared.origin.clone(),
            fingerprint: Some(fingerprint),
            signed_by: None,
            signature: None,
            exported_at: Some(0),
        }
    }

    #[test]
    fn an_edited_preset_is_reported_as_altered() {
        let mut preset = intact(whelk_core::preset::PresetOrigin::Url);
        preset.system_prompt = "Be sloppy.".to_string();
        let (sentence, is_failure) = provenance(&preset);
        assert!(
            sentence.contains("does not match its fingerprint"),
            "{sentence}"
        );
        assert!(is_failure, "an altered preset must read as a failure");
    }

    #[test]
    fn an_unreadable_signature_is_reported_as_rejected() {
        let mut preset = intact(whelk_core::preset::PresetOrigin::Url);
        preset.signed_by = Some("team".to_string());
        preset.signature = Some("not base64url!!".to_string());
        let (sentence, is_failure) = provenance(&preset);
        assert!(sentence.contains("could not be read"), "{sentence}");
        assert!(is_failure);
    }

    #[test]
    fn an_intact_preset_reads_as_intact() {
        let (sentence, is_failure) = provenance(&intact(whelk_core::preset::PresetOrigin::Url));
        assert!(sentence.contains("Matches its fingerprint"), "{sentence}");
        assert!(!is_failure);

        let (hand, _) = provenance(&intact(whelk_core::preset::PresetOrigin::HandMade));
        assert_eq!(hand, "Written on this device.");
    }

    #[test]
    fn a_missing_fingerprint_claims_nothing() {
        let mut preset = intact(whelk_core::preset::PresetOrigin::Url);
        preset.fingerprint = None;
        let (sentence, is_failure) = provenance(&preset);
        assert!(sentence.contains("No fingerprint"), "{sentence}");
        assert!(!is_failure, "unrecorded is not a failure, it is silence");
    }

    #[test]
    fn a_fingerprint_is_shortened_at_both_ends() {
        let full = "0123456789abcdef".repeat(4);
        let short = short_fingerprint(&full);
        assert!(short.starts_with("01234567"), "{short}");
        assert!(short.ends_with("89abcdef"), "{short}");
        assert!(short.contains('…'), "{short}");
        assert_eq!(short_fingerprint("abcd"), "abcd");
    }
}
