use std::cell::RefCell;
use std::rc::Rc;

use gtk4::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::*;

use crate::store::Project;

type Redraw = Rc<dyn Fn()>;
type OpenFn = Rc<dyn Fn(&str, bool)>;
use crate::window::App;

pub fn present(app: &Rc<App>, parent: &adw::ApplicationWindow, open: &OpenFn) {
    let window = adw::Window::builder()
        .transient_for(parent)
        .modal(true)
        .title("Projects")
        .default_width(620)
        .default_height(600)
        .build();

    let body = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
    body.add_css_class("whelk-content");
    body.set_margin_top(20);
    body.set_margin_bottom(20);
    body.set_margin_start(24);
    body.set_margin_end(24);

    let failure = gtk4::Label::new(None);
    failure.add_css_class("whelk-failure");
    failure.set_wrap(true);
    failure.set_xalign(0.0);

    let project_name = gtk4::Entry::new();
    project_name.set_placeholder_text(Some("Project name, for example Whelk"));
    let add_project = gtk4::Button::with_label("Add project");

    let self_reference: Rc<RefCell<Option<Redraw>>> = Rc::new(RefCell::new(None));
    let redraw: Redraw = {
        let (app, body, failure, open) = (app.clone(), body.clone(), failure.clone(), open.clone());
        let self_reference = Rc::downgrade(&self_reference);
        Rc::new(move || {
            let again = self_reference
                .upgrade()
                .and_then(|cell| cell.borrow().clone());
            while let Some(child) = body.first_child() {
                body.remove(&child);
            }
            failure.set_text("");

            match app.projects() {
                Err(error) => failure.set_text(&error.to_string()),
                Ok(projects) if projects.is_empty() => match again.clone() {
                    Some(again) => body.append(&empty_projects(&app, &again, &failure)),
                    None => {
                        debug_assert!(false, "the projects empty state drew with no way to redraw");
                        body.append(&note("No projects yet."));
                    }
                },
                Ok(projects) => {
                    for project in projects {
                        let Some(again) = again.clone() else {
                            debug_assert!(false, "the projects list drew with no way to redraw");
                            continue;
                        };
                        body.append(&project_row(&app, &project, &again, &failure, &open));
                    }
                }
            }
        })
    };
    *self_reference.borrow_mut() = Some(redraw.clone());
    redraw();

    {
        let (app, redraw, failure, project_name) = (
            app.clone(),
            redraw.clone(),
            failure.clone(),
            project_name.clone(),
        );
        add_project.connect_clicked(move |_| {
            let name = project_name.text().trim().to_string();
            if name.is_empty() {
                return;
            }
            let now = crate::window::now_ms_public();
            let project = Project {
                id: crate::window::mint_id("project"),
                name,
                system_prompt: String::new(),
                created_at: now,
                workspace: None,
            };
            match app.save_project(&project) {
                Ok(()) => {
                    project_name.set_text("");
                    failure.set_text("");
                    redraw();
                }
                Err(error) => failure.set_text(&error.to_string()),
            }
        });
    }

    let scroll = gtk4::ScrolledWindow::new();
    scroll.set_child(Some(&body));
    scroll.set_vexpand(true);

    let project_form = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    project_name.set_hexpand(true);
    project_form.append(&project_name);
    project_form.append(&add_project);

    let forms = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
    forms.append(&group_label("New project"));
    forms.append(&project_form);
    forms.set_margin_start(24);
    forms.set_margin_end(24);

    let content = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
    content.append(&scroll);
    content.append(&forms);
    content.append(&failure);

    let layout = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    layout.append(&adw::HeaderBar::new());
    layout.append(&content);
    window.set_content(Some(&layout));
    window.present();
}

fn empty_projects(app: &Rc<App>, redraw: &Redraw, failure: &gtk4::Label) -> gtk4::Box {
    let column = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
    column.append(&note(
        "No projects yet. A project pins a standing prompt and reference files that every \
         conversation in it shares.",
    ));
    let create = gtk4::Button::with_label("Create a project");
    create.set_halign(gtk4::Align::Start);
    {
        let (app, redraw, failure) = (app.clone(), redraw.clone(), failure.clone());
        create.connect_clicked(move |button| {
            let Some(window) = button.root().and_downcast::<gtk4::Window>() else {
                return;
            };
            let project = Project {
                id: crate::window::mint_id("project"),
                name: "New project".to_string(),
                system_prompt: String::new(),
                created_at: crate::window::now_ms_public(),
                workspace: None,
            };
            if let Err(error) = app.save_project(&project) {
                failure.set_text(&error.to_string());
                return;
            }
            failure.set_text("");
            redraw();
            present_project(&app, &window, &project, redraw.clone());
        });
    }
    column.append(&create);
    column
}

