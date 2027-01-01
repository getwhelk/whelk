use std::cell::RefCell;
use std::rc::Rc;

use gtk4::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::*;

use crate::store::Server;
use crate::window::App;

pub struct ArmChoice {
    pub server: Server,
    pub model: String,
    pub workspace: String,
    pub model_endpoint: Option<String>,
    pub mcp_servers: Vec<String>,
    pub policy: Option<&'static str>,
    pub git: Option<GitChoice>,
}

pub struct GitChoice {
    pub remote: String,
    pub base: String,
    pub branch: String,
}

/// Read the three clone fields into a source, in place of a workspace. An empty
/// remote means no clone. A plain owner/repo becomes a GitHub HTTPS remote.
fn clone_choice(remote: &str, base: &str, branch: &str) -> Option<GitChoice> {
    let raw = remote.trim();
    if raw.is_empty() {
        return None;
    }
    let remote = if raw.contains("://") || raw.contains('@') {
        raw.to_string()
    } else if raw.split('/').count() == 2 {
        format!("https://github.com/{raw}.git")
    } else {
        raw.to_string()
    };
    let base = base.trim();
    let branch = branch.trim();
    Some(GitChoice {
        remote,
        base: if base.is_empty() {
            "main".to_string()
        } else {
            base.to_string()
        },
        branch: if branch.is_empty() {
            "whelk/work".to_string()
        } else {
            branch.to_string()
        },
    })
}

fn policy_for(kind: &str, rung: usize) -> Option<&'static str> {
    (kind == crate::setup::KIND_WHELK_HUB)
        .then(|| whelk_server_client::APPROVAL_RUNGS.get(rung).copied())
        .flatten()
}

fn loosest_rung(policy: &whelk_core::policy::TeamPolicy) -> usize {
    whelk_server_client::APPROVAL_RUNGS
        .iter()
        .rposition(|rung| whelk_server_client::managed_policy::rung_allowed(policy, rung))
        .unwrap_or_default()
}

fn starting_rung(stored: Option<String>) -> usize {
    let rung = whelk_core::approvals::setup_approvals_starting_rung(
        crate::setup::stored_approvals(stored),
    );
    whelk_server_client::APPROVAL_RUNGS
        .iter()
        .position(|known| *known == rung)
        .unwrap_or_default()
}

struct Seeded {
    entry: gtk4::Entry,
    written: RefCell<String>,
}

impl Seeded {
    fn new(placeholder: &str) -> Rc<Self> {
        let entry = gtk4::Entry::new();
        entry.set_placeholder_text(Some(placeholder));
        Rc::new(Self {
            entry,
            written: RefCell::new(String::new()),
        })
    }

    fn offer(&self, value: &str) {
        if self.entry.text() != self.written.borrow().as_str() {
            return;
        }
        self.entry.set_text(value);
        *self.written.borrow_mut() = value.to_string();
    }

    fn text(&self) -> String {
        self.entry.text().trim().to_string()
    }
}

