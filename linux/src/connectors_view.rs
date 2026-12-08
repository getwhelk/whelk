use std::collections::BTreeMap;
use std::rc::Rc;

use gtk4::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::*;
use whelk_server_client::connector_setup::{self as setup, ConnectorSetup, SetupField};
use whelk_server_client::health::RESTART_NOTE;

use crate::window::App;

const READING: &str = "Reading the connectors\u{2026}";

type Reader = Rc<dyn Fn() -> String>;
type Filler = Rc<dyn Fn(&str)>;

struct Input {
    field: SetupField,
    widget: gtk4::Widget,
    read: Reader,
    fill: Filler,
}

pub fn changes(inputs: &[(SetupField, String)]) -> BTreeMap<String, String> {
    inputs
        .iter()
        .filter(|(field, entered)| {
            if field.secret {
                !entered.is_empty()
            } else {
                *entered != field.value
            }
        })
        .map(|(field, entered)| (field.setting.clone(), entered.clone()))
        .collect()
}

pub fn candidate(inputs: &[(SetupField, String)]) -> BTreeMap<String, String> {
    inputs
        .iter()
        .filter(|(field, entered)| !field.secret || !entered.is_empty())
        .map(|(field, entered)| (field.setting.clone(), entered.clone()))
        .collect()
}

fn entered(inputs: &[Input]) -> Vec<(SetupField, String)> {
    inputs
        .iter()
        .map(|input| (input.field.clone(), (input.read)()))
        .collect()
}

fn run<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static, done: impl Fn(T) + 'static) {
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = sender.send(work());
    });
    gtk4::glib::timeout_add_local(std::time::Duration::from_millis(60), move || match receiver
        .try_recv()
    {
        Ok(answer) => {
            done(answer);
            gtk4::glib::ControlFlow::Break
        }
        Err(std::sync::mpsc::TryRecvError::Empty) => gtk4::glib::ControlFlow::Continue,
        Err(std::sync::mpsc::TryRecvError::Disconnected) => gtk4::glib::ControlFlow::Break,
    });
}

fn clear(container: &gtk4::Box) {
    while let Some(child) = container.first_child() {
        container.remove(&child);
    }
}

fn group_label(text: &str) -> gtk4::Label {
    let label = gtk4::Label::new(Some(&text.to_uppercase()));
    label.add_css_class("whelk-label");
    label.set_xalign(0.0);
    label.set_margin_top(8);
    label
}

fn line(text: &str, failed: bool) -> gtk4::Label {
    let label = gtk4::Label::new(Some(text));
    label.add_css_class(if failed {
        "whelk-failure"
    } else {
        "whelk-prose"
    });
    label.set_xalign(0.0);
    label.set_wrap(true);
    label
}

fn say(status: &gtk4::Label, text: &str, failed: bool) {
    status.set_text(text);
    if failed {
        status.add_css_class("whelk-failure");
    } else {
        status.remove_css_class("whelk-failure");
    }
}

fn window_with(
    parent: &gtk4::Window,
    title: &str,
    body: &gtk4::Box,
    status: &gtk4::Label,
) -> adw::Window {
    let window = adw::Window::new();
    window.set_transient_for(Some(parent));
    window.set_modal(true);
    window.set_title(Some(title));
    window.set_default_size(720, 680);
    let scroller = gtk4::ScrolledWindow::new();
    scroller.set_child(Some(body));
    scroller.set_vexpand(true);
    let footer = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    footer.set_margin_start(16);
    footer.set_margin_end(16);
    footer.set_margin_bottom(12);
    status.set_hexpand(true);
    let close = gtk4::Button::with_label("Close");
    footer.append(status);
    footer.append(&close);
    {
        let window = window.clone();
        close.connect_clicked(move |_| window.close());
    }
    let layout = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    layout.append(&adw::HeaderBar::new());
    layout.append(&scroller);
    layout.append(&footer);
    window.set_content(Some(&layout));
    window
}

fn page() -> gtk4::Box {
    let body = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
    body.set_margin_top(16);
    body.set_margin_bottom(16);
    body.set_margin_start(16);
    body.set_margin_end(16);
    body
}

pub fn present(app: &Rc<App>, parent: &gtk4::Window) {
    let Some(server) = app.hubs().into_iter().next() else {
        return;
    };
    let base_url = server.base_url.clone();
    let token = whelk_record::key::server_key(&server.id).ok().flatten();
    let member = if server.has_api_key {
        token.clone()
    } else {
        None
    };
    let catalog_token = crate::window::seat_aware(app, &server.id, member.clone());
    let body = page();
    let status = line(READING, false);
    let window = window_with(parent, "Connectors", &body, &status);
    let policy = app.team_policy();
    if let Some(limited) = whelk_server_client::managed_policy::connectors_notice(&policy) {
        if let Some(layout) = window.content().and_downcast::<gtk4::Box>() {
            let notice = line(&limited, false);
            notice.set_margin_start(16);
            notice.set_margin_end(16);
            notice.set_margin_top(12);
            layout.insert_child_after(&notice, layout.first_child().as_ref());
        }
    }
    load_connectors(
        &body,
        &status,
        &base_url,
        &token,
        &catalog_token,
        &member,
        &policy,
    );
    window.present();
}

fn retry_row(on_retry: impl Fn() + 'static) -> gtk4::Box {
    let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    row.add_css_class("whelk-row");
    let button = gtk4::Button::with_label("Try again");
    button.connect_clicked(move |_| on_retry());
    row.append(&button);
    row
}

