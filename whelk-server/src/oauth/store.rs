#[cfg(target_os = "linux")]
use std::io::Write;
use std::process::Command;
#[cfg(target_os = "linux")]
use std::process::Stdio;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredToken {
    pub access_token: String,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub refresh_token: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub expires_at: Option<i64>,
}

#[derive(Clone)]
pub struct TokenStore {
    service: String,
    #[cfg(target_os = "macos")]
    keychain: Option<String>,
}

impl TokenStore {
    pub fn new() -> Self {
        TokenStore {
            service: "whelk-connector".to_string(),
            #[cfg(target_os = "macos")]
            keychain: None,
        }
    }

    pub fn with_service(service: impl Into<String>) -> Self {
        TokenStore {
            service: service.into(),
            #[cfg(target_os = "macos")]
            keychain: None,
        }
    }

    #[cfg(all(test, target_os = "macos"))]
    fn in_keychain(service: impl Into<String>, keychain: &std::path::Path) -> Self {
        TokenStore {
            service: service.into(),
            keychain: Some(keychain.display().to_string()),
        }
    }

    #[cfg(target_os = "macos")]
    fn keychain_args(&self) -> Vec<&str> {
        self.keychain.iter().map(String::as_str).collect()
    }

    pub fn set(&self, connector_id: &str, token: &StoredToken) -> Result<(), StoreError> {
        let secret = serde_json::to_string(token).map_err(|e| StoreError(e.to_string()))?;
        self.backend_set(connector_id, &secret)
    }

    pub fn get(&self, connector_id: &str) -> Result<Option<StoredToken>, StoreError> {
        match self.backend_get(connector_id)? {
            Some(secret) => {
                let token = serde_json::from_str(&secret).map_err(|e| StoreError(e.to_string()))?;
                Ok(Some(token))
            }
            None => Ok(None),
        }
    }

    pub fn delete(&self, connector_id: &str) -> Result<(), StoreError> {
        self.backend_delete(connector_id)
    }

    pub fn set_secret(&self, account: &str, secret: &str) -> Result<(), StoreError> {
        self.backend_set(account, secret)
    }

    pub fn get_secret(&self, account: &str) -> Result<Option<String>, StoreError> {
        self.backend_get(account)
    }

    pub fn delete_secret(&self, account: &str) -> Result<(), StoreError> {
        self.backend_delete(account)
    }

    #[cfg(all(test, target_os = "macos"))]
    pub fn in_keychain_for_test(service: impl Into<String>, keychain: &std::path::Path) -> Self {
        Self::in_keychain(service, keychain)
    }

