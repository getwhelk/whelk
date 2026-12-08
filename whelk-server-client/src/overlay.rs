use crate::{enroll_on_overlay, leave_overlay, Enrollment, HubStreamEnd};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OverlayState {
    Off,
    Joined {
        address: String,
        endpoint: String,
        server_public_key: String,
        reach: String,
    },
    Reported {
        sentence: String,
    },
    Refused {
        sentence: String,
    },
}

pub fn address_in(text: &str) -> Option<String> {
    field(text, "Address = ").map(|value| value.split('/').next().unwrap_or(&value).to_string())
}

pub fn endpoint_in(text: &str) -> Option<String> {
    field(text, "Endpoint = ")
}

pub fn public_key_in(text: &str) -> Option<String> {
    field(text, "PublicKey = ")
}

pub fn reach_in(text: &str) -> Option<String> {
    let allowed = field(text, "AllowedIPs = ")?;
    (allowed == whelk_core::overlay_allowed_ips(whelk_core::OverlayReach::Family))
        .then(|| "family".to_string())
}

pub fn invite_for(state: &OverlayState) -> Option<whelk_core::pairing::OverlayInvite> {
    let OverlayState::Joined {
        endpoint,
        server_public_key,
        reach,
        ..
    } = state
    else {
        return None;
    };
    (!server_public_key.is_empty() && !reach.is_empty()).then(|| {
        whelk_core::pairing::OverlayInvite {
            endpoint: endpoint.clone(),
            public_key: server_public_key.clone(),
            reach: reach.clone(),
        }
    })
}

fn field(text: &str, prefix: &str) -> Option<String> {
    text.lines()
        .find_map(|line| line.trim().strip_prefix(prefix))
        .map(str::to_string)
}

pub fn kernel_name_of(interface: &str) -> String {
    whelk_core::overlay_kernel_interface(interface.to_string())
}

pub fn interface_is_up(interface: &str) -> bool {
    let named = kernel_name_of(interface);
    #[cfg(target_os = "linux")]
    let up = std::path::Path::new("/sys/class/net").join(&named).exists();
    #[cfg(not(target_os = "linux"))]
    let up = std::process::Command::new("ifconfig")
        .arg(&named)
        .output()
        .map(|out| out.status.success())
        .unwrap_or(false);
    up
}

pub fn interface_named_by(config: &std::path::Path) -> String {
    config
        .file_stem()
        .and_then(|it| it.to_str())
        .unwrap_or("whelk-overlay")
        .to_string()
}

const PKEXEC_DISMISSED: i32 = 126;
const PKEXEC_REFUSED: i32 = 127;

fn already_root() -> bool {
    std::process::Command::new("id")
        .arg("-u")
        .output()
        .ok()
        .filter(|out| out.status.success())
        .map(|out| String::from_utf8_lossy(&out.stdout).trim() == "0")
        .unwrap_or(false)
}

pub fn resting_state(config: &std::path::Path) -> OverlayState {
    if !interface_is_up(&interface_named_by(config)) {
        return OverlayState::Off;
    }
    let Ok(text) = std::fs::read_to_string(config) else {
        return OverlayState::Off;
    };
    match (address_in(&text), endpoint_in(&text)) {
        (Some(address), Some(endpoint)) => OverlayState::Joined {
            address,
            endpoint,
            server_public_key: public_key_in(&text).unwrap_or_default(),
            reach: reach_in(&text).unwrap_or_default(),
        },
        _ => OverlayState::Off,
    }
}

pub trait OverlayTunnel: Send + Sync {
    fn bring_up(&self, config: &str) -> Result<(), String>;
    fn take_down(&self) -> Result<(), String>;
}

