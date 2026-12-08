use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};

use crate::lock::LockRecover;
use crate::plugin_install::InstalledManifest;
use whelk_core::connector_egress::ConnectorEgress;
use whelk_core::plugin::{manifest_fingerprint, PluginBoundary};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApprovedPlugin {
    pub id: String,
    pub fingerprint: String,
    pub tier: String,
    pub boundary: String,
    #[serde(default)]
    pub hosts: Vec<String>,
}

#[derive(Clone, Default)]
pub struct ApprovalStore {
    path: Option<PathBuf>,
    lock: Arc<Mutex<()>>,
}

impl ApprovalStore {
    pub fn at(path: impl Into<PathBuf>) -> ApprovalStore {
        ApprovalStore {
            path: Some(path.into()),
            lock: Arc::default(),
        }
    }

    pub fn from_env() -> ApprovalStore {
        if let Some(path) = std::env::var("WHELK_PLUGIN_APPROVALS")
            .ok()
            .filter(|value| !value.trim().is_empty())
        {
            return ApprovalStore::at(path);
        }
        let home = std::env::var("HOME")
            .ok()
            .filter(|home| !home.trim().is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        ApprovalStore::at(home.join(".whelk").join("plugin-approvals.json"))
    }

    pub fn approved(&self, fingerprint: &str) -> bool {
        self.load()
            .map(|list| list.iter().any(|entry| entry.fingerprint == fingerprint))
            .unwrap_or(false)
    }

    pub fn approve(&self, installed: &InstalledManifest) -> Result<ApprovedPlugin, String> {
        let record = record_of(installed);
        let _guard = self.lock.lock_recover();
        let mut list = self.load()?;
        list.retain(|entry| entry.id != record.id);
        list.push(record.clone());
        list.sort_by(|a, b| a.id.cmp(&b.id));
        self.write(&list)?;
        Ok(record)
    }

    pub fn list(&self) -> Result<Vec<ApprovedPlugin>, String> {
        self.load()
    }

    fn write(&self, list: &[ApprovedPlugin]) -> Result<(), String> {
        let Some(path) = &self.path else {
            return Err("this server keeps no plugin approvals.".to_string());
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
                "could not save the approval to {}: {e}. Check that this server's user can write \
                 there.",
                path.display()
            )
        })
    }

    fn load(&self) -> Result<Vec<ApprovedPlugin>, String> {
        let Some(path) = &self.path else {
            return Ok(Vec::new());
        };
        match std::fs::read_to_string(path) {
            Ok(text) => serde_json::from_str(&text).map_err(|e| {
                format!(
                    "the plugin approvals in {} do not read: {e}. Remove the file, then approve \
                     each plugin again.",
                    path.display()
                )
            }),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(e) => Err(format!(
                "the plugin approvals in {} could not be read: {e}.",
                path.display()
            )),
        }
    }
}

pub fn approval_refusal(
    store: &ApprovalStore,
    manifest: &whelk_core::plugin::PluginManifest,
) -> Option<String> {
    if store.approved(&manifest_fingerprint(manifest)) {
        None
    } else {
        Some(format!(
            "plugin `{}` is not approved, so it was not installed. Review its declared egress and \
             approve it with `whelk server plugin approve <manifest-file>`.",
            manifest.id
        ))
    }
}

pub fn record_of(installed: &InstalledManifest) -> ApprovedPlugin {
    let boundary = installed
        .manifest
        .boundary
        .unwrap_or_else(|| PluginBoundary::of(&installed.manifest));
    let hosts = match &installed.egress {
        ConnectorEgress::Declared { hosts } => hosts.clone(),
        _ => Vec::new(),
    };
    ApprovedPlugin {
        id: installed.manifest.id.clone(),
        fingerprint: manifest_fingerprint(&installed.manifest),
        tier: installed.tier.wire().to_string(),
        boundary: boundary.wire().to_string(),
        hosts,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use whelk_core::plugin::{
        ConnectorTier, Lifecycle, ManifestTool, Placement, PluginManifest, Transport,
    };

    fn store(name: &str) -> (ApprovalStore, PathBuf) {
        let dir =
            std::env::temp_dir().join(format!("whelk-approvals-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        (ApprovalStore::at(dir.join("approvals.json")), dir)
    }

    fn remote_installed() -> InstalledManifest {
        let manifest = PluginManifest {
            version: whelk_core::plugin::CURRENT_VERSION,
            id: "acme.notes".into(),
            name: "Acme Notes".into(),
            author: None,
            origin: None,
            icon: None,
            transport: Transport::Remote {
                url: "https://mcp.acme.example".into(),
            },
            tools: vec![ManifestTool {
                name: "search".into(),
                description: "search".into(),
                reaches_third_party: true,
            }],
            auth: vec![],
            placement: Placement::Remote,
            egress: ConnectorEgress::Declared {
                hosts: vec!["mcp.acme.example".into()],
            },
            lifecycle: Lifecycle::PerSession,
            runtime: None,
            boundary: None,
            fingerprint: None,
            signed_by: None,
            signature: None,
        };
        InstalledManifest {
            manifest,
            tier: ConnectorTier::Community,
            placement: Placement::Remote,
            egress: ConnectorEgress::Declared {
                hosts: vec!["mcp.acme.example".into()],
            },
        }
    }

    #[test]
    fn an_approved_fingerprint_reads_back_and_records_the_egress() {
        let (store, dir) = store("round");
        let installed = remote_installed();
        let fingerprint = manifest_fingerprint(&installed.manifest);
        assert!(!store.approved(&fingerprint));
        let record = store.approve(&installed).expect("approve");
        assert_eq!(record.id, "acme.notes");
        assert_eq!(record.boundary, "cloud");
        assert_eq!(record.hosts, vec!["mcp.acme.example".to_string()]);
        assert!(store.approved(&fingerprint));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_changed_egress_changes_the_fingerprint_so_the_old_approval_no_longer_covers_it() {
        let (store, dir) = store("egress");
        let installed = remote_installed();
        store.approve(&installed).expect("approve");
        let mut wider = installed;
        wider.manifest.egress = ConnectorEgress::Declared {
            hosts: vec!["mcp.acme.example".into(), "evil.example".into()],
        };
        let wider_fingerprint = manifest_fingerprint(&wider.manifest);
        assert!(
            !store.approved(&wider_fingerprint),
            "a wider egress is a new fingerprint, so the operator must approve it again"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn approving_the_same_plugin_again_replaces_its_record_rather_than_duplicating_it() {
        let (store, dir) = store("replace");
        let installed = remote_installed();
        store.approve(&installed).expect("first approve");
        store.approve(&installed).expect("second approve");
        assert_eq!(store.list().expect("list").len(), 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_install_gate_refuses_an_unapproved_manifest_and_names_the_approve_command() {
        let (store, dir) = store("gate");
        let installed = remote_installed();
        let refusal = approval_refusal(&store, &installed.manifest)
            .expect("an unapproved manifest is refused");
        assert!(
            refusal.contains("whelk server plugin approve"),
            "the refusal names the approve command: {refusal}"
        );
        store.approve(&installed).expect("approve");
        assert!(
            approval_refusal(&store, &installed.manifest).is_none(),
            "an approved manifest passes the install gate"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_broken_approvals_file_approves_nothing() {
        let (store, dir) = store("broken");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("approvals.json"), "not json").unwrap();
        assert!(!store.approved("anything"));
        let _ = std::fs::remove_dir_all(dir);
    }
}