fn load_connectors(
    body: &gtk4::Box,
    status: &gtk4::Label,
    base_url: &str,
    token: &Option<String>,
    catalog_token: &Option<String>,
    member: &Option<String>,
    policy: &whelk_core::policy::TeamPolicy,
) {
    clear(body);
    say(status, READING, false);
    let (body, status) = (body.clone(), status.clone());
    let (base_url, token, catalog_token, member, policy) = (
        base_url.to_string(),
        token.clone(),
        catalog_token.clone(),
        member.clone(),
        policy.clone(),
    );
    run(
        {
            let (base_url, token) = (base_url.clone(), token.clone());
            move || {
                (
                    setup::operator_connectors(&base_url, token.as_deref()),
                    setup::brought_plugins(&base_url, token.as_deref()),
                )
            }
        },
        move |(list, brought)| {
            clear(&body);
            match list {
                Ok(Some(list)) => {
                    say(&status, "", false);
                    draw(&body, &list, &base_url, &token);
                }
                Ok(None) => {
                    say(&status, "", false);
                    load_member_catalog(&body, &base_url, &catalog_token, &member, &policy);
                }
                Err(end) => {
                    say(&status, &whelk_server_client::sentence_for_end(&end), true);
                    let (body2, status2, base_url2, token2, catalog_token2, member2) = (
                        body.clone(),
                        status.clone(),
                        base_url.clone(),
                        token.clone(),
                        catalog_token.clone(),
                        member.clone(),
                    );
                    let policy2 = policy.clone();
                    body.append(&retry_row(move || {
                        load_connectors(
                            &body2,
                            &status2,
                            &base_url2,
                            &token2,
                            &catalog_token2,
                            &member2,
                            &policy2,
                        )
                    }));
                    return;
                }
            }
            match brought {
                Ok(plugins) => draw_brought(&body, &plugins),
                Err(end) => {
                    body.append(&group_label("Brought plugins"));
                    body.append(&line(&whelk_server_client::sentence_for_end(&end), true));
                }
            }
        },
    );
}

fn load_member_catalog(
    body: &gtk4::Box,
    base_url: &str,
    token: &Option<String>,
    member: &Option<String>,
    policy: &whelk_core::policy::TeamPolicy,
) {
    let placeholder = line(READING, false);
    body.append(&placeholder);
    let body = body.clone();
    let (base_url, token, member) = (base_url.to_string(), token.clone(), member.clone());
    let policy = policy.clone();
    run(
        {
            let (base_url, token, member) = (base_url.clone(), token.clone(), member.clone());
            move || whelk_server_client::hub_catalog(&base_url, token.as_deref(), member.as_deref())
        },
        move |answer| {
            body.remove(&placeholder);
            match answer {
                Ok(connectors) => {
                    let allowed: Vec<_> = connectors
                        .into_iter()
                        .filter(|connector| {
                            whelk_server_client::managed_policy::allows_connector(
                                &policy,
                                &connector.id,
                            )
                        })
                        .collect();
                    draw_member(&body, &allowed)
                }
                Err(end) => {
                    body.append(&group_label("Connectors"));
                    body.append(&line(&whelk_server_client::sentence_for_end(&end), true));
                    let (body2, base_url2, token2, member2) = (
                        body.clone(),
                        base_url.clone(),
                        token.clone(),
                        member.clone(),
                    );
                    let policy2 = policy.clone();
                    body.append(&retry_row(move || {
                        load_member_catalog(&body2, &base_url2, &token2, &member2, &policy2)
                    }));
                }
            }
        },
    );
}

fn draw_member(body: &gtk4::Box, connectors: &[whelk_server_client::Connector]) {
    body.append(&group_label("Connectors"));
    if connectors.is_empty() {
        body.append(&line(
            "This server offers no connectors yet. The operator turns connectors on and off on \
             the server.",
            false,
        ));
        return;
    }
    for connector in connectors {
        body.append(&member_card(connector));
    }
    body.append(&line(
        "These are the connectors this server has. The operator turns them on and off on the \
         server. Turn an enabled one on for a conversation from its Connectors panel.",
        false,
    ));
}

fn member_card(connector: &whelk_server_client::Connector) -> gtk4::Box {
    let card = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
    card.add_css_class("whelk-row");
    let top = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let name = gtk4::Label::new(Some(&connector.display_name));
    name.add_css_class("whelk-prose");
    name.set_xalign(0.0);
    name.set_hexpand(true);
    top.append(&name);
    let state = gtk4::Label::new(Some(if connector.enabled { "On" } else { "Off" }));
    state.add_css_class("whelk-meta");
    top.append(&state);
    card.append(&top);
    if connector.badged {
        let badge = gtk4::Label::new(Some("Leaves your network"));
        badge.add_css_class("whelk-meta");
        badge.set_xalign(0.0);
        card.append(&badge);
    }
    card
}

fn draw(body: &gtk4::Box, list: &setup::ConnectorList, base_url: &str, token: &Option<String>) {
    for connector in &list.connectors {
        body.append(&card(connector, list.node_present, base_url, token));
    }
    body.append(&brain_card(base_url, token));
    body.append(&style_profile_card(base_url, token));
}

fn brain_card(base_url: &str, token: &Option<String>) -> gtk4::Box {
    let card = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
    card.add_css_class("whelk-row");
    card.append(&group_label("Org brain"));
    card.append(&line(
        "The org brain lives on this server and everyone on it shares its memories.",
        false,
    ));
    let view = gtk4::Button::with_label("View org brain");
    let (base_url, token) = (base_url.to_string(), token.clone());
    view.connect_clicked(move |button| {
        if let Some(parent) = button.root().and_downcast::<gtk4::Window>() {
            present_brain(&parent, &base_url, &token);
        }
    });
    card.append(&view);
    card
}

fn style_profile_card(base_url: &str, token: &Option<String>) -> gtk4::Box {
    let card = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
    card.add_css_class("whelk-row");
    card.append(&group_label("Writing style"));
    card.append(&line(
        "Whelk Server builds a writing-style profile from your sent mail and gives it to an agent when it drafts a message. A draft still needs your approval before it sends.",
        false,
    ));
    let view = gtk4::Button::with_label("View writing style");
    let (base_url, token) = (base_url.to_string(), token.clone());
    view.connect_clicked(move |button| {
        if let Some(parent) = button.root().and_downcast::<gtk4::Window>() {
            present_style_profile(&parent, &base_url, &token);
        }
    });
    card.append(&view);
    card
}

