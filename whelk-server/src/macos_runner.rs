use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use tokio::sync::Semaphore;

use crate::products::HostFacts;

pub const MAX_VMS: usize = 2;
pub const MIN_MEMORY_MB: u64 = 4096;
pub const IDENTITY_VAR: &str = "WHELK_MACOS_IDENTITY";
pub const IDENTITY_PASSWORD_VAR: &str = "WHELK_MACOS_IDENTITY_PASSWORD";
const DEFAULT_TOOL: &str = "/opt/homebrew/bin/tart";
const STOP_SECS: &str = "10";
const GUEST_SCRIPT: &str = r#"set -eu
while IFS= read -r line; do
  [ -z "$line" ] && break
  export "${line%%=*}=$(printf '%s' "${line#*=}" | /usr/bin/base64 -D)"
done
cd "/Volumes/My Shared Files/work"
if [ -n "${WHELK_MACOS_IDENTITY:-}" ]; then
  keychain=whelk-run.keychain
  pass=$(/usr/bin/uuidgen)
  p12="$(/usr/bin/mktemp -d)/identity.p12"
  printf '%s' "$WHELK_MACOS_IDENTITY" | /usr/bin/base64 -D > "$p12"
  /usr/bin/security create-keychain -p "$pass" "$keychain"
  /usr/bin/security set-keychain-settings "$keychain"
  /usr/bin/security unlock-keychain -p "$pass" "$keychain"
  /usr/bin/security import "$p12" -k "$keychain" -P "${WHELK_MACOS_IDENTITY_PASSWORD:-}" -T /usr/bin/codesign -T /usr/bin/productsign -T /usr/bin/security
  /usr/bin/security set-key-partition-list -S apple-tool:,apple:,codesign: -s -k "$pass" "$keychain" > /dev/null
  /usr/bin/security list-keychains -d user -s "$keychain" login.keychain
  rm -f "$p12"
  echo "the signing identity is in the keychain $keychain of this run"
fi
unset WHELK_MACOS_IDENTITY WHELK_MACOS_IDENTITY_PASSWORD
exec "$@" < /dev/null
"#;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MacLane {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identity: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identity_password: Option<String>,
}

#[derive(Debug, Clone)]
pub struct MacRunner {
    pub tool: PathBuf,
    pub image: String,
    vms: Arc<Semaphore>,
}

#[derive(Debug, Clone)]
pub enum MacAvailability {
    Ready(MacRunner),
    Unavailable(String),
}

impl MacRunner {
    pub fn new(tool: PathBuf, image: String) -> MacRunner {
        MacRunner {
            tool,
            image,
            vms: Arc::new(Semaphore::new(MAX_VMS)),
        }
    }

    pub fn vms(&self) -> Arc<Semaphore> {
        self.vms.clone()
    }

    pub fn running(&self) -> usize {
        MAX_VMS - self.vms.available_permits()
    }
}

pub fn decide(facts: &HostFacts, tool: Option<String>, image: Option<String>) -> MacAvailability {
    if facts.os != "macos" {
        return MacAvailability::Unavailable(
            "a macOS lane runs in a macOS VM, and only a Whelk Server on a Mac can start one. Run the lane on a Whelk Server on a Mac with Apple silicon.".to_string(),
        );
    }
    if facts.arch != "aarch64" {
        return MacAvailability::Unavailable(
            "this Mac has an Intel processor. A macOS VM needs Apple silicon, so this Mac cannot run a macOS lane.".to_string(),
        );
    }
    let Some(image) = image.filter(|name| !name.starts_with('-')) else {
        return MacAvailability::Unavailable(
            "no usable golden image is set. Make a macOS VM that holds Xcode with tart, then set WHELK_SERVER_MACOS_IMAGE to its name and restart the server.".to_string(),
        );
    };
    MacAvailability::Ready(MacRunner::new(
        PathBuf::from(tool.unwrap_or_else(|| DEFAULT_TOOL.to_string())),
        image,
    ))
}

