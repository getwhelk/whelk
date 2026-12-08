use std::num::NonZeroU32;

use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM};
use ring::pbkdf2;

use crate::codec::{base64_decode, Alphabet};

pub const PBKDF2_ITERATIONS: u32 = 210_000;
pub const SALT_LEN: usize = 16;
pub const IV_LEN: usize = 12;

const KEY_LEN: usize = 32;
const ITERATIONS: NonZeroU32 = NonZeroU32::new(PBKDF2_ITERATIONS).unwrap();

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnvelopeProblem {
    NotAnEnvelope,
    WrongCode,
}

fn opener_for(code: &str, salt: &[u8]) -> Result<LessSafeKey, EnvelopeProblem> {
    let mut key = [0u8; KEY_LEN];
    pbkdf2::derive(
        pbkdf2::PBKDF2_HMAC_SHA256,
        ITERATIONS,
        salt,
        code.as_bytes(),
        &mut key,
    );
    let unbound = UnboundKey::new(&AES_256_GCM, &key);
    key.fill(0);
    unbound
        .map(LessSafeKey::new)
        .map_err(|_| EnvelopeProblem::NotAnEnvelope)
}

pub fn open_sealed_sub_key(envelope: &str, code: &str) -> Result<String, EnvelopeProblem> {
    let bytes = base64_decode(envelope, Alphabet::Standard)
        .filter(|it| it.len() > SALT_LEN + IV_LEN + AES_256_GCM.tag_len())
        .ok_or(EnvelopeProblem::NotAnEnvelope)?;
    let (salt, rest) = bytes.split_at(SALT_LEN);
    let (iv, sealed) = rest.split_at(IV_LEN);
    let nonce = Nonce::try_assume_unique_for_key(iv).map_err(|_| EnvelopeProblem::NotAnEnvelope)?;
    let mut in_out = sealed.to_vec();
    let plain = opener_for(code, salt)?
        .open_in_place(nonce, Aad::empty(), &mut in_out)
        .map_err(|_| EnvelopeProblem::WrongCode)?;
    let seed = std::str::from_utf8(plain).map_err(|_| EnvelopeProblem::WrongCode)?;
    Ok(seed.trim().to_ascii_lowercase())
}