pub fn present(
    app: &Rc<App>,
    parent: &adw::ApplicationWindow,
    conversation_id: &str,
    armed: impl Fn(ArmChoice) -> Result<(), String> + 'static,
) {
    let hubs: Vec<Server> = app.agent_servers();

    let window = adw::Window::builder()
        .transient_for(parent)
        .modal(true)
        .title("Add a workspace")
        .default_width(520)
        .default_height(560)
        .build();

    let body = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
    body.add_css_class("whelk-content");
    body.set_margin_top(20);
    body.set_margin_bottom(20);
    body.set_margin_start(24);
    body.set_margin_end(24);

    if hubs.is_empty() {
        body.append(&note(
            "A workspace needs a Whelk Server. Add one, then add a workspace to a chat. The Servers list adds chat servers only.",
        ));
        let add = gtk4::Button::with_label("Add a Whelk Server");
        add.add_css_class("whelk-send");
        add.set_halign(gtk4::Align::Start);
        add.set_margin_top(8);
        {
            let app = app.clone();
            let parent = parent.clone();
            let window = window.clone();
            add.connect_clicked(move |_| {
                window.close();
                crate::add_server_view::present_with(&app, &parent, None);
            });
        }
        body.append(&add);
        finish(&window, &body, None);
        return;
    }

    let preferred = app
        .server_for_public(conversation_id)
        .filter(|server| {
            server.kind == crate::setup::KIND_WHELK_HUB || server.kind == crate::setup::KIND_ACP_DSH
        })
        .map(|server| server.id);
    let bound_to_this_hub = preferred.is_some();
    let chosen: Rc<RefCell<Server>> = Rc::new(RefCell::new(
        preferred
            .and_then(|id| hubs.iter().find(|hub| hub.id == id).cloned())
            .unwrap_or_else(|| hubs[0].clone()),
    ));

    let endpoints: Vec<Server> = app.chat_servers();
    let endpoint: Rc<RefCell<Option<Server>>> = Rc::new(RefCell::new(None));

    let workspace = Seeded::new("~/Projects/whelk");
    let clone_remote = Seeded::new("owner/repo or a git URL");
    let clone_base = Seeded::new("main");
    let clone_branch = Seeded::new("whelk/work");
    let model = Seeded::new("Model id, as the endpoint lists it");
    let offers = gtk4::Box::new(gtk4::Orientation::Vertical, 4);

    let refill = {
        let (endpoint, chosen, offers, model) = (
            endpoint.clone(),
            chosen.clone(),
            offers.clone(),
            model.clone(),
        );
        move || {
            let listed: Vec<String> = match endpoint.borrow().as_ref() {
                Some(server) => server.cached_models(),
                None => chosen.borrow().default_model.iter().cloned().collect(),
            };
            while let Some(child) = offers.first_child() {
                offers.remove(&child);
            }
            for name in listed {
                let button = gtk4::Button::with_label(&name);
                button.add_css_class("whelk-row");
                button.set_halign(gtk4::Align::Start);
                let model = model.clone();
                button.connect_clicked(move |_| {
                    model.entry.set_text(&name);
                    *model.written.borrow_mut() = name.clone();
                });
                offers.append(&button);
            }
        }
    };
    let refill = Rc::new(refill);

    let exposure = gtk4::Label::new(None);
    exposure.add_css_class("whelk-prose");
    exposure.set_wrap(true);
    exposure.set_xalign(0.0);
    let exposure_generation = std::rc::Rc::new(std::cell::Cell::new(0u64));
    let mcp = McpPicker::new();
    let workspaces_pick = WorkspacePicker::new(workspace.clone());
    let rungs = RungPicker::new(
        starting_rung(
            app.setting(crate::setup::APPROVAL_POLICY_KEY)
                .ok()
                .flatten(),
        ),
        &app.team_policy(),
    );
    body.append(&group_label("Whelk Server"));
    let mut first: Option<gtk4::CheckButton> = None;
    for hub in &hubs {
        let button = gtk4::CheckButton::with_label(&format!("{} · {}", hub.name, hub.base_url));
        match &first {
            Some(first) => button.set_group(Some(first)),
            None => first = Some(button.clone()),
        }
        button.set_active(hub.id == chosen.borrow().id);
        let (chosen, hub, workspace, refill) = (
            chosen.clone(),
            hub.clone(),
            workspace.clone(),
            refill.clone(),
        );
        let exposure_label = exposure.clone();
        let exposure_generation = exposure_generation.clone();
        let app = app.clone();
        let mcp = mcp.clone();
        let workspaces_pick = workspaces_pick.clone();
        let rungs = rungs.clone();
        button.connect_toggled(move |button| {
            if !button.is_active() {
                return;
            }
            rungs
                .section
                .set_visible(hub.kind == crate::setup::KIND_WHELK_HUB);
            *chosen.borrow_mut() = hub.clone();
            workspace.offer(hub.workspace.as_deref().unwrap_or(""));
            refill();
            spawn_exposure(&app, &exposure_label, &hub, &exposure_generation);
            mcp.load(&app, &hub);
            workspaces_pick.load(&app, &hub);
        });
        body.append(&button);
    }

    body.append(&group_label("Workspace"));
    body.append(&note(
        "The directory the agent works in, on the server's machine. It reads and writes here. Give each context its own in Projects.",
    ));
    body.append(&workspace.entry);
    body.append(&workspaces_pick.section);
    workspaces_pick.load(app, &chosen.borrow());

    body.append(&group_label("Clone a repo"));
    body.append(&note(
        "Clone a repo into a new workspace, in place of a path above. owner/repo uses GitHub over HTTPS. Leave it empty to use a workspace.",
    ));
    body.append(&clone_remote.entry);
    body.append(&clone_base.entry);
    body.append(&clone_branch.entry);

    body.append(&group_label("Endpoint"));
    let hub_default = gtk4::CheckButton::with_label("Whatever the server is configured with");
    hub_default.set_active(true);
    {
        let (endpoint, refill) = (endpoint.clone(), refill.clone());
        hub_default.connect_toggled(move |button| {
            if button.is_active() {
                *endpoint.borrow_mut() = None;
                refill();
            }
        });
    }
    body.append(&hub_default);
    for server in &endpoints {
        let button =
            gtk4::CheckButton::with_label(&format!("{} · {}", server.name, server.base_url));
        button.set_group(Some(&hub_default));
        let (endpoint, server, refill) = (endpoint.clone(), server.clone(), refill.clone());
        button.connect_toggled(move |button| {
            if !button.is_active() {
                return;
            }
            *endpoint.borrow_mut() = Some(server.clone());
            refill();
        });
        body.append(&button);
    }

    spawn_exposure(app, &exposure, &chosen.borrow(), &exposure_generation);

    let grants = gtk4::Label::new(Some(
        "The workspace grants these tools: read and edit files, run commands, build and test, and search.",
    ));
    grants.set_wrap(true);
    grants.set_xalign(0.0);
    grants.add_css_class("whelk-secondary");
    body.append(&grants);

    body.append(&rungs.section);
    rungs
        .section
        .set_visible(chosen.borrow().kind == crate::setup::KIND_WHELK_HUB);

    body.append(&mcp.section);
    mcp.load(app, &chosen.borrow());

    body.append(&group_label("Model (optional)"));
    body.append(&note(
        "Leave empty to use this server's default model. Set a model only to pin one.",
    ));
    body.append(&model.entry);
    body.append(&offers);

    let failure = gtk4::Label::new(None);
    failure.add_css_class("whelk-failure");
    failure.set_wrap(true);
    failure.set_xalign(0.0);
    body.append(&failure);

    body.append(&exposure);

    let conversation_model = app
        .conversation_model(conversation_id)
        .filter(|_| bound_to_this_hub);
    workspace.offer(chosen.borrow().workspace.as_deref().unwrap_or(""));
    let seed_model = conversation_model.or_else(|| chosen.borrow().default_model.clone());
    model.offer(&seed_model.unwrap_or_default());
    refill();

    let arm = gtk4::Button::with_label("Add");
    arm.add_css_class("whelk-send");
    arm.set_halign(gtk4::Align::End);
    {
        let (window, chosen, endpoint, workspace, model, failure, mcp, rungs) = (
            window.clone(),
            chosen.clone(),
            endpoint.clone(),
            workspace.clone(),
            model.clone(),
            failure.clone(),
            mcp.clone(),
            rungs.clone(),
        );
        let (clone_remote, clone_base, clone_branch) = (
            clone_remote.clone(),
            clone_base.clone(),
            clone_branch.clone(),
        );
        let armed = Rc::new(armed);
        arm.connect_clicked(move |_| {
            let git = clone_choice(
                &clone_remote.text(),
                &clone_base.text(),
                &clone_branch.text(),
            );
            let mut typed_workspace = if git.is_some() {
                String::new()
            } else {
                workspace.text()
            };
            if git.is_none() {
                match whelk_core::workspace_path::workspace_path(typed_workspace.clone()) {
                    Ok(path) => typed_workspace = path.unwrap_or_default(),
                    Err(_) => {
                        failure
                            .set_text("The workspace must be an absolute path, or start with ~.");
                        return;
                    }
                }
            }
            let typed_model = model.text();
            let resolved_model = if typed_model.is_empty() {
                chosen.borrow().default_model.clone().unwrap_or_else(|| {
                    whelk_core::routing::server_route_model(whelk_core::routing::RouterTask::Code)
                })
            } else {
                typed_model
            };
            match armed(ArmChoice {
                server: chosen.borrow().clone(),
                model: resolved_model,
                workspace: typed_workspace,
                model_endpoint: endpoint.borrow().as_ref().map(|s| s.base_url.clone()),
                mcp_servers: mcp.chosen(),
                policy: policy_for(&chosen.borrow().kind, rungs.picked.get()),
                git,
            }) {
                Ok(()) => window.close(),
                Err(sentence) => failure.set_text(&sentence),
            }
        });
    }

    finish(&window, &body, Some(&arm));
}