pub fn register(availability: MacAvailability) -> MacAvailability {
    let MacAvailability::Ready(runner) = availability else {
        return availability;
    };
    let checked = whelk_connectors::child_env::command(&runner.tool)
        .args(get_args(&runner.image))
        .stdin(std::process::Stdio::null())
        .output();
    match checked {
        Ok(output) if output.status.success() => {
            crate::log_info!(
                "the macOS runner is registered: {} with the golden image {}, at most {MAX_VMS} VMs at one time",
                runner.tool.display(),
                runner.image
            );
            MacAvailability::Ready(runner)
        }
        Ok(output) => MacAvailability::Unavailable(format!(
            "{} cannot read the golden image {:?}: {}. Check WHELK_SERVER_MACOS_IMAGE against `tart list`.",
            runner.tool.display(),
            runner.image,
            String::from_utf8_lossy(&output.stderr).trim()
        )),
        Err(e) => MacAvailability::Unavailable(format!(
            "could not start {}: {e}. Install tart for this server's user, or set WHELK_SERVER_MACOS_TOOL to its path.",
            runner.tool.display()
        )),
    }
}

pub fn from_env() -> MacAvailability {
    let read = |name: &str| {
        crate::config::setting(name)
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
    };
    register(decide(
        &HostFacts::read(),
        read("MACOS_TOOL"),
        read("MACOS_IMAGE"),
    ))
}

pub fn report(availability: &MacAvailability) -> serde_json::Value {
    match availability {
        MacAvailability::Ready(runner) => serde_json::json!({
            "available": true,
            "tool": runner.tool.display().to_string(),
            "image": runner.image,
            "vms_max": MAX_VMS,
            "vms_running": runner.running(),
        }),
        MacAvailability::Unavailable(reason) => serde_json::json!({
            "available": false,
            "reason": reason,
        }),
    }
}

pub fn validate(name: &str, mac: &MacLane, lane: &crate::products::Lane) -> Result<(), String> {
    if lane.image.is_some() || lane.dockerfile.is_some() {
        return Err(format!(
            "the lane {name:?} must name exactly one of image, dockerfile and macos."
        ));
    }
    if lane.deliver.is_some() || lane.reach_server {
        return Err(format!(
            "the macOS lane {name:?} cannot use deliver or reach_server. Keep the build with artifacts."
        ));
    }
    if lane.memory_mb < MIN_MEMORY_MB {
        return Err(format!(
            "memory_mb of the macOS lane {name:?} is {}. A macOS VM needs {MIN_MEMORY_MB} or more.",
            lane.memory_mb
        ));
    }
    match (&mac.identity, &mac.identity_password) {
        (None, None) => Ok(()),
        (Some(identity), Some(password))
            if identity != password
                && lane.secrets.contains(identity)
                && lane.secrets.contains(password) =>
        {
            Ok(())
        }
        _ => Err(format!(
            "macos.identity and macos.identity_password of the lane {name:?} must name two different secrets, and secrets of the lane must declare both."
        )),
    }
}

pub fn vm_name(product: &str, id: &str) -> String {
    format!("whelk-{product}_run-{id}")
}

fn get_args(image: &str) -> Vec<String> {
    ["get", image, "--format", "json"]
        .map(String::from)
        .to_vec()
}

pub fn clone_args(image: &str, vm: &str) -> Vec<String> {
    ["clone", image, vm].map(String::from).to_vec()
}

pub fn set_args(vm: &str, cpus: u32, memory_mb: u64) -> Vec<String> {
    vec![
        "set".to_string(),
        vm.to_string(),
        "--cpu".to_string(),
        cpus.to_string(),
        "--memory".to_string(),
        memory_mb.to_string(),
        "--random-mac".to_string(),
        "--random-serial".to_string(),
    ]
}

pub fn run_args(vm: &str, work: &Path, cache: &Path, network: bool) -> Vec<String> {
    let mut args = vec![
        "run".to_string(),
        vm.to_string(),
        "--no-graphics".to_string(),
        format!("--dir=work:{}", work.display()),
        format!("--dir=cache:{}", cache.display()),
    ];
    if !network {
        args.push("--net-host".to_string());
    }
    args
}

pub fn ready_args(vm: &str) -> Vec<String> {
    ["exec", vm, "/usr/bin/true"].map(String::from).to_vec()
}

pub fn exec_args(vm: &str, command: &[String]) -> Vec<String> {
    let mut args: Vec<String> = ["exec", "-i", vm, "/bin/sh", "-c", GUEST_SCRIPT, "whelk-run"]
        .map(String::from)
        .to_vec();
    args.extend(command.iter().cloned());
    args
}

pub fn stop_args(vm: &str) -> Vec<String> {
    ["stop", vm, "--timeout", STOP_SECS]
        .map(String::from)
        .to_vec()
}

pub fn delete_args(vm: &str) -> Vec<String> {
    ["delete", vm].map(String::from).to_vec()
}

