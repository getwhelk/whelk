use std::rc::Rc;

use gtk4::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::*;

use crate::usage::Usage;
use crate::window::App;

pub fn present(app: &Rc<App>, parent: &adw::ApplicationWindow) {
    let window = adw::Window::builder()
        .transient_for(parent)
        .modal(true)
        .title("Usage")
        .default_width(620)
        .default_height(560)
        .build();

    let body = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
    body.add_css_class("whelk-content");
    body.set_margin_top(20);
    body.set_margin_bottom(20);
    body.set_margin_start(24);
    body.set_margin_end(24);

    body.append(&note("Reading the record…"));

    let spend_section = spend_note();

    let (database, key) = app.reader();
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let folded = crate::store::Store::open(&database, &key)
            .map_err(|error| error.to_string())
            .and_then(|store| crate::usage::summarize(&store).map_err(|error| error.to_string()));
        let _ = sender.send(folded);
    });

    {
        let body = body.clone();
        gtk4::glib::timeout_add_local(std::time::Duration::from_millis(40), move || {
            let Ok(folded) = receiver.try_recv() else {
                return gtk4::glib::ControlFlow::Continue;
            };
            while let Some(child) = body.first_child() {
                body.remove(&child);
            }
            match folded {
                Ok(None) => body.append(&failure(
                    "Part of the record could not be read, so no totals are shown rather than \
                     totals that are too small. The record is unchanged.",
                )),
                Err(sentence) => body.append(&failure(&sentence)),
                Ok(Some(usage)) => fill(&body, &usage),
            }
            for widget in &spend_section {
                body.append(widget);
            }
            gtk4::glib::ControlFlow::Break
        });
    }

    let scroll = gtk4::ScrolledWindow::new();
    scroll.set_child(Some(&body));
    scroll.set_vexpand(true);

    let layout = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    layout.append(&adw::HeaderBar::new());
    layout.append(&scroll);
    window.set_content(Some(&layout));
    window.present();
}

fn fill(body: &gtk4::Box, usage: &Usage) {
    if usage.rows.is_empty() {
        body.append(&note("Nothing has been sent yet."));
        return;
    }

    body.append(&group_label("Totals"));
    body.append(&line("Turns", &usage.turns().to_string()));
    body.append(&line("Tokens", &usage.total_tokens().to_string()));

    body.append(&group_label("Estimated provider spend"));
    match usage.estimated_usd {
        Some(usd) => {
            body.append(&line("Estimate", &format!("${usd:.2}")));
            let sentence = match checked_label(&usage.prices_checked) {
                Some(when) => format!(
                    "An estimate from a published price table, last checked {when}. Not a bill. \
                     Local models are free."
                ),
                None => "An estimate from a published price table. Not a bill. Local models are \
                         free."
                    .to_string(),
            };
            body.append(&note(&sentence));
        }
        None => body.append(&note(
            "No model on this record has a published price, so there is no estimate. A local model \
             costs nothing to run.",
        )),
    }

    body.append(&group_label("By model"));
    for row in &usage.rows {
        let mut name = row
            .model
            .clone()
            .unwrap_or_else(|| "Unknown model".to_string());
        if let Some(server) = &row.server {
            name = format!("{name} · {server}");
        }
        let detail = format!(
            "{} turns, {} tokens{}",
            row.turns,
            row.total_tokens,
            if row.errored_turns > 0 {
                format!(", {} failed", row.errored_turns)
            } else {
                String::new()
            }
        );
        body.append(&model_line(&name, &detail));
    }
}

fn spend_note() -> Vec<gtk4::Widget> {
    vec![
        group_label("Connector spend").upcast(),
        note(
            "What connector calls cost is the server's own accounting, in each connector's unit of \
             account. Whelk does not convert it, and it is never added to the estimate above: one \
             is dollars and the other is not.",
        )
        .upcast(),
        note("This client does not read it yet.").upcast(),
    ]
}

fn line(term: &str, value: &str) -> gtk4::Box {
    let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    row.add_css_class("whelk-row");
    let name = gtk4::Label::new(Some(term));
    name.add_css_class("whelk-prose");
    name.set_xalign(0.0);
    name.set_hexpand(true);
    let figure = gtk4::Label::new(Some(value));
    figure.add_css_class("whelk-mono");
    figure.set_xalign(1.0);
    row.append(&name);
    row.append(&figure);
    row
}

fn model_line(name: &str, detail: &str) -> gtk4::Box {
    let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    row.add_css_class("whelk-row");
    let identifier = gtk4::Label::new(Some(name));
    identifier.add_css_class("whelk-mono");
    identifier.set_xalign(0.0);
    identifier.set_hexpand(true);
    identifier.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    let counts = gtk4::Label::new(Some(detail));
    counts.add_css_class("whelk-prose");
    counts.set_xalign(1.0);
    row.append(&identifier);
    row.append(&counts);
    row
}

fn group_label(text: &str) -> gtk4::Label {
    let label = gtk4::Label::new(Some(&text.to_uppercase()));
    label.add_css_class("whelk-label");
    label.set_xalign(0.0);
    label.set_margin_top(8);
    label
}

fn checked_label(checked: &[u32]) -> Option<String> {
    let (year, month) = (*checked.first()?, *checked.get(1)?);
    let name = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ]
    .get(month.checked_sub(1)? as usize)
    .copied()?;
    Some(format!("{name} {year}"))
}

fn note(text: &str) -> gtk4::Label {
    let label = gtk4::Label::new(Some(text));
    label.add_css_class("whelk-meta");
    label.set_xalign(0.0);
    label.set_wrap(true);
    label
}

fn failure(text: &str) -> gtk4::Label {
    let label = gtk4::Label::new(Some(text));
    label.add_css_class("whelk-failure");
    label.set_xalign(0.0);
    label.set_wrap(true);
    label
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_price_date_names_its_month() {
        assert_eq!(checked_label(&[2026, 8]).as_deref(), Some("August 2026"));
        assert_eq!(checked_label(&[2026, 12]).as_deref(), Some("December 2026"));
    }

    #[test]
    fn a_pair_this_cannot_read_names_no_month() {
        assert_eq!(checked_label(&[]), None);
        assert_eq!(checked_label(&[2026]), None);
        assert_eq!(checked_label(&[2026, 0]), None);
        assert_eq!(checked_label(&[2026, 13]), None);
    }
}
