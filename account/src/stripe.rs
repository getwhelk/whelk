use hmac::{Hmac, Mac};
use sha2::Sha256;
use subtle::ConstantTimeEq;

use crate::text::{hex, number_from_text, number_text};

pub const TOLERANCE_SECONDS: f64 = 300.0;

pub fn verify_webhook(body: &str, header: Option<&str>, secret: Option<&str>, now: i64) -> bool {
    let (Some(header), Some(secret)) = (
        header.filter(|h| !h.is_empty()),
        secret.filter(|s| !s.is_empty()),
    ) else {
        return false;
    };
    let mut timestamp = None;
    for part in header.split(',') {
        if let Some((key, value)) = part.split_once('=') {
            if key.trim() == "t" {
                timestamp = Some(value.trim());
            }
        }
    }
    let timestamp = timestamp.map_or(f64::NAN, number_from_text);
    if !timestamp.is_finite() || (now as f64 - timestamp).abs() > TOLERANCE_SECONDS {
        return false;
    }
    let offered: Vec<&str> = header
        .split(',')
        .map(str::trim)
        .filter_map(|part| part.strip_prefix("v1="))
        .collect();
    if offered.is_empty() {
        return false;
    }
    let mut mac =
        Hmac::<Sha256>::new_from_slice(secret.as_bytes()).expect("HMAC takes a key of any length");
    mac.update(format!("{}.{body}", number_text(timestamp)).as_bytes());
    let expected = hex(&mac.finalize().into_bytes());
    offered.iter().any(|candidate| {
        candidate.len() == expected.len()
            && bool::from(candidate.as_bytes().ct_eq(expected.as_bytes()))
    })
}
