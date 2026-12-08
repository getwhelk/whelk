use gtk4::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::*;
use std::cell::Cell;
use std::rc::Rc;
use whelk_core::diff::PatchLineKind;
use whelk_core::doc_artifact::{document_diff, DocumentArtifact, DocumentCall};

use crate::window::{App, ProseView};

pub fn card(app: &Rc<App>, conversation: &str, call: &DocumentCall) -> gtk4::Button {
    let label = gtk4::Label::new(Some(&format!("Document: {}", call.title)));
    label.set_xalign(0.0);
    label.set_wrap(true);
    let button = gtk4::Button::builder().child(&label).build();
    button.add_css_class("whelk-row");
    let (app, conversation, id) = (
        app.clone(),
        conversation.to_string(),
        call.document_id.clone(),
    );
    button.connect_clicked(move |button| {
        let parent = button.root().and_downcast::<gtk4::Window>();
        present(&app, parent.as_ref(), &conversation, &id);
    });
    button
}

pub fn gallery(app: &Rc<App>, parent: &gtk4::Window) -> Option<gtk4::Box> {
    let documents = whelk_record::archive::documents(&app.store.borrow(), None);
    if documents.is_empty() {
        return None;
    }
    let section = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
    let heading = gtk4::Label::new(Some("DOCUMENTS"));
    heading.add_css_class("whelk-label");
    heading.set_xalign(0.0);
    section.append(&heading);
    for document in documents {
        let label = format!("{} (revision {})", document.title, document.revisions.len());
        let row = gtk4::Button::with_label(&label);
        row.add_css_class("whelk-row");
        let (app, parent) = (app.clone(), parent.clone());
        row.connect_clicked(move |_| {
            present(
                &app,
                Some(&parent),
                &document.conversation_id,
                &document.document_id,
            )
        });
        section.append(&row);
    }
    Some(section)
}

pub fn present(app: &Rc<App>, parent: Option<&gtk4::Window>, conversation: &str, id: &str) {
    let Some(document) = whelk_record::archive::documents(&app.store.borrow(), Some(conversation))
        .into_iter()
        .find(|it| it.document_id == id)
    else {
        return;
    };
    let window = adw::Window::builder()
        .modal(true)
        .title(document.title.as_str())
        .default_width(720)
        .default_height(640)
        .build();
    window.set_transient_for(parent);

    let stack = gtk4::Stack::new();
    stack.set_vexpand(true);
    let switcher = gtk4::StackSwitcher::new();
    switcher.set_stack(Some(&stack));
    let labels = revision_labels(document.revisions.len());
    let revisions =
        gtk4::DropDown::from_strings(&labels.iter().map(String::as_str).collect::<Vec<_>>());
    let shown = Rc::new(Cell::new(document.revisions.len() - 1));
    revisions.set_selected(shown.get() as u32);
    let copy = gtk4::Button::with_label("Copy");
    let bar = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    bar.append(&switcher);
    bar.append(&revisions);
    bar.append(&copy);

    let document = Rc::new(document);
    fill(&stack, &document, shown.get());
    {
        let (stack, document, shown) = (stack.clone(), document.clone(), shown.clone());
        revisions.connect_selected_notify(move |dropdown| {
            shown.set(dropdown.selected() as usize);
            fill(&stack, &document, shown.get());
        });
    }
    {
        let (document, shown) = (document.clone(), shown.clone());
        copy.connect_clicked(move |button| {
            let markdown = &document.revisions[shown.get()].markdown;
            button.display().clipboard().set_text(markdown);
        });
    }

    let body = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
    body.add_css_class("whelk-content");
    body.set_margin_top(16);
    body.set_margin_bottom(16);
    body.set_margin_start(24);
    body.set_margin_end(24);
    body.append(&bar);
    body.append(&stack);
    let content = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    content.append(&adw::HeaderBar::new());
    content.append(&body);
    window.set_content(Some(&content));
    window.present();
}

fn fill(stack: &gtk4::Stack, document: &DocumentArtifact, index: usize) {
    let pane = stack.visible_child_name();
    while let Some(child) = stack.first_child() {
        stack.remove(&child);
    }
    let revision = &document.revisions[index];
    let preview = ProseView::new(&revision.markdown).widget();
    let source = gtk4::Label::new(Some(&revision.markdown));
    source.add_css_class("monospace");
    source.set_selectable(true);
    let changes = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    for (text, class) in change_rows(document, index) {
        let label = gtk4::Label::new(Some(&text));
        label.add_css_class("monospace");
        label.set_xalign(0.0);
        if let Some(class) = class {
            label.add_css_class(class);
        }
        changes.append(&label);
    }
    for (name, title, child) in [
        ("preview", "Preview", preview),
        ("markdown", "Markdown", source.upcast()),
        ("changes", "Changes", changes.upcast()),
    ] {
        child.set_halign(gtk4::Align::Fill);
        child.set_valign(gtk4::Align::Start);
        let scroll = gtk4::ScrolledWindow::new();
        scroll.set_child(Some(&child));
        stack.add_titled(&scroll, Some(name), title);
    }
    if let Some(pane) = pane {
        stack.set_visible_child_name(&pane);
    }
}

fn revision_labels(count: usize) -> Vec<String> {
    (1..=count)
        .map(|number| format!("Revision {number} of {count}"))
        .collect()
}

fn change_rows(document: &DocumentArtifact, index: usize) -> Vec<(String, Option<&'static str>)> {
    let earlier = index
        .checked_sub(1)
        .map_or(String::new(), |it| document.revisions[it].markdown.clone());
    document_diff(earlier, document.revisions[index].markdown.clone())
        .into_iter()
        .map(|line| {
            let (mark, class) = match line.kind {
                PatchLineKind::Addition => ("+ ", Some("whelk-success")),
                PatchLineKind::Deletion => ("- ", Some("whelk-failure")),
                _ => ("  ", None),
            };
            (format!("{mark}{}", line.text), class)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use whelk_core::doc_artifact::DocumentRevision;

    fn document(revisions: &[&str]) -> DocumentArtifact {
        DocumentArtifact {
            conversation_id: "c1".to_string(),
            document_id: "plan".to_string(),
            title: "Plan".to_string(),
            revisions: revisions
                .iter()
                .enumerate()
                .map(|(n, markdown)| DocumentRevision {
                    title: "Plan".to_string(),
                    markdown: markdown.to_string(),
                    message_id: format!("m{n}"),
                    tool_call_id: format!("t{n}"),
                    created_at_ms: n as i64,
                })
                .collect(),
        }
    }

    #[test]
    fn the_revision_menu_names_each_revision_and_the_count() {
        assert_eq!(
            revision_labels(2),
            vec!["Revision 1 of 2".to_string(), "Revision 2 of 2".to_string()]
        );
    }

    #[test]
    fn the_first_revision_shows_each_line_as_added() {
        let rows = change_rows(&document(&["a\nb", "a\nc"]), 0);
        assert_eq!(
            rows,
            vec![
                ("+ a".to_string(), Some("whelk-success")),
                ("+ b".to_string(), Some("whelk-success")),
            ]
        );
    }

    #[test]
    fn a_later_revision_shows_the_changes_from_the_one_before() {
        let rows = change_rows(&document(&["a\nb", "a\nc"]), 1);
        assert_eq!(
            rows,
            vec![
                ("  a".to_string(), None),
                ("+ c".to_string(), Some("whelk-success")),
                ("- b".to_string(), Some("whelk-failure")),
            ]
        );
    }
}
