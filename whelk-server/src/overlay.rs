use crate::lock::LockRecover;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Peer {
    pub device_id: String,
    pub public_key: String,
    pub index: u32,
    pub address: String,
    pub enrolled_at: i64,
    #[serde(default)]
    pub enroller: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EnrollError {
    MalformedPublicKey,
    MalformedDeviceId,
    Exhausted,
    KeyBelongsToAnotherDevice,
    DeviceBelongsToAnotherEnroller,
    KeyChangeNeedsALeaveFirst,
    RosterUnreadable { reason: String },
    NotSaved { reason: String },
}

impl std::fmt::Display for EnrollError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            EnrollError::MalformedPublicKey => write!(
                f,
                "public_key is not a WireGuard public key: it must be 44 characters of base64"
            ),
            EnrollError::MalformedDeviceId => {
                write!(f, "device_id must be present and not blank")
            }
            EnrollError::Exhausted => write!(
                f,
                "the overlay has no address left, so this device cannot be given one"
            ),
            EnrollError::KeyBelongsToAnotherDevice => write!(
                f,
                "another device is already enrolled with that public key. WireGuard identifies a peer by its key, so two devices cannot share one"
            ),
            EnrollError::DeviceBelongsToAnotherEnroller => write!(
                f,
                "a device with that name was enrolled with a different token, so this one cannot take its address. Remove it from the roster first"
            ),
            EnrollError::KeyChangeNeedsALeaveFirst => write!(
                f,
                "that device is already on the private network with a different key. Leave the network on that device and join again, which is what mints a new key: taking the address here would put the device that holds it off the network without telling anyone"
            ),
            EnrollError::RosterUnreadable { reason } => write!(
                f,
                "the roster of enrolled devices cannot be read, so no address can be given out without risking one that is already taken: {reason}"
            ),
            EnrollError::NotSaved { reason } => write!(
                f,
                "the roster of enrolled devices could not be written, so this device was not enrolled: {reason}"
            ),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Enrolled {
    pub peer: Peer,
    pub inserted: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RevokeAuth {
    Authorized { public_key: String },
    NotFound,
    NotYours,
}

fn enroller_may_revoke(peer_enroller: &str, caller: &str) -> bool {
    !peer_enroller.is_empty() && peer_enroller == caller
}

#[derive(Clone)]
pub struct PeerRegistry {
    path: PathBuf,
    lock: Arc<Mutex<()>>,
}

impl PeerRegistry {
    pub fn from_env() -> Self {
        let path = std::env::var("WHELK_OVERLAY_PEERS_PATH")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(default_path);
        PeerRegistry::with_path(path)
    }

    pub fn with_path(path: impl Into<PathBuf>) -> Self {
        PeerRegistry {
            path: path.into(),
            lock: Arc::new(Mutex::new(())),
        }
    }

    pub fn peers(&self) -> Result<Vec<Peer>, String> {
        let _guard = self.lock.lock_recover();
        self.load()
    }

    pub fn enroll(
        &self,
        device_id: &str,
        public_key: &str,
        enroller: &str,
        now: i64,
    ) -> Result<Enrolled, EnrollError> {
        if device_id.trim().is_empty() {
            return Err(EnrollError::MalformedDeviceId);
        }
        if !whelk_core::overlay_public_key_is_wellformed(public_key.to_string()) {
            return Err(EnrollError::MalformedPublicKey);
        }
        let _guard = self.lock.lock_recover();
        let mut peers = self
            .load()
            .map_err(|reason| EnrollError::RosterUnreadable { reason })?;

        if peers
            .iter()
            .any(|p| p.public_key == public_key && p.device_id != device_id)
        {
            return Err(EnrollError::KeyBelongsToAnotherDevice);
        }

        if let Some(existing) = peers.iter().find(|p| p.device_id == device_id) {
            if !existing.enroller.is_empty() && existing.enroller != enroller {
                return Err(EnrollError::DeviceBelongsToAnotherEnroller);
            }
            if existing.public_key != public_key {
                return Err(EnrollError::KeyChangeNeedsALeaveFirst);
            }
        }

        if let Some(existing) = peers.iter_mut().find(|p| p.device_id == device_id) {
            existing.enroller = enroller.to_string();
            existing.enrolled_at = now;
            let peer = existing.clone();
            self.save(&peers)
                .map_err(|reason| EnrollError::NotSaved { reason })?;
            return Ok(Enrolled {
                peer,
                inserted: false,
            });
        }

        let taken = peers.iter().map(|p| p.index).collect();
        let index = whelk_core::overlay_next_index(taken).ok_or(EnrollError::Exhausted)?;
        let address = whelk_core::overlay_address_for_index(index).ok_or(EnrollError::Exhausted)?;
        let peer = Peer {
            device_id: device_id.to_string(),
            public_key: public_key.to_string(),
            index,
            address,
            enrolled_at: now,
            enroller: enroller.to_string(),
        };
        peers.push(peer.clone());
        self.save(&peers)
            .map_err(|reason| EnrollError::NotSaved { reason })?;
        Ok(Enrolled {
            peer,
            inserted: true,
        })
    }

    pub fn authorize_revoke(&self, device_id: &str, enroller: &str) -> Result<RevokeAuth, String> {
        let _guard = self.lock.lock_recover();
        let peers = self.load()?;
        Ok(match peers.into_iter().find(|p| p.device_id == device_id) {
            None => RevokeAuth::NotFound,
            Some(peer) if enroller_may_revoke(&peer.enroller, enroller) => RevokeAuth::Authorized {
                public_key: peer.public_key,
            },
            Some(_) => RevokeAuth::NotYours,
        })
    }

    pub fn revoke(&self, device_id: &str, enroller: &str) -> Result<bool, String> {
        let _guard = self.lock.lock_recover();
        let mut peers = self.load()?;
        let before = peers.len();
        peers.retain(|p| p.device_id != device_id || !enroller_may_revoke(&p.enroller, enroller));
        let removed = peers.len() != before;
        if removed {
            self.save(&peers)?;
        }
        Ok(removed)
    }

    fn load(&self) -> Result<Vec<Peer>, String> {
        let raw = match std::fs::read_to_string(&self.path) {
            Ok(raw) => raw,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(err) => {
                let reason = format!("{} cannot be read: {err}", self.path.display());
                crate::log_warn!("private network roster: {reason}");
                return Err(reason);
            }
        };
        serde_json::from_str(&raw).map_err(|err| {
            let reason = format!(
                "{} is not a valid roster: {err}. It holds every enrolled device, so this server does not write over it",
                self.path.display()
            );
            crate::log_warn!("private network roster: {reason}");
            reason
        })
    }

    fn save(&self, peers: &[Peer]) -> Result<(), String> {
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|err| format!("{} cannot be made: {err}", parent.display()))?;
        }
        let raw = serde_json::to_string_pretty(peers)
            .map_err(|err| format!("the roster cannot be written as JSON: {err}"))?;
        // Every enrolled device's public key and address, mode 600 like the
        // rest of the server's state.
        crate::licensing::write_private(&self.path, &raw)
            .map_err(|err| format!("{} cannot be written: {err}", self.path.display()))
    }
}

