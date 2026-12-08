#![allow(dead_code)]

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use whelk_core::seat::{mint_org_license, public_key_hex_for_seed, OrgLicense};
use whelk_server::config::HubConfig;
use whelk_server::enterprise::{module_signature_message, signature_path, Status};
use whelk_server::http::AppState;
use whelk_server::session::SessionStore;

pub const TOKEN: &str = "enterprise-test-token";

pub fn seed_hex(seed: u8) -> String {
    format!("{seed:02x}").repeat(32)
}

pub fn public_hex(seed: u8) -> String {
    public_key_hex_for_seed(&seed_hex(seed)).expect("a seed has a public key")
}

pub fn test_roots(seed: u8) -> Vec<(String, String)> {
    vec![(String::new(), public_hex(seed))]
}

pub fn license(root_seed: u8, features: &[&str]) -> String {
    let claims = OrgLicense {
        org: "acme".into(),
        tier: "enterprise".into(),
        seats: 5,
        features: features.iter().map(|it| it.to_string()).collect(),
        sub_key: public_hex(9),
        iat: 100,
        nbf: 0,
        exp: 4_000_000_000,
        kid: String::new(),
    };
    mint_org_license(&seed_hex(root_seed), &claims).expect("a test license mints")
}

pub fn sign(module: &Path, key_seed: u8, kid: &str) {
    let bytes = std::fs::read(module).expect("the module reads");
    let seed: Vec<u8> = (0..32).map(|_| key_seed).collect();
    let pair =
        ring::signature::Ed25519KeyPair::from_seed_unchecked(&seed).expect("a seed is a key");
    let signature = pair.sign(&module_signature_message(&bytes));
    let detached = serde_json::json!({
        "kid": kid,
        "signature": whelk_core::signature::encode_base64_url(signature.as_ref()),
    });
    std::fs::write(signature_path(module), detached.to_string()).expect("the signature writes");
}

pub fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "whelk-enterprise-{}-{name}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

pub fn fake_module(dir: &Path, version: u64) -> PathBuf {
    module_script(dir, version, "")
}

pub fn deaf_module(dir: &Path) -> PathBuf {
    module_script(dir, 1, "sleep 3600 </dev/null >/dev/null 2>&1\n")
}

fn module_script(dir: &Path, version: u64, after_hello: &str) -> PathBuf {
    let body = whelk_core::signature::encode_base64_url(br#"{"from":"module"}"#);
    let dir_text = dir.display();
    let script = format!(
        r#"#!/bin/sh
read hello
printf '%s\n' "$hello" > '{dir_text}/hello.json'
printf '{{"type":"hello","version":{version}}}\n'
{after_hello}while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9][0-9]*\).*/\1/p')
  case "$line" in
    *'"type":"sign_on"'*) printf '%s\n' "$line" >> '{dir_text}/signons.jsonl' ;;
  esac
  case "$line" in
    *'"type":"event"'*) printf '%s\n' "$line" >> '{dir_text}/events.jsonl' ;;
    *'"path":"/enterprise/die"'*) exit 3 ;;
    *'"path":"/enterprise/policy"'*)
      if [ -f '{dir_text}/policy.b64' ]; then
        printf '{{"id":%s,"status":200,"headers":[["content-type","application/json"]],"body":"%s"}}\n' "$id" "$(cat '{dir_text}/policy.b64')"
      else
        printf '{{"id":%s,"status":404,"headers":[],"body":""}}\n' "$id"
      fi ;;
    *'"credential":"sso-alice"'*) printf '{{"id":%s,"subject":"alice"}}\n' "$id" ;;
    *'"credential":"sso-slow"'*) sleep 20 </dev/null >/dev/null 2>&1; printf '{{"id":%s,"subject":"alice"}}\n' "$id" ;;
    *'"type":"sign_on"'*) printf '{{"id":%s,"subject":null}}\n' "$id" ;;
    *) printf '{{"id":%s,"status":200,"headers":[["content-type","application/json"]],"body":"%s"}}\n' "$id" '{body}' ;;
  esac
done
"#
    );
    let path = dir.join("enterprise-module");
    std::fs::write(&path, script).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    path
}

pub fn serve_policy(dir: &Path, signed: &str) {
    let encoded = whelk_core::signature::encode_base64_url(signed.as_bytes());
    std::fs::write(dir.join("policy.b64"), encoded).unwrap();
}

pub fn licensing_file(dir: &Path, license: &str) -> PathBuf {
    let path = dir.join("licensing.json");
    let state = serde_json::json!({ "license": license });
    std::fs::write(&path, state.to_string()).unwrap();
    path
}

pub fn licensing_file_with_roster(dir: &Path, license: &str, roster: serde_json::Value) -> PathBuf {
    let path = dir.join("licensing.json");
    let state = serde_json::json!({ "license": license, "roster": roster });
    std::fs::write(&path, state.to_string()).unwrap();
    path
}