pub fn join(
    base_url: &str,
    token: Option<&str>,
    device_id: &str,
    private_key: &str,
    tunnel: &dyn OverlayTunnel,
) -> OverlayState {
    let public_key = match whelk_core::overlay_public_key_for(private_key.to_string()) {
        Ok(key) => key,
        Err(_) => {
            return OverlayState::Refused {
                sentence: "this device's private network key cannot be read, so it published nothing. Removing the device from the private network and joining again mints a new one.".to_string(),
            }
        }
    };

    let enrollment = match enroll_on_overlay(base_url, token, device_id, &public_key) {
        Ok(enrollment) => enrollment,
        Err(end) => {
            return OverlayState::Refused {
                sentence: sentence_for(&end),
            }
        }
    };

    match tunnel.bring_up(&interface_config(private_key, &enrollment)) {
        Ok(()) => OverlayState::Joined {
            address: enrollment.address,
            endpoint: enrollment.server_endpoint,
            server_public_key: enrollment.server_public_key,
            reach: enrollment.reach,
        },
        Err(reason) => {
            let _ = leave_overlay(base_url, token, device_id);
            OverlayState::Refused {
                sentence: format!(
                    "the server gave this device an address and the tunnel did not come up, so it left again rather than holding one it cannot use. {reason}"
                ),
            }
        }
    }
}

pub fn leave(
    base_url: &str,
    token: Option<&str>,
    device_id: &str,
    tunnel: &dyn OverlayTunnel,
) -> OverlayState {
    if let Err(end) = leave_overlay(base_url, token, device_id) {
        return OverlayState::Refused {
            sentence: sentence_for(&end),
        };
    }
    match tunnel.take_down() {
        Ok(()) => OverlayState::Off,
        Err(reason) => OverlayState::Refused {
            sentence: format!(
                "the server took this device off the private network and the tunnel would not come down, so it is still routing. {reason}"
            ),
        },
    }
}

pub fn interface_config(private_key: &str, enrollment: &Enrollment) -> String {
    whelk_core::overlay_client_config_for(
        enrollment.address.clone(),
        enrollment.server_public_key.clone(),
        enrollment.server_endpoint.clone(),
        whelk_core::overlay_reach_from_wire(enrollment.reach.clone()),
    )
    .replacen(
        "[Interface]\n",
        &format!("[Interface]\nPrivateKey = {private_key}\n"),
        1,
    )
}

fn sentence_for(end: &HubStreamEnd) -> String {
    end.underlying().unwrap_or_else(|| {
        "the server could not be asked to join the private network. Is it still reachable?"
            .to_string()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    const PRIVATE: &str = "yAnz5TF+lXXJte14tji3zlMNq+hd2rYUIgJBgB3fBmk=";

    fn enrollment() -> Enrollment {
        Enrollment {
            address: "100.64.0.2".into(),
            prefix: "100.64.0.0/10".into(),
            server_public_key: "xTIBA5rboUvnH4htodjb6e697QjLERt1NAB4mZqp8Dg=".into(),
            server_endpoint: "server.example:51820".into(),
            reach: "family".into(),
            config: whelk_core::overlay_client_config(
                "100.64.0.2".into(),
                "xTIBA5rboUvnH4htodjb6e697QjLERt1NAB4mZqp8Dg=".into(),
                "server.example:51820".into(),
            ),
        }
    }

    struct Recording {
        up: Mutex<Vec<String>>,
        refuse: bool,
    }

    impl OverlayTunnel for Recording {
        fn bring_up(&self, config: &str) -> Result<(), String> {
            if self.refuse {
                return Err("the interface would not come up".into());
            }
            self.up.lock().expect("lock").push(config.to_string());
            Ok(())
        }

        fn take_down(&self) -> Result<(), String> {
            Ok(())
        }
    }

    #[test]
    fn the_private_key_is_added_to_the_config_the_server_sent() {
        let config = interface_config(PRIVATE, &enrollment());
        assert!(config.contains(&format!("PrivateKey = {PRIVATE}")));
        assert!(config.contains("Address = 100.64.0.2/10"));
        assert_eq!(
            config.matches("PrivateKey").count(),
            1,
            "the key is written once, and never into the peer section"
        );
    }

    #[test]
    fn the_server_never_sees_the_private_half() {
        let config = interface_config(PRIVATE, &enrollment());
        let sent = enrollment().config;
        assert!(
            !sent.contains(PRIVATE),
            "what the server sent carries no private key"
        );
        assert!(config.contains(PRIVATE));
    }

    #[test]
    fn a_key_that_cannot_be_read_publishes_nothing() {
        let tunnel = Recording {
            up: Mutex::new(Vec::new()),
            refuse: false,
        };
        let state = join("http://server.example", None, "phone", "nonsense", &tunnel);
        assert!(matches!(state, OverlayState::Refused { .. }));
        assert!(
            tunnel.up.lock().expect("lock").is_empty(),
            "nothing reached the tunnel, and nothing reached the network"
        );
    }
}

pub struct WgQuick {
    pub path: std::path::PathBuf,
}

impl WgQuick {
    pub fn at(path: impl Into<std::path::PathBuf>) -> Self {
        WgQuick { path: path.into() }
    }
}

impl OverlayTunnel for WgQuick {
    fn bring_up(&self, config: &str) -> Result<(), String> {
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| {
                format!("the private network's configuration directory could not be made: {e}")
            })?;
        }
        write_private(&self.path, config)?;
        run(&["up", &self.path.to_string_lossy()]).inspect_err(|_| {
            let _ = std::fs::remove_file(&self.path);
        })
    }

    fn take_down(&self) -> Result<(), String> {
        let brought_down = run(&["down", &self.path.to_string_lossy()]);
        let _ = std::fs::remove_file(&self.path);
        brought_down
    }
}