fn default_path() -> PathBuf {
    std::env::var("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("."))
        .join(".whelk")
        .join("overlay-peers.json")
}

#[cfg(test)]
mod tests {
    pub(super) use super::*;

    const KEY: &str = "xTIBA5rboUvnH4htodjb6e697QjLERt1NAB4mZqp8Dg=";
    const OTHER: &str = "yTIBA5rboUvnH4htodjb6e697QjLERt1NAB4mZqp8Dg=";

    #[test]
    fn an_existing_server_key_is_loaded_verbatim_never_reminted() {
        let dir = std::env::temp_dir().join(format!("whelk-overlay-key-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("overlay-server.key");
        std::fs::write(&path, format!("{KEY}\n")).unwrap();

        let loaded = ensure_server_key(&path).expect("an existing key loads without wg");
        assert_eq!(
            loaded, KEY,
            "the stored key is returned trimmed, not regenerated: re-minting would change the \
             server public key and break every enrolled peer"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    pub(super) struct TempFile(PathBuf);
    impl Drop for TempFile {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    pub(super) fn registry(name: &str) -> (PeerRegistry, TempFile) {
        let path = std::env::temp_dir().join(format!(
            "whelk-overlay-test-{}-{name}.json",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&path);
        (PeerRegistry::with_path(&path), TempFile(path))
    }

    #[test]
    fn a_device_is_given_the_first_free_address() {
        let (registry, _file) = registry("a_device_is_given_the_first_free_address");
        let peer = registry
            .enroll("device-a", KEY, "us", 10)
            .expect("enrolled")
            .peer;
        assert_eq!(peer.address, "100.64.0.2");
        assert_eq!(peer.index, 2);
    }

    #[test]
    fn enrolling_twice_with_the_same_key_keeps_the_address() {
        let (registry, _file) = registry("enrolling_twice_with_the_same_key");
        let first = registry
            .enroll("device-a", KEY, "us", 10)
            .expect("enrolled")
            .peer;
        let again = registry
            .enroll("device-a", KEY, "us", 20)
            .expect("re-enrolled")
            .peer;
        assert_eq!(again.address, first.address);
        assert_eq!(registry.peers().expect("roster").len(), 1);
    }

    #[test]
    fn a_key_change_needs_a_leave_first_rather_than_evicting_the_device() {
        let (registry, _file) = registry("a_key_change_needs_a_leave_first");
        let first = registry
            .enroll("device-a", KEY, "us", 10)
            .expect("enrolled")
            .peer;

        assert_eq!(
            registry.enroll("device-a", OTHER, "us", 20).unwrap_err(),
            EnrollError::KeyChangeNeedsALeaveFirst,
            "taking the address with a new key put the device holding it off the network with \
             nothing said to anyone"
        );
        assert_eq!(
            registry.peers().expect("roster")[0].public_key,
            first.public_key,
            "the device that holds the address keeps it"
        );

        registry.revoke("device-a", "us").expect("left");
        let rejoined = registry
            .enroll("device-a", OTHER, "us", 30)
            .expect("rejoined");
        assert!(rejoined.inserted);
    }

    #[test]
    fn a_device_enrolled_with_another_token_is_not_this_one_to_take() {
        let (registry, _file) = registry("a_device_enrolled_with_another_token");
        registry
            .enroll("device-a", KEY, "them", 10)
            .expect("theirs");
        assert_eq!(
            registry.enroll("device-a", KEY, "us", 20).unwrap_err(),
            EnrollError::DeviceBelongsToAnotherEnroller
        );
        assert!(
            !registry.revoke("device-a", "us").expect("revoke"),
            "a token that did not enroll a device cannot remove it either"
        );
        assert_eq!(registry.peers().expect("roster").len(), 1);
    }

    #[test]
    fn a_second_device_gets_the_next_address() {
        let (registry, _file) = registry("a_second_device_gets_the_next_address");
        registry.enroll("device-a", KEY, "us", 10).expect("a");
        let b = registry
            .enroll("device-b", OTHER, "us", 10)
            .expect("b")
            .peer;
        assert_eq!(b.address, "100.64.0.3");
    }

    #[test]
    fn a_revoked_device_frees_its_address_for_the_next_one() {
        let (registry, _file) = registry("a_revoked_device_frees_its_address_for_the_next_one");
        registry.enroll("device-a", KEY, "us", 10).expect("a");
        registry.enroll("device-b", OTHER, "us", 10).expect("b");
        assert!(registry.revoke("device-a", "us").expect("revoked"));
        let c = registry.enroll("device-c", KEY, "us", 10).expect("c").peer;
        assert_eq!(c.address, "100.64.0.2");
    }

    #[test]
    fn revoking_a_device_nobody_enrolled_changes_nothing() {
        let (registry, _file) = registry("revoking_a_device_nobody_enrolled_changes_nothing");
        registry.enroll("device-a", KEY, "us", 10).expect("a");
        assert!(!registry.revoke("device-z", "us").expect("revoked"));
        assert_eq!(registry.peers().expect("roster").len(), 1);
    }

    #[test]
    fn authorize_revoke_lets_the_enroller_through_and_names_the_key() {
        let (registry, _file) = registry("authorize_revoke_lets_the_enroller_through");
        registry.enroll("device-a", KEY, "us", 10).expect("a");
        match registry
            .authorize_revoke("device-a", "us")
            .expect("checked")
        {
            RevokeAuth::Authorized { public_key } => assert_eq!(public_key, KEY),
            other => panic!("the enroller must be allowed to revoke: {other:?}"),
        }
    }

    #[test]
    fn authorize_revoke_refuses_another_enroller_and_touches_nothing() {
        let (registry, _file) = registry("authorize_revoke_refuses_another_enroller");
        registry
            .enroll("device-a", KEY, "them", 10)
            .expect("theirs");
        assert_eq!(
            registry
                .authorize_revoke("device-a", "us")
                .expect("checked"),
            RevokeAuth::NotYours,
            "a token that did not enroll a device cannot authorize its removal"
        );
        assert_eq!(
            registry.peers().expect("roster").len(),
            1,
            "a refused authorization must not change the roster"
        );
    }

    #[test]
    fn authorize_revoke_reports_an_unknown_device_rather_than_authorizing_it() {
        let (registry, _file) = registry("authorize_revoke_reports_an_unknown_device");
        registry.enroll("device-a", KEY, "us", 10).expect("a");
        assert_eq!(
            registry
                .authorize_revoke("device-z", "us")
                .expect("checked"),
            RevokeAuth::NotFound
        );
    }

    #[test]
    fn a_roster_entry_with_no_enroller_is_revocable_by_nobody_until_it_is_re_enrolled() {
        let (registry, _file) = registry("authorize_revoke_empty_enroller");
        registry.enroll("device-a", KEY, "", 10).expect("stored");
        assert_eq!(
            registry
                .authorize_revoke("device-a", "someone")
                .expect("checked"),
            RevokeAuth::NotYours,
            "an enroller can only ever be a 32-hex fingerprint, so an empty one comes from a \
             hand-edited or truncated roster and must not let any token drop the peer"
        );
        assert_eq!(registry.peers().expect("roster").len(), 1);
    }

    #[test]
    fn a_key_that_is_not_a_key_is_refused_before_anything_is_written() {
        let (registry, _file) =
            registry("a_key_that_is_not_a_key_is_refused_before_anything_is_written");
        assert_eq!(
            registry
                .enroll("device-a", "nonsense", "us", 10)
                .unwrap_err(),
            EnrollError::MalformedPublicKey
        );
        assert!(registry.peers().expect("roster").is_empty());
    }

    #[test]
    fn a_roster_that_does_not_parse_is_not_read_as_an_empty_one() {
        let (registry, file) = registry("a_roster_that_does_not_parse_is_not_read_as_an_empty_one");
        registry.enroll("device-a", KEY, "us", 10).expect("a");
        std::fs::write(&file.0, "[{\"device_id\": \"device-a\"").expect("truncate");
        assert!(
            registry.peers().is_err(),
            "a truncated roster is a fault to report, not a roster with nobody in it"
        );
        match registry.enroll("device-b", OTHER, "us", 20) {
            Err(EnrollError::RosterUnreadable { .. }) => {}
            other => panic!(
                "enrolling against an unreadable roster would hand out an address twice: {other:?}"
            ),
        }
        assert_eq!(
            std::fs::read_to_string(&file.0).expect("still there"),
            "[{\"device_id\": \"device-a\"",
            "the file that could not be read is left as it is"
        );
    }

    #[test]
    fn a_roster_that_cannot_be_written_refuses_the_enrollment() {
        use std::os::unix::fs::PermissionsExt;
        let directory = std::env::temp_dir().join(format!(
            "whelk-overlay-test-{}-read-only",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).expect("directory");
        let path = directory.join("overlay-peers.json");
        std::fs::write(&path, "[]").expect("an empty roster that reads fine");
        std::fs::set_permissions(&directory, std::fs::Permissions::from_mode(0o500))
            .expect("read-only");

        // A privileged user (root) bypasses directory permissions, so the
        // read-only directory above does not refuse a write and this test's
        // premise does not hold — as in a CI container that runs as root.
        // Probe: if we can still create a file here, we are privileged; restore
        // the directory, clean up, and skip rather than assert a refusal that
        // will never come.
        if std::fs::write(directory.join(".probe"), b"x").is_ok() {
            let _ = std::fs::remove_file(directory.join(".probe"));
            let _ = std::fs::set_permissions(&directory, std::fs::Permissions::from_mode(0o700));
            let _ = std::fs::remove_dir_all(&directory);
            return;
        }

        let registry = PeerRegistry::with_path(&path);
        let refusal = registry.enroll("device-a", KEY, "us", 10);

        std::fs::set_permissions(&directory, std::fs::Permissions::from_mode(0o700))
            .expect("writable again");
        let _ = std::fs::remove_dir_all(&directory);

        match refusal {
            Err(EnrollError::NotSaved { .. }) => {}
            other => panic!("an enrollment nothing recorded must not read as done: {other:?}"),
        }
    }

    #[test]
    fn nothing_is_left_beside_the_roster_after_a_write() {
        let (registry, file) = registry("nothing_is_left_beside_the_roster_after_a_write");
        registry.enroll("device-a", KEY, "us", 10).expect("a");
        assert!(
            !file.0.with_extension("json.writing").exists(),
            "the temporary file is renamed over the target, never left behind"
        );
    }

    #[test]
    fn a_blank_device_id_is_refused() {
        let (registry, _file) = registry("a_blank_device_id_is_refused");
        assert_eq!(
            registry.enroll("   ", KEY, "us", 10).unwrap_err(),
            EnrollError::MalformedDeviceId
        );
    }
}

pub trait WireGuardDevice: Send + Sync {
    fn apply(&self, interface: &str, peers: &[Peer]) -> Result<(), String>;
    fn remove(&self, interface: &str, public_key: &str) -> Result<(), String>;
}

pub struct WgCommand;

impl WireGuardDevice for WgCommand {
    fn apply(&self, interface: &str, peers: &[Peer]) -> Result<(), String> {
        let interface = &whelk_core::overlay_kernel_interface(interface.to_string());
        for peer in peers {
            run(&[
                "set",
                interface,
                "peer",
                &peer.public_key,
                "allowed-ips",
                &whelk_core::overlay_peer_allowed_ips(peer.address.clone()),
            ])?;
        }
        Ok(())
    }

    fn remove(&self, interface: &str, public_key: &str) -> Result<(), String> {
        let interface = &whelk_core::overlay_kernel_interface(interface.to_string());
        run(&["set", interface, "peer", public_key, "remove"])
    }
}

pub fn wg_path() -> String {
    std::env::var("WHELK_WG_PATH")
        .ok()
        .map(|it| it.trim().to_string())
        .filter(|it| it.starts_with('/'))
        .unwrap_or_else(|| "wg".to_string())
}

fn already_root() -> bool {
    std::process::Command::new("id")
        .arg("-u")
        .output()
        .ok()
        .filter(|out| out.status.success())
        .map(|out| String::from_utf8_lossy(&out.stdout).trim() == "0")
        .unwrap_or(false)
}

fn run(args: &[&str]) -> Result<(), String> {
    let wg = wg_path();
    let (program, leading): (&str, Vec<&str>) = match already_root() {
        true => (wg.as_str(), Vec::new()),
        false => ("sudo", vec!["-n", wg.as_str()]),
    };
    let out = whelk_connectors::child_env::command(program)
        .args(leading)
        .args(args)
        .output()
        .map_err(|e| {
            format!(
                "could not run `wg`: {e}. Install wireguard-tools on the machine running this server."
            )
        })?;
    if out.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
    if !already_root() && (stderr.contains("password") || stderr.contains("not allowed")) {
        return Err(
            "this server may not add or remove peers on the private network's interface. \
             Managing an interface needs administrator rights, and this server runs as you \
             rather than as root. Run `sudo whelk server net enable --endpoint <host:port>` on \
             this machine, which grants it permission for that one command."
                .to_string(),
        );
    }
    Err(format!(
        "`wg {}` failed: {}",
        args.join(" "),
        if stderr.is_empty() {
            "no message".to_string()
        } else {
            stderr
        }
    ))
}

pub fn server_key_path() -> PathBuf {
    if let Some(explicit) = std::env::var("WHELK_OVERLAY_KEY_PATH")
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
    {
        return PathBuf::from(explicit);
    }
    std::env::var("HOME")
        .map(|home| PathBuf::from(home).join(".config/whelk/overlay-server.key"))
        .unwrap_or_else(|_| PathBuf::from("overlay-server.key"))
}

pub fn conf_path_for(interface: &str) -> PathBuf {
    let dir = server_key_path()
        .parent()
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    dir.join(format!("{interface}.conf"))
}

pub fn ensure_server_key(path: &Path) -> Result<String, String> {
    if let Ok(existing) = std::fs::read_to_string(path) {
        let key = existing.trim().to_string();
        if !key.is_empty() {
            return Ok(key);
        }
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)
            .map_err(|e| format!("could not prepare {}: {e}", dir.display()))?;
    }
    let key = generate_private_key()?;
    whelk_core::secret_file::write_private_file(path, &format!("{key}\n"))?;
    Ok(key)
}

fn generate_private_key() -> Result<String, String> {
    let out = whelk_connectors::child_env::command(wg_path())
        .arg("genkey")
        .output()
        .map_err(|e| {
            format!("could not run `wg genkey`: {e}. Install wireguard-tools on the machine running this server.")
        })?;
    if !out.status.success() {
        return Err(format!(
            "`wg genkey` failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    let key = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if key.is_empty() {
        return Err("`wg genkey` produced no key".to_string());
    }
    Ok(key)
}

fn interface_is_up(interface: &str) -> bool {
    Path::new(&format!("/sys/class/net/{interface}")).exists()
}

fn run_wg_quick(args: &[&str]) -> Result<(), String> {
    let quick = std::env::var("WHELK_WG_QUICK_PATH")
        .ok()
        .map(|it| it.trim().to_string())
        .filter(|it| it.starts_with('/'))
        .unwrap_or_else(|| "wg-quick".to_string());
    let (program, leading): (&str, Vec<&str>) = match already_root() {
        true => (quick.as_str(), Vec::new()),
        false => ("sudo", vec!["-n", quick.as_str()]),
    };
    let out = whelk_connectors::child_env::command(program)
        .args(leading)
        .args(args)
        .output()
        .map_err(|e| {
            format!("could not run `wg-quick`: {e}. Install wireguard-tools on the machine running this server.")
        })?;
    if out.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
    if !already_root() && (stderr.contains("password") || stderr.contains("not allowed")) {
        return Err(
            "this server may not bring up the private network's interface. Creating an interface \
             needs administrator rights, and this server runs as you rather than as root. Grant it \
             permission for wg-quick, or provision the interface yourself and unset \
             WHELK_OVERLAY_MANAGE_INTERFACE."
                .to_string(),
        );
    }
    Err(format!(
        "`wg-quick {}` failed: {}",
        args.join(" "),
        if stderr.is_empty() {
            "no message".to_string()
        } else {
            stderr
        }
    ))
}

pub fn bring_up(interface: &str, private_key: &str, listen_port: u16) -> Result<String, String> {
    if !cfg!(target_os = "linux") {
        return Err(
            "managed interface bring-up is supported on Linux only, because bringing a WireGuard \
             interface up unattended relies on Linux naming and grants. On macOS, provision the \
             interface yourself and set WHELK_OVERLAY_MANAGE_INTERFACE=0."
                .to_string(),
        );
    }
    let conf_path = conf_path_for(interface);
    let desired = format!(
        "{}\n",
        whelk_core::overlay_server_config(private_key.to_string(), listen_port).trim()
    );

    if interface_is_up(interface) {
        let ours = std::fs::read_to_string(&conf_path)
            .map(|existing| existing == desired)
            .unwrap_or(false);
        if ours {
            return Ok(interface.to_string());
        }
        return Err(format!(
            "{interface} is already up, but not with the configuration this server serves, so a \
             client would be handed a public key the interface does not hold. Bring it down with \
             `sudo wg-quick down {interface}` and start the server again."
        ));
    }

    if let Some(dir) = conf_path.parent() {
        std::fs::create_dir_all(dir)
            .map_err(|e| format!("could not prepare {}: {e}", dir.display()))?;
    }
    let current = std::fs::read_to_string(&conf_path).ok();
    if current.as_deref() != Some(desired.as_str()) {
        whelk_core::secret_file::write_private_file(&conf_path, &desired)?;
    }
    run_wg_quick(&["up", &conf_path.to_string_lossy()])?;
    Ok(interface.to_string())
}

#[cfg(test)]
pub struct RecordingDevice {
    pub applied: Mutex<Vec<(String, Vec<Peer>)>>,
    pub removed: Mutex<Vec<(String, String)>>,
    pub refuse: bool,
}

#[cfg(test)]
impl Default for RecordingDevice {
    fn default() -> Self {
        RecordingDevice {
            applied: Mutex::new(Vec::new()),
            removed: Mutex::new(Vec::new()),
            refuse: false,
        }
    }
}

#[cfg(test)]
impl WireGuardDevice for RecordingDevice {
    fn apply(&self, interface: &str, peers: &[Peer]) -> Result<(), String> {
        if self.refuse {
            return Err("the interface is not up".to_string());
        }
        self.applied
            .lock_recover()
            .push((interface.to_string(), peers.to_vec()));
        Ok(())
    }

    fn remove(&self, interface: &str, public_key: &str) -> Result<(), String> {
        if self.refuse {
            return Err("the interface is not up".to_string());
        }
        self.removed
            .lock_recover()
            .push((interface.to_string(), public_key.to_string()));
        Ok(())
    }
}

#[cfg(test)]
mod device_tests {
    use super::*;

    const KEY: &str = "xTIBA5rboUvnH4htodjb6e697QjLERt1NAB4mZqp8Dg=";

    fn peer(address: &str) -> Peer {
        Peer {
            enroller: "us".to_string(),
            device_id: "phone".into(),
            public_key: KEY.into(),
            index: 2,
            address: address.into(),
            enrolled_at: 0,
        }
    }

    #[test]
    fn a_peer_is_bound_to_its_own_address_and_no_other() {
        let device = RecordingDevice::default();
        device.apply("wg0", &[peer("100.64.0.2")]).expect("applied");
        let applied = device.applied.lock_recover();
        let (interface, peers) = &applied[0];
        assert_eq!(interface, "wg0");
        assert_eq!(peers[0].address, "100.64.0.2");
    }

    #[test]
    fn a_device_that_refuses_says_so_rather_than_reporting_success() {
        let device = RecordingDevice {
            refuse: true,
            ..RecordingDevice::default()
        };
        assert!(device.apply("wg0", &[peer("100.64.0.2")]).is_err());
    }
}

#[cfg(test)]
mod rotation_tests {
    use super::tests::registry;
    use super::*;

    const KEY: &str = "xTIBA5rboUvnH4htodjb6e697QjLERt1NAB4mZqp8Dg=";

    #[test]
    fn re_enrolling_the_same_key_inserts_nothing() {
        let (registry, _file) = registry("rotation_same_key");
        registry.enroll("phone", KEY, "us", 10).expect("first");
        assert!(
            !registry
                .enroll("phone", KEY, "us", 20)
                .expect("again")
                .inserted
        );
    }

    #[test]
    fn a_key_another_device_already_holds_is_refused() {
        let (registry, _file) = registry("rotation_duplicate_key");
        registry.enroll("phone", KEY, "us", 10).expect("first");
        assert_eq!(
            registry.enroll("laptop", KEY, "us", 10).unwrap_err(),
            EnrollError::KeyBelongsToAnotherDevice,
            "WireGuard keys a peer by its public key, so a duplicate would steal the first device's address"
        );
    }
}