pub fn present_style_profile(parent: &gtk4::Window, base_url: &str, token: &Option<String>) {
    let body = page();
    let status = line("Reading the writing-style profile\u{2026}", false);
    let window = window_with(parent, "Writing style", &body, &status);
    let pane = StylePane {
        base_url: base_url.to_string(),
        token: token.clone(),
        body,
        status,
    };
    load_style_profile(&pane);
    window.present();
}

#[derive(Clone)]
struct StylePane {
    base_url: String,
    token: Option<String>,
    body: gtk4::Box,
    status: gtk4::Label,
}

fn load_style_profile(pane: &StylePane) {
    let (base_url, token) = (pane.base_url.clone(), pane.token.clone());
    let pane = pane.clone();
    run(
        move || setup::style_profile(&base_url, token.as_deref()),
        move |view| {
            clear(&pane.body);
            match view {
                None => {
                    say(&pane.status, "", false);
                    pane.body
                        .append(&line("This server has no writing-style profile.", false));
                }
                Some(view) => draw_style_profile(&pane, &view),
            }
        },
    );
}

fn draw_style_profile(pane: &StylePane, view: &setup::StyleProfileView) {
    say(&pane.status, "", false);
    if view.enabled {
        pane.body.append(&line(
            "This profile lives on this server. An agent reads it when it drafts a message, so a draft matches your voice. Rebuild reads a fresh sample of your sent mail. A draft still needs your approval before it sends.",
            false,
        ));
    } else {
        pane.body.append(&line(
            "The writing-style profile is off. Set WHELK_SERVER_STYLE_PROFILE=1 on this server to turn it on.",
            false,
        ));
    }
    let editor = gtk4::TextView::new();
    editor.set_wrap_mode(gtk4::WrapMode::Word);
    editor.add_css_class("whelk-row");
    editor.set_size_request(-1, 240);
    let buffer = editor.buffer();
    buffer.set_text(view.profile.as_deref().unwrap_or(""));
    pane.body.append(&editor);
    if view.profile.is_some() {
        let meta = if view.edited {
            format!("Edited. Built from {} sent messages.", view.sample_size)
        } else {
            match &view.built_at {
                Some(built_at) => {
                    format!("Built {built_at} from {} sent messages.", view.sample_size)
                }
                None => format!("Built from {} sent messages.", view.sample_size),
            }
        };
        let label = line(&meta, false);
        label.add_css_class("whelk-meta");
        pane.body.append(&label);
    }
    let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let rebuild = gtk4::Button::with_label("Rebuild from sent mail");
    rebuild.set_sensitive(view.enabled);
    let save = gtk4::Button::with_label("Save");
    let delete = gtk4::Button::with_label("Delete");
    delete.add_css_class("whelk-failure");
    {
        let pane = pane.clone();
        rebuild.connect_clicked(move |_| {
            say(&pane.status, "Reading your sent mail\u{2026}", false);
            let (base_url, token) = (pane.base_url.clone(), pane.token.clone());
            let pane = pane.clone();
            run(
                move || setup::rebuild_style_profile(&base_url, token.as_deref()),
                move |answer| match answer {
                    Ok(count) => {
                        load_style_profile(&pane);
                        say(
                            &pane.status,
                            &format!("Built the profile from {count} sent messages."),
                            false,
                        );
                    }
                    Err(end) => say(
                        &pane.status,
                        &whelk_server_client::sentence_for_end(&end),
                        true,
                    ),
                },
            );
        });
    }
    {
        let (pane, buffer) = (pane.clone(), buffer.clone());
        save.connect_clicked(move |_| {
            let (start, end) = buffer.bounds();
            let profile = buffer.text(&start, &end, false).to_string();
            if profile.trim().is_empty() {
                say(
                    &pane.status,
                    "Write the style guidance, or delete the profile instead.",
                    true,
                );
                return;
            }
            say(&pane.status, "Saving\u{2026}", false);
            let (base_url, token) = (pane.base_url.clone(), pane.token.clone());
            let pane = pane.clone();
            run(
                move || setup::write_style_profile(&base_url, token.as_deref(), &profile),
                move |answer| match answer {
                    Ok(()) => {
                        load_style_profile(&pane);
                        say(&pane.status, "Saved your writing-style profile.", false);
                    }
                    Err(end) => say(
                        &pane.status,
                        &whelk_server_client::sentence_for_end(&end),
                        true,
                    ),
                },
            );
        });
    }
    {
        let pane = pane.clone();
        delete.connect_clicked(move |button| {
            let Some(parent) = button.root().and_downcast::<gtk4::Window>() else {
                return;
            };
            confirm_delete_style_profile(&parent, &pane);
        });
    }
    row.append(&rebuild);
    row.append(&save);
    row.append(&delete);
    pane.body.append(&row);
}

fn confirm_delete_style_profile(parent: &gtk4::Window, pane: &StylePane) {
    let dialog = adw::MessageDialog::new(
        Some(parent),
        Some("Delete the writing-style profile?"),
        Some("This removes the profile from this server. An agent no longer uses it to draft. You can rebuild it from your sent mail."),
    );
    dialog.add_response("cancel", "Cancel");
    dialog.add_response("delete", "Delete");
    dialog.set_response_appearance("delete", adw::ResponseAppearance::Destructive);
    dialog.set_default_response(Some("cancel"));
    dialog.set_close_response("cancel");
    let pane = pane.clone();
    dialog.connect_response(None, move |_, response| {
        if response != "delete" {
            return;
        }
        say(&pane.status, "Deleting\u{2026}", false);
        let (base_url, token) = (pane.base_url.clone(), pane.token.clone());
        let pane = pane.clone();
        run(
            move || setup::delete_style_profile(&base_url, token.as_deref()),
            move |answer| match answer {
                Ok(()) => {
                    load_style_profile(&pane);
                    say(&pane.status, "Deleted the writing-style profile.", false);
                }
                Err(end) => say(
                    &pane.status,
                    &whelk_server_client::sentence_for_end(&end),
                    true,
                ),
            },
        );
    });
    dialog.present();
}

fn draw_brought(body: &gtk4::Box, plugins: &[setup::BroughtPlugin]) {
    if plugins.is_empty() {
        return;
    }
    body.append(&group_label("Brought plugins"));
    for plugin in plugins {
        body.append(&brought_row(plugin));
    }
}

