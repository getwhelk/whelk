use gtk4::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::*;
use std::rc::Rc;
use whelk_core::board::{board_cell_item, board_item_value, BoardCard};

use crate::window::App;

pub fn present(app: &Rc<App>, parent: Option<&gtk4::Window>, project_id: &str, title: &str) {
    let window = adw::Window::builder()
        .modal(true)
        .title(format!("Board: {title}"))
        .default_width(860)
        .default_height(620)
        .build();
    window.set_transient_for(parent);
    let cards = gtk4::FlowBox::new();
    cards.set_selection_mode(gtk4::SelectionMode::None);
    cards.set_min_children_per_line(1);
    cards.set_max_children_per_line(3);
    cards.set_column_spacing(12);
    cards.set_row_spacing(12);
    cards.set_valign(gtk4::Align::Start);
    fill(app, &cards, project_id);
    let scroll = gtk4::ScrolledWindow::new();
    scroll.set_child(Some(&cards));
    scroll.set_vexpand(true);
    scroll.add_css_class("whelk-content");
    let content = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    content.append(&adw::HeaderBar::new());
    content.append(&scroll);
    window.set_content(Some(&content));
    window.present();
}

fn fill(app: &Rc<App>, cards: &gtk4::FlowBox, project_id: &str) {
    while let Some(child) = cards.first_child() {
        cards.remove(&child);
    }
    let board = whelk_record::archive::board(&app.store.borrow(), project_id);
    if board.is_empty() {
        let note = gtk4::Label::new(Some(
            "No cards yet. When an agent in this project pins a card, it shows here.",
        ));
        note.set_wrap(true);
        cards.append(&note);
    }
    for card in board {
        cards.append(&card_view(app, cards, project_id, &card));
    }
}

fn card_view(app: &Rc<App>, cards: &gtk4::FlowBox, project: &str, card: &BoardCard) -> gtk4::Box {
    let view = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
    view.add_css_class("whelk-row");
    view.set_size_request(260, -1);
    let title = gtk4::Label::new(Some(&card.title));
    title.add_css_class("whelk-prose");
    title.set_xalign(0.0);
    view.append(&title);
    let edit = {
        let (app, cards, project, card) = (
            app.clone(),
            cards.clone(),
            project.to_string(),
            card.clone(),
        );
        move |item: u32, value: String| {
            let now = crate::window::now_ms_public();
            let edited = whelk_record::archive::edit_card(
                &mut app.store.borrow_mut(),
                &card,
                item,
                value,
                now,
            );
            if edited.is_ok() {
                let (app, cards, project) = (app.clone(), cards.clone(), project.clone());
                gtk4::glib::idle_add_local_once(move || fill(&app, &cards, &project));
            }
        }
    };
    match card.kind.as_str() {
        "checklist" => {
            for (index, item) in card.items.iter().enumerate() {
                let check = gtk4::CheckButton::with_label(&item.text);
                check.set_active(item.done);
                let edit = edit.clone();
                check.connect_toggled(move |check| {
                    edit(index as u32, board_item_value(check.is_active()))
                });
                view.append(&check);
            }
        }
        "table" => {
            let grid = gtk4::Grid::new();
            grid.set_column_spacing(8);
            grid.set_row_spacing(4);
            for (column, name) in card.columns.iter().enumerate() {
                let label = gtk4::Label::new(Some(&name.to_uppercase()));
                label.add_css_class("whelk-label");
                label.set_xalign(0.0);
                grid.attach(&label, column as i32, 0, 1, 1);
            }
            let width = card.columns.len() as u32;
            for (row, cells) in card.rows.iter().enumerate() {
                for (column, cell) in cells.iter().enumerate() {
                    let entry = gtk4::Entry::new();
                    entry.set_text(cell);
                    let (edit, before) = (edit.clone(), cell.clone());
                    entry.connect_activate(move |entry| {
                        let value = entry.text().to_string();
                        if value != before {
                            edit(board_cell_item(width, row as u32, column as u32), value);
                        }
                    });
                    grid.attach(&entry, column as i32, row as i32 + 1, 1, 1);
                }
            }
            view.append(&grid);
        }
        _ => {
            if !card.state.is_empty() {
                let state = gtk4::Label::new(Some(&card.state));
                state.add_css_class("whelk-seal");
                state.set_halign(gtk4::Align::Start);
                view.append(&state);
            }
            if !card.line.is_empty() {
                let line = gtk4::Label::new(Some(&card.line));
                line.set_wrap(true);
                line.set_xalign(0.0);
                view.append(&line);
            }
        }
    }
    view
}
