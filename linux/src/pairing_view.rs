use std::rc::Rc;

use gtk4::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::*;

use whelk_core::pairing::{
    decode_pairing_code, encode_pairing_code, PairingCode, PairingProblem, RosterEntry,
};

#[derive(Debug, Default, PartialEq, Eq)]
pub struct PairOutcome {
    pub added: u32,
    pub unreachable: Vec<String>,
    pub unsupported: Vec<String>,
    pub presets_installed: u32,
    pub presets_refused: u32,
    pub policy: PolicyOutcome,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum PolicyOutcome {
    #[default]
    NoneOffered,
    Applied,
    StoreFailed,
}

pub struct Effects<'a> {
    pub reachable: &'a dyn Fn(&str) -> bool,
    pub add_server: &'a dyn Fn(crate::store::Server) -> bool,
    pub store_key: &'a dyn Fn(&str, &str) -> bool,
    pub add_preset: &'a dyn Fn(crate::store::Preset) -> bool,
    pub set_policy: &'a dyn Fn(&whelk_core::policy::TeamPolicy) -> bool,
    pub existing: Vec<(String, String)>,
    pub mint_id: &'a dyn Fn(&str) -> String,
    pub now: i64,
}

const INTRO: &str = "Paste a pairing code or a whelk://pair link. It adds the servers it names, \
                     and nothing else. Pairing does not move chat history between your devices.";

const SHARE_INTRO: &str = "A code for another device to paste, or a phone to scan from its \
                           screen. It carries the addresses and names of the servers here, and \
                           never a key: the other device is asked for its own.";

/// This device's roster as a pairing code (RD-1055): every row but the
/// Anthropic one, by name, one address each, no token, the same code `whelk
/// pair` makes in a terminal. Nothing here could make one before, so a Linux
/// desktop could receive a code and never give one.
pub(crate) fn share_code(servers: &[crate::store::Server]) -> Result<String, String> {
    let entries: Vec<RosterEntry> = servers
        .iter()
        .filter(|server| server.kind != whelk_record::store::KIND_ANTHROPIC)
        .map(|server| RosterEntry {
            name: Some(server.name.clone()),
            urls: vec![server.base_url.clone()],
            token: None,
            kind: Some(server.kind.clone()),
            workspace: server.workspace.clone(),
            device_key: None,
        })
        .collect();
    if entries.is_empty() {
        return Err("This device has no servers to share. Add one first.".to_string());
    }
    let invite = whelk_record::key::overlay_invite()
        .ok()
        .flatten()
        .and_then(whelk_core::pairing::overlay_invite_decode);
    let made = encode_pairing_code(entries, None, None, Vec::new(), invite);
    made.url.ok_or_else(|| {
        format!(
            "The roster could not be written as a code: {:?}",
            made.problem
        )
    })
}

const POLICY_APPLIED: &str = "The team's settings";

pub(crate) fn button_label(servers: usize) -> String {
    match servers {
        1 => "Add this server".to_string(),
        n => format!("Add these {n} servers"),
    }
}

fn runs_kind(kind: &str) -> bool {
    [
        crate::setup::KIND_OPENAI_COMPAT,
        crate::setup::KIND_ANTHROPIC,
        crate::setup::KIND_ON_DEVICE,
        crate::setup::KIND_OPENCODE,
        crate::setup::KIND_WHELK_HUB,
        crate::setup::KIND_ACP_DSH,
    ]
    .contains(&kind)
}

