use serde::{Deserialize, Serialize};

use whelk_connectors::{ConnectorError, ConnectorTool};

use crate::oauth::store::{StoreError, TokenStore};

const SERVICE: &str = "whelk-credential";
const INDEX_ACCOUNT: &str = "index";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Credential {
    pub username: String,
    pub password: String,
}

#[derive(Clone)]
pub struct CredentialStore {
    tokens: TokenStore,
}

impl CredentialStore {
    pub fn new() -> Self {
        CredentialStore {
            tokens: TokenStore::with_service(SERVICE),
        }
    }

    #[cfg(all(test, target_os = "macos"))]
    fn in_keychain(keychain: &std::path::Path) -> Self {
        CredentialStore {
            tokens: TokenStore::in_keychain_for_test(SERVICE, keychain),
        }
    }

    pub fn grant(&self, site: &str, credential: &Credential) -> Result<(), StoreError> {
        let secret = serde_json::to_string(credential).map_err(|e| StoreError(e.to_string()))?;
        self.tokens.set_secret(&account(site), &secret)?;
        self.index_add(&site_of(site))
    }

    pub fn credential(&self, site: &str) -> Result<Option<Credential>, StoreError> {
        match self.tokens.get_secret(&account(site))? {
            Some(secret) => {
                let credential =
                    serde_json::from_str(&secret).map_err(|e| StoreError(e.to_string()))?;
                Ok(Some(credential))
            }
            None => Ok(None),
        }
    }

    pub fn revoke(&self, site: &str) -> Result<(), StoreError> {
        self.tokens.delete_secret(&account(site))?;
        self.index_remove(&site_of(site))
    }

    pub fn sites(&self) -> Result<Vec<String>, StoreError> {
        match self.tokens.get_secret(INDEX_ACCOUNT)? {
            Some(raw) => serde_json::from_str(&raw).map_err(|e| StoreError(e.to_string())),
            None => Ok(Vec::new()),
        }
    }

    fn index_add(&self, site: &str) -> Result<(), StoreError> {
        let mut sites = self.sites()?;
        if !sites.iter().any(|s| s == site) {
            sites.push(site.to_string());
            sites.sort();
            self.write_index(&sites)?;
        }
        Ok(())
    }

    fn index_remove(&self, site: &str) -> Result<(), StoreError> {
        let mut sites = self.sites()?;
        let before = sites.len();
        sites.retain(|s| s != site);
        if sites.len() != before {
            self.write_index(&sites)?;
        }
        Ok(())
    }

    fn write_index(&self, sites: &[String]) -> Result<(), StoreError> {
        let raw = serde_json::to_string(sites).map_err(|e| StoreError(e.to_string()))?;
        self.tokens.set_secret(INDEX_ACCOUNT, &raw)
    }
}

impl Default for CredentialStore {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BrowserKind {
    Chrome,
    Safari,
}

impl BrowserKind {
    pub fn from_id(id: &str) -> Option<Self> {
        match id {
            "chrome_devtools" => Some(BrowserKind::Chrome),
            "safari" => Some(BrowserKind::Safari),
            _ => None,
        }
    }
}

type Withhold = std::sync::Arc<dyn Fn(Vec<String>) + Send + Sync>;

fn withhold_from_model(values: Vec<String>) {
    crate::log::withhold(values);
}

pub struct VaultConnector {
    store: CredentialStore,
    browser: std::sync::Arc<dyn whelk_connectors::Connector>,
    kind: BrowserKind,
    withhold: Withhold,
}

impl VaultConnector {
    pub fn new(
        browser: std::sync::Arc<dyn whelk_connectors::Connector>,
        kind: BrowserKind,
    ) -> Self {
        VaultConnector {
            store: CredentialStore::new(),
            browser,
            kind,
            withhold: std::sync::Arc::new(withhold_from_model),
        }
    }

    #[cfg(all(test, target_os = "macos"))]
    fn with_parts(
        store: CredentialStore,
        browser: std::sync::Arc<dyn whelk_connectors::Connector>,
        kind: BrowserKind,
        withhold: Withhold,
    ) -> Self {
        VaultConnector {
            store,
            browser,
            kind,
            withhold,
        }
    }

