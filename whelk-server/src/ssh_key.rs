use std::io;
use std::path::PathBuf;
use std::process::Command;

fn key_dir() -> PathBuf {
    if let Ok(explicit) = std::env::var("WHELK_SERVER_SSH_DIR") {
        return PathBuf::from(explicit);
    }
    std::env::var("HOME")
        .map(|home| PathBuf::from(home).join(".config/whelk/ssh"))
        .unwrap_or_else(|_| PathBuf::from("whelk-ssh"))
}

pub fn private_key_path() -> PathBuf {
    key_dir().join("id_ed25519")
}

pub fn public_key_path() -> PathBuf {
    key_dir().join("id_ed25519.pub")
}

pub fn known_hosts_path() -> PathBuf {
    key_dir().join("known_hosts")
}

/// Make the server's SSH keypair if it is not there yet, and return the private
/// key path. `ssh-keygen` from the system writes the key, so this server holds
/// no cryptography of its own (tenet 7). The private key never leaves the host.
pub fn ensure_keypair() -> io::Result<PathBuf> {
    let private = private_key_path();
    if private.exists() {
        return Ok(private);
    }
    let dir = key_dir();
    std::fs::create_dir_all(&dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))?;
    }
    let output = Command::new("ssh-keygen")
        .args(["-t", "ed25519", "-N", "", "-C", "whelk-server", "-f"])
        .arg(&private)
        .output()
        .map_err(|why| {
            io::Error::new(
                why.kind(),
                format!(
                    "ssh-keygen could not run ({why}). Install OpenSSH on the server, then clone again."
                ),
            )
        })?;
    if !output.status.success() {
        return Err(io::Error::other(format!(
            "ssh-keygen failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )));
    }
    Ok(private)
}

/// The public key line to add to a GitHub account or a repository deploy key.
pub fn public_key() -> io::Result<String> {
    ensure_keypair()?;
    Ok(std::fs::read_to_string(public_key_path())?
        .trim()
        .to_string())
}

/// The `GIT_SSH_COMMAND` a clone uses: the managed key alone, and a known_hosts
/// file this server owns. `accept-new` pins each host the first time, so a later
/// clone verifies it and a changed host key is refused.
pub fn git_ssh_command() -> io::Result<String> {
    let private = ensure_keypair()?;
    let known_hosts = known_hosts_path();
    Ok(format!(
        "ssh -o BatchMode=yes -o ConnectTimeout=20 -o IdentitiesOnly=yes \
         -o StrictHostKeyChecking=accept-new -i \"{}\" -o UserKnownHostsFile=\"{}\"",
        private.display(),
        known_hosts.display()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct DirGuard(Option<std::ffi::OsString>, PathBuf);
    impl DirGuard {
        fn set(dir: &std::path::Path) -> Self {
            let prior = std::env::var_os("WHELK_SERVER_SSH_DIR");
            std::env::set_var("WHELK_SERVER_SSH_DIR", dir);
            DirGuard(prior, dir.to_path_buf())
        }
    }
    impl Drop for DirGuard {
        fn drop(&mut self) {
            match &self.0 {
                Some(prior) => std::env::set_var("WHELK_SERVER_SSH_DIR", prior),
                None => std::env::remove_var("WHELK_SERVER_SSH_DIR"),
            }
            std::fs::remove_dir_all(&self.1).ok();
        }
    }

    #[test]
    fn the_keypair_is_made_once_and_its_public_key_reads_back() {
        let dir = std::env::temp_dir().join(format!("whelk-ssh-test-{}", std::process::id()));
        let _guard = DirGuard::set(&dir);

        let public = public_key().expect("ssh-keygen makes the key");
        assert!(
            public.starts_with("ssh-ed25519 "),
            "the public key is an ed25519 line: {public}"
        );

        let again = public_key().expect("a second read does not regenerate");
        assert_eq!(public, again, "the key is stable across calls");

        let command = git_ssh_command().expect("the ssh command names the key");
        assert!(command.contains("id_ed25519"));
        assert!(command.contains("StrictHostKeyChecking=accept-new"));
        assert!(command.contains("UserKnownHostsFile"));
    }
}