pub fn apply(code: &PairingCode, effects: &Effects<'_>) -> PairOutcome {
    let mut outcome = PairOutcome {
        presets_refused: code.presets_refused,
        ..PairOutcome::default()
    };

    if let Some(policy) = &code.policy {
        outcome.policy = if (effects.set_policy)(policy) {
            PolicyOutcome::Applied
        } else {
            PolicyOutcome::StoreFailed
        };
    }

    let mut known = effects.existing.clone();

    for entry in &code.servers {
        let label = entry
            .name
            .as_deref()
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .or_else(|| entry.urls.first().map(String::as_str))
            .unwrap_or("")
            .to_string();
        let Some(url) = entry.urls.iter().find(|url| (effects.reachable)(url)) else {
            if !entry.urls.is_empty() {
                outcome.unreachable.push(label);
            }
            continue;
        };
        let kind = entry
            .kind
            .as_deref()
            .unwrap_or(crate::setup::KIND_OPENAI_COMPAT);
        if !runs_kind(kind) {
            outcome.unsupported.push(label);
            continue;
        }
        let held = known
            .iter()
            .find(|(address, _)| address == url)
            .map(|(_, id)| id.clone());
        let id = held.clone().unwrap_or_else(|| (effects.mint_id)("srv"));
        let server = crate::store::Server {
            id: id.clone(),
            name: if label.is_empty() {
                url.clone()
            } else {
                label.clone()
            },
            base_url: url.clone(),
            kind: kind.to_string(),
            dialect: "generic".to_string(),
            default_model: None,
            has_api_key: entry
                .token
                .as_deref()
                .map(str::trim)
                .is_some_and(|token| !token.is_empty() && (effects.store_key)(&id, token)),
            workspace: entry.workspace.clone(),
            cached_models_json: None,
            shared_from: None,
            created_at: effects.now,
        };
        if (effects.add_server)(server) {
            if held.is_none() {
                known.push((url.clone(), id));
            }
            outcome.added += 1;
        }
    }

    for shared in &code.presets {
        let id = (effects.mint_id)("pre");
        let preset = crate::window::imported_preset(
            shared.clone(),
            whelk_core::preset::PresetOrigin::Team,
            &id,
            effects.now,
        );
        if (effects.add_preset)(preset) {
            outcome.presets_installed += 1;
        }
    }

    outcome
}

pub fn problem_sentence(problem: &PairingProblem) -> String {
    match problem {
        PairingProblem::Malformed => "That doesn't look like a Whelk pairing code. Copy it again, \
                                      including the part that starts whelk."
            .to_string(),
        PairingProblem::UnsupportedVersion { .. } => {
            "That pairing code is for a newer version of Whelk. Update the app to use it."
                .to_string()
        }
        PairingProblem::NoUsableUrl => "That pairing code has no usable server address. \
                                        Regenerate it on the device that made it."
            .to_string(),
        PairingProblem::UnsupportedKind { kind } => format!(
            "That pairing code names a kind of server this version of Whelk doesn't run ({kind}). \
             Update the app, or pair a server it knows."
        ),
        PairingProblem::CloudKeyInCode { .. } => {
            "That pairing code carries a cloud API key, which Whelk refuses to accept: a key in a \
             code is billed to whoever made it. Ask for a code without one, and add your own key \
             here."
                .to_string()
        }
        PairingProblem::TooManyEntries => "That pairing code names more servers or addresses than \
                                           Whelk will accept from one code."
            .to_string(),
    }
}

pub fn sentences(outcome: &PairOutcome) -> Vec<String> {
    let mut lines = Vec::new();
    match outcome.added {
        0 => {}
        1 => lines.push("Added the server.".to_string()),
        n => lines.push(format!("Added {n} servers.")),
    }
    match outcome.presets_installed {
        0 => {}
        1 => lines.push("One preset was added.".to_string()),
        n => lines.push(format!("{n} presets were added.")),
    }
    if let Some(line) = policy_sentence(outcome.policy) {
        lines.push(line);
    }
    for name in &outcome.unreachable {
        lines.push(format!("{name} did not answer, so it was not added."));
    }
    for name in &outcome.unsupported {
        lines.push(format!(
            "{name} is a kind of server this version of Whelk doesn't run, so it was not added. \
             Update the app to add it."
        ));
    }
    if outcome.presets_refused > 0 {
        lines.push(
            if outcome.presets_installed == 0 && outcome.presets_refused > 0 {
                "This code's presets need a newer version of Whelk. The servers were added. \
                 Update the app and paste it again."
            } else {
                "Some of this code's presets need a newer version of Whelk, so they were not \
                 added. The servers and the rest were. Update the app and paste it again."
            }
            .to_string(),
        );
    }
    lines
}

fn policy_sentence(outcome: PolicyOutcome) -> Option<String> {
    match outcome {
        PolicyOutcome::NoneOffered | PolicyOutcome::Applied => None,
        PolicyOutcome::StoreFailed => Some(
            "The team's settings could not be saved to this device, so they are not in force. \
             The servers were added. Try pairing again."
                .to_string(),
        ),
    }
}