    fn fill(&self, args: &serde_json::Value) -> Result<String, ConnectorError> {
        let site = args
            .get("site")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| ConnectorError::Failed("`site` is required.".to_string()))?;
        let password_uid = args
            .get("password_uid")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| ConnectorError::Failed("`password_uid` is required.".to_string()))?;
        let username_uid = args.get("username_uid").and_then(serde_json::Value::as_str);

        let credential = self
            .store
            .credential(site)
            .map_err(|e| ConnectorError::Failed(e.to_string()))?
            .ok_or_else(|| {
                ConnectorError::Failed(format!(
                    "No credential is granted for {site}. Grant one on the server with `whelk server credential grant {site}`, then try again.",
                    site = site_of(site)
                ))
            })?;

        // Keep the secret out of every log, transcript and model view before it
        // is typed: the browser's fill result can echo the field value back.
        (self.withhold)(vec![
            credential.password.clone(),
            credential.username.clone(),
        ]);

        let mut fields: Vec<(&str, &str)> = Vec::new();
        if let Some(uid) = username_uid {
            fields.push((uid, credential.username.as_str()));
        }
        fields.push((password_uid, credential.password.as_str()));

        match self.kind {
            BrowserKind::Chrome => {
                let page_id = args
                    .get("page_id")
                    .and_then(serde_json::Value::as_str)
                    .ok_or_else(|| {
                        ConnectorError::Failed(
                            "`page_id` is required for the Chrome DevTools driver.".to_string(),
                        )
                    })?;
                for (uid, value) in &fields {
                    self.browser.call(
                        "fill",
                        &serde_json::json!({ "pageId": page_id, "uid": uid, "value": value }),
                    )?;
                }
            }
            BrowserKind::Safari => {
                let interactions: Vec<serde_json::Value> = fields
                    .iter()
                    .map(|(uid, value)| {
                        serde_json::json!({
                            "type": "type",
                            "node": uid,
                            "value": value,
                            "replaceAll": true,
                            "purpose": "fill a saved credential field",
                        })
                    })
                    .collect();
                self.browser.call(
                    "page_interactions",
                    &serde_json::json!({ "interactions": interactions }),
                )?;
            }
        }
        Ok(format!(
            "Filled the saved credential for {site} into the page.",
            site = site_of(site)
        ))
    }
}

impl whelk_connectors::Connector for VaultConnector {
    fn id(&self) -> &str {
        "vault"
    }

    fn badged(&self) -> bool {
        true
    }

    fn egress(&self) -> whelk_connectors::egress_guard::HostPolicy {
        whelk_connectors::egress_guard::HostPolicy::NoHost
    }

    fn tools(&self) -> Vec<ConnectorTool> {
        vec![ConnectorTool {
            name: "fill".to_string(),
            description:
                "Fill a saved site credential into the open page over the browser driver. Take a page snapshot first, then pass the field uids; the server supplies the secret values from the keychain, so the password never enters this conversation."
                    .to_string(),
            parameters_schema: serde_json::json!({
                "type": "object",
                "properties": {
                    "site": { "type": "string", "description": "The site host, e.g. example.com." },
                    "password_uid": { "type": "string", "description": "The uid of the password field from the page snapshot." },
                    "username_uid": { "type": "string", "description": "The uid of the username field, when the form has one." },
                    "page_id": { "type": "string", "description": "The page id (Chrome DevTools driver only)." }
                },
                "required": ["site", "password_uid"]
            }),
            requires_permission: true,
            reaches_third_party: true,
            cost_micros: None,
        }]
    }

    fn call(&self, tool: &str, args: &serde_json::Value) -> Result<String, ConnectorError> {
        match tool {
            "fill" => self.fill(args),
            other => Err(ConnectorError::UnknownTool(format!("vault.{other}"))),
        }
    }
}

pub fn site_of(url: &str) -> String {
    let after_scheme = url.split("://").nth(1).unwrap_or(url);
    let host = after_scheme
        .split(['/', '?', '#'])
        .next()
        .unwrap_or(after_scheme);
    let host = host.rsplit('@').next().unwrap_or(host);
    let host = host.split(':').next().unwrap_or(host);
    host.trim().to_ascii_lowercase()
}

fn account(site: &str) -> String {
    format!("site:{}", site_of(site))
}

