use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::plugin::{ConnectorTier, PluginBoundary, PluginManifest};

pub const CURRENT_VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LicenseClass {
    #[default]
    Apache,
    Bsl,
    Enterprise,
}

impl LicenseClass {
    pub fn wire(self) -> &'static str {
        match self {
            LicenseClass::Apache => "apache",
            LicenseClass::Bsl => "bsl",
            LicenseClass::Enterprise => "enterprise",
        }
    }

    pub fn from_wire(value: &str) -> Option<LicenseClass> {
        match value {
            "apache" => Some(LicenseClass::Apache),
            "bsl" => Some(LicenseClass::Bsl),
            "enterprise" => Some(LicenseClass::Enterprise),
            _ => None,
        }
    }

    pub fn needs_enterprise_license(self) -> bool {
        matches!(self, LicenseClass::Enterprise)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogListing {
    pub manifest: PluginManifest,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub publisher: String,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub homepage: Option<String>,
    #[serde(default)]
    pub license: LicenseClass,
}

impl CatalogListing {
    pub fn id(&self) -> &str {
        &self.manifest.id
    }

    pub fn boundary(&self) -> PluginBoundary {
        PluginBoundary::of(&self.manifest)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ListingState {
    pub installed: bool,
    pub enabled: bool,
    pub approved: bool,
}

pub fn catalog_listing_row(
    listing: &CatalogListing,
    tier: ConnectorTier,
    state: ListingState,
) -> Value {
    json!({
        "id": listing.id(),
        "name": listing.manifest.name,
        "summary": listing.summary,
        "description": listing.description,
        "category": listing.category,
        "publisher": listing.publisher,
        "homepage": listing.homepage,
        "icon": listing.manifest.icon,
        "boundary": listing.boundary().wire(),
        "private": listing.boundary().is_private(),
        "tier": tier.wire(),
        "license": listing.license.wire(),
        "paid": listing.license.needs_enterprise_license(),
        "egress": listing.manifest.egress.to_wire(),
        "reaches": egress_hosts(&listing.manifest.egress),
        "installed": state.installed,
        "enabled": state.enabled,
        "approved": state.approved,
    })
}

fn egress_hosts(egress: &crate::connector_egress::ConnectorEgress) -> Value {
    match egress {
        crate::connector_egress::ConnectorEgress::Declared { hosts } => json!(hosts),
        _ => Value::Null,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::connector_egress::ConnectorEgress;
    use crate::plugin::{Placement, Runtime, Transport};

    fn container_listing() -> CatalogListing {
        CatalogListing {
            manifest: PluginManifest {
                version: crate::plugin::CURRENT_VERSION,
                id: "searxng".to_string(),
                name: "SearXNG".to_string(),
                author: Some("Whelk".to_string()),
                origin: None,
                icon: None,
                transport: Transport::HttpService {
                    container_port: 8080,
                    health_path: "/healthz".to_string(),
                },
                tools: vec![],
                auth: vec![],
                placement: Placement::Container,
                egress: ConnectorEgress::Declared {
                    hosts: vec!["searx.example".to_string()],
                },
                lifecycle: crate::plugin::Lifecycle::Shared,
                runtime: Some(Runtime::Container {
                    image: "searxng/searxng@sha256:".to_string() + &"a".repeat(64),
                }),
                boundary: None,
                fingerprint: None,
                signed_by: None,
                signature: None,
            },
            summary: "Private web search on your server".to_string(),
            description: "A local metasearch engine that runs as a container plugin.".to_string(),
            category: "search".to_string(),
            publisher: "Whelk".to_string(),
            homepage: Some("https://docs.getwhelk.com".to_string()),
            license: LicenseClass::Apache,
        }
    }

    #[test]
    fn a_container_http_service_listing_is_local_boundary() {
        let listing = container_listing();
        assert_eq!(listing.boundary(), PluginBoundary::Local);
        assert!(listing.boundary().is_private());
    }

    #[test]
    fn the_row_carries_the_display_fields_and_state() {
        let listing = container_listing();
        let state = ListingState {
            installed: false,
            enabled: false,
            approved: false,
        };
        let row = catalog_listing_row(&listing, ConnectorTier::Verified, state);
        assert_eq!(row["id"], "searxng");
        assert_eq!(row["name"], "SearXNG");
        assert_eq!(row["summary"], "Private web search on your server");
        assert_eq!(row["category"], "search");
        assert_eq!(row["publisher"], "Whelk");
        assert_eq!(row["boundary"], "local");
        assert_eq!(row["private"], true);
        assert_eq!(row["tier"], "verified");
        assert_eq!(row["license"], "apache");
        assert_eq!(row["paid"], false);
        assert_eq!(row["installed"], false);
        assert_eq!(row["enabled"], false);
        assert_eq!(row["approved"], false);
        assert_eq!(row["reaches"][0], "searx.example");
    }

    #[test]
    fn an_enterprise_listing_is_paid() {
        assert!(LicenseClass::Enterprise.needs_enterprise_license());
        assert!(!LicenseClass::Apache.needs_enterprise_license());
        assert!(!LicenseClass::Bsl.needs_enterprise_license());
    }

    #[test]
    fn the_license_class_round_trips_on_the_wire() {
        for class in [
            LicenseClass::Apache,
            LicenseClass::Bsl,
            LicenseClass::Enterprise,
        ] {
            assert_eq!(LicenseClass::from_wire(class.wire()), Some(class));
        }
        assert_eq!(LicenseClass::from_wire("nonsense"), None);
    }

    #[test]
    fn the_listing_round_trips_through_json() {
        let listing = container_listing();
        let text = serde_json::to_string(&listing).unwrap();
        let back: CatalogListing = serde_json::from_str(&text).unwrap();
        assert_eq!(back, listing);
    }
}
