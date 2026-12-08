use std::cell::RefCell;
use std::rc::Rc;

use gtk4::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::*;

use crate::window::App;

pub fn present(app: &Rc<App>, parent: &gtk4::Window) {
    let hubs = app.hubs();
    let Some(server) = hubs.into_iter().next() else {
        return;
    };
    let base_url = server.base_url.clone();
    let token = whelk_record::key::server_key(&server.id).ok().flatten();

    let window = adw::Window::new();
    window.set_transient_for(Some(parent));
    window.set_modal(true);
    window.set_title(Some("Approve a partner"));
    window.set_default_size(560, 640);

    let body = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
    body.set_margin_top(16);
    body.set_margin_bottom(16);
    body.set_margin_start(16);
    body.set_margin_end(16);

    let intro = line(
        &format!(
            "Mint a grant so a partner app can run inference on {}. Pick the models it may call, \
             a rate, and how long the grant lives. Only the request leaves this device.",
            server.name
        ),
        false,
    );
    body.append(&intro);

    let partner = gtk4::Entry::new();
    partner.set_placeholder_text(Some("The partner app's name"));
    body.append(&label("Partner"));
    body.append(&partner);

    let rate = gtk4::Entry::new();
    rate.set_text("0");
    body.append(&label("Calls a minute (0 for no limit)"));
    body.append(&rate);

    let expires = gtk4::Entry::new();
    expires.set_text("24");
    body.append(&label("Expires in hours"));
    body.append(&expires);

    let renewable = gtk4::CheckButton::with_label("Renewable");
    body.append(&renewable);
    body.append(&line(
        "The partner app can renew this grant before it expires, so it lasts until you revoke it.",
        false,
    ));

    body.append(&label("Models the partner may call"));
    let model_box = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
    let scroller = gtk4::ScrolledWindow::new();
    scroller.set_min_content_height(180);
    scroller.set_child(Some(&model_box));
    body.append(&scroller);

    let checks: Rc<RefCell<Vec<(String, gtk4::CheckButton)>>> = Rc::new(RefCell::new(Vec::new()));
    let loading = line("Reading the server's models\u{2026}", false);
    model_box.append(&loading);

    let mint = gtk4::Button::with_label("Mint the grant");
    body.append(&mint);
    let report = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
    body.append(&report);

    body.append(&label("Renewable grants"));
    let grants_box = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
    body.append(&grants_box);

    let close = gtk4::Button::with_label("Close");
    close.set_halign(gtk4::Align::End);
    body.append(&close);
    {
        let window = window.clone();
        close.connect_clicked(move |_| window.close());
    }

    fetch_models(&base_url, token.clone(), &model_box, &checks);
    fetch_grants(base_url.clone(), token.clone(), grants_box.clone());

    {
        let (base_url, token, partner, rate, expires, renewable, checks, report, mint, grants_box) = (
            base_url.clone(),
            token.clone(),
            partner.clone(),
            rate.clone(),
            expires.clone(),
            renewable.clone(),
            checks.clone(),
            report.clone(),
            mint.clone(),
            grants_box.clone(),
        );
        let handle = mint.clone();
        handle.connect_clicked(move |_| {
            while let Some(child) = report.first_child() {
                report.remove(&child);
            }
            let (models, rate_per_min, expires_seconds) =
                match validate(&partner, &rate, &expires, &checks) {
                    Ok(scope) => scope,
                    Err(sentence) => {
                        report.append(&line(&sentence, true));
                        return;
                    }
                };
            let partner_name = partner.text().trim().to_string();
            let renewable = renewable.is_active();
            mint.set_sensitive(false);
            report.append(&line("Minting\u{2026}", false));

            let (sender, receiver) = std::sync::mpsc::channel();
            {
                let (base_url, token) = (base_url.clone(), token.clone());
                std::thread::spawn(move || {
                    let answer = whelk_server_client::mint_partner_grant(
                        &base_url,
                        token.as_deref(),
                        &partner_name,
                        &models,
                        rate_per_min,
                        expires_seconds,
                        renewable,
                    )
                    .map_err(|end| {
                        end.said()
                            .unwrap_or_else(|| whelk_server_client::sentence_for_end(&end))
                    });
                    let _ = sender.send(answer);
                });
            }
            let (report, mint, grants_box) = (report.clone(), mint.clone(), grants_box.clone());
            let (base_url, token) = (base_url.clone(), token.clone());
            gtk4::glib::timeout_add_local(std::time::Duration::from_millis(60), move || {
                let answer = match receiver.try_recv() {
                    Ok(answer) => answer,
                    Err(std::sync::mpsc::TryRecvError::Empty) => {
                        return gtk4::glib::ControlFlow::Continue
                    }
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        Err("The mint did not finish. Try again.".to_string())
                    }
                };
                while let Some(child) = report.first_child() {
                    report.remove(&child);
                }
                mint.set_sensitive(true);
                match answer {
                    Ok(grant) => {
                        show_grant(&report, &grant, renewable);
                        if renewable {
                            fetch_grants(base_url.clone(), token.clone(), grants_box.clone());
                        }
                    }
                    Err(sentence) => report.append(&line(&sentence, true)),
                }
                gtk4::glib::ControlFlow::Break
            });
        });
    }

    window.set_content(Some(&body));
    window.present();
}

