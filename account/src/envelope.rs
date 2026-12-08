use aes_gcm::aead::Aead;
use aes_gcm::{Aes256Gcm, Key, KeyInit, Nonce};
use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use pbkdf2::pbkdf2_hmac;
use sha2::Sha256;

use crate::text::unhex;

pub const PBKDF2_ITERATIONS: u32 = 210_000;
pub const SALT_LEN: usize = 16;
pub const IV_LEN: usize = 12;
const CROCKFORD: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

fn key_from_passphrase(passphrase: &str, salt: &[u8]) -> Aes256Gcm {
    let mut key = [0u8; 32];
    pbkdf2_hmac::<Sha256>(passphrase.as_bytes(), salt, PBKDF2_ITERATIONS, &mut key);
    Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(&key))
}

fn key_from_secret(secret_hex: &str) -> Result<Aes256Gcm, String> {
    let bytes = unhex(secret_hex)
        .filter(|bytes| bytes.len() == 32)
        .ok_or("the wrapping secret must be 32 bytes of hex")?;
    Ok(Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(&bytes)))
}

fn encrypt(cipher: &Aes256Gcm, iv: &[u8], plaintext: &str) -> Result<Vec<u8>, String> {
    cipher
        .encrypt(Nonce::from_slice(iv), plaintext.as_bytes())
        .map_err(|_| "AES-GCM refused to seal".to_string())
}

fn decrypt(cipher: &Aes256Gcm, iv: &[u8], sealed: &[u8]) -> Result<String, String> {
    let opened = cipher
        .decrypt(Nonce::from_slice(iv), sealed)
        .map_err(|_| "the envelope does not open with this key".to_string())?;
    Ok(String::from_utf8_lossy(&opened).into_owned())
}

pub fn seal_with_passphrase_using(
    plaintext: &str,
    passphrase: &str,
    salt: &[u8; SALT_LEN],
    iv: &[u8; IV_LEN],
) -> Result<String, String> {
    let sealed = encrypt(&key_from_passphrase(passphrase, salt), iv, plaintext)?;
    Ok(STANDARD.encode([salt.as_slice(), iv.as_slice(), &sealed].concat()))
}

pub fn seal_with_passphrase(
    plaintext: &str,
    passphrase: &str,
    random: &dyn Fn(&mut [u8]),
) -> Result<String, String> {
    let mut salt = [0u8; SALT_LEN];
    let mut iv = [0u8; IV_LEN];
    random(&mut salt);
    random(&mut iv);
    seal_with_passphrase_using(plaintext, passphrase, &salt, &iv)
}

pub fn open_with_passphrase(envelope: &str, passphrase: &str) -> Result<String, String> {
    let bytes = STANDARD
        .decode(envelope)
        .map_err(|_| "the envelope is not base64".to_string())?;
    if bytes.len() < SALT_LEN + IV_LEN {
        return Err("the envelope is too short".into());
    }
    let (salt, rest) = bytes.split_at(SALT_LEN);
    let (iv, sealed) = rest.split_at(IV_LEN);
    decrypt(&key_from_passphrase(passphrase, salt), iv, sealed)
}

pub fn seal_at_rest(
    plaintext: &str,
    secret_hex: &str,
    random: &dyn Fn(&mut [u8]),
) -> Result<String, String> {
    let mut iv = [0u8; IV_LEN];
    random(&mut iv);
    let sealed = encrypt(&key_from_secret(secret_hex)?, &iv, plaintext)?;
    Ok(STANDARD.encode([iv.as_slice(), &sealed].concat()))
}

pub fn open_at_rest(envelope: &str, secret_hex: &str) -> Result<String, String> {
    let bytes = STANDARD
        .decode(envelope)
        .map_err(|_| "the envelope is not base64".to_string())?;
    if bytes.len() < IV_LEN {
        return Err("the envelope is too short".into());
    }
    let (iv, sealed) = bytes.split_at(IV_LEN);
    decrypt(&key_from_secret(secret_hex)?, iv, sealed)
}

pub fn new_passphrase(random: &dyn Fn(&mut [u8])) -> String {
    let mut bytes = [0u8; 15];
    random(&mut bytes);
    let mut text = String::new();
    for (index, byte) in bytes.iter().enumerate() {
        if index > 0 && index % 5 == 0 {
            text.push('-');
        }
        text.push(CROCKFORD[(byte & 0x1f) as usize] as char);
    }
    text
}