    #[cfg(target_os = "macos")]
    fn backend_set(&self, account: &str, secret: &str) -> Result<(), StoreError> {
        use std::io::Write;
        use std::process::Stdio;
        // The secret reaches `security` on stdin, in its scripting mode, never
        // on argv where any process on this machine can read it mid-call —
        // the invariant server.env.example states. Hex-encoded, so the one line
        // has nothing to quote; `backend_get` decodes it.
        let encoded = hex_encode(secret.as_bytes());
        let mut child = Command::new("/usr/bin/security")
            .args(["-q", "-i"])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| StoreError(format!("run security: {e}")))?;
        child
            .stdin
            .take()
            .ok_or_else(|| StoreError("security stdin unavailable".to_string()))?
            .write_all(
                format!(
                    "add-generic-password -a {account} -s {} -w {encoded} -U{}\n",
                    self.service,
                    self.keychain
                        .as_deref()
                        .map(|keychain| format!(" {keychain}"))
                        .unwrap_or_default()
                )
                .as_bytes(),
            )
            .map_err(|e| StoreError(format!("write security stdin: {e}")))?;
        let status = child
            .wait()
            .map_err(|e| StoreError(format!("security did not finish: {e}")))?;
        if !status.success() {
            return Err(StoreError(format!("security add failed ({status})")));
        }
        // Scripting mode does not carry the command's own exit status, so the
        // write is proven by reading it back.
        match self.backend_get(account)? {
            Some(stored) if stored == secret => Ok(()),
            _ => Err(StoreError(
                "security add failed: the value did not read back".to_string(),
            )),
        }
    }

    #[cfg(target_os = "macos")]
    fn backend_get(&self, account: &str) -> Result<Option<String>, StoreError> {
        let output = Command::new("/usr/bin/security")
            .args([
                "find-generic-password",
                "-a",
                account,
                "-s",
                &self.service,
                "-w",
            ])
            .args(self.keychain_args())
            .output()
            .map_err(|e| StoreError(format!("run security: {e}")))?;
        if output.status.success() {
            let raw = String::from_utf8_lossy(&output.stdout)
                .trim_end()
                .to_string();
            // A value written before the hex encoding is stored as it was;
            // no stored JSON is all hex, so the two cannot be confused.
            Ok(Some(hex_decode(&raw).unwrap_or(raw)))
        } else {
            Ok(None)
        }
    }

    #[cfg(target_os = "macos")]
    fn backend_delete(&self, account: &str) -> Result<(), StoreError> {
        let _ = Command::new("/usr/bin/security")
            .args([
                "delete-generic-password",
                "-a",
                account,
                "-s",
                &self.service,
            ])
            .args(self.keychain_args())
            .output()
            .map_err(|e| StoreError(format!("run security: {e}")))?;
        Ok(())
    }

    #[cfg(target_os = "linux")]
    fn backend_set(&self, account: &str, secret: &str) -> Result<(), StoreError> {
        let mut child = Command::new("secret-tool")
            .args([
                "store",
                "--label",
                "Whelk connector token",
                "service",
                &self.service,
                "account",
                account,
            ])
            .stdin(Stdio::piped())
            .spawn()
            .map_err(|e| StoreError(format!("run secret-tool: {e}")))?;
        child
            .stdin
            .take()
            .ok_or_else(|| StoreError("secret-tool stdin".into()))?
            .write_all(secret.as_bytes())
            .map_err(|e| StoreError(format!("write secret-tool stdin: {e}")))?;
        let status = child
            .wait()
            .map_err(|e| StoreError(format!("secret-tool store: {e}")))?;
        if status.success() {
            Ok(())
        } else {
            Err(StoreError(format!("secret-tool store failed ({status})")))
        }
    }

    #[cfg(target_os = "linux")]
    fn backend_get(&self, account: &str) -> Result<Option<String>, StoreError> {
        let output = match Command::new("secret-tool")
            .args(["lookup", "service", &self.service, "account", account])
            .output()
        {
            Ok(o) => o,
            Err(_) => return Ok(None),
        };
        if output.status.success() {
            Ok(Some(
                String::from_utf8_lossy(&output.stdout)
                    .trim_end()
                    .to_string(),
            ))
        } else {
            Ok(None)
        }
    }

    #[cfg(target_os = "linux")]
    fn backend_delete(&self, account: &str) -> Result<(), StoreError> {
        let _ = Command::new("secret-tool")
            .args(["clear", "service", &self.service, "account", account])
            .output();
        Ok(())
    }

    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    fn backend_set(&self, _account: &str, _secret: &str) -> Result<(), StoreError> {
        Err(StoreError("no keychain backend on this platform".into()))
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    fn backend_get(&self, _account: &str) -> Result<Option<String>, StoreError> {
        Ok(None)
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    fn backend_delete(&self, _account: &str) -> Result<(), StoreError> {
        Ok(())
    }
}

impl Default for TokenStore {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug)]
pub struct StoreError(pub String);

impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "keychain: {}", self.0)
    }
}

impl std::error::Error for StoreError {}

#[cfg(target_os = "macos")]
fn hex_encode(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(target_os = "macos")]
fn hex_decode(text: &str) -> Option<String> {
    if text.is_empty()
        || !text.len().is_multiple_of(2)
        || !text.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return None;
    }
    let bytes = (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).ok())
        .collect::<Option<Vec<u8>>>()?;
    String::from_utf8(bytes).ok()
}

#[cfg(test)]
mod tests {
    #[cfg(target_os = "macos")]
    use super::*;

    #[cfg(target_os = "macos")]
    struct ScratchKeychain(std::path::PathBuf);

    #[cfg(target_os = "macos")]
    impl ScratchKeychain {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!(
                "whelk-test-{}-{:?}.keychain-db",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            assert!(!path.display().to_string().contains(' '), "{path:?}");
            for args in [
                ["create-keychain", "-p", "x"],
                ["unlock-keychain", "-p", "x"],
            ] {
                let status = Command::new("/usr/bin/security")
                    .args(args)
                    .arg(&path)
                    .status()
                    .unwrap();
                assert!(status.success(), "security {args:?}");
            }
            ScratchKeychain(path)
        }
    }

    #[cfg(target_os = "macos")]
    impl Drop for ScratchKeychain {
        fn drop(&mut self) {
            let _ = Command::new("/usr/bin/security")
                .arg("delete-keychain")
                .arg(&self.0)
                .output();
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn set_get_delete_roundtrip() {
        let keychain = ScratchKeychain::new();
        let store = TokenStore::in_keychain("whelk-test", &keychain.0);
        let id = "acme_test_connector";
        let token = StoredToken {
            access_token: "at-123".into(),
            refresh_token: Some("rt-456".into()),
            expires_at: Some(1_800_000_000),
        };
        store.set(id, &token).expect("set");
        assert_eq!(store.get(id).expect("get"), Some(token));

        store.delete(id).expect("delete");
        assert_eq!(store.get(id).expect("get after delete"), None);
        store.delete(id).expect("delete again");
    }
}