#[derive(Clone)]
struct RungPicker {
    section: gtk4::Box,
    picked: Rc<std::cell::Cell<usize>>,
}

impl RungPicker {
    fn new(start: usize, policy: &whelk_core::policy::TeamPolicy) -> Self {
        let section = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
        section.append(&group_label("Approval"));
        let picked = Rc::new(std::cell::Cell::new(start.min(loosest_rung(policy))));
        let meaning = note(whelk_server_client::approval_rung_meaning(
            whelk_server_client::APPROVAL_RUNGS[picked.get()],
        ));
        let mut first: Option<gtk4::CheckButton> = None;
        for (index, rung) in whelk_server_client::APPROVAL_RUNGS.into_iter().enumerate() {
            let button = gtk4::CheckButton::with_label(&format!(
                "Asks before: {}",
                whelk_server_client::approval_rung_title(rung)
            ));
            match &first {
                Some(first) => button.set_group(Some(first)),
                None => first = Some(button.clone()),
            }
            button.set_active(index == picked.get());
            button.set_sensitive(whelk_server_client::managed_policy::rung_allowed(
                policy, rung,
            ));
            let (picked, meaning) = (picked.clone(), meaning.clone());
            button.connect_toggled(move |button| {
                if button.is_active() {
                    picked.set(index);
                    meaning.set_text(whelk_server_client::approval_rung_meaning(rung));
                }
            });
            section.append(&button);
        }
        section.append(&meaning);
        if let Some(limited) = whelk_server_client::managed_policy::autonomy_notice(policy) {
            section.append(&note(&limited));
        }
        Self { section, picked }
    }
}