fn brought_row(plugin: &setup::BroughtPlugin) -> gtk4::Box {
    let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    row.add_css_class("whelk-row");
    let name = gtk4::Label::new(Some(&plugin.id));
    name.add_css_class("whelk-mono");
    name.set_xalign(0.0);
    name.set_hexpand(true);
    row.append(&name);
    if let Some(text) = setup::boundary_badge(plugin.boundary.as_deref()) {
        row.append(&boundary_badge(text));
    }
    row
}

fn boundary_badge(text: &str) -> gtk4::Box {
    let badge = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    badge.add_css_class("whelk-badge");
    badge.set_valign(gtk4::Align::Center);
    if text == "Private by Whelk" {
        badge.append(&crate::setup_view::mark_area(
            16,
            whelk_core::mark::MarkForm::Reduced,
        ));
    }
    let label = gtk4::Label::new(Some(text));
    label.add_css_class("whelk-badge-label");
    badge.append(&label);
    badge.update_property(&[gtk4::accessible::Property::Label(text)]);
    badge
}

fn card(
    connector: &ConnectorSetup,
    node_present: bool,
    base_url: &str,
    token: &Option<String>,
) -> gtk4::Box {
    let card = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
    card.add_css_class("whelk-row");
    card.append(&group_label(&connector.display_name));
    if connector.badged {
        card.append(&line("This connector reaches a third party.", false));
    }
    card.append(&line(&connector.state_line(), false));
    if connector.needs_node && !node_present {
        card.append(&line(
            "This connector needs Node on the server. Install Node there, then check again.",
            true,
        ));
    }
    for (number, step) in connector.guide.iter().enumerate() {
        card.append(&line(&format!("{}. {step}", number + 1), false));
    }

    let inputs: Rc<Vec<Input>> = Rc::new(connector.fields.iter().map(field_input).collect());
    for input in inputs.iter() {
        card.append(&field_row(input));
    }

    let buttons = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let result = line("", false);
    if !connector.fields.is_empty() {
        buttons.append(&save_button(&inputs, &result, base_url, token));
    }
    if connector.checkable {
        buttons.append(&check_button(
            &connector.id,
            &inputs,
            &result,
            base_url,
            token,
        ));
    }
    if connector.flow == "browser" {
        buttons.append(&detect_button(&inputs, &result, base_url, token));
    }
    if connector.id == "memory" && connector.state == "ready" {
        let view = gtk4::Button::with_label("View memories");
        let (base_url, token) = (base_url.to_string(), token.clone());
        view.connect_clicked(move |button| {
            if let Some(parent) = button.root().and_downcast::<gtk4::Window>() {
                present_memory(&parent, &base_url, &token);
            }
        });
        buttons.append(&view);
    }
    card.append(&buttons);
    if connector.flow == "github_token" {
        card.append(&github_form(&result, base_url, token));
    }
    card.append(&result);
    card
}

fn field_input(field: &SetupField) -> Input {
    if !field.choices.is_empty() {
        let names: Vec<&str> = field.choices.iter().map(String::as_str).collect();
        let drop = gtk4::DropDown::from_strings(&names);
        let index = field
            .choices
            .iter()
            .position(|choice| *choice == field.value)
            .unwrap_or(0);
        drop.set_selected(u32::try_from(index).unwrap_or(0));
        let choices = field.choices.clone();
        let (read_drop, fill_drop) = (drop.clone(), drop.clone());
        let fill_choices = choices.clone();
        return Input {
            field: field.clone(),
            widget: drop.clone().upcast(),
            read: Rc::new(move || {
                choices
                    .get(read_drop.selected() as usize)
                    .cloned()
                    .unwrap_or_default()
            }),
            fill: Rc::new(move |value| {
                if let Some(index) = fill_choices.iter().position(|choice| choice == value) {
                    fill_drop.set_selected(u32::try_from(index).unwrap_or(0));
                }
            }),
        };
    }
    if field.secret {
        let entry = gtk4::PasswordEntry::new();
        entry.set_show_peek_icon(true);
        if field.set {
            entry.set_placeholder_text(Some("(set)"));
        } else if !field.placeholder.is_empty() {
            entry.set_placeholder_text(Some(&field.placeholder));
        }
        let (read, fill) = (entry.clone(), entry.clone());
        return Input {
            field: field.clone(),
            widget: entry.upcast(),
            read: Rc::new(move || read.text().to_string()),
            fill: Rc::new(move |value| fill.set_text(value)),
        };
    }
    let entry = gtk4::Entry::new();
    entry.set_placeholder_text(Some(&field.placeholder));
    entry.set_text(&field.value);
    let (read, fill) = (entry.clone(), entry.clone());
    Input {
        field: field.clone(),
        widget: entry.upcast(),
        read: Rc::new(move || read.text().to_string()),
        fill: Rc::new(move |value| fill.set_text(value)),
    }
}

fn field_row(input: &Input) -> gtk4::Box {
    let row = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
    let label = gtk4::Label::new(Some(&input.field.label));
    label.add_css_class("whelk-meta");
    label.set_xalign(0.0);
    row.append(&label);
    row.append(&input.widget);
    row
}

fn button(
    label: &str,
    result: &gtk4::Label,
    working: &str,
    act: impl Fn() -> Task + 'static,
) -> gtk4::Button {
    let button = gtk4::Button::with_label(label);
    let (result, working) = (result.clone(), working.to_string());
    button.connect_clicked(move |_| {
        say(&result, &working, false);
        let result = result.clone();
        run(act(), move |(text, failed)| say(&result, &text, failed));
    });
    button
}

type Task = Box<dyn FnOnce() -> (String, bool) + Send>;

fn failed(end: &whelk_server_client::HubStreamEnd) -> (String, bool) {
    (whelk_server_client::sentence_for_end(end), true)
}

