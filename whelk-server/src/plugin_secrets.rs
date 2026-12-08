use whelk_core::plugin::{Placement, PluginManifest};

use crate::oauth::store::{StoreError, TokenStore};

const SERVICE: &str = "whelk-plugin";
const INDEX_ACCOUNT: &str = "index";

#[derive(Clone)]
pub struct PluginSecretStore {
    tokens: TokenStore,
}

impl PluginSecretStore {
    pub fn new() -> Self {
        PluginSecretStore {
            tokens: TokenStore::with_service(SERVICE),
        }
    }

    #[cfg(all(test, target_os = "macos"))]
    fn in_keychain(keychain: &std::path::Path) -> Self {
        PluginSecretStore {
            tokens: TokenStore::in_keychain_for_test(SERVICE, keychain),
        }
    }

    pub fn set(&self, plugin_id: &str, env: &str, value: &str) -> Result<(), StoreError> {
        self.tokens.set_secret(&account(plugin_id, env), value)?;
        self.index_add(plugin_id, env)
    }

    pub fn get(&self, plugin_id: &str, env: &str) -> Result<Option<String>, StoreError> {
        self.tokens.get_secret(&account(plugin_id, env))
    }

    pub fn remove(&self, plugin_id: &str, env: &str) -> Result<(), StoreError> {
        self.tokens.delete_secret(&account(plugin_id, env))?;
        self.index_remove(plugin_id, env)
    }

    pub fn list(&self) -> Result<Vec<(String, String)>, StoreError> {
        match self.tokens.get_secret(INDEX_ACCOUNT)? {
            Some(raw) => serde_json::from_str(&raw).map_err(|e| StoreError(e.to_string())),
            None => Ok(Vec::new()),
        }
    }

    fn index_add(&self, plugin_id: &str, env: &str) -> Result<(), StoreError> {
        let mut pairs = self.list()?;
        let pair = (plugin_id.to_string(), env.to_string());
        if !pairs.contains(&pair) {
            pairs.push(pair);
            pairs.sort();
            self.write_index(&pairs)?;
        }
        Ok(())
    }

    fn index_remove(&self, plugin_id: &str, env: &str) -> Result<(), StoreError> {
        let mut pairs = self.list()?;
        let before = pairs.len();
        pairs.retain(|(id, name)| !(id == plugin_id && name == env));
        if pairs.len() != before {
            self.write_index(&pairs)?;
        }
        Ok(())
    }

    fn write_index(&self, pairs: &[(String, String)]) -> Result<(), StoreError> {
        let raw = serde_json::to_string(pairs).map_err(|e| StoreError(e.to_string()))?;
        self.tokens.set_secret(INDEX_ACCOUNT, &raw)
    }
}

impl Default for PluginSecretStore {
    fn default() -> Self {
        Self::new()
    }
}