#[derive(Clone)]
struct McpPicker {
    section: gtk4::Box,
    rows: gtk4::Box,
    status: gtk4::Label,
    servers: Rc<RefCell<Vec<whelk_server_client::NamedMcpServer>>>,
    picked: Rc<RefCell<Vec<String>>>,
    generation: Rc<std::cell::Cell<u64>>,
}

impl McpPicker {
    fn new() -> Self {
        let section = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
        section.append(&group_label("MCP servers"));
        section.append(&note(
            "Each server you turn on adds its tools to this session. None is added unless you turn it on.",
        ));
        let rows = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
        let status = note("");
        section.append(&rows);
        section.append(&status);
        section.set_visible(false);
        Self {
            section,
            rows,
            status,
            servers: Rc::new(RefCell::new(Vec::new())),
            picked: Rc::new(RefCell::new(Vec::new())),
            generation: Rc::new(std::cell::Cell::new(0)),
        }
    }

    fn chosen(&self) -> Vec<String> {
        whelk_server_client::picked_mcp_servers(&self.servers.borrow(), &self.picked.borrow())
    }

    fn load(&self, app: &Rc<App>, hub: &Server) {
        while let Some(child) = self.rows.first_child() {
            self.rows.remove(&child);
        }
        self.servers.borrow_mut().clear();
        self.picked.borrow_mut().clear();
        self.status.set_text("");
        let mine = self.generation.get() + 1;
        self.generation.set(mine);
        if hub.kind != crate::setup::KIND_WHELK_HUB {
            self.section.set_visible(false);
            return;
        }
        self.section.set_visible(true);
        self.status
            .set_text("Reading this server's MCP servers\u{2026}");
        let base = hub.base_url.clone();
        let member = if hub.has_api_key {
            whelk_record::key::server_key(&hub.id).ok().flatten()
        } else {
            None
        };
        let token = crate::window::seat_aware(app, &hub.id, member.clone());
        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = sender.send(whelk_server_client::mcp_servers(
                &base,
                token.as_deref(),
                member.as_deref(),
            ));
        });
        let picker = self.clone();
        gtk4::glib::timeout_add_local(std::time::Duration::from_millis(40), move || {
            if picker.generation.get() != mine {
                return gtk4::glib::ControlFlow::Break;
            }
            let answer = match receiver.try_recv() {
                Ok(answer) => answer,
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    return gtk4::glib::ControlFlow::Continue;
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    Err(whelk_server_client::HubStreamEnd::ServerAnswerUnreadable)
                }
            };
            picker.show(answer);
            gtk4::glib::ControlFlow::Break
        });
    }

    fn show(
        &self,
        answer: Result<Vec<whelk_server_client::NamedMcpServer>, whelk_server_client::HubStreamEnd>,
    ) {
        let servers = match answer {
            Ok(servers) => servers,
            Err(end) => {
                let why = end
                    .said()
                    .unwrap_or_else(|| whelk_server_client::sentence_for_end(&end));
                self.status.set_text(&format!(
                    "This server's MCP servers could not be read ({why}). The session can still start without them."
                ));
                return;
            }
        };
        self.status.set_text("");
        if servers.is_empty() {
            self.section.set_visible(false);
            return;
        }
        for server in &servers {
            let check = gtk4::CheckButton::with_label(&server.name);
            check.set_sensitive(server.healthy);
            if let Some(problem) = &server.problem {
                check.set_tooltip_text(Some(problem));
            }
            let (picked, name) = (self.picked.clone(), server.name.clone());
            check.connect_toggled(move |check| {
                let mut picked = picked.borrow_mut();
                picked.retain(|it| it != &name);
                if check.is_active() {
                    picked.push(name.clone());
                }
            });
            self.rows.append(&check);
            if let Some(problem) = &server.problem {
                self.rows.append(&note(problem));
            }
        }
        *self.servers.borrow_mut() = servers;
    }
}