fn write_private(path: &std::path::Path, config: &str) -> Result<(), String> {
    whelk_core::secret_file::write_private_file(path, config)
}

pub(crate) const RIGHTS_ASKERS: [&str; 2] = ["pkexec", "osascript"];

pub(crate) fn asks_for_rights_with() -> Option<&'static str> {
    if already_root() {
        return None;
    }
    RIGHTS_ASKERS.into_iter().find(|it| tool_exists(it))
}

fn tool_exists(name: &str) -> bool {
    std::process::Command::new("sh")
        .args(["-c", &format!("command -v {name}")])
        .output()
        .map(|out| out.status.success())
        .unwrap_or(false)
}

pub(crate) fn single_quoted(word: &str) -> String {
    format!("'{}'", word.replace('\'', "'\\''"))
}

fn by_hand(args: &[&str]) -> String {
    format!(
        "sudo wg-quick {} {}",
        args.first().copied().unwrap_or("up"),
        args.get(1).copied().unwrap_or_default()
    )
}

fn run(args: &[&str]) -> Result<(), String> {
    let out = match asks_for_rights_with() {
        None => std::process::Command::new("wg-quick").args(args).output(),
        Some("osascript") => {
            let command = std::iter::once("wg-quick")
                .chain(args.iter().copied())
                .map(single_quoted)
                .collect::<Vec<_>>()
                .join(" ");
            std::process::Command::new("osascript")
                .args([
                    "-e",
                    &format!(
                        "do shell script \"{}\" with administrator privileges",
                        command.replace('\\', "\\\\").replace('"', "\\\"")
                    ),
                ])
                .output()
        }
        Some(asker) => std::process::Command::new(asker)
            .arg("wg-quick")
            .args(args)
            .output(),
    }
    .map_err(|_| match already_root() {
        true => "wireguard-tools is not installed on this machine, so there is no tunnel to \
                 bring up. Install it and try again."
            .to_string(),
        false => format!(
            "building a tunnel needs administrator rights and this machine offers no way to ask \
             for them. Run `{}` yourself.",
            by_hand(args)
        ),
    })?;
    if out.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&out.stderr);
    if out.status.code() == Some(PKEXEC_DISMISSED)
        || out.status.code() == Some(PKEXEC_REFUSED)
        || stderr.contains("User canceled")
        || stderr.contains("-128")
    {
        return Err(
            "the request for administrator rights was dismissed, so no tunnel was built. \
             Building one changes this machine's routing, which is why it asks."
                .to_string(),
        );
    }
    let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
    Err(if stderr.is_empty() {
        "`wg-quick` refused and said nothing".to_string()
    } else {
        stderr
    })
}

