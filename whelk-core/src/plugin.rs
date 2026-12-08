use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use crate::connector_egress::ConnectorEgress;
use crate::provenance::{check, ProvenanceStatus};
use crate::signature::{decode_base64_url, encode_base64_url, SignatureVerifier};

pub const CURRENT_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Transport {
    Stdio {
        command: String,
        #[serde(default)]
        args: Vec<String>,
        #[serde(default)]
        network: bool,
    },
    Remote {
        url: String,
    },
    HttpService {
        container_port: u16,
        #[serde(default = "default_health_path")]
        health_path: String,
    },
    InProcess,
}

fn default_health_path() -> String {
    "/".to_string()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SandboxMode {
    BroughtInWhelkSandbox,
    BrowserDriver,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Placement {
    #[default]
    InProcess,
    Sandboxed {
        mode: SandboxMode,
    },
    Container,
    Remote,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Lifecycle {
    Shared,
    #[default]
    PerSession,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Runtime {
    Container { image: String },
    BrowserDriver { driver: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManifestTool {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub reaches_third_party: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthRequirement {
    pub env: String,
    #[serde(default)]
    pub description: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginManifest {
    pub version: u32,
    pub id: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub author: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub origin: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub icon: Option<String>,
    pub transport: Transport,
    #[serde(default)]
    pub tools: Vec<ManifestTool>,
    #[serde(default)]
    pub auth: Vec<AuthRequirement>,
    #[serde(default)]
    pub placement: Placement,
    #[serde(default)]
    pub egress: ConnectorEgress,
    #[serde(default)]
    pub lifecycle: Lifecycle,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub runtime: Option<Runtime>,
    #[serde(
        skip_serializing_if = "Option::is_none",
        default,
        deserialize_with = "deserialize_boundary_hint"
    )]
    pub boundary: Option<PluginBoundary>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub fingerprint: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub signed_by: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub signature: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
#[serde(rename_all = "snake_case")]
pub enum ConnectorTier {
    Unsigned,
    Community,
    Verified,
}

impl ConnectorTier {
    pub fn wire(self) -> &'static str {
        match self {
            ConnectorTier::Unsigned => "unsigned",
            ConnectorTier::Community => "community",
            ConnectorTier::Verified => "verified",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PluginBoundary {
    Local,
    YourNetwork,
    Cloud,
}

fn deserialize_boundary_hint<'de, D>(deserializer: D) -> Result<Option<PluginBoundary>, D::Error>
where
    D: Deserializer<'de>,
{
    let value = Option::<Value>::deserialize(deserializer)?;
    Ok(value.as_ref().and_then(PluginBoundary::from_wire))
}

impl PluginBoundary {
    pub fn of(manifest: &PluginManifest) -> PluginBoundary {
        match &manifest.transport {
            Transport::Stdio { network, .. } => PluginBoundary::stdio(*network),
            Transport::Remote { url } => PluginBoundary::remote(url),
            Transport::HttpService { .. } => PluginBoundary::Local,
            Transport::InProcess => PluginBoundary::Local,
        }
    }

    pub fn from_wire(value: &Value) -> Option<PluginBoundary> {
        match value.as_str()? {
            "local" => Some(PluginBoundary::Local),
            "your_network" => Some(PluginBoundary::YourNetwork),
            "cloud" => Some(PluginBoundary::Cloud),
            _ => None,
        }
    }

    pub fn stdio(network: bool) -> PluginBoundary {
        if network {
            PluginBoundary::Cloud
        } else {
            PluginBoundary::Local
        }
    }

    pub fn remote(url: &str) -> PluginBoundary {
        if crate::exposure::host_is_operator_network(url) {
            PluginBoundary::YourNetwork
        } else {
            PluginBoundary::Cloud
        }
    }

    pub fn is_private(self) -> bool {
        matches!(self, PluginBoundary::Local | PluginBoundary::YourNetwork)
    }

    pub fn wire(self) -> &'static str {
        match self {
            PluginBoundary::Local => "local",
            PluginBoundary::YourNetwork => "your_network",
            PluginBoundary::Cloud => "cloud",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ManifestRefusal {
    Altered,
    SignatureRejected,
    Undeclared(Vec<String>),
    Unsigned,
    Untrusted,
    BoundaryMismatch { declared: String, derived: String },
    EmptyEgress,
    IncoherentPlacement(String),
    UnpinnedImage(String),
}

pub fn image_is_pinned_by_digest(image: &str) -> bool {
    let Some((name, digest)) = image.split_once("@sha256:") else {
        return false;
    };
    !name.trim().is_empty()
        && digest.len() == 64
        && digest.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn field(body: &mut String, name: &str, value: &str) {
    body.push_str(&format!("{name}={}:{value}\n", value.len()));
}

fn lifecycle_wire(lifecycle: Lifecycle) -> &'static str {
    match lifecycle {
        Lifecycle::Shared => "shared",
        Lifecycle::PerSession => "per_session",
    }
}

fn sandbox_mode_wire(mode: &SandboxMode) -> &'static str {
    match mode {
        SandboxMode::BroughtInWhelkSandbox => "brought_in_whelk_sandbox",
        SandboxMode::BrowserDriver => "browser_driver",
    }
}

fn fingerprint_placement(body: &mut String, placement: &Placement) {
    match placement {
        Placement::InProcess => field(body, "placement", "in_process"),
        Placement::Sandboxed { mode } => {
            field(body, "placement", "sandboxed");
            field(body, "placement_mode", sandbox_mode_wire(mode));
        }
        Placement::Container => field(body, "placement", "container"),
        Placement::Remote => field(body, "placement", "remote"),
    }
}

fn fingerprint_egress(body: &mut String, egress: &ConnectorEgress) {
    match egress {
        ConnectorEgress::Declared { hosts } => {
            field(body, "egress", "declared");
            body.push_str(&format!("egress_hosts={}\n", hosts.len()));
            for host in hosts {
                field(body, "egress_host", host);
            }
        }
        ConnectorEgress::Configured => field(body, "egress", "configured"),
        ConnectorEgress::CallerNamed => field(body, "egress", "caller_named"),
        ConnectorEgress::NoHost => field(body, "egress", "no_host"),
        ConnectorEgress::Unknown => field(body, "egress", "unknown"),
    }
}

fn fingerprint_runtime(body: &mut String, runtime: Option<&Runtime>) {
    match runtime {
        None => field(body, "runtime", ""),
        Some(Runtime::Container { image }) => {
            field(body, "runtime", "container");
            field(body, "runtime_image", image);
        }
        Some(Runtime::BrowserDriver { driver }) => {
            field(body, "runtime", "browser_driver");
            field(body, "runtime_driver", driver);
        }
    }
}

pub fn manifest_fingerprint(manifest: &PluginManifest) -> String {
    let mut body = String::new();
    body.push_str(&format!("v={}\n", manifest.version));
    field(&mut body, "id", &manifest.id);
    field(&mut body, "name", &manifest.name);
    field(
        &mut body,
        "author",
        manifest.author.as_deref().unwrap_or(""),
    );
    field(
        &mut body,
        "origin",
        manifest.origin.as_deref().unwrap_or(""),
    );
    field(&mut body, "icon", manifest.icon.as_deref().unwrap_or(""));
    match &manifest.transport {
        Transport::Stdio {
            command,
            args,
            network,
        } => {
            field(&mut body, "transport", "stdio");
            field(&mut body, "command", command);
            body.push_str(&format!("args={}\n", args.len()));
            for arg in args {
                field(&mut body, "arg", arg);
            }
            body.push_str(&format!("network={network}\n"));
        }
        Transport::Remote { url } => {
            field(&mut body, "transport", "remote");
            field(&mut body, "url", url);
        }
        Transport::HttpService {
            container_port,
            health_path,
        } => {
            field(&mut body, "transport", "http_service");
            body.push_str(&format!("container_port={container_port}\n"));
            field(&mut body, "health_path", health_path);
        }
        Transport::InProcess => {
            field(&mut body, "transport", "in_process");
        }
    }
    fingerprint_placement(&mut body, &manifest.placement);
    fingerprint_egress(&mut body, &manifest.egress);
    field(&mut body, "lifecycle", lifecycle_wire(manifest.lifecycle));
    fingerprint_runtime(&mut body, manifest.runtime.as_ref());
    field(
        &mut body,
        "boundary",
        manifest.boundary.map(PluginBoundary::wire).unwrap_or(""),
    );
    body.push_str(&format!("tools={}\n", manifest.tools.len()));
    for tool in &manifest.tools {
        field(&mut body, "tool", &tool.name);
        field(&mut body, "tool_description", &tool.description);
        body.push_str(&format!("tool_third_party={}\n", tool.reaches_third_party));
    }
    body.push_str(&format!("auth={}\n", manifest.auth.len()));
    for requirement in &manifest.auth {
        field(&mut body, "auth_env", &requirement.env);
        field(&mut body, "auth_description", &requirement.description);
    }
    crate::sha256::hex_digest(body.as_bytes())
}

pub fn manifest_signing_statement(fingerprint: &str, signed_by: &str) -> Vec<u8> {
    format!(
        "whelk-plugin-v1\nfingerprint={}:{fingerprint}\nsigned_by={}:{signed_by}\n",
        fingerprint.len(),
        signed_by.len()
    )
    .into_bytes()
}

pub fn sign_manifest(manifest: &PluginManifest, seed: &[u8]) -> Option<PluginManifest> {
    use ed25519_dalek::Signer;
    let seed: [u8; 32] = seed.try_into().ok()?;
    let signing = ed25519_dalek::SigningKey::from_bytes(&seed);
    let signed_by = encode_base64_url(signing.verifying_key().as_bytes());
    let fingerprint = manifest_fingerprint(manifest);
    let statement = manifest_signing_statement(&fingerprint, &signed_by);
    let signature = signing.sign(&statement).to_bytes();
    let mut signed = manifest.clone();
    signed.fingerprint = Some(fingerprint);
    signed.signed_by = Some(signed_by);
    signed.signature = Some(encode_base64_url(&signature));
    Some(signed)
}

pub fn public_key_for_seed(seed: &[u8]) -> Option<String> {
    let seed: [u8; 32] = seed.try_into().ok()?;
    let signing = ed25519_dalek::SigningKey::from_bytes(&seed);
    Some(encode_base64_url(signing.verifying_key().as_bytes()))
}

pub fn manifest_provenance(
    manifest: &PluginManifest,
    verifier: &dyn SignatureVerifier,
) -> ProvenanceStatus {
    let public_key = manifest
        .signed_by
        .as_deref()
        .and_then(decode_base64_url)
        .unwrap_or_default();
    check(
        &manifest_fingerprint(manifest),
        manifest.fingerprint.as_deref(),
        manifest.signed_by.as_deref(),
        manifest.signature.as_deref(),
        &public_key,
        manifest_signing_statement,
        verifier,
    )
}

pub fn verify_manifest(
    manifest: &PluginManifest,
    roots: &[Vec<u8>],
    verifier: &dyn SignatureVerifier,
) -> Result<ConnectorTier, ManifestRefusal> {
    match manifest_provenance(manifest, verifier) {
        ProvenanceStatus::Unrecorded | ProvenanceStatus::Intact => Ok(ConnectorTier::Unsigned),
        ProvenanceStatus::Signed { by } => {
            let key = decode_base64_url(&by).unwrap_or_default();
            if roots.contains(&key) {
                Ok(ConnectorTier::Verified)
            } else {
                Ok(ConnectorTier::Community)
            }
        }
        ProvenanceStatus::Altered => Err(ManifestRefusal::Altered),
        ProvenanceStatus::SignatureRejected => Err(ManifestRefusal::SignatureRejected),
    }
}

pub fn validate_manifest(manifest: &PluginManifest) -> Result<(), ManifestRefusal> {
    if let Some(declared) = manifest.boundary {
        let derived = PluginBoundary::of(manifest);
        if declared != derived {
            return Err(ManifestRefusal::BoundaryMismatch {
                declared: declared.wire().to_string(),
                derived: derived.wire().to_string(),
            });
        }
    }
    if manifest.egress.declares_no_host() {
        return Err(ManifestRefusal::EmptyEgress);
    }
    if matches!(manifest.transport, Transport::InProcess) {
        return Err(ManifestRefusal::IncoherentPlacement(
            "transport `in_process` is for a first-party connector, not a brought plugin."
                .to_string(),
        ));
    }
    if matches!(manifest.transport, Transport::HttpService { .. })
        && !matches!(manifest.placement, Placement::Container)
    {
        return Err(ManifestRefusal::IncoherentPlacement(
            "transport `http_service` needs placement `container`, which runs the image that \
             serves the port."
                .to_string(),
        ));
    }
    match &manifest.placement {
        Placement::InProcess => {}
        Placement::Sandboxed { .. } => {
            if !matches!(manifest.transport, Transport::Stdio { .. }) {
                return Err(ManifestRefusal::IncoherentPlacement(
                    "placement `sandboxed` needs a `stdio` transport.".to_string(),
                ));
            }
        }
        Placement::Remote => {
            if !matches!(manifest.transport, Transport::Remote { .. }) {
                return Err(ManifestRefusal::IncoherentPlacement(
                    "placement `remote` needs a `remote` transport.".to_string(),
                ));
            }
        }
        Placement::Container => {
            let Some(Runtime::Container { image }) = &manifest.runtime else {
                return Err(ManifestRefusal::IncoherentPlacement(
                    "placement `container` needs a container runtime image.".to_string(),
                ));
            };
            if !image_is_pinned_by_digest(image) {
                return Err(ManifestRefusal::UnpinnedImage(format!(
                    "container image `{image}` is not pinned by digest. Pin it with \
                     `name@sha256:<digest>`, so the image that runs is the image that was \
                     reviewed."
                )));
            }
        }
    }
    Ok(())
}

pub fn reconcile(declared: &[ManifestTool], live: &[String]) -> Result<(), ManifestRefusal> {
    let undeclared: Vec<String> = live
        .iter()
        .filter(|name| !declared.iter().any(|tool| &tool.name == *name))
        .cloned()
        .collect();
    if undeclared.is_empty() {
        Ok(())
    } else {
        Err(ManifestRefusal::Undeclared(undeclared))
    }
}

pub fn encode_manifest(manifest: &PluginManifest) -> String {
    serde_json::to_string(manifest).unwrap_or_default()
}

pub fn decode_manifest(text: &str) -> Option<PluginManifest> {
    serde_json::from_str(text).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    struct AlwaysTrue;
    impl SignatureVerifier for AlwaysTrue {
        fn verify(&self, _message: Vec<u8>, _signature: Vec<u8>, _public_key: Vec<u8>) -> bool {
            true
        }
    }
    struct AlwaysFalse;
    impl SignatureVerifier for AlwaysFalse {
        fn verify(&self, _message: Vec<u8>, _signature: Vec<u8>, _public_key: Vec<u8>) -> bool {
            false
        }
    }

    fn signed_by_key(seed: u8) -> (PluginManifest, Vec<u8>) {
        use crate::signature::encode_base64_url;
        use ed25519_dalek::{Signer, SigningKey};
        let signing = SigningKey::from_bytes(&[seed; 32]);
        let public = signing.verifying_key().to_bytes().to_vec();
        let mut m = base_manifest();
        let fingerprint = manifest_fingerprint(&m);
        let signed_by = encode_base64_url(&public);
        let statement = manifest_signing_statement(&fingerprint, &signed_by);
        let signature = signing.sign(&statement).to_bytes().to_vec();
        m.fingerprint = Some(fingerprint);
        m.signed_by = Some(signed_by);
        m.signature = Some(encode_base64_url(&signature));
        (m, public)
    }

    #[test]
    fn a_real_ed25519_signature_verifies_as_community_and_a_pinned_root_as_verified() {
        let verifier = crate::signature::Ed25519Verifier;
        let (manifest, public) = signed_by_key(9);
        assert_eq!(
            verify_manifest(&manifest, &[], &verifier),
            Ok(ConnectorTier::Community)
        );
        assert_eq!(
            verify_manifest(&manifest, &[public], &verifier),
            Ok(ConnectorTier::Verified)
        );
    }

    #[test]
    fn a_real_signature_over_a_tampered_manifest_is_refused() {
        let verifier = crate::signature::Ed25519Verifier;
        let (mut manifest, _) = signed_by_key(9);
        manifest.name = "Tampered".into();
        assert_eq!(
            verify_manifest(&manifest, &[], &verifier),
            Err(ManifestRefusal::Altered)
        );
    }

    fn base_manifest() -> PluginManifest {
        PluginManifest {
            version: CURRENT_VERSION,
            id: "acme.notes".into(),
            name: "Acme Notes".into(),
            author: Some("Acme".into()),
            origin: Some("url".into()),
            icon: None,
            transport: Transport::Remote {
                url: "https://mcp.acme.example".into(),
            },
            tools: vec![ManifestTool {
                name: "search".into(),
                description: "search notes".into(),
                reaches_third_party: true,
            }],
            auth: vec![AuthRequirement {
                env: "ACME_TOKEN".into(),
                description: "an Acme API token".into(),
            }],
            placement: Placement::Remote,
            egress: ConnectorEgress::NoHost,
            lifecycle: Lifecycle::PerSession,
            runtime: None,
            boundary: None,
            fingerprint: None,
            signed_by: None,
            signature: None,
        }
    }

    fn stamped() -> PluginManifest {
        let mut m = base_manifest();
        m.fingerprint = Some(manifest_fingerprint(&m));
        m
    }

    #[test]
    fn an_unstamped_manifest_is_unrecorded_and_unsigned() {
        let arc: Arc<dyn SignatureVerifier> = Arc::new(AlwaysTrue);
        assert_eq!(
            manifest_provenance(&base_manifest(), arc.as_ref()),
            ProvenanceStatus::Unrecorded
        );
        assert_eq!(
            verify_manifest(&base_manifest(), &[], arc.as_ref()),
            Ok(ConnectorTier::Unsigned)
        );
    }

    #[test]
    fn a_stamped_but_unsigned_manifest_is_unsigned_tier() {
        let arc: Arc<dyn SignatureVerifier> = Arc::new(AlwaysTrue);
        assert_eq!(
            verify_manifest(&stamped(), &[], arc.as_ref()),
            Ok(ConnectorTier::Unsigned)
        );
    }

    #[test]
    fn an_altered_manifest_is_refused() {
        let arc: Arc<dyn SignatureVerifier> = Arc::new(AlwaysTrue);
        let mut m = stamped();
        m.name = "Tampered".into();
        assert_eq!(
            verify_manifest(&m, &[], arc.as_ref()),
            Err(ManifestRefusal::Altered)
        );
    }

    #[test]
    fn a_signed_manifest_by_a_non_root_key_is_community() {
        let arc: Arc<dyn SignatureVerifier> = Arc::new(AlwaysTrue);
        let mut m = stamped();
        m.signed_by = Some(crate::signature::encode_base64_url(&[1u8; 32]));
        m.signature = Some(crate::signature::encode_base64_url(&[2u8; 64]));
        assert_eq!(
            verify_manifest(&m, &[], arc.as_ref()),
            Ok(ConnectorTier::Community)
        );
    }

    #[test]
    fn a_signed_manifest_by_a_pinned_root_is_verified() {
        let arc: Arc<dyn SignatureVerifier> = Arc::new(AlwaysTrue);
        let root = vec![7u8; 32];
        let mut m = stamped();
        m.signed_by = Some(crate::signature::encode_base64_url(&root));
        m.signature = Some(crate::signature::encode_base64_url(&[2u8; 64]));
        assert_eq!(
            verify_manifest(&m, &[root], arc.as_ref()),
            Ok(ConnectorTier::Verified)
        );
    }

    #[test]
    fn a_bad_signature_is_refused() {
        let arc: Arc<dyn SignatureVerifier> = Arc::new(AlwaysFalse);
        let mut m = stamped();
        m.signed_by = Some(crate::signature::encode_base64_url(&[1u8; 32]));
        m.signature = Some(crate::signature::encode_base64_url(&[2u8; 64]));
        assert_eq!(
            verify_manifest(&m, &[], arc.as_ref()),
            Err(ManifestRefusal::SignatureRejected)
        );
    }

    #[test]
    fn the_manifest_fingerprint_is_pinned() {
        assert_eq!(
            manifest_fingerprint(&base_manifest()),
            "00d06f7a9fb2d2b3f6d976391e7d2b1ad5cc389c4442527438de55a07430c9f6"
        );
    }

    #[test]
    fn reconcile_rejects_an_undeclared_live_tool() {
        let declared = base_manifest().tools;
        assert_eq!(reconcile(&declared, &["search".into()]), Ok(()));
        assert_eq!(
            reconcile(&declared, &["search".into(), "delete_all".into()]),
            Err(ManifestRefusal::Undeclared(vec!["delete_all".into()]))
        );
    }

    #[test]
    fn a_manifest_round_trips_and_tolerates_unknown_fields() {
        let m = stamped();
        let json = encode_manifest(&m);
        assert_eq!(decode_manifest(&json), Some(m));
        let with_extra = r#"{"version":1,"id":"x","name":"X","transport":{"kind":"remote","url":"https://h"},"future_field":true}"#;
        assert!(decode_manifest(with_extra).is_some());
    }

    #[test]
    fn the_new_manifest_fields_round_trip_and_tolerate_unknown_values() {
        let mut m = base_manifest();
        m.transport = Transport::Stdio {
            command: "notes-mcp".into(),
            args: vec!["--stdio".into()],
            network: true,
        };
        m.placement = Placement::Sandboxed {
            mode: SandboxMode::BroughtInWhelkSandbox,
        };
        m.egress = ConnectorEgress::Declared {
            hosts: vec!["api.acme.example".into()],
        };
        m.lifecycle = Lifecycle::Shared;
        m.runtime = Some(Runtime::Container {
            image: "ghcr.io/acme/notes@sha256:abc".into(),
        });
        m.boundary = Some(PluginBoundary::Cloud);
        m.fingerprint = Some(manifest_fingerprint(&m));
        let json = encode_manifest(&m);
        assert_eq!(decode_manifest(&json), Some(m));

        let future = r#"{"version":1,"id":"x","name":"X",
            "transport":{"kind":"stdio","command":"c"},
            "placement":{"kind":"sandboxed","mode":"brought_in_whelk_sandbox"},
            "egress":"mesh","boundary":"galaxy",
            "lifecycle":"per_session"}"#;
        let decoded = decode_manifest(future).expect("an unknown value decodes");
        assert_eq!(decoded.egress, ConnectorEgress::Unknown);
        assert_eq!(decoded.boundary, None);
    }

    #[test]
    fn validate_refuses_a_boundary_hint_that_disagrees_with_the_transport() {
        let mut m = base_manifest();
        m.boundary = Some(PluginBoundary::Local);
        assert_eq!(
            validate_manifest(&m),
            Err(ManifestRefusal::BoundaryMismatch {
                declared: "local".into(),
                derived: "cloud".into(),
            })
        );
        m.boundary = Some(PluginBoundary::of(&m));
        assert_eq!(validate_manifest(&m), Ok(()));
    }

    #[test]
    fn validate_refuses_an_empty_declared_egress() {
        let mut m = base_manifest();
        m.egress = ConnectorEgress::Declared { hosts: vec![] };
        assert_eq!(validate_manifest(&m), Err(ManifestRefusal::EmptyEgress));
        m.egress = ConnectorEgress::Declared {
            hosts: vec!["api.acme.example".into()],
        };
        assert_eq!(validate_manifest(&m), Ok(()));
    }

    #[test]
    fn validate_holds_placement_coherent_with_the_transport() {
        let mut stdio = base_manifest();
        stdio.transport = Transport::Stdio {
            command: "notes-mcp".into(),
            args: vec![],
            network: false,
        };
        stdio.placement = Placement::Remote;
        assert!(matches!(
            validate_manifest(&stdio),
            Err(ManifestRefusal::IncoherentPlacement(_))
        ));
        stdio.placement = Placement::Sandboxed {
            mode: SandboxMode::BroughtInWhelkSandbox,
        };
        assert_eq!(validate_manifest(&stdio), Ok(()));

        let mut container = stdio.clone();
        container.placement = Placement::Container;
        container.runtime = None;
        assert!(matches!(
            validate_manifest(&container),
            Err(ManifestRefusal::IncoherentPlacement(_))
        ));
        container.runtime = Some(Runtime::Container {
            image: format!("ghcr.io/acme/notes@sha256:{}", "a".repeat(64)),
        });
        assert_eq!(validate_manifest(&container), Ok(()));
    }

    #[test]
    fn a_container_image_that_is_not_pinned_by_digest_is_refused() {
        let mut m = base_manifest();
        m.transport = Transport::Stdio {
            command: "notes-mcp".into(),
            args: vec![],
            network: false,
        };
        m.placement = Placement::Container;
        m.runtime = Some(Runtime::Container {
            image: "ghcr.io/acme/notes:latest".into(),
        });
        assert!(matches!(
            validate_manifest(&m),
            Err(ManifestRefusal::UnpinnedImage(_))
        ));
        m.runtime = Some(Runtime::Container {
            image: format!("ghcr.io/acme/notes@sha256:{}", "b".repeat(64)),
        });
        assert_eq!(validate_manifest(&m), Ok(()));
    }

    #[test]
    fn an_http_service_transport_needs_a_container_placement_and_a_pinned_image() {
        let mut m = base_manifest();
        m.transport = Transport::HttpService {
            container_port: 8080,
            health_path: "/".into(),
        };
        m.placement = Placement::Remote;
        assert!(matches!(
            validate_manifest(&m),
            Err(ManifestRefusal::IncoherentPlacement(_))
        ));
        m.placement = Placement::Container;
        m.runtime = Some(Runtime::Container {
            image: "searxng/searxng:latest".into(),
        });
        assert!(matches!(
            validate_manifest(&m),
            Err(ManifestRefusal::UnpinnedImage(_))
        ));
        m.runtime = Some(Runtime::Container {
            image: format!("searxng/searxng@sha256:{}", "d".repeat(64)),
        });
        assert_eq!(validate_manifest(&m), Ok(()));
        assert_eq!(PluginBoundary::of(&m), PluginBoundary::Local);
        let json = encode_manifest(&m);
        assert_eq!(decode_manifest(&json).as_ref(), Some(&m));
    }

    #[test]
    fn a_digest_names_the_image_and_a_full_sha256() {
        assert!(image_is_pinned_by_digest(&format!(
            "ghcr.io/acme/notes@sha256:{}",
            "c".repeat(64)
        )));
        assert!(!image_is_pinned_by_digest("ghcr.io/acme/notes"));
        assert!(!image_is_pinned_by_digest("ghcr.io/acme/notes:1.2.3"));
        assert!(!image_is_pinned_by_digest("@sha256:short"));
        assert!(!image_is_pinned_by_digest(&format!(
            "name@sha256:{}",
            "z".repeat(64)
        )));
    }

    #[test]
    fn validate_refuses_an_in_process_transport_in_a_brought_manifest() {
        let mut m = base_manifest();
        m.transport = Transport::InProcess;
        m.placement = Placement::InProcess;
        assert!(matches!(
            validate_manifest(&m),
            Err(ManifestRefusal::IncoherentPlacement(_))
        ));
    }

    fn stdio_manifest(network: bool) -> PluginManifest {
        let mut m = base_manifest();
        m.transport = Transport::Stdio {
            command: "notes-mcp".into(),
            args: vec![],
            network,
        };
        m
    }

    fn remote_manifest(url: &str) -> PluginManifest {
        let mut m = base_manifest();
        m.transport = Transport::Remote { url: url.into() };
        m
    }

    #[test]
    fn a_local_stdio_plugin_is_private_and_a_networked_one_is_cloud() {
        assert_eq!(
            PluginBoundary::of(&stdio_manifest(false)),
            PluginBoundary::Local
        );
        assert!(PluginBoundary::of(&stdio_manifest(false)).is_private());
        assert_eq!(
            PluginBoundary::of(&stdio_manifest(true)),
            PluginBoundary::Cloud
        );
        assert!(!PluginBoundary::of(&stdio_manifest(true)).is_private());
    }

    #[test]
    fn a_remote_plugin_on_the_operator_network_is_your_network() {
        for url in [
            "http://localhost:7777",
            "http://192.168.1.50:7777",
            "http://10.0.0.4:7777",
            "http://mac-studio.local:7777",
            "https://box.tail1234.ts.net",
        ] {
            assert_eq!(
                PluginBoundary::of(&remote_manifest(url)),
                PluginBoundary::YourNetwork,
                "{url}"
            );
        }
    }

    #[test]
    fn a_remote_plugin_on_a_third_party_host_is_cloud() {
        for url in [
            "https://mcp.acme.example",
            "http://203.0.113.9:7777",
            "https://a.trycloudflare.com",
            "http://2130706433",
        ] {
            assert_eq!(
                PluginBoundary::of(&remote_manifest(url)),
                PluginBoundary::Cloud,
                "{url}"
            );
        }
    }

    #[test]
    fn each_boundary_has_one_wire_value() {
        assert_eq!(PluginBoundary::Local.wire(), "local");
        assert_eq!(PluginBoundary::YourNetwork.wire(), "your_network");
        assert_eq!(PluginBoundary::Cloud.wire(), "cloud");
    }

    #[test]
    fn signing_with_a_seed_verifies_and_names_the_public_key() {
        let verifier = crate::signature::Ed25519Verifier;
        let seed = [7u8; 32];
        let signed = sign_manifest(&base_manifest(), &seed).unwrap();
        let public = public_key_for_seed(&seed).unwrap();
        assert_eq!(signed.signed_by.as_deref(), Some(public.as_str()));
        assert_eq!(
            verify_manifest(&signed, &[], &verifier),
            Ok(ConnectorTier::Community)
        );
        let root = decode_base64_url(&public).unwrap();
        assert_eq!(
            verify_manifest(&signed, &[root], &verifier),
            Ok(ConnectorTier::Verified)
        );
        assert!(sign_manifest(&base_manifest(), &[1u8; 16]).is_none());
    }
}
