use std::cell::RefCell;
use std::rc::Rc;

use gtk4::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::*;

use crate::theme::{Appearance, AppearanceExt};
use crate::window::App;
use whelk_core::diff_palette::diff_palette_label;
use whelk_core::link::LinkSettingsSection;

pub const APPEARANCE_KEY: &str = whelk_core::appearance::APPEARANCE_KEY;
pub const DIFF_PALETTE_KEY: &str = whelk_core::diff_palette::DIFF_PALETTE_KEY;
pub const UNIT_SYSTEM_KEY: &str = whelk_core::unit_system::UNIT_SYSTEM_KEY;

pub use whelk_record::store::DEFAULT_SYSTEM_PROMPT_KEY;

/// The settings categories, in the same order and with the same raw tags as
/// the Apple client, so the four things a person configures stay distinct: the
/// server you run, where inference happens, which model answers, and the agent
/// that does Work.
const CATEGORIES: &[(&str, &str)] = &[
    ("whelkServer", "Whelk Server"),
    ("inference", "Inference"),
    ("models", "Models"),
    ("agents", "Agents"),
    ("presets", "Presets"),
    ("devices", "Devices & Sync"),
    ("dataPrivacy", "Privacy & Data"),
    ("appearance", "Appearance"),
    ("about", "About"),
];

fn category_for(section: LinkSettingsSection) -> &'static str {
    match section {
        LinkSettingsSection::Server => "whelkServer",
        LinkSettingsSection::Sync => "devices",
        LinkSettingsSection::Appearance => "appearance",
        LinkSettingsSection::Privacy => "dataPrivacy",
    }
}

fn title_for(tag: &str) -> &'static str {
    CATEGORIES
        .iter()
        .find(|(t, _)| *t == tag)
        .map(|(_, title)| *title)
        .unwrap_or("Settings")
}

pub fn present(app: &Rc<App>, parent: &adw::ApplicationWindow) {
    present_at(app, parent, None);
}

const RAIL_WIDE: i32 = 216;
const RAIL_NARROW: i32 = 56;

fn symbol_for(tag: &str) -> &'static str {
    match tag {
        "whelkServer" => "network-server-symbolic",
        "inference" => "network-transmit-receive-symbolic",
        "models" => "view-list-symbolic",
        "agents" => "folder-new-symbolic",
        "presets" => "view-paged-symbolic",
        "devices" => "network-workgroup-symbolic",
        "dataPrivacy" => "security-high-symbolic",
        "appearance" => "applications-graphics-symbolic",
        "about" => "help-about-symbolic",
        _ => "preferences-system-symbolic",
    }
}

fn category_index(tag: &str) -> usize {
    CATEGORIES.iter().position(|(t, _)| *t == tag).unwrap_or(0)
}

struct RailRow {
    row: gtk4::ListBoxRow,
    content: gtk4::Box,
    label: gtk4::Label,
    title: &'static str,
}

fn rail_row(icon: &str, title: &'static str) -> RailRow {
    let content = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
    content.set_margin_top(2);
    content.set_margin_bottom(2);

    let image = gtk4::Image::from_icon_name(icon);
    image.add_css_class("whelk-accent-glyph");
    content.append(&image);

    let label = gtk4::Label::new(Some(title));
    label.add_css_class("whelk-prose");
    label.set_xalign(0.0);
    label.set_hexpand(true);
    content.append(&label);

    let row = gtk4::ListBoxRow::new();
    row.add_css_class("whelk-row");
    row.set_child(Some(&content));

    RailRow {
        row,
        content,
        label,
        title,
    }
}

fn apply_rail_collapse(
    rows: &[RailRow],
    rail_column: &gtk4::Box,
    toggle: &gtk4::Button,
    collapsed: bool,
) {
    rail_column.set_size_request(if collapsed { RAIL_NARROW } else { RAIL_WIDE }, -1);
    for row in rows {
        row.label.set_visible(!collapsed);
        row.content.set_halign(if collapsed {
            gtk4::Align::Center
        } else {
            gtk4::Align::Fill
        });
        row.row.set_tooltip_text(collapsed.then_some(row.title));
    }
    toggle.set_icon_name(if collapsed {
        "go-next-symbolic"
    } else {
        "go-previous-symbolic"
    });
    let hint = if collapsed {
        "Expand the sidebar"
    } else {
        "Collapse the sidebar to icons"
    };
    toggle.set_tooltip_text(Some(hint));
    toggle.update_property(&[gtk4::accessible::Property::Label(hint)]);
    toggle.set_halign(if collapsed {
        gtk4::Align::Center
    } else {
        gtk4::Align::End
    });
}