const USAGE: &str = "usage: whelk server credential <grant <site> --username <name> | revoke <site> | list>\n       grant reads the password from stdin, never the command line.";

fn flag<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .map(String::as_str)
}

pub fn credential_command(args: &[String]) -> i32 {
    let store = CredentialStore::new();
    match args.first().map(String::as_str) {
        Some("grant") => {
            let Some(site) = args.get(1).filter(|a| !a.starts_with("--")) else {
                eprintln!("{USAGE}");
                return 2;
            };
            let Some(username) = flag(args, "--username") else {
                eprintln!("grant needs --username.\n{USAGE}");
                return 2;
            };
            eprintln!(
                "Enter the password for {} on stdin, then press return:",
                site_of(site)
            );
            let mut password = String::new();
            if std::io::stdin().read_line(&mut password).is_err() {
                eprintln!("could not read the password from stdin. Nothing was granted.");
                return 1;
            }
            let password = password.trim_end_matches(['\n', '\r']).to_string();
            if password.is_empty() {
                eprintln!("the password was empty. Nothing was granted.");
                return 1;
            }
            match store.grant(
                site,
                &Credential {
                    username: username.to_string(),
                    password,
                },
            ) {
                Ok(()) => {
                    println!(
                        "Granted a credential for {} (username {username}).",
                        site_of(site)
                    );
                    0
                }
                Err(e) => {
                    eprintln!("could not grant the credential: {e}");
                    1
                }
            }
        }
        Some("revoke") => {
            let Some(site) = args.get(1) else {
                eprintln!("{USAGE}");
                return 2;
            };
            match store.revoke(site) {
                Ok(()) => {
                    println!("Revoked the credential for {}.", site_of(site));
                    0
                }
                Err(e) => {
                    eprintln!("could not revoke the credential: {e}");
                    1
                }
            }
        }
        Some("list") => match store.sites() {
            Ok(sites) if sites.is_empty() => {
                println!("No site credentials are granted.");
                0
            }
            Ok(sites) => {
                for site in sites {
                    let username = store
                        .credential(&site)
                        .ok()
                        .flatten()
                        .map(|c| c.username)
                        .unwrap_or_else(|| "?".to_string());
                    println!("{site}  {username}");
                }
                0
            }
            Err(e) => {
                eprintln!("could not list the credentials: {e}");
                1
            }
        },
        _ => {
            eprintln!("{USAGE}");
            2
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(target_os = "macos")]
    use crate::lock::LockRecover;

    #[test]
    fn a_site_is_the_lowercase_host_without_scheme_port_or_path() {
        assert_eq!(site_of("https://Example.com/login?x=1"), "example.com");
        assert_eq!(site_of("http://user@Host.example:8443/"), "host.example");
        assert_eq!(site_of("example.com"), "example.com");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn grant_read_revoke_a_site_credential() {
        use std::process::Command;
        let path = std::env::temp_dir().join(format!(
            "whelk-vault-{}-{}.keychain-db",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        for args in [
            ["create-keychain", "-p", "x"],
            ["unlock-keychain", "-p", "x"],
        ] {
            assert!(Command::new("/usr/bin/security")
                .args(args)
                .arg(&path)
                .status()
                .unwrap()
                .success());
        }
        let store = CredentialStore::in_keychain(&path);
        let credential = Credential {
            username: "ada".into(),
            password: "s3cr3t-pw".into(),
        };
        store
            .grant("https://example.com/login", &credential)
            .expect("grant");
        assert_eq!(
            store.credential("example.com").expect("read"),
            Some(credential),
            "the credential reads back by the site host, whatever the url shape"
        );
        store.revoke("example.com").expect("revoke");
        assert_eq!(store.credential("example.com").expect("read"), None);
        let _ = Command::new("/usr/bin/security")
            .arg("delete-keychain")
            .arg(&path)
            .output();
    }

    #[cfg(target_os = "macos")]
    struct ScratchKeychain(std::path::PathBuf);

    #[cfg(target_os = "macos")]
    impl ScratchKeychain {
        fn new() -> Self {
            use std::process::Command;
            let path = std::env::temp_dir().join(format!(
                "whelk-vault-fill-{}-{}.keychain-db",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            for args in [
                ["create-keychain", "-p", "x"],
                ["unlock-keychain", "-p", "x"],
            ] {
                assert!(Command::new("/usr/bin/security")
                    .args(args)
                    .arg(&path)
                    .status()
                    .unwrap()
                    .success());
            }
            ScratchKeychain(path)
        }
    }

    #[cfg(target_os = "macos")]
    impl Drop for ScratchKeychain {
        fn drop(&mut self) {
            let _ = std::process::Command::new("/usr/bin/security")
                .arg("delete-keychain")
                .arg(&self.0)
                .output();
        }
    }

    #[cfg(target_os = "macos")]
    #[derive(Default)]
    struct MockBrowser {
        calls: std::sync::Mutex<Vec<(String, serde_json::Value)>>,
    }

    #[cfg(target_os = "macos")]
    impl whelk_connectors::Connector for MockBrowser {
        fn id(&self) -> &str {
            "chrome_devtools"
        }
        fn badged(&self) -> bool {
            true
        }
        fn egress(&self) -> whelk_connectors::egress_guard::HostPolicy {
            whelk_connectors::egress_guard::HostPolicy::NoHost
        }
        fn tools(&self) -> Vec<ConnectorTool> {
            Vec::new()
        }
        fn call(&self, tool: &str, args: &serde_json::Value) -> Result<String, ConnectorError> {
            self.calls
                .lock_recover()
                .push((tool.to_string(), args.clone()));
            Ok("ok".to_string())
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn fill_supplies_the_vaulted_value_and_withholds_it_from_the_model() {
        let keychain = ScratchKeychain::new();
        let store = CredentialStore::in_keychain(&keychain.0);
        store
            .grant(
                "https://example.com/login",
                &Credential {
                    username: "ada".into(),
                    password: "hunter2-pw".into(),
                },
            )
            .expect("grant");

        let withheld: std::sync::Arc<std::sync::Mutex<Vec<String>>> = Default::default();
        let sink = std::sync::Arc::clone(&withheld);
        let browser = std::sync::Arc::new(MockBrowser::default());
        let vault = VaultConnector::with_parts(
            store,
            std::sync::Arc::clone(&browser) as std::sync::Arc<dyn whelk_connectors::Connector>,
            BrowserKind::Chrome,
            std::sync::Arc::new(move |values| sink.lock_recover().extend(values)),
        );

        let summary = vault
            .fill(&serde_json::json!({
                "site": "https://example.com/login",
                "username_uid": "u1",
                "password_uid": "p1",
                "page_id": "pg-1"
            }))
            .expect("fill");

        let calls = browser.calls.lock_recover().clone();
        assert_eq!(calls.len(), 2, "username then password are filled");
        assert_eq!(calls[0].0, "fill");
        assert_eq!(calls[0].1["uid"], "u1");
        assert_eq!(calls[0].1["value"], "ada");
        assert_eq!(calls[0].1["pageId"], "pg-1");
        assert_eq!(calls[1].1["uid"], "p1");
        assert_eq!(
            calls[1].1["value"], "hunter2-pw",
            "the server supplies the secret, not the model"
        );

        assert!(
            withheld.lock_recover().contains(&"hunter2-pw".to_string()),
            "the password is withheld from the log and the model view"
        );
        assert!(
            !summary.contains("hunter2-pw"),
            "the reply never echoes the secret: {summary}"
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn fill_without_a_grant_names_the_grant_command_and_drives_no_browser() {
        let keychain = ScratchKeychain::new();
        let store = CredentialStore::in_keychain(&keychain.0);
        let browser = std::sync::Arc::new(MockBrowser::default());
        let vault = VaultConnector::with_parts(
            store,
            std::sync::Arc::clone(&browser) as std::sync::Arc<dyn whelk_connectors::Connector>,
            BrowserKind::Chrome,
            std::sync::Arc::new(|_| {}),
        );
        let error = vault
            .fill(&serde_json::json!({ "site": "ungranted.example", "password_uid": "p1", "page_id": "pg" }))
            .expect_err("no grant");
        assert!(
            error.to_string().contains("whelk server credential grant"),
            "{error}"
        );
        assert!(
            browser.calls.lock_recover().is_empty(),
            "a missing grant fills nothing into the page"
        );
    }
}
