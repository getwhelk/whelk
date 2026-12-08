use std::io::Write;
use std::path::{Path, PathBuf};

use super::{
    create_private_file, give_back_to_owner, inside_app_bundle, launch_agent_exec_path,
    manager_config_home, owning_home, Service,
};

const OLD_PREFIX: &str = "WHELK_HUB_";
const NEW_PREFIX: &str = "WHELK_SERVER_";
const RENAMED_KEYS: &[(&str, &str)] =
    &[("WHELK_GATEWAY_AUDIT_LOG", "WHELK_SERVER_DECISION_AUDIT_LOG")];
const OLD_ENV: &str = "hub.env";
const OLD_BINARY: &str = "whelk-hub";
const OLD_UNIT: &str = "whelk-hub.service";
const OLD_TIMER: &str = "whelk-hub-update.timer";
const OLD_UPDATE_UNIT: &str = "whelk-hub-update.service";
const OLD_LABEL: &str = "com.whelk.hub";
pub(crate) const CHANNEL_KEY: &str = "WHELK_SERVER_CHANNEL";
const OLD_CHANNEL: &str = "unstable";
pub(crate) const NEW_CHANNEL: &str = "nightly";
pub(super) const NEW_UNIT: &str = "whelk-server.service";
pub(super) const NEW_LABEL: &str = "com.whelk.server";
const NEW_UPDATE_UNIT: &str = "whelk-server-update.service";
const OLD_UPDATE_COMMAND: &str = " hub update";
const NEW_UPDATE_COMMAND: &str = " server update";

pub(crate) fn rename_old_keys(content: &str) -> String {
    content.split_inclusive('\n').map(rename_line).collect()
}

fn rename_line(line: &str) -> String {
    let body = line.trim_start();
    if body.starts_with('#') {
        return rename_every_old_name(line);
    }
    let mut key_at = line.len() - body.len();
    if let Some(rest) = body.strip_prefix("export") {
        let after = rest.trim_start();
        if after.len() < rest.len() {
            key_at = line.len() - after.len();
        }
    }
    if let Some(rest) = line[key_at..].strip_prefix(OLD_PREFIX) {
        return format!("{}{NEW_PREFIX}{rest}", &line[..key_at]);
    }
    for (old, new) in RENAMED_KEYS {
        if let Some(rest) = line[key_at..].strip_prefix(old) {
            if rest.starts_with('=') {
                return format!("{}{new}{rest}", &line[..key_at]);
            }
        }
    }
    line.to_string()
}

fn rename_every_old_name(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(at) = rest.find(OLD_PREFIX) {
        let starts_word = !rest[..at]
            .chars()
            .next_back()
            .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_');
        out.push_str(&rest[..at]);
        out.push_str(if starts_word { NEW_PREFIX } else { OLD_PREFIX });
        rest = &rest[at + OLD_PREFIX.len()..];
    }
    out.push_str(rest);
    out
}

pub(crate) fn rename_old_channel(content: &str) -> String {
    content
        .split_inclusive('\n')
        .map(|line| match old_channel_value_at(line) {
            Some((start, end)) => format!("{}{NEW_CHANNEL}{}", &line[..start], &line[end..]),
            None => line.to_string(),
        })
        .collect()
}

fn old_channel_value_at(line: &str) -> Option<(usize, usize)> {
    let body = line.trim_start();
    let body = match body.strip_prefix("export") {
        Some(rest) if rest.starts_with([' ', '\t']) => rest.trim_start(),
        _ => body,
    };
    let value = body.strip_prefix(CHANNEL_KEY)?.strip_prefix('=')?;
    let start = line.len() - value.len();
    let bare = value.trim_end_matches(['\n', '\r']);
    let unquoted = ['\'', '"']
        .iter()
        .find_map(|quote| {
            bare.strip_prefix(*quote)
                .and_then(|inner| inner.strip_suffix(*quote))
                .map(|inner| (inner, 1))
        })
        .unwrap_or((bare, 0));
    (unquoted.0 == OLD_CHANNEL).then(|| {
        let first = start + unquoted.1;
        (first, first + OLD_CHANNEL.len())
    })
}

pub(crate) fn migrate_channel_file(env: &Path) -> Result<bool, String> {
    if !env.exists() {
        return Ok(false);
    }
    let existing = std::fs::read_to_string(env)
        .map_err(|why| format!("Could not read {}: {why}", env.display()))?;
    let renamed = rename_old_channel(&existing);
    if renamed == existing {
        return Ok(false);
    }
    write_private(env, &renamed)?;
    println!(
        "Moved {CHANNEL_KEY} in {} from {OLD_CHANNEL} to {NEW_CHANNEL}, the name the channel \
         has now. The server follows the same releases.",
        env.display()
    );
    Ok(true)
}