pub(crate) fn carries(code: &PairingCode) -> Vec<String> {
    let mut lines = Vec::new();
    for entry in &code.servers {
        let name = entry
            .name
            .as_deref()
            .filter(|name| !name.trim().is_empty())
            .or_else(|| entry.urls.first().map(String::as_str))
            .unwrap_or("a server");
        lines.push(format!("{name} ({})", entry.urls.join(", ")));
        if let Some(workspace) = &entry.workspace {
            lines.push(format!("Work runs in {workspace} on {name}"));
        }
    }
    if !code.presets.is_empty() {
        lines.push(match code.presets.len() {
            1 => "One preset".to_string(),
            n => format!("{n} presets"),
        });
    }
    if code.policy.is_some() {
        lines.push(POLICY_APPLIED.to_string());
    }
    lines
}

pub fn present(app: &Rc<crate::window::App>, parent: &adw::ApplicationWindow) {
    present_with(app, parent, None);
}

/// The dialog with a code already pasted, for a `whelk://pair` link.
pub fn present_with(
    app: &Rc<crate::window::App>,
    parent: &adw::ApplicationWindow,
    initial: Option<&str>,
) {
    let window = adw::Window::new();
    window.set_transient_for(Some(parent));
    window.set_modal(true);
    window.set_title(Some("Pair a server"));
    window.set_default_size(520, 460);

    let body = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
    body.set_margin_top(16);
    body.set_margin_bottom(16);
    body.set_margin_start(16);
    body.set_margin_end(16);

    let intro = gtk4::Label::new(Some(INTRO));
    intro.set_wrap(true);
    intro.set_xalign(0.0);
    intro.add_css_class("whelk-prose");
    body.append(&intro);

    let entry = gtk4::TextView::new();
    entry.set_wrap_mode(gtk4::WrapMode::WordChar);
    entry.set_justification(gtk4::Justification::Left);
    entry.set_hexpand(true);
    entry.add_css_class("whelk-mono");
    if let Some(initial) = initial {
        entry.buffer().set_text(initial);
    }
    let scroller = gtk4::ScrolledWindow::new();
    scroller.set_child(Some(&entry));
    scroller.set_min_content_height(90);
    scroller.set_vexpand(false);
    scroller.set_hexpand(true);
    scroller.set_halign(gtk4::Align::Fill);
    body.append(&scroller);

    let read = gtk4::Button::with_label("Read the code");
    body.append(&read);

    let report = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
    body.append(&report);

    body.append(&heading("Share this device's servers"));
    body.append(&line(SHARE_INTRO, false));
    let share = gtk4::Button::with_label("Make a code");
    share.set_halign(gtk4::Align::Start);
    body.append(&share);
    let shared = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
    body.append(&shared);
    {
        let (app, shared) = (app.clone(), shared.clone());
        share.connect_clicked(move |_| {
            while let Some(child) = shared.first_child() {
                shared.remove(&child);
            }
            match share_code(&app.all_servers()) {
                Ok(url) => {
                    let code = gtk4::Label::new(Some(&url));
                    code.add_css_class("whelk-mono");
                    code.set_wrap(true);
                    code.set_wrap_mode(gtk4::pango::WrapMode::WordChar);
                    code.set_selectable(true);
                    code.set_xalign(0.0);
                    shared.append(&code);
                    let copy = gtk4::Button::with_label("Copy");
                    copy.set_halign(gtk4::Align::Start);
                    {
                        let url = url.clone();
                        copy.connect_clicked(move |copy| copy.display().clipboard().set_text(&url));
                    }
                    shared.append(&copy);
                }
                Err(sentence) => shared.append(&line(&sentence, true)),
            }
        });
    }

    let close = gtk4::Button::with_label("Close");
    close.set_halign(gtk4::Align::End);
    body.append(&close);

    {
        let (app, report, entry) = (app.clone(), report.clone(), entry.clone());
        read.connect_clicked(move |read| {
            while let Some(child) = report.first_child() {
                report.remove(&child);
            }
            let buffer = entry.buffer();
            let raw = buffer
                .text(&buffer.start_iter(), &buffer.end_iter(), false)
                .to_string();
            let decoded = decode_pairing_code(raw);
            if let Some(problem) = decoded.problem {
                report.append(&line(&problem_sentence(&problem), true));
                return;
            }
            let Some(code) = decoded.code else {
                report.append(&line(&problem_sentence(&PairingProblem::Malformed), true));
                return;
            };
            report.append(&heading("Carries"));
            for item in carries(&code) {
                report.append(&line(&item, false));
            }
            let ask = button_label(code.servers.len());
            let apply_button = gtk4::Button::with_label(&ask);
            report.append(&apply_button);

            let (app, report, read) = (app.clone(), report.clone(), read.clone());
            apply_button.connect_clicked(move |apply_button| {
                apply_button.set_sensitive(false);
                read.set_sensitive(false);

                let candidates: Vec<String> = code
                    .servers
                    .iter()
                    .flat_map(|entry| entry.urls.iter().cloned())
                    .collect();
                let (sender, receiver) = std::sync::mpsc::channel();
                std::thread::spawn(move || {
                    let up: std::collections::HashSet<String> = candidates
                        .into_iter()
                        .filter(|url| crate::discovery::http_probe(url))
                        .collect();
                    let _ = sender.send(up);
                });

                while let Some(child) = report.first_child() {
                    report.remove(&child);
                }
                report.append(&line("Looking for each server…", false));

                let (app, report, read, code, apply_button) = (
                    app.clone(),
                    report.clone(),
                    read.clone(),
                    code.clone(),
                    apply_button.clone(),
                );
                gtk4::glib::timeout_add_local(std::time::Duration::from_millis(60), move || {
                    let up = match receiver.try_recv() {
                        Ok(up) => up,
                        Err(std::sync::mpsc::TryRecvError::Empty) => {
                            return gtk4::glib::ControlFlow::Continue
                        }
                        Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                            while let Some(child) = report.first_child() {
                                report.remove(&child);
                            }
                            report.append(&line(
                                "The servers in that code could not be reached. Nothing was added.",
                                true,
                            ));
                            read.set_sensitive(true);
                            apply_button.set_sensitive(true);
                            return gtk4::glib::ControlFlow::Break;
                        }
                    };
                    let outcome = apply_here(&app, &code, &up);
                    while let Some(child) = report.first_child() {
                        report.remove(&child);
                    }
                    for sentence in sentences(&outcome) {
                        report.append(&line(&sentence, false));
                    }
                    join_the_offered_network(&app, &code, &report);
                    read.set_sensitive(true);
                    gtk4::glib::ControlFlow::Break
                });
            });
        });
    }

    {
        let window = window.clone();
        close.connect_clicked(move |_| window.close());
    }

    window.set_content(Some(&body));
    window.present();
}