pub fn present_at(
    app: &Rc<App>,
    parent: &adw::ApplicationWindow,
    section: Option<LinkSettingsSection>,
) {
    let window = adw::Window::builder()
        .transient_for(parent)
        .modal(true)
        .title("Settings")
        .default_width(680)
        .default_height(600)
        .build();

    // The prompt field lives in the Agents page. Hold it so the window flushes
    // its pending write when it closes, whichever page is open.
    let prompt_holder: Rc<RefCell<Option<PromptField>>> = Rc::default();

    // Build every category body once. Only one is parented at a time.
    let bodies: Rc<Vec<gtk4::Widget>> = Rc::new(
        CATEGORIES
            .iter()
            .map(|(tag, _)| build_body(app, tag, &prompt_holder))
            .collect(),
    );

    let detail_bin = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
    detail_bin.add_css_class("whelk-content");
    detail_bin.set_margin_top(20);
    detail_bin.set_margin_bottom(20);
    detail_bin.set_margin_start(24);
    detail_bin.set_margin_end(24);

    let detail_scroll = gtk4::ScrolledWindow::new();
    detail_scroll.set_child(Some(&detail_bin));
    detail_scroll.set_vexpand(true);
    detail_scroll.set_hexpand(true);

    let rail_list = gtk4::ListBox::new();
    rail_list.add_css_class("whelk-sidebar");
    rail_list.add_css_class("whelk-list");
    rail_list.set_selection_mode(gtk4::SelectionMode::Single);

    let rows: Rc<Vec<RailRow>> = Rc::new(
        CATEGORIES
            .iter()
            .map(|(tag, _)| {
                let tag = *tag;
                let row = rail_row(symbol_for(tag), title_for(tag));
                rail_list.append(&row.row);
                row
            })
            .collect(),
    );

    let rail_scroll = gtk4::ScrolledWindow::new();
    rail_scroll.set_child(Some(&rail_list));
    rail_scroll.set_vexpand(true);
    rail_scroll.set_policy(gtk4::PolicyType::Never, gtk4::PolicyType::Automatic);

    let rail_column = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    rail_column.add_css_class("whelk-sidebar");
    rail_column.set_size_request(RAIL_WIDE, -1);
    rail_column.append(&rail_scroll);
    rail_column.append(&gtk4::Separator::new(gtk4::Orientation::Horizontal));

    let rail_toggle = gtk4::Button::from_icon_name("go-previous-symbolic");
    rail_toggle.add_css_class("flat");
    rail_toggle.add_css_class("whelk-accent-glyph");
    rail_toggle.set_margin_top(6);
    rail_toggle.set_margin_bottom(6);
    rail_toggle.set_margin_start(6);
    rail_toggle.set_margin_end(6);
    rail_toggle.set_halign(gtk4::Align::End);
    rail_toggle.set_tooltip_text(Some("Collapse the sidebar to icons"));
    rail_toggle.update_property(&[gtk4::accessible::Property::Label(
        "Collapse the sidebar to icons",
    )]);
    rail_column.append(&rail_toggle);

    let show: Rc<dyn Fn(usize)> = {
        let detail_bin = detail_bin.clone();
        let bodies = bodies.clone();
        Rc::new(move |index: usize| {
            while let Some(child) = detail_bin.first_child() {
                detail_bin.remove(&child);
            }
            if let Some(body) = bodies.get(index) {
                detail_bin.append(body);
            }
        })
    };

    {
        let show = show.clone();
        rail_list.connect_row_selected(move |_, row| {
            if let Some(row) = row {
                show(row.index() as usize);
            }
        });
    }

    let collapsed = Rc::new(std::cell::Cell::new(false));
    {
        let (rows, rail_column, collapsed) = (rows.clone(), rail_column.clone(), collapsed.clone());
        rail_toggle.connect_clicked(move |button| {
            let next = !collapsed.get();
            collapsed.set(next);
            apply_rail_collapse(&rows, &rail_column, button, next);
        });
    }

    let split = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
    split.set_vexpand(true);
    split.append(&rail_column);
    split.append(&detail_scroll);

    let outer = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    outer.append(&adw::HeaderBar::new());
    outer.append(&split);
    window.set_content(Some(&outer));

    let start = section
        .map(|section| category_index(category_for(section)))
        .unwrap_or(0);
    rail_list.select_row(rail_list.row_at_index(start as i32).as_ref());

    window.connect_close_request(move |_| {
        if let Some(field) = prompt_holder.borrow().as_ref() {
            field.flush();
        }
        gtk4::glib::Propagation::Proceed
    });
    window.present();
}

fn build_body(
    app: &Rc<App>,
    tag: &str,
    prompt_holder: &Rc<RefCell<Option<PromptField>>>,
) -> gtk4::Widget {
    let body = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
    match tag {
        "whelkServer" => whelk_server_body(app, &body),
        "inference" => inference_body(app, &body),
        "models" => models_body(&body),
        "agents" => agents_body(app, &body, prompt_holder),
        "presets" => body.append(&crate::presets_section::section(app)),
        "devices" => devices_body(app, &body),
        "dataPrivacy" => privacy_body(app, &body),
        "appearance" => appearance_body(app, &body),
        "about" => about_body(&body),
        _ => {}
    }
    body.upcast()
}