fn project_row(
    app: &Rc<App>,
    project: &Project,
    redraw: &Redraw,
    failure: &gtk4::Label,
    open: &OpenFn,
) -> gtk4::Box {
    let row = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
    row.add_css_class("whelk-row");
    let name = gtk4::Label::new(Some(&project.name));
    name.add_css_class("whelk-prose");
    name.set_xalign(0.0);
    row.append(&name);
    if !project.system_prompt.trim().is_empty() {
        let prompt = gtk4::Label::new(Some(&project.system_prompt));
        prompt.add_css_class("whelk-meta");
        prompt.set_wrap(true);
        prompt.set_xalign(0.0);
        prompt.set_lines(2);
        prompt.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        row.append(&prompt);
    }

    match app.project_files(&project.id) {
        Ok(files) => {
            let pinned = gtk4::Label::new(Some(&match files.len() {
                0 => "No files pinned.".to_string(),
                1 => "1 file pinned, and every chat here sees it.".to_string(),
                many => format!("{many} files pinned, and every chat here sees them."),
            }));
            pinned.add_css_class("whelk-meta");
            pinned.set_xalign(0.0);
            row.append(&pinned);
        }
        Err(error) => failure.set_text(&format!("This project's files could not be read: {error}")),
    }

    let actions = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);

    let start = gtk4::Button::with_label("Start a chat");
    {
        let (app, project, open) = (app.clone(), project.clone(), open.clone());
        start.connect_clicked(move |button| match app.start_in_project(&project) {
            Ok(id) => {
                open(&id, true);
                if let Some(window) = button.root().and_downcast::<gtk4::Window>() {
                    window.close();
                }
            }
            Err(_) => button.set_label("Could not start one"),
        });
    }
    actions.append(&start);

    let board = gtk4::Button::with_label("Board");
    {
        let (app, project) = (app.clone(), project.clone());
        board.connect_clicked(move |button| {
            let parent = button.root().and_downcast::<gtk4::Window>();
            crate::board_view::present(&app, parent.as_ref(), &project.id, &project.name);
        });
    }
    actions.append(&board);

    let edit = gtk4::Button::with_label("Edit");
    {
        let (app, project, redraw) = (app.clone(), project.clone(), redraw.clone());
        edit.connect_clicked(move |button| {
            let redraw = redraw.clone();
            let Some(window) = button.root().and_downcast::<gtk4::Window>() else {
                return;
            };
            present_project(&app, &window, &project, redraw);
        });
    }
    actions.append(&edit);

    let delete = gtk4::Button::with_label("Delete");
    {
        let (app, project, redraw, failure) = (
            app.clone(),
            project.clone(),
            redraw.clone(),
            failure.clone(),
        );
        delete.connect_clicked(move |button| {
            let Some(window) = button.root().and_downcast::<gtk4::Window>() else {
                return;
            };
            let ask = adw::MessageDialog::new(
                Some(&window),
                Some("Delete this project?"),
                Some(&format!(
                    "{} and its pinned files will be removed. The conversations in it are kept, \
                     and stop sharing its prompt.",
                    project.name
                )),
            );
            ask.add_response("cancel", "Cancel");
            ask.add_response("delete", "Delete it");
            ask.set_response_appearance("delete", adw::ResponseAppearance::Destructive);
            ask.set_default_response(Some("cancel"));
            ask.set_close_response("cancel");
            let (app, project, redraw, failure) = (
                app.clone(),
                project.clone(),
                redraw.clone(),
                failure.clone(),
            );
            ask.connect_response(None, move |_, response| {
                if response != "delete" {
                    return;
                }
                match app.forget_project(&project.id) {
                    Ok(()) => redraw(),
                    Err(error) => {
                        failure.set_text(&format!("That project was not deleted: {error}"))
                    }
                }
            });
            ask.present();
        });
    }
    actions.append(&delete);
    row.append(&actions);
    row
}

