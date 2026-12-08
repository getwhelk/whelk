use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::client::conn::http2::SendRequest;
use hyper::{Request, StatusCode};
use hyper_util::rt::{TokioExecutor, TokioIo};
use p256::ecdsa::signature::Signer;
use p256::ecdsa::{Signature, SigningKey};
use p256::pkcs8::DecodePrivateKey;
use serde::{Deserialize, Serialize};
use tokio::net::TcpStream;
use tokio_rustls::rustls;
use whelk_core::codec::{base64_decode, base64_encode, Alphabet};

use crate::lock::LockRecover;
use crate::product_secrets::Secrets;

pub const APNS_KEY: &str = "WHELK_SERVER_APNS_KEY";
pub const VAPID_KEY: &str = "WHELK_SERVER_VAPID_KEY";
const APNS_PRODUCTION: &str = "api.push.apple.com";
const APNS_SANDBOX: &str = "api.sandbox.push.apple.com";
const APNS_MAX_PAYLOAD: usize = 4096;
const WEB_PUSH_MAX_PAYLOAD: usize = 3993;
const TOKEN_REUSE_SECS: u64 = 30 * 60;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const SEND_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Push {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub apns: Option<Apns>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub web_push: Option<WebPush>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Apns {
    pub team_id: String,
    pub key_id: String,
    pub topic: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WebPush {
    pub subject: String,
}

fn is_apple_id(text: &str) -> bool {
    text.len() == 10
        && text
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
}

impl Push {
    pub fn validate(&self) -> Result<(), String> {
        if self.apns.is_none() && self.web_push.is_none() {
            return Err("push names no service. Add \"apns\", \"web_push\" or both.".to_string());
        }
        if let Some(apns) = &self.apns {
            if !is_apple_id(&apns.team_id) || !is_apple_id(&apns.key_id) {
                return Err("push.apns.team_id and push.apns.key_id are each 10 uppercase letters and digits, as the Apple developer account shows them.".to_string());
            }
            let topic_ok = !apns.topic.is_empty()
                && apns.topic.len() <= 255
                && apns
                    .topic
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-'));
            if !topic_ok {
                return Err(format!(
                    "push.apns.topic {:?} is not a bundle id. Write the bundle id of the app, such as com.example.app.",
                    apns.topic
                ));
            }
        }
        if let Some(web_push) = &self.web_push {
            let subject = &web_push.subject;
            if !(subject.starts_with("mailto:") || subject.starts_with("https://"))
                || subject.len() > 255
                || subject.contains(char::is_whitespace)
            {
                return Err(format!(
                    "push.web_push.subject {subject:?} is not usable. Write a mailto: or https: address that a push service can reach the operator at."
                ));
            }
        }
        Ok(())
    }

    pub fn secret_names(&self) -> Vec<String> {
        let apns = self.apns.as_ref().map(|_| APNS_KEY.to_string());
        let web_push = self.web_push.as_ref().map(|_| VAPID_KEY.to_string());
        apns.into_iter().chain(web_push).collect()
    }
}

pub struct Grant {
    pub product: String,
    pub push: Push,
    pub dir: PathBuf,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Notice {
    #[serde(default)]
    pub apns: Option<ApnsNotice>,
    #[serde(default)]
    pub web_push: Option<WebPushNotice>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApnsNotice {
    pub device_token: String,
    pub payload: serde_json::Value,
    #[serde(default = "default_push_type")]
    pub push_type: String,
    #[serde(default)]
    pub priority: Option<u8>,
    #[serde(default)]
    pub expiration: Option<u64>,
    #[serde(default)]
    pub collapse_id: Option<String>,
    #[serde(default)]
    pub sandbox: bool,
}

fn default_push_type() -> String {
    "alert".to_string()
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WebPushNotice {
    pub subscription: Subscription,
    pub payload: String,
    #[serde(default = "default_ttl")]
    pub ttl: u64,
    #[serde(default)]
    pub urgency: Option<String>,
}

fn default_ttl() -> u64 {
    24 * 60 * 60
}

#[derive(Debug, Deserialize)]
pub struct Subscription {
    pub endpoint: String,
    pub keys: SubscriptionKeys,
}

#[derive(Debug, Deserialize)]
pub struct SubscriptionKeys {
    pub p256dh: String,
    pub auth: String,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    Delivered,
    Gone(String),
    Refused(u16, String),
}

#[derive(Debug)]
pub enum Failure {
    Request(String),
    Unconfigured(String),
    Unreachable(String),
}

impl Failure {
    pub fn answer(self) -> (StatusCode, serde_json::Value) {
        let (status, error) = match self {
            Failure::Request(e) => (StatusCode::BAD_REQUEST, e),
            Failure::Unconfigured(e) => (StatusCode::CONFLICT, e),
            Failure::Unreachable(e) => (StatusCode::BAD_GATEWAY, e),
        };
        (status, serde_json::json!({ "error": error }))
    }
}

impl Outcome {
    pub fn answer(self) -> (StatusCode, serde_json::Value) {
        match self {
            Outcome::Delivered => (StatusCode::OK, serde_json::json!({ "delivered": true })),
            Outcome::Gone(reason) => (
                StatusCode::GONE,
                serde_json::json!({ "delivered": false, "gone": true, "reason": reason }),
            ),
            Outcome::Refused(status, reason) => (
                StatusCode::BAD_GATEWAY,
                serde_json::json!({ "delivered": false, "status": status, "reason": reason }),
            ),
        }
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn b64url(bytes: &[u8]) -> String {
    base64_encode(bytes, Alphabet::Url)
}

pub fn es256_jwt(
    header: &serde_json::Value,
    claims: &serde_json::Value,
    key: &SigningKey,
) -> String {
    let input = format!(
        "{}.{}",
        b64url(header.to_string().as_bytes()),
        b64url(claims.to_string().as_bytes())
    );
    let signature: Signature = key.sign(input.as_bytes());
    format!("{input}.{}", b64url(&signature.to_bytes()))
}

fn stored_key(grant: &Grant, name: &str) -> Result<String, Failure> {
    Secrets::of(&grant.dir).read(name).ok_or_else(|| {
        Failure::Unconfigured(format!(
            "the push relay has no {name} for the product {}. Set it with `whelk server secret set {} {name}`.",
            grant.product, grant.product
        ))
    })
}

fn apns_key(grant: &Grant) -> Result<SigningKey, Failure> {
    let text = stored_key(grant, APNS_KEY)?;
    base64_decode(text.trim(), Alphabet::Standard)
        .and_then(|pem| String::from_utf8(pem).ok())
        .and_then(|pem| SigningKey::from_pkcs8_pem(&pem).ok())
        .ok_or_else(|| Failure::Unconfigured(format!("{APNS_KEY} of {} is not a base64 .p8 key. Store the output of `base64 < AuthKey_<key id>.p8 | tr -d '\\n'`.", grant.product)))
}

pub fn vapid_key(grant: &Grant) -> Result<SigningKey, Failure> {
    let text = stored_key(grant, VAPID_KEY)?;
    base64_decode(text.trim(), Alphabet::Url)
        .and_then(|bytes| SigningKey::from_slice(&bytes).ok())
        .ok_or_else(|| Failure::Unconfigured(format!("{VAPID_KEY} of {} is not a VAPID private key. Store the 32-byte key as unpadded base64url.", grant.product)))
}

pub fn vapid_public(key: &SigningKey) -> String {
    b64url(key.verifying_key().to_encoded_point(false).as_bytes())
}

fn provider_token(apns: &Apns, key: &SigningKey) -> String {
    static TOKENS: OnceLock<Mutex<BTreeMap<String, (u64, String)>>> = OnceLock::new();
    let held = TOKENS.get_or_init(Default::default);
    let mut held = held.lock_recover();
    let at = now();
    let cache = format!("{}/{}", apns.team_id, apns.key_id);
    if let Some((_, token)) = held
        .get(&cache)
        .filter(|(made, _)| at < made + TOKEN_REUSE_SECS)
    {
        return token.clone();
    }
    let token = es256_jwt(
        &serde_json::json!({ "alg": "ES256", "kid": apns.key_id }),
        &serde_json::json!({ "iss": apns.team_id, "iat": at }),
        key,
    );
    held.insert(cache, (at, token.clone()));
    token
}

pub fn apns_request(grant: &Grant, notice: &ApnsNotice) -> Result<Request<Full<Bytes>>, Failure> {
    let apns = grant.push.apns.as_ref().ok_or_else(|| {
        Failure::Request(
            "the manifest of this product has no push.apns, so it cannot send to APNs.".to_string(),
        )
    })?;
    if notice.device_token.is_empty()
        || notice.device_token.len() > 200
        || !notice.device_token.chars().all(|c| c.is_ascii_hexdigit())
    {
        return Err(Failure::Request(
            "device_token is the hex token that the app got from registerForRemoteNotifications."
                .to_string(),
        ));
    }
    let topic = match notice.push_type.as_str() {
        "alert" | "background" => apns.topic.clone(),
        "liveactivity" => format!("{}.push-type.liveactivity", apns.topic),
        other => {
            return Err(Failure::Request(format!(
                "push_type {other:?} is not one this relay sends. Use alert, background or liveactivity."
            )))
        }
    };
    let body = notice.payload.to_string();
    if !notice.payload.is_object() || body.len() > APNS_MAX_PAYLOAD {
        return Err(Failure::Request(format!(
            "payload is a JSON object of {APNS_MAX_PAYLOAD} bytes or fewer, and this one is {} bytes.",
            body.len()
        )));
    }
    let token = provider_token(apns, &apns_key(grant)?);
    let host = if notice.sandbox {
        APNS_SANDBOX
    } else {
        APNS_PRODUCTION
    };
    let mut builder = Request::post(format!("https://{host}/3/device/{}", notice.device_token))
        .header("authorization", format!("bearer {token}"))
        .header("apns-topic", topic)
        .header("apns-push-type", &notice.push_type);
    if let Some(priority) = notice.priority {
        builder = builder.header("apns-priority", priority.to_string());
    }
    if let Some(expiration) = notice.expiration {
        builder = builder.header("apns-expiration", expiration.to_string());
    }
    if let Some(collapse) = &notice.collapse_id {
        builder = builder.header("apns-collapse-id", collapse);
    }
    builder
        .body(Full::new(Bytes::from(body)))
        .map_err(|e| Failure::Request(format!("a header of the notice is not usable: {e}")))
}

pub async fn send_h2<I>(io: I, request: Request<Full<Bytes>>) -> Result<Outcome, String>
where
    I: hyper::rt::Read + hyper::rt::Write + Unpin + Send + 'static,
{
    let (sender, connection) = hyper::client::conn::http2::handshake(TokioExecutor::new(), io)
        .await
        .map_err(|e| e.to_string())?;
    tokio::spawn(connection);
    apns_outcome(sender, request).await
}

async fn apns_outcome(
    mut sender: SendRequest<Full<Bytes>>,
    request: Request<Full<Bytes>>,
) -> Result<Outcome, String> {
    let response = tokio::time::timeout(SEND_TIMEOUT, sender.send_request(request))
        .await
        .map_err(|_| "APNs did not answer in time".to_string())?
        .map_err(|e| e.to_string())?;
    let status = response.status();
    let body = response
        .into_body()
        .collect()
        .await
        .map(|b| b.to_bytes())
        .unwrap_or_default();
    let reason = serde_json::from_slice::<serde_json::Value>(&body)
        .ok()
        .and_then(|v| v["reason"].as_str().map(str::to_string))
        .unwrap_or_default();
    Ok(match status.as_u16() {
        200 => Outcome::Delivered,
        410 => Outcome::Gone(reason),
        400 if reason == "BadDeviceToken" => Outcome::Gone(reason),
        code => Outcome::Refused(code, reason),
    })
}

async fn apns_sender(host: &str, team: &str) -> Result<SendRequest<Full<Bytes>>, String> {
    static HELD: OnceLock<tokio::sync::Mutex<BTreeMap<String, SendRequest<Full<Bytes>>>>> =
        OnceLock::new();
    let mut held = HELD.get_or_init(Default::default).lock().await;
    let key = format!("{host}/{team}");
    if let Some(sender) = held.get(&key).filter(|s| !s.is_closed()) {
        return Ok(sender.clone());
    }
    let tcp = tokio::time::timeout(CONNECT_TIMEOUT, TcpStream::connect((host, 443)))
        .await
        .map_err(|_| format!("{host} did not answer in time"))?
        .map_err(|e| format!("{host} did not answer: {e}"))?;
    let mut config = (*crate::proxy::tls_config()).clone();
    config.alpn_protocols = vec![b"h2".to_vec()];
    let name = rustls::pki_types::ServerName::try_from(host.to_string())
        .map_err(|_| format!("{host:?} is not a DNS name for TLS"))?;
    let tls = tokio_rustls::TlsConnector::from(Arc::new(config))
        .connect(name, tcp)
        .await
        .map_err(|e| format!("the TLS handshake with {host} failed: {e}"))?;
    let (sender, connection) =
        hyper::client::conn::http2::handshake(TokioExecutor::new(), TokioIo::new(tls))
            .await
            .map_err(|e| format!("HTTP/2 with {host} failed: {e}"))?;
    tokio::spawn(connection);
    held.insert(key, sender.clone());
    Ok(sender)
}

pub fn web_push_request(
    grant: &Grant,
    notice: &WebPushNotice,
) -> Result<Request<Full<Bytes>>, Failure> {
    let web_push = grant.push.web_push.as_ref().ok_or_else(|| {
        Failure::Request(
            "the manifest of this product has no push.web_push, so it cannot send Web Push."
                .to_string(),
        )
    })?;
    if notice.payload.len() > WEB_PUSH_MAX_PAYLOAD {
        return Err(Failure::Request(format!(
            "payload is {} bytes. Send {WEB_PUSH_MAX_PAYLOAD} bytes or fewer.",
            notice.payload.len()
        )));
    }
    let endpoint: hyper::Uri = notice
        .subscription
        .endpoint
        .parse()
        .ok()
        .filter(|uri: &hyper::Uri| uri.scheme_str() == Some("https") && uri.host().is_some())
        .ok_or_else(|| Failure::Request("subscription.endpoint is the https address that pushManager.subscribe gave the browser.".to_string()))?;
    let keys = &notice.subscription.keys;
    let p256dh = base64_decode(&keys.p256dh, Alphabet::Url)
        .and_then(|bytes| p256::PublicKey::from_sec1_bytes(&bytes).ok());
    let auth = base64_decode(&keys.auth, Alphabet::Url).filter(|bytes| bytes.len() == 16);
    let (Some(p256dh), Some(auth)) = (p256dh, auth) else {
        return Err(Failure::Request(
            "subscription.keys holds p256dh and auth from the browser, each as unpadded base64url."
                .to_string(),
        ));
    };
    let urgency = notice.urgency.as_deref().unwrap_or("normal");
    if !matches!(urgency, "very-low" | "low" | "normal" | "high") {
        return Err(Failure::Request(
            "urgency is very-low, low, normal or high.".to_string(),
        ));
    }
    let key = vapid_key(grant)?;
    let audience = format!(
        "https://{}",
        endpoint.authority().map(|a| a.as_str()).unwrap_or("")
    );
    let token = es256_jwt(
        &serde_json::json!({ "typ": "JWT", "alg": "ES256" }),
        &serde_json::json!({ "aud": audience, "exp": now() + 12 * 60 * 60, "sub": web_push.subject }),
        &key,
    );
    let built = web_push_native::WebPushBuilder::new(
        endpoint,
        p256dh,
        web_push_native::Auth::clone_from_slice(&auth),
    )
    .with_valid_duration(Duration::from_secs(notice.ttl))
    .build(notice.payload.clone())
    .map_err(|e| Failure::Request(format!("the payload could not be encrypted: {e}")))?;
    let (mut parts, body) = built.into_parts();
    let header = |text: String| {
        text.parse()
            .map_err(|_| Failure::Request("a header of the notice is not usable.".to_string()))
    };
    parts.headers.insert(
        "authorization",
        header(format!("vapid t={token}, k={}", vapid_public(&key)))?,
    );
    parts
        .headers
        .insert("urgency", header(urgency.to_string())?);
    Ok(Request::from_parts(parts, Full::new(Bytes::from(body))))
}

async fn post_web_push(mut request: Request<Full<Bytes>>) -> Result<Outcome, String> {
    let uri = request.uri().clone();
    let host = uri.host().unwrap_or_default().to_string();
    let port = uri.port_u16().unwrap_or(443);
    let addrs: Vec<_> = tokio::net::lookup_host((host.as_str(), port))
        .await
        .map_err(|e| format!("could not resolve {host}: {e}"))?
        .collect();
    if addrs.is_empty()
        || addrs
            .iter()
            .any(|a| whelk_connectors::egress_guard::ip_is_blocked(a.ip()))
    {
        return Err(format!(
            "the push service {host} is not a public host, so the relay does not reach it."
        ));
    }
    let tcp = tokio::time::timeout(CONNECT_TIMEOUT, TcpStream::connect(addrs[0]))
        .await
        .map_err(|_| format!("{host} did not answer in time"))?
        .map_err(|e| format!("{host} did not answer: {e}"))?;
    let name = rustls::pki_types::ServerName::try_from(host.clone())
        .map_err(|_| format!("{host:?} is not a DNS name for TLS"))?;
    let tls = tokio_rustls::TlsConnector::from(crate::proxy::tls_config())
        .connect(name, tcp)
        .await
        .map_err(|e| format!("the TLS handshake with {host} failed: {e}"))?;
    let (mut sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(tls))
        .await
        .map_err(|e| e.to_string())?;
    tokio::spawn(connection);
    let authority = uri
        .authority()
        .map(|a| a.to_string())
        .unwrap_or(host.clone());
    *request.uri_mut() = uri
        .path_and_query()
        .map(|p| p.as_str())
        .unwrap_or("/")
        .parse()
        .map_err(|_| format!("the endpoint path of {host} is not usable"))?;
    request.headers_mut().insert(
        hyper::header::HOST,
        authority.parse().map_err(|_| "bad host".to_string())?,
    );
    let response = tokio::time::timeout(SEND_TIMEOUT, sender.send_request(request))
        .await
        .map_err(|_| format!("{host} did not answer in time"))?
        .map_err(|e| e.to_string())?;
    let status = response.status().as_u16();
    let body = response
        .into_body()
        .collect()
        .await
        .map(|b| b.to_bytes())
        .unwrap_or_default();
    let reason: String = String::from_utf8_lossy(&body).chars().take(200).collect();
    Ok(match status {
        200..=299 => Outcome::Delivered,
        404 | 410 => Outcome::Gone(reason),
        code => Outcome::Refused(code, reason),
    })
}

pub async fn relay(grant: &Grant, body: serde_json::Value) -> (StatusCode, serde_json::Value) {
    let notice: Notice = match serde_json::from_value(body) {
        Ok(notice) => notice,
        Err(e) => {
            return Failure::Request(format!(
                "send one of {{\"apns\": {{...}}}} or {{\"web_push\": {{...}}}}: {e}"
            ))
            .answer()
        }
    };
    let sent = match (&notice.apns, &notice.web_push) {
        (Some(apns), None) => send_apns(grant, apns).await,
        (None, Some(web_push)) => match web_push_request(grant, web_push) {
            Ok(request) => post_web_push(request).await.map_err(Failure::Unreachable),
            Err(failure) => Err(failure),
        },
        _ => Err(Failure::Request(
            "send exactly one of \"apns\" and \"web_push\".".to_string(),
        )),
    };
    match sent {
        Ok(outcome) => {
            crate::log_info!("product {} sent a push: {outcome:?}", grant.product);
            outcome.answer()
        }
        Err(failure) => failure.answer(),
    }
}

async fn send_apns(grant: &Grant, notice: &ApnsNotice) -> Result<Outcome, Failure> {
    let request = apns_request(grant, notice)?;
    let host = request.uri().host().unwrap_or_default().to_string();
    let team = grant
        .push
        .apns
        .as_ref()
        .map(|a| a.team_id.clone())
        .unwrap_or_default();
    let sender = apns_sender(&host, &team)
        .await
        .map_err(Failure::Unreachable)?;
    apns_outcome(sender, request)
        .await
        .map_err(Failure::Unreachable)
}

#[cfg(test)]
mod tests {
    use super::*;
    use p256::ecdsa::signature::Verifier;
    use p256::ecdsa::VerifyingKey;
    use p256::elliptic_curve::sec1::ToEncodedPoint;
    use p256::pkcs8::{EncodePrivateKey, LineEnding};

    struct Dir(PathBuf);

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn signing_key(seed: u8) -> SigningKey {
        SigningKey::from_slice(&[seed; 32]).unwrap()
    }

    fn grant(name: &str) -> (Grant, Dir) {
        let dir = std::env::temp_dir().join(format!("whelk-push-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let pem = signing_key(3).to_pkcs8_pem(LineEnding::LF).unwrap();
        let secrets = Secrets::of(&dir);
        secrets
            .set(APNS_KEY, &base64_encode(pem.as_bytes(), Alphabet::Standard))
            .unwrap();
        secrets
            .set(VAPID_KEY, &b64url(&signing_key(5).to_bytes()))
            .unwrap();
        let push = Push {
            apns: Some(Apns {
                team_id: "TEAM123456".into(),
                key_id: "KEY1234567".into(),
                topic: "com.example.app".into(),
            }),
            web_push: Some(WebPush {
                subject: "mailto:ops@example.com".into(),
            }),
        };
        let grant = Grant {
            product: name.to_string(),
            push,
            dir: dir.clone(),
        };
        (grant, Dir(dir))
    }

    fn verify(token: &str, key: &VerifyingKey) -> (serde_json::Value, serde_json::Value) {
        let (input, signature) = token.rsplit_once('.').unwrap();
        let signature =
            Signature::from_slice(&base64_decode(signature, Alphabet::Url).unwrap()).unwrap();
        key.verify(input.as_bytes(), &signature)
            .expect("the signature verifies");
        let (header, claims) = input.split_once('.').unwrap();
        let json = |part: &str| {
            serde_json::from_slice(&base64_decode(part, Alphabet::Url).unwrap()).unwrap()
        };
        (json(header), json(claims))
    }

    #[test]
    fn a_jwt_signed_with_one_key_does_not_verify_with_another() {
        let token = es256_jwt(
            &serde_json::json!({"alg": "ES256"}),
            &serde_json::json!({"iss": "x"}),
            &signing_key(1),
        );
        let (input, signature) = token.rsplit_once('.').unwrap();
        let signature =
            Signature::from_slice(&base64_decode(signature, Alphabet::Url).unwrap()).unwrap();
        assert!(signing_key(2)
            .verifying_key()
            .verify(input.as_bytes(), &signature)
            .is_err());
        verify(&token, signing_key(1).verifying_key());
    }

    #[test]
    fn a_manifest_needs_a_service_and_apple_ids() {
        let (grant, _dir) = grant("ids");
        assert!(grant.push.validate().is_ok());
        let mut push = grant.push.clone();
        push.apns.as_mut().unwrap().team_id = "team".into();
        assert!(push.validate().is_err());
        assert!(Push {
            apns: None,
            web_push: None
        }
        .validate()
        .is_err());
        assert_eq!(grant.push.secret_names(), [APNS_KEY, VAPID_KEY]);
    }

    #[tokio::test]
    async fn a_product_sends_apns_over_http2_with_a_token_from_the_stored_key() {
        let (grant, _dir) = grant("apns");
        let notice: ApnsNotice = serde_json::from_value(serde_json::json!({
            "device_token": "a1b2c3",
            "payload": {"aps": {"alert": "Your turn"}},
            "push_type": "liveactivity",
            "priority": 10,
        }))
        .unwrap();
        let request = apns_request(&grant, &notice).unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let seen: Arc<Mutex<Option<(String, hyper::HeaderMap, Bytes)>>> = Default::default();
        let record = seen.clone();
        tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let service = hyper::service::service_fn(move |req: Request<hyper::body::Incoming>| {
                let record = record.clone();
                async move {
                    let path = req.uri().path().to_string();
                    let headers = req.headers().clone();
                    let body = req.into_body().collect().await.unwrap().to_bytes();
                    *record.lock_recover() = Some((path, headers, body));
                    Ok::<_, hyper::Error>(hyper::Response::new(Full::new(Bytes::new())))
                }
            });
            let _ = hyper::server::conn::http2::Builder::new(TokioExecutor::new())
                .serve_connection(TokioIo::new(stream), service)
                .await;
        });
        let stream = TcpStream::connect(addr).await.unwrap();
        let outcome = send_h2(TokioIo::new(stream), request).await.unwrap();
        assert_eq!(outcome, Outcome::Delivered);
        let (path, headers, body) = seen.lock_recover().take().unwrap();
        assert_eq!(path, "/3/device/a1b2c3");
        assert_eq!(
            headers["apns-topic"],
            "com.example.app.push-type.liveactivity"
        );
        assert_eq!(headers["apns-push-type"], "liveactivity");
        assert_eq!(headers["apns-priority"], "10");
        assert_eq!(body, r#"{"aps":{"alert":"Your turn"}}"#);
        let token = headers["authorization"]
            .to_str()
            .unwrap()
            .strip_prefix("bearer ")
            .unwrap();
        let (header, claims) = verify(token, signing_key(3).verifying_key());
        assert_eq!(header["kid"], "KEY1234567");
        assert_eq!(claims["iss"], "TEAM123456");
    }

    #[tokio::test]
    async fn a_web_push_payload_decrypts_with_the_subscription_key_and_carries_vapid() {
        let (grant, _dir) = grant("web");
        let browser = p256::SecretKey::from_slice(&[9; 32]).unwrap();
        let auth = [4u8; 16];
        let notice: WebPushNotice = serde_json::from_value(serde_json::json!({
            "subscription": {
                "endpoint": "https://push.example.com/send/abc",
                "keys": {
                    "p256dh": b64url(browser.public_key().to_encoded_point(false).as_bytes()),
                    "auth": b64url(&auth),
                },
            },
            "payload": "{\"title\":\"Your turn\"}",
            "urgency": "high",
        }))
        .unwrap();
        let request = web_push_request(&grant, &notice).unwrap();
        assert_eq!(request.headers()["content-encoding"], "aes128gcm");
        assert_eq!(request.headers()["urgency"], "high");
        let vapid = request.headers()["authorization"]
            .to_str()
            .unwrap()
            .to_string();
        let body = request
            .into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes()
            .to_vec();
        let opened = web_push_native::decrypt(
            body,
            &browser,
            &web_push_native::Auth::clone_from_slice(&auth),
        )
        .unwrap();
        assert_eq!(opened, b"{\"title\":\"Your turn\"}");
        let (token, public) = vapid
            .strip_prefix("vapid t=")
            .unwrap()
            .split_once(", k=")
            .unwrap();
        assert_eq!(public, vapid_public(&signing_key(5)));
        let (_, claims) = verify(token, signing_key(5).verifying_key());
        assert_eq!(claims["aud"], "https://push.example.com");
        assert_eq!(claims["sub"], "mailto:ops@example.com");
    }

    #[tokio::test]
    async fn a_push_service_on_a_private_address_is_refused() {
        let request = Request::post("https://127.0.0.1/push")
            .body(Full::new(Bytes::new()))
            .unwrap();
        assert!(post_web_push(request)
            .await
            .unwrap_err()
            .contains("not a public host"));
    }

    #[test]
    fn a_missing_key_tells_the_operator_how_to_set_it() {
        let (mut grant, _dir) = grant("missing");
        grant.dir = grant.dir.join("nowhere");
        let Err(Failure::Unconfigured(why)) = vapid_key(&grant) else {
            panic!("a missing key must be unconfigured");
        };
        assert!(why.contains("whelk server secret set missing WHELK_SERVER_VAPID_KEY"));
    }
}