fn whelk_server_body(app: &Rc<App>, body: &gtk4::Box) {
    body.append(&header_with_help(
        "Whelk Server",
        Some(
            "A server you run. It answers chat, runs Work in its workspace, and serves its own \
             models. A server is a choice, not a requirement.",
        ),
    ));

    let policy = app.team_policy();
    let sections = servers_sections(app.all_servers(), policy.lock_servers);

    let whelk: Vec<_> = sections
        .personal
        .iter()
        .filter(|server| server_category(&server.kind) == "whelkServer")
        .collect();
    if whelk.is_empty() && sections.shared_by_team.is_empty() && sections.can_add {
        body.append(&note("No Whelk Server yet. Add one below."));
    }
    for server in whelk {
        append_server_row(body, server);
    }

    for (team, rows) in &sections.shared_by_team {
        body.append(&group_label(&format!("Shared by {team}")));
        for server in rows {
            append_server_row(body, server);
        }
    }

    if sections.can_add {
        body.append(&add_button(app, "Add a Whelk Server"));
    } else {
        body.append(&note(&app.servers_locked_note()));
    }

    if !app.hubs().is_empty() {
        body.append(&header_with_help(
            "This server",
            Some(
                "Health shows whether your server answers, which model is ready, and the disk the \
                 models use. Connectors and tools set what Work may reach, each off until you turn \
                 it on. A partner grant lets another app run inference on your server.",
            ),
        ));
        body.append(&tool_button(
            app,
            "Server health and models",
            |app, window| {
                crate::health_view::present(app, window.upcast_ref());
            },
        ));
        body.append(&tool_button(app, "Review tools", |app, window| {
            crate::tools_view::present(app, window.upcast_ref());
        }));
        body.append(&tool_button(app, "Connectors", |app, window| {
            crate::connectors_view::present(app, window.upcast_ref());
        }));
        body.append(&tool_button(app, "Agents", |app, window| {
            crate::agents_view::present(app, window.upcast_ref());
        }));
        body.append(&tool_button(app, "Run traces", |app, window| {
            crate::traces_view::present(app, window.upcast_ref());
        }));
        body.append(&tool_button(app, "MCP servers", |app, window| {
            crate::connectors_view::present_mcp(app, window.upcast_ref());
        }));
        body.append(&tool_button(app, "Plugin store", |app, window| {
            crate::connectors_view::present_store(app, window.upcast_ref());
        }));
        body.append(&tool_button(app, "Approve a partner app", |app, window| {
            crate::approve_partner_view::present(app, window.upcast_ref());
        }));
    }

    body.append(&header_with_help("Share", None));
    body.append(&note(
        "This client does not open or make whelk://share links yet. Paste what a link carries \
         instead. The Apple and Android apps share a roster in one scan.",
    ));
}

fn inference_body(app: &Rc<App>, body: &gtk4::Box) {
    body.append(&header_with_help(
        "Inference",
        Some(
            "Where answers are computed: a runtime you run or a cloud provider, a direct path with \
             no server between. Its models appear in the same picker.",
        ),
    ));

    let policy = app.team_policy();
    let sections = servers_sections(app.all_servers(), policy.lock_servers);
    let inference: Vec<_> = sections
        .personal
        .iter()
        .filter(|server| server_category(&server.kind) == "inference")
        .collect();
    if inference.is_empty() && sections.can_add {
        body.append(&note("No inference source yet. Add one below."));
    }
    for server in inference {
        append_server_row(body, server);
    }
    if sections.can_add {
        body.append(&add_button(app, "Add a source"));
    } else {
        body.append(&note(&app.servers_locked_note()));
    }
    if let Some(cloud_off) = whelk_server_client::managed_policy::cloud_notice(&policy) {
        body.append(&note(&cloud_off));
    }

    body.append(&header_with_help("Image generation", None));
    body.append(&note(
        "Not here yet. The Apple and Android apps can name a server that makes images from a \
         prompt. This client sends text turns only.",
    ));
}

fn models_body(body: &gtk4::Box) {
    body.append(&header_with_help(
        "Which model answers",
        Some("Pick the model a chat uses. A Whelk Server can route each task for you."),
    ));
    body.append(&note(
        "On a Whelk Server with no model pinned, each chat turn is classified into general, \
         code or research, and the turn routes to whelk/general, whelk/code or whelk/research so \
         the server answers it with the right model. Pin a model to override. Turn on research \
         for a chat with /research to route its turns to the research model.",
    ));
}

fn agents_body(app: &Rc<App>, body: &gtk4::Box, prompt_holder: &Rc<RefCell<Option<PromptField>>>) {
    body.append(&header_with_help(
        "Where Work runs",
        Some("The backend that runs the agent: a Whelk Server, opencode, or pi over SSH."),
    ));

    let policy = app.team_policy();
    let sections = servers_sections(app.all_servers(), policy.lock_servers);
    let agents: Vec<_> = sections
        .personal
        .iter()
        .filter(|server| server_category(&server.kind) == "agents")
        .collect();
    if agents.is_empty() && sections.can_add {
        body.append(&note("No Work backend yet. Add one below."));
    }
    for server in agents {
        append_server_row(body, server);
    }
    if sections.can_add {
        body.append(&add_button(app, "Add a Work backend"));
    } else {
        body.append(&note(&app.servers_locked_note()));
    }

    let failure = gtk4::Label::new(None);
    failure.add_css_class("whelk-failure");
    failure.set_wrap(true);
    failure.set_xalign(0.0);
    failure.set_visible(false);

    body.append(&header_with_help(
        "Starting instructions",
        Some(
            "Empty by default. Each new conversation starts with this text, until it names a \
             prompt of its own. A project adds its standing context in front.",
        ),
    ));
    let prompt_field = default_prompt_field(app, &failure);
    body.append(&prompt_field.view);
    body.append(&failure);
    *prompt_holder.borrow_mut() = Some(prompt_field);
}

