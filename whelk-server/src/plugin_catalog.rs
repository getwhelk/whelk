use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};

use crate::lock::LockRecover;
use whelk_core::catalog::{CatalogListing, LicenseClass};
use whelk_core::plugin::decode_manifest;

fn searxng() -> Option<CatalogListing> {
    let manifest = decode_manifest(include_str!("../../plugins/searxng.json"))?;
    Some(CatalogListing {
        manifest,
        summary: "Private web search that runs on your server.".to_string(),
        description: "SearXNG is a metasearch engine. It runs as a container plugin on your \
             server and answers web search without a third-party search account. The server \
             reaches only the search backends the plugin declares."
            .to_string(),
        category: "search".to_string(),
        publisher: "Whelk".to_string(),
        homepage: Some("https://github.com/searxng/searxng".to_string()),
        license: LicenseClass::Apache,
    })
}

pub fn catalog() -> Vec<CatalogListing> {
    [searxng()].into_iter().flatten().collect()
}

pub fn listing(id: &str) -> Option<CatalogListing> {
    catalog().into_iter().find(|entry| entry.id() == id)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstalledCatalogPlugin {
    pub id: String,
    #[serde(default = "enabled_default")]
    pub enabled: bool,
}

fn enabled_default() -> bool {
    true
}

#[derive(Clone, Default)]
pub struct CatalogStore {
    path: Option<PathBuf>,
    lock: Arc<Mutex<()>>,
}

impl CatalogStore {
    pub fn at(path: impl Into<PathBuf>) -> CatalogStore {
        CatalogStore {
            path: Some(path.into()),
            lock: Arc::default(),
        }
    }

    pub fn from_env() -> CatalogStore {
        if let Some(path) = std::env::var("WHELK_PLUGIN_INSTALLS")
            .ok()
            .filter(|value| !value.trim().is_empty())
        {
            return CatalogStore::at(path);
        }
        let home = std::env::var("HOME")
            .ok()
            .filter(|home| !home.trim().is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        CatalogStore::at(home.join(".whelk").join("plugin-installs.json"))
    }

    pub fn installed(&self) -> Vec<InstalledCatalogPlugin> {
        self.load().unwrap_or_default()
    }

    pub fn is_installed(&self, id: &str) -> bool {
        self.installed().iter().any(|entry| entry.id == id)
    }

    pub fn is_enabled(&self, id: &str) -> bool {
        self.installed()
            .iter()
            .any(|entry| entry.id == id && entry.enabled)
    }

    pub fn install(&self, id: &str) -> Result<(), String> {
        let _guard = self.lock.lock_recover();
        let mut list = self.load()?;
        list.retain(|entry| entry.id != id);
        list.push(InstalledCatalogPlugin {
            id: id.to_string(),
            enabled: true,
        });
        list.sort_by(|a, b| a.id.cmp(&b.id));
        self.write(&list)
    }

    pub fn uninstall(&self, id: &str) -> Result<(), String> {
        let _guard = self.lock.lock_recover();
        let mut list = self.load()?;
        let before = list.len();
        list.retain(|entry| entry.id != id);
        if list.len() == before {
            return Ok(());
        }
        self.write(&list)
    }

    fn write(&self, list: &[InstalledCatalogPlugin]) -> Result<(), String> {
        let Some(path) = &self.path else {
            return Err("this server keeps no plugin installs.".to_string());
        };
        let body = serde_json::to_string_pretty(list).map_err(|e| e.to_string())?;
        let write = || -> std::io::Result<()> {
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            let next = path.with_extension("json.next");
            std::fs::write(&next, body)?;
            std::fs::rename(&next, path)
        };
        write().map_err(|e| {
            format!(
                "could not save the plugin install to {}: {e}. Check that this server's user can \
                 write there.",
                path.display()
            )
        })
    }

    fn load(&self) -> Result<Vec<InstalledCatalogPlugin>, String> {
        let Some(path) = &self.path else {
            return Ok(Vec::new());
        };
        match std::fs::read_to_string(path) {
            Ok(text) => serde_json::from_str(&text).map_err(|e| {
                format!(
                    "the plugin installs in {} do not read: {e}. Remove the file, then install \
                     each plugin again.",
                    path.display()
                )
            }),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(e) => Err(format!(
                "the plugin installs in {} could not be read: {e}.",
                path.display()
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use whelk_core::plugin::validate_manifest;

    #[test]
    fn the_catalog_lists_searxng() {
        let listing = listing("searxng").expect("searxng is in the catalog");
        assert_eq!(listing.manifest.name, "SearXNG");
        assert_eq!(listing.category, "search");
        assert_eq!(listing.license, LicenseClass::Apache);
    }

    #[test]
    fn every_listed_manifest_validates() {
        for entry in catalog() {
            validate_manifest(&entry.manifest)
                .unwrap_or_else(|refusal| panic!("{} is invalid: {refusal:?}", entry.id()));
        }
    }

    #[test]
    fn an_unknown_id_has_no_listing() {
        assert!(listing("not-a-plugin").is_none());
    }

    fn temp_store(name: &str) -> CatalogStore {
        let dir = std::env::temp_dir().join(format!(
            "whelk-plugin-installs-{name}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        CatalogStore::at(dir.join("plugin-installs.json"))
    }

    #[test]
    fn install_records_the_plugin_enabled() {
        let store = temp_store("records");
        assert!(!store.is_installed("searxng"));
        store.install("searxng").expect("install");
        assert!(store.is_installed("searxng"));
        assert!(store.is_enabled("searxng"));
    }

    #[test]
    fn uninstall_removes_the_plugin() {
        let store = temp_store("removes");
        store.install("searxng").expect("install");
        store.uninstall("searxng").expect("uninstall");
        assert!(!store.is_installed("searxng"));
    }

    #[test]
    fn install_is_idempotent() {
        let store = temp_store("idempotent");
        store.install("searxng").expect("install");
        store.install("searxng").expect("install again");
        assert_eq!(store.installed().len(), 1);
    }
}