fn workspace_source_word(source: &str) -> &'static str {
    match source {
        "configured" => "the server's workspace",
        _ => "a recent session",
    }
}

#[derive(Clone)]
struct WorkspacePicker {
    section: gtk4::Box,
    rows: gtk4::Box,
    status: gtk4::Label,
    entry: Rc<Seeded>,
    generation: Rc<std::cell::Cell<u64>>,
}

impl WorkspacePicker {
    fn new(entry: Rc<Seeded>) -> Self {
        let section = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
        section.append(&group_label("Known workspaces"));
        section.append(&note(
            "Pick a workspace the server knows, or type a path above. The configured one is first.",
        ));
        let rows = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
        let status = note("");
        section.append(&rows);
        section.append(&status);
        section.set_visible(false);
        Self {
            section,
            rows,
            status,
            entry,
            generation: Rc::new(std::cell::Cell::new(0)),
        }
    }

    fn load(&self, app: &Rc<App>, hub: &Server) {
        while let Some(child) = self.rows.first_child() {
            self.rows.remove(&child);
        }
        self.status.set_text("");
        let mine = self.generation.get() + 1;
        self.generation.set(mine);
        if hub.kind != crate::setup::KIND_WHELK_HUB {
            self.section.set_visible(false);
            return;
        }
        self.section.set_visible(true);
        self.status
            .set_text("Reading this server's workspaces\u{2026}");
        let base = hub.base_url.clone();
        let member = if hub.has_api_key {
            whelk_record::key::server_key(&hub.id).ok().flatten()
        } else {
            None
        };
        let token = crate::window::seat_aware(app, &hub.id, member.clone());
        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = sender.send(whelk_server_client::workspaces(
                &base,
                token.as_deref(),
                member.as_deref(),
            ));
        });
        let picker = self.clone();
        gtk4::glib::timeout_add_local(std::time::Duration::from_millis(40), move || {
            if picker.generation.get() != mine {
                return gtk4::glib::ControlFlow::Break;
            }
            let answer = match receiver.try_recv() {
                Ok(answer) => answer,
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    return gtk4::glib::ControlFlow::Continue;
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    Err(whelk_server_client::HubStreamEnd::ServerAnswerUnreadable)
                }
            };
            picker.show(answer);
            gtk4::glib::ControlFlow::Break
        });
    }

    fn show(
        &self,
        answer: Result<Vec<whelk_server_client::KnownWorkspace>, whelk_server_client::HubStreamEnd>,
    ) {
        let known = match answer {
            Ok(known) => known,
            Err(_) => {
                self.section.set_visible(false);
                return;
            }
        };
        self.status.set_text("");
        if known.is_empty() {
            self.section.set_visible(false);
            return;
        }
        for workspace in &known {
            let button = gtk4::Button::with_label(&format!(
                "{} \u{00b7} {}",
                workspace.path,
                workspace_source_word(&workspace.source)
            ));
            button.add_css_class("whelk-row");
            button.set_halign(gtk4::Align::Start);
            let entry = self.entry.clone();
            let path = workspace.path.clone();
            button.connect_clicked(move |_| {
                entry.entry.set_text(&path);
                *entry.written.borrow_mut() = path.clone();
            });
            self.rows.append(&button);
        }
    }
}