pub(crate) fn apply_here(
    app: &Rc<crate::window::App>,
    code: &PairingCode,
    up: &std::collections::HashSet<String>,
) -> PairOutcome {
    let existing = app
        .all_servers()
        .into_iter()
        .map(|row| (row.base_url, row.id))
        .collect();
    let effects = Effects {
        reachable: &|url| up.contains(url),
        add_server: &|server| {
            app.add_refusal(&server.kind, &server.base_url).is_none()
                && app.save_server(&server).is_ok()
        },
        store_key: &|id, token| crate::key::store_server_key(id, token).is_ok(),
        add_preset: &|preset| app.save_preset(&preset).is_ok(),
        set_policy: &|policy| app.save_team_policy(policy).is_ok(),
        existing,
        mint_id: &crate::window::mint_id,
        // Milliseconds, like every row the app writes: the roster sorts by
        // created_at, and a seconds value would sort a paired row first.
        now: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|since| since.as_millis() as i64)
            .unwrap_or(0),
    };
    apply(code, &effects)
}

pub(crate) fn join_the_offered_network(
    app: &Rc<crate::window::App>,
    code: &PairingCode,
    report: &gtk4::Box,
) {
    if code.overlay.is_none() {
        return;
    }
    let Some(inputs) = crate::overlay::inputs(app) else {
        return;
    };
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = sender.send(crate::overlay_view::sentence(&crate::overlay::join_with(
            &inputs,
        )));
    });
    let report = report.clone();
    gtk4::glib::timeout_add_local(std::time::Duration::from_millis(120), move || {
        let said = match receiver.try_recv() {
            Ok(said) => said,
            Err(std::sync::mpsc::TryRecvError::Empty) => return gtk4::glib::ControlFlow::Continue,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                "The private network was not joined, and nothing says why. Open Settings and press \
                 Join."
                    .to_string()
            }
        };
        report.append(&line(&said, false));
        gtk4::glib::ControlFlow::Break
    });
}

