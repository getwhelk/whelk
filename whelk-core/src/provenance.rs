use crate::signature::{decode_base64_url, SignatureVerifier};

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum ProvenanceStatus {
    Unrecorded,
    Altered,
    Intact,
    Signed { by: String },
    SignatureRejected,
}

pub fn check(
    recomputed_fingerprint: &str,
    recorded_fingerprint: Option<&str>,
    signed_by: Option<&str>,
    signature: Option<&str>,
    public_key: &[u8],
    statement: impl Fn(&str, &str) -> Vec<u8>,
    verifier: &dyn SignatureVerifier,
) -> ProvenanceStatus {
    let Some(recorded) = recorded_fingerprint else {
        return ProvenanceStatus::Unrecorded;
    };
    if recomputed_fingerprint != recorded {
        return ProvenanceStatus::Altered;
    }
    let (Some(signature), Some(by)) = (signature, signed_by) else {
        return ProvenanceStatus::Intact;
    };
    let Some(bytes) = decode_base64_url(signature) else {
        return ProvenanceStatus::SignatureRejected;
    };
    if public_key.is_empty() {
        return ProvenanceStatus::Intact;
    }
    if verifier.verify(statement(recorded, by), bytes, public_key.to_vec()) {
        ProvenanceStatus::Signed { by: by.to_string() }
    } else {
        ProvenanceStatus::SignatureRejected
    }
}