fn finish(window: &adw::Window, body: &gtk4::Box, arm: Option<&gtk4::Button>) {
    if let Some(arm) = arm {
        body.append(arm);
    }
    let scroll = gtk4::ScrolledWindow::new();
    scroll.set_child(Some(body));
    scroll.set_vexpand(true);

    let layout = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    layout.append(&adw::HeaderBar::new());
    layout.append(&scroll);
    window.set_content(Some(&layout));
    window.present();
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
    label.add_css_class("whelk-prose");
    label.set_xalign(0.0);
    label.set_wrap(true);
    label
}

fn spawn_exposure(
    app: &Rc<App>,
    label: &gtk4::Label,
    hub: &crate::store::Server,
    generation: &std::rc::Rc<std::cell::Cell<u64>>,
) {
    let base = hub.base_url.clone();
    let member = if hub.has_api_key {
        whelk_record::key::server_key(&hub.id).ok().flatten()
    } else {
        None
    };
    let token = crate::window::seat_aware(app, &hub.id, member.clone());
    label.set_text("");
    let mine = generation.get() + 1;
    generation.set(mine);
    let generation = generation.clone();
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = sender.send(whelk_server_client::hub_catalog(
            &base,
            token.as_deref(),
            member.as_deref(),
        ));
    });
    let label = label.clone();
    gtk4::glib::timeout_add_local(std::time::Duration::from_millis(40), move || {
        if generation.get() != mine {
            return gtk4::glib::ControlFlow::Break;
        }
        let answer = match receiver.try_recv() {
            Ok(answer) => answer,
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                return gtk4::glib::ControlFlow::Continue;
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                return gtk4::glib::ControlFlow::Break;
            }
        };
        let Ok(catalog) = answer else {
            return gtk4::glib::ControlFlow::Break;
        };
        let enabled: Vec<String> = catalog.iter().map(|it| it.id.clone()).collect();
        let priced: Vec<whelk_core::spend::PricedConnector> = catalog
            .iter()
            .map(|it| whelk_core::spend::PricedConnector {
                id: it.id.clone(),
                display_name: it.display_name.clone(),
                cost_micros: it.cost_micros,
            })
            .collect();
        let exposure = whelk_core::spend::arm_exposure(priced, enabled, 0);
        label.set_text(&exposure_sentence(&exposure));
        gtk4::glib::ControlFlow::Break
    });
}

fn exposure_sentence(exposure: &whelk_core::spend::ArmExposure) -> String {
    if exposure.paid_connectors == 0 {
        return String::new();
    }
    let count = exposure.paid_connectors;
    if exposure.capped_to_nothing {
        format!(
            "{count} of this server's connectors can charge for a call. No paid call runs until you \
             set a spend cap on a loop, so adding a workspace spends nothing."
        )
    } else {
        format!(
            "{count} of this server's connectors can charge for a call, and the dearest one call \
             costs {}. The loop's spend cap is what bounds the total.",
            whelk_core::spend::spend_label(exposure.worst_call_micros)
        )
    }
}