fn save_button(
    inputs: &Rc<Vec<Input>>,
    result: &gtk4::Label,
    base_url: &str,
    token: &Option<String>,
) -> gtk4::Button {
    let (inputs, base_url, token) = (inputs.clone(), base_url.to_string(), token.clone());
    button("Save", result, "Saving\u{2026}", move || {
        let changed = changes(&entered(&inputs));
        let (base_url, token) = (base_url.clone(), token.clone());
        Box::new(move || {
            if changed.is_empty() {
                return ("Nothing changed.".to_string(), false);
            }
            match setup::save_settings(&base_url, token.as_deref(), &changed) {
                Ok(()) => (format!("Saved. {RESTART_NOTE}"), false),
                Err(end) => failed(&end),
            }
        })
    })
}

fn check_button(
    id: &str,
    inputs: &Rc<Vec<Input>>,
    result: &gtk4::Label,
    base_url: &str,
    token: &Option<String>,
) -> gtk4::Button {
    let (id, inputs, base_url, token) = (
        id.to_string(),
        inputs.clone(),
        base_url.to_string(),
        token.clone(),
    );
    button("Check", result, "Checking\u{2026}", move || {
        let fields = candidate(&entered(&inputs));
        let (id, base_url, token) = (id.clone(), base_url.clone(), token.clone());
        Box::new(
            move || match setup::check_connector(&base_url, token.as_deref(), &id, &fields) {
                Ok(answer) => (answer.detail, !answer.ok),
                Err(end) => failed(&end),
            },
        )
    })
}

fn detect_button(
    inputs: &Rc<Vec<Input>>,
    result: &gtk4::Label,
    base_url: &str,
    token: &Option<String>,
) -> gtk4::Button {
    let target: Option<Filler> = inputs
        .iter()
        .find(|input| {
            input.field.choices.is_empty()
                && !input.field.secret
                && input.field.setting.to_lowercase().contains("browser")
        })
        .or_else(|| {
            inputs
                .iter()
                .find(|input| input.field.choices.is_empty() && !input.field.secret)
        })
        .map(|input| input.fill.clone());
    let (base_url, token) = (base_url.to_string(), token.clone());
    let button = gtk4::Button::with_label("Detect");
    let result = result.clone();
    button.connect_clicked(move |_| {
        say(&result, "Looking for a browser\u{2026}", false);
        let (base_url, token, result, target) = (
            base_url.clone(),
            token.clone(),
            result.clone(),
            target.clone(),
        );
        run(
            move || setup::browser_detect(&base_url, token.as_deref()),
            move |report| match &report {
                None => say(
                    &result,
                    "The server did not answer the browser check.",
                    true,
                ),
                Some(report) => {
                    if let (Some(path), Some(fill)) = (&report.browser, &target) {
                        fill(path);
                    }
                    say(&result, &detect_line(report), false);
                }
            },
        );
    });
    button
}

pub fn detect_line(report: &setup::BrowserReport) -> String {
    let browser = match &report.browser {
        Some(path) => format!("Browser found at {path}."),
        None => "No browser found.".to_string(),
    };
    let yes_no = |found: bool| if found { "found" } else { "missing" };
    format!(
        "{browser} Node: {}. safaridriver: {}.",
        yes_no(report.node),
        yes_no(report.safaridriver)
    )
}

fn github_form(result: &gtk4::Label, base_url: &str, token: &Option<String>) -> gtk4::Box {
    let form = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let entry = gtk4::PasswordEntry::new();
    entry.set_show_peek_icon(true);
    entry.set_hexpand(true);
    entry.set_placeholder_text(Some("GitHub token"));
    let (base_url, token, field) = (base_url.to_string(), token.clone(), entry.clone());
    let connect = button("Connect GitHub", result, "Connecting\u{2026}", move || {
        let github = field.text().to_string();
        let (base_url, token) = (base_url.clone(), token.clone());
        Box::new(move || {
            if github.trim().is_empty() {
                return ("Paste a GitHub token first.".to_string(), true);
            }
            match setup::connect_github(&base_url, token.as_deref(), github.trim()) {
                Ok(()) => ("GitHub is connected.".to_string(), false),
                Err(end) => failed(&end),
            }
        })
    });
    form.append(&entry);
    form.append(&connect);
    form
}

pub fn present_mcp(app: &Rc<App>, parent: &gtk4::Window) {
    let Some(server) = app.hubs().into_iter().next() else {
        return;
    };
    let base_url = server.base_url.clone();
    let token = whelk_record::key::server_key(&server.id).ok().flatten();
    let body = page();
    let status = line("Reading the MCP servers\u{2026}", false);
    let window = window_with(parent, "MCP servers", &body, &status);
    let pane = McpPane {
        base_url,
        token,
        body,
        status,
    };
    load_mcp(&pane);
    window.present();
}

#[derive(Clone)]
struct McpPane {
    base_url: String,
    token: Option<String>,
    body: gtk4::Box,
    status: gtk4::Label,
}

fn load_mcp(pane: &McpPane) {
    let (base_url, token) = (pane.base_url.clone(), pane.token.clone());
    let pane = pane.clone();
    run(
        move || setup::mcp_servers(&base_url, token.as_deref()),
        move |servers| {
            clear(&pane.body);
            match servers {
                None => {
                    say(&pane.status, "", false);
                    pane.body
                        .append(&line("The operator sets MCP servers on the server.", false));
                }
                Some(servers) => draw_mcp(&pane, &servers),
            }
        },
    );
}

pub fn server_line(server: &setup::McpServer) -> String {
    let mut text = server.url.clone();
    if server.seats {
        text.push_str("  seat required");
    }
    if let Some(problem) = &server.problem {
        text.push_str(&format!("  {problem}"));
    }
    text
}

fn draw_mcp(pane: &McpPane, servers: &[setup::McpServer]) {
    if servers.is_empty() {
        pane.body
            .append(&line("No MCP server is named yet.", false));
    }
    for server in servers {
        pane.body.append(&mcp_row(pane, server));
    }
    pane.body.append(&group_label("Add an MCP server"));
    pane.body.append(&add_form(pane));
    pane.body.append(&line(RESTART_NOTE, false));
}