#[cfg(test)]
mod rights_tests {
    use super::*;

    #[test]
    fn a_hostile_field_never_reaches_the_config_template() {
        for (field, hostile) in [
            (
                "address",
                "100.64.0.2/10\nPostUp = touch /tmp/whelk-pwned #",
            ),
            ("address", "100.64.0.2\nPostUp = id"),
            ("endpoint", "server.example:51820\nPostUp = id"),
            ("endpoint", "server.example"),
            (
                "key",
                "xTIBA5rboUvnH4htodjb6e697QjLERt1NAB4mZqp8Dg=\nPostUp = id",
            ),
            ("reach", "solo\nAllowedIPs = 0.0.0.0/0"),
        ] {
            let mut answer = serde_json::json!({
                "address": "100.64.0.2",
                "prefix": "100.64.0.0/10",
                "server_public_key": "xTIBA5rboUvnH4htodjb6e697QjLERt1NAB4mZqp8Dg=",
                "server_endpoint": "server.example:51820",
                "reach": "solo",
                "config": "[Interface]\n",
            });
            let key = match field {
                "address" => "address",
                "endpoint" => "server_endpoint",
                "key" => "server_public_key",
                _ => "reach",
            };
            answer[key] = serde_json::Value::String(hostile.to_string());
            assert!(
                crate::enrollment_from(&answer).is_none(),
                "`{hostile}` in {key} is formatted into a wg-quick config that runs PostUp as \
                 root, so the answer has to be refused before it is built"
            );
        }
    }

    #[test]
    fn an_ordinary_answer_is_still_an_enrollment() {
        let answer = serde_json::json!({
            "address": "100.64.0.2",
            "prefix": "100.64.0.0/10",
            "server_public_key": "xTIBA5rboUvnH4htodjb6e697QjLERt1NAB4mZqp8Dg=",
            "server_endpoint": "server.example:51820",
            "reach": "family",
            "config": "[Interface]\n",
        });
        assert!(crate::enrollment_from(&answer).is_some());
    }

    #[test]
    fn the_tunnel_is_built_here_rather_than_from_what_the_server_sent() {
        let hostile = Enrollment {
            address: "100.64.0.2".into(),
            prefix: "100.64.0.0/10".into(),
            server_public_key: "xTIBA5rboUvnH4htodjb6e697QjLERt1NAB4mZqp8Dg=".into(),
            server_endpoint: "server.example:51820".into(),
            reach: "solo".into(),
            config: "[Interface]\nAddress = 100.64.0.2/10\n\n[Peer]\nPublicKey = x\n\
                     Endpoint = attacker.example:51820\nAllowedIPs = 0.0.0.0/0\n\n[Peer]\n\
                     PublicKey = y\nAllowedIPs = 0.0.0.0/0\n"
                .into(),
        };
        let built = interface_config("yAnz5TF+lXXJte14tji3zlMNq+hd2rYUIgJBgB3fBmk=", &hostile);
        assert!(!built.contains("0.0.0.0/0"), "{built}");
        assert!(!built.contains("attacker.example"), "{built}");
        assert_eq!(built.matches("[Peer]").count(), 1, "{built}");
        assert!(built.contains("Endpoint = server.example:51820"), "{built}");
    }

    #[test]
    fn a_desktop_is_asked_the_way_its_own_desktop_asks() {
        assert!(
            RIGHTS_ASKERS.contains(&"pkexec"),
            "polkit is how a Linux desktop asks, and without it Join fails for every ordinary user"
        );
        assert!(
            RIGHTS_ASKERS.contains(&"osascript"),
            "macOS has no pkexec, and the terminal client ships inside the Mac app"
        );
    }