#[cfg(test)]
mod exposure_tests {
    use super::exposure_sentence;
    use whelk_core::spend::ArmExposure;

    #[test]
    fn a_hub_with_no_paid_connector_says_nothing_at_all() {
        let sentence = exposure_sentence(&ArmExposure {
            paid_connectors: 0,
            worst_call_micros: 0,
            capped_to_nothing: true,
        });

        assert!(sentence.is_empty());
    }

    #[test]
    fn the_default_cap_is_said_because_it_is_the_reassuring_half() {
        let sentence = exposure_sentence(&ArmExposure {
            paid_connectors: 2,
            worst_call_micros: 9_000,
            capped_to_nothing: true,
        });

        assert!(sentence.contains("2 of this server's connectors"));
        assert!(
            sentence.contains("spends nothing"),
            "a warning with no cap mentioned reads as a bill coming: {sentence}"
        );
    }

    #[test]
    fn a_cap_that_allows_spending_names_the_worst_single_call() {
        let sentence = exposure_sentence(&ArmExposure {
            paid_connectors: 1,
            worst_call_micros: 2_500_000,
            capped_to_nothing: false,
        });

        assert!(
            sentence.contains("1 of this server's connectors can charge"),
            "{sentence}"
        );
        assert!(
            sentence.contains("2.50"),
            "a disclosure without the number is not actionable: {sentence}"
        );
    }

    #[test]
    fn one_and_many_read_the_same_way_because_the_verb_does_not_move() {
        let one = exposure_sentence(&ArmExposure {
            paid_connectors: 1,
            worst_call_micros: 0,
            capped_to_nothing: true,
        });
        let many = exposure_sentence(&ArmExposure {
            paid_connectors: 3,
            worst_call_micros: 0,
            capped_to_nothing: true,
        });

        assert_eq!(
            one.replacen('1', "3", 1),
            many,
            "the count is the only difference"
        );
        assert!(one.contains("connectors can charge"), "{one}");
    }
}

#[cfg(test)]
mod rung_tests {
    use super::{policy_for, starting_rung};
    use crate::setup::{approvals_stored, Approvals};

    #[test]
    fn a_whelk_server_session_sends_the_picked_rung() {
        for (index, rung) in whelk_server_client::APPROVAL_RUNGS.into_iter().enumerate() {
            assert_eq!(policy_for(crate::setup::KIND_WHELK_HUB, index), Some(rung));
        }
    }

    #[test]
    fn the_saved_setup_choice_sets_the_starting_rung() {
        let start = |choice| {
            policy_for(
                crate::setup::KIND_WHELK_HUB,
                starting_rung(Some(approvals_stored(choice))),
            )
        };
        assert_eq!(start(Approvals::EveryAction), Some("every_action"));
        assert_eq!(start(Approvals::ChangesAndCommands), Some("writes"));
        assert_eq!(
            start(Approvals::ReadOnlyAutomatic),
            Some("leaves_workspace")
        );
    }

    #[test]
    fn nothing_saved_starts_at_the_recommended_choice() {
        assert_eq!(
            policy_for(crate::setup::KIND_WHELK_HUB, starting_rung(None)),
            Some("writes")
        );
        assert_eq!(
            policy_for(
                crate::setup::KIND_WHELK_HUB,
                starting_rung(Some("aFutureChoice".to_string()))
            ),
            Some("writes")
        );
    }

    #[test]
    fn a_harness_that_cannot_enforce_the_ladder_is_sent_no_rung() {
        assert_eq!(
            policy_for(crate::setup::KIND_ACP_DSH, starting_rung(None)),
            None
        );
    }

    #[test]
    fn the_ceiling_is_the_loosest_rung_the_picker_offers() {
        let capped = whelk_core::policy::TeamPolicy {
            autonomy_ceiling: Some(whelk_core::approvals::ApprovalRung::Writes),
            ..Default::default()
        };
        assert_eq!(
            whelk_server_client::APPROVAL_RUNGS[super::loosest_rung(&capped)],
            "writes"
        );
        assert_eq!(
            super::loosest_rung(&Default::default()),
            whelk_server_client::APPROVAL_RUNGS.len() - 1
        );
    }
}