fn devices_body(app: &Rc<App>, body: &gtk4::Box) {
    body.append(&group_label(crate::overlay_view::HEADING));
    body.append(&crate::overlay_view::section(app));

    body.append(&group_label(crate::sync_view::HEADING));
    body.append(&crate::sync_view::section(app));

    body.append(&group_label("Server seat"));
    body.append(&crate::seat_view::section(app));

    body.append(&group_label("Terminal"));
    body.append(&terminal_rows());
}

fn privacy_body(app: &Rc<App>, body: &gtk4::Box) {
    body.append(&group_label(crate::archive_view::HEADING));
    body.append(&crate::archive_view::section(app));

    if let Some(retention) =
        whelk_server_client::managed_policy::retention_notice(&app.team_policy())
    {
        body.append(&header_with_help("Keep conversations", None));
        body.append(&note(&retention));
    }

    body.append(&header_with_help("Privacy", None));
    body.append(&private_by_whelk_badge());
    for claim in [
        "Whelk needs no account to run and sends no telemetry.",
        "It talks only to the endpoints you configure, and to nothing else.",
        "Your conversations stay on this machine, encrypted at rest, keyed from \
         your login keyring. If you turn on sync, your server holds an encrypted copy \
         it cannot read.",
        "A cloud provider is an opt-in choice and is badged wherever it answers.",
    ] {
        body.append(&note(claim));
    }
}

fn appearance_body(app: &Rc<App>, body: &gtk4::Box) {
    let failure = gtk4::Label::new(None);
    failure.add_css_class("whelk-failure");
    failure.set_wrap(true);
    failure.set_xalign(0.0);
    failure.set_visible(false);

    body.append(&header_with_help(
        "Appearance",
        Some("Appearance follows the system until you choose light or dark."),
    ));
    body.append(&appearance_rows(app, &failure));
    body.append(&header_with_help(
        "Diff colors",
        Some("The diff colors apply across the app."),
    ));
    body.append(&diff_palette_rows(app, &failure));
    body.append(&header_with_help(
        "Units",
        Some("Units follow the system locale until you choose metric or imperial."),
    ));
    body.append(&unit_system_rows(app, &failure));
    body.append(&failure);
}

fn unit_label(system: whelk_core::unit_system::UnitSystem) -> &'static str {
    match system {
        whelk_core::unit_system::UnitSystem::System => "Automatic",
        whelk_core::unit_system::UnitSystem::Metric => "Metric",
        whelk_core::unit_system::UnitSystem::Imperial => "Imperial",
    }
}

fn unit_system_rows(app: &Rc<App>, failure: &gtk4::Label) -> gtk4::Box {
    use whelk_core::unit_system::UnitSystem;
    let stored = app.setting(UNIT_SYSTEM_KEY).unwrap_or_default();
    let current = whelk_core::unit_system::unit_system_from_wire(stored);
    let (app, failure) = (app.clone(), failure.clone());
    choice_rows(
        &[UnitSystem::System, UnitSystem::Metric, UnitSystem::Imperial],
        current,
        unit_label,
        move |choice| {
            let wire = whelk_core::unit_system::unit_system_wire(choice);
            match app.set_setting(UNIT_SYSTEM_KEY, &wire) {
                Ok(()) => failure.set_visible(false),
                Err(error) => report(
                    &failure,
                    &error.to_string(),
                    "The units change now and go back to what they were the next time \
                 Whelk starts.",
                ),
            }
            whelk_server_client::apply_unit_system(Some(wire));
        },
    )
}

fn about_body(body: &gtk4::Box) {
    body.append(&group_label("About"));
    let version = gtk4::Label::new(Some(&format!(
        // lint-copy: not-user-facing a version string
        "Whelk {} · whelk-core {}",
        env!("CARGO_PKG_VERSION"),
        whelk_core::version()
    )));
    version.add_css_class("whelk-mono");
    version.set_xalign(0.0);
    version.set_selectable(true);
    body.append(&version);
    body.append(&note("Documentation and help are at getwhelk.com/docs."));

    body.append(&group_label(whelk_core::platform::NOT_ON_THIS_PLATFORM));
    body.append(&not_on_this_platform_rows());
}

fn add_button(app: &Rc<App>, label: &str) -> gtk4::Button {
    let button = gtk4::Button::with_label(label);
    let app = app.clone();
    button.connect_clicked(move |button| {
        let Some(window) = button.root().and_downcast::<adw::ApplicationWindow>() else {
            return;
        };
        crate::add_server_view::present(&app, &window);
    });
    button
}

fn tool_button(
    app: &Rc<App>,
    label: &str,
    present: fn(&Rc<App>, adw::ApplicationWindow),
) -> gtk4::Button {
    let button = gtk4::Button::with_label(label);
    let app = app.clone();
    button.connect_clicked(move |button| {
        let Some(window) = button.root().and_downcast::<adw::ApplicationWindow>() else {
            return;
        };
        present(&app, window);
    });
    button
}

fn help_button(text: &str) -> gtk4::MenuButton {
    let label = gtk4::Label::new(Some(text));
    label.add_css_class("whelk-prose");
    label.set_wrap(true);
    label.set_xalign(0.0);
    label.set_max_width_chars(44);
    label.set_margin_top(10);
    label.set_margin_bottom(10);
    label.set_margin_start(12);
    label.set_margin_end(12);

    let popover = gtk4::Popover::new();
    popover.set_child(Some(&label));

    let button = gtk4::MenuButton::new();
    button.set_icon_name("help-about-symbolic");
    button.add_css_class("flat");
    button.set_valign(gtk4::Align::Center);
    button.set_popover(Some(&popover));
    button.update_property(&[gtk4::accessible::Property::Label("More information")]);
    button
}

