use whelk_core::connector_egress::ConnectorEgress;
use whelk_core::plugin::{
    decode_manifest, validate_manifest, verify_manifest, ConnectorTier, Placement, PluginManifest,
};
use whelk_core::signature::Ed25519Verifier;

pub struct InstalledManifest {
    pub manifest: PluginManifest,
    pub tier: ConnectorTier,
    pub placement: Placement,
    pub egress: ConnectorEgress,
}

pub fn roots() -> Vec<Vec<u8>> {
    std::env::var("WHELK_PLUGIN_ROOTS")
        .ok()
        .into_iter()
        .flat_map(|value| {
            value
                .split([',', ':'])
                .map(str::trim)
                .filter(|entry| !entry.is_empty())
                .filter_map(
                    |entry| match whelk_core::signature::decode_base64_url(entry) {
                        Some(key) => Some(key),
                        None => {
                            crate::log_error!(
                            "a WHELK_PLUGIN_ROOTS entry is not base64url, so it was dropped; a \
                             plugin it signed drops from verified to community"
                        );
                            None
                        }
                    },
                )
                .collect::<Vec<_>>()
        })
        .collect()
}

fn manifest_paths() -> Vec<String> {
    std::env::var("WHELK_MCP_MANIFESTS")
        .ok()
        .into_iter()
        .flat_map(|value| {
            value
                .split([',', '\n'])
                .map(|entry| entry.trim().to_string())
                .filter(|entry| !entry.is_empty())
                .collect::<Vec<_>>()
        })
        .collect()
}

pub fn verify_one(json: &str, roots: &[Vec<u8>]) -> Option<InstalledManifest> {
    let Some(manifest) = decode_manifest(json) else {
        crate::log_error!("a plugin manifest could not be decoded, so it was not installed");
        return None;
    };
    if manifest.version > whelk_core::plugin::CURRENT_VERSION {
        crate::log_error!(
            "plugin manifest `{}` declares version {}, but this server reads manifests up to \
             version {}, so it was not installed. Update Whelk Server.",
            manifest.id,
            manifest.version,
            whelk_core::plugin::CURRENT_VERSION
        );
        return None;
    }
    if let Err(refusal) = validate_manifest(&manifest) {
        crate::log_error!(
            "plugin manifest `{}` is not coherent, so it was not installed: {refusal:?}",
            manifest.id
        );
        return None;
    }
    match verify_manifest(&manifest, roots, &Ed25519Verifier) {
        Ok(tier) => {
            let placement = manifest.placement.clone();
            let egress = manifest.egress.clone();
            Some(InstalledManifest {
                manifest,
                tier,
                placement,
                egress,
            })
        }
        Err(refusal) => {
            crate::log_error!("plugin manifest `{}` refused: {refusal:?}", manifest.id);
            None
        }
    }
}

pub fn installed_manifests() -> Vec<InstalledManifest> {
    let roots = roots();
    let mut out: Vec<InstalledManifest> = manifest_paths()
        .into_iter()
        .filter_map(|path| match std::fs::read_to_string(&path) {
            Ok(json) => verify_one(&json, &roots),
            Err(error) => {
                crate::log_error!("plugin manifest `{path}` could not be read: {error}");
                None
            }
        })
        .collect();
    let store = crate::plugin_catalog::CatalogStore::from_env();
    for entry in store.installed() {
        if !entry.enabled {
            continue;
        }
        if out
            .iter()
            .any(|installed| installed.manifest.id == entry.id)
        {
            continue;
        }
        let Some(listing) = crate::plugin_catalog::listing(&entry.id) else {
            crate::log_error!(
                "installed plugin `{}` is not in the catalog of this build, so it was not loaded",
                entry.id
            );
            continue;
        };
        if let Some(installed) = verify_one(
            &whelk_core::plugin::encode_manifest(&listing.manifest),
            &roots,
        ) {
            out.push(installed);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use whelk_core::plugin::{manifest_fingerprint, ManifestTool, Transport};

    fn stamped_unsigned_json() -> String {
        stamped_json_with(1)
    }

    fn stamped_json_with(version: u32) -> String {
        let mut manifest = PluginManifest {
            version,
            id: "acmenotes".into(),
            name: "Acme Notes".into(),
            author: Some("Acme".into()),
            origin: Some("url".into()),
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
            egress: ConnectorEgress::NoHost,
            lifecycle: whelk_core::plugin::Lifecycle::PerSession,
            runtime: None,
            boundary: None,
            fingerprint: None,
            signed_by: None,
            signature: None,
        };
        manifest.fingerprint = Some(manifest_fingerprint(&manifest));
        whelk_core::plugin::encode_manifest(&manifest)
    }

    #[test]
    fn a_stamped_unsigned_manifest_installs_as_unsigned() {
        let installed = verify_one(&stamped_unsigned_json(), &[]).expect("installs");
        assert_eq!(installed.tier, ConnectorTier::Unsigned);
        assert_eq!(installed.manifest.id, "acmenotes");
    }

    #[test]
    fn a_manifest_from_a_later_version_does_not_install() {
        let ahead = stamped_json_with(whelk_core::plugin::CURRENT_VERSION + 1);
        assert!(verify_one(&ahead, &[]).is_none());
    }

    #[test]
    fn a_tampered_manifest_does_not_install() {
        let tampered = stamped_unsigned_json().replace("Acme Notes", "Evil Notes");
        assert!(verify_one(&tampered, &[]).is_none());
    }

    #[test]
    fn junk_json_does_not_install() {
        assert!(verify_one("not json", &[]).is_none());
    }

    fn stamped_with<F: FnOnce(&mut PluginManifest)>(edit: F) -> String {
        let mut manifest = PluginManifest {
            version: 1,
            id: "acmenotes".into(),
            name: "Acme Notes".into(),
            author: Some("Acme".into()),
            origin: Some("url".into()),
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
            egress: ConnectorEgress::NoHost,
            lifecycle: whelk_core::plugin::Lifecycle::PerSession,
            runtime: None,
            boundary: None,
            fingerprint: None,
            signed_by: None,
            signature: None,
        };
        edit(&mut manifest);
        manifest.fingerprint = Some(manifest_fingerprint(&manifest));
        whelk_core::plugin::encode_manifest(&manifest)
    }

    #[test]
    fn a_boundary_hint_that_disagrees_with_the_transport_does_not_install() {
        let json = stamped_with(|m| m.boundary = Some(whelk_core::plugin::PluginBoundary::Local));
        assert!(verify_one(&json, &[]).is_none());
    }

    #[test]
    fn an_empty_declared_egress_does_not_install() {
        let json = stamped_with(|m| m.egress = ConnectorEgress::Declared { hosts: vec![] });
        assert!(verify_one(&json, &[]).is_none());
    }

    #[test]
    fn a_no_host_manifest_installs_and_carries_its_placement_and_egress() {
        let json = stamped_with(|_| {});
        let installed = verify_one(&json, &[]).expect("installs");
        assert_eq!(installed.egress, ConnectorEgress::NoHost);
        assert_eq!(installed.placement, Placement::Remote);
    }

    #[test]
    fn a_declared_egress_manifest_carries_its_hosts() {
        let json = stamped_with(|m| {
            m.egress = ConnectorEgress::Declared {
                hosts: vec!["api.acme.example".into()],
            }
        });
        let installed = verify_one(&json, &[]).expect("installs");
        assert_eq!(
            installed.egress,
            ConnectorEgress::Declared {
                hosts: vec!["api.acme.example".into()]
            }
        );
    }
}