pub(crate) fn names_old_channel(asked: Option<&str>) -> bool {
    asked.is_some_and(|value| value.trim().eq_ignore_ascii_case(OLD_CHANNEL))
}

pub(crate) fn migrate_env_file(old: &Path, new: &Path) -> Result<bool, String> {
    if new.exists() {
        let existing = std::fs::read_to_string(new)
            .map_err(|why| format!("Could not read {}: {why}", new.display()))?;
        let renamed = rename_old_keys(&existing);
        if renamed != existing {
            write_private(new, &renamed)?;
        }
        return Ok(false);
    }
    if !old.exists() {
        return Ok(false);
    }
    let content = std::fs::read_to_string(old)
        .map_err(|why| format!("Could not read {}: {why}", old.display()))?;
    write_private(new, &rename_old_keys(&content))?;
    Ok(true)
}

fn write_private(path: &Path, contents: &str) -> Result<(), String> {
    let temporary = path.with_extension("env.writing");
    let mut handle = create_private_file(&temporary)
        .map_err(|why| format!("Could not write beside {}: {why}", path.display()))?;
    handle
        .write_all(contents.as_bytes())
        .and_then(|()| handle.sync_all())
        .map_err(|why| format!("Could not write {}: {why}", temporary.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&temporary, std::fs::Permissions::from_mode(0o600))
            .map_err(|why| format!("Could not set the mode of {}: {why}", temporary.display()))?;
    }
    std::fs::rename(&temporary, path)
        .map_err(|why| format!("Could not replace {}: {why}", path.display()))?;
    give_back_to_owner(path);
    Ok(())
}

pub(crate) fn old_env_beside(new: &Path) -> PathBuf {
    new.with_file_name(OLD_ENV)
}

fn unit_dir(home: &std::ffi::OsStr) -> PathBuf {
    manager_config_home(home).join("systemd/user")
}

fn agent_dir(home: &std::ffi::OsStr) -> PathBuf {
    PathBuf::from(home).join("Library/LaunchAgents")
}

pub(super) fn new_service_file(service: &Service) -> Option<PathBuf> {
    let home = owning_home()?;
    Some(match service {
        Service::Systemd => unit_dir(&home).join(NEW_UNIT),
        Service::LaunchAgent => agent_dir(&home).join(format!("{NEW_LABEL}.plist")),
    })
}

pub(super) struct OldInstall {
    pub(super) env: PathBuf,
    units: Vec<PathBuf>,
    pub(super) binary: Option<PathBuf>,
    pub(super) timer: bool,
}

impl OldInstall {
    pub(super) fn find(service: &Service, env: &Path) -> Option<Self> {
        let home = owning_home()?;
        let old_env = old_env_beside(env);
        let (units, binary) = match service {
            Service::Systemd => {
                let dir = unit_dir(&home);
                let units: Vec<PathBuf> = [OLD_TIMER, OLD_UPDATE_UNIT, OLD_UNIT]
                    .iter()
                    .map(|name| dir.join(name))
                    .filter(|path| path.exists())
                    .collect();
                let binary = std::fs::read_to_string(dir.join(OLD_UNIT))
                    .ok()
                    .and_then(|unit| unit_exec_path(&unit));
                (units, binary)
            }
            Service::LaunchAgent => {
                let plist = agent_dir(&home).join(format!("{OLD_LABEL}.plist"));
                let binary = std::fs::read_to_string(&plist)
                    .ok()
                    .and_then(|text| launch_agent_exec_path(&text));
                (
                    [plist].into_iter().filter(|path| path.exists()).collect(),
                    binary,
                )
            }
        };
        if units.is_empty() && !old_env.exists() {
            return None;
        }
        let timer = units.iter().any(|unit| unit.ends_with(OLD_TIMER));
        Some(OldInstall {
            env: old_env,
            units,
            binary,
            timer,
        })
    }

    pub(super) fn has_service(&self) -> bool {
        !self.units.is_empty()
    }

    pub(super) fn previous_binary(&self, home: &Path) -> PathBuf {
        self.binary
            .clone()
            .unwrap_or_else(|| home.join(".local").join("bin").join(OLD_BINARY))
    }

