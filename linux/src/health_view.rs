use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk4::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::*;
use whelk_server_client::health::{
    self, Health, ModelManager, PullState, UpdateStatus, RESTART_NOTE,
};

use crate::window::App;

const CHECKING: &str = "Checking the server\u{2026}";
const POLL: std::time::Duration = std::time::Duration::from_secs(2);

#[derive(Clone)]
struct Snapshot {
    health: Health,
    served: Vec<String>,
    manager: Option<ModelManager>,
    update: Option<UpdateStatus>,
}

#[derive(Clone)]
struct Pane {
    base_url: String,
    token: Option<String>,
    snapshot: Rc<RefCell<Option<Snapshot>>>,
    confirming: Rc<RefCell<Option<String>>>,
    watching: Rc<Cell<bool>>,
    body: gtk4::Box,
    status: gtk4::Label,
}

fn controls_shown(snapshot: &Snapshot) -> bool {
    snapshot.manager.is_some()
}

fn pulling(snapshot: &Snapshot) -> bool {
    snapshot.manager.as_ref().is_some_and(|manager| {
        manager
            .pulls
            .iter()
            .any(|pull| pull.state == PullState::Running)
    })
}

fn fetch(base_url: &str, token: Option<&str>) -> Snapshot {
    let served = whelk_server_client::served_models_probe(base_url, token)
        .map(|models| models.into_iter().map(|model| model.id).collect())
        .unwrap_or_default();
    Snapshot {
        health: health::check(base_url, token),
        served,
        manager: health::operator_models(base_url, token),
        update: health::operator_update(base_url, token),
    }
}

pub fn present(app: &Rc<App>, parent: &gtk4::Window) {
    let Some(server) = app.hubs().into_iter().next() else {
        return;
    };
    let window = adw::Window::new();
    window.set_transient_for(Some(parent));
    window.set_modal(true);
    window.set_title(Some("Server health and models"));
    window.set_default_size(720, 680);

    let body = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
    body.set_margin_top(16);
    body.set_margin_bottom(16);
    body.set_margin_start(16);
    body.set_margin_end(16);
    let scroller = gtk4::ScrolledWindow::new();
    scroller.set_child(Some(&body));
    scroller.set_vexpand(true);

    let status = line(CHECKING, false);
    status.set_hexpand(true);
    let pane = Pane {
        base_url: server.base_url.clone(),
        token: whelk_record::key::server_key(&server.id).ok().flatten(),
        snapshot: Rc::default(),
        confirming: Rc::default(),
        watching: Rc::default(),
        body,
        status: status.clone(),
    };

    let footer = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    footer.set_margin_start(16);
    footer.set_margin_end(16);
    footer.set_margin_bottom(12);
    let refresh = gtk4::Button::with_label("Check again");
    let close = gtk4::Button::with_label("Close");
    footer.append(&status);
    footer.append(&refresh);
    footer.append(&close);
    {
        let window = window.clone();
        close.connect_clicked(move |_| window.close());
    }
    {
        let pane = pane.clone();
        refresh.connect_clicked(move |_| load(&pane));
    }

    let layout = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    layout.append(&adw::HeaderBar::new());
    layout.append(&scroller);
    layout.append(&footer);
    load(&pane);
    window.set_content(Some(&layout));
    window.present();
}

fn load(pane: &Pane) {
    let (base_url, token) = (pane.base_url.clone(), pane.token.clone());
    pane.status.set_text(CHECKING);
    pane.status.remove_css_class("whelk-failure");
    let pane = pane.clone();
    run(
        move || fetch(&base_url, token.as_deref()),
        move |snapshot| {
            if pane.status.text().as_str() == CHECKING {
                pane.status.set_text("");
            }
            *pane.snapshot.borrow_mut() = Some(snapshot);
            draw(&pane);
            watch(&pane);
        },
    );
}

fn watch(pane: &Pane) {
    let running = pane.snapshot.borrow().as_ref().is_some_and(pulling);
    if !running || pane.watching.replace(true) {
        return;
    }
    let (base_url, token) = (pane.base_url.clone(), pane.token.clone());
    let pane = pane.clone();
    run(
        move || {
            std::thread::sleep(POLL);
            health::operator_models(&base_url, token.as_deref())
        },
        move |manager| {
            pane.watching.set(false);
            if let Some(snapshot) = pane.snapshot.borrow_mut().as_mut() {
                snapshot.manager = manager;
            }
            draw(&pane);
            watch(&pane);
        },
    );
}