fn fetch_models(
    base_url: &str,
    token: Option<String>,
    model_box: &gtk4::Box,
    checks: &Rc<RefCell<Vec<(String, gtk4::CheckButton)>>>,
) {
    let (sender, receiver) = std::sync::mpsc::channel();
    {
        let base_url = base_url.to_string();
        std::thread::spawn(move || {
            let answer = whelk_server_client::served_models(&base_url, token.as_deref())
                .map_err(|end| whelk_server_client::sentence_for_end(&end));
            let _ = sender.send(answer);
        });
    }
    let (model_box, checks) = (model_box.clone(), checks.clone());
    gtk4::glib::timeout_add_local(std::time::Duration::from_millis(60), move || {
        let answer = match receiver.try_recv() {
            Ok(answer) => answer,
            Err(std::sync::mpsc::TryRecvError::Empty) => return gtk4::glib::ControlFlow::Continue,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                Err("The model list could not be read.".to_string())
            }
        };
        while let Some(child) = model_box.first_child() {
            model_box.remove(&child);
        }
        match answer {
            Ok(models) if models.is_empty() => {
                model_box.append(&line("The server serves no models.", false));
            }
            Ok(models) => {
                for model in models {
                    let check = gtk4::CheckButton::with_label(&model.id);
                    if model.cloud {
                        let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
                        row.append(&check);
                        let badge = gtk4::Label::new(Some("CLOUD"));
                        badge.add_css_class("whelk-seal");
                        badge.set_valign(gtk4::Align::Center);
                        row.append(&badge);
                        model_box.append(&row);
                    } else {
                        model_box.append(&check);
                    }
                    checks.borrow_mut().push((model.id, check));
                }
            }
            Err(sentence) => model_box.append(&line(&sentence, true)),
        }
        gtk4::glib::ControlFlow::Break
    });
}

fn fetch_grants(base_url: String, token: Option<String>, grants_box: gtk4::Box) {
    let (sender, receiver) = std::sync::mpsc::channel();
    {
        let (base_url, token) = (base_url.clone(), token.clone());
        std::thread::spawn(move || {
            let answer = whelk_server_client::renewable_partner_grants(&base_url, token.as_deref())
                .map_err(|end| whelk_server_client::sentence_for_end(&end));
            let _ = sender.send(answer);
        });
    }
    gtk4::glib::timeout_add_local(std::time::Duration::from_millis(60), move || {
        let answer = match receiver.try_recv() {
            Ok(answer) => answer,
            Err(std::sync::mpsc::TryRecvError::Empty) => return gtk4::glib::ControlFlow::Continue,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                Err("The renewable grants could not be read.".to_string())
            }
        };
        while let Some(child) = grants_box.first_child() {
            grants_box.remove(&child);
        }
        match answer {
            Ok(grants) if grants.is_empty() => {
                grants_box.append(&line("No renewable grant is live on this server.", false));
            }
            Ok(grants) => {
                for grant in grants {
                    grants_box.append(&grant_row(&base_url, &token, &grants_box, grant));
                }
            }
            Err(sentence) => grants_box.append(&line(&sentence, true)),
        }
        gtk4::glib::ControlFlow::Break
    });
}

fn grant_row(
    base_url: &str,
    token: &Option<String>,
    grants_box: &gtk4::Box,
    grant: whelk_server_client::RenewableGrant,
) -> gtk4::Box {
    let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let text = line(&grant_line(&grant), false);
    text.set_hexpand(true);
    row.append(&text);
    let revoke = gtk4::Button::with_label("Revoke");
    let (base_url, token, grants_box) = (base_url.to_string(), token.clone(), grants_box.clone());
    revoke.connect_clicked(move |button| {
        let Some(window) = button.root().and_downcast::<gtk4::Window>() else {
            return;
        };
        let ask = adw::MessageDialog::new(
            Some(&window),
            Some(&format!("Revoke the grant for {}?", grant.partner)),
            Some("The partner app loses access at once and cannot renew. This cannot be undone."),
        );
        ask.add_response("cancel", "Cancel");
        ask.add_response("revoke", "Revoke");
        ask.set_response_appearance("revoke", adw::ResponseAppearance::Destructive);
        ask.set_default_response(Some("cancel"));
        ask.set_close_response("cancel");
        let (base_url, token, grants_box, id) = (
            base_url.clone(),
            token.clone(),
            grants_box.clone(),
            grant.id.clone(),
        );
        ask.connect_response(None, move |_, response| {
            if response != "revoke" {
                return;
            }
            let (sender, receiver) = std::sync::mpsc::channel();
            {
                let (base_url, token, id) = (base_url.clone(), token.clone(), id.clone());
                std::thread::spawn(move || {
                    let answer =
                        whelk_server_client::revoke_partner_grant(&base_url, token.as_deref(), &id)
                            .map_err(|end| {
                                end.said()
                                    .unwrap_or_else(|| whelk_server_client::sentence_for_end(&end))
                            });
                    let _ = sender.send(answer);
                });
            }
            let (base_url, token, grants_box) =
                (base_url.clone(), token.clone(), grants_box.clone());
            gtk4::glib::timeout_add_local(std::time::Duration::from_millis(60), move || {
                match receiver.try_recv() {
                    Err(std::sync::mpsc::TryRecvError::Empty) => {
                        return gtk4::glib::ControlFlow::Continue
                    }
                    Ok(Err(sentence)) => grants_box.append(&line(&sentence, true)),
                    _ => fetch_grants(base_url.clone(), token.clone(), grants_box.clone()),
                }
                gtk4::glib::ControlFlow::Break
            });
        });
        ask.present();
    });
    row.append(&revoke);
    row
}

