use crate::lock::LockRecover;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeviceKind {
    #[default]
    Apns,
    UnifiedPush,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Device {
    pub token: String,
    #[serde(default)]
    pub kind: DeviceKind,
    #[serde(default)]
    pub bundle_id: String,
    #[serde(default)]
    pub registered_at: i64,
}

#[derive(Clone)]
pub struct DeviceRegistry {
    path: PathBuf,
    lock: Arc<Mutex<()>>,
}

impl DeviceRegistry {
    pub fn from_env() -> Self {
        let path = std::env::var("WHELK_PUSH_DEVICES_PATH")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(default_path);
        DeviceRegistry::with_path(path)
    }

    pub fn with_path(path: impl Into<PathBuf>) -> Self {
        DeviceRegistry {
            path: path.into(),
            lock: Arc::new(Mutex::new(())),
        }
    }

    pub fn devices(&self) -> Vec<Device> {
        let _guard = self.lock.lock_recover();
        self.load()
    }

    pub fn register(&self, token: &str, bundle_id: &str, now: i64) {
        self.register_kind(token, bundle_id, DeviceKind::Apns, now)
    }

    pub fn register_kind(&self, token: &str, bundle_id: &str, kind: DeviceKind, now: i64) {
        let _guard = self.lock.lock_recover();
        let mut devices = self.load();
        if let Some(existing) = devices.iter_mut().find(|d| d.token == token) {
            existing.bundle_id = bundle_id.to_string();
            existing.registered_at = now;
            existing.kind = kind;
        } else {
            devices.push(Device {
                token: token.to_string(),
                kind,
                bundle_id: bundle_id.to_string(),
                registered_at: now,
            });
        }
        self.save(&devices);
    }

    pub fn unregister(&self, token: &str) -> bool {
        let _guard = self.lock.lock_recover();
        let mut devices = self.load();
        let before = devices.len();
        devices.retain(|d| d.token != token);
        let removed = devices.len() != before;
        if removed {
            self.save(&devices);
        }
        removed
    }

    fn load(&self) -> Vec<Device> {
        std::fs::read_to_string(&self.path)
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default()
    }

    fn save(&self, devices: &[Device]) {
        // A UnifiedPush endpoint is the capability to wake that phone, and an
        // APNs token is one half of the same. Neither is for another account
        // on this machine to read.
        if let Ok(json) = serde_json::to_string_pretty(devices) {
            let _ = crate::licensing::write_private(&self.path, &json);
        }
    }
}

fn default_path() -> PathBuf {
    std::env::var("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("."))
        .join(".whelk")
        .join("push-devices.json")
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WakeRequest {
    pub tokens: Vec<String>,
    pub event_id: String,
    pub expires_in: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelayConfig {
    pub url: String,
    pub token: Option<String>,
}

impl RelayConfig {
    pub fn from_env() -> Option<Self> {
        let url = std::env::var("WHELK_PUSH_RELAY_URL")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())?;
        let token = std::env::var("WHELK_PUSH_RELAY_TOKEN")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let Some(token) = token else {
            crate::log_warn!(
                "WHELK_PUSH_RELAY_URL is set but WHELK_PUSH_RELAY_TOKEN is not, so wake \
                 pushes are OFF. A relay refuses an unauthenticated wake, so setting only \
                 the URL would send a push on every parked question and have every one \
                 rejected. Set the token, or unset the URL to silence this."
            );
            return None;
        };
        Some(RelayConfig {
            url,
            token: Some(token),
        })
    }
}

pub const RELAY_TIMEOUT: Duration = Duration::from_secs(10);

fn hand_config(child: &mut std::process::Child, config: &str) -> std::io::Result<()> {
    use std::io::Write;
    let Some(mut stdin) = child.stdin.take() else {
        return Ok(());
    };
    match stdin.write_all(config.as_bytes()) {
        Err(e) if e.kind() == std::io::ErrorKind::BrokenPipe => Ok(()),
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_unifiedpush_endpoint_must_be_https_on_a_public_host() {
        assert!(validate_unifiedpush_endpoint("http://ntfy.example/topic").is_err());
        assert!(
            validate_unifiedpush_endpoint("https://127.0.0.1/topic").is_err(),
            "loopback would make this server beacon at itself"
        );
        assert!(
            validate_unifiedpush_endpoint("https://10.0.0.7/topic").is_err(),
            "a private address would make this server beacon at the LAN"
        );
        assert!(validate_unifiedpush_endpoint("https://93.184.216.34/topic").is_ok());
        assert!(validate_unifiedpush_endpoint("not a url").is_err());
    }

    #[test]
    fn a_device_written_before_kinds_existed_reads_as_apns() {
        let legacy = r#"[{"token":"abc","bundle_id":"app.whelk.Whelk","registered_at":1}]"#;
        let devices: Vec<Device> = serde_json::from_str(legacy).expect("legacy JSON must parse");
        assert_eq!(devices.len(), 1);
        assert_eq!(devices[0].kind, DeviceKind::Apns);
    }

    #[test]
    fn a_unified_push_endpoint_round_trips() {
        let device = Device {
            token: "https://ntfy.example/whelk-abc".into(),
            kind: DeviceKind::UnifiedPush,
            bundle_id: String::new(),
            registered_at: 7,
        };
        let json = serde_json::to_string(&device).expect("serializes");
        assert!(
            json.contains("unified_push"),
            "kind is snake_case on the wire: {json}"
        );
        let back: Device = serde_json::from_str(&json).expect("deserializes");
        assert_eq!(back, device);
    }

    #[test]
    fn both_kinds_coexist_in_one_registry() {
        let (registry, _guard) = registry();
        registry.register("apns-token", "app.whelk.Whelk", 1);
        registry.register_kind(
            "https://ntfy.example/whelk-abc",
            "",
            DeviceKind::UnifiedPush,
            2,
        );

        let devices = registry.devices();
        assert_eq!(devices.len(), 2);
        assert_eq!(
            devices
                .iter()
                .filter(|d| d.kind == DeviceKind::UnifiedPush)
                .count(),
            1
        );
        assert_eq!(
            devices
                .iter()
                .filter(|d| d.kind == DeviceKind::Apns)
                .count(),
            1
        );
    }

    #[test]
    fn re_registering_an_endpoint_is_idempotent() {
        let (registry, _guard) = registry();
        let endpoint = "https://ntfy.example/whelk-abc";
        registry.register_kind(endpoint, "", DeviceKind::UnifiedPush, 1);
        registry.register_kind(endpoint, "", DeviceKind::UnifiedPush, 2);
        assert_eq!(registry.devices().len(), 1);
        assert_eq!(registry.devices()[0].registered_at, 2);
    }

    #[test]
    fn unregistering_an_endpoint_removes_it() {
        let (registry, _guard) = registry();
        let endpoint = "https://ntfy.example/whelk-abc";
        registry.register_kind(endpoint, "", DeviceKind::UnifiedPush, 1);
        assert!(registry.unregister(endpoint));
        assert!(registry.devices().is_empty());
    }

    struct TempFile(PathBuf);
    impl Drop for TempFile {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    fn registry() -> (DeviceRegistry, TempFile) {
        use std::sync::atomic::{AtomicU32, Ordering};
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let path = std::env::temp_dir().join(format!(
            "whelk-push-test-{}-{}.json",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = std::fs::remove_file(&path);
        (DeviceRegistry::with_path(&path), TempFile(path))
    }

    #[test]
    fn a_hub_with_no_relay_still_wakes_a_unifiedpush_device() {
        use std::io::Read;
        use std::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").expect("bind a local endpoint");
        let endpoint = format!("http://{}/push", listener.local_addr().unwrap());

        let (registry, _guard) = registry();
        registry.register_kind(&endpoint, "", DeviceKind::UnifiedPush, 1);

        let received = std::thread::spawn(move || {
            listener
                .incoming()
                .next()
                .and_then(|stream| {
                    let mut stream = stream.ok()?;
                    let mut buffer = [0u8; 256];
                    let read = stream.read(&mut buffer).ok()?;
                    Some(String::from_utf8_lossy(&buffer[..read]).to_string())
                })
                .unwrap_or_default()
        });

        let runtime = tokio::runtime::Runtime::new().expect("a runtime");
        runtime.block_on(async {
            waker(registry.clone(), None)(60);
            tokio::time::sleep(std::time::Duration::from_millis(1_500)).await;
        });

        let request = received.join().expect("the listener thread");
        assert!(
            request.starts_with("POST /push"),
            "a relayless hub must still POST the wake; got {request:?}"
        );
    }

    #[test]
    fn a_missing_file_is_an_empty_registry() {
        let (registry, _dir) = registry();
        assert!(registry.devices().is_empty());
    }

    #[test]
    fn registering_persists() {
        let (registry, _dir) = registry();
        registry.register("abc123", "app.whelk.Whelk", 1_700_000_000);
        let devices = registry.devices();
        assert_eq!(devices.len(), 1);
        assert_eq!(devices[0].token, "abc123");
        assert_eq!(devices[0].bundle_id, "app.whelk.Whelk");
    }

    #[test]
    fn re_registering_refreshes_rather_than_duplicating() {
        let (registry, _dir) = registry();
        registry.register("abc123", "app.whelk.Whelk", 1);
        registry.register("abc123", "app.whelk.Whelk.beta", 2);
        let devices = registry.devices();
        assert_eq!(devices.len(), 1);
        assert_eq!(devices[0].bundle_id, "app.whelk.Whelk.beta");
        assert_eq!(devices[0].registered_at, 2);
    }

    #[test]
    fn unregistering_actually_removes() {
        let (registry, _dir) = registry();
        registry.register("abc123", "app.whelk.Whelk", 1);
        assert!(registry.unregister("abc123"));
        assert!(registry.devices().is_empty());
    }

    #[test]
    fn unregistering_an_unknown_token_is_not_an_error() {
        let (registry, _dir) = registry();
        assert!(!registry.unregister("never-seen"));
    }

    #[test]
    fn several_devices_coexist() {
        let (registry, _dir) = registry();
        registry.register("phone", "app.whelk.Whelk", 1);
        registry.register("pad", "app.whelk.Whelk", 2);
        assert_eq!(registry.devices().len(), 2);
        registry.unregister("phone");
        assert_eq!(registry.devices()[0].token, "pad");
    }

    #[test]
    fn a_corrupt_file_reads_as_empty_rather_than_panicking() {
        let (registry, guard) = registry();
        std::fs::write(&guard.0, "{ not json").unwrap();
        assert!(registry.devices().is_empty());
        registry.register("abc", "app.whelk.Whelk", 1);
        assert_eq!(registry.devices().len(), 1);
    }

    #[test]
    fn a_wake_carries_no_content() {
        let wake = WakeRequest {
            tokens: vec!["abc".into()],
            event_id: "opaque-1".into(),
            expires_in: 300,
        };
        let json = serde_json::to_value(&wake).unwrap();
        let mut keys: Vec<&str> = json
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        keys.sort_unstable();
        assert_eq!(keys, ["event_id", "expires_in", "tokens"]);
    }
}

pub fn waker(registry: DeviceRegistry, relay: Option<RelayConfig>) -> impl Fn(u64) + Send + Sync {
    move |expires_in| {
        let registry = registry.clone();
        let relay = relay.clone();
        tokio::spawn(async move {
            let devices = registry.devices();
            let (unified, apns): (Vec<Device>, Vec<Device>) = devices
                .into_iter()
                .partition(|d| d.kind == DeviceKind::UnifiedPush);

            if !unified.is_empty() {
                let endpoints: Vec<String> = unified.into_iter().map(|d| d.token).collect();
                let expires = expires_in;
                let registry = registry.clone();
                tokio::task::spawn_blocking(move || {
                    for endpoint in endpoints {
                        if let Ok(WakeDelivery::Dead) = send_unified_wake(&endpoint, expires) {
                            registry.unregister(&endpoint);
                        }
                    }
                });
            }

            let Some(relay) = relay else {
                return;
            };
            let tokens: Vec<String> = apns.into_iter().map(|d| d.token).collect();
            if tokens.is_empty() {
                return;
            }
            let wake = WakeRequest {
                tokens,
                event_id: opaque_id(),
                expires_in,
            };
            let outcome = tokio::task::spawn_blocking(move || send_wake(&relay, &wake)).await;
            if let Ok(Ok(retired)) = outcome {
                for token in retired {
                    registry.unregister(&token);
                }
            }
        });
    }
}

/// Whether a UnifiedPush endpoint may be stored. The server will POST to it
/// on a timer a member controls, so it has to be an https address on a
/// public host: anything else is a way to make this server beacon at the
/// LAN, at loopback, or over cleartext.
pub fn validate_unifiedpush_endpoint(endpoint: &str) -> Result<(), String> {
    if !endpoint.starts_with("https://") {
        return Err(format!(
            "endpoint must be an https address; `{endpoint}` is not. A distributor's endpoint is always https."
        ));
    }
    let target = whelk_connectors::egress_guard::parse_http_url(endpoint)?;
    whelk_connectors::egress_guard::validated_addr(&target.host, target.port)
        .map(|_| ())
        .map_err(|why| format!("endpoint refused: {why}"))
}

fn opaque_id() -> String {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let mut hasher = DefaultHasher::new();
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or_default()
        .hash(&mut hasher);
    COUNTER.fetch_add(1, Ordering::Relaxed).hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

fn send_unified_wake(endpoint: &str, expires_in: u64) -> Result<WakeDelivery, String> {
    use std::process::Stdio;

    let body = serde_json::json!({
        "event_id": opaque_id(),
        "expires_in": expires_in,
    })
    .to_string();

    // The endpoint is the capability to wake that phone (server-api.md §5.9), so
    // it goes to curl on stdin as config, never on argv where any process on
    // this machine can read it mid-call.
    let config = format!(
        "silent\nshow-error\nmax-time = {}\nwrite-out = \"%{{http_code}}\"\noutput = \"/dev/null\"\nrequest = \"POST\"\nheader = \"Content-Type: application/json\"\nproto = \"=https,http\"\nurl = \"{}\"\ndata = \"{}\"\n",
        RELAY_TIMEOUT.as_secs(),
        crate::oauth::revoke::curl_quote(endpoint),
        crate::oauth::revoke::curl_quote(&body),
    );
    let mut child = whelk_connectors::child_env::command("curl")
        .args(["--config", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("could not run curl: {e}"))?;

    hand_config(&mut child, &config)
        .map_err(|e| format!("could not write the wake request: {e}"))?;
    let output = child
        .wait_with_output()
        .map_err(|e| format!("curl did not finish: {e}"))?;
    let status = String::from_utf8_lossy(&output.stdout).trim().to_string();
    Ok(WakeDelivery::from_status(&status))
}

/// What a UnifiedPush endpoint's answer means for the device behind it. Only
/// a 2xx is a delivered wake; 404 and 410 retire the endpoint; anything else
/// (a 500, a captive portal's 200-less answer, a timeout's empty status) is
/// the endpoint having a bad moment, and it is kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WakeDelivery {
    Delivered,
    Dead,
    Transient,
}

impl WakeDelivery {
    pub fn from_status(status: &str) -> Self {
        match status {
            "404" | "410" => WakeDelivery::Dead,
            code if code.len() == 3 && code.starts_with('2') => WakeDelivery::Delivered,
            _ => WakeDelivery::Transient,
        }
    }
}

#[cfg(test)]
mod delivery_tests {
    use super::WakeDelivery;

    #[test]
    fn only_a_2xx_is_delivered_and_only_gone_retires() {
        assert_eq!(WakeDelivery::from_status("201"), WakeDelivery::Delivered);
        assert_eq!(WakeDelivery::from_status("404"), WakeDelivery::Dead);
        assert_eq!(WakeDelivery::from_status("410"), WakeDelivery::Dead);
        assert_eq!(WakeDelivery::from_status("500"), WakeDelivery::Transient);
        assert_eq!(WakeDelivery::from_status(""), WakeDelivery::Transient);
        assert_eq!(WakeDelivery::from_status("000"), WakeDelivery::Transient);
    }
}

fn send_wake(relay: &RelayConfig, wake: &WakeRequest) -> Result<Vec<String>, String> {
    use std::process::Stdio;

    let body = serde_json::to_string(wake).map_err(|e| e.to_string())?;
    // The relay bearer is a shared secret (server-api.md §5.9). It reaches curl
    // as a config line on stdin, never as an argv header any process on this
    // machine can read mid-call — the invariant server.env.example states.
    let mut config = format!(
        "silent\nshow-error\nfail\nmax-time = {}\nrequest = \"POST\"\nheader = \"content-type: application/json\"\n",
        RELAY_TIMEOUT.as_secs()
    );
    if let Some(token) = &relay.token {
        config.push_str(&format!(
            "header = \"authorization: Bearer {}\"\n",
            crate::oauth::revoke::curl_quote(token)
        ));
    }
    config.push_str(&format!(
        "url = \"{}\"\ndata = \"{}\"\n",
        crate::oauth::revoke::curl_quote(&relay.url),
        crate::oauth::revoke::curl_quote(&body)
    ));
    let mut child = whelk_connectors::child_env::command("curl")
        .args(["--config", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("could not run curl: {e}"))?;
    hand_config(&mut child, &config).map_err(|e| e.to_string())?;
    let output = child.wait_with_output().map_err(|e| e.to_string())?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_string());
    }
    Ok(retired_tokens(&output.stdout))
}

fn retired_tokens(body: &[u8]) -> Vec<String> {
    serde_json::from_slice::<serde_json::Value>(body)
        .ok()
        .and_then(|v| v.get("unregistered").cloned())
        .and_then(|v| v.as_array().cloned())
        .map(|items| {
            items
                .iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod relay_response_tests {
    use super::*;

    #[test]
    fn retired_tokens_are_read_back() {
        let body = br#"{"sent":2,"unregistered":["dead1","dead2"]}"#;
        assert_eq!(retired_tokens(body), ["dead1", "dead2"]);
    }

    #[test]
    fn a_clean_send_retires_nothing() {
        assert!(retired_tokens(br#"{"sent":2,"unregistered":[]}"#).is_empty());
    }

    #[test]
    fn an_unexpected_response_leaves_the_registry_alone() {
        assert!(retired_tokens(b"not json").is_empty());
        assert!(retired_tokens(br#"{"unregistered":"all of them"}"#).is_empty());
        assert!(retired_tokens(br#"{}"#).is_empty());
    }
}