fn header_with_help(text: &str, help: Option<&str>) -> gtk4::Box {
    let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let label = group_label(text);
    label.set_hexpand(true);
    row.append(&label);
    if let Some(help) = help {
        row.append(&help_button(help));
    }
    row
}

fn appearance_rows(app: &Rc<App>, failure: &gtk4::Label) -> gtk4::Box {
    let stored = app.setting(APPEARANCE_KEY).unwrap_or_default();
    let current = Appearance::from_wire(stored.as_deref());
    let (app, failure) = (app.clone(), failure.clone());
    choice_rows(
        &Appearance::all(),
        current,
        Appearance::label,
        move |choice| {
            match app.set_setting(APPEARANCE_KEY, &choice.wire()) {
                Ok(()) => failure.set_visible(false),
                Err(error) => report(
                    &failure,
                    &error.to_string(),
                    "The appearance changes now and goes back to what it was the next time \
                 Whelk starts.",
                ),
            }
            crate::theme::apply_appearance(choice);
        },
    )
}

fn diff_palette_rows(app: &Rc<App>, failure: &gtk4::Label) -> gtk4::Box {
    let stored = app.setting(DIFF_PALETTE_KEY).unwrap_or_default();
    let current = whelk_core::diff_palette::diff_palette_from_wire(stored);
    let (app, failure) = (app.clone(), failure.clone());
    let all = whelk_core::diff_palette::ALL_DIFF_PALETTES;
    choice_rows(&all, current, diff_palette_label, move |palette| {
        let wire = whelk_core::diff_palette::diff_palette_wire(palette);
        match app.set_setting(DIFF_PALETTE_KEY, &wire) {
            Ok(()) => failure.set_visible(false),
            Err(error) => report(
                &failure,
                &error.to_string(),
                "The diff colors change now and go back to what they were the next time \
                 Whelk starts.",
            ),
        }
        crate::theme::apply_diff_palette(Some(wire));
    })
}

fn choice_rows<T: Copy + PartialEq + 'static>(
    choices: &[T],
    current: T,
    label: fn(T) -> &'static str,
    pick: impl Fn(T) + Clone + 'static,
) -> gtk4::Box {
    let group = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
    let mut first: Option<gtk4::CheckButton> = None;
    for &choice in choices {
        let button = gtk4::CheckButton::with_label(label(choice));
        match &first {
            Some(first) => button.set_group(Some(first)),
            None => first = Some(button.clone()),
        }
        button.set_active(choice == current);
        let pick = pick.clone();
        button.connect_toggled(move |button| {
            if button.is_active() {
                pick(choice);
            }
        });
        group.append(&button);
    }
    group
}

fn default_prompt_field(app: &Rc<App>, failure: &gtk4::Label) -> PromptField {
    let view = gtk4::TextView::new();
    view.set_wrap_mode(gtk4::WrapMode::Word);
    view.add_css_class("whelk-field");
    view.set_size_request(-1, 96);

    let stored = app
        .setting(DEFAULT_SYSTEM_PROMPT_KEY)
        .unwrap_or_default()
        .unwrap_or_default();
    view.buffer().set_text(&stored);

    let pending: Rc<std::cell::RefCell<Option<gtk4::glib::SourceId>>> =
        Rc::new(std::cell::RefCell::new(None));
    let held_app = app.clone();
    let held_pending = pending.clone();
    let held_failure = failure.clone();
    view.buffer().connect_changed(move |buffer| {
        if let Some(source) = held_pending.borrow_mut().take() {
            source.remove();
        }
        let text = buffer
            .text(&buffer.start_iter(), &buffer.end_iter(), false)
            .to_string();
        let (app, pending_inner, failure) =
            (held_app.clone(), held_pending.clone(), held_failure.clone());
        let source =
            gtk4::glib::timeout_add_local_once(std::time::Duration::from_millis(400), move || {
                pending_inner.borrow_mut().take();
                write_prompt(&app, &failure, &text);
            });
        *held_pending.borrow_mut() = Some(source);
    });
    PromptField {
        view,
        pending,
        app: app.clone(),
        failure: failure.clone(),
    }
}

fn write_prompt(app: &Rc<App>, failure: &gtk4::Label, text: &str) {
    match app.set_setting(DEFAULT_SYSTEM_PROMPT_KEY, text) {
        Ok(()) => failure.set_visible(false),
        Err(error) => report(
            failure,
            &error.to_string(),
            "What is in the box is not stored, so it is gone when this window closes.",
        ),
    }
}

fn report(failure: &gtk4::Label, mechanism: &str, consequence: &str) {
    failure.set_text(&format!("{mechanism} {consequence}"));
    failure.set_visible(true);
}

struct PromptField {
    view: gtk4::TextView,
    pending: Rc<std::cell::RefCell<Option<gtk4::glib::SourceId>>>,
    app: Rc<App>,
    failure: gtk4::Label,
}

impl PromptField {
    fn flush(&self) {
        if let Some(source) = self.pending.borrow_mut().take() {
            source.remove();
        }
        let buffer = self.view.buffer();
        let text = buffer
            .text(&buffer.start_iter(), &buffer.end_iter(), false)
            .to_string();
        write_prompt(&self.app, &self.failure, &text);
    }
}