pub async fn events_until(dir: &Path, done: impl Fn(&str) -> bool) -> String {
    let mut events = String::new();
    for _ in 0..200 {
        events = std::fs::read_to_string(dir.join("events.jsonl")).unwrap_or_default();
        if done(&events) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    events
}

pub async fn spawn_hub(licensing: PathBuf) -> (SocketAddr, Arc<AppState>) {
    let opened = whelk_server::licensing::Licensing::open(licensing.clone());
    spawn_hub_with(licensing, opened).await
}

pub async fn spawn_hub_trusting(
    licensing: PathBuf,
    roots: Vec<(String, String)>,
) -> (SocketAddr, Arc<AppState>) {
    let opened = whelk_server::licensing::Licensing::open_with_roots(licensing.clone(), roots);
    spawn_hub_with(licensing, opened).await
}

async fn spawn_hub_with(
    licensing: PathBuf,
    opened: whelk_server::licensing::Licensing,
) -> (SocketAddr, Arc<AppState>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let dir = licensing.parent().unwrap().to_path_buf();
    let state = Arc::new(AppState {
        config: HubConfig {
            bind: addr,
            token: TOKEN.to_string(),
            max_concurrent_turns: 2,
        },
        sessions: SessionStore::new(),
        model_host: Default::default(),
        products: Default::default(),
        ingress: Default::default(),
        work_root: std::env::temp_dir().join(format!(
            "whelk-test-work-{}-{}",
            std::process::id(),
            addr.port()
        )),
        mcp_servers: Default::default(),
        push_devices: whelk_server::push::DeviceRegistry::with_path(dir.join("devices.json")),
        push_relay: None,
        turn_semaphore: Arc::new(tokio::sync::Semaphore::new(2)),
        token_store: whelk_server::oauth::store::TokenStore::with_service(format!(
            "whelk-server-enterprise-test-{}-{}",
            std::process::id(),
            addr.port()
        )),
        auth_flows: Arc::new(tokio::sync::Semaphore::new(
            whelk_server::http::MAX_INFLIGHT_AUTH_FLOWS,
        )),
        oauth: Default::default(),
        picker: None,
        decision_audit: whelk_server::decision_audit::DecisionAudit::default(),
        gateway_pool: whelk_server::gateway_pool::GatewayPool::new(),
        plugin_manager: whelk_server::plugin_manager::PluginManager::new(),
        proxy: whelk_server::proxy::ProxyState::new(Default::default()),
        pick_tickets: whelk_server::oauth::picker::TicketStore::new(),
        overlay_peers: whelk_server::overlay::PeerRegistry::with_path(dir.join("overlay.json")),
        overlay: whelk_server::config::OverlayConfig {
            enabled: false,
            endpoint: String::new(),
            public_key: String::new(),
            interface: "wg-test".to_string(),
            reach: "solo".to_string(),
            listen_port: 51820,
            manage_interface: false,
        },
        overlay_device: Arc::new(whelk_server::overlay::WgCommand),
        licensing: opened,
        picked_files: whelk_server::oauth::picker::PickedFileStore::with_path(
            dir.join("picks.json"),
        ),
        gateway: whelk_server::config::GatewayConfig {
            tools: None,
            enabled: true,
            connectors: vec![],
            workspace: dir.clone(),
            skills_dir: std::env::temp_dir(),
            work: false,
        },
        partner_rate: whelk_server::http::PartnerRate::default(),
        env_report: Default::default(),
        model_pulls: Default::default(),
        sync_store: whelk_server::sync_store::SyncStore::with_root(dir.join("sync")),
        sync_links: Default::default(),
        enterprise: Default::default(),
    });
    tokio::spawn(whelk_server::serve(state.clone(), listener));
    (addr, state)
}

pub async fn request(
    addr: SocketAddr,
    method: &str,
    path: &str,
    bearer: Option<&str>,
    body: &str,
) -> (u16, String) {
    let mut stream = TcpStream::connect(addr).await.unwrap();
    let auth = bearer
        .map(|token| format!("Authorization: Bearer {token}\r\n"))
        .unwrap_or_default();
    let head = format!(
        "{method} {path} HTTP/1.1\r\nHost: {addr}\r\n{auth}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(head.as_bytes()).await.unwrap();
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).await.unwrap();
    let text = String::from_utf8_lossy(&raw).to_string();
    let status = text
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse().ok())
        .unwrap_or(0);
    let body = text
        .split_once("\r\n\r\n")
        .map(|(_, body)| body.to_string())
        .unwrap_or_default();
    (status, body)
}

pub async fn settle(state: &AppState) -> Status {
    for _ in 0..200 {
        let status = state.enterprise.status();
        if status != Status::Starting {
            return status;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    state.enterprise.status()
}

pub async fn wait_for(state: &AppState, wanted: Status) -> bool {
    for _ in 0..400 {
        if state.enterprise.status() == wanted {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    false
}
