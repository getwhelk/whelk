use std::ffi::OsStr;
use std::process::Command;

pub const SERVER_SETTING_PREFIX: &str = "WHELK_";

pub fn command(program: impl AsRef<OsStr>) -> Command {
    let mut command = Command::new(program);
    withhold_server_settings(&mut command, std::env::vars_os().map(|(name, _)| name));
    command
}

fn withhold_server_settings(
    command: &mut Command,
    names: impl Iterator<Item = std::ffi::OsString>,
) {
    for name in names {
        if is_server_setting(&name) {
            command.env_remove(name);
        }
    }
}

pub fn is_server_setting(name: &OsStr) -> bool {
    name.as_encoded_bytes()
        .starts_with(SERVER_SETTING_PREFIX.as_bytes())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn a_child_reads_no_server_setting_and_keeps_the_rest() {
        let mut child = Command::new("/usr/bin/env");
        child
            .env("WHELK_SERVER_TOKEN", "server-secret")
            .env("WHELK_ACP_DSH_ENV", "API_KEY=harness-secret")
            .env("CHILD_ENV_TEST_KEPT", "kept");
        withhold_server_settings(
            &mut child,
            [
                "WHELK_SERVER_TOKEN",
                "WHELK_ACP_DSH_ENV",
                "CHILD_ENV_TEST_KEPT",
            ]
            .into_iter()
            .map(Into::into),
        );
        let output = child.output().expect("env runs");
        let seen = String::from_utf8_lossy(&output.stdout);
        assert!(!seen.contains("server-secret"), "{seen}");
        assert!(!seen.contains("harness-secret"), "{seen}");
        assert!(seen.contains("CHILD_ENV_TEST_KEPT=kept"), "{seen}");
    }

    #[test]
    fn only_the_whelk_prefix_is_a_server_setting() {
        assert!(is_server_setting(OsStr::new("WHELK_UPSTREAM_CLOUD_KEY")));
        assert!(!is_server_setting(OsStr::new("PATH")));
        assert!(!is_server_setting(OsStr::new("GH_TOKEN")));
    }
}