pub fn stdin_block(mac: &MacLane, run: &[(&str, &str)], secrets: &[(String, String)]) -> String {
    let mut block = String::new();
    for (name, value) in run {
        block.push_str(&line(name, value));
    }
    for (name, value) in secrets {
        let var = if mac.identity.as_ref() == Some(name) {
            IDENTITY_VAR
        } else if mac.identity_password.as_ref() == Some(name) {
            IDENTITY_PASSWORD_VAR
        } else {
            name
        };
        block.push_str(&line(var, value));
    }
    block.push('\n');
    block
}

fn line(name: &str, value: &str) -> String {
    let encoded =
        whelk_core::codec::base64_encode(value.as_bytes(), whelk_core::codec::Alphabet::Standard);
    format!("{name}={encoded}\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mac(os: &str, arch: &str) -> HostFacts {
        HostFacts {
            os: os.to_string(),
            arch: arch.to_string(),
            macos_major: Some(26),
            in_container: false,
        }
    }

    #[test]
    fn only_a_mac_with_apple_silicon_and_a_golden_image_runs_a_macos_lane() {
        let image = || Some("xcode-26".to_string());
        let reason = |a: MacAvailability| match a {
            MacAvailability::Unavailable(reason) => reason,
            MacAvailability::Ready(_) => panic!("ready"),
        };
        assert!(reason(decide(&mac("linux", "x86_64"), None, image())).contains("on a Mac"));
        assert!(reason(decide(&mac("macos", "x86_64"), None, image())).contains("Intel"));
        assert!(reason(decide(&mac("macos", "aarch64"), None, None))
            .contains("WHELK_SERVER_MACOS_IMAGE"));
        assert!(reason(decide(
            &mac("macos", "aarch64"),
            None,
            Some("--help".into())
        ))
        .contains("no usable golden image"));
        let MacAvailability::Ready(runner) = decide(&mac("macos", "aarch64"), None, image()) else {
            panic!("not ready");
        };
        assert_eq!(runner.tool, PathBuf::from(DEFAULT_TOOL));
        assert_eq!(report(&MacAvailability::Ready(runner))["vms_max"], 2);
    }

    #[test]
    fn registration_refuses_a_golden_image_that_the_tool_cannot_read() {
        let ready =
            MacAvailability::Ready(MacRunner::new(PathBuf::from("/usr/bin/false"), "x".into()));
        assert!(
            matches!(register(ready), MacAvailability::Unavailable(r) if r.contains("cannot read the golden image"))
        );
        let ready =
            MacAvailability::Ready(MacRunner::new(PathBuf::from("/usr/bin/true"), "x".into()));
        assert!(matches!(register(ready), MacAvailability::Ready(_)));
    }

    #[test]
    fn a_lane_without_network_reaches_only_the_host() {
        let args = run_args("vm", Path::new("/r/work"), Path::new("/r/cache"), false);
        assert!(args.contains(&"--net-host".to_string()));
        assert!(args.contains(&"--dir=work:/r/work".to_string()));
        assert!(!run_args("vm", Path::new("/w"), Path::new("/c"), true)
            .contains(&"--net-host".to_string()));
    }

    #[test]
    fn the_identity_goes_to_the_keychain_variables_and_not_under_its_own_name() {
        let lane = MacLane {
            identity: Some("P12".into()),
            identity_password: Some("P12_PASSWORD".into()),
        };
        let block = stdin_block(
            &lane,
            &[("WHELK_RUN_ID", "1")],
            &[
                ("P12".into(), "cGtjcw==".into()),
                ("P12_PASSWORD".into(), "hunter2".into()),
                ("TOKEN".into(), "abc".into()),
                (
                    "PEM".into(),
                    "-----BEGIN-----\nPATH=/tmp/evil\n-----END-----".into(),
                ),
            ],
        );
        assert_eq!(
            block,
            "WHELK_RUN_ID=MQ==\nWHELK_MACOS_IDENTITY=Y0d0amN3PT0=\nWHELK_MACOS_IDENTITY_PASSWORD=aHVudGVyMg==\nTOKEN=YWJj\nPEM=LS0tLS1CRUdJTi0tLS0tClBBVEg9L3RtcC9ldmlsCi0tLS0tRU5ELS0tLS0=\n\n"
        );
        assert_eq!(block.lines().filter(|line| line.is_empty()).count(), 1);
        assert!(GUEST_SCRIPT.contains("unset WHELK_MACOS_IDENTITY WHELK_MACOS_IDENTITY_PASSWORD"));
    }
}