fn account(plugin_id: &str, env: &str) -> String {
    format!("secret:{plugin_id}:{env}")
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct ResolvedAuth {
    pub env: Vec<(String, String)>,
    pub bearer: Option<String>,
    pub withhold: Vec<String>,
}

pub fn resolve_auth<L>(manifest: &PluginManifest, lookup: L) -> Result<ResolvedAuth, String>
where
    L: Fn(&str, &str) -> Result<Option<String>, String>,
{
    let mut resolved = ResolvedAuth::default();
    let is_remote = matches!(manifest.placement, Placement::Remote);
    for requirement in &manifest.auth {
        let value = lookup(&manifest.id, &requirement.env)?.ok_or_else(|| {
            format!(
                "plugin `{}` needs a secret for `{}`, which is not set. Set it with `whelk server \
                 plugin secret set {} {}`.",
                manifest.id, requirement.env, manifest.id, requirement.env
            )
        })?;
        resolved.withhold.push(value.clone());
        if is_remote && resolved.bearer.is_none() {
            resolved.bearer = Some(value);
        } else {
            resolved.env.push((requirement.env.clone(), value));
        }
    }
    Ok(resolved)
}

#[cfg(test)]
mod tests {
    use super::*;
    use whelk_core::connector_egress::ConnectorEgress;
    use whelk_core::plugin::{AuthRequirement, Lifecycle, Transport};

    fn manifest(placement: Placement, auth: Vec<AuthRequirement>) -> PluginManifest {
        PluginManifest {
            version: whelk_core::plugin::CURRENT_VERSION,
            id: "acme.notes".into(),
            name: "Acme Notes".into(),
            author: None,
            origin: None,
            icon: None,
            transport: Transport::Remote {
                url: "https://mcp.acme.example".into(),
            },
            tools: vec![],
            auth,
            placement,
            egress: ConnectorEgress::NoHost,
            lifecycle: Lifecycle::PerSession,
            runtime: None,
            boundary: None,
            fingerprint: None,
            signed_by: None,
            signature: None,
        }
    }

    fn req(env: &str) -> AuthRequirement {
        AuthRequirement {
            env: env.into(),
            description: String::new(),
        }
    }

    #[test]
    fn a_remote_plugin_uses_its_secret_as_the_bearer_and_withholds_it() {
        let m = manifest(Placement::Remote, vec![req("ACME_TOKEN")]);
        let resolved = resolve_auth(&m, |_, _| Ok(Some("s3cret".into()))).expect("resolve");
        assert_eq!(resolved.bearer.as_deref(), Some("s3cret"));
        assert!(resolved.env.is_empty());
        assert_eq!(resolved.withhold, vec!["s3cret".to_string()]);
    }

    #[test]
    fn a_sandboxed_or_container_plugin_injects_its_secret_as_an_env_value() {
        let m = manifest(
            Placement::Sandboxed {
                mode: whelk_core::plugin::SandboxMode::BroughtInWhelkSandbox,
            },
            vec![req("ACME_TOKEN")],
        );
        let resolved = resolve_auth(&m, |_, _| Ok(Some("s3cret".into()))).expect("resolve");
        assert!(resolved.bearer.is_none());
        assert_eq!(
            resolved.env,
            vec![("ACME_TOKEN".to_string(), "s3cret".to_string())]
        );
        assert_eq!(resolved.withhold, vec!["s3cret".to_string()]);
    }

    #[test]
    fn a_missing_secret_names_the_set_command_and_refuses() {
        let m = manifest(Placement::Remote, vec![req("ACME_TOKEN")]);
        let why = resolve_auth(&m, |_, _| Ok(None)).expect_err("missing secret refuses");
        assert!(
            why.contains("whelk server plugin secret set acme.notes ACME_TOKEN"),
            "{why}"
        );
    }

    #[test]
    fn a_plugin_with_no_declared_auth_resolves_to_nothing() {
        let m = manifest(Placement::Remote, vec![]);
        assert_eq!(
            resolve_auth(&m, |_, _| Ok(None)).expect("resolve"),
            ResolvedAuth::default()
        );
    }

    #[test]
    fn a_plugin_with_several_secrets_injects_each_env_and_withholds_each_value() {
        let m = manifest(
            Placement::Sandboxed {
                mode: whelk_core::plugin::SandboxMode::BroughtInWhelkSandbox,
            },
            vec![req("ACME_TOKEN"), req("ACME_WEBHOOK")],
        );
        let resolved = resolve_auth(&m, |_, env| {
            Ok(Some(match env {
                "ACME_TOKEN" => "tok".to_string(),
                "ACME_WEBHOOK" => "hook".to_string(),
                _ => return Ok(None),
            }))
        })
        .expect("resolve");
        assert!(resolved.bearer.is_none());
        assert_eq!(
            resolved.env,
            vec![
                ("ACME_TOKEN".to_string(), "tok".to_string()),
                ("ACME_WEBHOOK".to_string(), "hook".to_string()),
            ]
        );
        assert_eq!(
            resolved.withhold,
            vec!["tok".to_string(), "hook".to_string()],
            "every secret value is withheld from the log and the model"
        );
    }

    #[test]
    fn a_remote_plugin_with_several_secrets_uses_the_first_as_the_bearer_and_injects_the_rest() {
        let m = manifest(
            Placement::Remote,
            vec![req("ACME_TOKEN"), req("ACME_REGION")],
        );
        let resolved = resolve_auth(&m, |_, env| {
            Ok(Some(match env {
                "ACME_TOKEN" => "tok".to_string(),
                "ACME_REGION" => "eu".to_string(),
                _ => return Ok(None),
            }))
        })
        .expect("resolve");
        assert_eq!(resolved.bearer.as_deref(), Some("tok"));
        assert_eq!(
            resolved.env,
            vec![("ACME_REGION".to_string(), "eu".to_string())]
        );
        assert_eq!(resolved.withhold, vec!["tok".to_string(), "eu".to_string()]);
    }

    #[cfg(target_os = "macos")]
    struct ScratchKeychain(std::path::PathBuf);

    #[cfg(target_os = "macos")]
    impl ScratchKeychain {
        fn new() -> Self {
            use std::process::Command;
            let path = std::env::temp_dir().join(format!(
                "whelk-plugin-secret-{}-{}.keychain-db",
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
    #[test]
    fn set_get_remove_a_plugin_secret_and_list_names_no_value() {
        let keychain = ScratchKeychain::new();
        let store = PluginSecretStore::in_keychain(&keychain.0);
        store
            .set("acme.notes", "ACME_TOKEN", "s3cret")
            .expect("set");
        assert_eq!(
            store.get("acme.notes", "ACME_TOKEN").expect("get"),
            Some("s3cret".to_string())
        );
        assert_eq!(
            store.list().expect("list"),
            vec![("acme.notes".to_string(), "ACME_TOKEN".to_string())]
        );
        store.remove("acme.notes", "ACME_TOKEN").expect("remove");
        assert_eq!(store.get("acme.notes", "ACME_TOKEN").expect("get"), None);
        assert!(store.list().expect("list").is_empty());
    }
}
