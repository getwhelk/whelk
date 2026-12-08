use crate::lock::LockRecover;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use whelk_connectors::ConnectorRegistry;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Access {
    Read,
    Write,
}

impl Access {
    pub fn parse(text: &str) -> Option<Access> {
        match text {
            "read" => Some(Access::Read),
            "write" => Some(Access::Write),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Access::Read => "read",
            Access::Write => "write",
        }
    }
}

pub fn offers_a_grant(connector_id: &str) -> bool {
    connector_id == "github" || crate::oauth::provider::is_known(connector_id)
}

#[derive(Clone, Default)]
pub struct GrantStore {
    path: Option<PathBuf>,
    lock: Arc<Mutex<()>>,
}

impl GrantStore {
    pub fn at(path: impl Into<PathBuf>) -> GrantStore {
        GrantStore {
            path: Some(path.into()),
            lock: Arc::default(),
        }
    }

    pub fn in_home() -> GrantStore {
        let home = std::env::var("HOME")
            .ok()
            .filter(|home| !home.trim().is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        GrantStore::at(home.join(".whelk").join("connector-grants.json"))
    }

    pub fn access(&self, connector_id: &str) -> Access {
        match self.load() {
            Ok(grants) => grants.get(connector_id).copied().unwrap_or(Access::Write),
            Err(_) => Access::Read,
        }
    }

    pub fn set(&self, connector_id: &str, access: Access) -> Result<(), String> {
        let Some(path) = &self.path else {
            return Err("this server keeps no connector grants.".to_string());
        };
        let _guard = self.lock.lock_recover();
        let mut grants = self.load()?;
        grants.insert(connector_id.to_string(), access);
        let body = serde_json::to_string_pretty(&grants).map_err(|e| e.to_string())?;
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
                "could not save the grant to {}: {e}. Check that this server's user can write there.",
                path.display()
            )
        })
    }

    pub fn restrict(&self, registry: &mut ConnectorRegistry) {
        match self.load() {
            Ok(grants) => grants
                .iter()
                .filter(|(_, access)| **access == Access::Read)
                .for_each(|(id, _)| registry.grant_read_only(id.clone())),
            Err(why) => {
                crate::log_error!(
                    "{why} Every connector that signs in is read only until it is fixed."
                );
                for entry in crate::connectors::catalog() {
                    if offers_a_grant(entry.id) {
                        registry.grant_read_only(entry.id);
                    }
                }
            }
        }
    }

    fn load(&self) -> Result<BTreeMap<String, Access>, String> {
        let Some(path) = &self.path else {
            return Ok(BTreeMap::new());
        };
        match std::fs::read_to_string(path) {
            Ok(text) => serde_json::from_str(&text).map_err(|e| {
                format!(
                    "the connector grants in {} do not read: {e}. Remove the file, then choose each grant again.",
                    path.display()
                )
            }),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(BTreeMap::new()),
            Err(e) => Err(format!(
                "the connector grants in {} could not be read: {e}.",
                path.display()
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store(name: &str) -> (GrantStore, PathBuf) {
        let dir = std::env::temp_dir().join(format!("whelk-grants-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        (GrantStore::at(dir.join("grants.json")), dir)
    }

    #[test]
    fn a_connector_with_no_grant_keeps_write_and_a_saved_grant_reads_back() {
        let (grants, dir) = store("round");
        assert_eq!(grants.access("github"), Access::Write);
        grants.set("github", Access::Read).unwrap();
        assert_eq!(grants.access("github"), Access::Read);
        assert_eq!(grants.access("notion"), Access::Write);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_grants_file_that_does_not_read_makes_every_sign_in_read_only() {
        let (grants, dir) = store("broken");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("grants.json"), "not json").unwrap();
        assert_eq!(grants.access("github"), Access::Read);
        let _ = std::fs::remove_dir_all(dir);
    }

    fn github_in_a_session(grants: GrantStore, dir: &std::path::Path) -> ConnectorRegistry {
        let store = crate::session::SessionStore::new().with_grants(grants);
        let (session, _rx) = store.create(
            dir.display().to_string(),
            "http://127.0.0.1:1".to_string(),
            None,
            "m".to_string(),
            None,
        );
        session.set_connector_enabled("github", true);
        session.connector_registry()
    }

    #[test]
    fn a_session_hides_and_refuses_the_writes_of_a_read_only_connector() {
        let (grants, dir) = store("session");
        std::fs::create_dir_all(&dir).unwrap();
        let write = github_in_a_session(grants.clone(), &dir);
        let writer = write
            .advertised_tools()
            .into_iter()
            .find(|tool| tool.requires_permission)
            .expect("github offers a write tool under a write grant");

        grants.set("github", Access::Read).unwrap();
        let read = github_in_a_session(grants, &dir);
        let offered = read.advertised_tools();
        assert!(!offered.is_empty());
        assert!(offered.iter().all(|tool| !tool.requires_permission));
        let refused = read
            .dispatch(&writer.name, &serde_json::json!({}), &dir)
            .unwrap_err();
        assert!(refused.to_string().contains("read-only grant"), "{refused}");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn only_a_connector_that_signs_in_offers_a_grant() {
        assert!(offers_a_grant("github"));
        assert!(offers_a_grant("notion"));
        assert!(offers_a_grant("google_drive"));
        assert!(!offers_a_grant("weather"));
        assert_eq!(Access::parse("read"), Some(Access::Read));
        assert_eq!(Access::parse("admin"), None);
    }
}