    pub(super) fn stop(&self, service: &Service) {
        if !self.has_service() {
            return;
        }
        match service {
            Service::Systemd => {
                for unit in [OLD_TIMER, OLD_UNIT] {
                    quietly("systemctl", &["--user", "disable", "--now", unit]);
                }
            }
            Service::LaunchAgent => {
                quietly(
                    "sh",
                    &[
                        "-c",
                        &format!("launchctl bootout \"gui/$(id -u)/{OLD_LABEL}\""),
                    ],
                );
            }
        }
    }

    pub(super) fn start(&self, service: &Service) {
        if !self.has_service() {
            return;
        }
        match service {
            Service::Systemd => {
                quietly("systemctl", &["--user", "daemon-reload"]);
                quietly("systemctl", &["--user", "enable", "--now", OLD_UNIT]);
                if self.timer {
                    quietly("systemctl", &["--user", "enable", "--now", OLD_TIMER]);
                }
            }
            Service::LaunchAgent => {
                if let Some(plist) = self.units.first() {
                    quietly(
                        "sh",
                        &[
                            "-c",
                            &format!(
                                "launchctl bootstrap \"gui/$(id -u)\" '{}'",
                                plist.display().to_string().replace('\'', "'\\''")
                            ),
                        ],
                    );
                }
            }
        }
    }

    pub(super) fn remove_service(&self, service: &Service) {
        self.stop(service);
        for unit in &self.units {
            let _ = std::fs::remove_file(unit);
        }
        if matches!(service, Service::Systemd) && self.has_service() {
            quietly("systemctl", &["--user", "daemon-reload"]);
        }
    }

    pub(super) fn retire(&self, service: &Service, kept: Option<&Path>) {
        self.remove_service(service);
        if let Some(binary) = &self.binary {
            let named_old = binary.file_name().is_some_and(|name| name == OLD_BINARY);
            if named_old && Some(binary.as_path()) != kept && !inside_app_bundle(binary) {
                let _ = std::fs::remove_file(binary);
            }
        }
        let _ = std::fs::remove_file(&self.env);
        println!(
            "Moved the server from its old name: the service is now {}, the settings are \
             WHELK_SERVER_ names, and the old service, binary and {} are removed.",
            match service {
                Service::Systemd => NEW_UNIT,
                Service::LaunchAgent => NEW_LABEL,
            },
            OLD_ENV
        );
    }
}

pub(super) fn remove_new_service(service: &Service) {
    let Some(file) = new_service_file(service) else {
        return;
    };
    match service {
        Service::Systemd => {
            quietly("systemctl", &["--user", "disable", "--now", NEW_UNIT]);
            let _ = std::fs::remove_file(&file);
            quietly("systemctl", &["--user", "daemon-reload"]);
        }
        Service::LaunchAgent => {
            quietly(
                "sh",
                &[
                    "-c",
                    &format!("launchctl bootout \"gui/$(id -u)/{NEW_LABEL}\""),
                ],
            );
            let _ = std::fs::remove_file(&file);
        }
    }
}

pub(super) fn repair_update_unit(service: &Service) -> Result<(), String> {
    let (Service::Systemd, Some(home)) = (service, owning_home()) else {
        return Ok(());
    };
    let unit = unit_dir(&home).join(NEW_UPDATE_UNIT);
    let Some(repaired) = std::fs::read_to_string(&unit)
        .ok()
        .and_then(|text| repaired_update_unit(&text))
    else {
        return Ok(());
    };
    std::fs::write(&unit, repaired).map_err(|why| {
        format!(
            "Could not rewrite {} to run `whelk server update`: {why}. Fix the file's \
             permissions, or run `whelk server install` with WHELK_SERVER_AUTO_UPDATE=1.",
            unit.display()
        )
    })?;
    give_back_to_owner(&unit);
    quietly("systemctl", &["--user", "daemon-reload"]);
    println!(
        "Rewrote {} to run `whelk server update`. It ran the retired update command, \
         which this CLI does not have, so each timed update failed.",
        unit.display()
    );
    Ok(())
}

fn repaired_update_unit(unit: &str) -> Option<String> {
    let mut changed = false;
    let text: String = unit
        .split_inclusive('\n')
        .map(|line| {
            let body = line.trim_end();
            match body
                .strip_prefix("ExecStart=")
                .and_then(|exec| exec.strip_suffix(OLD_UPDATE_COMMAND))
            {
                Some(program) => {
                    changed = true;
                    format!(
                        "ExecStart={program}{NEW_UPDATE_COMMAND}{}",
                        &line[body.len()..]
                    )
                }
                None => line.to_string(),
            }
        })
        .collect();
    changed.then_some(text)
}

