use sha2::{Digest, Sha256};

pub fn digest(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

pub fn hex_digest(bytes: &[u8]) -> String {
    crate::codec::hex_encode(&digest(bytes))
}