fn present_project(app: &Rc<App>, parent: &gtk4::Window, project: &Project, redraw: Redraw) {
    let dialog = adw::Window::builder()
        .transient_for(parent)
        .modal(true)
        .title("Edit project")
        .default_width(560)
        .default_height(620)
        .build();

    let body = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
    body.add_css_class("whelk-content");
    body.set_margin_top(20);
    body.set_margin_bottom(20);
    body.set_margin_start(24);
    body.set_margin_end(24);

    let name_entry = gtk4::Entry::new();
    name_entry.set_text(&project.name);
    body.append(&group_label("Name"));
    body.append(&name_entry);

    let prompt_view = gtk4::TextView::new();
    prompt_view.set_wrap_mode(gtk4::WrapMode::Word);
    prompt_view.add_css_class("whelk-field");
    prompt_view.set_size_request(-1, 96);
    prompt_view.buffer().set_text(&project.system_prompt);
    body.append(&group_label("Standing prompt"));
    body.append(&prompt_view);
    body.append(&note(
        "Every conversation in this project sends this, and reads it fresh on each turn: editing \
         it reaches the conversations already here.",
    ));

    let failure = gtk4::Label::new(None);
    failure.add_css_class("whelk-failure");
    failure.set_wrap(true);
    failure.set_xalign(0.0);

    body.append(&group_label("Pinned files"));
    let files_box = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
    let files_scroll = gtk4::ScrolledWindow::new();
    files_scroll.set_child(Some(&files_box));
    files_scroll.set_vexpand(true);
    files_scroll.set_policy(gtk4::PolicyType::Never, gtk4::PolicyType::Automatic);
    body.append(&files_scroll);
    body.append(&note(
        "Their text rides every turn in this project, so pin what the model has to have read.",
    ));

    let draw_files: Rc<RefCell<Option<Redraw>>> = Rc::new(RefCell::new(None));
    let redraw_files: Redraw = {
        let (app, project, files_box, failure) = (
            app.clone(),
            project.clone(),
            files_box.clone(),
            failure.clone(),
        );
        let draw_files = Rc::downgrade(&draw_files);
        Rc::new(move || {
            while let Some(child) = files_box.first_child() {
                files_box.remove(&child);
            }
            let again = draw_files.upgrade().and_then(|cell| cell.borrow().clone());
            let files = match app.project_files(&project.id) {
                Ok(files) => files,
                Err(error) => {
                    failure.set_text(&error.to_string());
                    return;
                }
            };
            if files.is_empty() {
                files_box.append(&note("Nothing pinned yet."));
                return;
            }
            for file in files {
                let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
                row.add_css_class("whelk-row");
                let label = gtk4::Label::new(Some(&file.filename));
                label.add_css_class("whelk-mono");
                label.set_xalign(0.0);
                label.set_hexpand(true);
                label.set_ellipsize(gtk4::pango::EllipsizeMode::Middle);
                row.append(&label);
                let unpin = gtk4::Button::with_label("Unpin");
                {
                    let (app, id, failure) = (app.clone(), file.id.clone(), failure.clone());
                    let again = again.clone();
                    unpin.connect_clicked(move |_| match app.unpin_project_file(&id) {
                        Ok(()) => {
                            if let Some(again) = &again {
                                again();
                            }
                        }
                        Err(error) => {
                            failure.set_text(&format!("That file was not unpinned: {error}"))
                        }
                    });
                }
                row.append(&unpin);
                files_box.append(&row);
            }
        })
    };
    *draw_files.borrow_mut() = Some(redraw_files.clone());
    redraw_files();

    let pin = gtk4::Button::with_label("Pin a file");
    {
        let (app, project, failure, redraw_files) = (
            app.clone(),
            project.clone(),
            failure.clone(),
            redraw_files.clone(),
        );
        let dialog_for_pin = dialog.clone();
        pin.connect_clicked(move |_| {
            let chooser = gtk4::FileDialog::builder()
                .title("Pin a file to this project")
                .modal(true)
                .build();
            let (app, project, failure, redraw_files) = (
                app.clone(),
                project.clone(),
                failure.clone(),
                redraw_files.clone(),
            );
            chooser.open(
                Some(&dialog_for_pin),
                gtk4::gio::Cancellable::NONE,
                move |answer| {
                    let Ok(file) = answer else {
                        return;
                    };
                    let Some(path) = file.path() else {
                        return;
                    };
                    let Ok(content) = std::fs::read_to_string(&path) else {
                        failure.set_text(
                            "That file could not be read as text. A pinned file rides the prompt, \
                             so it has to be text.",
                        );
                        return;
                    };
                    let now = crate::window::now_ms_public();
                    let filename = path
                        .file_name()
                        .map(|name| name.to_string_lossy().to_string())
                        .unwrap_or_else(|| "file".to_string());
                    let row = crate::store::ProjectFile {
                        id: crate::window::mint_id("pf"),
                        project_id: project.id.clone(),
                        filename,
                        content,
                        created_at: now,
                    };
                    match app.pin_project_file(&row) {
                        Ok(()) => {
                            failure.set_text("");
                            redraw_files();
                        }
                        Err(error) => {
                            failure.set_text(&format!("That file was not pinned: {error}"))
                        }
                    }
                },
            );
        });
    }
    body.append(&pin);
    body.append(&failure);

    let save = gtk4::Button::with_label("Save");
    save.add_css_class("whelk-send");
    {
        let (app, project, redraw) = (app.clone(), project.clone(), redraw.clone());
        let (name_entry, prompt_view, failure, dialog) = (
            name_entry.clone(),
            prompt_view.clone(),
            failure.clone(),
            dialog.clone(),
        );
        save.connect_clicked(move |_| {
            let name = name_entry.text().trim().to_string();
            if name.is_empty() {
                failure.set_text("A project needs a name.");
                return;
            }
            let buffer = prompt_view.buffer();
            let edited = Project {
                name,
                system_prompt: buffer
                    .text(&buffer.start_iter(), &buffer.end_iter(), false)
                    .to_string(),
                ..project.clone()
            };
            match app.save_project(&edited) {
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
