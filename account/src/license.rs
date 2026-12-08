use base64::alphabet::STANDARD;
use base64::engine::general_purpose::{GeneralPurpose, GeneralPurposeConfig, URL_SAFE_NO_PAD};
use base64::engine::DecodePaddingMode;
use base64::Engine;
use ed25519_dalek::pkcs8::DecodePrivateKey;
use ed25519_dalek::{Signer, SigningKey};
use serde_json::{json, Value};

use crate::text::{hex, is_integer, number_value, unhex};

pub const HEADER: &str = "v4.public.";
pub const SIGNER_GRACE_DAYS: i64 = 17;
pub const ENTERPRISE_TIER: &str = "enterprise";
pub const ENTERPRISE_FEATURE: &str = "enterprise";
const DAY: i64 = 24 * 60 * 60;
const PEM_BEGIN: &str = "-----BEGIN PRIVATE KEY-----";
const PEM_END: &str = "-----END PRIVATE KEY-----";
const LENIENT_BASE64: GeneralPurpose = GeneralPurpose::new(
    &STANDARD,
    GeneralPurposeConfig::new()
        .with_decode_padding_mode(DecodePaddingMode::Indifferent)
        .with_decode_allow_trailing_bits(true),
);

pub struct Claims<'a> {
    pub org: &'a str,
    pub seats: f64,
    pub features: Vec<&'a str>,
    pub sub_key_public_hex: &'a str,
    pub issued_at: f64,
    pub not_before: f64,
    pub expires_at: f64,
    pub kid: &'a str,
}

pub fn le64(value: u64) -> [u8; 8] {
    (value & 0x7fff_ffff_ffff_ffff).to_le_bytes()
}

pub fn pre_auth(pieces: &[&[u8]]) -> Vec<u8> {
    let mut out = le64(pieces.len() as u64).to_vec();
    for piece in pieces {
        out.extend_from_slice(&le64(piece.len() as u64));
        out.extend_from_slice(piece);
    }
    out
}

pub fn sign(key: &SigningKey, claims: &Value) -> String {
    let message = claims.to_string().into_bytes();
    let signature = key.sign(&pre_auth(&[HEADER.as_bytes(), &message, b"", b""]));
    let body = [message.as_slice(), &signature.to_bytes()].concat();
    format!("{HEADER}{}", URL_SAFE_NO_PAD.encode(body))
}

pub fn import_seed(seed_hex: &str) -> Result<SigningKey, String> {
    let seed: [u8; 32] = unhex(seed_hex)
        .and_then(|bytes| bytes.try_into().ok())
        .ok_or("an Ed25519 seed is 32 bytes of hex")?;
    Ok(SigningKey::from_bytes(&seed))
}

pub fn import_pem(pem: &str) -> Result<SigningKey, String> {
    let body: String = pem
        .replacen(PEM_BEGIN, "", 1)
        .replacen(PEM_END, "", 1)
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    let der = LENIENT_BASE64
        .decode(body)
        .map_err(|error| format!("WHELK_ROOT_KEY is not base64 PEM: {error}"))?;
    SigningKey::from_pkcs8_der(&der)
        .map_err(|error| format!("WHELK_ROOT_KEY is not an Ed25519 PKCS#8 key: {error}"))
}

pub fn import_root_key(secret: &str) -> Result<SigningKey, String> {
    let text = secret.trim();
    if text.starts_with("-----BEGIN") {
        return import_pem(text);
    }
    if text.len() == 64 && text.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return import_seed(&text.to_lowercase());
    }
    Err("WHELK_ROOT_KEY must be an Ed25519 PKCS#8 PEM or a 32 byte seed in hex".into())
}

pub fn new_sub_key(random: &dyn Fn(&mut [u8])) -> (String, String) {
    let mut seed = [0u8; 32];
    random(&mut seed);
    let key = SigningKey::from_bytes(&seed);
    (hex(&seed), hex(key.verifying_key().as_bytes()))
}

pub fn mint_org_license(key: &SigningKey, claims: &Claims<'_>) -> Result<String, String> {
    if claims.org.is_empty() {
        return Err("an org id is required".into());
    }
    if !is_integer(claims.seats) || claims.seats < 1.0 {
        return Err("seats must be a whole number, 1 or more".into());
    }
    let hex_key = claims.sub_key_public_hex;
    if hex_key.len() != 64
        || !hex_key
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return Err("the org sub-key public half must be 32 bytes of hex".into());
    }
    if claims.expires_at.is_nan() || claims.expires_at <= claims.issued_at {
        return Err("a license must expire after it was issued".into());
    }
    Ok(sign(
        key,
        &json!({
            "org": claims.org,
            "tier": ENTERPRISE_TIER,
            "seats": number_value(claims.seats),
            "features": claims.features,
            "sub_key": hex_key,
            "iat": number_value(claims.issued_at),
            "nbf": number_value(claims.not_before),
            "exp": number_value(claims.expires_at),
            "kid": claims.kid,
        }),
    ))
}

pub fn new_org_id(random: &dyn Fn(&mut [u8])) -> String {
    let mut bytes = [0u8; 16];
    random(&mut bytes);
    format!("t_{}", hex(&bytes))
}

pub fn expiry_for(period_end: f64, now: i64) -> f64 {
    let grace = (SIGNER_GRACE_DAYS * DAY) as f64;
    if !period_end.is_finite() || period_end <= now as f64 {
        return (now + 31 * DAY) as f64 + grace;
    }
    period_end + grace
}

pub fn claims_of(token: &str) -> Option<Value> {
    let part = token.split('.').nth(2)?;
    let standard: String = part
        .chars()
        .map(|c| match c {
            '-' => '+',
            '_' => '/',
            other => other,
        })
        .collect();
    let body = LENIENT_BASE64.decode(standard).ok()?;
    let message = body.get(..body.len().checked_sub(64)?)?;
    serde_json::from_str(&String::from_utf8_lossy(message)).ok()
}