fn grant_line(grant: &whelk_server_client::RenewableGrant) -> String {
    format!("{}: {}", grant.partner, grant.allowed_models.join(", "))
}

fn validate(
    partner: &gtk4::Entry,
    rate: &gtk4::Entry,
    expires: &gtk4::Entry,
    checks: &Rc<RefCell<Vec<(String, gtk4::CheckButton)>>>,
) -> Result<(Vec<String>, u32, i64), String> {
    if partner.text().trim().is_empty() {
        return Err("Name the partner app this grant is for.".to_string());
    }
    let models: Vec<String> = checks
        .borrow()
        .iter()
        .filter(|(_, check)| check.is_active())
        .map(|(id, _)| id.clone())
        .collect();
    if models.is_empty() {
        return Err("Pick at least one model the partner may call.".to_string());
    }
    let rate_per_min: u32 = rate
        .text()
        .trim()
        .parse()
        .map_err(|_| "The rate is a whole number of calls a minute, or 0.".to_string())?;
    let hours: i64 = expires
        .text()
        .trim()
        .parse()
        .map_err(|_| "The expiry is a whole number of hours.".to_string())?;
    if hours <= 0 {
        return Err("The expiry is a whole number of hours, at least 1.".to_string());
    }
    if hours > 720 {
        return Err("A grant lasts 720 hours (30 days) at most.".to_string());
    }
    Ok((models, rate_per_min, hours * 3600))
}

fn show_grant(report: &gtk4::Box, grant: &str, renewable: bool) {
    report.append(&line(
        "The partner app scans this once to run inference on your server.",
        false,
    ));
    report.append(&qr_area(grant));
    let token = gtk4::Label::new(Some(grant));
    token.set_wrap(true);
    token.set_wrap_mode(gtk4::pango::WrapMode::Char);
    token.set_xalign(0.0);
    token.set_selectable(true);
    token.add_css_class("whelk-mono");
    report.append(&token);
    report.append(&line(grant_note(renewable), false));
}

fn grant_note(renewable: bool) -> &'static str {
    if renewable {
        "The partner app can renew this grant, so it lasts until you revoke it. Revoke it under \
         Renewable grants below."
    } else {
        "A grant cannot be recalled before it expires. To end access sooner, rotate the org \
         sub-key, which lapses every seat too."
    }
}

pub(crate) fn qr_area(grant: &str) -> gtk4::DrawingArea {
    let area = gtk4::DrawingArea::new();
    area.set_content_width(240);
    area.set_content_height(240);
    area.set_halign(gtk4::Align::Start);
    let Some(code) = whelk_core::qr::qr_modules(grant.to_string()) else {
        return area;
    };
    area.set_draw_func(move |_, cr, width, height| {
        let modules = code.width as usize;
        let quiet = 4usize;
        let side = (modules + quiet * 2) as f64;
        let scale = (width.min(height) as f64) / side;
        cr.set_source_rgb(1.0, 1.0, 1.0);
        let _ = cr.paint();
        cr.set_source_rgb(0.0, 0.0, 0.0);
        for y in 0..modules {
            for x in 0..modules {
                if code.dark[y * modules + x] {
                    let px = (x + quiet) as f64 * scale;
                    let py = (y + quiet) as f64 * scale;
                    cr.rectangle(px, py, scale, scale);
                }
            }
        }
        let _ = cr.fill();
    });
    area
}

fn label(text: &str) -> gtk4::Label {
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
    fn the_grant_note_states_what_a_renewable_grant_costs() {
        assert!(super::grant_note(true).contains("until you revoke it"));
        assert!(super::grant_note(false).contains("cannot be recalled"));
        assert!(!super::grant_note(true).contains("whelk partner"));
    }

    #[test]
    fn a_renewable_grant_row_names_the_partner_and_its_models() {
        let grant = whelk_server_client::RenewableGrant {
            id: "c1".into(),
            partner: "Klik".into(),
            allowed_models: vec!["local/qwen".into(), "local/llama".into()],
            expires_at: 9,
        };
        assert_eq!(super::grant_line(&grant), "Klik: local/qwen, local/llama");
    }
}
