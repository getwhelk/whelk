use whelk_linux::{fonts, key, speed, store, theme, window};

use libadwaita as adw;
use libadwaita::prelude::*;

fn data_directory() -> std::path::PathBuf {
    whelk_record::data_directory()
}

fn main() -> glib_exit::ExitCode {
    let launched = std::time::Instant::now();
    fonts::install(&data_directory());

    if let Ok(now) = gtk4::glib::DateTime::now_local() {
        let offset_minutes = now.utc_offset().as_seconds() / 60;
        let zone = now.timezone().identifier().to_string();
        whelk_server_client::set_local_timezone(zone, offset_minutes);
    }

    let application = adw::Application::builder()
        .application_id("app.whelk.Whelk")
        .flags(gtk4::gio::ApplicationFlags::HANDLES_OPEN)
        .build();

    application.connect_startup(|_| theme::install());

    let pending: std::rc::Rc<std::cell::RefCell<Vec<String>>> = Default::default();

    {
        let pending = pending.clone();
        application.connect_open(move |application, files, _| {
            application.activate();
            for file in files {
                let full = file.uri().to_string();
                if !full.starts_with("whelk://") {
                    continue;
                }
                let ready = application
                    .active_window()
                    .filter(is_ready)
                    .or_else(|| application.windows().into_iter().find(is_ready));
                match ready {
                    Some(window) => open_link(&window, &full),
                    None => pending.borrow_mut().push(full),
                }
            }
        });
    }

    application.connect_activate(move |application| {
        let shell = window::shell(application);
        shell.present();
        speed::note_first_frame(&shell, launched);

        let (application, pending) = (application.clone(), pending.clone());
        gtk4::glib::spawn_future_local(async move {
            let opened = gtk4::gio::spawn_blocking(|| open_record(data_directory())).await;
            let (store, database, key) =
                match opened {
                    Ok(Ok(opened)) => opened,
                    Ok(Err(sentence)) => return present_failure(&shell, &sentence),
                    Err(_) => return present_failure(
                        &shell,
                        "Whelk stopped while it opened its record. Quit Whelk and open it again.",
                    ),
                };
            let app = window::App::new(store, database, key);
            whelk_linux::seat_view::renew_on_startup(&app);
            window::build(&application, &shell, app);
            let links: Vec<String> = pending.borrow_mut().drain(..).collect();
            for full in links {
                open_link(shell.upcast_ref(), &full);
            }
        });
    });

    application.run()
}

fn open_record(
    directory: std::path::PathBuf,
) -> Result<(store::Store, std::path::PathBuf, String), String> {
    std::fs::create_dir_all(&directory).map_err(|error| {
        format!(
            "Whelk could not create its data directory at {}. ({error})",
            directory.display()
        )
    })?;
    let key = key::database_key().map_err(|error| error.to_string())?;
    let database = directory.join("whelk.sqlite");
    let mut store = store::Store::open(&database, &key).map_err(|error| error.to_string())?;
    store.adopt_device_key(whelk_record::key::device_key_bytes().ok());
    let _ = whelk_record::key::forget_legacy_license();
    let _ = store.migrate_setting(
        whelk_linux::seat::LEGACY_ORG_LICENSE_KEY,
        whelk_linux::seat::ORG_LICENSE_KEY,
    );
    Ok((store, database, key))
}

fn is_ready(window: &gtk4::Window) -> bool {
    unsafe { window.data::<std::rc::Rc<window::App>>("whelk-app") }.is_some()
}

fn open_link(window: &gtk4::Window, full: &str) {
    let Some(uri) = full.strip_prefix("whelk://") else {
        return;
    };
    let Some(app) = unsafe { window.data::<std::rc::Rc<window::App>>("whelk-app") }
        .map(|app| unsafe { app.as_ref() }.clone())
    else {
        return;
    };
    if uri.starts_with("pair") || uri.starts_with("seat") {
        match window.downcast_ref::<adw::ApplicationWindow>() {
            Some(parent) => whelk_linux::add_server_view::present_with(&app, parent, Some(full)),
            None => present_notice(
                window,
                "Open Settings, then Add a server, and paste the link there.",
            ),
        }
    } else if uri.starts_with("watch") {
        whelk_linux::watch_view::present(&app, window, full);
    } else {
        let _ = window.activate_action("win.open-link", Some(&full.to_variant()));
    }
}

fn present_notice(parent: &gtk4::Window, sentence: &str) {
    let dialog = adw::MessageDialog::new(Some(parent), Some("Whelk"), Some(sentence));
    dialog.add_response("ok", "Close");
    dialog.set_default_response(Some("ok"));
    dialog.set_close_response("ok");
    dialog.present();
}

fn present_failure(window: &adw::ApplicationWindow, sentence: &str) {
    let label = gtk4::Label::new(Some(sentence));
    label.set_wrap(true);
    label.set_xalign(0.0);
    label.set_margin_top(24);
    label.set_margin_bottom(24);
    label.set_margin_start(24);
    label.set_margin_end(24);

    let layout = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    layout.add_css_class("whelk-content");
    layout.append(&adw::HeaderBar::new());
    layout.append(&label);
    window.set_content(Some(&layout));
}

mod glib_exit {
    pub use gtk4::glib::ExitCode;
}