fn mcp_row(pane: &McpPane, server: &setup::McpServer) -> gtk4::Box {
    let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    row.add_css_class("whelk-row");
    let text = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
    text.set_hexpand(true);
    let name = gtk4::Label::new(Some(&server.id));
    name.add_css_class("whelk-mono");
    name.set_xalign(0.0);
    let meta = gtk4::Label::new(Some(&server_line(server)));
    meta.add_css_class(if server.healthy {
        "whelk-meta"
    } else {
        "whelk-failure"
    });
    meta.set_xalign(0.0);
    meta.set_wrap(true);
    text.append(&name);
    text.append(&meta);
    row.append(&text);
    let remove = gtk4::Button::with_label("Remove");
    {
        let (pane, id) = (pane.clone(), server.id.clone());
        remove.connect_clicked(move |_| {
            say(&pane.status, "Removing the server\u{2026}", false);
            let (base_url, token, id) = (pane.base_url.clone(), pane.token.clone(), id.clone());
            let pane = pane.clone();
            run(
                {
                    let id = id.clone();
                    move || setup::remove_mcp_server(&base_url, token.as_deref(), &id)
                },
                move |answer| match answer {
                    Ok(()) => {
                        load_mcp(&pane);
                        say(
                            &pane.status,
                            &format!("{id} is removed. {RESTART_NOTE}"),
                            false,
                        );
                    }
                    Err(end) => say(
                        &pane.status,
                        &whelk_server_client::sentence_for_end(&end),
                        true,
                    ),
                },
            );
        });
    }
    row.append(&remove);
    row
}

fn add_form(pane: &McpPane) -> gtk4::Box {
    let form = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
    let id = gtk4::Entry::new();
    id.set_placeholder_text(Some("name"));
    let url = gtk4::Entry::new();
    url.set_placeholder_text(Some("https://host/mcp"));
    let bearer = gtk4::PasswordEntry::new();
    bearer.set_show_peek_icon(true);
    bearer.set_placeholder_text(Some("bearer token, optional"));
    let seats = gtk4::CheckButton::with_label("Needs a seat");
    let add = gtk4::Button::with_label("Add");
    {
        let (pane, id, url, bearer, seats) = (
            pane.clone(),
            id.clone(),
            url.clone(),
            bearer.clone(),
            seats.clone(),
        );
        add.connect_clicked(move |_| {
            let (name, address) = (id.text().trim().to_string(), url.text().trim().to_string());
            if name.is_empty() || address.is_empty() {
                say(&pane.status, "Give the server a name and an address.", true);
                return;
            }
            let bearer = bearer.text().to_string();
            let needs_seat = seats.is_active();
            say(&pane.status, "Adding the server\u{2026}", false);
            let (base_url, token) = (pane.base_url.clone(), pane.token.clone());
            let pane = pane.clone();
            run(
                {
                    let name = name.clone();
                    move || {
                        setup::add_mcp_server(
                            &base_url,
                            token.as_deref(),
                            &name,
                            &address,
                            Some(bearer.as_str()),
                            needs_seat,
                        )
                    }
                },
                move |answer| match answer {
                    Ok(()) => {
                        load_mcp(&pane);
                        say(
                            &pane.status,
                            &format!("{name} is added. {RESTART_NOTE}"),
                            false,
                        );
                    }
                    Err(end) => say(
                        &pane.status,
                        &whelk_server_client::sentence_for_end(&end),
                        true,
                    ),
                },
            );
        });
    }
    form.append(&id);
    form.append(&url);
    form.append(&bearer);
    form.append(&seats);
    form.append(&add);
    form
}

pub fn present_store(app: &Rc<App>, parent: &gtk4::Window) {
    let Some(server) = app.hubs().into_iter().next() else {
        return;
    };
    let base_url = server.base_url.clone();
    let token = whelk_record::key::server_key(&server.id).ok().flatten();
    let body = page();
    let status = line("Reading the plugin store\u{2026}", false);
    let window = window_with(parent, "Plugin store", &body, &status);
    let pane = StorePane {
        base_url,
        token,
        body,
        status,
    };
    load_store(&pane);
    window.present();
}

#[derive(Clone)]
struct StorePane {
    base_url: String,
    token: Option<String>,
    body: gtk4::Box,
    status: gtk4::Label,
}

fn load_store(pane: &StorePane) {
    let (base_url, token) = (pane.base_url.clone(), pane.token.clone());
    let pane = pane.clone();
    run(
        move || setup::plugin_catalog(&base_url, token.as_deref()),
        move |plugins| {
            clear(&pane.body);
            match plugins {
                Ok(plugins) if plugins.is_empty() => {
                    say(&pane.status, "", false);
                    pane.body
                        .append(&line("No plugins are in the catalog.", false));
                }
                Ok(plugins) => {
                    say(&pane.status, "", false);
                    for plugin in &plugins {
                        pane.body.append(&store_row(&pane, plugin));
                    }
                }
                Err(end) => {
                    say(
                        &pane.status,
                        &whelk_server_client::sentence_for_end(&end),
                        true,
                    );
                    let retry = pane.clone();
                    pane.body.append(&retry_row(move || load_store(&retry)));
                }
            }
        },
    );
}

pub fn store_reaches_line(plugin: &setup::CatalogPlugin) -> String {
    if plugin.reaches.is_empty() {
        "Reaches no third-party host.".to_string()
    } else {
        format!("Reaches: {}", plugin.reaches.join(", "))
    }
}

