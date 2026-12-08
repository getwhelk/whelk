#[uniffi::export(with_foreign)]
pub trait SignatureVerifier: Send + Sync {
    fn verify(&self, message: Vec<u8>, signature: Vec<u8>, public_key: Vec<u8>) -> bool;
}

pub struct Ed25519Verifier;

impl SignatureVerifier for Ed25519Verifier {
    fn verify(&self, message: Vec<u8>, signature: Vec<u8>, public_key: Vec<u8>) -> bool {
        let (Ok(key), Ok(sig)): (Result<[u8; 32], _>, Result<[u8; 64], _>) =
            (public_key.try_into(), signature.try_into())
        else {
            return false;
        };
        let Ok(verifying) = ed25519_dalek::VerifyingKey::from_bytes(&key) else {
            return false;
        };
        let signature = ed25519_dalek::Signature::from_bytes(&sig);
        verifying.verify_strict(&message, &signature).is_ok()
    }
}

pub fn decode_base64_url(text: &str) -> Option<Vec<u8>> {
    crate::codec::base64_decode(text, crate::codec::Alphabet::Url)
}

pub fn encode_base64_url(bytes: &[u8]) -> String {
    crate::codec::base64_encode(bytes, crate::codec::Alphabet::Url)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_base64_url() {
        for case in [&b""[..], b"a", b"ab", b"abc", b"the record"] {
            let encoded = encode_base64_url(case);
            assert_eq!(decode_base64_url(&encoded).as_deref(), Some(case));
        }
    }

    #[test]
    fn rejects_a_bad_alphabet() {
        assert_eq!(decode_base64_url("!!"), None);
    }
}