fn change(
    pane: &Pane,
    working: &str,
    work: impl FnOnce(&str, Option<&str>) -> Result<String, String> + Send + 'static,
) {
    let (base_url, token) = (pane.base_url.clone(), pane.token.clone());
    pane.status.set_text(working);
    pane.status.remove_css_class("whelk-failure");
    let pane = pane.clone();
    run(
        move || work(&base_url, token.as_deref()),
        move |answer| match answer {
            Ok(said) => {
                load(&pane);
                pane.status.set_text(&said);
            }
            Err(said) => {
                pane.status.set_text(&said);
                pane.status.add_css_class("whelk-failure");
            }
        },
    );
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

fn draw(pane: &Pane) {
    clear(&pane.body);
    let Some(snapshot) = pane.snapshot.borrow().clone() else {
        return;
    };
    pane.body.append(&group_label("Server"));
    match &snapshot.health {
        Health::Up(found) => {
            for text in health::health_lines(found) {
                pane.body.append(&line(&text, false));
            }
        }
        Health::Down { sentence, .. } => {
            pane.body.append(&line("Server: not reachable.", true));
            pane.body.append(&line(sentence, false));
        }
    }
    for text in snapshot.update.iter().flat_map(UpdateStatus::lines) {
        pane.body.append(&line(&text, false));
    }
    pane.body.append(&group_label("Models"));
    if controls_shown(&snapshot) {
        draw_operator(pane, &snapshot);
    } else {
        draw_member(pane, &snapshot);
    }
}

fn draw_member(pane: &Pane, snapshot: &Snapshot) {
    if snapshot.served.is_empty() {
        pane.body.append(&line("No model is listed.", false));
    }
    for id in &snapshot.served {
        let name = gtk4::Label::new(Some(id));
        name.add_css_class("whelk-mono");
        name.set_xalign(0.0);
        pane.body.append(&name);
    }
    if matches!(snapshot.health, Health::Up(_)) {
        pane.body.append(&line(
            "The operator manages the models. This device holds no operator token.",
            false,
        ));
    }
}

fn draw_operator(pane: &Pane, snapshot: &Snapshot) {
    let Some(manager) = &snapshot.manager else {
        return;
    };
    if manager.models.is_empty() {
        pane.body.append(&line("No model is pulled yet.", false));
    }
    for model in &manager.models {
        pane.body.append(&model_row(pane, manager, model));
    }
    for pull in &manager.pulls {
        pane.body
            .append(&line(&pull.line(), pull.state == PullState::Failed));
        if pull.state == PullState::Running {
            let bar = gtk4::ProgressBar::new();
            bar.set_fraction(f64::from(pull.percent()) / 100.0);
            pane.body.append(&bar);
        }
    }
    pane.body.append(&group_label("Pull a model"));
    pane.body.append(&pull_form(pane));
    pane.body.append(&group_label("Disk budget"));
    pane.body.append(&budget_form(pane, snapshot));
}

fn model_row(pane: &Pane, manager: &ModelManager, model: &health::PulledModel) -> gtk4::Box {
    let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    row.add_css_class("whelk-row");
    let text = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
    text.set_hexpand(true);
    let name = gtk4::Label::new(Some(&model.repo));
    name.add_css_class("whelk-mono");
    name.set_xalign(0.0);
    let active = manager.active.as_deref() == Some(model.repo.as_str());
    let mut detail = format!("{}  {}", model.commit, health::format_bytes(model.bytes));
    if model.verified {
        detail.push_str("  SHA-256 checked");
    }
    if active {
        detail.push_str("  active");
    }
    let meta = gtk4::Label::new(Some(&detail));
    meta.add_css_class("whelk-meta");
    meta.set_xalign(0.0);
    text.append(&name);
    text.append(&meta);
    row.append(&text);

    let serve = gtk4::Button::with_label("Serve");
    serve.set_sensitive(!active);
    {
        let (pane, repo) = (pane.clone(), model.repo.clone());
        serve.connect_clicked(move |_| {
            let repo = repo.clone();
            let said = format!("{repo} is the model to serve. {RESTART_NOTE}");
            change(&pane, "Writing the setting\u{2026}", move |base, token| {
                health::switch_model(base, token, &repo)
                    .map(|()| said)
                    .map_err(|end| whelk_server_client::sentence_for_end(&end))
            });
        });
    }
    row.append(&serve);

    let confirming = pane.confirming.borrow().as_deref() == Some(model.repo.as_str());
    let remove = gtk4::Button::with_label(if confirming {
        "Press again to remove"
    } else {
        "Remove"
    });
    {
        let (pane, repo) = (pane.clone(), model.repo.clone());
        remove.connect_clicked(move |_| {
            if pane.confirming.borrow().as_deref() != Some(repo.as_str()) {
                *pane.confirming.borrow_mut() = Some(repo.clone());
                draw(&pane);
                return;
            }
            *pane.confirming.borrow_mut() = None;
            let repo = repo.clone();
            change(&pane, "Removing the model\u{2026}", move |base, token| {
                health::delete_model(base, token, &repo)
                    .map(|_| format!("{repo} is removed."))
                    .map_err(|end| whelk_server_client::sentence_for_end(&end))
            });
        });
    }
    row.append(&remove);
    row
}

fn pull_form(pane: &Pane) -> gtk4::Box {
    let form = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let repo = gtk4::Entry::new();
    repo.set_placeholder_text(Some("owner/name"));
    repo.set_hexpand(true);
    let quant = gtk4::Entry::new();
    quant.set_placeholder_text(Some("quant, optional"));
    let pull = gtk4::Button::with_label("Pull");
    {
        let (pane, repo, quant) = (pane.clone(), repo.clone(), quant.clone());
        pull.connect_clicked(move |_| {
            let (repo, quant) = (repo.text().to_string(), quant.text().to_string());
            if repo.trim().is_empty() {
                return;
            }
            let said = format!("The pull of {} started.", repo.trim());
            change(&pane, "Starting the pull\u{2026}", move |base, token| {
                health::pull_model(base, token, &repo, Some(quant.as_str()))
                    .map(|()| said)
                    .map_err(|end| whelk_server_client::sentence_for_end(&end))
            });
        });
    }
    form.append(&repo);
    form.append(&quant);
    form.append(&pull);
    form
}

fn budget_form(pane: &Pane, snapshot: &Snapshot) -> gtk4::Box {
    let form = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let current = match &snapshot.health {
        Health::Up(found) => found.disk.as_ref().and_then(|disk| disk.budget_bytes),
        Health::Down { .. } => None,
    };
    let label = match current {
        Some(bytes) => format!("Now {}.", health::format_bytes(bytes)),
        None => "Now none.".to_string(),
    };
    let now = line(&label, false);
    now.set_hexpand(true);
    let entry = gtk4::Entry::new();
    entry.set_placeholder_text(Some("GB, empty for none"));
    let set = gtk4::Button::with_label("Set budget");
    {
        let (pane, entry) = (pane.clone(), entry.clone());
        set.connect_clicked(move |_| {
            let text = entry.text().to_string();
            let said = if text.trim().is_empty() {
                format!("The disk budget is off. {RESTART_NOTE}")
            } else {
                format!("The disk budget is {} GB. {RESTART_NOTE}", text.trim())
            };
            change(&pane, "Writing the setting\u{2026}", move |base, token| {
                health::set_disk_budget(base, token, &text)
                    .map(|()| said)
                    .map_err(|end| whelk_server_client::sentence_for_end(&end))
            });
        });
    }
    form.append(&now);
    form.append(&entry);
    form.append(&set);
    form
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

#[cfg(test)]
mod tests {
    use super::*;
    use whelk_server_client::fake::{FakeHub, OPERATOR_TOKEN};

    #[test]
    fn the_operator_token_shows_the_management_controls() {
        let hub = FakeHub::whelk_server(&["acme/coder-7b"], Vec::new());
        let snapshot = fetch(hub.base_url(), Some(OPERATOR_TOKEN));
        assert!(controls_shown(&snapshot));
        assert!(pulling(&snapshot));
    }

    #[test]
    fn the_update_nudge_shows_for_the_operator_and_hides_for_a_member() {
        let hub = FakeHub::whelk_server(&["acme/coder-7b"], Vec::new());
        let operator = fetch(hub.base_url(), Some(OPERATOR_TOKEN));
        let lines: Vec<String> = operator
            .update
            .iter()
            .flat_map(UpdateStatus::lines)
            .collect();
        assert!(lines.contains(&"An update is available: 2026.11.0.".to_string()));
        assert!(fetch(hub.base_url(), Some("member")).update.is_none());
    }

    #[test]
    fn a_member_token_shows_the_list_and_hides_the_controls() {
        let hub = FakeHub::whelk_server(&["acme/coder-7b"], Vec::new());
        let snapshot = fetch(hub.base_url(), Some("member"));
        assert!(!controls_shown(&snapshot));
        assert_eq!(snapshot.served, vec!["acme/coder-7b".to_string()]);
    }

    #[test]
    fn a_down_server_reads_as_a_custody_sentence() {
        let closed = std::net::TcpListener::bind("127.0.0.1:0").expect("a port");
        let base = format!("http://{}", closed.local_addr().expect("address"));
        drop(closed);
        let snapshot = fetch(&base, Some("member"));
        let Health::Down { sentence, .. } = snapshot.health else {
            panic!("nothing listens there");
        };
        assert!(sentence.contains("FileVault"), "{sentence}");
        assert!(!sentence.contains("os error"), "{sentence}");
    }
}