fn private_by_whelk_badge() -> gtk4::Box {
    let badge = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    badge.add_css_class("whelk-badge");
    badge.set_halign(gtk4::Align::Start);
    badge.append(&crate::setup_view::mark_area(
        16,
        whelk_core::mark::MarkForm::Reduced,
    ));
    let label = gtk4::Label::new(Some("Private by Whelk"));
    label.add_css_class("whelk-badge-label");
    badge.append(&label);
    badge.update_property(&[gtk4::accessible::Property::Label("Private by Whelk")]);
    badge
}

fn group_label(text: &str) -> gtk4::Label {
    let label = gtk4::Label::new(Some(&text.to_uppercase()));
    label.add_css_class("whelk-label");
    label.set_xalign(0.0);
    label.set_margin_top(8);
    label
}

pub(crate) fn bundled_terminal_client() -> Option<std::path::PathBuf> {
    let appdir = std::env::var("APPDIR").ok()?;
    let binary = std::path::PathBuf::from(appdir).join("usr/bin/whelk-tui");
    binary.is_file().then_some(binary)
}

pub(crate) fn install_command(binary: &std::path::Path) -> String {
    let quoted = format!("'{}'", binary.display().to_string().replace('\'', "'\\''"));
    format!("sudo install -Dm755 {quoted} /usr/local/bin/whelk")
}

fn terminal_rows() -> gtk4::Box {
    let group = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
    match bundled_terminal_client() {
        Some(binary) => {
            let command = install_command(&binary);
            group.append(&note(
                "This copy of Whelk carries the terminal client. Run the command while Whelk is \
                 open: the image is mounted for as long as it runs, so the file has to be copied \
                 out rather than linked to. The terminal client keeps its own record on this \
                 machine.",
            ));
            let code = gtk4::Label::new(Some(&command));
            code.add_css_class("whelk-code");
            code.set_xalign(0.0);
            code.set_wrap(true);
            code.set_selectable(true);
            group.append(&code);
            let button = gtk4::Button::with_label("Copy the command");
            button.connect_clicked(move |button| {
                button.display().clipboard().set_text(&command);
                button.set_label("Copied");
            });
            group.append(&button);
        }
        None => {
            group.append(&note(
                "The terminal client is a separate download for this copy of Whelk. It runs on \
                 the same core and keeps its own record on this machine. getwhelk.com/docs has \
                 the command.",
            ));
        }
    }
    group
}

fn not_on_this_platform_rows() -> gtk4::Box {
    let group = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
    group.append(&note(whelk_core::platform::NOT_ON_THIS_PLATFORM_NOTE));
    for exclusion in whelk_core::platform::desktop_exclusions() {
        let title = gtk4::Label::new(Some(exclusion.title));
        title.add_css_class("whelk-label");
        title.set_xalign(0.0);
        title.set_margin_top(4);
        group.append(&title);
        group.append(&note(exclusion.reason));
    }
    group
}

fn server_kind_word(kind: &str) -> &'static str {
    use whelk_record::store::{
        KIND_ACP_DSH, KIND_ANTHROPIC, KIND_ON_DEVICE, KIND_OPENAI_COMPAT, KIND_OPENCODE, KIND_PI,
        KIND_WHELK_HUB,
    };
    match kind {
        KIND_WHELK_HUB => "Whelk Server",
        KIND_ANTHROPIC => "Anthropic, cloud",
        KIND_OPENAI_COMPAT => "Model server",
        KIND_ON_DEVICE => "On-device model",
        KIND_OPENCODE => "opencode",
        KIND_PI => "pi over SSH",
        KIND_ACP_DSH => "DeepSeek Harness",
        _ => "Server",
    }
}

fn server_order_rank(kind: &str) -> u8 {
    use whelk_record::store::{
        KIND_ACP_DSH, KIND_ANTHROPIC, KIND_ON_DEVICE, KIND_OPENAI_COMPAT, KIND_OPENCODE, KIND_PI,
        KIND_WHELK_HUB,
    };
    match kind {
        KIND_WHELK_HUB => 0,
        KIND_ANTHROPIC | KIND_OPENAI_COMPAT | KIND_ON_DEVICE => 1,
        KIND_OPENCODE | KIND_PI => 2,
        KIND_ACP_DSH => 3,
        _ => 4,
    }
}

struct ServersSections {
    personal: Vec<whelk_record::store::Server>,
    shared_by_team: Vec<(String, Vec<whelk_record::store::Server>)>,
    can_add: bool,
}

fn servers_sections(servers: Vec<whelk_record::store::Server>, locked: bool) -> ServersSections {
    let mut personal: Vec<whelk_record::store::Server> = servers
        .iter()
        .filter(|server| server.shared_from.is_none())
        .cloned()
        .collect();
    personal.sort_by_key(|server| server_order_rank(&server.kind));

    let mut by_team: std::collections::BTreeMap<String, Vec<whelk_record::store::Server>> =
        std::collections::BTreeMap::new();
    for server in servers {
        if let Some(team) = server.shared_from.clone() {
            by_team.entry(team).or_default().push(server);
        }
    }
    let shared_by_team = by_team
        .into_iter()
        .map(|(team, mut rows)| {
            rows.sort_by_key(|server| server_order_rank(&server.kind));
            (team, rows)
        })
        .collect();

    ServersSections {
        personal,
        shared_by_team,
        can_add: !locked,
    }
}

