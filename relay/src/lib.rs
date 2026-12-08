use std::collections::HashMap;

use base64::alphabet::STANDARD;
use base64::engine::general_purpose::{GeneralPurpose, GeneralPurposeConfig, URL_SAFE_NO_PAD};
use base64::engine::DecodePaddingMode;
use base64::Engine;
use futures_util::future::join_all;
use p256::ecdsa::signature::Signer;
use p256::ecdsa::{Signature, SigningKey};
use p256::pkcs8::DecodePrivateKey;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

#[cfg(target_arch = "wasm32")]
mod edge;

pub const APNS_HOST: &str = "https://api.push.apple.com";
pub const APNS_SANDBOX_HOST: &str = "https://api.sandbox.push.apple.com";
pub const MAX_TOKENS_PER_WAKE: usize = 32;
pub const MAX_WAKES_PER_WINDOW: u32 = 120;
pub const RATE_WINDOW_MS: u64 = 60_000;
pub const APNS_TOKEN_LIFETIME_MS: u64 = 50 * 60 * 1000;
const RATE_TABLE_LIMIT: usize = 1024;

const LENIENT_BASE64: GeneralPurpose = GeneralPurpose::new(
    &STANDARD,
    GeneralPurposeConfig::new()
        .with_decode_padding_mode(DecodePaddingMode::Indifferent)
        .with_decode_allow_trailing_bits(true),
);

#[derive(Default, Clone)]
pub struct Config {
    pub relay_token: Option<String>,
    pub apns_key_id: Option<String>,
    pub apns_team_id: Option<String>,
    pub apns_private_key: Option<String>,
    pub apns_topic: Option<String>,
    pub apns_environment: Option<String>,
}

pub struct Incoming<'a> {
    pub method: &'a str,
    pub path: &'a str,
    pub authorization: Option<&'a str>,
    pub body: &'a [u8],
}

pub struct Reply {
    pub status: u16,
    pub body: String,
}

pub struct Push {
    pub url: String,
    pub headers: Vec<(&'static str, String)>,
    pub body: String,
}

pub struct Delivery {
    pub status: u16,
    pub reason: Option<Value>,
}

#[allow(async_fn_in_trait)]
pub trait Apns {
    async fn send(&self, push: Push) -> Result<Delivery, String>;
}

#[derive(Default)]
pub struct ApnsCache {
    pub value: Option<String>,
    pub minted_at: u64,
    pub fingerprint: String,
    pub mints: u64,
}

#[derive(Default)]
pub struct Relay {
    rate: HashMap<String, (u64, u32)>,
    pub apns: ApnsCache,
}

impl Relay {
    fn within_rate(&mut self, key: String, now: u64) -> bool {
        let fresh = self
            .rate
            .get(&key)
            .is_none_or(|(start, _)| now - start >= RATE_WINDOW_MS);
        if fresh {
            self.rate.insert(key, (now, 1));
            if self.rate.len() > RATE_TABLE_LIMIT {
                self.rate
                    .retain(|_, (start, _)| now - *start < RATE_WINDOW_MS);
            }
            return true;
        }
        let entry = self.rate.get_mut(&key).expect("the entry was found above");
        entry.1 += 1;
        entry.1 <= MAX_WAKES_PER_WINDOW
    }