fn store_row(pane: &StorePane, plugin: &setup::CatalogPlugin) -> gtk4::Box {
    let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    row.add_css_class("whelk-row");
    let text = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
    text.set_hexpand(true);
    let name = gtk4::Label::new(Some(&plugin.name));
    name.set_xalign(0.0);
    let summary = gtk4::Label::new(Some(&plugin.summary));
    summary.add_css_class("whelk-meta");
    summary.set_xalign(0.0);
    summary.set_wrap(true);
    let mut meta = format!("by {}  trust {}", plugin.publisher, plugin.tier);
    if plugin.paid {
        meta.push_str("  needs Enterprise");
    }
    let publisher = gtk4::Label::new(Some(&meta));
    publisher.add_css_class("whelk-meta");
    publisher.set_xalign(0.0);
    let reaches = gtk4::Label::new(Some(&store_reaches_line(plugin)));
    reaches.add_css_class("whelk-meta");
    reaches.set_xalign(0.0);
    reaches.set_wrap(true);
    text.append(&name);
    text.append(&summary);
    text.append(&publisher);
    text.append(&reaches);
    row.append(&text);
    if let Some(badge) = setup::boundary_badge(plugin.boundary.as_deref()) {
        row.append(&boundary_badge(badge));
    }
    let install = !plugin.installed;
    let action = gtk4::Button::with_label(if install { "Install" } else { "Remove" });
    {
        let (pane, id) = (pane.clone(), plugin.id.clone());
        action.connect_clicked(move |_| {
            say(
                &pane.status,
                if install {
                    "Installing\u{2026}"
                } else {
                    "Removing\u{2026}"
                },
                false,
            );
            let (base_url, token, id) = (pane.base_url.clone(), pane.token.clone(), id.clone());
            let pane = pane.clone();
            run(
                move || {
                    if install {
                        setup::install_plugin(&base_url, token.as_deref(), &id)
                    } else {
                        setup::uninstall_plugin(&base_url, token.as_deref(), &id)
                    }
                },
                move |answer| match answer {
                    Ok(_) => {
                        load_store(&pane);
                        say(&pane.status, "Done.", false);
                    }
                    Err(end) => say(
                        &pane.status,
                        &whelk_server_client::sentence_for_end(&end),
                        true,
                    ),
                },
            );
        });
    }
    row.append(&action);
    row
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(setting: &str, secret: bool, value: &str) -> SetupField {
        SetupField {
            setting: setting.to_string(),
            label: setting.to_string(),
            secret,
            placeholder: String::new(),
            choices: Vec::new(),
            set: secret,
            value: value.to_string(),
        }
    }

    #[test]
    fn save_sends_a_secret_only_when_typed_and_a_plain_field_only_when_changed() {
        let inputs = vec![
            (field("A_KEY", true, ""), String::new()),
            (field("B_KEY", true, ""), "typed".to_string()),
            (field("HOST", false, "old"), "old".to_string()),
            (field("PATH_X", false, "old"), "new".to_string()),
        ];
        let sent = changes(&inputs);
        assert_eq!(sent.len(), 2);
        assert_eq!(sent["B_KEY"], "typed");
        assert_eq!(sent["PATH_X"], "new");
    }

    #[test]
    fn check_sends_every_plain_field_and_only_typed_secrets() {
        let inputs = vec![
            (field("A_KEY", true, ""), String::new()),
            (field("HOST", false, "old"), "old".to_string()),
        ];
        let sent = candidate(&inputs);
        assert_eq!(sent.keys().collect::<Vec<_>>(), vec!["HOST"]);
    }

    #[test]
    fn a_brought_plugin_wears_its_boundary_badge_and_an_unknown_one_wears_none() {
        assert_eq!(
            setup::boundary_badge(Some("local")),
            Some("Private by Whelk")
        );
        assert_eq!(
            setup::boundary_badge(Some("your_network")),
            Some("Private by Whelk")
        );
        assert_eq!(setup::boundary_badge(Some("cloud")), Some("cloud"));
        assert_eq!(setup::boundary_badge(None), None);
    }

    #[test]
    fn a_detect_report_names_each_part() {
        let line = detect_line(&setup::BrowserReport {
            browser: Some("/usr/bin/chromium".to_string()),
            node: true,
            safaridriver: false,
        });
        assert_eq!(
            line,
            "Browser found at /usr/bin/chromium. Node: found. safaridriver: missing."
        );
    }

    fn store_plugin(reaches: Vec<String>) -> setup::CatalogPlugin {
        setup::CatalogPlugin {
            id: "searxng".to_string(),
            name: "SearXNG".to_string(),
            summary: "Private web search".to_string(),
            publisher: "Whelk".to_string(),
            boundary: Some("local".to_string()),
            tier: "verified".to_string(),
            license: "apache".to_string(),
            paid: false,
            installed: false,
            enabled: false,
            reaches,
        }
    }

    #[test]
    fn the_store_reaches_line_names_the_hosts_or_says_none() {
        assert_eq!(
            store_reaches_line(&store_plugin(vec!["duckduckgo.com".to_string()])),
            "Reaches: duckduckgo.com"
        );
        assert_eq!(
            store_reaches_line(&store_plugin(vec![])),
            "Reaches no third-party host."
        );
    }
}

pub fn present_memory(parent: &gtk4::Window, base_url: &str, token: &Option<String>) {
    let body = page();
    let status = line("Reading the memories\u{2026}", false);
    let window = window_with(parent, "Memory", &body, &status);
    let pane = MemoryPane {
        base_url: base_url.to_string(),
        token: token.clone(),
        body,
        status,
    };
    load_memory(&pane);
    window.present();
}

#[derive(Clone)]
struct MemoryPane {
    base_url: String,
    token: Option<String>,
    body: gtk4::Box,
    status: gtk4::Label,
}

fn load_memory(pane: &MemoryPane) {
    let (base_url, token) = (pane.base_url.clone(), pane.token.clone());
    let pane = pane.clone();
    run(
        move || setup::memory_entries(&base_url, token.as_deref()),
        move |entries| {
            clear(&pane.body);
            match entries {
                None => {
                    say(&pane.status, "", false);
                    pane.body
                        .append(&line("The operator views memory on the server.", false));
                }
                Some(entries) => draw_memory(&pane, &entries),
            }
        },
    );
}

fn draw_memory(pane: &MemoryPane, entries: &[setup::MemoryEntry]) {
    say(&pane.status, "", false);
    if entries.is_empty() {
        pane.body.append(&line(
            "No memories yet. The agent saves a memory when you ask it to remember something.",
            false,
        ));
        return;
    }
    pane.body.append(&line(
        "Forget removes a memory and anything the agent derived from it.",
        false,
    ));
    for entry in entries {
        pane.body.append(&memory_row(pane, entry));
    }
}