/// The category a server kind belongs to: the Whelk Server you run, an
/// inference source, or an agent (Work) backend. Matches the Apple split so a
/// kind reads the same on every client.
fn server_category(kind: &str) -> &'static str {
    match server_order_rank(kind) {
        0 => "whelkServer",
        1 => "inference",
        _ => "agents",
    }
}

pub(crate) fn roster_locked_note(set_by: Option<&str>) -> String {
    match set_by.map(str::trim).filter(|who| !who.is_empty()) {
        Some(who) => format!(
            "{who} shared these servers and asked that they stay fixed, so they can't be \
             changed here. This is a shared setting rather than a lock: it keeps everyone \
             pointed at the same machines."
        ),
        None => "These servers were set by a shared pairing code, so they can't be changed \
                 here. This is a shared setting rather than a lock: it keeps everyone pointed \
                 at the same machines."
            .to_string(),
    }
}

fn append_server_row(group: &gtk4::Box, server: &whelk_record::store::Server) {
    let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let name = gtk4::Label::new(Some(&server.name));
    name.add_css_class("whelk-label");
    name.set_xalign(0.0);
    row.append(&name);
    let kind = gtk4::Label::new(Some(server_kind_word(&server.kind)));
    kind.add_css_class("whelk-prose");
    kind.set_xalign(0.0);
    row.append(&kind);
    group.append(&row);
    if server.kind == whelk_record::store::KIND_WHELK_HUB {
        let address = gtk4::Label::new(Some(&server.base_url));
        address.add_css_class("whelk-mono");
        address.set_xalign(0.0);
        address.set_selectable(true);
        group.append(&address);
    }
    if let Some(warning) = whelk_server_client::exposure::warning_for(&server.base_url) {
        let warning = note(warning);
        warning.add_css_class("whelk-failure");
        group.append(&warning);
    }
    if whelk_core::server_kind::is_chat_backend(&server.kind)
        && server.kind != whelk_record::store::KIND_ON_DEVICE
        && server.cached_models().is_empty()
    {
        let badge = note("No model yet. Open it and test the connection to load its models.");
        group.append(&badge);
    }
}