    fn authorization(&mut self, config: &Config, now: u64) -> Result<String, String> {
        let (Some(key_id), Some(team_id), Some(private_key), Some(_)) = (
            present(&config.apns_key_id),
            present(&config.apns_team_id),
            present(&config.apns_private_key),
            present(&config.apns_topic),
        ) else {
            return Err(
                "APNS_KEY_ID, APNS_TEAM_ID, APNS_PRIVATE_KEY and APNS_TOPIC are required"
                    .to_string(),
            );
        };
        let fingerprint = format!("{key_id}:{team_id}:{}", private_key.encode_utf16().count());
        if let Some(value) = &self.apns.value {
            if self.apns.fingerprint == fingerprint
                && now - self.apns.minted_at < APNS_TOKEN_LIFETIME_MS
            {
                return Ok(value.clone());
            }
        }
        let minted = mint_authorization(key_id, team_id, private_key, now)?;
        self.apns = ApnsCache {
            value: Some(minted.clone()),
            minted_at: now,
            fingerprint,
            mints: self.apns.mints + 1,
        };
        Ok(minted)
    }
}

pub async fn handle(
    relay: &std::cell::RefCell<Relay>,
    request: &Incoming<'_>,
    config: &Config,
    apns: &impl Apns,
    now: u64,
) -> Result<Reply, String> {
    if request.method != "POST" {
        return Ok(reply(405, json!({"error": "only POST is supported"})));
    }
    if request.path != "/wake" {
        return Ok(reply(404, json!({"error": "no such route"})));
    }
    let authorized = match (present(&config.relay_token), request.authorization) {
        (Some(expected), Some(offered)) => same_secret(offered, &format!("Bearer {expected}")),
        _ => false,
    };
    if !authorized {
        return Ok(reply(401, json!({"error": "unauthorized"})));
    }

    let caller = rate_key(request.authorization.unwrap_or_default());
    if !relay.borrow_mut().within_rate(caller, now) {
        return Ok(reply(
            429,
            json!({"error": format!("this relay instance answers at most {MAX_WAKES_PER_WINDOW} wakes a minute for one token")}),
        ));
    }

    let Ok(body) = serde_json::from_slice::<Value>(request.body) else {
        return Ok(reply(400, json!({"error": "body must be JSON"})));
    };
    let tokens: Vec<String> = body
        .get("tokens")
        .and_then(Value::as_array)
        .map(|tokens| {
            tokens
                .iter()
                .filter_map(Value::as_str)
                .filter(|token| is_device_token(token))
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    if tokens.is_empty() {
        return Ok(reply(
            400,
            json!({"error": "`tokens` must be a non-empty array of device tokens"}),
        ));
    }
    if tokens.len() > MAX_TOKENS_PER_WAKE {
        return Ok(reply(
            400,
            json!({"error": format!("one wake may reach at most {MAX_TOKENS_PER_WAKE} devices; this asked for {}", tokens.len())}),
        ));
    }
    let expires_in = body
        .get("expires_in")
        .and_then(Value::as_f64)
        .filter(|value| value.is_finite())
        .map_or(0.0, |value| value.max(0.0));

    let authorization = match relay.borrow_mut().authorization(config, now) {
        Ok(authorization) => authorization,
        Err(problem) => {
            return Ok(reply(
                500,
                json!({"error": format!("relay is not configured for APNs: {problem}")}),
            ))
        }
    };

    let host = if config.apns_environment.as_deref() == Some("sandbox") {
        APNS_SANDBOX_HOST
    } else {
        APNS_HOST
    };
    let expiration = js_number_text((now / 1000) as f64 + expires_in);
    let topic = config.apns_topic.clone().unwrap_or_default();
    let sends = tokens.iter().map(|token| {
        apns.send(Push {
            url: format!("{host}/3/device/{token}"),
            headers: vec![
                ("authorization", authorization.clone()),
                ("apns-topic", topic.clone()),
                ("apns-push-type", "background".to_string()),
                ("apns-priority", "5".to_string()),
                ("apns-expiration", expiration.clone()),
            ],
            body: json!({"aps": {"content-available": 1}}).to_string(),
        })
    });
    let results = join_all(sends)
        .await
        .into_iter()
        .collect::<Result<Vec<_>, _>>()?;
    Ok(reply(200, summary(&tokens, &results)))
}

fn summary(tokens: &[String], results: &[Delivery]) -> Value {
    let ok = |delivery: &Delivery| (200..300).contains(&delivery.status);
    let mut body = Map::new();
    body.insert(
        "sent".into(),
        json!(results.iter().filter(|d| ok(d)).count()),
    );
    body.insert(
        "unregistered".into(),
        json!(tokens
            .iter()
            .zip(results)
            .filter(|(_, delivery)| delivery.status == 410)
            .map(|(token, _)| token)
            .collect::<Vec<_>>()),
    );
    let mut failures: Vec<Value> = Vec::new();
    for delivery in results.iter().filter(|d| !ok(d) && d.status != 410) {
        let reason = match &delivery.reason {
            Some(reason) if truthy(reason) => reason.clone(),
            _ => Value::String(delivery.status.to_string()),
        };
        if !failures.contains(&reason) {
            failures.push(reason);
        }
    }
    if !failures.is_empty() {
        body.insert("failures".into(), Value::Array(failures));
    }
    Value::Object(body)
}

fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(flag) => *flag,
        Value::Number(number) => number.as_f64().is_some_and(|n| n != 0.0),
        Value::String(text) => !text.is_empty(),
        Value::Array(_) | Value::Object(_) => true,
    }
}

fn js_number_text(value: f64) -> String {
    if value.fract() == 0.0 && value.abs() < 1e21 {
        format!("{value:.0}")
    } else {
        value.to_string()
    }
}

fn present(value: &Option<String>) -> Option<&str> {
    value.as_deref().filter(|text| !text.is_empty())
}

pub fn same_secret(offered: &str, expected: &str) -> bool {
    let offered = Sha256::digest(offered.as_bytes());
    let expected = Sha256::digest(expected.as_bytes());
    offered.ct_eq(&expected).into()
}

fn rate_key(authorization: &str) -> String {
    hex(&Sha256::digest(authorization.as_bytes())[..16])
}

pub fn is_device_token(value: &str) -> bool {
    (4..=200).contains(&value.len()) && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn mint_authorization(key_id: &str, team_id: &str, pem: &str, now: u64) -> Result<String, String> {
    let header = URL_SAFE_NO_PAD.encode(json!({"alg": "ES256", "kid": key_id}).to_string());
    let claims = URL_SAFE_NO_PAD.encode(json!({"iss": team_id, "iat": now / 1000}).to_string());
    let key = SigningKey::from_pkcs8_der(&pem_to_bytes(pem)?)
        .map_err(|error| format!("APNS_PRIVATE_KEY is not a P-256 PKCS#8 key: {error}"))?;
    let signature: Signature = key.sign(format!("{header}.{claims}").as_bytes());
    Ok(format!(
        "bearer {header}.{claims}.{}",
        URL_SAFE_NO_PAD.encode(signature.to_bytes())
    ))
}

fn pem_to_bytes(pem: &str) -> Result<Vec<u8>, String> {
    let body = strip_label(&strip_label(pem, "-----BEGIN "), "-----END ");
    let compact: String = body.chars().filter(|c| !c.is_whitespace()).collect();
    LENIENT_BASE64
        .decode(compact)
        .map_err(|error| format!("APNS_PRIVATE_KEY is not base64 PEM: {error}"))
}

fn strip_label(text: &str, opening: &str) -> String {
    let Some(start) = text.find(opening) else {
        return text.to_string();
    };
    let rest = &text[start + opening.len()..];
    let Some(label_end) = rest.find('-') else {
        return text.to_string();
    };
    if label_end == 0 || !rest[label_end..].starts_with("-----") {
        return text.to_string();
    }
    format!("{}{}", &text[..start], &rest[label_end + 5..])
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn reply(status: u16, body: Value) -> Reply {
    Reply {
        status,
        body: body.to_string(),
    }
}

#[cfg(test)]
mod tests;