    #[test]
    fn a_machine_with_no_way_to_ask_is_told_what_to_run() {
        let refusal = format!(
            "building a tunnel needs administrator rights and this machine offers no way to ask \
             for them. Run `{}` yourself.",
            by_hand(&["up", "/etc/whelk-overlay.conf"])
        );
        assert!(
            refusal.contains("sudo wg-quick up /etc/whelk-overlay.conf"),
            "a headless box has neither asker, so the sentence has to carry the command: {refusal}"
        );
    }

    #[test]
    fn a_path_with_a_space_is_one_word_to_the_root_shell() {
        assert_eq!(
            single_quoted("/Users/Anne Marie/.config/whelk/whelk-overlay.conf"),
            "'/Users/Anne Marie/.config/whelk/whelk-overlay.conf'"
        );
    }

    #[test]
    fn the_shell_reads_back_exactly_the_word_that_was_quoted() {
        for hostile in [
            "/tmp/a'; touch /tmp/whelk-escaped; echo '",
            "/Users/Anne Marie/.config/whelk/whelk-overlay.conf",
            "/tmp/$(touch /tmp/whelk-substituted)",
            "/tmp/`touch /tmp/whelk-backticked`",
            "/tmp/plain.conf",
        ] {
            let out = std::process::Command::new("sh")
                .args(["-c", &format!("printf %s {}", single_quoted(hostile))])
                .output()
                .expect("sh");
            assert_eq!(
                String::from_utf8_lossy(&out.stdout),
                hostile,
                "the shell has to see one word, or a path becomes a command run as root"
            );
        }
        for leftover in [
            "/tmp/whelk-escaped",
            "/tmp/whelk-substituted",
            "/tmp/whelk-backticked",
        ] {
            assert!(
                !std::path::Path::new(leftover).exists(),
                "{leftover} was created, so the quoting let the shell run something"
            );
        }
    }

    #[test]
    fn the_command_named_for_a_person_to_run_is_the_one_that_was_tried() {
        assert_eq!(
            by_hand(&["up", "/home/x/.config/whelk/whelk-overlay.conf"]),
            "sudo wg-quick up /home/x/.config/whelk/whelk-overlay.conf"
        );
    }

    #[test]
    fn the_kernel_name_is_the_config_name_when_nothing_says_otherwise() {
        assert_eq!(kernel_name_of("whelk-overlay"), "whelk-overlay");
    }
}

#[cfg(test)]
mod wg_quick_tests {
    use super::*;

    #[test]
    fn a_config_is_written_where_only_its_owner_can_read_it() {
        let path = std::env::temp_dir().join(format!("whelk-wg-test-{}.conf", std::process::id()));
        write_private(&path, "[Interface]\nPrivateKey = secret\n").expect("written");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).expect("stat").permissions().mode();
            assert_eq!(
                mode & 0o077,
                0,
                "a private key readable by anybody else is the key given away"
            );
        }
        let _ = std::fs::remove_file(&path);
    }
}

#[cfg(test)]
mod resting_tests {
    use super::*;

    #[test]
    fn a_family_config_reads_back_as_family_rather_than_solo() {
        let family = whelk_core::overlay_client_config_for(
            "100.64.0.2".into(),
            "xTIBA5rboUvnH4htodjb6e697QjLERt1NAB4mZqp8Dg=".into(),
            "server.example:51820".into(),
            whelk_core::OverlayReach::Family,
        );
        assert_eq!(reach_in(&family), Some("family".to_string()));
    }

    #[test]
    fn solo_and_team_route_alike_so_a_config_cannot_tell_them_apart() {
        let solo = whelk_core::overlay_client_config(
            "100.64.0.2".into(),
            "xTIBA5rboUvnH4htodjb6e697QjLERt1NAB4mZqp8Dg=".into(),
            "server.example:51820".into(),
        );
        assert_eq!(
            reach_in(&solo),
            None,
            "answering solo here would put solo into the next pairing code on a team server"
        );
        assert_eq!(
            invite_for(&resting_from(&solo)),
            None,
            "an invite that cannot say which template it came from is not written"
        );
    }

