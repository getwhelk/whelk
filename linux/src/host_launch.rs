use gtk4::gio;
use gtk4::glib;
use gtk4::prelude::*;

pub const HOST_ENVIRONMENT: &str = "WHELK_HOST_ENVIRONMENT";

#[derive(Debug, PartialEq, Eq)]
pub enum Change {
    Set(String, String),
    Unset(String),
}

pub fn host_environment(encoded: &str) -> Vec<(String, String)> {
    glib::base64_decode(encoded)
        .split(|byte| *byte == 0)
        .filter_map(|entry| std::str::from_utf8(entry).ok()?.split_once('='))
        .map(|(name, value)| (name.to_string(), value.to_string()))
        .collect()
}

pub fn host_changes(current: &[(String, String)], host: &[(String, String)]) -> Vec<Change> {
    let unset = current
        .iter()
        .filter(|(name, _)| !host.iter().any(|(kept, _)| kept == name))
        .map(|(name, _)| Change::Unset(name.clone()));
    let set = host
        .iter()
        .filter(|pair| !current.contains(pair))
        .map(|(name, value)| Change::Set(name.clone(), value.clone()));
    unset.chain(set).collect()
}

pub fn restore_host_environment(
    context: &impl IsA<gio::AppLaunchContext>,
    current: &[(String, String)],
) {
    let Some(host) = current
        .iter()
        .find(|(name, _)| name == HOST_ENVIRONMENT)
        .map(|(_, encoded)| host_environment(encoded))
    else {
        return;
    };
    for change in host_changes(current, &host) {
        match change {
            Change::Set(name, value) => context.setenv(name, value),
            Change::Unset(name) => context.unsetenv(name),
        }
    }
}

pub fn open_uri(uri: &str) {
    let context = gtk4::gdk::Display::default().map(|display| display.app_launch_context());
    if let Some(context) = &context {
        let current: Vec<(String, String)> = std::env::vars_os()
            .filter_map(|(name, value)| Some((name.into_string().ok()?, value.into_string().ok()?)))
            .collect();
        restore_host_environment(context, &current);
    }
    gio::AppInfo::launch_default_for_uri_async(
        uri,
        context.as_ref(),
        gio::Cancellable::NONE,
        |_| {},
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pairs(entries: &[(&str, &str)]) -> Vec<(String, String)> {
        entries
            .iter()
            .map(|(name, value)| (name.to_string(), value.to_string()))
            .collect()
    }

    fn encoded(entries: &[(&str, &str)]) -> String {
        let raw: Vec<u8> = entries
            .iter()
            .flat_map(|(name, value)| format!("{name}={value}\0").into_bytes())
            .collect();
        glib::base64_encode(&raw).to_string()
    }

    #[test]
    fn the_host_environment_reads_back_with_newlines_and_equals_signs() {
        assert_eq!(
            host_environment(&encoded(&[("A", "one\ntwo"), ("B", "x=y"), ("C", "")])),
            pairs(&[("A", "one\ntwo"), ("B", "x=y"), ("C", "")])
        );
    }

    #[test]
    fn outside_the_appimage_a_child_keeps_the_environment() {
        let context = gio::AppLaunchContext::new();
        context.setenv("LD_LIBRARY_PATH", "/opt/lib");
        restore_host_environment(&context, &pairs(&[("LD_LIBRARY_PATH", "/opt/lib")]));
        assert!(context
            .environment()
            .iter()
            .any(|entry| entry.to_string_lossy() == "LD_LIBRARY_PATH=/opt/lib"));
    }

    #[test]
    fn a_host_app_gets_the_environment_the_appimage_started_with() {
        let host = [
            ("HOME", "/home/ada"),
            ("XDG_DATA_DIRS", "/usr/local/share:/usr/share"),
            ("APPDIR", "/tmp/.mount_Whelk"),
        ];
        let current = pairs(&[
            ("HOME", "/home/ada"),
            ("XDG_DATA_DIRS", "/tmp/.mount_Whelk/usr/share:/usr/share"),
            ("APPDIR", "/tmp/.mount_Whelk"),
            ("LD_LIBRARY_PATH", "/tmp/.mount_Whelk/usr/lib"),
            ("GDK_BACKEND", "x11"),
            (HOST_ENVIRONMENT, &encoded(&host)),
        ]);
        let context = gio::AppLaunchContext::new();
        for (name, value) in &current {
            context.setenv(name, value);
        }
        restore_host_environment(&context, &current);
        let child: Vec<String> = context
            .environment()
            .iter()
            .map(|entry| entry.to_string_lossy().into_owned())
            .collect();
        for gone in [
            "LD_LIBRARY_PATH=",
            "GDK_BACKEND=",
            "WHELK_HOST_ENVIRONMENT=",
        ] {
            assert!(
                !child.iter().any(|entry| entry.starts_with(gone)),
                "{gone} {child:?}"
            );
        }
        assert!(child.contains(&"XDG_DATA_DIRS=/usr/local/share:/usr/share".to_string()));
        assert!(child.contains(&"HOME=/home/ada".to_string()));
    }
}