fn unit_exec_path(unit: &str) -> Option<PathBuf> {
    let line = unit
        .lines()
        .find_map(|line| line.trim().strip_prefix("ExecStart="))?;
    let path = line
        .split_whitespace()
        .next()?
        .trim_start_matches(['-', '@', '+', '!']);
    (!path.is_empty()).then(|| PathBuf::from(path))
}

fn quietly(program: &str, args: &[&str]) {
    let _ = std::process::Command::new(program)
        .args(args)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
}

#[cfg(test)]
mod tests {
    use super::*;

    const OLD: &str = "\
# Whelk Server settings. WHELK_HUB_TOKEN is the bearer.
WHELK_HUB_TOKEN=abc
export WHELK_HUB_HOST='100.64.0.2'
  WHELK_HUB_PORT=41235
# WHELK_HUB_LOG=debug
WHELK_MODEL_HOST_MODEL=org/model
WHELK_PUSH_RELAY_URL='https://relay.example/WHELK_HUB_X'
MY_WHELK_HUB_THING=1
";

    const NEW: &str = "\
# Whelk Server settings. WHELK_SERVER_TOKEN is the bearer.
WHELK_SERVER_TOKEN=abc
export WHELK_SERVER_HOST='100.64.0.2'
  WHELK_SERVER_PORT=41235
# WHELK_SERVER_LOG=debug
WHELK_MODEL_HOST_MODEL=org/model
WHELK_PUSH_RELAY_URL='https://relay.example/WHELK_HUB_X'
MY_WHELK_HUB_THING=1
";

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("whelk-migrate-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[cfg(unix)]
    fn mode(path: &Path) -> u32 {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    #[test]
    fn each_old_key_is_renamed_and_comments_values_and_other_keys_are_kept() {
        assert_eq!(rename_old_keys(OLD), NEW);
    }

    #[test]
    fn a_renamed_key_moves_to_its_new_name_and_a_longer_key_does_not() {
        let old = "WHELK_GATEWAY_AUDIT_LOG=/var/log/a.jsonl\nexport WHELK_GATEWAY_AUDIT_LOG=/b\nWHELK_GATEWAY_AUDIT_LOG_X=1\n";
        let new = "WHELK_SERVER_DECISION_AUDIT_LOG=/var/log/a.jsonl\nexport WHELK_SERVER_DECISION_AUDIT_LOG=/b\nWHELK_GATEWAY_AUDIT_LOG_X=1\n";
        assert_eq!(rename_old_keys(old), new);
        assert_eq!(rename_old_keys(new), new);
    }

    #[test]
    fn renaming_twice_changes_nothing_the_second_time() {
        assert_eq!(rename_old_keys(&rename_old_keys(OLD)), NEW);
        assert_eq!(
            rename_old_keys("no newline at the end WHELK_HUB_X"),
            "no newline at the end WHELK_HUB_X"
        );
    }

    #[cfg(unix)]
    #[test]
    fn the_new_file_is_written_private_and_the_old_one_is_left_for_a_rollback() {
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch("first");
        let old = dir.join("hub.env");
        let new = dir.join("server.env");
        std::fs::write(&old, OLD).unwrap();
        std::fs::set_permissions(&old, std::fs::Permissions::from_mode(0o644)).unwrap();

        assert!(migrate_env_file(&old, &new).unwrap());
        assert_eq!(std::fs::read_to_string(&new).unwrap(), NEW);
        assert_eq!(mode(&new), 0o600);
        assert_eq!(std::fs::read_to_string(&old).unwrap(), OLD);

        assert!(!migrate_env_file(&old, &new).unwrap());
        assert_eq!(std::fs::read_to_string(&new).unwrap(), NEW);
        assert_eq!(mode(&new), 0o600);
        assert!(!dir.join("server.env.writing").exists());
    }

    #[cfg(unix)]
    #[test]
    fn an_old_key_written_into_the_new_file_is_renamed_in_place() {
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch("in-place");
        let new = dir.join("server.env");
        std::fs::write(&new, OLD).unwrap();
        std::fs::set_permissions(&new, std::fs::Permissions::from_mode(0o600)).unwrap();
        assert!(!migrate_env_file(&dir.join("hub.env"), &new).unwrap());
        assert_eq!(std::fs::read_to_string(&new).unwrap(), NEW);
        assert_eq!(mode(&new), 0o600);
    }

    #[test]
    fn no_old_file_and_no_new_file_writes_nothing() {
        let dir = scratch("none");
        assert!(!migrate_env_file(&dir.join("hub.env"), &dir.join("server.env")).unwrap());
        assert!(!dir.join("server.env").exists());
    }

    const OLD_CHANNEL_FILE: &str = "\
# WHELK_SERVER_CHANNEL=unstable takes main's builds.
WHELK_SERVER_CHANNEL=unstable
WHELK_SERVER_TOKEN=unstable
";

    #[test]
    fn each_spelling_of_the_old_channel_is_renamed_and_nothing_else_is() {
        for (old, new) in [
            (
                "WHELK_SERVER_CHANNEL=unstable\n",
                "WHELK_SERVER_CHANNEL=nightly\n",
            ),
            (
                "export WHELK_SERVER_CHANNEL='unstable'\n",
                "export WHELK_SERVER_CHANNEL='nightly'\n",
            ),
            (
                "  WHELK_SERVER_CHANNEL=\"unstable\"\r\n",
                "  WHELK_SERVER_CHANNEL=\"nightly\"\r\n",
            ),
            (
                "WHELK_SERVER_CHANNEL=unstable",
                "WHELK_SERVER_CHANNEL=nightly",
            ),
        ] {
            assert_eq!(rename_old_channel(old), new, "{old:?}");
        }
        for kept in [
            "WHELK_SERVER_CHANNEL=beta\n",
            "WHELK_SERVER_CHANNEL=unstable-ish\n",
            "MY_WHELK_SERVER_CHANNEL=unstable\n",
            "exportWHELK_SERVER_CHANNEL=unstable\n",
            "# WHELK_SERVER_CHANNEL=unstable\n",
        ] {
            assert_eq!(rename_old_channel(kept), kept, "{kept:?}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn an_install_that_follows_the_old_channel_is_moved_to_nightly_in_place() {
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch("channel");
        let env = dir.join("server.env");
        std::fs::write(&env, OLD_CHANNEL_FILE).unwrap();
        std::fs::set_permissions(&env, std::fs::Permissions::from_mode(0o600)).unwrap();

        assert!(migrate_channel_file(&env).unwrap());
        assert_eq!(
            std::fs::read_to_string(&env).unwrap(),
            "# WHELK_SERVER_CHANNEL=unstable takes main's builds.\n\
             WHELK_SERVER_CHANNEL=nightly\n\
             WHELK_SERVER_TOKEN=unstable\n"
        );
        assert_eq!(mode(&env), 0o600);

        assert!(!migrate_channel_file(&env).unwrap());
        assert!(!migrate_channel_file(&dir.join("absent.env")).unwrap());
        assert!(!dir.join("absent.env").exists());
    }

    #[test]
    fn only_the_old_channel_name_is_carried_into_the_run() {
        assert!(names_old_channel(Some(" Unstable ")));
        assert!(!names_old_channel(Some("nightly")));
        assert!(!names_old_channel(Some("beta")));
        assert!(!names_old_channel(None));
    }

    #[test]
    fn the_old_unit_names_the_binary_it_ran() {
        let unit = "[Service]\nEnvironmentFile=/home/ada/.config/whelk/hub.env\nExecStart=/home/ada/.local/bin/whelk-hub\n";
        assert_eq!(
            unit_exec_path(unit),
            Some(PathBuf::from("/home/ada/.local/bin/whelk-hub"))
        );
        assert_eq!(unit_exec_path("[Service]\n"), None);
    }

    #[test]
    fn an_update_unit_that_runs_the_old_command_is_moved_to_the_new_one() {
        let held = "[Service]\nType=oneshot\nExecStart=/home/ada/.local/bin/whelk hub update\nNoNewPrivileges=yes\n";
        assert_eq!(
            repaired_update_unit(held).as_deref(),
            Some("[Service]\nType=oneshot\nExecStart=/home/ada/.local/bin/whelk server update\nNoNewPrivileges=yes\n")
        );
        let shipped = include_str!("../../whelk-server/packaging/whelk-server-update.service");
        assert_eq!(repaired_update_unit(shipped), None);
        assert_eq!(
            repaired_update_unit("ExecStart=/opt/hub update/whelk server update\n"),
            None
        );
    }

    #[test]
    fn the_carried_service_names_are_the_ones_this_module_replaces_them_with() {
        let systemd = include_str!("../../whelk-server/packaging/install-systemd.sh");
        assert!(systemd.contains(&format!("UNIT_NAME=\"{NEW_UNIT}\"")));
        let launchd = include_str!("../../whelk-server/packaging/install-launchagent.sh");
        assert!(launchd.contains(&format!("LABEL=\"{NEW_LABEL}\"")));
        assert!(systemd.contains(NEW_UPDATE_UNIT));
    }
}