fn note(text: &str) -> gtk4::Label {
    let label = gtk4::Label::new(Some(text));
    label.add_css_class("whelk-prose");
    label.set_xalign(0.0);
    label.set_wrap(true);
    label
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_command_copies_out_rather_than_linking_into_a_mount_that_dies() {
        let command = install_command(std::path::Path::new("/tmp/.mount_abc/usr/bin/whelk-tui"));
        assert!(
            command.starts_with("sudo install -Dm755 "),
            "an AppImage mounts at a fresh path per run, so a symlink into it dies with the \
             process: {command}"
        );
        assert!(command.ends_with(" /usr/local/bin/whelk"));
    }

    #[test]
    fn a_path_is_quoted_so_a_shell_reads_nothing_out_of_it() {
        let command = install_command(std::path::Path::new("/home/a b/$(id)/whelk-tui"));
        assert!(
            command.contains("'/home/a b/$(id)/whelk-tui'"),
            "the command runs under sudo, so a substitution in the path must stay text: {command}"
        );
        let quoted = install_command(std::path::Path::new("/home/o'brien/whelk-tui"));
        assert!(quoted.contains("'/home/o'\\''brien/whelk-tui'"), "{quoted}");
    }

    #[test]
    fn nothing_is_offered_when_this_build_carries_no_terminal_client() {
        std::env::remove_var("APPDIR");
        assert!(
            bundled_terminal_client().is_none(),
            "a client running outside an AppImage carries nothing to install"
        );
        std::env::set_var("APPDIR", "/nonexistent/whelk-appdir");
        assert!(
            bundled_terminal_client().is_none(),
            "and neither does a missing file"
        );
        std::env::remove_var("APPDIR");
    }

    #[test]
    fn each_server_kind_lands_in_its_own_category_not_one_blob() {
        use whelk_record::store::{
            KIND_ACP_DSH, KIND_ANTHROPIC, KIND_ON_DEVICE, KIND_OPENAI_COMPAT, KIND_OPENCODE,
            KIND_PI, KIND_WHELK_HUB,
        };
        assert_eq!(server_category(KIND_WHELK_HUB), "whelkServer");
        for chat in [KIND_ANTHROPIC, KIND_OPENAI_COMPAT, KIND_ON_DEVICE] {
            assert_eq!(
                server_category(chat),
                "inference",
                "{chat} is an inference source"
            );
        }
        for backend in [KIND_OPENCODE, KIND_PI, KIND_ACP_DSH] {
            assert_eq!(
                server_category(backend),
                "agents",
                "{backend} is a Work backend"
            );
        }
    }

    #[test]
    fn every_category_tag_maps_to_a_title_and_the_deep_links_resolve() {
        for (tag, title) in CATEGORIES {
            assert_eq!(title_for(tag), *title);
        }
        assert_eq!(title_for("unknown"), "Settings");
        assert_eq!(category_for(LinkSettingsSection::Sync), "devices");
        assert_eq!(category_for(LinkSettingsSection::Appearance), "appearance");
        assert_eq!(category_for(LinkSettingsSection::Privacy), "dataPrivacy");
        assert_eq!(category_for(LinkSettingsSection::Server), "whelkServer");
    }

    #[test]
    fn every_category_has_a_rail_symbol_and_a_stable_index() {
        for (position, (tag, _)) in CATEGORIES.iter().enumerate() {
            assert_eq!(
                category_index(tag),
                position,
                "{tag} must map to its own rail row"
            );
            assert!(
                symbol_for(tag).ends_with("-symbolic"),
                "{tag} needs a symbolic rail icon"
            );
        }
        assert_eq!(
            category_index("unknown"),
            0,
            "an unknown tag falls to the first section rather than panicking"
        );
    }

    #[test]
    fn servers_sort_whelk_first_then_direct_then_agent_backends() {
        use whelk_record::store::{
            KIND_ACP_DSH, KIND_ANTHROPIC, KIND_ON_DEVICE, KIND_OPENAI_COMPAT, KIND_OPENCODE,
            KIND_PI, KIND_WHELK_HUB,
        };
        fn row(kind: &str) -> whelk_record::store::Server {
            whelk_record::store::Server {
                id: kind.to_string(),
                name: kind.to_string(),
                base_url: "http://host.local:41235".to_string(),
                kind: kind.to_string(),
                dialect: "generic".to_string(),
                default_model: None,
                has_api_key: false,
                workspace: None,
                cached_models_json: None,
                shared_from: None,
                created_at: 1,
            }
        }
        let mut servers = [
            row(KIND_ACP_DSH),
            row(KIND_PI),
            row(KIND_ANTHROPIC),
            row(KIND_WHELK_HUB),
            row(KIND_OPENAI_COMPAT),
            row(KIND_OPENCODE),
            row(KIND_ON_DEVICE),
        ];
        servers.sort_by_key(|server| server_order_rank(&server.kind));
        assert_eq!(
            servers.first().expect("a row").kind,
            KIND_WHELK_HUB,
            "a Whelk Server leads the list"
        );
        assert_eq!(
            servers.last().expect("a row").kind,
            KIND_ACP_DSH,
            "the harness sits last"
        );
        let ranks: Vec<u8> = servers.iter().map(|s| server_order_rank(&s.kind)).collect();
        assert!(
            ranks.windows(2).all(|pair| pair[0] <= pair[1]),
            "the list runs Whelk Server, then a direct chat endpoint, then an agent backend"
        );
        assert_eq!(server_kind_word(KIND_WHELK_HUB), "Whelk Server");
        assert_eq!(server_kind_word(KIND_PI), "pi over SSH");
    }

    #[test]
    fn a_locked_shared_roster_groups_by_team_and_hides_add() {
        use whelk_record::store::{KIND_OPENAI_COMPAT, KIND_WHELK_HUB};
        fn shared_row(name: &str, kind: &str, team: Option<&str>) -> whelk_record::store::Server {
            whelk_record::store::Server {
                id: name.to_string(),
                name: name.to_string(),
                base_url: "http://host.local:41235".to_string(),
                kind: kind.to_string(),
                dialect: "generic".to_string(),
                default_model: None,
                has_api_key: false,
                workspace: None,
                cached_models_json: None,
                shared_from: team.map(str::to_string),
                created_at: 1,
            }
        }
        let roster = vec![
            shared_row("Beta One", KIND_WHELK_HUB, Some("Beta")),
            shared_row("Home", KIND_WHELK_HUB, None),
            shared_row("Acme Chat", KIND_OPENAI_COMPAT, Some("Acme")),
            shared_row("Acme Server", KIND_WHELK_HUB, Some("Acme")),
        ];

        let path = std::env::temp_dir().join(format!(
            "whelk-settings-lock-{}.db",
            crate::window::mint_server_id()
        ));
        let store = crate::store::Store::open(&path, "test-key").expect("a store");
        let app = crate::window::App::new(store, path, "test-key".to_string());
        app.save_team_policy(&whelk_core::policy::TeamPolicy {
            lock_servers: true,
            ..Default::default()
        })
        .expect("roster policy");
        assert!(
            !servers_sections(roster.clone(), app.team_policy().lock_servers).can_add,
            "the policy the client enforces locks the list"
        );

        let unlocked = servers_sections(roster.clone(), false);
        assert!(
            unlocked.can_add,
            "an unlocked roster keeps the Add a server action"
        );

        let locked = servers_sections(roster, true);
        assert!(
            !locked.can_add,
            "a locked roster hides the Add a server action"
        );
        assert_eq!(
            locked.personal.len(),
            1,
            "the personal list holds the one un-shared server"
        );
        assert_eq!(
            locked.personal[0].name, "Home",
            "the personal server is the un-shared one"
        );
        let teams: Vec<&str> = locked
            .shared_by_team
            .iter()
            .map(|(team, _)| team.as_str())
            .collect();
        assert_eq!(
            teams,
            ["Acme", "Beta"],
            "each shared team gets its own group, sorted by team name"
        );
        let acme = &locked.shared_by_team[0].1;
        assert_eq!(acme.len(), 2, "the Acme group holds both of its servers");
        assert_eq!(
            acme[0].kind, KIND_WHELK_HUB,
            "a Whelk Server leads the group, the same order the one list uses"
        );
    }
}