fn memory_meta(entry: &setup::MemoryEntry) -> String {
    let mut parts = vec![format!("#{}", entry.id)];
    if entry.parent_id.is_some() {
        parts.push("derived".to_string());
    }
    if !entry.tags.is_empty() {
        parts.push(
            entry
                .tags
                .iter()
                .map(|tag| format!("#{tag}"))
                .collect::<Vec<_>>()
                .join(" "),
        );
    }
    parts.join("  ")
}

fn memory_row(pane: &MemoryPane, entry: &setup::MemoryEntry) -> gtk4::Box {
    let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    row.add_css_class("whelk-row");
    let text = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
    text.set_hexpand(true);
    let body = gtk4::Label::new(Some(&entry.text));
    body.set_xalign(0.0);
    body.set_wrap(true);
    let meta = gtk4::Label::new(Some(&memory_meta(entry)));
    meta.add_css_class("whelk-meta");
    meta.set_xalign(0.0);
    text.append(&body);
    text.append(&meta);
    row.append(&text);
    let forget = gtk4::Button::with_label("Forget");
    forget.add_css_class("whelk-failure");
    {
        let (pane, id) = (pane.clone(), entry.id);
        forget.connect_clicked(move |_| {
            say(&pane.status, "Forgetting\u{2026}", false);
            let (base_url, token) = (pane.base_url.clone(), pane.token.clone());
            let pane = pane.clone();
            run(
                move || setup::forget_memory(&base_url, token.as_deref(), id),
                move |answer| match answer {
                    Ok(removed) => {
                        load_memory(&pane);
                        let derived = removed.len().saturating_sub(1);
                        let note = if derived == 0 {
                            format!("Forgot memory {id}.")
                        } else {
                            format!("Forgot memory {id} and {derived} derived.")
                        };
                        say(&pane.status, &note, false);
                    }
                    Err(end) => say(
                        &pane.status,
                        &whelk_server_client::sentence_for_end(&end),
                        true,
                    ),
                },
            );
        });
    }
    row.append(&forget);
    row
}

pub fn present_brain(parent: &gtk4::Window, base_url: &str, token: &Option<String>) {
    let body = page();
    let status = line("Reading the org brain\u{2026}", false);
    let window = window_with(parent, "Org brain", &body, &status);
    let pane = BrainPane {
        base_url: base_url.to_string(),
        token: token.clone(),
        body,
        status,
    };
    load_brain(&pane);
    window.present();
}

#[derive(Clone)]
struct BrainPane {
    base_url: String,
    token: Option<String>,
    body: gtk4::Box,
    status: gtk4::Label,
}

fn load_brain(pane: &BrainPane) {
    let (base_url, token) = (pane.base_url.clone(), pane.token.clone());
    let pane = pane.clone();
    run(
        move || setup::brain_episodes(&base_url, token.as_deref()),
        move |episodes| {
            clear(&pane.body);
            match episodes {
                None => {
                    say(&pane.status, "", false);
                    pane.body
                        .append(&line("No org brain is configured on this server.", false));
                }
                Some(episodes) => draw_brain(&pane, &episodes),
            }
        },
    );
}

fn draw_brain(pane: &BrainPane, episodes: &[setup::BrainEpisode]) {
    say(&pane.status, "", false);
    if episodes.is_empty() {
        pane.body
            .append(&line("No memories in the org brain yet.", false));
        return;
    }
    pane.body.append(&line(
        "These memories live on this server and everyone on it shares them. Forget removes a memory for everyone, and you cannot undo it.",
        false,
    ));
    for episode in episodes {
        pane.body.append(&brain_row(pane, episode));
    }
}

fn brain_row(pane: &BrainPane, episode: &setup::BrainEpisode) -> gtk4::Box {
    let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    row.add_css_class("whelk-row");
    let text = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
    text.set_hexpand(true);
    let body = gtk4::Label::new(Some(&episode.text));
    body.set_xalign(0.0);
    body.set_wrap(true);
    text.append(&body);
    if !episode.label.is_empty() {
        let meta = gtk4::Label::new(Some(&episode.label));
        meta.add_css_class("whelk-meta");
        meta.set_xalign(0.0);
        text.append(&meta);
    }
    row.append(&text);
    let forget = gtk4::Button::with_label("Forget");
    forget.add_css_class("whelk-failure");
    {
        let (pane, uuid) = (pane.clone(), episode.uuid.clone());
        forget.connect_clicked(move |button| {
            let Some(parent) = button.root().and_downcast::<gtk4::Window>() else {
                return;
            };
            confirm_forget_brain(&parent, &pane, &uuid);
        });
    }
    row.append(&forget);
    row
}

fn confirm_forget_brain(parent: &gtk4::Window, pane: &BrainPane, uuid: &str) {
    let dialog = adw::MessageDialog::new(
        Some(parent),
        Some("Forget this memory for everyone?"),
        Some("This removes the memory from the org brain for everyone on this server. You cannot undo it."),
    );
    dialog.add_response("cancel", "Cancel");
    dialog.add_response("forget", "Forget");
    dialog.set_response_appearance("forget", adw::ResponseAppearance::Destructive);
    dialog.set_default_response(Some("cancel"));
    dialog.set_close_response("cancel");
    let (pane, uuid) = (pane.clone(), uuid.to_string());
    dialog.connect_response(None, move |_, response| {
        if response != "forget" {
            return;
        }
        say(&pane.status, "Forgetting\u{2026}", false);
        let (base_url, token, uuid) = (pane.base_url.clone(), pane.token.clone(), uuid.clone());
        let pane = pane.clone();
        run(
            move || setup::forget_brain_episode(&base_url, token.as_deref(), &uuid),
            move |answer| match answer {
                Ok(message) => {
                    load_brain(&pane);
                    let note = if message.is_empty() {
                        "Forgot the memory from the org brain.".to_string()
                    } else {
                        message
                    };
                    say(&pane.status, &note, false);
                }
                Err(end) => say(
                    &pane.status,
                    &whelk_server_client::sentence_for_end(&end),
                    true,
                ),
            },
        );
    });
    dialog.present();
}