fn heading(text: &str) -> gtk4::Label {
    let label = gtk4::Label::new(Some(text));
    label.add_css_class("whelk-group-label");
    label.set_xalign(0.0);
    label
}

fn line(text: &str, failure: bool) -> gtk4::Label {
    let label = gtk4::Label::new(Some(text));
    label.set_wrap(true);
    label.set_xalign(0.0);
    label.add_css_class(if failure {
        "whelk-failure"
    } else {
        "whelk-prose"
    });
    label
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_share_code_carries_the_roster_by_name_and_never_a_key() {
        let row = |name: &str, kind: &str, url: &str| crate::store::Server {
            id: format!("srv-{name}"),
            name: name.to_string(),
            base_url: url.to_string(),
            kind: kind.to_string(),
            dialect: "generic".to_string(),
            default_model: Some("qwen3".to_string()),
            has_api_key: true,
            workspace: None,
            cached_models_json: None,
            shared_from: None,
            created_at: 1,
        };
        let servers = vec![
            row(
                "Home",
                crate::setup::KIND_WHELK_HUB,
                "http://100.64.0.2:41235",
            ),
            row(
                "Cloud",
                whelk_record::store::KIND_ANTHROPIC,
                "https://api.anthropic.com",
            ),
        ];
        let url = super::share_code(&servers).expect("a code");
        assert!(url.starts_with("whelk://pair"), "{url}");
        let code = super::decode_pairing_code(url).code.expect("decodes");
        assert_eq!(code.servers.len(), 1, "the Anthropic row is not shared");
        assert_eq!(code.servers[0].name.as_deref(), Some("Home"));
        assert_eq!(
            code.servers[0].urls,
            vec!["http://100.64.0.2:41235".to_string()]
        );
        assert_eq!(code.servers[0].token, None, "a key stays on this device");
        let refused = super::share_code(&servers[1..]).expect_err("nothing to share");
        assert!(refused.contains("no servers"), "{refused}");
    }

    use super::*;
    use std::cell::RefCell;

    fn one_server() -> PairingCode {
        let decoded = decode_pairing_code(encode(
            r#"{"version":2,"servers":[{"urls":["https://chat.local:1234"],"name":"Studio"}]}"#,
        ));
        decoded.code.expect("a v2 roster decodes")
    }

    fn tokened_code() -> PairingCode {
        let decoded = decode_pairing_code(encode(concat!(
            r#"{"version":2,"servers":[{"urls":["https://chat.local:1234"],"#,
            r#""name":"Studio","token":"bearer-abc"}]}"#
        )));
        let code = decoded.code.expect("a tokened roster decodes");
        assert_eq!(
            code.servers[0].token.as_deref(),
            Some("bearer-abc"),
            "the core must keep a non-cloud token, or every case below proves nothing"
        );
        code
    }

    fn encode(json: &str) -> String {
        const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
        let (mut acc, mut bits) = (0u32, 0u32);
        let mut out = String::new();
        for byte in json.as_bytes() {
            acc = (acc << 8) | u32::from(*byte);
            bits += 8;
            while bits >= 6 {
                bits -= 6;
                out.push(A[((acc >> bits) & 0x3F) as usize] as char);
            }
        }
        if bits > 0 {
            out.push(A[((acc << (6 - bits)) & 0x3F) as usize] as char);
        }
        out
    }

    struct Recorder {
        servers: RefCell<Vec<crate::store::Server>>,
        presets: RefCell<Vec<crate::store::Preset>>,
        keys: RefCell<Vec<(String, String)>>,
        policies: RefCell<Vec<whelk_core::policy::TeamPolicy>>,
    }

    impl Recorder {
        fn new() -> Self {
            Self {
                servers: RefCell::new(Vec::new()),
                presets: RefCell::new(Vec::new()),
                keys: RefCell::new(Vec::new()),
                policies: RefCell::new(Vec::new()),
            }
        }
    }

    macro_rules! effects {
        ($recorder:expr, $reachable:expr) => {
            effects!($recorder, $reachable, true)
        };
        ($recorder:expr, $reachable:expr, $policy_ok:expr) => {
            Effects {
                reachable: &$reachable,
                add_server: &|server: crate::store::Server| {
                    $recorder.servers.borrow_mut().push(server);
                    true
                },
                store_key: &|id: &str, token: &str| {
                    $recorder
                        .keys
                        .borrow_mut()
                        .push((id.to_string(), token.to_string()));
                    true
                },
                add_preset: &|preset: crate::store::Preset| {
                    $recorder.presets.borrow_mut().push(preset);
                    true
                },
                set_policy: &|policy: &whelk_core::policy::TeamPolicy| {
                    $recorder.policies.borrow_mut().push(policy.clone());
                    $policy_ok
                },
                existing: Vec::new(),
                mint_id: &|prefix: &str| format!("{prefix}-1"),
                now: 1_800_000_000,
            }
        };
    }

    fn policy_code() -> PairingCode {
        let decoded = decode_pairing_code(encode(concat!(
            r#"{"version":2,"servers":[{"urls":["https://chat.local:1234"],"name":"Studio"}],"#,
            r#""policy":{"set_by":"Acme","lock_servers":true,"allow_cloud":false,"#,
            r#""connector_allowlist":["github"]}}"#
        )));
        let code = decoded.code.expect("a code with a policy decodes");
        assert!(
            code.policy.is_some(),
            "this fixture must carry a policy, or every case below passes for the wrong reason"
        );
        code
    }

    #[test]
    fn a_code_carrying_a_policy_stores_it() {
        let recorder = Recorder::new();
        let out = apply(&policy_code(), &effects!(recorder, |_: &str| true));
        assert_eq!(out.policy, PolicyOutcome::Applied);
        let stored = recorder.policies.borrow();
        assert_eq!(stored.len(), 1);
        assert!(stored[0].lock_servers);
        assert!(!stored[0].allow_cloud);
        assert_eq!(stored[0].set_by.as_deref(), Some("Acme"));
        assert_eq!(
            stored[0].connector_allowlist.as_deref(),
            Some(&["github".to_string()][..])
        );
        assert_eq!(out.added, 1);
    }

    #[test]
    fn a_code_with_no_policy_leaves_the_one_this_device_holds() {
        let recorder = Recorder::new();
        let out = apply(&one_server(), &effects!(recorder, |_: &str| true));
        assert!(
            recorder.policies.borrow().is_empty(),
            "a policy was written"
        );
        assert_eq!(out.policy, PolicyOutcome::NoneOffered);
        assert!(
            !sentences(&out)
                .iter()
                .any(|line| line.contains("team's settings")),
            "{:?}",
            sentences(&out)
        );
        assert_eq!(out.added, 1);
    }

    #[test]
    fn a_policy_the_record_refuses_is_said_out_loud() {
        let recorder = Recorder::new();
        let out = apply(&policy_code(), &effects!(recorder, |_: &str| true, false));
        assert_eq!(out.policy, PolicyOutcome::StoreFailed);
        assert_eq!(out.added, 1);
        let said = sentences(&out);
        assert!(
            said.iter().any(|line| line.contains("could not be saved")),
            "{said:?}"
        );
        assert!(
            said.iter().any(|line| line.contains("Added the server.")),
            "{said:?}"
        );
    }

    #[test]
    fn a_codes_workspace_lands_on_the_row_so_a_new_conversation_arms() {
        let code = decode_pairing_code(encode(
            r#"{"version":2,"servers":[{"urls":["http://hub.local:41235"],"name":"Hub","kind":"whelk_daemon","workspace":"/srv/whelk"}]}"#,
        ))
        .code
        .expect("decodes");
        let recorder = Recorder::new();
        let out = apply(&code, &effects!(recorder, |_: &str| true));
        assert_eq!(out.added, 1);
        assert_eq!(
            recorder.servers.borrow()[0].workspace.as_deref(),
            Some("/srv/whelk"),
            "a paired Whelk Server with no workspace opens plain chats and never says why"
        );
        assert!(
            carries(&code)
                .iter()
                .any(|line| line == "Work runs in /srv/whelk on Hub"),
            "{:?}",
            carries(&code)
        );
    }

    #[test]
    fn a_reachable_server_is_added_and_said() {
        let recorder = Recorder::new();
        let out = apply(&one_server(), &effects!(recorder, |_: &str| true));
        assert_eq!(out.added, 1);
        assert_eq!(
            recorder.servers.borrow()[0].base_url,
            "https://chat.local:1234"
        );
        assert_eq!(recorder.servers.borrow()[0].name, "Studio");
        assert!(!recorder.servers.borrow()[0].has_api_key);
        assert_eq!(sentences(&out), vec!["Added the server.".to_string()]);
    }

    #[test]
    fn a_dsh_harness_row_is_a_kind_this_client_runs() {
        let code = decode_pairing_code(encode(concat!(
            r#"{"version":2,"servers":[{"urls":["https://hub.local:41235"],"#,
            r#""name":"Harness","kind":"acp_dsh"}]}"#
        )))
        .code
        .expect("a roster carrying acp_dsh decodes");
        let recorder = Recorder::new();
        let out = apply(&code, &effects!(recorder, |_: &str| true));
        assert_eq!(out.added, 1);
        assert!(out.unsupported.is_empty());
        assert_eq!(
            recorder.servers.borrow()[0].kind,
            crate::setup::KIND_ACP_DSH
        );
    }

    #[test]
    fn a_bearer_token_in_a_code_reaches_the_keyring() {
        let code = tokened_code();
        let recorder = Recorder::new();
        let out = apply(&code, &effects!(recorder, |_: &str| true));
        assert_eq!(out.added, 1);
        let keys = recorder.keys.borrow();
        assert_eq!(keys.len(), 1, "the token was dropped");
        assert_eq!(keys[0].1, "bearer-abc");
        assert_eq!(
            keys[0].0,
            recorder.servers.borrow()[0].id,
            "keyed by its row"
        );
        assert!(
            recorder.servers.borrow()[0].has_api_key,
            "the flag follows the keyring, so a row that holds one says so"
        );
    }

    #[test]
    fn a_keyring_that_refuses_a_token_leaves_the_flag_false() {
        let code = tokened_code();
        let recorder = Recorder::new();
        let mut what = effects!(recorder, |_: &str| true);
        what.store_key = &|_, _| false;
        let out = apply(&code, &what);
        assert_eq!(out.added, 1);
        assert!(
            !recorder.servers.borrow()[0].has_api_key,
            "a row claiming a key the keyring never took sends every turn without one"
        );
    }

    #[test]
    fn a_code_with_no_token_never_touches_the_keyring() {
        let recorder = Recorder::new();
        let out = apply(&one_server(), &effects!(recorder, |_: &str| true));
        assert_eq!(out.added, 1);
        assert!(recorder.keys.borrow().is_empty());
        assert!(!recorder.servers.borrow()[0].has_api_key);
    }

    #[test]
    fn an_unreachable_server_is_named() {
        let recorder = Recorder::new();
        let out = apply(&one_server(), &effects!(recorder, |_: &str| false));
        assert_eq!(out.added, 0);
        assert!(recorder.servers.borrow().is_empty());
        assert_eq!(out.unreachable, vec!["Studio".to_string()]);
        assert_eq!(
            sentences(&out),
            vec!["Studio did not answer, so it was not added.".to_string()]
        );
    }

    #[test]
    fn the_first_address_that_answers_is_the_one_stored() {
        let decoded = decode_pairing_code(encode(
            r#"{"version":2,"servers":[{"urls":["https://away.local:1234","https://here.local:1234"],"name":"Studio"}]}"#,
        ));
        let code = decoded.code.expect("two addresses decode");
        let recorder = Recorder::new();
        let out = apply(&code, &effects!(recorder, |url: &str| url.contains("here")));
        assert_eq!(out.added, 1);
        assert_eq!(
            recorder.servers.borrow()[0].base_url,
            "https://here.local:1234"
        );
    }

    #[test]
    fn an_address_already_on_the_roster_is_updated_rather_than_duplicated() {
        let recorder = Recorder::new();
        let mut what = effects!(recorder, |_: &str| true);
        what.existing = vec![(
            "https://chat.local:1234".to_string(),
            "already-here".to_string(),
        )];
        let out = apply(&one_server(), &what);
        assert_eq!(out.added, 1);
        let written = recorder.servers.borrow();
        assert_eq!(
            written.len(),
            1,
            "a second row is a duplicate nobody asked for"
        );
        assert_eq!(
            written[0].id, "already-here",
            "the row keeps its id, so nothing that points at it dangles"
        );
    }

    #[test]
    fn the_copy_matches_the_other_clients() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("the crate sits inside the repository")
            .join("android/app/src/main/res/values/strings.xml");
        let text = std::fs::read_to_string(path).expect("Android's strings");
        let android = |name: &str| -> String {
            let open = format!("<string name=\"{name}\">");
            let start = text.find(&open).unwrap_or_else(|| panic!("no {name}")) + open.len();
            let end = start + text[start..].find("</string>").expect("closed");
            text[start..end].replace("\\'", "'")
        };

        assert_eq!(
            problem_sentence(&PairingProblem::Malformed),
            android("pair_malformed")
        );
        assert_eq!(
            problem_sentence(&PairingProblem::UnsupportedVersion { version: 9 }),
            android("pair_unsupported_version")
        );
        assert_eq!(
            problem_sentence(&PairingProblem::NoUsableUrl),
            android("pair_no_usable_url")
        );
        assert_eq!(
            problem_sentence(&PairingProblem::CloudKeyInCode {
                kind: "anthropic".to_string()
            }),
            android("pair_cloud_key")
        );
        assert_eq!(
            problem_sentence(&PairingProblem::TooManyEntries),
            android("pair_too_many")
        );
        assert_eq!(
            problem_sentence(&PairingProblem::UnsupportedKind {
                kind: "pi".to_string()
            }),
            android("pair_unsupported_kind").replace("%1$s", "pi")
        );

        let unreachable = PairOutcome {
            unreachable: vec!["Studio".to_string()],
            ..PairOutcome::default()
        };
        assert_eq!(
            sentences(&unreachable)[0],
            android("pair_unreachable").replace("%1$s", "Studio")
        );
        let unsupported = PairOutcome {
            unsupported: vec!["Studio".to_string()],
            ..PairOutcome::default()
        };
        assert_eq!(
            sentences(&unsupported)[0],
            android("pair_apply_unsupported").replace("%1$s", "Studio")
        );
        let refused_presets = PairOutcome {
            presets_refused: 2,
            ..PairOutcome::default()
        };
        assert_eq!(
            sentences(&refused_presets)[0],
            android("pair_presets_need_update")
        );
        assert_eq!(
            INTRO,
            android("pair_intro"),
            "the dialog's opening sentence"
        );

        let plural = |name: &str, quantity: &str| -> String {
            let open = format!("<plurals name=\"{name}\">");
            let start = text.find(&open).unwrap_or_else(|| panic!("no {name}")) + open.len();
            let end = start + text[start..].find("</plurals>").expect("closed");
            let block = &text[start..end];
            let item = format!("<item quantity=\"{quantity}\">");
            let from = block.find(&item).expect("quantity") + item.len();
            let to = from + block[from..].find("</item>").expect("closed");
            block[from..to].replace("\\'", "'")
        };
        assert_eq!(button_label(1), plural("pair_add", "one"));
        assert_eq!(
            button_label(3),
            plural("pair_add", "other").replace("%1$d", "3")
        );
        assert_eq!(
            sentences(&PairOutcome {
                added: 1,
                ..PairOutcome::default()
            })[0],
            plural("pair_added", "one")
        );
        assert_eq!(
            sentences(&PairOutcome {
                added: 4,
                ..PairOutcome::default()
            })[0],
            plural("pair_added", "other").replace("%1$d", "4")
        );
    }
}