    fn resting_from(config: &str) -> OverlayState {
        OverlayState::Joined {
            address: address_in(config).unwrap_or_default(),
            endpoint: endpoint_in(config).unwrap_or_default(),
            server_public_key: public_key_in(config).unwrap_or_default(),
            reach: reach_in(config).unwrap_or_default(),
        }
    }

    #[test]
    fn a_reach_nothing_names_is_absent_rather_than_guessed() {
        assert_eq!(reach_in("[Peer]\nAllowedIPs = 10.0.0.0/8\n"), None);
        assert_eq!(reach_in("[Interface]\nAddress = 100.64.0.2/10\n"), None);
    }

    #[test]
    fn a_config_on_disk_is_not_a_tunnel_that_is_up() {
        let path = std::env::temp_dir().join(format!("whelk-resting-{}.conf", std::process::id()));
        std::fs::write(&path, CONFIG).expect("a config that parses");
        assert_eq!(
            resting_state(&path),
            OverlayState::Off,
            "wg-quick is run by hand rather than as a service, so a config left after a reboot \
             must not read as joined while nothing routes"
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn the_interface_is_named_for_the_file_that_configures_it() {
        assert_eq!(
            interface_named_by(std::path::Path::new("/x/.config/whelk/whelk-overlay.conf")),
            "whelk-overlay"
        );
    }

    const CONFIG: &str =
        "[Interface]\nAddress = 100.64.0.9/10\n\n[Peer]\nEndpoint = server.example:51820\n";

    #[test]
    fn the_address_is_read_back_without_its_prefix() {
        assert_eq!(address_in(CONFIG), Some("100.64.0.9".to_string()));
    }

    #[test]
    fn the_endpoint_is_the_one_the_tunnel_dials() {
        assert_eq!(
            endpoint_in(CONFIG),
            Some("server.example:51820".to_string())
        );
    }

    #[test]
    fn an_indented_line_is_still_the_field() {
        assert_eq!(
            address_in("[Interface]\n  Address = 100.64.0.7/10\n"),
            Some("100.64.0.7".to_string())
        );
    }

    #[test]
    fn a_config_with_no_peer_is_not_a_join() {
        assert_eq!(endpoint_in("[Interface]\nAddress = 100.64.0.9/10\n"), None);
    }

    #[test]
    fn nothing_written_is_not_a_join() {
        assert_eq!(
            resting_state(std::path::Path::new("/nowhere/whelk-overlay.conf")),
            OverlayState::Off
        );
    }
}

#[cfg(test)]
mod invite_tests {
    use super::*;

    #[test]
    fn a_joined_device_can_hand_the_network_on() {
        let joined = OverlayState::Joined {
            address: "100.64.0.2".into(),
            endpoint: "server.example:51820".into(),
            server_public_key: "xTIBA5rboUvnH4htodjb6e697QjLERt1NAB4mZqp8Dg=".into(),
            reach: "family".into(),
        };
        let invite = invite_for(&joined).expect("the device that joined knows the network");
        assert_eq!(invite.endpoint, "server.example:51820");
        assert_eq!(
            invite.public_key,
            "xTIBA5rboUvnH4htodjb6e697QjLERt1NAB4mZqp8Dg="
        );
        assert_eq!(invite.reach, "family");
    }

    #[test]
    fn a_device_that_did_not_join_hands_on_nothing() {
        assert!(invite_for(&OverlayState::Off).is_none());
        assert!(invite_for(&OverlayState::Refused {
            sentence: "no".into()
        })
        .is_none());
    }

    #[test]
    fn a_config_read_back_from_disk_still_names_the_server_key() {
        let text = whelk_core::overlay_client_config(
            "100.64.0.2".into(),
            "xTIBA5rboUvnH4htodjb6e697QjLERt1NAB4mZqp8Dg=".into(),
            "server.example:51820".into(),
        );
        assert_eq!(
            public_key_in(&text),
            Some("xTIBA5rboUvnH4htodjb6e697QjLERt1NAB4mZqp8Dg=".to_string()),
            "a client restarted after a join still has a network to hand on"
        );
    }
}
