use std::convert::Infallible;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use bytes::Bytes;
use http_body_util::{BodyExt, Full, StreamBody};
use hyper::body::{Frame, Incoming};
use hyper::service::service_fn;
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use serde_json::{json, Value};
use std::time::Duration;
use tokio::net::{TcpListener, TcpStream};
use tokio_stream::wrappers::UnboundedReceiverStream;
use whelk_core::event::SessionEvent;
use whelk_core::sse::SseParser;
use whelk_server::config::HubConfig;
use whelk_server::http::AppState;
use whelk_server::lock::LockRecover;
use whelk_server::session::SessionStore;

const TOKEN: &str = "test-token";
const WHERE_REDIRECT_PORT: u16 = 41999;

fn canned_completion() -> String {
    [
        r#"data: {"model":"test-model","choices":[{"index":0,"delta":{"role":"assistant","content":"Hello"}}]}"#,
        r#"data: {"choices":[{"index":0,"delta":{"content":", world"}}]}"#,
        r#"data: {"choices":[{"index":0,"delta":{},"finish_reason":"stop"}]}"#,
        r#"data: {"choices":[],"usage":{"prompt_tokens":5,"completion_tokens":2,"total_tokens":7}}"#,
        "data: [DONE]",
    ]
    .join("\n\n")
        + "\n\n"
}

async fn spawn_fake_model(body: String) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                break;
            };
            let io = TokioIo::new(stream);
            let body = body.clone();
            tokio::spawn(async move {
                let service = service_fn(move |_req: Request<Incoming>| {
                    let body = body.clone();
                    async move {
                        let resp = Response::builder()
                            .status(200)
                            .header("content-type", "text/event-stream")
                            .body(Full::new(Bytes::from(body)))
                            .unwrap();
                        Ok::<_, Infallible>(resp)
                    }
                });
                let _ = hyper::server::conn::http1::Builder::new()
                    .serve_connection(io, service)
                    .await;
            });
        }
    });
    format!("http://{addr}")
}

async fn spawn_slow_fake_model(frames: Vec<String>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                break;
            };
            let io = TokioIo::new(stream);
            let frames = frames.clone();
            tokio::spawn(async move {
                let service = service_fn(move |req: Request<Incoming>| {
                    let frames = frames.clone();
                    async move {
                        if req.method() == Method::GET {
                            return Ok::<_, Infallible>(
                                Response::builder()
                                    .status(404)
                                    .body(
                                        Full::new(Bytes::new())
                                            .map_err(|never| match never {})
                                            .boxed(),
                                    )
                                    .unwrap(),
                            );
                        }
                        let (tx, rx) = tokio::sync::mpsc::unbounded_channel::<
                            Result<Frame<Bytes>, std::io::Error>,
                        >();
                        tokio::spawn(async move {
                            for f in frames {
                                if tx.send(Ok(Frame::data(Bytes::from(f)))).is_err() {
                                    return;
                                }
                                tokio::time::sleep(Duration::from_millis(20)).await;
                            }
                            while tx.send(Ok(Frame::data(Bytes::from(": ka\n\n")))).is_ok() {
                                tokio::time::sleep(Duration::from_millis(20)).await;
                            }
                        });
                        let body = StreamBody::new(UnboundedReceiverStream::new(rx)).boxed();
                        Ok::<_, Infallible>(
                            Response::builder()
                                .status(200)
                                .header("content-type", "text/event-stream")
                                .body(body)
                                .unwrap(),
                        )
                    }
                });
                let _ = hyper::server::conn::http1::Builder::new()
                    .serve_connection(io, service)
                    .await;
            });
        }
    });
    format!("http://{addr}")
}

async fn spawn_blackhole_model() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                break;
            };
            tokio::spawn(async move {
                let _held = stream;
                std::future::pending::<()>().await;
            });
        }
    });
    format!("http://{addr}")
}

async fn spawn_capturing_model(
    responses: Vec<String>,
) -> (String, Arc<std::sync::Mutex<Vec<Value>>>) {
    let captured = Arc::new(std::sync::Mutex::new(Vec::new()));
    let queue = Arc::new(std::sync::Mutex::new(
        responses
            .into_iter()
            .collect::<std::collections::VecDeque<String>>(),
    ));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let cap = captured.clone();
    tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                break;
            };
            let io = TokioIo::new(stream);
            let cap = cap.clone();
            let queue = queue.clone();
            tokio::spawn(async move {
                let service = service_fn(move |req: Request<Incoming>| {
                    let cap = cap.clone();
                    let queue = queue.clone();
                    async move {
                        if req.uri().path().ends_with("/api/v0/models/text-only") {
                            return Ok::<_, Infallible>(
                                Response::builder()
                                    .status(200)
                                    .body(Full::new(Bytes::from(r#"{"type":"llm"}"#)))
                                    .unwrap(),
                            );
                        }
                        if req.method() == Method::POST
                            && !req.uri().path().ends_with("/chat/completions")
                            || req.method() == Method::GET && !req.uri().path().ends_with("/models")
                        {
                            return Ok::<_, Infallible>(
                                Response::builder()
                                    .status(404)
                                    .body(Full::new(Bytes::new()))
                                    .unwrap(),
                            );
                        }
                        let bytes = req.into_body().collect().await.unwrap().to_bytes();
                        if let Ok(sent) = serde_json::from_slice::<Value>(&bytes) {
                            if sent["stream"] == json!(false) {
                                return Ok::<_, Infallible>(
                                    Response::builder()
                                        .status(200)
                                        .body(Full::new(Bytes::from("{}")))
                                        .unwrap(),
                                );
                            }
                            cap.lock_recover().push(sent);
                        }
                        let body = queue.lock_recover().pop_front().unwrap_or_default();
                        Ok::<_, Infallible>(
                            Response::builder()
                                .status(200)
                                .header("content-type", "text/event-stream")
                                .body(Full::new(Bytes::from(body)))
                                .unwrap(),
                        )
                    }
                });
                let _ = hyper::server::conn::http1::Builder::new()
                    .serve_connection(io, service)
                    .await;
            });
        }
    });
    (format!("http://{addr}"), captured)
}

async fn spawn_hub(max_concurrent_turns: usize) -> SocketAddr {
    spawn_hub_with_oauth(
        max_concurrent_turns,
        whelk_server::oauth::provider::OAuthConfig::from_env(),
    )
    .await
}

async fn spawn_hub_with_oauth(
    max_concurrent_turns: usize,
    oauth: whelk_server::oauth::provider::OAuthConfig,
) -> SocketAddr {
    spawn_hub_with_oauth_flows(max_concurrent_turns, oauth)
        .await
        .0
}

async fn spawn_hub_with_device(
    device: std::sync::Arc<dyn whelk_server::overlay::WireGuardDevice>,
) -> SocketAddr {
    spawn_hub_with_oauth_flows_on(
        4,
        whelk_server::oauth::provider::OAuthConfig::from_env(),
        device,
        Default::default(),
    )
    .await
    .0
}

async fn spawn_hub_with_products(products: whelk_server::products::Products) -> SocketAddr {
    spawn_hub_with_oauth_flows_on(
        4,
        whelk_server::oauth::provider::OAuthConfig::from_env(),
        std::sync::Arc::new(NoDevice),
        products,
    )
    .await
    .0
}

async fn spawn_hub_with_oauth_flows(
    max_concurrent_turns: usize,
    oauth: whelk_server::oauth::provider::OAuthConfig,
) -> (SocketAddr, Arc<tokio::sync::Semaphore>) {
    spawn_hub_with_oauth_flows_on(
        max_concurrent_turns,
        oauth,
        std::sync::Arc::new(NoDevice),
        Default::default(),
    )
    .await
}

async fn spawn_hub_with_oauth_flows_on(
    max_concurrent_turns: usize,
    oauth: whelk_server::oauth::provider::OAuthConfig,
    overlay_device: std::sync::Arc<dyn whelk_server::overlay::WireGuardDevice>,
    products: whelk_server::products::Products,
) -> (SocketAddr, Arc<tokio::sync::Semaphore>) {
    // These tests assert the exact model-call sequence of a turn. The scope
    // derivation (WHK-1784) would add a classifier call, so turn it off here.
    // The derivation has its own unit tests and a live proof.
    std::env::set_var("WHELK_SERVER_DERIVE_TOOL_SCOPE", "off");
    let (addr, state) = spawn_hub_on(
        max_concurrent_turns,
        oauth,
        overlay_device,
        products,
        SessionStore::new(),
    )
    .await;
    (addr, state.auth_flows.clone())
}

async fn spawn_hub_with_sessions(sessions: SessionStore) -> (SocketAddr, Arc<AppState>) {
    spawn_hub_on(
        4,
        whelk_server::oauth::provider::OAuthConfig::from_env(),
        std::sync::Arc::new(NoDevice),
        Default::default(),
        sessions,
    )
    .await
}

async fn spawn_hub_on(
    max_concurrent_turns: usize,
    oauth: whelk_server::oauth::provider::OAuthConfig,
    overlay_device: std::sync::Arc<dyn whelk_server::overlay::WireGuardDevice>,
    products: whelk_server::products::Products,
    sessions: SessionStore,
) -> (SocketAddr, Arc<AppState>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let config = HubConfig {
        bind: addr,
        token: TOKEN.to_string(),
        max_concurrent_turns,
    };
    let state = Arc::new(AppState {
        config,
        sessions,
        push_devices: whelk_server::push::DeviceRegistry::with_path(
            std::env::temp_dir().join(format!("whelk-test-devices-{}.json", addr.port())),
        ),
        push_relay: None,
        turn_semaphore: Arc::new(tokio::sync::Semaphore::new(max_concurrent_turns)),
        token_store: whelk_server::oauth::store::TokenStore::with_service(format!(
            "whelk-server-test-{}-{}",
            std::process::id(),
            addr.port()
        )),
        auth_flows: Arc::new(tokio::sync::Semaphore::new(
            whelk_server::http::MAX_INFLIGHT_AUTH_FLOWS,
        )),
        oauth,
        picker: None,
        decision_audit: whelk_server::decision_audit::DecisionAudit::default(),
        gateway_pool: whelk_server::gateway_pool::GatewayPool::new(),
        plugin_manager: whelk_server::plugin_manager::PluginManager::new(),
        proxy: whelk_server::proxy::ProxyState::new(Default::default()),
        pick_tickets: whelk_server::oauth::picker::TicketStore::new(),
        overlay_peers: whelk_server::overlay::PeerRegistry::with_path(std::env::temp_dir().join(
            format!(
                "whelk-test-overlay-{}-{}.json",
                std::process::id(),
                addr.port()
            ),
        )),
        overlay: whelk_server::config::OverlayConfig {
            enabled: true,
            endpoint: "server.example:51820".to_string(),
            public_key: "xTIBA5rboUvnH4htodjb6e697QjLERt1NAB4mZqp8Dg=".to_string(),
            interface: "wg-test".to_string(),
            reach: "solo".to_string(),
            listen_port: 51820,
            manage_interface: false,
        },
        overlay_device,
        licensing: whelk_server::licensing::Licensing::open(std::env::temp_dir().join(format!(
            "whelk-server-test-licensing-{}-{}.json",
            std::process::id(),
            addr.port()
        ))),
        picked_files: whelk_server::oauth::picker::PickedFileStore::with_path(
            std::env::temp_dir().join(format!(
                "whelk-server-test-picks-{}-{}.json",
                std::process::id(),
                addr.port()
            )),
        ),
        gateway: whelk_server::config::GatewayConfig {
            tools: None,
            skills_dir: std::env::temp_dir(),
            work: false,
            enabled: false,
            connectors: vec![],
            workspace: std::env::temp_dir(),
        },
        partner_rate: whelk_server::http::PartnerRate::default(),
        env_report: Default::default(),
        model_pulls: Default::default(),
        model_host: Default::default(),
        products,
        ingress: Default::default(),
        work_root: std::env::temp_dir().join(format!(
            "whelk-test-work-{}-{}",
            std::process::id(),
            addr.port()
        )),
        sync_store: whelk_server::sync_store::SyncStore::with_root(sync_root()),
        sync_links: Default::default(),
        mcp_servers: Default::default(),
        enterprise: Default::default(),
    });
    tokio::spawn(whelk_server::serve(state.clone(), listener));
    (addr, state)
}

async fn spawn_hub_with_gateway(connectors: Vec<String>, workspace: PathBuf) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let config = HubConfig {
        bind: addr,
        token: TOKEN.to_string(),
        max_concurrent_turns: 4,
    };
    let state = Arc::new(AppState {
        config,
        sessions: SessionStore::new(),
        push_devices: whelk_server::push::DeviceRegistry::with_path(
            std::env::temp_dir().join(format!("whelk-test-devices-{}.json", addr.port())),
        ),
        push_relay: None,
        turn_semaphore: Arc::new(tokio::sync::Semaphore::new(4)),
        token_store: whelk_server::oauth::store::TokenStore::with_service(format!(
            "whelk-server-test-gw-{}-{}",
            std::process::id(),
            addr.port()
        )),
        auth_flows: Arc::new(tokio::sync::Semaphore::new(
            whelk_server::http::MAX_INFLIGHT_AUTH_FLOWS,
        )),
        oauth: whelk_server::oauth::provider::OAuthConfig::from_env(),
        picker: None,
        decision_audit: whelk_server::decision_audit::DecisionAudit::default(),
        gateway_pool: whelk_server::gateway_pool::GatewayPool::new(),
        plugin_manager: whelk_server::plugin_manager::PluginManager::new(),
        proxy: whelk_server::proxy::ProxyState::new(Default::default()),
        pick_tickets: whelk_server::oauth::picker::TicketStore::new(),
        overlay_peers: whelk_server::overlay::PeerRegistry::with_path(std::env::temp_dir().join(
            format!(
                "whelk-test-overlay-{}-{}.json",
                std::process::id(),
                addr.port()
            ),
        )),
        overlay: whelk_server::config::OverlayConfig {
            enabled: true,
            endpoint: "server.example:51820".to_string(),
            public_key: "xTIBA5rboUvnH4htodjb6e697QjLERt1NAB4mZqp8Dg=".to_string(),
            interface: "wg-test".to_string(),
            reach: "solo".to_string(),
            listen_port: 51820,
            manage_interface: false,
        },
        overlay_device: std::sync::Arc::new(NoDevice),
        licensing: whelk_server::licensing::Licensing::open(std::env::temp_dir().join(format!(
            "whelk-server-test-licensing-{}-{}.json",
            std::process::id(),
            addr.port()
        ))),
        picked_files: whelk_server::oauth::picker::PickedFileStore::with_path(
            std::env::temp_dir().join(format!(
                "whelk-server-test-picks-{}-{}.json",
                std::process::id(),
                addr.port()
            )),
        ),
        gateway: whelk_server::config::GatewayConfig {
            tools: None,
            skills_dir: std::env::temp_dir(),
            work: false,
            enabled: true,
            connectors,
            workspace,
        },
        partner_rate: whelk_server::http::PartnerRate::default(),
        env_report: Default::default(),
        model_pulls: Default::default(),
        model_host: Default::default(),
        products: Default::default(),
        ingress: Default::default(),
        work_root: std::env::temp_dir().join(format!(
            "whelk-test-work-{}-{}",
            std::process::id(),
            addr.port()
        )),
        sync_store: whelk_server::sync_store::SyncStore::with_root(sync_root()),
        sync_links: Default::default(),
        mcp_servers: Default::default(),
        enterprise: Default::default(),
    });
    tokio::spawn(whelk_server::serve(state, listener));
    addr
}

async fn connect(addr: SocketAddr) -> hyper::client::conn::http1::SendRequest<Full<Bytes>> {
    let stream = TcpStream::connect(addr).await.unwrap();
    let io = TokioIo::new(stream);
    let (sender, conn) = hyper::client::conn::http1::handshake(io).await.unwrap();
    tokio::spawn(async move {
        let _ = conn.await;
    });
    sender
}

async fn request(
    addr: SocketAddr,
    method: Method,
    path: &str,
    token: Option<&str>,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut sender = connect(addr).await;
    let payload = body.map(|v| v.to_string()).unwrap_or_default();
    let mut builder = Request::builder()
        .method(method)
        .uri(path)
        .header("host", "hub")
        .header("content-type", "application/json");
    if let Some(token) = token {
        builder = builder.header("authorization", format!("Bearer {token}"));
    }
    let req = builder.body(Full::new(Bytes::from(payload))).unwrap();
    let resp = sender.send_request(req).await.unwrap();
    let status = resp.status();
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let value = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap_or(Value::Null)
    };
    (status, value)
}

async fn read_events_until_done(addr: SocketAddr, session_id: &str) -> Vec<SessionEvent> {
    read_events_until_dones(addr, session_id, 1).await
}

async fn read_events_until_dones(
    addr: SocketAddr,
    session_id: &str,
    dones_wanted: usize,
) -> Vec<SessionEvent> {
    let mut sender = connect(addr).await;
    let req = Request::builder()
        .method(Method::GET)
        .uri(format!("/events?session={session_id}&since=-1"))
        .header("host", "hub")
        .header("authorization", format!("Bearer {TOKEN}"))
        .body(Full::new(Bytes::new()))
        .unwrap();
    let resp = sender.send_request(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    let mut parser = SseParser::new();
    let mut events = Vec::new();
    let mut dones = 0;
    let mut body = resp.into_body();
    let read = async {
        while let Some(frame) = body.frame().await {
            let frame = frame.unwrap();
            let Ok(data) = frame.into_data() else {
                continue;
            };
            for sse in parser.feed(&data) {
                let event: SessionEvent = serde_json::from_str(&sse.data).unwrap();
                if matches!(event, SessionEvent::Done) {
                    dones += 1;
                }
                events.push(event);
                if dones >= dones_wanted {
                    return;
                }
            }
        }
    };
    tokio::time::timeout(std::time::Duration::from_secs(10), read)
        .await
        .expect("events stream reached the wanted `done` count before timeout");
    events
}

struct TempWorkspace {
    path: std::path::PathBuf,
}

impl TempWorkspace {
    fn new() -> Self {
        use std::sync::atomic::{AtomicU64, Ordering};
        static N: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "whelk-server-ws-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        std::fs::create_dir_all(&path).unwrap();
        TempWorkspace { path }
    }
    fn write(&self, rel: &str, content: &str) {
        std::fs::write(self.path.join(rel), content).unwrap();
    }
    fn read(&self, rel: &str) -> Option<String> {
        std::fs::read_to_string(self.path.join(rel)).ok()
    }
    fn as_str(&self) -> &str {
        self.path.to_str().unwrap()
    }
}

impl Drop for TempWorkspace {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

fn tool_calls_stream(calls: &[(&str, &str, &str)]) -> String {
    let deltas: Vec<Value> = calls
        .iter()
        .enumerate()
        .map(|(index, (id, name, arguments))| {
            json!({"index":index,"id":id,"type":"function","function":{"name":name,"arguments":arguments}})
        })
        .collect();
    let start = json!({"choices":[{"index":0,"delta":{"role":"assistant","tool_calls":deltas}}]});
    let finish = json!({"choices":[{"index":0,"delta":{},"finish_reason":"tool_calls"}]});
    format!("data: {start}\n\ndata: {finish}\n\ndata: [DONE]\n\n")
}

fn tool_call_stream(id: &str, name: &str, arguments: &str) -> String {
    let start = serde_json::json!({"choices":[{"index":0,"delta":{"role":"assistant","tool_calls":[{"index":0,"id":id,"type":"function","function":{"name":name,"arguments":""}}]}}]});
    let args = serde_json::json!({"choices":[{"index":0,"delta":{"tool_calls":[{"index":0,"function":{"arguments":arguments}}]}}]});
    let finish =
        serde_json::json!({"choices":[{"index":0,"delta":{},"finish_reason":"tool_calls"}]});
    format!("data: {start}\n\ndata: {args}\n\ndata: {finish}\n\ndata: [DONE]\n\n")
}

fn text_stream(text: &str) -> String {
    let d =
        serde_json::json!({"choices":[{"index":0,"delta":{"role":"assistant","content":text}}]});
    let f = serde_json::json!({"choices":[{"index":0,"delta":{},"finish_reason":"stop"}]});
    format!("data: {d}\n\ndata: {f}\n\ndata: [DONE]\n\n")
}

async fn create_session_ws(addr: SocketAddr, model_endpoint: &str, workspace: &str) -> String {
    create_session_on_rung(addr, model_endpoint, workspace, None).await
}

async fn create_session_asking_writes(
    addr: SocketAddr,
    model_endpoint: &str,
    workspace: &str,
) -> String {
    create_session_on_rung(addr, model_endpoint, workspace, Some("writes")).await
}

async fn create_session_on_rung(
    addr: SocketAddr,
    model_endpoint: &str,
    workspace: &str,
    policy: Option<&str>,
) -> String {
    let mut body = serde_json::json!({
        "workspace": workspace,
        "model_endpoint": model_endpoint,
        "model": "test-model",
    });
    if let Some(policy) = policy {
        body["policy"] = serde_json::json!(policy);
    }
    let (status, body) = request(addr, Method::POST, "/session", Some(TOKEN), Some(body)).await;
    assert_eq!(status, StatusCode::OK);
    body["session_id"].as_str().unwrap().to_string()
}

async fn read_events_answering_permissions(
    addr: SocketAddr,
    session_id: &str,
    option_id: &str,
) -> Vec<SessionEvent> {
    let mut sender = connect(addr).await;
    let req = Request::builder()
        .method(Method::GET)
        .uri(format!("/events?session={session_id}&since=-1"))
        .header("host", "hub")
        .header("authorization", format!("Bearer {TOKEN}"))
        .body(Full::new(Bytes::new()))
        .unwrap();
    let resp = sender.send_request(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    let mut parser = SseParser::new();
    let mut events = Vec::new();
    let mut body = resp.into_body();
    let read = async {
        while let Some(frame) = body.frame().await {
            let Ok(data) = frame.unwrap().into_data() else {
                continue;
            };
            for sse in parser.feed(&data) {
                let event: SessionEvent = serde_json::from_str(&sse.data).unwrap();
                if let SessionEvent::PermissionRequest(p) = &event {
                    let req_id = p.request_id.0.clone();
                    let (status, _) = request(
                        addr,
                        Method::POST,
                        &format!("/session/{session_id}/permissions/{req_id}"),
                        Some(TOKEN),
                        Some(serde_json::json!({ "option_id": option_id })),
                    )
                    .await;
                    assert_eq!(status, StatusCode::OK);
                }
                let done = matches!(event, SessionEvent::Done);
                events.push(event);
                if done {
                    return;
                }
            }
        }
    };
    tokio::time::timeout(std::time::Duration::from_secs(10), read)
        .await
        .expect("turn reached `done` before timeout");
    events
}

async fn create_session(addr: SocketAddr, model_endpoint: &str) -> String {
    let workspace = std::env::temp_dir().display().to_string();
    let (status, body) = request(
        addr,
        Method::POST,
        "/session",
        Some(TOKEN),
        Some(serde_json::json!({
            "workspace": workspace,
            "model_endpoint": model_endpoint,
            "model": "test-model",
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    body["session_id"].as_str().unwrap().to_string()
}

#[tokio::test]
async fn a_client_says_how_far_it_has_read_and_the_session_remembers() {
    let model = spawn_fake_model(canned_completion()).await;
    let hub = spawn_hub(4).await;
    let session_id = create_session(hub, &model).await;

    let (status, body) = request(
        hub,
        Method::POST,
        &format!("/session/{session_id}/ack"),
        Some(TOKEN),
        Some(serde_json::json!({ "seq": 3 })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["acked_seq"], 3);
    assert_eq!(
        body["hosted"], false,
        "a personal session is never the server's to keep: the device record is canonical"
    );

    let (status, body) = request(
        hub,
        Method::POST,
        &format!("/session/{session_id}/ack"),
        Some(TOKEN),
        Some(serde_json::json!({ "seq": 1 })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["acked_seq"], 3, "an ack never moves the mark back");

    let (status, body) = request(
        hub,
        Method::POST,
        &format!("/session/{session_id}/ack"),
        Some(TOKEN),
        Some(serde_json::json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(body["error"].as_str().unwrap_or("").contains("seq"));

    let (status, body) = request(
        hub,
        Method::GET,
        &format!("/session/{session_id}"),
        Some(TOKEN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["hosted"], false);
    assert!(body["created_at_ms"].as_i64().unwrap_or(0) > 0);
}

#[tokio::test]
async fn a_session_exports_as_an_archive_and_imports_as_a_new_one_with_the_same_events() {
    let model = spawn_fake_model(canned_completion()).await;
    let hub = spawn_hub(4).await;
    let session_id = create_session(hub, &model).await;
    let (status, _) = request(
        hub,
        Method::POST,
        &format!("/session/{session_id}/message"),
        Some(TOKEN),
        Some(serde_json::json!({ "text": "hi, my key is sk-abcdefghijklmnopqrst" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let streamed = read_events_until_done(hub, &session_id).await;
    assert!(!streamed.is_empty());

    let (status, archive) = request(
        hub,
        Method::GET,
        &format!("/session/{session_id}/export?redact=result"),
        Some(TOKEN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(archive["version"], 1);
    assert_eq!(archive["session"]["id"], session_id);
    assert_eq!(archive["redacted_fields"], serde_json::json!(["result"]));
    let events = archive["events"].as_array().expect("events");
    assert_eq!(events.len(), streamed.len(), "the archive is the whole log");
    assert_eq!(events[0]["seq"], 0);
    assert!(
        events[0]["at"].as_i64().unwrap_or(0) > 0,
        "each event carries its moment"
    );
    let text = archive.to_string();
    assert!(
        !text.contains("sk-abcdefghijklmnopqrst"),
        "a key typed into a turn does not leave in the file"
    );
    assert!(
        !text.contains(TOKEN),
        "the server's own bearer is never in it"
    );

    let (status, body) = request(
        hub,
        Method::POST,
        "/session/import",
        Some(TOKEN),
        Some(serde_json::json!({ "archive": archive, "model_endpoint": model })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let imported = body["session_id"].as_str().expect("a new id").to_string();
    assert_ne!(imported, session_id, "an import is a new session");
    assert_eq!(body["events"], events.len());

    let replayed = read_events_until_done(hub, &imported).await;
    assert_eq!(
        replayed.len(),
        streamed.len(),
        "a client attaching to the import replays the same events"
    );
    let (status, summary) = request(
        hub,
        Method::GET,
        &format!("/session/{imported}"),
        Some(TOKEN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(summary["model"], "test-model");

    let (status, body) = request(
        hub,
        Method::POST,
        "/session/import",
        Some(TOKEN),
        Some(serde_json::json!({ "archive": { "version": 9 } })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(
        body["error"].as_str().unwrap_or("").contains("version 9"),
        "{body}"
    );
}

#[tokio::test]
async fn a_verdict_is_bound_to_the_answer_and_the_dataset_reads_it_back() {
    let model = spawn_fake_model(canned_completion()).await;
    let hub = spawn_hub(4).await;
    let session_id = create_session(hub, &model).await;
    let (status, _) = request(
        hub,
        Method::POST,
        &format!("/session/{session_id}/message"),
        Some(TOKEN),
        Some(serde_json::json!({ "text": "what is a whelk" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let streamed = read_events_until_done(hub, &session_id).await;
    let answered = streamed
        .iter()
        .find_map(|event| match event {
            SessionEvent::MessageStart(start) => Some(start.message_id.clone()),
            _ => None,
        })
        .expect("an answer started");

    let (status, body) = request(
        hub,
        Method::POST,
        &format!("/session/{session_id}/verdict"),
        Some(TOKEN),
        Some(serde_json::json!({
            "message_id": answered.0.clone(),
            "verdict": "corrected",
            "correction": "a sea snail",
            "prompt": "what is a whelk"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");

    let (status, body) = request(
        hub,
        Method::POST,
        &format!("/session/{session_id}/verdict"),
        Some(TOKEN),
        Some(serde_json::json!({ "message_id": "nope", "verdict": "accept" })),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    let (status, body) = request(
        hub,
        Method::POST,
        &format!("/session/{session_id}/verdict"),
        Some(TOKEN),
        Some(serde_json::json!({ "message_id": answered.0.clone(), "verdict": "corrected" })),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::BAD_REQUEST,
        "a correction with no text is not a verdict: {body}"
    );

    let (status, text, content_type) = request_text(
        hub,
        Method::GET,
        &format!("/session/{session_id}/dataset"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(content_type.contains("jsonl"), "{content_type}");
    let lines: Vec<serde_json::Value> = text
        .lines()
        .map(|line| serde_json::from_str(line).expect("a JSON line"))
        .collect();
    assert_eq!(lines.len(), 2, "one row and one pair: {text}");
    assert_eq!(lines[0]["kind"], "row");
    assert_eq!(lines[0]["verdict"], "corrected");
    assert_eq!(lines[0]["prompt"], "what is a whelk");
    assert_eq!(lines[0]["approver"], "operator");
    assert_eq!(lines[0]["route"], "test-model");
    assert!(
        !lines[0]["response"].as_str().unwrap_or("").is_empty(),
        "the answer's text is the row's response"
    );
    assert_eq!(lines[1]["kind"], "pair");
    assert_eq!(lines[1]["chosen"], "a sea snail");

    let (status, archive) = request(
        hub,
        Method::GET,
        &format!("/session/{session_id}/export"),
        Some(TOKEN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        archive["events"]
            .as_array()
            .expect("events")
            .iter()
            .any(|event| event["event"]["type"] == "verdict"),
        "the verdict is an event in the log, not a table beside it"
    );
}

#[tokio::test]
async fn a_recorded_session_replays_against_a_candidate_and_reports_per_task() {
    let model = spawn_fake_model(canned_completion()).await;
    let hub = spawn_hub(4).await;
    let session_id = create_session(hub, &model).await;
    let (status, _) = request(
        hub,
        Method::POST,
        &format!("/session/{session_id}/message"),
        Some(TOKEN),
        Some(serde_json::json!({ "text": "what is a whelk" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let _ = read_events_until_done(hub, &session_id).await;

    let (status, mut archive) = request(
        hub,
        Method::GET,
        &format!("/session/{session_id}/export"),
        Some(TOKEN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        archive["prompts"],
        serde_json::json!(["what is a whelk"]),
        "the archive carries the user's side, which the log does not"
    );
    archive["session"]["model"] = serde_json::json!("whelk/code");

    let (status, body) = request(
        hub,
        Method::POST,
        "/replay",
        Some(TOKEN),
        Some(serde_json::json!({
            "archive": archive,
            "model": "test-model",
            "model_endpoint": model,
            "judge": { "model": "test-model", "model_endpoint": model }
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let report = &body["report"];
    assert_eq!(report["task"], "code");
    assert_eq!(report["model"], "test-model");
    assert_eq!(report["turns"], 1);
    assert_eq!(
        report["exact_match"], 1.0,
        "the same canned model answers the same way: {report}"
    );
    assert!(
        report["judged"].is_null(),
        "a judge that does not answer in the JSON shape is no verdict, not a fail: {report}"
    );
    assert!(report["human"].is_null(), "nobody judged the reference");
    assert!(report["outcomes"][0]["latency_ms"].as_i64().is_some());
    assert!(
        report["cost_usd"].is_null(),
        "a local model has no cloud cost"
    );
    let candidate = &body["candidate"];
    assert_ne!(
        candidate["session"]["id"].as_str(),
        Some(session_id.as_str())
    );
    assert!(
        candidate["events"]
            .as_array()
            .is_some_and(|rows| !rows.is_empty()),
        "the candidate's own record rides in the answer: {candidate}"
    );
    let (status, summary) = request(
        hub,
        Method::GET,
        &format!(
            "/session/{}",
            candidate["session"]["id"].as_str().unwrap_or("")
        ),
        Some(TOKEN),
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::NOT_FOUND,
        "the candidate is torn down once its report is written: {summary}"
    );

    let (status, body) = request(
        hub,
        Method::POST,
        "/replay",
        Some(TOKEN),
        Some(serde_json::json!({ "archive": { "version": 1, "prompts": [], "events": [], "session": archive["session"], "exported_at_ms": 0 }, "model": "m", "model_endpoint": model })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
}

#[tokio::test]
async fn a_named_prompt_enters_the_log_before_its_answer() {
    let model = spawn_fake_model(canned_completion()).await;
    let hub = spawn_hub(4).await;
    let session_id = create_session(hub, &model).await;

    let (status, _) = request(
        hub,
        Method::POST,
        &format!("/session/{session_id}/message"),
        Some(TOKEN),
        Some(serde_json::json!({ "text": "fix the build", "message_id": "u-7" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let events = read_events_until_done(hub, &session_id).await;

    let user_start = events
        .iter()
        .position(|e| matches!(e, SessionEvent::MessageStart(s) if s.message_id.0 == "u-7" && s.role == whelk_core::event::Role::User))
        .expect("the prompt is in the log under the sender's id");
    let assistant_start = events
        .iter()
        .position(|e| matches!(e, SessionEvent::MessageStart(s) if s.role == whelk_core::event::Role::Assistant))
        .expect("an answer");
    assert!(
        user_start < assistant_start,
        "the question comes before its answer"
    );
    assert!(events.iter().any(|e| matches!(e, SessionEvent::MessageDelta(d) if d.message_id.0 == "u-7" && d.text == "fix the build")));

    let state = whelk_core::projection::reduce(&events);
    assert_eq!(state.messages[0].text(), "fix the build");
}

#[tokio::test]
async fn an_unnamed_or_unsafe_prompt_id_logs_no_user_message() {
    let model = spawn_fake_model(canned_completion()).await;
    let hub = spawn_hub(4).await;
    for message_id in [None, Some("../x y")] {
        let session_id = create_session(hub, &model).await;
        let mut body = serde_json::json!({ "text": "hi" });
        if let Some(id) = message_id {
            body["message_id"] = id.into();
        }
        let (status, _) = request(
            hub,
            Method::POST,
            &format!("/session/{session_id}/message"),
            Some(TOKEN),
            Some(body),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let events = read_events_until_done(hub, &session_id).await;
        assert!(
            !events.iter().any(|e| matches!(e, SessionEvent::MessageStart(s) if s.role == whelk_core::event::Role::User)),
            "an older client names no id, so the server logs nothing it could duplicate"
        );
    }
}

#[tokio::test]
async fn full_chat_turn_streams_native_events() {
    let model = spawn_fake_model(canned_completion()).await;
    let hub = spawn_hub(4).await;
    let session_id = create_session(hub, &model).await;

    let (status, body) = request(
        hub,
        Method::POST,
        &format!("/session/{session_id}/message"),
        Some(TOKEN),
        Some(serde_json::json!({ "text": "hi" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["ok"], Value::Bool(true));

    let events = read_events_until_done(hub, &session_id).await;

    let start = events
        .iter()
        .find_map(|e| {
            if let SessionEvent::MessageStart(s) = e {
                Some(s)
            } else {
                None
            }
        })
        .expect("a message_start");
    assert!(matches!(start.role, whelk_core::event::Role::Assistant));

    let text: String = events
        .iter()
        .filter_map(|e| {
            if let SessionEvent::MessageDelta(d) = e {
                Some(d.text.as_str())
            } else {
                None
            }
        })
        .collect();
    assert_eq!(text, "Hello, world");

    let end = events
        .iter()
        .find_map(|e| {
            if let SessionEvent::MessageEnd(m) = e {
                Some(m)
            } else {
                None
            }
        })
        .expect("a message_end");
    assert!(matches!(
        end.stop_reason,
        whelk_core::event::StopReason::Natural
    ));
    assert_eq!(end.usage.as_ref().and_then(|u| u.total_tokens), Some(7));

    assert!(matches!(events.last(), Some(SessionEvent::Done)));
}

#[tokio::test]
async fn abort_releases_a_turn_stuck_waiting_for_response_headers() {
    let model = spawn_blackhole_model().await;
    let hub = spawn_hub(4).await;
    let session_id = create_session(hub, &model).await;

    let (status, _) = request(
        hub,
        Method::POST,
        &format!("/session/{session_id}/message"),
        Some(TOKEN),
        Some(serde_json::json!({ "text": "go" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    tokio::time::sleep(Duration::from_millis(50)).await;
    let (abort_status, _) = request(
        hub,
        Method::POST,
        &format!("/session/{session_id}/abort"),
        Some(TOKEN),
        None,
    )
    .await;
    assert_eq!(abort_status, StatusCode::OK);

    let events = tokio::time::timeout(
        Duration::from_secs(5),
        read_events_until_done(hub, &session_id),
    )
    .await
    .expect("turn terminated promptly after abort, not after the 300s header timeout");
    assert!(matches!(events.last(), Some(SessionEvent::Done)));
}

#[tokio::test]
async fn abort_cancels_an_in_flight_turn() {
    let frames = vec![
        r#"data: {"model":"test-model","choices":[{"index":0,"delta":{"content":"work"}}]}"#
            .to_string()
            + "\n\n",
        r#"data: {"choices":[{"index":0,"delta":{"content":"ing"}}]}"#.to_string() + "\n\n",
    ];
    let model = spawn_slow_fake_model(frames).await;
    let hub = spawn_hub(4).await;
    let session_id = create_session(hub, &model).await;

    let (status, _) = request(
        hub,
        Method::POST,
        &format!("/session/{session_id}/message"),
        Some(TOKEN),
        Some(serde_json::json!({ "text": "go" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    tokio::time::sleep(Duration::from_millis(80)).await;
    let (abort_status, _) = request(
        hub,
        Method::POST,
        &format!("/session/{session_id}/abort"),
        Some(TOKEN),
        None,
    )
    .await;
    assert_eq!(abort_status, StatusCode::OK);

    let events = read_events_until_done(hub, &session_id).await;
    let end = events
        .iter()
        .find_map(|e| {
            if let SessionEvent::MessageEnd(m) = e {
                Some(m)
            } else {
                None
            }
        })
        .expect("a message_end");
    assert!(matches!(
        end.stop_reason,
        whelk_core::event::StopReason::Cancelled
    ));
    assert!(matches!(events.last(), Some(SessionEvent::Done)));
}

#[tokio::test]
async fn agent_runs_a_read_tool_then_answers() {
    let ws = TempWorkspace::new();
    ws.write("a.txt", "hello from a\n");
    let (model, captured) = spawn_capturing_model(vec![
        tool_call_stream("call_1", "read_file", r#"{"path":"a.txt"}"#),
        text_stream("The file says hello."),
    ])
    .await;
    let hub = spawn_hub(4).await;
    let session_id = create_session_ws(hub, &model, ws.as_str()).await;

    let (status, _) = request(
        hub,
        Method::POST,
        &format!("/session/{session_id}/message"),
        Some(TOKEN),
        Some(serde_json::json!({ "text": "read a.txt" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let events = read_events_until_done(hub, &session_id).await;

    assert!(events
        .iter()
        .any(|e| matches!(e, SessionEvent::ToolCallStart(s) if s.name == "read_file")));
    let end = events
        .iter()
        .find_map(|e| {
            if let SessionEvent::ToolCallEnd(t) = e {
                Some(t)
            } else {
                None
            }
        })
        .expect("a tool_call_end");
    assert!(matches!(
        end.status,
        whelk_core::event::ToolCallStatus::Completed
    ));
    assert!(end.result.as_deref().unwrap_or("").contains("hello from a"));

    let text: String = events
        .iter()
        .filter_map(|e| {
            if let SessionEvent::MessageDelta(d) = e {
                Some(d.text.as_str())
            } else {
                None
            }
        })
        .collect();
    assert!(text.contains("The file says hello."), "final text: {text}");

    let reqs = captured.lock_recover();
    assert_eq!(reqs.len(), 2, "two model rounds");
    let msgs = reqs[1]["messages"].as_array().unwrap();
    assert!(
        msgs.iter()
            .any(|m| m["role"] == "tool"
                && m["content"].as_str().unwrap_or("").contains("hello from a")),
        "round 2 must include the tool result: {msgs:?}"
    );
}

#[tokio::test]
async fn a_tool_call_the_model_wrote_as_qwen_text_runs_as_a_tool_call() {
    let ws = TempWorkspace::new();
    ws.write("a.txt", "hello from a\n");
    let (model, captured) = spawn_capturing_model(vec![
        text_stream("Reading it.\n\n<tool_call>\n<function=read_file>\n<parameter=path>\na.txt\n</parameter>\n</function>\n</tool_call>"),
        text_stream("The file says hello."),
    ])
    .await;
    let hub = spawn_hub(4).await;
    let session_id = create_session_ws(hub, &model, ws.as_str()).await;

    let (status, _) = request(
        hub,
        Method::POST,
        &format!("/session/{session_id}/message"),
        Some(TOKEN),
        Some(serde_json::json!({ "text": "read a.txt" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let events = read_events_until_done(hub, &session_id).await;
    let end = events
        .iter()
        .find_map(|e| match e {
            SessionEvent::ToolCallEnd(t) => Some(t),
            _ => None,
        })
        .expect("a tool_call_end");
    assert!(end.result.as_deref().unwrap_or("").contains("hello from a"));
    let text: String = events
        .iter()
        .filter_map(|e| match e {
            SessionEvent::MessageDelta(d) => Some(d.text.as_str()),
            _ => None,
        })
        .collect();
    assert!(!text.contains("<tool_call>"), "final text: {text}");

    let reqs = captured.lock_recover();
    assert_eq!(reqs.len(), 2, "two model rounds");
    let msgs = reqs[1]["messages"].as_array().unwrap();
    let asked = msgs
        .iter()
        .find(|m| m["role"] == "assistant")
        .expect("the assistant turn");
    assert_eq!(asked["tool_calls"][0]["function"]["name"], "read_file");
    assert!(
        msgs.iter()
            .any(|m| m["role"] == "tool"
                && m["content"].as_str().unwrap_or("").contains("hello from a")),
        "round 2 must include the tool result: {msgs:?}"
    );
}

#[tokio::test]
async fn a_write_tool_asks_permission_then_writes_on_approval() {
    let ws = TempWorkspace::new();
    let (model, _captured) = spawn_capturing_model(vec![
        tool_call_stream(
            "call_w",
            "write_file",
            r#"{"path":"out.txt","content":"written!"}"#,
        ),
        text_stream("Done."),
    ])
    .await;
    let hub = spawn_hub(4).await;
    let session_id = create_session_asking_writes(hub, &model, ws.as_str()).await;

    let (status, _) = request(
        hub,
        Method::POST,
        &format!("/session/{session_id}/message"),
        Some(TOKEN),
        Some(serde_json::json!({ "text": "write out.txt" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let events = read_events_answering_permissions(hub, &session_id, "once").await;

    let perm = events
        .iter()
        .find_map(|e| match e {
            SessionEvent::PermissionRequest(p) => Some(p),
            _ => None,
        })
        .expect("a permission was requested");
    let detail = perm.detail.as_deref().unwrap_or("");
    assert!(
        detail.contains("out.txt") && detail.contains("+ written!"),
        "permission detail should be a diff, got: {detail}"
    );
    let end = events
        .iter()
        .find_map(|e| {
            if let SessionEvent::ToolCallEnd(t) = e {
                Some(t)
            } else {
                None
            }
        })
        .expect("a tool_call_end");
    assert!(matches!(
        end.status,
        whelk_core::event::ToolCallStatus::Completed
    ));
    assert_eq!(ws.read("out.txt").as_deref(), Some("written!"));
}

#[tokio::test]
async fn a_rejected_write_tool_does_not_run() {
    let ws = TempWorkspace::new();
    let (model, _captured) = spawn_capturing_model(vec![
        tool_call_stream(
            "call_w",
            "write_file",
            r#"{"path":"out.txt","content":"nope"}"#,
        ),
        text_stream("Understood, I won't."),
    ])
    .await;
    let hub = spawn_hub(4).await;
    let session_id = create_session_asking_writes(hub, &model, ws.as_str()).await;

    let (status, _) = request(
        hub,
        Method::POST,
        &format!("/session/{session_id}/message"),
        Some(TOKEN),
        Some(serde_json::json!({ "text": "write out.txt" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let events = read_events_answering_permissions(hub, &session_id, "reject").await;

    let end = events
        .iter()
        .find_map(|e| {
            if let SessionEvent::ToolCallEnd(t) = e {
                Some(t)
            } else {
                None
            }
        })
        .expect("a tool_call_end");
    assert!(matches!(
        end.status,
        whelk_core::event::ToolCallStatus::Cancelled
    ));
    assert_eq!(ws.read("out.txt"), None);
}

#[tokio::test]
async fn a_bash_tool_runs_in_the_sandbox_after_approval() {
    if whelk_tools::sandbox_skip_when_nested() {
        return;
    }
    let ws = TempWorkspace::new();
    let (model, _captured) = spawn_capturing_model(vec![
        tool_call_stream(
            "call_b",
            "bash",
            r#"{"command":"echo hello-from-bash > note.txt"}"#,
        ),
        text_stream("Done."),
    ])
    .await;
    let hub = spawn_hub(4).await;
    let session_id = create_session_ws(hub, &model, ws.as_str()).await;

    let (status, _) = request(
        hub,
        Method::POST,
        &format!("/session/{session_id}/message"),
        Some(TOKEN),
        Some(serde_json::json!({ "text": "run a command" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let events = read_events_answering_permissions(hub, &session_id, "once").await;

    assert!(events
        .iter()
        .any(|e| matches!(e, SessionEvent::PermissionRequest(_))));
    let end = events
        .iter()
        .find_map(|e| {
            if let SessionEvent::ToolCallEnd(t) = e {
                Some(t)
            } else {
                None
            }
        })
        .expect("a tool_call_end");
    assert!(matches!(
        end.status,
        whelk_core::event::ToolCallStatus::Completed
    ));
    assert!(
        end.result.as_deref().unwrap_or("").contains("Exit code: 0"),
        "bash result should carry the exit code: {:?}",
        end.result
    );
    assert_eq!(ws.read("note.txt").as_deref(), Some("hello-from-bash\n"));
}

#[tokio::test]
async fn a_session_parked_on_permission_frees_its_model_slot() {
    let ws = TempWorkspace::new();
    let (model_a, _cap_a) = spawn_capturing_model(vec![
        tool_call_stream("call_w", "write_file", r#"{"path":"a.txt","content":"x"}"#),
        text_stream("unreached"),
    ])
    .await;
    let model_b = spawn_fake_model(canned_completion()).await;
    let hub = spawn_hub(1).await;
    let session_a = create_session_asking_writes(hub, &model_a, ws.as_str()).await;
    let session_b = create_session_asking_writes(hub, &model_b, ws.as_str()).await;

    let (status, _) = request(
        hub,
        Method::POST,
        &format!("/session/{session_a}/message"),
        Some(TOKEN),
        Some(serde_json::json!({ "text": "write a.txt" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let mut sender = connect(hub).await;
    let req = Request::builder()
        .method(Method::GET)
        .uri(format!("/events?session={session_a}&since=-1"))
        .header("host", "hub")
        .header("authorization", format!("Bearer {TOKEN}"))
        .body(Full::new(Bytes::new()))
        .unwrap();
    let resp = sender.send_request(req).await.unwrap();
    let mut parser = SseParser::new();
    let mut body = resp.into_body();
    let wait_for_perm = async {
        while let Some(frame) = body.frame().await {
            let Ok(data) = frame.unwrap().into_data() else {
                continue;
            };
            for sse in parser.feed(&data) {
                let event: SessionEvent = serde_json::from_str(&sse.data).unwrap();
                if matches!(event, SessionEvent::PermissionRequest(_)) {
                    return;
                }
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(5), wait_for_perm)
        .await
        .expect("session A should reach its permission request");

    let (status, _) = request(
        hub,
        Method::POST,
        &format!("/session/{session_b}/message"),
        Some(TOKEN),
        Some(serde_json::json!({ "text": "hi" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let events = tokio::time::timeout(
        Duration::from_secs(5),
        read_events_until_done(hub, &session_b),
    )
    .await
    .expect("session B's model call must not be blocked by A's parked permission");
    assert!(matches!(events.last(), Some(SessionEvent::Done)));
}

#[tokio::test]
async fn aborting_a_parked_write_permission_cancels_without_writing() {
    let ws = TempWorkspace::new();
    let (model, _captured) = spawn_capturing_model(vec![
        tool_call_stream(
            "call_w",
            "write_file",
            r#"{"path":"out.txt","content":"must not land"}"#,
        ),
        text_stream("unreached"),
    ])
    .await;
    let hub = spawn_hub(4).await;
    let session_id = create_session_asking_writes(hub, &model, ws.as_str()).await;

    let (status, _) = request(
        hub,
        Method::POST,
        &format!("/session/{session_id}/message"),
        Some(TOKEN),
        Some(serde_json::json!({ "text": "write out.txt" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let mut sender = connect(hub).await;
    let req = Request::builder()
        .method(Method::GET)
        .uri(format!("/events?session={session_id}&since=-1"))
        .header("host", "hub")
        .header("authorization", format!("Bearer {TOKEN}"))
        .body(Full::new(Bytes::new()))
        .unwrap();
    let resp = sender.send_request(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let mut parser = SseParser::new();
    let mut events = Vec::new();
    let mut body = resp.into_body();
    let read = async {
        while let Some(frame) = body.frame().await {
            let Ok(data) = frame.unwrap().into_data() else {
                continue;
            };
            for sse in parser.feed(&data) {
                let event: SessionEvent = serde_json::from_str(&sse.data).unwrap();
                if matches!(event, SessionEvent::PermissionRequest(_)) {
                    let (abort_status, _) = request(
                        hub,
                        Method::POST,
                        &format!("/session/{session_id}/abort"),
                        Some(TOKEN),
                        None,
                    )
                    .await;
                    assert_eq!(abort_status, StatusCode::OK);
                }
                let done = matches!(event, SessionEvent::Done);
                events.push(event);
                if done {
                    return;
                }
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(5), read)
        .await
        .expect("aborting a parked permission must reach `done`, not hang the turn");

    let end = events
        .iter()
        .find_map(|e| {
            if let SessionEvent::ToolCallEnd(t) = e {
                Some(t)
            } else {
                None
            }
        })
        .expect("a tool_call_end");
    assert!(matches!(
        end.status,
        whelk_core::event::ToolCallStatus::Cancelled
    ));
    assert_eq!(ws.read("out.txt"), None);
}

#[tokio::test]
async fn a_completed_turn_with_empty_text_keeps_the_user_message() {
    let empty_turn =
        r#"data: {"choices":[{"index":0,"delta":{"role":"assistant"},"finish_reason":"stop"}]}"#
            .to_string()
            + "\n\ndata: [DONE]\n\n";
    let (model, captured) = spawn_capturing_model(vec![empty_turn, canned_completion()]).await;
    let hub = spawn_hub(4).await;
    let session_id = create_session(hub, &model).await;

    for text in ["first", "second"] {
        let (status, _) = request(
            hub,
            Method::POST,
            &format!("/session/{session_id}/message"),
            Some(TOKEN),
            Some(serde_json::json!({ "text": text })),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
    }
    let _ = read_events_until_dones(hub, &session_id, 2).await;

    let reqs = captured.lock_recover();
    let messages = reqs[1]["messages"].as_array().expect("messages");
    let user_contents: Vec<&str> = messages
        .iter()
        .filter(|m| m["role"] == "user")
        .filter_map(|m| m["content"].as_str())
        .collect();
    assert!(
        user_contents.contains(&"first") && user_contents.contains(&"second"),
        "the completed-but-empty turn must not drop the user message; users: {user_contents:?}"
    );
}

#[tokio::test]
async fn a_failed_turn_keeps_the_transcript_alternating() {
    let (model, captured) = spawn_capturing_model(vec![String::new(), canned_completion()]).await;
    let hub = spawn_hub(4).await;
    let session_id = create_session(hub, &model).await;

    for text in ["first", "second"] {
        let (status, _) = request(
            hub,
            Method::POST,
            &format!("/session/{session_id}/message"),
            Some(TOKEN),
            Some(serde_json::json!({ "text": text })),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
    }
    let _ = read_events_until_dones(hub, &session_id, 2).await;

    let reqs = captured.lock_recover();
    assert_eq!(reqs.len(), 2, "both turns reached the model");
    let messages = reqs[1]["messages"].as_array().expect("messages array");
    let roles: Vec<&str> = messages.iter().filter_map(|m| m["role"].as_str()).collect();
    let users = roles.iter().filter(|r| **r == "user").count();
    assert_eq!(
        users, 1,
        "the failed turn's user message must be rolled back; roles: {roles:?}"
    );
    assert!(
        roles
            .windows(2)
            .all(|w| !(w[0] == "user" && w[1] == "user")),
        "no two consecutive user roles; roles: {roles:?}"
    );
}

async fn post_turn(hub: SocketAddr, session_id: &str, turn: Value, nth: usize) -> Value {
    let path = format!("/session/{session_id}/message");
    let (status, body) = request(hub, Method::POST, &path, Some(TOKEN), Some(turn)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    read_events_until_dones(hub, session_id, nth).await;
    body
}

fn last_user_content(captured: &std::sync::Mutex<Vec<Value>>) -> Value {
    let sent = captured.lock_recover().last().cloned().unwrap();
    let messages = sent["messages"].as_array().unwrap().clone();
    let user = messages.iter().rev().find(|m| m["role"] == "user").unwrap();
    user["content"].clone()
}

#[tokio::test]
async fn a_changed_model_answers_the_next_turn() {
    let (model, captured) =
        spawn_capturing_model(vec![text_stream("one"), text_stream("two")]).await;
    let hub = spawn_hub(4).await;
    let session_id = create_session(hub, &model).await;
    post_turn(hub, &session_id, json!({ "text": "hi" }), 1).await;

    let path = format!("/session/{session_id}/model");
    let (status, body) = request(
        hub,
        Method::POST,
        &path,
        Some(TOKEN),
        Some(json!({ "model": "other-model" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["model"], "other-model");
    let (status, _) = request(hub, Method::POST, &path, Some(TOKEN), Some(json!({}))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    post_turn(hub, &session_id, json!({ "text": "again" }), 2).await;
    let models: Vec<Value> = captured
        .lock_recover()
        .iter()
        .map(|s| s["model"].clone())
        .collect();
    assert_eq!(models, vec![json!("test-model"), json!("other-model")]);
}

#[tokio::test]
async fn an_image_reaches_a_model_that_takes_images() {
    let (model, captured) = spawn_capturing_model(vec![text_stream("a cat")]).await;
    let hub = spawn_hub(4).await;
    let session_id = create_session(hub, &model).await;
    let picture = "data:image/png;base64,AAAA";
    let body = post_turn(
        hub,
        &session_id,
        json!({ "text": "what is it", "images": [picture] }),
        1,
    )
    .await;
    assert_eq!(body["images_withheld"], false);
    let content = last_user_content(&captured);
    assert_eq!(content[0], json!({ "type": "text", "text": "what is it" }));
    assert_eq!(
        content[1],
        json!({ "type": "image_url", "image_url": { "url": picture } })
    );
}

#[tokio::test]
async fn an_image_is_withheld_from_a_model_that_takes_text_and_a_bad_image_is_refused() {
    let (model, captured) = spawn_capturing_model(vec![text_stream("ok")]).await;
    let hub = spawn_hub(4).await;
    let session_id = create_session(hub, &model).await;
    let path = format!("/session/{session_id}/model");
    request(
        hub,
        Method::POST,
        &path,
        Some(TOKEN),
        Some(json!({ "model": "text-only" })),
    )
    .await;
    let turn = json!({ "text": "look", "images": ["data:image/png;base64,AAAA"] });
    let body = post_turn(hub, &session_id, turn, 1).await;
    assert_eq!(body["images_withheld"], true);
    assert_eq!(last_user_content(&captured), json!("look"));

    let message = format!("/session/{session_id}/message");
    let bad = json!({ "text": "x", "images": ["https://example.com/cat.png"] });
    let (status, _) = request(hub, Method::POST, &message, Some(TOKEN), Some(bad)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn the_reads_of_a_round_answer_in_call_order_and_its_write_runs_after_them() {
    let ws = TempWorkspace::new();
    ws.write("notes.txt", "before");
    let (model, captured) = spawn_capturing_model(vec![
        tool_calls_stream(&[
            ("call_r1", "read_file", r#"{"path":"notes.txt"}"#),
            ("call_r2", "list_dir", r#"{}"#),
            (
                "call_w",
                "write_file",
                r#"{"path":"notes.txt","content":"after"}"#,
            ),
        ]),
        text_stream("Done."),
    ])
    .await;
    let hub = spawn_hub(4).await;
    let session_id = create_session_asking_writes(hub, &model, ws.as_str()).await;
    let path = format!("/session/{session_id}/message");
    let turn = json!({ "text": "read, then write" });
    let (status, _) = request(hub, Method::POST, &path, Some(TOKEN), Some(turn)).await;
    assert_eq!(status, StatusCode::OK);
    read_events_answering_permissions(hub, &session_id, "once").await;

    let sent = captured.lock_recover().last().cloned().unwrap();
    let results: Vec<(String, String)> = sent["messages"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|m| m["role"] == "tool")
        .map(|m| {
            let id = m["tool_call_id"].as_str().unwrap_or_default().to_string();
            (id, m["content"].as_str().unwrap_or_default().to_string())
        })
        .collect();
    let ids: Vec<&str> = results.iter().map(|(id, _)| id.as_str()).collect();
    assert_eq!(ids, ["call_r1", "call_r2", "call_w"]);
    assert!(results[0].1.contains("before"), "{}", results[0].1);
    assert!(results[1].1.contains("notes.txt"), "{}", results[1].1);
    assert_eq!(ws.read("notes.txt").as_deref(), Some("after"));
}

#[tokio::test]
async fn back_to_back_messages_each_get_their_own_turn_in_order() {
    let model = spawn_fake_model(canned_completion()).await;
    let hub = spawn_hub(4).await;
    let session_id = create_session(hub, &model).await;

    for _ in 0..2 {
        let (status, body) = request(
            hub,
            Method::POST,
            &format!("/session/{session_id}/message"),
            Some(TOKEN),
            Some(serde_json::json!({ "text": "hi" })),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["ok"], Value::Bool(true));
    }

    let events = read_events_until_dones(hub, &session_id, 2).await;
    let dones = events
        .iter()
        .filter(|e| matches!(e, SessionEvent::Done))
        .count();
    let assistant_starts = events
        .iter()
        .filter(|e| matches!(e, SessionEvent::MessageStart(s) if matches!(s.role, whelk_core::event::Role::Assistant)))
        .count();
    assert_eq!(dones, 2);
    assert_eq!(assistant_starts, 2);
}

#[tokio::test]
async fn a_truncated_stream_is_an_error_not_a_clean_end() {
    let truncated =
        r#"data: {"model":"test-model","choices":[{"index":0,"delta":{"content":"half a rep"}}]}"#
            .to_string()
            + "\n\n";
    let model = spawn_fake_model(truncated).await;
    let hub = spawn_hub(4).await;
    let session_id = create_session(hub, &model).await;

    let (status, _) = request(
        hub,
        Method::POST,
        &format!("/session/{session_id}/message"),
        Some(TOKEN),
        Some(serde_json::json!({ "text": "hi" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let events = read_events_until_done(hub, &session_id).await;

    let error = events
        .iter()
        .find_map(|e| {
            if let SessionEvent::Error(err) = e {
                Some(err)
            } else {
                None
            }
        })
        .expect("a truncated stream must emit an error event");
    assert!(matches!(error.code, whelk_core::event::ErrorCode::Network));

    let end = events
        .iter()
        .find_map(|e| {
            if let SessionEvent::MessageEnd(m) = e {
                Some(m)
            } else {
                None
            }
        })
        .expect("a message_end");
    assert!(matches!(
        end.stop_reason,
        whelk_core::event::StopReason::Error
    ));
    assert!(matches!(events.last(), Some(SessionEvent::Done)));
}

#[derive(Clone, Copy)]
enum Flake {
    DropBeforeHead,
    DropBeforeFirstByte,
    DropAfterFirstByte,
    Status(u16),
}

type FlakyBody = http_body_util::combinators::BoxBody<Bytes, std::io::Error>;

fn flaky_full(status: u16, body: String) -> Response<FlakyBody> {
    Response::builder()
        .status(status)
        .header("content-type", "text/event-stream")
        .body(
            Full::new(Bytes::from(body))
                .map_err(|never| match never {})
                .boxed(),
        )
        .unwrap()
}

fn flaky_stream(first: Option<String>) -> Response<FlakyBody> {
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel::<Result<Frame<Bytes>, std::io::Error>>();
    tokio::spawn(async move {
        if let Some(first) = first {
            let _ = tx.send(Ok(Frame::data(Bytes::from(first))));
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let _ = tx.send(Err(std::io::Error::other("the model server went away")));
    });
    Response::builder()
        .status(200)
        .header("content-type", "text/event-stream")
        .body(StreamBody::new(UnboundedReceiverStream::new(rx)).boxed())
        .unwrap()
}

async fn spawn_flaky_model(flakes: Vec<Flake>) -> (String, Arc<std::sync::atomic::AtomicUsize>) {
    let asked = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let flakes = Arc::new(flakes);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let counter = asked.clone();
    tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                break;
            };
            let io = TokioIo::new(stream);
            let counter = counter.clone();
            let flakes = flakes.clone();
            tokio::spawn(async move {
                let service = service_fn(move |req: Request<Incoming>| {
                    let counter = counter.clone();
                    let flakes = flakes.clone();
                    async move {
                        if req.method() == Method::GET {
                            return Ok(flaky_full(404, String::new()));
                        }
                        let bytes = req.into_body().collect().await.unwrap().to_bytes();
                        let streamed = serde_json::from_slice::<Value>(&bytes)
                            .is_ok_and(|sent| sent["stream"] == json!(true));
                        if !streamed {
                            return Ok(flaky_full(200, "{}".to_string()));
                        }
                        let n = counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                        match flakes.get(n).copied() {
                            None => Ok(flaky_full(200, canned_completion())),
                            Some(Flake::DropBeforeHead) => {
                                Err(std::io::Error::other("the model server went away"))
                            }
                            Some(Flake::DropBeforeFirstByte) => Ok(flaky_stream(None)),
                            Some(Flake::DropAfterFirstByte) => Ok(flaky_stream(Some(
                                r#"data: {"model":"test-model","choices":[{"index":0,"delta":{"content":"Hel"}}]}"#
                                    .to_string()
                                    + "\n\n",
                            ))),
                            Some(Flake::Status(code)) => Ok(flaky_full(
                                code,
                                json!({ "error": { "message": format!("status {code} from the fake") } })
                                    .to_string(),
                            )),
                        }
                    }
                });
                let _ = hyper::server::conn::http1::Builder::new()
                    .serve_connection(io, service)
                    .await;
            });
        }
    });
    (format!("http://{addr}"), asked)
}

async fn one_turn(model: &str) -> Vec<SessionEvent> {
    let hub = spawn_hub(4).await;
    let session_id = create_session(hub, model).await;
    let (status, _) = request(
        hub,
        Method::POST,
        &format!("/session/{session_id}/message"),
        Some(TOKEN),
        Some(serde_json::json!({ "text": "hi" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    read_events_until_done(hub, &session_id).await
}

fn errors_of(events: &[SessionEvent]) -> Vec<(usize, &whelk_core::event::SessionError)> {
    events
        .iter()
        .enumerate()
        .filter_map(|(at, event)| match event {
            SessionEvent::Error(error) => Some((at, error)),
            _ => None,
        })
        .collect()
}

fn answer_start(events: &[SessionEvent]) -> Option<usize> {
    events.iter().position(|event| {
        matches!(event, SessionEvent::MessageStart(start) if start.role == whelk_core::event::Role::Assistant)
    })
}

#[tokio::test]
async fn a_model_request_that_fails_before_any_answer_is_tried_again_and_answers() {
    let (model, asked) = spawn_flaky_model(vec![Flake::DropBeforeHead, Flake::Status(503)]).await;
    let events = one_turn(&model).await;

    assert_eq!(
        asked.load(std::sync::atomic::Ordering::SeqCst),
        3,
        "two failures, then the answer"
    );
    let notices = errors_of(&events);
    assert_eq!(notices.len(), 2, "one notice for each retry: {events:?}");
    assert!(
        notices[0].1.message.contains("attempt 2 of 4"),
        "{:?}",
        notices[0].1
    );
    assert!(
        notices[1].1.message.contains("attempt 3 of 4"),
        "{:?}",
        notices[1].1
    );
    assert!(notices
        .iter()
        .all(|(_, notice)| notice.message_id.is_none()));
    assert!(notices.iter().all(|(_, notice)| {
        notice.message_key == Some(whelk_core::event::ErrorReason::UpstreamRetrying)
    }));
    let args = notices[1].1.message_args.clone().unwrap_or_default();
    assert_eq!(args.get("attempt").map(String::as_str), Some("3"));
    assert_eq!(args.get("attempts").map(String::as_str), Some("4"));
    assert_eq!(args.get("seconds").map(String::as_str), Some("2"));
    let start = answer_start(&events).expect("the retry answered");
    assert!(
        notices.iter().all(|(at, _)| *at < start),
        "each notice comes before the answer, which clears it from the transcript"
    );
    let text: String = events
        .iter()
        .filter_map(|event| match event {
            SessionEvent::MessageDelta(delta) => Some(delta.text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(text, "Hello, world");
}

#[tokio::test]
async fn a_stream_that_drops_before_its_first_byte_is_tried_again() {
    let (model, asked) = spawn_flaky_model(vec![Flake::DropBeforeFirstByte]).await;
    let events = one_turn(&model).await;

    assert_eq!(asked.load(std::sync::atomic::Ordering::SeqCst), 2);
    assert_eq!(errors_of(&events).len(), 1, "{events:?}");
    let end = events.iter().find_map(|event| match event {
        SessionEvent::MessageEnd(end) => Some(end.stop_reason),
        _ => None,
    });
    assert!(
        !matches!(end, Some(whelk_core::event::StopReason::Error) | None),
        "the retry finished the answer: {events:?}"
    );
}

#[tokio::test]
async fn a_request_the_model_server_refuses_is_not_tried_again() {
    let (model, asked) = spawn_flaky_model(vec![Flake::Status(400)]).await;
    let events = one_turn(&model).await;

    assert_eq!(
        asked.load(std::sync::atomic::Ordering::SeqCst),
        1,
        "a 4xx is the fault of the request, so the same request fails again"
    );
    let errors = errors_of(&events);
    assert_eq!(errors.len(), 1, "{events:?}");
    assert!(
        errors[0].1.message.contains("HTTP 400"),
        "{:?}",
        errors[0].1
    );
    assert!(!errors[0].1.message.contains("Trying again"));
}

#[tokio::test]
async fn a_stream_that_drops_after_its_first_byte_is_not_tried_again() {
    let (model, asked) = spawn_flaky_model(vec![Flake::DropAfterFirstByte]).await;
    let events = one_turn(&model).await;

    assert_eq!(
        asked.load(std::sync::atomic::Ordering::SeqCst),
        1,
        "the client already holds part of the answer, so a retry would write it twice"
    );
    let start = answer_start(&events).expect("the first byte reached the client");
    let errors = errors_of(&events);
    assert_eq!(errors.len(), 1, "{events:?}");
    assert!(errors[0].0 > start);
    assert!(!errors[0].1.message.contains("Trying again"));
    assert!(matches!(events.last(), Some(SessionEvent::Done)));
}

#[tokio::test]
async fn by_default_a_personal_session_writes_nothing_to_disk() {
    let root = std::env::temp_dir().join(format!(
        "whelk-personal-default-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let model = spawn_fake_model(canned_completion()).await;
    let (hub, _state) = spawn_hub_with_sessions(
        SessionStore::new().with_log_dir(whelk_server::session_log::SessionLogDir::at(&root)),
    )
    .await;
    let session_id = create_session(hub, &model).await;
    let (status, _) = request(
        hub,
        Method::POST,
        &format!("/session/{session_id}/message"),
        Some(TOKEN),
        Some(json!({ "text": "Remember the code word orchid." })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let _ = read_events_until_done(hub, &session_id).await;
    let (status, _) = request(
        hub,
        Method::POST,
        &format!("/session/{session_id}/ack"),
        Some(TOKEN),
        Some(json!({ "seq": 3 })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let written: Vec<String> = std::fs::read_dir(&root)
        .map(|entries| {
            entries
                .filter_map(|entry| entry.ok())
                .map(|entry| entry.file_name().to_string_lossy().to_string())
                .filter(|name| name.starts_with(&session_id))
                .collect()
        })
        .unwrap_or_default();
    assert!(
        written.is_empty(),
        "without WHELK_SERVER_PERSIST_PERSONAL_SESSIONS the server writes nothing of the session: {written:?}"
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[tokio::test]
async fn a_personal_session_continues_with_its_context_after_a_server_restart() {
    let root = std::env::temp_dir().join(format!(
        "whelk-personal-restart-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let (model, captured) = spawn_capturing_model(vec![
        text_stream("Noted: the code word is orchid."),
        text_stream("The code word is orchid."),
    ])
    .await;
    let store = |root: &PathBuf| {
        SessionStore::new()
            .with_log_dir(whelk_server::session_log::SessionLogDir::at(root))
            .with_personal_persistence(true)
    };

    let (before, state) = spawn_hub_with_sessions(store(&root)).await;
    let session_id = create_session(before, &model).await;
    let (status, _) = request(
        before,
        Method::POST,
        &format!("/session/{session_id}/message"),
        Some(TOKEN),
        Some(json!({ "text": "Remember the code word orchid." })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let first = read_events_until_done(before, &session_id).await;
    let (_, summary) = request(
        before,
        Method::GET,
        &format!("/session/{session_id}"),
        Some(TOKEN),
        None,
    )
    .await;
    assert_eq!(
        summary["hosted"], false,
        "the server keeps a personal session for a restart, and it is still not the server's session"
    );
    state.sessions.get(&session_id).unwrap().shutdown();

    let restarted = store(&root);
    let restored = restarted.restore_hosted(Some(TOKEN.to_string()));
    assert_eq!(restored.len(), 1, "the personal session comes back");
    let (after, state) = spawn_hub_with_sessions(restarted).await;
    whelk_server::http::resume_restored(&state, restored);

    let (status, _) = request(
        after,
        Method::POST,
        &format!("/session/{session_id}/message"),
        Some(TOKEN),
        Some(json!({ "text": "What is the code word?" })),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "the session id still answers after the restart"
    );
    let replayed = read_events_until_dones(after, &session_id, 2).await;
    assert_eq!(
        replayed[..first.len()],
        first[..],
        "a client replays the same positions it read before the restart"
    );

    let asked: Vec<Value> = captured.lock_recover().clone();
    assert_eq!(asked.len(), 2, "one model request for each turn");
    let contents: Vec<(String, String)> = asked[1]["messages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|message| {
            (
                message["role"].as_str().unwrap_or_default().to_string(),
                message["content"].as_str().unwrap_or_default().to_string(),
            )
        })
        .filter(|(role, _)| role != "system")
        .collect();
    assert_eq!(
        contents,
        vec![
            (
                "user".to_string(),
                "Remember the code word orchid.".to_string()
            ),
            (
                "assistant".to_string(),
                "Noted: the code word is orchid.".to_string()
            ),
            ("user".to_string(), "What is the code word?".to_string()),
        ],
        "the model reads the turn from before the restart"
    );

    let (status, _) = request(
        after,
        Method::DELETE,
        &format!("/session/{session_id}"),
        Some(TOKEN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let left: Vec<String> = std::fs::read_dir(&root)
        .map(|entries| {
            entries
                .filter_map(|entry| entry.ok())
                .map(|entry| entry.file_name().to_string_lossy().to_string())
                .filter(|name| name.starts_with(&session_id))
                .collect()
        })
        .unwrap_or_default();
    assert!(
        left.is_empty(),
        "a session that ends leaves no prompt on the disk: {left:?}"
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[tokio::test]
async fn missing_or_wrong_bearer_is_unauthorized() {
    let hub = spawn_hub(4).await;
    let (no_token, _) = request(
        hub,
        Method::POST,
        "/session",
        None,
        Some(serde_json::json!({})),
    )
    .await;
    assert_eq!(no_token, StatusCode::UNAUTHORIZED);
    let (bad_token, _) = request(
        hub,
        Method::POST,
        "/session",
        Some("nope"),
        Some(serde_json::json!({})),
    )
    .await;
    assert_eq!(bad_token, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn create_requires_endpoint_and_model() {
    let hub = spawn_hub(4).await;
    let ws = std::env::temp_dir().display().to_string();
    let (status, _) = request(
        hub,
        Method::POST,
        "/session",
        Some(TOKEN),
        Some(serde_json::json!({ "workspace": ws })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn a_workspace_that_is_not_a_directory_is_refused() {
    let hub = spawn_hub(4).await;
    let (status, body) = request(
        hub,
        Method::POST,
        "/session",
        Some(TOKEN),
        Some(serde_json::json!({
            "workspace": "~/whelk-no-such-dir-abc123-xyzzy",
            "model": "m",
            "model_endpoint": "http://x",
        })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(
        body["error"]
            .as_str()
            .unwrap_or_default()
            .contains("not a directory"),
        "a workspace that does not resolve to an existing directory must fail closed: {body}"
    );
}

#[tokio::test]
async fn diff_is_empty_and_permissions_absent_in_chat_only() {
    let model = spawn_fake_model(canned_completion()).await;
    let hub = spawn_hub(4).await;
    let session_id = create_session(hub, &model).await;

    let (diff_status, diff) = request(
        hub,
        Method::GET,
        &format!("/session/{session_id}/diff"),
        Some(TOKEN),
        None,
    )
    .await;
    assert_eq!(diff_status, StatusCode::OK);
    assert_eq!(diff["diff"], Value::String(String::new()));

    let (perm_status, perm_body) = request(
        hub,
        Method::POST,
        &format!("/session/{session_id}/permissions/whatever"),
        Some(TOKEN),
        Some(serde_json::json!({ "option_id": "once" })),
    )
    .await;
    assert_eq!(perm_status, StatusCode::OK);
    assert_eq!(perm_body["already_resolved"], Value::Bool(true));
}

#[tokio::test]
async fn answering_an_already_resolved_permission_is_benign() {
    let model = spawn_fake_model(canned_completion()).await;
    let hub = spawn_hub(4).await;
    let session_id = create_session(hub, &model).await;

    let (status, body) = request(
        hub,
        Method::POST,
        &format!("/session/{session_id}/permissions/gone"),
        Some(TOKEN),
        Some(serde_json::json!({ "option_id": "once" })),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "answering a request that already resolved is not an error, so the client never shows one"
    );
    assert_eq!(body["ok"], Value::Bool(true));
    assert_eq!(body["already_resolved"], Value::Bool(true));
}

#[tokio::test]
async fn an_oversized_request_body_is_rejected() {
    let hub = spawn_hub(4).await;
    let big = "x".repeat(1024 * 1024 + 16);
    let (status, _) = request(
        hub,
        Method::POST,
        "/session",
        Some(TOKEN),
        Some(serde_json::json!({ "model_endpoint": "http://x", "model": "m", "workspace": big })),
    )
    .await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
}

#[tokio::test]
async fn arming_with_no_model_explains_the_cause_and_the_action() {
    let hub = spawn_hub(4).await;
    let (status, body) = request(
        hub,
        Method::POST,
        "/session",
        Some(TOKEN),
        Some(serde_json::json!({
            "model_endpoint": "http://127.0.0.1:1",
            "model": "",
            "workspace": std::env::temp_dir().display().to_string(),
        })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let message = body["error"].as_str().unwrap_or_default();
    assert!(
        message.to_lowercase().contains("model"),
        "names the missing model: {message}"
    );
    assert!(
        message.to_lowercase().contains("conversation"),
        "says that arming a conversation failed: {message}"
    );
    assert!(
        message.len() > "model is required".len(),
        "a full sentence, not a bare label: {message}"
    );
}

#[tokio::test]
async fn unknown_session_is_not_found() {
    let hub = spawn_hub(4).await;
    let (status, _) = request(
        hub,
        Method::POST,
        "/session/ses_missing/message",
        Some(TOKEN),
        Some(serde_json::json!({ "text": "hi" })),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

fn model_saw_tool(captured: &Arc<std::sync::Mutex<Vec<Value>>>, name: &str) -> bool {
    captured.lock_recover().iter().any(|req| {
        req["tools"]
            .as_array()
            .is_some_and(|tools| tools.iter().any(|t| t["function"]["name"] == json!(name)))
    })
}

#[tokio::test]
async fn a_fresh_session_enables_the_golden_default_connectors() {
    let model = spawn_fake_model(text_stream("hi")).await;
    let hub = spawn_hub(4).await;
    let session_id = create_session(hub, &model).await;

    let (status, body) = request(
        hub,
        Method::GET,
        &format!("/session/{session_id}/connectors"),
        Some(TOKEN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let connectors = body["connectors"].as_array().unwrap();
    let enabled = |id: &str| {
        connectors
            .iter()
            .find(|c| c["id"] == json!(id))
            .unwrap_or_else(|| panic!("{id} in the catalog"))["enabled"]
            == json!(true)
    };
    // The golden-path server offers weather and web reads out of the box, so a
    // fresh session does not dead-end on "what is the weather".
    assert!(enabled("weather"), "weather on by default");
    assert!(enabled("web_fetch"), "web_fetch on by default");
    // web_search needs a provider, and this hub has none, so it stays off.
    assert!(!enabled("web_search"), "web_search off without a provider");
    // A connector outside the default set stays off; the client enables it.
    assert!(!enabled("local_files"), "local_files off by default");
}

#[tokio::test]
async fn every_catalog_row_says_what_the_connector_may_reach() {
    let model = spawn_fake_model(text_stream("hi")).await;
    let hub = spawn_hub(4).await;
    let session_id = create_session(hub, &model).await;

    let session_path = format!("/session/{session_id}/connectors");
    for path in [session_path.as_str(), "/connectors"] {
        let (status, body) = request(hub, Method::GET, path, Some(TOKEN), None).await;
        assert_eq!(status, StatusCode::OK, "{path}");
        let connectors = body["connectors"].as_array().unwrap();
        let row = |id: &str| {
            connectors
                .iter()
                .find(|c| c["id"] == json!(id))
                .unwrap_or_else(|| panic!("{id} in the catalog at {path}"))
                .clone()
        };
        assert_eq!(row("local_files")["egress"], json!({ "policy": "none" }));
        assert_eq!(
            row("notion")["egress"],
            json!({ "policy": "declared", "hosts": ["api.notion.com"] })
        );
        assert_eq!(row("safari")["egress"], json!({ "policy": "none" }));
        assert_eq!(
            row("web_fetch")["egress"],
            json!({ "policy": "caller_named" })
        );
        assert_eq!(
            row("deep_research")["egress"],
            json!({ "policy": "caller_named" })
        );
        assert_eq!(
            row("web_search")["egress"],
            json!({ "policy": "configured" })
        );
        assert_eq!(
            row("markets")["egress"],
            json!({ "policy": "declared", "hosts": ["api.frankfurter.dev"] })
        );
        assert_eq!(row("weather")["egress"]["policy"], json!("declared"));
        assert_eq!(row("apis")["egress"], json!({ "policy": "configured" }));
        for connector in connectors {
            assert!(
                connector["egress"]["policy"].is_string(),
                "{path}: {connector}"
            );
        }
    }
}

#[tokio::test]
async fn toggling_a_connector_flips_its_enabled_state() {
    let model = spawn_fake_model(text_stream("hi")).await;
    let hub = spawn_hub(4).await;
    let session_id = create_session(hub, &model).await;
    let path = format!("/session/{session_id}/connectors/local_files");

    let (status, body) = request(
        hub,
        Method::POST,
        &path,
        Some(TOKEN),
        Some(json!({ "enabled": true })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["enabled"], json!(true));

    let (_, listed) = request(
        hub,
        Method::GET,
        &format!("/session/{session_id}/connectors"),
        Some(TOKEN),
        None,
    )
    .await;
    let local = listed["connectors"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == json!("local_files"))
        .unwrap()
        .clone();
    assert_eq!(local["enabled"], json!(true));

    let (status, body) = request(
        hub,
        Method::POST,
        &path,
        Some(TOKEN),
        Some(json!({ "enabled": false })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["enabled"], json!(false));
}

#[tokio::test]
async fn toggling_an_unknown_connector_is_404_and_bad_body_is_400() {
    let model = spawn_fake_model(text_stream("hi")).await;
    let hub = spawn_hub(4).await;
    let session_id = create_session(hub, &model).await;

    let (status, _) = request(
        hub,
        Method::POST,
        &format!("/session/{session_id}/connectors/telepathy"),
        Some(TOKEN),
        Some(json!({ "enabled": true })),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let (status, _) = request(
        hub,
        Method::POST,
        &format!("/session/{session_id}/connectors/local_files"),
        Some(TOKEN),
        Some(json!({ "not_enabled": true })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn an_enabled_connector_advertises_its_prefixed_tools() {
    let ws = TempWorkspace::new();
    ws.write("a.txt", "hello\n");
    let (model, captured) = spawn_capturing_model(vec![text_stream("done")]).await;
    let hub = spawn_hub(4).await;
    let session_id = create_session_ws(hub, &model, ws.as_str()).await;

    let (status, _) = request(
        hub,
        Method::POST,
        &format!("/session/{session_id}/connectors/local_files"),
        Some(TOKEN),
        Some(json!({ "enabled": true })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, _) = request(
        hub,
        Method::POST,
        &format!("/session/{session_id}/message"),
        Some(TOKEN),
        Some(json!({ "text": "hi" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let _ = read_events_until_done(hub, &session_id).await;

    assert!(model_saw_tool(&captured, "local_files.read_file"));
    assert!(model_saw_tool(&captured, "read_file"));
}

#[tokio::test]
async fn a_disabled_connector_advertises_nothing() {
    let (model, captured) = spawn_capturing_model(vec![text_stream("done")]).await;
    let hub = spawn_hub(4).await;
    let session_id = create_session(hub, &model).await;

    let (status, _) = request(
        hub,
        Method::POST,
        &format!("/session/{session_id}/message"),
        Some(TOKEN),
        Some(json!({ "text": "hi" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let _ = read_events_until_done(hub, &session_id).await;

    assert!(!model_saw_tool(&captured, "local_files.read_file"));
    assert!(model_saw_tool(&captured, "read_file"));
}

#[tokio::test]
async fn a_connector_tool_call_routes_to_the_connector_and_stamps_source() {
    let ws = TempWorkspace::new();
    ws.write("note.txt", "from the workspace\n");
    let (model, _captured) = spawn_capturing_model(vec![
        tool_call_stream("c1", "local_files.read_file", r#"{"path":"note.txt"}"#),
        text_stream("The note says hello."),
    ])
    .await;
    let hub = spawn_hub(4).await;
    let session_id = create_session_ws(hub, &model, ws.as_str()).await;

    let (status, _) = request(
        hub,
        Method::POST,
        &format!("/session/{session_id}/connectors/local_files"),
        Some(TOKEN),
        Some(json!({ "enabled": true })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, _) = request(
        hub,
        Method::POST,
        &format!("/session/{session_id}/message"),
        Some(TOKEN),
        Some(json!({ "text": "read note.txt via local files" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let events = read_events_until_done(hub, &session_id).await;

    let start = events
        .iter()
        .find_map(|e| match e {
            SessionEvent::ToolCallStart(s) if s.name == "local_files.read_file" => Some(s),
            _ => None,
        })
        .expect("a tool_call_start for the connector tool");
    let source = start.source.as_ref().expect("source stamped");
    assert_eq!(source.connector_id, "local_files");
    assert!(!source.badged);

    let end = events
        .iter()
        .find_map(|e| match e {
            SessionEvent::ToolCallEnd(t) => Some(t),
            _ => None,
        })
        .expect("a tool_call_end");
    assert!(matches!(
        end.status,
        whelk_core::event::ToolCallStatus::Completed
    ));
    assert!(end
        .result
        .as_ref()
        .is_some_and(|r| r.contains("from the workspace")));
}

#[tokio::test]
async fn github_is_in_the_catalog_as_a_badged_connector() {
    let model = spawn_fake_model(text_stream("hi")).await;
    let hub = spawn_hub(4).await;
    let session_id = create_session(hub, &model).await;

    let (status, body) = request(
        hub,
        Method::GET,
        &format!("/session/{session_id}/connectors"),
        Some(TOKEN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let github = body["connectors"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == json!("github"))
        .expect("github in the catalog");
    assert_eq!(
        github["badged"],
        json!(true),
        "GitHub is a third-party connector"
    );
    assert_eq!(github["enabled"], json!(false), "off by default");

    let (status, body) = request(
        hub,
        Method::POST,
        &format!("/session/{session_id}/connectors/github"),
        Some(TOKEN),
        Some(json!({ "enabled": true })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["enabled"], json!(true));
}

async fn fetch_text(addr: SocketAddr, method: Method, path: &str) -> (StatusCode, String) {
    let mut sender = connect(addr).await;
    let req = Request::builder()
        .method(method)
        .uri(path)
        .header("host", "hub")
        .header("authorization", format!("Bearer {TOKEN}"))
        .body(Full::new(Bytes::new()))
        .unwrap();
    let resp = sender.send_request(req).await.unwrap();
    let status = resp.status();
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    (status, String::from_utf8_lossy(&bytes).into_owned())
}

#[tokio::test]
async fn a_catalog_connector_without_oauth_reports_not_required() {
    let model = spawn_fake_model(text_stream("hi")).await;
    let hub = spawn_hub(4).await;
    let session_id = create_session(hub, &model).await;

    let (status, body) = request(
        hub,
        Method::GET,
        &format!("/session/{session_id}/connectors"),
        Some(TOKEN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let find = |id: &str| {
        body["connectors"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["id"] == json!(id))
            .unwrap()
            .clone()
    };
    assert_eq!(find("local_files")["auth"], json!("not_required"));
    // GitHub signs in with the server's own gh, so the answer is what gh says,
    // never "not required": a phone must learn that gh is signed out.
    let github = find("github")["auth"].clone();
    assert!(
        github == json!("connected") || github == json!("needs_auth"),
        "{github}"
    );
}

struct EnvGuard(&'static str);
impl EnvGuard {
    fn set(key: &'static str, val: &str) -> Self {
        std::env::set_var(key, val);
        EnvGuard(key)
    }
}
impl Drop for EnvGuard {
    fn drop(&mut self) {
        std::env::remove_var(self.0);
    }
}

#[tokio::test]
async fn connector_auth_serves_the_hub_page_when_configured() {
    let oauth = whelk_server::oauth::provider::OAuthConfig::from_env()
        .with_provider("notion", "test-client-id", None)
        .with_callback_timeout(std::time::Duration::from_secs(2));
    let hub = spawn_hub_with_oauth(4, oauth).await;

    let (status, page) = fetch_text(hub, Method::GET, "/connectors/notion/auth").await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        page.contains("https://api.notion.com/v1/oauth/authorize"),
        "{page}"
    );
    assert!(page.contains("client_id=test-client-id"), "{page}");
    assert!(page.contains("code_challenge_method=S256"), "{page}");
    assert!(
        page.contains("redirect_uri=http%3A%2F%2F127.0.0.1%3A"),
        "{page}"
    );
}

#[tokio::test]
async fn connector_auth_is_400_when_not_configured() {
    let hub = spawn_hub_with_oauth(4, whelk_server::oauth::provider::OAuthConfig::from_env()).await;
    let (status, _) = request(
        hub,
        Method::GET,
        "/connectors/google_drive/auth",
        Some(TOKEN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn disconnect_wipes_and_is_idempotent() {
    let hub = spawn_hub(4).await;
    let (status, body) = request(
        hub,
        Method::POST,
        "/connectors/notion/disconnect",
        Some(TOKEN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["auth"], json!("needs_setup"));
    assert_eq!(body["revocation"], json!("unsupported"));
    assert!(body.get("revocation_error").is_none(), "{body}");
}

#[tokio::test]
async fn a_connector_access_grant_is_saved_and_shown_in_the_catalog() {
    let dir = std::env::temp_dir().join(format!("whelk-grant-route-{}", std::process::id()));
    let grants = whelk_server::connector_grants::GrantStore::at(dir.join("grants.json"));
    let (hub, _) = spawn_hub_with_sessions(SessionStore::new().with_grants(grants)).await;
    let set = |connector: &str, access: &str| {
        let path = format!("/connectors/{connector}/access");
        let body = json!({ "access": access });
        async move { request(hub, Method::POST, &path, Some(TOKEN), Some(body)).await }
    };

    let (status, body) = set("github", "read").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["access"], json!("read"));
    let (_, catalog) = request(hub, Method::GET, "/connectors", Some(TOKEN), None).await;
    let row = |id: &str| {
        catalog["connectors"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["id"] == id)
            .cloned()
            .unwrap()
    };
    assert_eq!(row("github")["access"], json!("read"));
    assert_eq!(row("notion")["access"], json!("write"));
    assert!(row("weather").get("access").is_none());

    assert_eq!(set("weather", "read").await.0, StatusCode::NOT_FOUND);
    assert_eq!(set("github", "admin").await.0, StatusCode::BAD_REQUEST);
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn google_drive_is_a_badged_mcp_backed_catalog_connector() {
    let model = spawn_fake_model(text_stream("hi")).await;
    let hub = spawn_hub(4).await;
    let session_id = create_session(hub, &model).await;

    let (status, body) = request(
        hub,
        Method::GET,
        &format!("/session/{session_id}/connectors"),
        Some(TOKEN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let drive = body["connectors"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == "google_drive")
        .expect("google_drive is in the catalog");
    assert_eq!(drive["badged"], json!(true));
    assert_eq!(drive["auth"], json!("needs_setup"));

    let (status, body) = request(
        hub,
        Method::POST,
        &format!("/session/{session_id}/connectors/google_drive"),
        Some(TOKEN),
        Some(json!({ "enabled": true })),
    )
    .await;
    // Until the Drive connector is replaced (RD-1006), enabling it is refused
    // with the sentence that says so, before any token is asked for.
    assert_eq!(status, StatusCode::NOT_IMPLEMENTED);
    assert!(
        body["error"]
            .as_str()
            .unwrap_or("")
            .contains("does not work end to end"),
        "{body}"
    );
}

#[tokio::test]
async fn enabling_notion_succeeds_now_that_it_is_first_party() {
    let model = spawn_fake_model(text_stream("hi")).await;
    let hub = spawn_hub(4).await;
    let session_id = create_session(hub, &model).await;

    let (status, body) = request(
        hub,
        Method::POST,
        &format!("/session/{session_id}/connectors/notion"),
        Some(TOKEN),
        Some(json!({ "enabled": true })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["enabled"], json!(true));

    let (_, list) = request(
        hub,
        Method::GET,
        &format!("/session/{session_id}/connectors"),
        Some(TOKEN),
        None,
    )
    .await;
    let notion = list["connectors"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == json!("notion"))
        .expect("notion in the catalog");
    assert_eq!(notion["badged"], json!(true));
    assert_eq!(notion["auth"], json!("needs_setup"));
}

#[tokio::test]
async fn enabling_the_broken_drive_connector_is_refused() {
    let model = spawn_fake_model(text_stream("hi")).await;
    let hub = spawn_hub(4).await;
    let session_id = create_session(hub, &model).await;

    let (status, body) = request(
        hub,
        Method::POST,
        &format!("/session/{session_id}/connectors/google_drive"),
        Some(TOKEN),
        Some(json!({ "enabled": true })),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_IMPLEMENTED, "{body}");
    assert!(
        body["error"]
            .as_str()
            .unwrap_or("")
            .contains("does not work end to end"),
        "{body}"
    );
}

async fn wait_until_loop_inactive(addr: SocketAddr, session_id: &str) -> Value {
    for _ in 0..100 {
        let (status, body) = request(
            addr,
            Method::GET,
            &format!("/session/{session_id}/loop"),
            Some(TOKEN),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        if body["active"] == json!(false) {
            return body;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("loop stayed active past the deadline");
}

#[tokio::test]
async fn a_loop_runs_its_budget_of_turns_then_stops() {
    let model = spawn_fake_model(text_stream("working")).await;
    let hub = spawn_hub(4).await;
    let session_id = create_session(hub, &model).await;

    let (status, body) = request(
        hub,
        Method::POST,
        &format!("/session/{session_id}/loop"),
        Some(TOKEN),
        Some(json!({ "prompt": "keep going", "max_iterations": 3 })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["ok"], json!(true));

    let events = read_events_until_dones(hub, &session_id, 3).await;
    assert_eq!(
        events
            .iter()
            .filter(|e| matches!(e, SessionEvent::Done))
            .count(),
        3
    );
    let status = wait_until_loop_inactive(hub, &session_id).await;
    assert_eq!(status["remaining"], json!(0));
}

#[tokio::test]
async fn the_loop_kill_switch_stops_it() {
    let model = spawn_fake_model(text_stream("working")).await;
    let hub = spawn_hub(4).await;
    let session_id = create_session(hub, &model).await;

    let (status, _) = request(
        hub,
        Method::POST,
        &format!("/session/{session_id}/loop"),
        Some(TOKEN),
        Some(json!({ "prompt": "keep going", "max_iterations": 500 })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let _ = read_events_until_done(hub, &session_id).await;
    let (status, body) = request(
        hub,
        Method::POST,
        &format!("/session/{session_id}/loop/stop"),
        Some(TOKEN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["stopped"], json!(true));

    wait_until_loop_inactive(hub, &session_id).await;
}

#[tokio::test]
async fn the_loop_stops_early_when_the_model_signals_done() {
    let model = spawn_fake_model(text_stream("all finished DONE_TOKEN")).await;
    let hub = spawn_hub(4).await;
    let session_id = create_session(hub, &model).await;

    let (status, _) = request(
        hub,
        Method::POST,
        &format!("/session/{session_id}/loop"),
        Some(TOKEN),
        Some(json!({ "prompt": "keep going", "max_iterations": 50, "done_marker": "DONE_TOKEN" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let _ = read_events_until_done(hub, &session_id).await;
    let s = wait_until_loop_inactive(hub, &session_id).await;
    assert_eq!(s["active"], json!(false));
}

#[tokio::test]
async fn start_loop_validates_input_and_reports_status() {
    let model = spawn_fake_model(text_stream("x")).await;
    let hub = spawn_hub(4).await;
    let session_id = create_session(hub, &model).await;
    let base = format!("/session/{session_id}/loop");

    let (s, _) = request(
        hub,
        Method::POST,
        &base,
        Some(TOKEN),
        Some(json!({ "max_iterations": 3 })),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);

    for bad in [json!(0), json!(100000)] {
        let (s, _) = request(
            hub,
            Method::POST,
            &base,
            Some(TOKEN),
            Some(json!({ "prompt": "go", "max_iterations": bad })),
        )
        .await;
        assert_eq!(s, StatusCode::BAD_REQUEST);
    }

    let (s, body) = request(hub, Method::GET, &base, Some(TOKEN), None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(body["active"], json!(false));
}

#[tokio::test]
async fn a_loop_stops_after_repeated_turn_errors_instead_of_grinding() {
    let (model, captured) = spawn_capturing_model(vec![]).await;
    let hub = spawn_hub(4).await;
    let session_id = create_session(hub, &model).await;

    let (status, _) = request(
        hub,
        Method::POST,
        &format!("/session/{session_id}/loop"),
        Some(TOKEN),
        Some(json!({ "prompt": "keep going", "max_iterations": 50 })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    wait_until_loop_inactive(hub, &session_id).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    let requests = captured.lock_recover().len();
    assert!(
        (1..=5).contains(&requests),
        "loop should stop after a few errored turns, not grind the budget; got {requests} requests"
    );
}

#[tokio::test]
async fn re_arming_an_active_loop_is_rejected_until_stopped() {
    let model = spawn_fake_model(text_stream("working")).await;
    let hub = spawn_hub(4).await;
    let session_id = create_session(hub, &model).await;
    let base = format!("/session/{session_id}/loop");

    let (s, _) = request(
        hub,
        Method::POST,
        &base,
        Some(TOKEN),
        Some(json!({ "prompt": "go", "max_iterations": 500 })),
    )
    .await;
    assert_eq!(s, StatusCode::OK);

    let (s, body) = request(
        hub,
        Method::POST,
        &base,
        Some(TOKEN),
        Some(json!({ "prompt": "again", "max_iterations": 10 })),
    )
    .await;
    assert_eq!(s, StatusCode::CONFLICT);
    assert!(body["error"].as_str().unwrap().contains("already active"));

    let (s, _) = request(
        hub,
        Method::POST,
        &format!("{base}/stop"),
        Some(TOKEN),
        None,
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    wait_until_loop_inactive(hub, &session_id).await;

    let (s, _) = request(
        hub,
        Method::POST,
        &base,
        Some(TOKEN),
        Some(json!({ "prompt": "go", "max_iterations": 2 })),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
}

#[tokio::test]
async fn a_message_queued_before_a_loop_runs_before_the_loop() {
    let responses: Vec<String> = (0..6).map(|_| text_stream("ok")).collect();
    let (model, captured) = spawn_capturing_model(responses).await;
    let hub = spawn_hub(4).await;
    let session_id = create_session(hub, &model).await;

    let (s, _) = request(
        hub,
        Method::POST,
        &format!("/session/{session_id}/message"),
        Some(TOKEN),
        Some(json!({ "text": "USER_MESSAGE_MARKER" })),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let (s, _) = request(
        hub,
        Method::POST,
        &format!("/session/{session_id}/loop"),
        Some(TOKEN),
        Some(json!({ "prompt": "LOOP_PROMPT_MARKER", "max_iterations": 3 })),
    )
    .await;
    assert_eq!(s, StatusCode::OK);

    let _ = read_events_until_dones(hub, &session_id, 4).await;
    wait_until_loop_inactive(hub, &session_id).await;
    tokio::time::sleep(Duration::from_millis(100)).await;

    let reqs = captured.lock_recover();
    let first = reqs[0].to_string();
    assert!(
        first.contains("USER_MESSAGE_MARKER"),
        "the queued message must run first"
    );
    assert!(
        !first.contains("LOOP_PROMPT_MARKER"),
        "the loop must not preempt the queued message"
    );
    let all = reqs
        .iter()
        .map(|r| r.to_string())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        all.contains("LOOP_PROMPT_MARKER"),
        "the loop still ran afterward"
    );
}

#[tokio::test]
async fn a_scoped_loop_advertises_only_its_allowed_tools() {
    let (model, captured) = spawn_capturing_model(vec![text_stream("hi")]).await;
    let hub = spawn_hub(4).await;
    let session_id = create_session(hub, &model).await;

    let (s, _) = request(
        hub,
        Method::POST,
        &format!("/session/{session_id}/loop"),
        Some(TOKEN),
        Some(json!({ "prompt": "go", "max_iterations": 1, "allowed_tools": ["read_file"] })),
    )
    .await;
    assert_eq!(s, StatusCode::OK);

    let _ = read_events_until_done(hub, &session_id).await;
    let reqs = captured.lock_recover();
    let first = reqs[0].to_string();
    assert!(
        first.contains("read_file"),
        "the allowed tool is advertised"
    );
    assert!(
        !first.contains("\"bash\""),
        "an out-of-scope tool must not be advertised: {first}"
    );
}

#[tokio::test]
async fn a_scoped_loop_denies_an_out_of_scope_tool_call_fail_closed() {
    let (model, captured) = spawn_capturing_model(vec![
        tool_call_stream("call-1", "bash", "{\"command\":\"ls\"}"),
        text_stream("done"),
    ])
    .await;
    let hub = spawn_hub(4).await;
    let session_id = create_session(hub, &model).await;

    let (s, _) = request(
        hub,
        Method::POST,
        &format!("/session/{session_id}/loop"),
        Some(TOKEN),
        Some(json!({ "prompt": "go", "max_iterations": 1, "allowed_tools": ["read_file"] })),
    )
    .await;
    assert_eq!(s, StatusCode::OK);

    let _ = read_events_until_done(hub, &session_id).await;
    wait_until_loop_inactive(hub, &session_id).await;
    tokio::time::sleep(Duration::from_millis(100)).await;

    let reqs = captured.lock_recover();
    assert!(reqs.len() >= 2, "a second round ran after the denial");
    let second = reqs[1].to_string();
    assert!(
        second.contains("pre-authorized scope"),
        "the denial is fed back to the model as the tool result: {second}"
    );
}

#[tokio::test]
async fn loop_status_reports_the_pre_authorized_scope() {
    let frames = vec![
        r#"data: {"choices":[{"index":0,"delta":{"role":"assistant","content":"work"}}]}"#
            .to_string()
            + "\n\n",
    ];
    let model = spawn_slow_fake_model(frames).await;
    let hub = spawn_hub(4).await;
    let session_id = create_session(hub, &model).await;

    let (s, _) = request(
        hub,
        Method::POST,
        &format!("/session/{session_id}/loop"),
        Some(TOKEN),
        Some(json!({
            "prompt": "go",
            "max_iterations": 5,
            "allowed_tools": ["write_file", "read_file"]
        })),
    )
    .await;
    assert_eq!(s, StatusCode::OK);

    let mut status = json!(null);
    for _ in 0..100 {
        let (_, body) = request(
            hub,
            Method::GET,
            &format!("/session/{session_id}/loop"),
            Some(TOKEN),
            None,
        )
        .await;
        if body["active"] == json!(true) {
            status = body;
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(status["active"], json!(true));
    assert_eq!(status["allowed_tools"], json!(["read_file", "write_file"]));

    assert_eq!(status["rule_flags"], json!([]));
    assert_eq!(status["hooks_run"], json!([]));

    let _ = request(
        hub,
        Method::POST,
        &format!("/session/{session_id}/loop/stop"),
        Some(TOKEN),
        None,
    )
    .await;
}

#[tokio::test]
async fn an_empty_scope_authorizes_no_tools_fail_closed() {
    let (model, captured) = spawn_capturing_model(vec![
        tool_call_stream("call-1", "read_file", "{\"path\":\"x\"}"),
        text_stream("done"),
    ])
    .await;
    let hub = spawn_hub(4).await;
    let session_id = create_session(hub, &model).await;

    let (s, _) = request(
        hub,
        Method::POST,
        &format!("/session/{session_id}/loop"),
        Some(TOKEN),
        Some(json!({ "prompt": "go", "max_iterations": 1, "allowed_tools": [] })),
    )
    .await;
    assert_eq!(s, StatusCode::OK);

    let _ = read_events_until_done(hub, &session_id).await;
    wait_until_loop_inactive(hub, &session_id).await;
    tokio::time::sleep(Duration::from_millis(100)).await;

    let reqs = captured.lock_recover();
    assert!(!reqs[0].to_string().contains("read_file") || reqs[0]["tools"] == json!([]));
    assert!(reqs.len() >= 2, "a round ran after the denial");
    assert!(
        reqs[1].to_string().contains("pre-authorized scope"),
        "the empty scope denied the tool: {}",
        reqs[1]
    );
}

#[tokio::test]
async fn a_scoped_loop_gates_connectors_by_declaration_fail_closed() {
    let (model, captured) = spawn_capturing_model(vec![
        tool_call_stream("call-1", "local_files.read_file", "{\"path\":\"x\"}"),
        text_stream("done"),
    ])
    .await;
    let hub = spawn_hub(4).await;
    let session_id = create_session(hub, &model).await;

    let (s, _) = request(
        hub,
        Method::POST,
        &format!("/session/{session_id}/connectors/local_files"),
        Some(TOKEN),
        Some(json!({ "enabled": true })),
    )
    .await;
    assert_eq!(s, StatusCode::OK);

    let (s, _) = request(
        hub,
        Method::POST,
        &format!("/session/{session_id}/loop"),
        Some(TOKEN),
        Some(json!({
            "prompt": "go",
            "max_iterations": 1,
            "allowed_connectors": ["github"]
        })),
    )
    .await;
    assert_eq!(s, StatusCode::OK);

    let _ = read_events_until_done(hub, &session_id).await;
    wait_until_loop_inactive(hub, &session_id).await;
    tokio::time::sleep(Duration::from_millis(100)).await;

    let reqs = captured.lock_recover();
    assert!(
        !reqs[0].to_string().contains("local_files.read_file"),
        "an out-of-scope connector's tool must not be advertised: {}",
        reqs[0]
    );
    assert!(reqs.len() >= 2, "a round ran after the denial");
    assert!(
        reqs[1].to_string().contains("pre-authorized scope"),
        "the connector call was denied out of scope: {}",
        reqs[1]
    );
}

#[tokio::test]
async fn loop_status_reports_the_connector_scope() {
    let frames = vec![
        r#"data: {"choices":[{"index":0,"delta":{"role":"assistant","content":"work"}}]}"#
            .to_string()
            + "\n\n",
    ];
    let model = spawn_slow_fake_model(frames).await;
    let hub = spawn_hub(4).await;
    let session_id = create_session(hub, &model).await;

    let (s, _) = request(
        hub,
        Method::POST,
        &format!("/session/{session_id}/loop"),
        Some(TOKEN),
        Some(json!({
            "prompt": "go",
            "max_iterations": 5,
            "allowed_connectors": ["local_files", "github"]
        })),
    )
    .await;
    assert_eq!(s, StatusCode::OK);

    let mut status = json!(null);
    for _ in 0..100 {
        let (_, body) = request(
            hub,
            Method::GET,
            &format!("/session/{session_id}/loop"),
            Some(TOKEN),
            None,
        )
        .await;
        if body["active"] == json!(true) {
            status = body;
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(status["active"], json!(true));
    assert_eq!(
        status["allowed_connectors"],
        json!(["github", "local_files"])
    );

    let _ = request(
        hub,
        Method::POST,
        &format!("/session/{session_id}/loop/stop"),
        Some(TOKEN),
        None,
    )
    .await;
}

#[tokio::test]
async fn web_search_is_in_the_catalog_as_a_badged_connector() {
    let model = spawn_fake_model(text_stream("hi")).await;
    let hub = spawn_hub(4).await;
    let session_id = create_session(hub, &model).await;

    let (status, body) = request(
        hub,
        Method::GET,
        &format!("/session/{session_id}/connectors"),
        Some(TOKEN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let web = body["connectors"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == json!("web_search"))
        .expect("web_search in the catalog");
    assert_eq!(
        web["badged"],
        json!(true),
        "web search egresses from the server"
    );
    assert_eq!(web["enabled"], json!(false), "off by default");
    assert_eq!(web["auth"], json!("not_required"));

    let (status, body) = request(
        hub,
        Method::POST,
        &format!("/session/{session_id}/connectors/web_search"),
        Some(TOKEN),
        Some(json!({ "enabled": true })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["enabled"], json!(true));
}

#[tokio::test]
async fn a_schedule_fires_a_loop_then_can_be_cancelled() {
    let _floor = EnvGuard::set("WHELK_MIN_SCHEDULE_INTERVAL_SECS", "1");
    let model = spawn_fake_model(text_stream("tick")).await;
    let hub = spawn_hub(4).await;
    let session_id = create_session(hub, &model).await;

    let (s, _) = request(
        hub,
        Method::POST,
        &format!("/session/{session_id}/schedule"),
        Some(TOKEN),
        Some(json!({ "interval_secs": 1, "prompt": "do the thing" })),
    )
    .await;
    assert_eq!(s, StatusCode::OK);

    let _ = read_events_until_done(hub, &session_id).await;

    let (s, body) = request(
        hub,
        Method::GET,
        &format!("/session/{session_id}/schedule"),
        Some(TOKEN),
        None,
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(body["active"], json!(true));
    assert_eq!(body["interval_secs"], json!(1));

    let (s, body) = request(
        hub,
        Method::DELETE,
        &format!("/session/{session_id}/schedule"),
        Some(TOKEN),
        None,
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(body["cancelled"], json!(true));

    let sched = format!("/session/{session_id}/schedule");
    let (_, body) = request(hub, Method::GET, &sched, Some(TOKEN), None).await;
    assert_eq!(body["active"], json!(false));

    let (s, _) = request(
        hub,
        Method::POST,
        &sched,
        Some(TOKEN),
        Some(json!({ "interval_secs": 1, "prompt": "again" })),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let events = read_events_until_dones(hub, &session_id, 2).await;
    assert!(
        events
            .iter()
            .filter(|e| matches!(e, SessionEvent::Done))
            .count()
            >= 2,
        "the re-armed schedule fired"
    );

    let _ = request(hub, Method::DELETE, &sched, Some(TOKEN), None).await;
}

#[tokio::test]
async fn schedule_validates_input() {
    let model = spawn_fake_model(text_stream("hi")).await;
    let hub = spawn_hub(4).await;
    let session_id = create_session(hub, &model).await;
    let base = format!("/session/{session_id}/schedule");

    for bad in [json!(0), json!(999_999_999u64)] {
        let (s, _) = request(
            hub,
            Method::POST,
            &base,
            Some(TOKEN),
            Some(json!({ "interval_secs": bad, "prompt": "x" })),
        )
        .await;
        assert_eq!(s, StatusCode::BAD_REQUEST);
    }
    let (s, _) = request(
        hub,
        Method::POST,
        &base,
        Some(TOKEN),
        Some(json!({ "interval_secs": 10 })),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);

    let (s, body) = request(hub, Method::GET, &base, Some(TOKEN), None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(body["active"], json!(false));
}

#[tokio::test]
async fn re_scheduling_is_rejected_until_cancelled() {
    let model = spawn_fake_model(text_stream("hi")).await;
    let hub = spawn_hub(4).await;
    let session_id = create_session(hub, &model).await;
    let base = format!("/session/{session_id}/schedule");

    let arm = json!({ "interval_secs": 10, "prompt": "x" });
    let (s, _) = request(hub, Method::POST, &base, Some(TOKEN), Some(arm.clone())).await;
    assert_eq!(s, StatusCode::OK);

    let (s, _) = request(hub, Method::POST, &base, Some(TOKEN), Some(arm.clone())).await;
    assert_eq!(s, StatusCode::CONFLICT);

    let (s, _) = request(hub, Method::DELETE, &base, Some(TOKEN), None).await;
    assert_eq!(s, StatusCode::OK);
    let (s, _) = request(hub, Method::POST, &base, Some(TOKEN), Some(arm)).await;
    assert_eq!(s, StatusCode::OK);
    let _ = request(hub, Method::DELETE, &base, Some(TOKEN), None).await;
}

#[tokio::test]
async fn mcp_gateway_is_404_when_disabled() {
    let hub = spawn_hub(1).await;
    let (status, body) = request(
        hub,
        Method::POST,
        "/mcp",
        Some(TOKEN),
        Some(json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} })),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(body["error"].as_str().unwrap().contains("gateway is off"));
}

#[tokio::test]
async fn mcp_gateway_requires_the_bearer_token() {
    let hub = spawn_hub_with_gateway(vec![], std::env::temp_dir()).await;
    let (status, _) = request(
        hub,
        Method::POST,
        "/mcp",
        None,
        Some(json!({ "jsonrpc": "2.0", "id": 1, "method": "ping" })),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn mcp_gateway_initialize_and_empty_tools_list() {
    let hub = spawn_hub_with_gateway(vec![], std::env::temp_dir()).await;

    let (status, body) = request(
        hub,
        Method::POST,
        "/mcp",
        Some(TOKEN),
        Some(json!({
            "jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": { "protocolVersion": "2025-06-18" }
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["result"]["protocolVersion"], "2025-06-18");
    assert_eq!(body["result"]["serverInfo"]["name"], "whelk-hub");

    let (status, body) = request(
        hub,
        Method::POST,
        "/mcp",
        Some(TOKEN),
        Some(json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {} })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["result"]["tools"].as_array().unwrap().len(), 0);
}

#[tokio::test]
async fn mcp_gateway_notification_gets_202_no_body() {
    let hub = spawn_hub_with_gateway(vec![], std::env::temp_dir()).await;
    let (status, body) = request(
        hub,
        Method::POST,
        "/mcp",
        Some(TOKEN),
        Some(json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    assert_eq!(body, Value::Null);
}

#[tokio::test]
async fn mcp_gateway_dispatches_a_real_connector_tool_end_to_end() {
    let dir = std::env::temp_dir().join(format!("whelk-gw-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("hello.txt"), "hi there").unwrap();

    let hub = spawn_hub_with_gateway(vec!["local_files".to_string()], dir.clone()).await;

    let (_, body) = request(
        hub,
        Method::POST,
        "/mcp",
        Some(TOKEN),
        Some(json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": {} })),
    )
    .await;
    let names: Vec<&str> = body["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert!(names.contains(&"local_files.read_file"));

    let (status, body) = request(
        hub,
        Method::POST,
        "/mcp",
        Some(TOKEN),
        Some(json!({
            "jsonrpc": "2.0", "id": 2, "method": "tools/call",
            "params": { "name": "local_files.read_file", "arguments": { "path": "hello.txt" } }
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["result"]["isError"], false);
    assert!(body["result"]["content"][0]["text"]
        .as_str()
        .unwrap()
        .contains("hi there"));

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn picked_files_round_trip_through_the_hub() {
    let hub = spawn_hub(2).await;

    let (status, body) = request(
        hub,
        Method::GET,
        "/connectors/google_drive/picked",
        Some(TOKEN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["files"].as_array().unwrap().len(), 0);

    let (status, body) = request(
        hub,
        Method::POST,
        "/connectors/google_drive/picked",
        Some(TOKEN),
        Some(json!({ "files": [
            { "id": "file-1", "name": "Q3 Notes", "mimeType": "application/vnd.google-apps.document" }
        ]})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["recorded"], 1);

    let (status, body) = request(
        hub,
        Method::GET,
        "/connectors/google_drive/picked",
        Some(TOKEN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["files"][0]["id"], "file-1");
    assert_eq!(body["files"][0]["name"], "Q3 Notes");
    assert!(body["files"][0]["picked_at"].as_i64().unwrap() > 0);
}

#[tokio::test]
async fn the_picked_routes_are_bearer_gated_like_everything_else() {
    let hub = spawn_hub(2).await;

    for (method, path) in [
        (Method::GET, "/connectors/google_drive/picker"),
        (Method::GET, "/connectors/google_drive/picked"),
        (Method::POST, "/connectors/google_drive/picked"),
    ] {
        let (status, _) = request(hub, method, path, None, Some(json!({ "files": [] }))).await;
        assert_eq!(
            status,
            StatusCode::UNAUTHORIZED,
            "{path} must require the bearer"
        );
    }
}

#[tokio::test]
async fn the_picker_is_drive_only_and_says_so() {
    let hub = spawn_hub(2).await;

    let (status, body) = request(
        hub,
        Method::GET,
        "/connectors/notion/picker",
        Some(TOKEN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(body["error"].as_str().unwrap().contains("no Picker flow"));
}

#[tokio::test]
async fn a_malformed_pick_is_refused_rather_than_half_recorded() {
    let hub = spawn_hub(2).await;

    let (status, body) = request(
        hub,
        Method::POST,
        "/connectors/google_drive/picked",
        Some(TOKEN),
        Some(json!({ "files": "not a list" })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(body["error"].as_str().unwrap().contains("files"));

    let (status, _) = request(
        hub,
        Method::POST,
        "/connectors/google_drive/picked",
        Some(TOKEN),
        Some(json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn a_pick_ticket_posts_once_and_only_for_its_own_connector() {
    let hub = spawn_hub(2).await;

    let (status, _) = request(
        hub,
        Method::POST,
        "/connectors/google_drive/picked",
        Some(TOKEN),
        Some(json!({ "files": [{ "id": "f1", "name": "One" }] })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, _) = request(
        hub,
        Method::POST,
        "/connectors/google_drive/picked",
        Some("not-a-ticket"),
        Some(json!({ "files": [] })),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (status, _) = request(
        hub,
        Method::GET,
        "/connectors/google_drive/picked",
        Some("not-a-ticket"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = request(hub, Method::GET, "/events", Some("not-a-ticket"), None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn recording_reports_what_was_stored_not_what_was_posted() {
    let hub = spawn_hub(2).await;

    let (status, body) = request(
        hub,
        Method::POST,
        "/connectors/google_drive/picked",
        Some(TOKEN),
        Some(json!({ "files": [
            { "id": "kept", "name": "Kept" },
            { "id": "", "name": "Nameless" }
        ]})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["recorded"], 1);
}

#[tokio::test]
async fn the_event_stream_matches_the_published_contract() {
    let contract: Value = serde_json::from_str(
        &std::fs::read_to_string(
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("contract/emitted-events.json"),
        )
        .expect("the contract file is where both sides expect it"),
    )
    .expect("the contract file is JSON");

    let may_emit: Vec<&str> = contract["may_emit"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();

    let model = spawn_fake_model(canned_completion()).await;
    let hub = spawn_hub(4).await;
    let session_id = create_session(hub, &model).await;

    for body in [
        json!({ "text": "hi" }),
        json!({ "text": "actually, stop", "queue_id": "q-7" }),
        json!({ "text": "actually, stop", "queue_id": "q-7" }),
    ] {
        let (status, _) = request(
            hub,
            Method::POST,
            &format!("/session/{session_id}/message"),
            Some(TOKEN),
            Some(body),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
    }

    let events = read_events_until_dones(hub, &session_id, 2).await;
    assert!(!events.is_empty(), "the turns produced events");
    let announced = events
        .iter()
        .position(|e| matches!(e, SessionEvent::PromptDequeued(d) if d.queue_id.0 == "q-7"))
        .expect("the server names the follow-up it starts, so the app can place the user turn");
    assert!(
        matches!(
            events.get(announced + 1),
            Some(SessionEvent::TurnAccepted(_))
        ),
        "the announcement comes right before the turn it starts"
    );
    // Both turns' done events must land in the export. Poll the export until
    // they do, rather than sleep for a fixed time (WHK-1581).
    let done_count = |archive: &serde_json::Value| {
        archive["events"]
            .as_array()
            .map(|events| {
                events
                    .iter()
                    .filter(|logged| logged["event"]["type"] == "done")
                    .count()
            })
            .unwrap_or(0)
    };
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(10);
    let archive = loop {
        let (_, archive) = request(
            hub,
            Method::GET,
            &format!("/session/{session_id}/export"),
            Some(TOKEN),
            None,
        )
        .await;
        if done_count(&archive) >= 2 || tokio::time::Instant::now() >= deadline {
            break archive;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    };
    assert_eq!(
        done_count(&archive),
        2,
        "a queue_id posted twice runs one turn"
    );

    for event in &events {
        assert!(
            may_emit.contains(&event.type_tag()),
            "the server emitted `{}`, which the contract does not list",
            event.type_tag()
        );
    }

    for event in &events {
        if let SessionEvent::MessageStart(start) = event {
            assert!(
                !matches!(start.role, whelk_core::event::Role::User),
                "the server emitted a user-role message_start; the app owns the \
                 user's side of the record and would then write it twice"
            );
        }
    }

    assert!(
        !events
            .iter()
            .any(|e| matches!(e, SessionEvent::AgentBoundary(_))),
        "the arm/disarm divider is the app's to write, never streamed"
    );

    assert!(
        matches!(events.last(), Some(SessionEvent::Done)),
        "`done` is always the last event of a generation attempt"
    );

    assert_eq!(
        contract["replay_from_start"].as_i64(),
        Some(-1),
        "the replay sentinel both clients send"
    );
}

#[tokio::test]
async fn the_version_handshake_answers() {
    let hub = spawn_hub(4).await;
    let (status, body) = request(hub, Method::GET, "/app", Some(TOKEN), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["name"], "whelk-hub");
    let fixture = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../WhelkKit/Tests/WhelkKitTests/Fixtures/wire/protocol.json"
    );
    let raw = std::fs::read_to_string(fixture)
        .unwrap_or_else(|error| panic!("shared protocol fixture unreadable at {fixture}: {error}"));
    let pinned: Value = serde_json::from_str(&raw).expect("the fixture is not JSON");
    let pinned = pinned["protocol"]
        .as_u64()
        .expect("the fixture has no protocol number");
    assert_eq!(
        body["protocol"].as_u64(),
        Some(pinned),
        "the server's protocol number and the shared fixture disagree"
    );
    assert!(
        body["version"].as_str().is_some_and(|v| !v.is_empty()),
        "a handshake with no version cannot be checked against anything"
    );
}

async fn turn_answering(
    hub: SocketAddr,
    session_id: &str,
    text: &str,
    option_id: &str,
    turn_number: usize,
    answered: &mut std::collections::HashSet<String>,
) -> Vec<SessionEvent> {
    let (status, _) = request(
        hub,
        Method::POST,
        &format!("/session/{session_id}/message"),
        Some(TOKEN),
        Some(serde_json::json!({ "text": text })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let mut sender = connect(hub).await;
    let req = Request::builder()
        .method(Method::GET)
        .uri(format!("/events?session={session_id}&since=-1"))
        .header("host", "hub")
        .header("authorization", format!("Bearer {TOKEN}"))
        .body(Full::new(Bytes::new()))
        .unwrap();
    let resp = sender.send_request(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    let mut parser = SseParser::new();
    let mut fresh = Vec::new();
    let mut body = resp.into_body();
    let mut done_seen = 0usize;
    let read = async {
        while let Some(frame) = body.frame().await {
            let Ok(data) = frame.unwrap().into_data() else {
                continue;
            };
            for sse in parser.feed(&data) {
                let event: SessionEvent = serde_json::from_str(&sse.data).unwrap();
                if let SessionEvent::PermissionRequest(p) = &event {
                    if answered.insert(p.request_id.0.clone()) {
                        let req_id = p.request_id.0.clone();
                        let (status, _) = request(
                            hub,
                            Method::POST,
                            &format!("/session/{session_id}/permissions/{req_id}"),
                            Some(TOKEN),
                            Some(serde_json::json!({ "option_id": option_id })),
                        )
                        .await;
                        assert_eq!(status, StatusCode::OK);
                        fresh.push(event.clone());
                    }
                    continue;
                }
                let done = matches!(event, SessionEvent::Done);
                fresh.push(event);
                if done {
                    done_seen += 1;
                    if done_seen == turn_number {
                        return;
                    }
                }
            }
        }
    };
    tokio::time::timeout(std::time::Duration::from_secs(10), read)
        .await
        .expect("turn reached `done` before timeout");
    assert_eq!(done_seen, turn_number, "read this turn to completion");
    fresh
}

fn permission_requests(events: &[SessionEvent]) -> Vec<&whelk_core::event::PermissionRequest> {
    events
        .iter()
        .filter_map(|e| match e {
            SessionEvent::PermissionRequest(p) => Some(p),
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn an_always_answer_for_one_program_does_not_cover_another() {
    let ws = TempWorkspace::new();
    let (model, _captured) = spawn_capturing_model(vec![
        tool_call_stream("call_1", "bash", r#"{"command":"git status"}"#),
        tool_call_stream("call_2", "bash", r#"{"command":"rm -rf ."}"#),
        text_stream("Done."),
    ])
    .await;
    let hub = spawn_hub(4).await;
    let session_id = create_session_ws(hub, &model, ws.as_str()).await;

    let events = turn_answering(
        hub,
        &session_id,
        "check the repo",
        "always",
        1,
        &mut Default::default(),
    )
    .await;

    let asks = permission_requests(&events);
    assert_eq!(
        asks.len(),
        2,
        "the second command runs a program nobody approved, so it must ask again"
    );
    assert_eq!(
        asks[0].always_scope.as_deref(),
        Some(["git".to_string()].as_slice()),
        "the card must say what the durable answer covers"
    );
    assert_eq!(
        asks[1].always_scope.as_deref(),
        Some(["rm".to_string()].as_slice())
    );
}

#[tokio::test]
async fn an_always_answer_covers_the_same_program_again() {
    let ws = TempWorkspace::new();
    let (model, _captured) = spawn_capturing_model(vec![
        tool_call_stream("call_1", "bash", r#"{"command":"git status"}"#),
        tool_call_stream("call_2", "bash", r#"{"command":"git log -1"}"#),
        text_stream("Done."),
    ])
    .await;
    let hub = spawn_hub(4).await;
    let session_id = create_session_ws(hub, &model, ws.as_str()).await;

    let events = turn_answering(
        hub,
        &session_id,
        "check the repo",
        "always",
        1,
        &mut Default::default(),
    )
    .await;

    assert_eq!(
        permission_requests(&events).len(),
        1,
        "the same program a second time is what the answer was given for"
    );
}

#[tokio::test]
async fn a_chained_command_is_scoped_to_every_program_it_runs() {
    let ws = TempWorkspace::new();
    let (model, _captured) = spawn_capturing_model(vec![
        tool_call_stream("call_1", "bash", r#"{"command":"cd sub && rm -rf ."}"#),
        text_stream("Done."),
    ])
    .await;
    let hub = spawn_hub(4).await;
    let session_id = create_session_ws(hub, &model, ws.as_str()).await;

    let events = turn_answering(
        hub,
        &session_id,
        "clean up",
        "always",
        1,
        &mut Default::default(),
    )
    .await;

    let asks = permission_requests(&events);
    assert_eq!(asks.len(), 1);
    assert_eq!(
        asks[0].always_scope.as_deref(),
        Some(["cd".to_string(), "rm".to_string()].as_slice()),
        "the answer covers every program the line runs, and says so"
    );
}

#[tokio::test]
async fn an_always_answer_lasts_for_the_session() {
    let ws = TempWorkspace::new();
    let (model, _captured) = spawn_capturing_model(vec![
        tool_call_stream("call_1", "bash", r#"{"command":"git status"}"#),
        text_stream("Done."),
        tool_call_stream("call_2", "bash", r#"{"command":"git status"}"#),
        text_stream("Done again."),
    ])
    .await;
    let hub = spawn_hub(4).await;
    let session_id = create_session_ws(hub, &model, ws.as_str()).await;

    let mut answered = std::collections::HashSet::new();
    let first = turn_answering(
        hub,
        &session_id,
        "check the repo",
        "always",
        1,
        &mut answered,
    )
    .await;
    assert_eq!(permission_requests(&first).len(), 1);

    let second = turn_answering(
        hub,
        &session_id,
        "check it again",
        "always",
        2,
        &mut answered,
    )
    .await;
    assert_eq!(
        permission_requests(&second).len(),
        0,
        "the next turn asked again, but the answer was for the whole session"
    );
}

async fn spawn_hub_with_upstreams(upstreams: Vec<(&str, &str)>) -> SocketAddr {
    spawn_hub_routed(upstreams, vec![]).await
}

async fn spawn_hub_routed(
    upstreams: Vec<(&str, &str)>,
    rules: Vec<(whelk_core::routing::RouterTask, &str, &str)>,
) -> SocketAddr {
    let routes = whelk_server::route_table::RouteTable::of(
        rules
            .into_iter()
            .map(|(task, server, model)| whelk_core::routing::PinnedRule {
                task,
                server_id: server.to_string(),
                model: model.to_string(),
            })
            .collect(),
    );
    spawn_hub_proxy(upstreams, routes).await
}

async fn spawn_hub_proxy(
    upstreams: Vec<(&str, &str)>,
    routes: whelk_server::route_table::RouteTable,
) -> SocketAddr {
    spawn_hub_proxy_exposed(
        upstreams
            .into_iter()
            .map(|(name, url)| (name, url, whelk_server::upstream::Exposure::Local))
            .collect(),
        routes,
    )
    .await
}

async fn spawn_hub_proxy_exposed(
    upstreams: Vec<(&str, &str, whelk_server::upstream::Exposure)>,
    routes: whelk_server::route_table::RouteTable,
) -> SocketAddr {
    let registry = whelk_server::upstream::UpstreamRegistry::of(
        upstreams
            .into_iter()
            .map(|(name, url, exposure)| whelk_server::upstream::Upstream {
                name: name.to_string(),
                base_url: url.trim_end_matches('/').to_string(),
                exposure,
                api_key: None,
            })
            .collect(),
    );
    spawn_hub_registry(registry, routes).await
}

async fn spawn_hub_registry(
    registry: whelk_server::upstream::UpstreamRegistry,
    routes: whelk_server::route_table::RouteTable,
) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let state = Arc::new(AppState {
        config: HubConfig {
            bind: addr,
            token: TOKEN.to_string(),
            max_concurrent_turns: 4,
        },
        sessions: SessionStore::new(),
        push_devices: whelk_server::push::DeviceRegistry::with_path(
            std::env::temp_dir().join(format!("whelk-test-devices-px-{}.json", addr.port())),
        ),
        push_relay: None,
        turn_semaphore: Arc::new(tokio::sync::Semaphore::new(4)),
        token_store: whelk_server::oauth::store::TokenStore::with_service(format!(
            "whelk-server-test-px-{}-{}",
            std::process::id(),
            addr.port()
        )),
        auth_flows: Arc::new(tokio::sync::Semaphore::new(
            whelk_server::http::MAX_INFLIGHT_AUTH_FLOWS,
        )),
        oauth: whelk_server::oauth::provider::OAuthConfig::from_env(),
        picker: None,
        decision_audit: whelk_server::decision_audit::DecisionAudit::default(),
        gateway_pool: whelk_server::gateway_pool::GatewayPool::new(),
        plugin_manager: whelk_server::plugin_manager::PluginManager::new(),
        proxy: whelk_server::proxy::ProxyState::with_routes(registry, routes),
        pick_tickets: whelk_server::oauth::picker::TicketStore::new(),
        overlay_peers: whelk_server::overlay::PeerRegistry::with_path(std::env::temp_dir().join(
            format!(
                "whelk-test-overlay-{}-{}.json",
                std::process::id(),
                addr.port()
            ),
        )),
        overlay: whelk_server::config::OverlayConfig {
            enabled: true,
            endpoint: "server.example:51820".to_string(),
            public_key: "xTIBA5rboUvnH4htodjb6e697QjLERt1NAB4mZqp8Dg=".to_string(),
            interface: "wg-test".to_string(),
            reach: "solo".to_string(),
            listen_port: 51820,
            manage_interface: false,
        },
        overlay_device: std::sync::Arc::new(NoDevice),
        licensing: whelk_server::licensing::Licensing::open(std::env::temp_dir().join(format!(
            "whelk-server-test-licensing-{}-{}.json",
            std::process::id(),
            addr.port()
        ))),
        picked_files: whelk_server::oauth::picker::PickedFileStore::with_path(
            std::env::temp_dir().join(format!(
                "whelk-server-test-picks-px-{}-{}.json",
                std::process::id(),
                addr.port()
            )),
        ),
        gateway: whelk_server::config::GatewayConfig {
            tools: None,
            skills_dir: std::env::temp_dir(),
            work: false,
            enabled: false,
            connectors: vec![],
            workspace: std::env::temp_dir(),
        },
        partner_rate: whelk_server::http::PartnerRate::default(),
        env_report: Default::default(),
        model_pulls: Default::default(),
        model_host: Default::default(),
        products: Default::default(),
        ingress: Default::default(),
        work_root: std::env::temp_dir().join(format!(
            "whelk-test-work-{}-{}",
            std::process::id(),
            addr.port()
        )),
        sync_store: whelk_server::sync_store::SyncStore::with_root(sync_root()),
        sync_links: Default::default(),
        mcp_servers: Default::default(),
        enterprise: Default::default(),
    });
    tokio::spawn(whelk_server::serve(state, listener));
    addr
}

async fn request_text(
    addr: SocketAddr,
    method: Method,
    path: &str,
    body: Option<Value>,
) -> (StatusCode, String, String) {
    let mut sender = connect(addr).await;
    let payload = body.map(|v| v.to_string()).unwrap_or_default();
    let req = Request::builder()
        .method(method)
        .uri(path)
        .header("host", "hub")
        .header("content-type", "application/json")
        .header("authorization", format!("Bearer {TOKEN}"))
        .body(Full::new(Bytes::from(payload)))
        .unwrap();
    let resp = sender.send_request(req).await.unwrap();
    let status = resp.status();
    let content_type = resp
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_string();
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        String::from_utf8_lossy(&bytes).to_string(),
        content_type,
    )
}

#[tokio::test]
async fn a_qualified_model_reaches_its_upstream_with_the_qualifier_stripped() {
    let (upstream_url, captured) = spawn_capturing_model(vec![
        "data: {\"choices\":[{\"delta\":{\"content\":\"hi\"}}]}\n\ndata: [DONE]\n\n".to_string(),
    ])
    .await;
    let hub = spawn_hub_with_upstreams(vec![("lmstudio", &format!("{upstream_url}/v1"))]).await;

    let (status, _, _) = request_text(
        hub,
        Method::POST,
        "/v1/chat/completions",
        Some(json!({ "model": "lmstudio/qwen3", "messages": [], "stream": true })),
    )
    .await;

    assert_eq!(status, StatusCode::OK);
    let seen = captured.lock_recover();
    assert_eq!(seen.len(), 1, "the upstream was asked exactly once");
    assert_eq!(
        seen[0]["model"], "qwen3",
        "the upstream is told the model it knows, never the server's qualified id"
    );
}

#[tokio::test]
async fn an_sse_answer_passes_through_unchanged() {
    let stream = "data: {\"choices\":[{\"delta\":{\"content\":\"one\"}}]}\n\n\
                  data: {\"choices\":[{\"delta\":{\"content\":\" two\"}}]}\n\n\
                  data: [DONE]\n\n";
    let (upstream_url, _) = spawn_capturing_model(vec![stream.to_string()]).await;
    let hub = spawn_hub_with_upstreams(vec![("local", &format!("{upstream_url}/v1"))]).await;

    let (status, body, content_type) = request_text(
        hub,
        Method::POST,
        "/v1/chat/completions",
        Some(json!({ "model": "local/any", "messages": [], "stream": true })),
    )
    .await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body, stream,
        "the upstream's frames are this response's frames"
    );
    assert!(
        content_type.contains("text/event-stream"),
        "the content type has to carry, or the caller parses a stream as a document: got {content_type:?}"
    );
}

#[tokio::test]
async fn the_catalog_aggregates_every_upstream_and_qualifies_each_id() {
    let catalog = |ids: &str| format!("{{\"object\":\"list\",\"data\":[{ids}]}}", ids = ids);
    let (first, _) =
        spawn_capturing_model(vec![catalog("{\"id\":\"qwen3\"},{\"id\":\"phi4\"}")]).await;
    let (second, _) = spawn_capturing_model(vec![catalog("{\"id\":\"qwen3\"}")]).await;

    let hub = spawn_hub_with_upstreams(vec![
        ("lmstudio", &format!("{first}/v1")),
        ("workstation", &format!("{second}/v1")),
    ])
    .await;

    let (status, body) = request(hub, Method::GET, "/v1/models", Some(TOKEN), None).await;
    assert_eq!(status, StatusCode::OK);

    let ids: Vec<&str> = body["data"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["id"].as_str().unwrap())
        .collect();

    assert!(ids.contains(&"lmstudio/qwen3"));
    assert!(ids.contains(&"lmstudio/phi4"));
    assert!(
        ids.contains(&"workstation/qwen3"),
        "the same model on two stacks stays two entries: that is what the qualifier is for"
    );
    assert_eq!(
        body["data"][0]["whelk_exposure"], "local",
        "the badge survives the extra hop, or a cloud turn reads as a local one"
    );
}

#[tokio::test]
async fn a_hub_with_no_upstreams_refuses_the_proxy_routes() {
    let hub = spawn_hub_with_upstreams(vec![]).await;

    for (method, path) in [
        (Method::GET, "/v1/models"),
        (Method::POST, "/v1/chat/completions"),
        (Method::POST, "/v1/embeddings"),
    ] {
        let (status, body) = request(hub, method, path, Some(TOKEN), Some(json!({}))).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
        assert!(
            body["error"]["message"]
                .as_str()
                .unwrap_or_default()
                .contains("WHELK_UPSTREAMS"),
            "the message has to name the setting that fixes it: {body}"
        );
    }
}

#[tokio::test]
async fn the_proxy_routes_require_the_bearer() {
    let (upstream_url, _) = spawn_capturing_model(vec!["{}".to_string()]).await;
    let hub = spawn_hub_with_upstreams(vec![("local", &format!("{upstream_url}/v1"))]).await;

    let (status, _) = request(hub, Method::GET, "/v1/models", None, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (status, _) = request(
        hub,
        Method::POST,
        "/v1/chat/completions",
        None,
        Some(json!({ "model": "local/any" })),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn a_request_with_no_model_is_refused_with_a_message_that_says_what_to_ask() {
    let (upstream_url, captured) = spawn_capturing_model(vec!["{}".to_string()]).await;
    let hub = spawn_hub_with_upstreams(vec![("local", &format!("{upstream_url}/v1"))]).await;

    let (status, body) = request(
        hub,
        Method::POST,
        "/v1/chat/completions",
        Some(TOKEN),
        Some(json!({ "messages": [] })),
    )
    .await;

    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(body["error"]["message"]
        .as_str()
        .unwrap_or_default()
        .contains("/v1/models"));
    assert!(
        captured.lock_recover().is_empty(),
        "nothing was dialed for a request that could never be routed"
    );
}

#[tokio::test]
async fn an_unreachable_upstream_is_named_in_the_error() {
    let dead = {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        drop(listener);
        format!("http://{addr}/v1")
    };
    let hub = spawn_hub_with_upstreams(vec![("workstation", &dead)]).await;

    let (status, body) = request(
        hub,
        Method::POST,
        "/v1/chat/completions",
        Some(TOKEN),
        Some(json!({ "model": "workstation/any", "messages": [] })),
    )
    .await;

    assert_eq!(status, StatusCode::BAD_GATEWAY);
    let message = body["error"]["message"].as_str().unwrap_or_default();
    assert!(
        message.contains("workstation"),
        "failure copy keeps the real name, or one sentence covers four stacks: {message}"
    );
}

async fn spawn_streaming_model(frames: Vec<String>, gap: Duration) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                break;
            };
            let io = TokioIo::new(stream);
            let frames = frames.clone();
            tokio::spawn(async move {
                let service = service_fn(move |_req: Request<Incoming>| {
                    let frames = frames.clone();
                    async move {
                        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
                        tokio::spawn(async move {
                            for frame in frames {
                                tokio::time::sleep(gap).await;
                                if tx
                                    .send(Ok::<_, Infallible>(Frame::data(Bytes::from(frame))))
                                    .is_err()
                                {
                                    return;
                                }
                            }
                        });
                        Ok::<_, Infallible>(
                            Response::builder()
                                .status(200)
                                .header("content-type", "text/event-stream")
                                .body(StreamBody::new(UnboundedReceiverStream::new(rx)))
                                .unwrap(),
                        )
                    }
                });
                let _ = hyper::server::conn::http1::Builder::new()
                    .serve_connection(io, service)
                    .await;
            });
        }
    });
    format!("http://{addr}")
}

#[tokio::test]
async fn the_anthropic_messages_ingress_translates_a_request_and_streams_anthropic_events() {
    let (upstream_url, captured) = spawn_capturing_model(vec![
        "data: {\"choices\":[{\"delta\":{\"role\":\"assistant\",\"content\":\"Hel\"}}]}\n\ndata: {\"choices\":[{\"delta\":{\"content\":\"lo\"},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n".to_string(),
    ])
    .await;
    let hub = spawn_hub_with_upstreams(vec![("local", &format!("{upstream_url}/v1"))]).await;

    let (status, body, content_type) = request_text(
        hub,
        Method::POST,
        "/v1/messages",
        Some(json!({
            "model": "local/qwen3",
            "max_tokens": 64,
            "messages": [{ "role": "user", "content": "hi" }],
            "stream": true
        })),
    )
    .await;

    assert_eq!(status, StatusCode::OK);
    assert!(
        content_type.starts_with("text/event-stream"),
        "the ingress streams: {content_type}"
    );
    assert!(body.contains("event: message_start"), "{body}");
    assert!(body.contains("event: content_block_start"), "{body}");
    assert!(
        body.contains("text_delta") && body.contains("\"text\":\"Hel\""),
        "the OpenAI text deltas reach the caller as Anthropic text_delta events: {body}"
    );
    assert!(body.contains("event: message_stop"), "{body}");
    assert!(
        body.contains("end_turn"),
        "the OpenAI stop maps to the Anthropic end_turn stop reason: {body}"
    );

    let seen = captured.lock_recover();
    assert_eq!(seen.len(), 1, "the upstream was asked once");
    assert_eq!(
        seen[0]["model"], "qwen3",
        "the Anthropic model id is resolved and the upstream gets the bare model"
    );
    assert_eq!(seen[0]["stream"], json!(true));
    let forwarded = seen[0]["messages"].as_array().expect("messages array");
    assert!(
        forwarded
            .iter()
            .any(|m| m["role"] == "user" && m["content"] == "hi"),
        "the Anthropic message is translated to an OpenAI user message: {:?}",
        seen[0]
    );
}

#[tokio::test]
async fn a_stream_that_arrives_in_pieces_is_carried_to_the_last_frame() {
    let frames = vec![
        "data: {\"choices\":[{\"delta\":{\"content\":\"one\"}}]}\n\n".to_string(),
        "data: {\"choices\":[{\"delta\":{\"content\":\" two\"}}]}\n\n".to_string(),
        "data: [DONE]\n\n".to_string(),
    ];
    let upstream = spawn_streaming_model(frames.clone(), Duration::from_millis(60)).await;
    let hub = spawn_hub_with_upstreams(vec![("local", &format!("{upstream}/v1"))]).await;

    let (status, body, _) = request_text(
        hub,
        Method::POST,
        "/v1/chat/completions",
        Some(json!({ "model": "local/any", "messages": [], "stream": true })),
    )
    .await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body,
        frames.concat(),
        "every frame has to arrive, including the ones sent after the head was read"
    );
}

#[tokio::test]
async fn a_chain_falls_past_a_dead_step_to_a_live_one() {
    let dead = {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        drop(listener);
        format!("http://{addr}/v1")
    };
    let (alive_url, captured) = spawn_capturing_model(vec![
        "{\"object\":\"list\",\"data\":[{\"id\":\"llama\"}]}".to_string(),
        "data: {\"choices\":[{\"delta\":{\"content\":\"hi\"}}]}\n\ndata: [DONE]\n\n".to_string(),
    ])
    .await;

    let hub = spawn_hub_routed(
        vec![("first", &dead), ("second", &format!("{alive_url}/v1"))],
        vec![
            (whelk_core::routing::RouterTask::Code, "first", "qwen3"),
            (whelk_core::routing::RouterTask::Code, "second", "llama"),
        ],
    )
    .await;

    let (status, body, _) = request_text(
        hub,
        Method::POST,
        "/v1/chat/completions",
        Some(json!({ "model": "whelk/code", "messages": [], "stream": true })),
    )
    .await;

    assert_eq!(status, StatusCode::OK, "the live step answered");
    assert!(body.contains("hi"));

    let seen = captured.lock_recover();
    assert_eq!(seen.len(), 1, "the second step was asked exactly once");
    assert_eq!(
        seen[0]["model"], "llama",
        "the surviving step's own model is forwarded, never the virtual id"
    );
}

#[tokio::test]
async fn a_fallen_back_turn_says_so_in_a_header() {
    let dead = {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        drop(listener);
        format!("http://{addr}/v1")
    };
    let (alive_url, _) = spawn_capturing_model(vec!["data: [DONE]\n\n".to_string()]).await;

    let hub = spawn_hub_routed(
        vec![("first", &dead), ("second", &format!("{alive_url}/v1"))],
        vec![
            (whelk_core::routing::RouterTask::General, "first", "a"),
            (whelk_core::routing::RouterTask::General, "second", "b"),
        ],
    )
    .await;

    let mut sender = connect(hub).await;
    let req = Request::builder()
        .method(Method::POST)
        .uri("/v1/chat/completions")
        .header("host", "hub")
        .header("content-type", "application/json")
        .header("authorization", format!("Bearer {TOKEN}"))
        .body(Full::new(Bytes::from(
            json!({ "model": "whelk/general", "messages": [] }).to_string(),
        )))
        .unwrap();
    let resp = sender.send_request(req).await.unwrap();

    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(
        resp.headers()
            .get("x-whelk-routing")
            .and_then(|v| v.to_str().ok()),
        Some("fell-back"),
        "attribution is a trust requirement, not a nicety"
    );
}

#[tokio::test]
async fn a_turn_says_which_upstream_answered_and_whether_it_left_the_network() {
    let dead = {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        drop(listener);
        format!("http://{addr}/v1")
    };
    let (alive_url, _) = spawn_capturing_model(vec!["data: [DONE]\n\n".to_string()]).await;

    let routes = whelk_server::route_table::RouteTable::of(vec![
        whelk_core::routing::PinnedRule {
            task: whelk_core::routing::RouterTask::Research,
            server_id: "box".to_string(),
            model: "qwen3".to_string(),
        },
        whelk_core::routing::PinnedRule {
            task: whelk_core::routing::RouterTask::Research,
            server_id: "anthropic".to_string(),
            model: "claude".to_string(),
        },
    ]);
    let hub = spawn_hub_proxy_exposed(
        vec![
            ("box", &dead, whelk_server::upstream::Exposure::Local),
            (
                "anthropic",
                &format!("{alive_url}/v1"),
                whelk_server::upstream::Exposure::Cloud,
            ),
        ],
        routes,
    )
    .await;

    let mut sender = connect(hub).await;
    let req = Request::builder()
        .method(Method::POST)
        .uri("/v1/chat/completions")
        .header("host", "hub")
        .header("content-type", "application/json")
        .header("authorization", format!("Bearer {TOKEN}"))
        .body(Full::new(Bytes::from(
            json!({ "model": "whelk/research", "messages": [] }).to_string(),
        )))
        .unwrap();
    let resp = sender.send_request(req).await.unwrap();

    assert_eq!(resp.status(), StatusCode::OK);
    let header = |name: &str| {
        resp.headers()
            .get(name)
            .and_then(|v| v.to_str().ok())
            .map(str::to_string)
    };
    assert_eq!(
        header("x-whelk-upstream").as_deref(),
        Some("anthropic"),
        "the turn names the step that answered, not the one it was sent to"
    );
    assert_eq!(
        header("x-whelk-exposure").as_deref(),
        Some("cloud"),
        "a turn that left the network says so, per turn, which is what the badge is drawn from"
    );
    assert_eq!(header("x-whelk-routing").as_deref(), Some("fell-back"));
}

#[tokio::test]
async fn a_turn_that_ran_where_it_was_sent_says_that_instead() {
    let (alive_url, _) = spawn_capturing_model(vec!["data: [DONE]\n\n".to_string()]).await;
    let hub = spawn_hub_with_upstreams(vec![("only", &format!("{alive_url}/v1"))]).await;

    let mut sender = connect(hub).await;
    let req = Request::builder()
        .method(Method::POST)
        .uri("/v1/chat/completions")
        .header("host", "hub")
        .header("content-type", "application/json")
        .header("authorization", format!("Bearer {TOKEN}"))
        .body(Full::new(Bytes::from(
            json!({ "model": "only/qwen3", "messages": [] }).to_string(),
        )))
        .unwrap();
    let resp = sender.send_request(req).await.unwrap();

    assert_eq!(
        resp.headers()
            .get("x-whelk-routing")
            .and_then(|v| v.to_str().ok()),
        Some("as-selected")
    );
    assert_eq!(
        resp.headers()
            .get("x-whelk-upstream")
            .and_then(|v| v.to_str().ok()),
        Some("only")
    );
    assert_eq!(
        resp.headers()
            .get("x-whelk-exposure")
            .and_then(|v| v.to_str().ok()),
        Some("local"),
        "a local turn is badged from the same header, so a client never has to guess"
    );
}

#[tokio::test]
async fn an_explicitly_named_model_does_not_fall_back() {
    let dead = {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        drop(listener);
        format!("http://{addr}/v1")
    };
    let (alive_url, captured) = spawn_capturing_model(vec!["data: [DONE]\n\n".to_string()]).await;

    let hub = spawn_hub_routed(
        vec![("first", &dead), ("second", &format!("{alive_url}/v1"))],
        vec![
            (whelk_core::routing::RouterTask::General, "first", "a"),
            (whelk_core::routing::RouterTask::General, "second", "b"),
        ],
    )
    .await;

    let (status, body) = request(
        hub,
        Method::POST,
        "/v1/chat/completions",
        Some(TOKEN),
        Some(json!({ "model": "first/qwen3", "messages": [] })),
    )
    .await;

    assert_eq!(
        status,
        StatusCode::BAD_GATEWAY,
        "it failed rather than moved"
    );
    assert!(body["error"]["message"]
        .as_str()
        .unwrap_or_default()
        .contains("first"));
    assert!(
        captured.lock_recover().is_empty(),
        "the live upstream was never asked: the caller named a different one"
    );
}

#[tokio::test]
async fn a_chain_with_no_live_step_names_each_attempt() {
    // Two addresses that reliably refuse a connection: loopback ports nothing
    // binds. The earlier trick bound an ephemeral port and dropped the listener
    // to free it, but under concurrent-test load another test could grab that
    // freed port before the hub connected, so a "dead" upstream sometimes
    // answered and its attempt went unnamed (WHK-1123). Low ports are never
    // handed out as ephemeral, so nothing races for them.
    let a = "http://127.0.0.1:1/v1".to_string();
    let b = "http://127.0.0.1:2/v1".to_string();

    let hub = spawn_hub_routed(
        vec![("alpha", &a), ("beta", &b)],
        vec![
            (whelk_core::routing::RouterTask::Research, "alpha", "x"),
            (whelk_core::routing::RouterTask::Research, "beta", "y"),
        ],
    )
    .await;

    let (status, body) = request(
        hub,
        Method::POST,
        "/v1/chat/completions",
        Some(TOKEN),
        Some(json!({ "model": "whelk/research", "messages": [] })),
    )
    .await;

    assert_eq!(status, StatusCode::BAD_GATEWAY);
    let message = body["error"]["message"].as_str().unwrap_or_default();
    assert!(message.contains("alpha"), "{message}");
    assert!(message.contains("beta"), "{message}");
}

#[tokio::test]
async fn an_unconfigured_task_error_hides_server_internals_and_names_a_user_action() {
    let (alive_url, _) = spawn_capturing_model(vec!["{}".to_string()]).await;
    let hub = spawn_hub_with_upstreams(vec![("only", &format!("{alive_url}/v1"))]).await;

    let (status, body) = request(
        hub,
        Method::POST,
        "/v1/chat/completions",
        Some(TOKEN),
        Some(json!({ "model": "whelk/code", "messages": [] })),
    )
    .await;

    assert_eq!(status, StatusCode::NOT_FOUND);
    let message = body["error"]["message"].as_str().unwrap_or_default();
    assert!(
        !message.contains("WHELK_ROUTE"),
        "the user error must not name the operator env var: {message}"
    );
    assert!(
        !message.contains("<upstream>"),
        "the user error must not expose the route shape: {message}"
    );
    assert!(
        message.to_lowercase().contains("model"),
        "the user error must name the action, a model to choose: {message}"
    );
}

#[tokio::test]
async fn the_catalog_advertises_configured_tasks_as_virtual_models() {
    let (first, _) = spawn_capturing_model(vec![
        "{\"object\":\"list\",\"data\":[{\"id\":\"qwen3\"}]}".to_string(),
    ])
    .await;

    let hub = spawn_hub_routed(
        vec![("lmstudio", &format!("{first}/v1"))],
        vec![(whelk_core::routing::RouterTask::Code, "lmstudio", "qwen3")],
    )
    .await;

    let (status, body) = request(hub, Method::GET, "/v1/models", Some(TOKEN), None).await;
    assert_eq!(status, StatusCode::OK);

    let ids: Vec<&str> = body["data"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["id"].as_str().unwrap())
        .collect();

    assert!(
        ids.contains(&"whelk/code"),
        "the configured task is offered"
    );
    assert!(
        !ids.contains(&"whelk/general"),
        "an unconfigured task would be a catalog entry that refuses every request"
    );
    assert!(
        ids.contains(&"lmstudio/qwen3"),
        "real models are still listed"
    );
}

#[tokio::test]
async fn a_malformed_upstream_address_is_named_rather_than_swallowed() {
    let hub = spawn_hub_with_upstreams(vec![("broken", "http://")]).await;

    let (status, body) = request(
        hub,
        Method::POST,
        "/v1/chat/completions",
        Some(TOKEN),
        Some(json!({ "model": "broken/any", "messages": [] })),
    )
    .await;

    assert_eq!(status, StatusCode::BAD_GATEWAY);
    let message = body["error"]["message"].as_str().unwrap_or_default();
    assert!(
        message.contains("broken"),
        "the operator has to be told which upstream is misconfigured: {message}"
    );
}

#[tokio::test]
async fn a_session_with_no_endpoint_runs_on_the_hubs_own_upstreams() {
    let (upstream_url, captured) = spawn_capturing_model(vec![
        "data: {\"choices\":[{\"delta\":{\"content\":\"hi\"},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n"
            .to_string(),
    ])
    .await;
    let hub = spawn_hub_with_upstreams(vec![("local", &format!("{upstream_url}/v1"))]).await;

    let ws = std::env::temp_dir().display().to_string();
    let (status, body) = request(
        hub,
        Method::POST,
        "/session",
        Some(TOKEN),
        Some(json!({ "workspace": ws, "model": "local/qwen3" })),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "no model_endpoint is now allowed: {body}"
    );
    let session_id = body["session_id"].as_str().unwrap().to_string();

    let (status, _) = request(
        hub,
        Method::POST,
        &format!("/session/{session_id}/message"),
        Some(TOKEN),
        Some(json!({ "text": "hello" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let seen = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            if !captured.lock_recover().is_empty() {
                return captured.lock_recover().clone();
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("the upstream should have been reached through the server's own proxy");

    assert_eq!(
        seen[0]["model"], "qwen3",
        "the proxy stripped the qualifier, which means the turn went through it \
         rather than straight out of the agent loop"
    );
}

#[tokio::test]
async fn a_session_with_no_endpoint_is_refused_when_the_hub_routes_nothing() {
    let hub = spawn_hub_with_upstreams(vec![]).await;

    let ws = std::env::temp_dir().display().to_string();
    let (status, body) = request(
        hub,
        Method::POST,
        "/session",
        Some(TOKEN),
        Some(json!({ "workspace": ws, "model": "m" })),
    )
    .await;

    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(body["error"]
        .as_str()
        .unwrap_or_default()
        .contains("WHELK_UPSTREAMS"));
}

#[tokio::test]
async fn a_client_supplied_endpoint_is_reached_without_the_hubs_token() {
    let (upstream_url, captured) = spawn_capturing_model(vec![
        "data: {\"choices\":[{\"delta\":{\"content\":\"hi\"},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n"
            .to_string(),
    ])
    .await;
    let hub = spawn_hub_with_upstreams(vec![("local", "http://127.0.0.1:1/v1")]).await;

    let (status, body) = request(
        hub,
        Method::POST,
        "/session",
        Some(TOKEN),
        Some(json!({
            "workspace": std::env::temp_dir().display().to_string(),
            "model_endpoint": format!("{upstream_url}/v1"),
            "model": "named-directly"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let session_id = body["session_id"].as_str().unwrap().to_string();

    let (status, _) = request(
        hub,
        Method::POST,
        &format!("/session/{session_id}/message"),
        Some(TOKEN),
        Some(json!({ "text": "hello" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let seen = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            if !captured.lock_recover().is_empty() {
                return captured.lock_recover().clone();
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("the named endpoint should have been reached directly");

    assert_eq!(
        seen[0]["model"], "named-directly",
        "the model is forwarded verbatim: nothing resolved it, because the \
         caller named its own endpoint"
    );
}

#[tokio::test]
async fn naming_the_servers_own_address_runs_on_its_upstreams() {
    let (upstream_url, captured) = spawn_capturing_model(vec![
        "data: {\"choices\":[{\"delta\":{\"content\":\"hi\"},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n"
            .to_string(),
    ])
    .await;
    let hub = spawn_hub_with_upstreams(vec![("local", &format!("{upstream_url}/v1"))]).await;

    let (status, body) = request(
        hub,
        Method::POST,
        "/session",
        Some(TOKEN),
        Some(json!({
            "workspace": std::env::temp_dir().display().to_string(),
            "model_endpoint": format!("http://{hub}/v1"),
            "model": "local/qwen3"
        })),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "an endpoint that resolves to this server is treated as the omit case: {body}"
    );
    let session_id = body["session_id"].as_str().unwrap().to_string();

    let (status, _) = request(
        hub,
        Method::POST,
        &format!("/session/{session_id}/message"),
        Some(TOKEN),
        Some(json!({ "text": "hello" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let seen = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            if !captured.lock_recover().is_empty() {
                return captured.lock_recover().clone();
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect(
        "naming the server's own address must route through its own proxy, not loop back on itself",
    );

    assert_eq!(
        seen[0]["model"], "qwen3",
        "the proxy stripped the qualifier, which means the turn went through it"
    );
}

#[tokio::test]
async fn naming_the_servers_own_address_with_no_upstreams_is_refused() {
    let hub = spawn_hub_with_upstreams(vec![]).await;

    let (status, body) = request(
        hub,
        Method::POST,
        "/session",
        Some(TOKEN),
        Some(json!({
            "workspace": std::env::temp_dir().display().to_string(),
            "model_endpoint": format!("http://{hub}/v1"),
            "model": "m"
        })),
    )
    .await;

    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(
        body["error"]
            .as_str()
            .unwrap_or_default()
            .contains("no upstreams of its own"),
        "a self-endpoint on a server with no upstreams must refuse rather than loop back: {body}"
    );
}

#[tokio::test]
async fn a_session_can_be_listed_and_read_by_id() {
    let model = spawn_fake_model(canned_completion()).await;
    let hub = spawn_hub(4).await;

    let (status, body) = request(hub, Method::GET, "/sessions", Some(TOKEN), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["sessions"].as_array().unwrap().len(), 0, "{body}");

    let id = create_session(hub, &model).await;

    let (status, body) = request(hub, Method::GET, "/sessions", Some(TOKEN), None).await;
    assert_eq!(status, StatusCode::OK);
    let listed = body["sessions"].as_array().unwrap();
    assert_eq!(listed.len(), 1, "{body}");
    assert_eq!(listed[0]["session_id"], id);
    assert_eq!(
        listed[0]["workspace"],
        std::env::temp_dir().display().to_string()
    );
    assert_eq!(listed[0]["model"], "test-model");
    assert_eq!(listed[0]["looping"], false);
    assert_eq!(listed[0]["scheduled"], false);

    let (status, body) = request(
        hub,
        Method::GET,
        &format!("/session/{id}"),
        Some(TOKEN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["session_id"], id);
    assert_eq!(body["model"], "test-model");

    let (status, body) = request(hub, Method::GET, "/session/nope", Some(TOKEN), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"], "no such session");

    let (status, _) = request(
        hub,
        Method::GET,
        &format!("/session/{id}/loop"),
        Some(TOKEN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn the_hub_reports_its_own_configuration() {
    let hub = spawn_hub(4).await;
    let (status, body) = request(hub, Method::GET, "/config", Some(TOKEN), None).await;
    assert_eq!(status, StatusCode::OK);

    assert!(body["bind"].as_str().unwrap().contains(':'), "{body}");
    assert_eq!(body["max_concurrent_turns"], 4);

    assert_eq!(body["token"]["present"], true);
    assert!(
        !body.to_string().contains(TOKEN),
        "the token appeared in the answer: {body}"
    );

    assert!(body["push"]["url_set"].is_boolean(), "{body}");
    assert!(body["push"]["token_set"].is_boolean(), "{body}");
    assert!(body["push"]["enabled"].is_boolean(), "{body}");
    assert!(body["gateway"]["enabled"].is_boolean(), "{body}");
    assert_eq!(body["gateway"]["enabled"], false, "{body}");

    assert!(body["sources"]["PORT"].is_string(), "{body}");
}

#[tokio::test]
async fn a_session_can_be_torn_down() {
    let model = spawn_fake_model(canned_completion()).await;
    let hub = spawn_hub(4).await;
    let id = create_session(hub, &model).await;

    let path = format!("/session/{id}");
    let (status, body) = request(hub, Method::DELETE, &path, Some(TOKEN), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["torn_down"], true, "{body}");

    let (_, body) = request(hub, Method::GET, "/sessions", Some(TOKEN), None).await;
    assert_eq!(body["sessions"].as_array().unwrap().len(), 0, "{body}");
    let (status, _) = request(hub, Method::GET, &path, Some(TOKEN), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let (status, body) = request(hub, Method::DELETE, &path, Some(TOKEN), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["torn_down"], false, "{body}");
}

#[tokio::test]
async fn the_hub_lists_the_devices_it_will_wake() {
    let hub = spawn_hub(4).await;

    let (status, body) = request(hub, Method::GET, "/push/devices", Some(TOKEN), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["devices"].as_array().unwrap().len(), 0, "{body}");

    let (status, _) = request(
        hub,
        Method::POST,
        "/push/register",
        Some(TOKEN),
        Some(serde_json::json!({ "token": "abc123", "bundle_id": "app.whelk.Whelk" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, body) = request(hub, Method::GET, "/push/devices", Some(TOKEN), None).await;
    assert_eq!(status, StatusCode::OK);
    let devices = body["devices"].as_array().unwrap();
    assert_eq!(devices.len(), 1, "{body}");
    assert_eq!(devices[0]["token"], "abc123", "{body}");

    let (status, body) = request(
        hub,
        Method::POST,
        "/push/unregister",
        Some(TOKEN),
        Some(serde_json::json!({ "token": "abc123" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["removed"], true, "{body}");

    let (_, body) = request(hub, Method::GET, "/push/devices", Some(TOKEN), None).await;
    assert_eq!(body["devices"].as_array().unwrap().len(), 0, "{body}");
}

#[tokio::test]
async fn the_device_list_is_gated() {
    let hub = spawn_hub(4).await;
    let (status, _) = request(hub, Method::GET, "/push/devices", None, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn the_new_routes_refuse_a_method_rather_than_vanishing() {
    let hub = spawn_hub(4).await;
    for path in ["/sessions", "/config", "/push/devices"] {
        let (status, body) = request(hub, Method::PUT, path, Some(TOKEN), None).await;
        assert_eq!(
            status,
            StatusCode::METHOD_NOT_ALLOWED,
            "{path} answered {status}: {body}"
        );
    }
}

#[tokio::test]
async fn asking_where_a_connector_is_connected_answers_the_hub_screen() {
    let hub = spawn_hub_with_oauth(
        4,
        whelk_server::oauth::provider::OAuthConfig::from_env()
            .with_provider("notion", "cid", Some("sec".into()))
            .with_redirect_port("notion", WHERE_REDIRECT_PORT),
    )
    .await;

    let (status, body) = request(
        hub,
        Method::GET,
        "/connectors/notion/auth/where",
        Some(TOKEN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["connector_id"], "notion", "{body}");
    let path = body["auth_path"].as_str().expect("a path");
    assert!(
        path.starts_with("/connectors/notion/auth?ticket="),
        "{body}"
    );
    assert!(
        path.len() > "/connectors/notion/auth?ticket=".len(),
        "{body}"
    );
    assert_eq!(body["must_open_on_hub"], true, "{body}");
    assert_eq!(body["redirect_port"], WHERE_REDIRECT_PORT, "{body}");
}

#[tokio::test]
async fn asking_where_twice_arms_no_flow() {
    let (hub, auth_flows) = spawn_hub_with_oauth_flows(
        4,
        whelk_server::oauth::provider::OAuthConfig::from_env()
            .with_provider("notion", "cid", Some("sec".into()))
            .with_redirect_port("notion", WHERE_REDIRECT_PORT),
    )
    .await;

    for _ in 0..2 {
        let (status, body) = request(
            hub,
            Method::GET,
            "/connectors/notion/auth/where",
            Some(TOKEN),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["redirect_port"], WHERE_REDIRECT_PORT, "{body}");
    }

    assert_eq!(
        auth_flows.available_permits(),
        whelk_server::http::MAX_INFLIGHT_AUTH_FLOWS,
        "a permit is spent, so asking where armed a flow"
    );
}

#[tokio::test]
async fn asking_where_about_an_unconfigured_connector_says_so() {
    let hub = spawn_hub(4).await;
    let (status, body) = request(
        hub,
        Method::GET,
        "/connectors/nothing-here/auth/where",
        Some(TOKEN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    let error = body["error"].as_str().unwrap_or_default();
    assert!(error.contains("isn't configured for OAuth"), "{body}");
    assert!(
        error.contains("WHELK_OAUTH_NOTHING-HERE_CLIENT_ID"),
        "{body}"
    );
}

#[tokio::test]
async fn a_connector_with_no_fixed_port_reports_none() {
    let hub = spawn_hub_with_oauth(
        4,
        whelk_server::oauth::provider::OAuthConfig::from_env().with_provider(
            "google_drive",
            "cid",
            Some("sec".into()),
        ),
    )
    .await;
    let (status, body) = request(
        hub,
        Method::GET,
        "/connectors/google_drive/auth/where",
        Some(TOKEN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body["redirect_port"].is_null(), "{body}");
}

#[tokio::test]
async fn a_ticket_opens_the_auth_page_without_a_bearer() {
    let hub = spawn_hub_with_oauth(
        4,
        whelk_server::oauth::provider::OAuthConfig::from_env()
            .with_provider("notion", "cid", Some("sec".into()))
            .with_callback_timeout(std::time::Duration::from_millis(50)),
    )
    .await;

    let (status, body) = request(
        hub,
        Method::GET,
        "/connectors/notion/auth/where",
        Some(TOKEN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let path = body["auth_path"].as_str().expect("a path");
    assert!(path.contains("ticket="), "{path}");
    assert!(
        body["ticket_expires_in"].as_i64().unwrap_or(0) > 0,
        "{body}"
    );

    let (status, _) = request(hub, Method::GET, path, None, None).await;
    assert_eq!(status, StatusCode::OK, "the ticket did not open the page");
}

#[tokio::test]
async fn an_auth_ticket_is_refused_the_second_time() {
    let hub = spawn_hub_with_oauth(
        4,
        whelk_server::oauth::provider::OAuthConfig::from_env()
            .with_provider("notion", "cid", Some("sec".into()))
            .with_callback_timeout(std::time::Duration::from_millis(50)),
    )
    .await;
    let (_, body) = request(
        hub,
        Method::GET,
        "/connectors/notion/auth/where",
        Some(TOKEN),
        None,
    )
    .await;
    let path = body["auth_path"].as_str().expect("a path").to_string();

    let (first, _) = request(hub, Method::GET, &path, None, None).await;
    assert_eq!(first, StatusCode::OK);
    let (second, _) = request(hub, Method::GET, &path, None, None).await;
    assert_eq!(
        second,
        StatusCode::UNAUTHORIZED,
        "a spent ticket opened the page again"
    );
}

#[tokio::test]
async fn an_auth_ticket_does_not_travel_between_connectors() {
    let hub = spawn_hub_with_oauth(
        4,
        whelk_server::oauth::provider::OAuthConfig::from_env()
            .with_provider("notion", "cid", Some("sec".into()))
            .with_provider("google_drive", "cid", Some("sec".into()))
            .with_callback_timeout(std::time::Duration::from_millis(50)),
    )
    .await;
    let (_, body) = request(
        hub,
        Method::GET,
        "/connectors/notion/auth/where",
        Some(TOKEN),
        None,
    )
    .await;
    let ticket = body["auth_path"]
        .as_str()
        .expect("a path")
        .split("ticket=")
        .nth(1)
        .expect("a ticket")
        .to_string();

    let (status, _) = request(
        hub,
        Method::GET,
        &format!("/connectors/google_drive/auth?ticket={ticket}"),
        None,
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::UNAUTHORIZED,
        "notion's ticket opened google_drive's flow"
    );
}

#[tokio::test]
async fn an_auth_ticket_cannot_post_picks() {
    let hub = spawn_hub_with_oauth(
        4,
        whelk_server::oauth::provider::OAuthConfig::from_env().with_provider(
            "notion",
            "cid",
            Some("sec".into()),
        ),
    )
    .await;
    let (_, body) = request(
        hub,
        Method::GET,
        "/connectors/notion/auth/where",
        Some(TOKEN),
        None,
    )
    .await;
    let ticket = body["auth_path"]
        .as_str()
        .expect("a path")
        .split("ticket=")
        .nth(1)
        .expect("a ticket")
        .to_string();

    let (status, _) = request(
        hub,
        Method::POST,
        "/connectors/notion/picked",
        Some(&ticket),
        Some(serde_json::json!({ "files": [] })),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::UNAUTHORIZED,
        "an auth ticket posted picks"
    );
}

#[tokio::test]
async fn the_auth_page_is_still_refused_without_a_ticket() {
    let hub = spawn_hub_with_oauth(
        4,
        whelk_server::oauth::provider::OAuthConfig::from_env().with_provider(
            "notion",
            "cid",
            Some("sec".into()),
        ),
    )
    .await;
    for path in [
        "/connectors/notion/auth",
        "/connectors/notion/auth?ticket=",
        "/connectors/notion/auth?ticket=not-a-real-one",
    ] {
        let (status, _) = request(hub, Method::GET, path, None, None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{path} was allowed");
    }
}

#[tokio::test]
async fn the_settings_page_is_off_by_default_and_its_data_needs_the_token() {
    let directory = std::env::temp_dir().join(format!("whelk-admin-{}", std::process::id()));
    std::fs::create_dir_all(&directory).expect("temp dir");
    let file = directory.join("server.env");
    std::fs::write(
        &file,
        "# The port\n# WHELK_SERVER_PORT=41235\nWHELK_SERVER_LOG=info\n",
    )
    .expect("seed");
    std::env::set_var("WHELK_SERVER_ENV_FILE", &file);
    std::env::remove_var("WHELK_ADMIN_ENABLED");

    let hub = spawn_hub(4).await;

    let (status, _) = request(hub, Method::GET, "/admin", None, None).await;
    assert_eq!(
        status,
        StatusCode::NOT_FOUND,
        "a server nobody asked for a page must not serve one"
    );
    let (status, body) = request(hub, Method::GET, "/admin/settings", Some(TOKEN), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(
        body["error"]
            .as_str()
            .is_some_and(|it| it.contains("WHELK_ADMIN_ENABLED")),
        "the refusal names the setting that turns it on: {body}"
    );

    std::env::set_var("WHELK_ADMIN_ENABLED", "1");

    let (status, page, kind) = request_text(hub, Method::GET, "/admin", None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(kind.contains("text/html"), "the page is HTML: {kind}");
    assert!(
        !page.contains("WHELK_SERVER_LOG=info"),
        "the page itself carries no settings, which is why it needs no token"
    );

    let (status, _) = request(hub, Method::GET, "/admin/settings", None, None).await;
    assert_eq!(
        status,
        StatusCode::UNAUTHORIZED,
        "reading settings needs the token"
    );

    let (status, body) = request(hub, Method::GET, "/admin/settings", Some(TOKEN), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["restart_required"], serde_json::json!(true));
    let log = body["settings"]
        .as_array()
        .expect("settings")
        .iter()
        .find(|it| it["name"] == "WHELK_SERVER_LOG")
        .expect("the log level is editable")
        .clone();
    assert_eq!(log["value"], serde_json::json!("info"));

    let (status, body) = request(
        hub,
        Method::POST,
        "/admin/settings",
        Some(TOKEN),
        Some(serde_json::json!({"WHELK_SERVER_LOG": "debug", "WHELK_SERVER_PORT": "9000"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");

    let written = std::fs::read_to_string(&file).expect("read back");
    assert!(written.contains("WHELK_SERVER_LOG='debug'"));
    assert!(
        written.contains("WHELK_SERVER_PORT='9000'"),
        "a commented line is uncommented: {written}"
    );
    assert!(
        written.contains("# The port"),
        "the comments survive: {written}"
    );

    let (status, body) = request(
        hub,
        Method::POST,
        "/admin/settings",
        Some(TOKEN),
        Some(serde_json::json!({"WHELK_UPSTREAM_ANTHROPIC_KEY": "sk-stolen"})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(
        body["error"]
            .as_str()
            .is_some_and(|it| it.contains("WHELK_UPSTREAM_ANTHROPIC_KEY")),
        "a setting the page does not own is refused by name: {body}"
    );
    assert!(
        !std::fs::read_to_string(&file)
            .expect("read back")
            .contains("sk-stolen"),
        "a refused write reaches the file not at all"
    );

    let (status, body) = request(hub, Method::GET, "/admin/products", Some(TOKEN), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["runtime"]["available"], serde_json::json!(false));
    assert!(body["runtime"]["reason"].is_string(), "{body}");

    let (status, body) = request(
        hub,
        Method::POST,
        "/admin/products",
        Some(TOKEN),
        Some(
            serde_json::json!({"name": "app", "service": {"image": "ghcr.io/example/app:latest"}}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(
        body["error"]
            .as_str()
            .is_some_and(|it| it.contains("digest pin")),
        "an unpinned image is refused with the fix: {body}"
    );

    let (status, _) = request(hub, Method::GET, "/admin/products", None, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "products need the token");

    product_secrets_are_written_through_routes_that_never_answer_a_value(&directory).await;

    let (status, body) = request(hub, Method::GET, "/admin/ingress", Some(TOKEN), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["enabled"], serde_json::json!(false));
    let ask = serde_json::json!({"host": "app.example.com", "product": "app", "port": "web"});
    let (status, body) = request(hub, Method::POST, "/admin/ingress", Some(TOKEN), Some(ask)).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert!(
        body["error"]
            .as_str()
            .is_some_and(|it| it.contains("WHELK_SERVER_ACME_CHALLENGE")),
        "{body}"
    );
    let (status, _) = request(hub, Method::GET, "/admin/ingress", None, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "ingress needs the token");

    for bearer in [None, Some(TOKEN)] {
        let (status, body) = request(
            hub,
            Method::GET,
            "/products/app/git/main.git/info/refs?service=git-upload-pack",
            bearer,
            None,
        )
        .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{body}");
        assert!(
            body["error"]
                .as_str()
                .is_some_and(|it| it.contains("product's own token")),
            "a mirror opens to its product's token and to no other: {body}"
        );
    }

    std::env::remove_var("WHELK_ADMIN_ENABLED");
    std::env::remove_var("WHELK_SERVER_ENV_FILE");
    let _ = std::fs::remove_dir_all(&directory);
}

async fn product_secrets_are_written_through_routes_that_never_answer_a_value(
    directory: &std::path::Path,
) {
    const VALUE: &str = "pw-route-5b3e91";
    let runtime = directory.join("runtime");
    std::fs::write(
        &runtime,
        format!(
            "#!/bin/sh\ncd '{dir}'\nprintf '%s\\n' \"$*\" >> calls\ncase \"$1\" in\n  secret) [ \"$2\" = create ] && cat > given;;\n  run) [ -f given ] && echo \"value $(cat given)\"; exit 0;;\nesac\nexit 0\n",
            dir = directory.display()
        ),
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&runtime, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let products = whelk_server::products::Products::new(
        Some(directory.join("products")),
        whelk_server::products::Availability::Ready(whelk_server::products::Runtime {
            kind: whelk_server::products::Kind::Podman,
            program: runtime,
        }),
        whelk_server::products::Backoff::default(),
    );
    let hub = spawn_hub_with_products(products).await;
    let digest = "0".repeat(64);
    let (status, body) = request(
        hub,
        Method::POST,
        "/admin/products",
        Some(TOKEN),
        Some(json!({"name": "app", "service": {
            "image": format!("ghcr.io/example/app@sha256:{digest}"),
            "restart": "on-failure",
            "secrets": ["DB_PASSWORD"]
        }})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");

    let path = "/admin/products/app/secrets/DB_PASSWORD";
    let (status, _) = request(hub, Method::POST, path, None, Some(json!({"value": VALUE}))).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "a secret needs the token");
    let (status, body) = request(
        hub,
        Method::POST,
        "/admin/products/app/secrets/OTHER",
        Some(TOKEN),
        Some(json!({"value": VALUE})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert!(!body.to_string().contains(VALUE));

    let (status, body) = request(
        hub,
        Method::POST,
        path,
        Some(TOKEN),
        Some(json!({"value": VALUE})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        body["secrets"],
        json!([{"name": "DB_PASSWORD", "set": true}])
    );
    assert!(!body.to_string().contains(VALUE));

    let mut log = String::new();
    let mut listed = serde_json::Value::Null;
    for _ in 0..500 {
        let (_, body) = request(
            hub,
            Method::GET,
            "/admin/products/app/log",
            Some(TOKEN),
            None,
        )
        .await;
        log = body["log"].as_str().unwrap_or_default().to_string();
        listed = request(hub, Method::GET, "/admin/products", Some(TOKEN), None)
            .await
            .1;
        if log.contains("value") && listed["products"][0]["state"] == "stopped" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(log.contains("value ***"), "{log}");
    assert_eq!(listed["products"][0]["state"], "stopped", "{listed}");
    assert!(!listed.to_string().contains(VALUE), "{listed}");
    assert_eq!(listed["products"][0]["secrets"][0]["set"], json!(true));
    let calls = std::fs::read_to_string(directory.join("calls")).unwrap();
    assert!(
        !calls.contains(VALUE),
        "no value on a command line: {calls}"
    );
    assert_eq!(
        std::fs::read_to_string(directory.join("given")).unwrap(),
        VALUE
    );

    let (status, body) = request(hub, Method::DELETE, path, Some(TOKEN), None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["secrets"][0]["set"], json!(false));
    let (status, _) = request(
        hub,
        Method::DELETE,
        "/admin/products/app",
        Some(TOKEN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn a_product_ci_runs_a_lane_through_routes_that_take_only_its_own_token() {
    let directory = std::env::temp_dir().join(format!("whelk-runs-route-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(directory.join("source")).unwrap();
    let git = |dir: &std::path::Path, script: &str| {
        let output = std::process::Command::new("sh")
            .args(["-c", script])
            .current_dir(dir)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_AUTHOR_NAME", "Whelk Test")
            .env("GIT_AUTHOR_EMAIL", "test@example.invalid")
            .env("GIT_COMMITTER_NAME", "Whelk Test")
            .env("GIT_COMMITTER_EMAIL", "test@example.invalid")
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap().trim().to_string()
    };
    let sha = git(
        &directory.join("source"),
        "git init -q && echo built > out.txt && git add . && git commit -qm one && git rev-parse HEAD",
    );
    std::fs::create_dir_all(directory.join("products/app/mirror")).unwrap();
    git(
        &directory,
        "git clone -q --bare source products/app/mirror/main.git",
    );
    let runtime = directory.join("runtime");
    std::fs::write(
        &runtime,
        "#!/bin/sh\n[ \"$1\" = run ] && case \"$*\" in *_run-*) echo lane-output-7f2a;; esac\nexit 0\n",
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&runtime, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let products = whelk_server::products::Products::new(
        Some(directory.join("products")),
        whelk_server::products::Availability::Ready(whelk_server::products::Runtime {
            kind: whelk_server::products::Kind::Podman,
            program: runtime,
        }),
        whelk_server::products::Backoff::default(),
    );
    let digest = "0".repeat(64);
    let manifest = whelk_server::products::Manifest::parse(
        &json!({"name": "app",
            "service": {"image": format!("ghcr.io/example/app@sha256:{digest}"), "restart": "on-failure"},
            "mirror": {"repos": ["main"]},
            "lanes": [{"name": "image", "image": format!("docker.io/library/rust@sha256:{digest}")}]})
        .to_string(),
    )
    .unwrap();
    products.add(manifest).await.unwrap();
    let product_token = std::fs::read_to_string(directory.join("products/app/server.token"))
        .unwrap()
        .trim()
        .to_string();
    let hub = spawn_hub_with_products(products).await;
    let run =
        json!({"lane": "image", "repo": "main", "sha": sha, "command": ["sh", "ci/build.sh"]});

    for token in [None, Some(TOKEN), Some("not-the-token")] {
        let (status, _) = request(
            hub,
            Method::POST,
            "/products/app/runs",
            token,
            Some(run.clone()),
        )
        .await;
        assert_eq!(
            status,
            StatusCode::UNAUTHORIZED,
            "only the product token starts a run"
        );
    }
    let (status, _) = request(hub, Method::GET, "/v1/models", Some(&product_token), None).await;
    assert_eq!(
        status,
        StatusCode::UNAUTHORIZED,
        "a CI token is not an inference token"
    );
    let mut extra = run.clone();
    extra["image"] = json!("evil@sha256:0");
    let (status, body) = request(
        hub,
        Method::POST,
        "/products/app/runs",
        Some(&product_token),
        Some(extra),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::BAD_REQUEST,
        "the image comes from the manifest: {body}"
    );

    let (status, body) = request(
        hub,
        Method::POST,
        "/products/app/runs",
        Some(&product_token),
        Some(run),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED, "{body}");
    let id = body["run"]["id"].as_str().unwrap().to_string();
    let mut state = Value::Null;
    for _ in 0..500 {
        let (_, body) = request(
            hub,
            Method::GET,
            &format!("/products/app/runs/{id}"),
            Some(&product_token),
            None,
        )
        .await;
        state = body["run"]["state"].clone();
        if state == json!("passed") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(state, json!("passed"));

    let mut sender = connect(hub).await;
    let req = Request::builder()
        .uri(format!("/products/app/runs/{id}/log?from=0"))
        .header("host", "hub")
        .header("authorization", format!("Bearer {product_token}"))
        .body(Full::new(Bytes::new()))
        .unwrap();
    let resp = sender.send_request(req).await.unwrap();
    assert_eq!(resp.headers()["x-whelk-run-state"], "passed");
    let next: u64 = resp.headers()["x-whelk-log-next"]
        .to_str()
        .unwrap()
        .parse()
        .unwrap();
    let text = resp.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(text.as_ref(), b"lane-output-7f2a\n");
    assert_eq!(next, text.len() as u64);

    let (status, body) = request(
        hub,
        Method::GET,
        "/products/app/runs",
        Some(&product_token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["runs"][0]["id"], json!(id));
    let (status, _) = request(
        hub,
        Method::POST,
        &format!("/products/app/runs/{id}/cancel"),
        Some(&product_token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    let (status, _) = request(
        hub,
        Method::DELETE,
        &format!("/products/app/runs/{id}"),
        Some(&product_token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let artifacts = format!("/products/app/runs/{id}/artifacts");
    let (status, _) = request(hub, Method::GET, &artifacts, Some(TOKEN), None).await;
    assert_eq!(
        status,
        StatusCode::UNAUTHORIZED,
        "artifacts take the product token"
    );
    let (status, body) = request(hub, Method::GET, &artifacts, Some(&product_token), None).await;
    assert_eq!(
        status,
        StatusCode::NOT_FOUND,
        "a lane with no artifacts keeps none: {body}"
    );
    let _ = std::fs::remove_dir_all(&directory);
}

const OVERLAY_KEY: &str = "yTIBA5rboUvnH4htodjb6e697QjLERt1NAB4mZqp8Dg=";

#[tokio::test]
async fn enrolling_a_device_returns_an_address_and_a_config_naming_one_peer() {
    let hub = spawn_hub(4).await;
    let (status, body) = request(
        hub,
        Method::POST,
        "/net/peers",
        Some(TOKEN),
        Some(serde_json::json!({ "device_id": "phone", "public_key": OVERLAY_KEY })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["address"], "100.64.0.2", "{body}");
    assert_eq!(body["prefix"], "100.64.0.0/10", "{body}");
    let config = body["config"].as_str().unwrap_or_default();
    assert!(config.contains("Address = 100.64.0.2/10"), "{body}");
    assert!(config.contains("Endpoint = server.example:51820"), "{body}");
    assert_eq!(
        config.matches("[Peer]").count(),
        1,
        "hub-spoke means a client learns the server and no other client: {body}"
    );
}

#[tokio::test]
async fn a_key_that_is_not_a_key_is_refused_with_a_reason() {
    let hub = spawn_hub(4).await;
    let (status, body) = request(
        hub,
        Method::POST,
        "/net/peers",
        Some(TOKEN),
        Some(serde_json::json!({ "device_id": "phone", "public_key": "nonsense" })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    let error = body["error"].as_str().unwrap_or_default();
    assert!(error.contains("44 characters of base64"), "{body}");
}

#[tokio::test]
async fn enrolling_the_same_device_twice_does_not_spend_a_second_address() {
    let hub = spawn_hub(4).await;
    for _ in 0..2 {
        let (status, _) = request(
            hub,
            Method::POST,
            "/net/peers",
            Some(TOKEN),
            Some(serde_json::json!({ "device_id": "phone", "public_key": OVERLAY_KEY })),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
    }
    let (status, body) = request(hub, Method::GET, "/net/peers", Some(TOKEN), None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        body["peers"].as_array().map(|p| p.len()),
        Some(1),
        "a device that re-enrolls keeps the address its peers already know: {body}"
    );
}

#[tokio::test]
async fn a_second_caller_cannot_take_a_device_id_that_is_already_on_the_network() {
    let hub = spawn_hub(4).await;
    let (status, _) = request(
        hub,
        Method::POST,
        "/net/peers",
        Some(TOKEN),
        Some(serde_json::json!({ "device_id": "phone", "public_key": OVERLAY_KEY })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let other = "xTIBA5rboUvnH4htodjb6e697QjLERt1NAB4mZqp8Dg=";
    let (status, body) = request(
        hub,
        Method::POST,
        "/net/peers",
        Some(TOKEN),
        Some(serde_json::json!({ "device_id": "phone", "public_key": other })),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::BAD_REQUEST,
        "taking a device id with a new key put the device holding that address off the network \
         and told nobody: {body}"
    );

    let (status, body) = request(hub, Method::GET, "/net/peers", Some(TOKEN), None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let peers = body["peers"].as_array().expect("peers");
    assert_eq!(peers.len(), 1, "{body}");
    assert_eq!(peers[0]["public_key"], OVERLAY_KEY, "{body}");
}

#[tokio::test]
async fn revoking_a_device_nobody_enrolled_says_so() {
    let hub = spawn_hub(4).await;
    let (status, body) = request(hub, Method::DELETE, "/net/peers/nobody", Some(TOKEN), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
}

#[tokio::test]
async fn the_private_network_routes_need_a_token_like_every_other_route() {
    let hub = spawn_hub(4).await;
    let (status, _) = request(hub, Method::GET, "/net/peers", None, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

struct NoDevice;

impl whelk_server::overlay::WireGuardDevice for NoDevice {
    fn apply(
        &self,
        _interface: &str,
        _peers: &[whelk_server::overlay::Peer],
    ) -> Result<(), String> {
        Ok(())
    }

    fn remove(&self, _interface: &str, _public_key: &str) -> Result<(), String> {
        Ok(())
    }
}

struct RefusingDevice;

impl whelk_server::overlay::WireGuardDevice for RefusingDevice {
    fn apply(
        &self,
        _interface: &str,
        _peers: &[whelk_server::overlay::Peer],
    ) -> Result<(), String> {
        Err("the interface is not up".to_string())
    }

    fn remove(&self, _interface: &str, _public_key: &str) -> Result<(), String> {
        Err("the interface is not up".to_string())
    }
}

#[tokio::test]
async fn an_interface_that_refuses_the_peer_gives_out_no_address() {
    let hub = spawn_hub_with_device(std::sync::Arc::new(RefusingDevice)).await;
    let (status, body) = request(
        hub,
        Method::POST,
        "/net/peers",
        Some(TOKEN),
        Some(serde_json::json!({ "device_id": "phone", "public_key": OVERLAY_KEY })),
    )
    .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
    assert!(
        body["error"]
            .as_str()
            .unwrap_or_default()
            .contains("did not take the peer"),
        "{body}"
    );

    let (status, body) = request(hub, Method::GET, "/net/peers", Some(TOKEN), None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        body["peers"].as_array().map(|p| p.len()),
        Some(0),
        "a device the tunnel refused must not be left holding an address: {body}"
    );
}

#[tokio::test]
async fn a_revoke_the_interface_refuses_says_the_peer_is_still_there() {
    let hub = spawn_hub_with_device(std::sync::Arc::new(SometimesDevice)).await;
    let (status, _) = request(
        hub,
        Method::POST,
        "/net/peers",
        Some(TOKEN),
        Some(serde_json::json!({ "device_id": "phone", "public_key": OVERLAY_KEY })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, body) = request(hub, Method::DELETE, "/net/peers/phone", Some(TOKEN), None).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
    assert!(
        body["error"]
            .as_str()
            .unwrap_or_default()
            .contains("still in the roster"),
        "{body}"
    );

    let (status, body) = request(hub, Method::GET, "/net/peers", Some(TOKEN), None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        body["peers"].as_array().map(|p| p.len()),
        Some(1),
        "a 503 must leave the roster as it was, or the next device is handed an address this key still holds: {body}"
    );
}

#[tokio::test]
async fn a_key_another_device_already_holds_is_refused() {
    let hub = spawn_hub(4).await;
    for device in ["phone", "laptop"] {
        let (status, body) = request(
            hub,
            Method::POST,
            "/net/peers",
            Some(TOKEN),
            Some(serde_json::json!({ "device_id": device, "public_key": OVERLAY_KEY })),
        )
        .await;
        if device == "phone" {
            assert_eq!(status, StatusCode::OK, "{body}");
        } else {
            assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
            assert!(
                body["error"]
                    .as_str()
                    .unwrap_or_default()
                    .contains("already enrolled with that public key"),
                "{body}"
            );
        }
    }
}

struct SometimesDevice;

impl whelk_server::overlay::WireGuardDevice for SometimesDevice {
    fn apply(
        &self,
        _interface: &str,
        _peers: &[whelk_server::overlay::Peer],
    ) -> Result<(), String> {
        Ok(())
    }

    fn remove(&self, _interface: &str, _public_key: &str) -> Result<(), String> {
        Err("the interface is not up".to_string())
    }
}

#[tokio::test]
async fn a_reachability_check_answers_rather_than_hanging_when_no_router_replies() {
    std::env::set_var("WHELK_OVERLAY_GATEWAY", "127.0.0.1");
    let hub = spawn_hub(4).await;
    let (status, body) = request(
        hub,
        Method::POST,
        "/net/peers/reachability",
        Some(TOKEN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["opened"], false, "{body}");
    assert!(
        body["error"]
            .as_str()
            .unwrap_or_default()
            .contains("Tailscale"),
        "a router that says nothing names the fallback: {body}"
    );
    std::env::remove_var("WHELK_OVERLAY_GATEWAY");
}

#[tokio::test]
async fn the_peer_list_says_which_template_the_server_runs() {
    let hub = spawn_hub(4).await;
    let (status, body) = request(hub, Method::GET, "/net/peers", Some(TOKEN), None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["reach"], "solo", "{body}");
    assert!(
        !body["reach_sentence"]
            .as_str()
            .unwrap_or_default()
            .is_empty(),
        "{body}"
    );
}

fn temp_workspace(tag: &str) -> PathBuf {
    let ws = std::env::temp_dir().join(format!(
        "whelk-pbint-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(ws.join(".whelk").join("playbooks")).unwrap();
    ws
}

fn write_signed_playbook(ws: &std::path::Path, id: &str) {
    use whelk_core::playbook::{
        encode_playbook, sign_playbook, OnError, PlaybookManifest, Scopes, Step, StepKind,
        CURRENT_VERSION,
    };
    let manifest = PlaybookManifest {
        version: CURRENT_VERSION,
        id: id.to_string(),
        name: "Integration".to_string(),
        system_prompt: None,
        model_id: None,
        inputs: vec![],
        scopes: Scopes {
            tools: vec!["list_dir".to_string()],
            connectors: vec![],
        },
        steps: vec![Step {
            id: "look".to_string(),
            kind: StepKind::Deterministic {
                tool: "list_dir".to_string(),
                args: json!({ "path": "." }),
                produces: vec![],
                on_error: OnError::Abort,
            },
        }],
        validation: None,
        fingerprint: None,
        signed_by: None,
        signature: None,
    };
    let signed = sign_playbook(&manifest, &[5u8; 32]).unwrap();
    std::fs::write(
        ws.join(".whelk").join("playbooks").join("p.json"),
        encode_playbook(&signed),
    )
    .unwrap();
}

#[tokio::test]
async fn a_signed_playbook_runs_from_post_and_its_run_session_refuses_messages() {
    let model = spawn_fake_model(canned_completion()).await;
    let hub = spawn_hub(4).await;
    let ws = temp_workspace("post");
    write_signed_playbook(&ws, "acme.int");

    let (status, body) = request(
        hub,
        Method::POST,
        "/playbook",
        Some(TOKEN),
        Some(json!({
            "id": "acme.int",
            "workspace": ws.display().to_string(),
            "model": "test-model",
            "model_endpoint": model,
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let run_id = body["session_id"].as_str().unwrap().to_string();

    let events = read_events_until_done(hub, &run_id).await;
    assert!(
        events.iter().any(|e| matches!(e, SessionEvent::Done)),
        "the run never emitted done"
    );

    let (status, body) = request(
        hub,
        Method::POST,
        &format!("/session/{run_id}/message"),
        Some(TOKEN),
        Some(json!({ "text": "hello" })),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(
        body["error"].as_str().unwrap().contains("playbook run"),
        "{body}"
    );

    std::fs::remove_dir_all(&ws).ok();
}

#[tokio::test]
async fn the_chat_marker_starts_a_run_and_logs_it_while_prose_is_an_ordinary_turn() {
    let model = spawn_fake_model(canned_completion()).await;
    let hub = spawn_hub(4).await;
    let ws = temp_workspace("chat");
    write_signed_playbook(&ws, "acme.chat");
    let session_id = create_session_ws(hub, &model, &ws.display().to_string()).await;

    let (status, body) = request(
        hub,
        Method::POST,
        &format!("/session/{session_id}/message"),
        Some(TOKEN),
        Some(json!({ "text": "/playbook acme.chat" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body["playbook_session_id"].is_string(), "{body}");

    let (status, body) = request(
        hub,
        Method::POST,
        &format!("/session/{session_id}/message"),
        Some(TOKEN),
        Some(json!({ "text": "run the deploy playbook" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["ok"], json!(true));

    let events = read_events_until_done(hub, &session_id).await;
    assert!(
        events.iter().any(|e| matches!(
            e,
            SessionEvent::MessageDelta(d) if d.text.contains("Started playbook")
        )),
        "the originating session did not record the run reference"
    );

    std::fs::remove_dir_all(&ws).ok();
}

fn agentic_completion(text: &str) -> String {
    [
        format!(
            r#"data: {{"model":"test-model","choices":[{{"index":0,"delta":{{"role":"assistant","content":"{text}"}}}}]}}"#
        ),
        r#"data: {"choices":[{"index":0,"delta":{},"finish_reason":"stop"}]}"#.to_string(),
        "data: [DONE]".to_string(),
    ]
    .join("\n\n")
        + "\n\n"
}

fn write_mixed_signed_playbook(ws: &std::path::Path, id: &str) {
    use whelk_core::playbook::{
        encode_playbook, sign_playbook, OnError, PlaybookManifest, Scopes, Step, StepKind,
        CURRENT_VERSION,
    };
    let manifest = PlaybookManifest {
        version: CURRENT_VERSION,
        id: id.to_string(),
        name: "Mixed".to_string(),
        system_prompt: None,
        model_id: None,
        inputs: vec![],
        scopes: Scopes {
            tools: vec![
                "list_dir".to_string(),
                "read_file".to_string(),
                "grep".to_string(),
            ],
            connectors: vec![],
        },
        steps: vec![
            Step {
                id: "reason".to_string(),
                kind: StepKind::Agentic {
                    prompt: "Look at the workspace.".to_string(),
                    tools: vec!["read_file".to_string()],
                },
            },
            Step {
                id: "look".to_string(),
                kind: StepKind::Deterministic {
                    tool: "list_dir".to_string(),
                    args: json!({ "path": "." }),
                    produces: vec![],
                    on_error: OnError::Abort,
                },
            },
        ],
        validation: None,
        fingerprint: None,
        signed_by: None,
        signature: None,
    };
    let signed = sign_playbook(&manifest, &[7u8; 32]).unwrap();
    std::fs::write(
        ws.join(".whelk").join("playbooks").join("mixed.json"),
        encode_playbook(&signed),
    )
    .unwrap();
}

#[tokio::test]
async fn a_mixed_playbook_narrows_tool_scope_on_its_agentic_step_and_ends_done() {
    let (model, captured) =
        spawn_capturing_model(vec![agentic_completion("AGENTIC_STEP_RAN")]).await;
    let hub = spawn_hub(4).await;
    let ws = temp_workspace("mixed");
    write_mixed_signed_playbook(&ws, "acme.mixed");

    let (status, body) = request(
        hub,
        Method::POST,
        "/playbook",
        Some(TOKEN),
        Some(json!({
            "id": "acme.mixed",
            "workspace": ws.display().to_string(),
            "model": "test-model",
            "model_endpoint": model,
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let run_id = body["session_id"].as_str().unwrap().to_string();

    let events = read_events_until_dones(hub, &run_id, 2).await;

    assert!(
        events.iter().any(|e| matches!(
            e,
            SessionEvent::MessageDelta(d) if d.text.contains("AGENTIC_STEP_RAN")
        )),
        "the run never reached the agentic step's model turn"
    );

    assert!(
        events.iter().any(|e| matches!(
            e,
            SessionEvent::ToolCallStart(s) if s.name == "list_dir"
        )),
        "the deterministic step never ran through the shared gate"
    );

    assert!(
        matches!(events.last(), Some(SessionEvent::Done)),
        "the run does not end with done"
    );

    let requests = captured.lock_recover();
    assert_eq!(
        requests.len(),
        1,
        "only the agentic step calls the model, so exactly one request is captured"
    );
    let advertised: std::collections::HashSet<String> = requests[0]["tools"]
        .as_array()
        .expect("the request advertises a tools array")
        .iter()
        .filter_map(|t| t["function"]["name"].as_str().map(str::to_string))
        .collect();
    assert!(
        advertised.contains("read_file"),
        "the agentic step's subset tool must be advertised: {advertised:?}"
    );
    assert!(
        !advertised.contains("list_dir"),
        "a scope tool outside the agentic step's subset must not be advertised: {advertised:?}"
    );
    assert!(
        !advertised.contains("grep"),
        "a scope tool outside the agentic step's subset must not be advertised: {advertised:?}"
    );

    std::fs::remove_dir_all(&ws).ok();
}

#[tokio::test]
async fn a_playbook_post_with_interval_secs_arms_a_holder_schedule_and_delete_cancels_it() {
    let model = spawn_fake_model(canned_completion()).await;
    let hub = spawn_hub(4).await;
    let ws = temp_workspace("sched");
    write_signed_playbook(&ws, "acme.sched");

    let (status, body) = request(
        hub,
        Method::POST,
        "/playbook",
        Some(TOKEN),
        Some(json!({
            "id": "acme.sched",
            "workspace": ws.display().to_string(),
            "model": "test-model",
            "model_endpoint": model,
            "interval_secs": 10,
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["ok"], json!(true), "{body}");
    assert_eq!(body["interval_secs"], json!(10), "{body}");
    let holder = body["schedule_session_id"].as_str().unwrap().to_string();

    let (status, body) = request(
        hub,
        Method::GET,
        &format!("/session/{holder}/schedule"),
        Some(TOKEN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["active"], json!(true), "{body}");
    assert_eq!(body["interval_secs"], json!(10), "{body}");

    let (status, body) = request(
        hub,
        Method::DELETE,
        &format!("/session/{holder}/schedule"),
        Some(TOKEN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["cancelled"], json!(true), "{body}");

    std::fs::remove_dir_all(&ws).ok();
}

#[tokio::test]
async fn a_playbook_schedule_refuses_an_out_of_bounds_interval() {
    let model = spawn_fake_model(canned_completion()).await;
    let hub = spawn_hub(4).await;
    let ws = temp_workspace("sched-bad");
    write_signed_playbook(&ws, "acme.badint");

    let (status, body) = request(
        hub,
        Method::POST,
        "/playbook",
        Some(TOKEN),
        Some(json!({
            "id": "acme.badint",
            "workspace": ws.display().to_string(),
            "model": "test-model",
            "model_endpoint": model,
            "interval_secs": 999_999,
        })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert!(
        body["error"].as_str().unwrap().contains("interval_secs"),
        "{body}"
    );

    std::fs::remove_dir_all(&ws).ok();
}

fn sync_root() -> std::path::PathBuf {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    std::env::temp_dir().join(format!(
        "whelk-sync-{}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos(),
        COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ))
}

fn sync_space() -> String {
    whelk_core::sync::sync_space_id(vec![7; 32]).unwrap()
}

fn member_token() -> String {
    let digest = ring::digest::digest(
        &ring::digest::SHA256,
        format!("{TOKEN}|whelk-seat-member-v1").as_bytes(),
    );
    digest.as_ref().iter().map(|b| format!("{b:02x}")).collect()
}

#[tokio::test]
async fn a_sealed_segment_is_stored_by_opaque_tags_and_opens_to_its_ids() {
    use whelk_core::sync::{sync_open_segment, sync_route, sync_seal_segment};
    let hub = spawn_hub(4).await;
    let path = format!("/sync/{}/segments", sync_space());
    let route = sync_route(vec![7; 32], "c1".into(), "dev-a".into()).unwrap();
    let member = member_token();
    for seq in 1..=2 {
        let sealed = sync_seal_segment(
            vec![7; 32],
            "c1".into(),
            "dev-a".into(),
            seq,
            b"hello".to_vec(),
        )
        .unwrap();
        let (status, body) = request(
            hub,
            Method::POST,
            &path,
            Some(&member),
            Some(serde_json::json!({
                "conversation": route.conversation_tag,
                "device": route.device_tag,
                "seq": seq,
                "sealed": base64_standard(&sealed),
            })),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
        assert_eq!(body["cursor"], seq - 1, "{body}");
    }
    let (status, body) = request(
        hub,
        Method::GET,
        &format!("{path}?since=1"),
        Some(TOKEN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["next"], 2, "{body}");
    let stored = &body["segments"].as_array().unwrap()[..];
    assert_eq!(stored.len(), 1, "{body}");
    assert_eq!(stored[0]["cursor"], 1, "{body}");
    assert!(!body.to_string().contains("dev-a"), "{body}");
    let opened = sync_open_segment(
        vec![7; 32],
        stored[0]["conversation"].as_str().unwrap().into(),
        stored[0]["device"].as_str().unwrap().into(),
        stored[0]["seq"].as_u64().unwrap(),
        base64_decode(stored[0]["sealed"].as_str().unwrap()),
    )
    .unwrap();
    assert_eq!(
        (opened.conversation.as_str(), opened.device.as_str()),
        ("c1", "dev-a")
    );
    assert_eq!(opened.plaintext, b"hello");
}

#[tokio::test]
async fn a_batch_of_sealed_segments_is_stored_in_one_request_in_order() {
    use whelk_core::sync::{sync_open_segment, sync_seal_push, SyncPlainSegment};
    let hub = spawn_hub(4).await;
    let path = format!("/sync/{}/segments", sync_space());
    let events = (1..=3)
        .map(|seq| SyncPlainSegment {
            seq,
            plaintext: format!("event {seq}").into_bytes(),
        })
        .collect();
    let push = sync_seal_push(vec![7; 32], "c1".into(), "dev-a".into(), events).unwrap();
    let batch: serde_json::Value = serde_json::from_str(&push.batches[0].body).unwrap();
    let (status, body) = request(
        hub,
        Method::POST,
        &format!("{path}/batch"),
        Some(&member_token()),
        Some(batch),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["cursors"], serde_json::json!([0, 1, 2]), "{body}");
    let (status, body) = request(hub, Method::GET, &path, Some(TOKEN), None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["next"], 3, "{body}");
    let opened: Vec<Vec<u8>> = body["segments"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| {
            sync_open_segment(
                vec![7; 32],
                row["conversation"].as_str().unwrap().into(),
                row["device"].as_str().unwrap().into(),
                row["seq"].as_u64().unwrap(),
                base64_decode(row["sealed"].as_str().unwrap()),
            )
            .unwrap()
            .plaintext
        })
        .collect();
    assert_eq!(opened, [b"event 1", b"event 2", b"event 3"]);
}

#[tokio::test]
async fn a_batch_with_one_bad_segment_stores_nothing() {
    let hub = spawn_hub(4).await;
    let path = format!("/sync/{}/segments", sync_space());
    let tag = "a".repeat(64);
    let good =
        serde_json::json!({ "conversation": tag, "device": tag, "seq": 1, "sealed": "AAAA" });
    let bad = serde_json::json!({ "conversation": tag, "device": "Pat's iPhone", "seq": 2, "sealed": "AAAA" });
    let batch = format!("{path}/batch");
    let (status, body) = request(
        hub,
        Method::POST,
        &batch,
        Some(TOKEN),
        Some(serde_json::json!({ "segments": [good, bad] })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert!(
        body["error"].as_str().unwrap().starts_with("segment 1:"),
        "{body}"
    );
    let (status, body) = request(
        hub,
        Method::POST,
        &batch,
        Some(TOKEN),
        Some(serde_json::json!({ "segments": [] })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    let (_, body) = request(hub, Method::GET, &path, Some(TOKEN), None).await;
    assert_eq!(body["next"], 0, "{body}");
}

#[tokio::test]
async fn a_sync_route_refuses_bad_input_and_no_token() {
    let hub = spawn_hub(4).await;
    let (status, body) = request(hub, Method::GET, "/sync/ABC/segments", Some(TOKEN), None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    let path = format!("/sync/{}/segments", sync_space());
    let (status, body) = request(
        hub,
        Method::GET,
        &format!("{path}?since=-1"),
        Some(TOKEN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    let (status, body) = request(
        hub,
        Method::POST,
        &path,
        Some(TOKEN),
        Some(serde_json::json!({ "conversation": "c1", "device": "Pat's iPhone", "seq": 1, "sealed": "AAAA" })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    let (status, _) = request(hub, Method::GET, &path, None, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = request(hub, Method::GET, &path, Some("wrong"), None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn two_devices_link_through_the_relay_and_move_the_key() {
    use whelk_core::sync::{sync_link_new, SyncLinkRole};
    let hub = spawn_hub(4).await;
    let (status, body) = request(hub, Method::POST, "/sync/links", Some(TOKEN), None).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let link = body["link"].as_str().unwrap().to_string();
    let put = |slot: &'static str, data: Vec<u8>| {
        let path = format!("/sync/links/{link}/{slot}");
        async move {
            request(
                hub,
                Method::PUT,
                &path,
                Some(TOKEN),
                Some(serde_json::json!({ "data": base64_standard(&data) })),
            )
            .await
            .0
        }
    };
    let get = |slot: &'static str| {
        let path = format!("/sync/links/{link}/{slot}");
        async move {
            let (status, body) = request(hub, Method::GET, &path, Some(TOKEN), None).await;
            assert_eq!(status, StatusCode::OK, "{body}");
            base64_decode(body["data"].as_str().unwrap())
        }
    };

    let holder = sync_link_new(SyncLinkRole::Holder).unwrap();
    let joiner = sync_link_new(SyncLinkRole::Joiner).unwrap();
    assert_eq!(
        put("holder", holder.public_key().unwrap()).await,
        StatusCode::CONFLICT
    );
    assert_eq!(
        put("commitment", joiner.commitment().unwrap()).await,
        StatusCode::ACCEPTED
    );
    assert_eq!(
        put("holder", holder.public_key().unwrap()).await,
        StatusCode::ACCEPTED
    );
    let on_joiner = joiner.accept_holder(get("holder").await).unwrap();
    assert_eq!(
        put("joiner", joiner.public_key().unwrap()).await,
        StatusCode::ACCEPTED
    );
    let on_holder = holder
        .accept_joiner(get("joiner").await, get("commitment").await)
        .unwrap();
    assert_eq!(on_holder, on_joiner);
    assert_eq!(
        put("wrapped", holder.wrap(vec![5; 32]).unwrap()).await,
        StatusCode::ACCEPTED
    );
    assert_eq!(put("wrapped", vec![1; 4]).await, StatusCode::CONFLICT);
    assert_eq!(joiner.unwrap(get("wrapped").await), Ok(vec![5; 32]));

    let (status, _) = request(
        hub,
        Method::DELETE,
        &format!("/sync/links/{link}"),
        Some(TOKEN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    let (status, _) = request(
        hub,
        Method::GET,
        &format!("/sync/links/{link}/wrapped"),
        Some(TOKEN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

const BASE64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn base64_standard(bytes: &[u8]) -> String {
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0u32, |acc, (i, b)| acc | (*b as u32) << (16 - 8 * i));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(BASE64[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

fn base64_decode(text: &str) -> Vec<u8> {
    let mut out = Vec::new();
    for chunk in text.as_bytes().chunks(4) {
        let n = chunk.iter().enumerate().fold(0u32, |acc, (i, c)| {
            let v = BASE64.iter().position(|b| b == c).unwrap_or(0) as u32;
            acc | v << (18 - 6 * i)
        });
        let keep = chunk.iter().filter(|c| **c != b'=').count() - 1;
        out.extend((0..keep).map(|i| (n >> (16 - 8 * i)) as u8));
    }
    out
}

async fn spawn_windowed_model(
    window: Option<u64>,
    script: Vec<(u16, String)>,
) -> (String, Arc<std::sync::Mutex<Vec<Value>>>) {
    spawn_model_naming_its_window(window, usize::MAX, script).await
}

async fn spawn_model_naming_its_window(
    window: Option<u64>,
    times: usize,
    script: Vec<(u16, String)>,
) -> (String, Arc<std::sync::Mutex<Vec<Value>>>) {
    let named = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let captured = Arc::new(std::sync::Mutex::new(Vec::new()));
    let queue = Arc::new(std::sync::Mutex::new(
        script
            .into_iter()
            .collect::<std::collections::VecDeque<_>>(),
    ));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let cap = captured.clone();
    tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                break;
            };
            let cap = cap.clone();
            let queue = queue.clone();
            let named = named.clone();
            tokio::spawn(async move {
                let service = service_fn(move |req: Request<Incoming>| {
                    let cap = cap.clone();
                    let queue = queue.clone();
                    let named = named.clone();
                    async move {
                        let answer = |status: u16, body: String| {
                            Ok::<_, Infallible>(
                                Response::builder()
                                    .status(status)
                                    .body(Full::new(Bytes::from(body)))
                                    .unwrap(),
                            )
                        };
                        if req.method() == Method::GET {
                            let asked = req.uri().path() == "/models/test-model";
                            let fresh = asked
                                && named.fetch_add(1, std::sync::atomic::Ordering::SeqCst) < times;
                            return match window {
                                Some(window) if fresh => answer(
                                    200,
                                    serde_json::json!({ "id": "test-model", "context_length": window })
                                        .to_string(),
                                ),
                                _ => answer(404, String::new()),
                            };
                        }
                        let bytes = req.into_body().collect().await.unwrap().to_bytes();
                        let body: Value = serde_json::from_slice(&bytes).unwrap_or_default();
                        cap.lock_recover().push(body.clone());
                        if body["stream"] == serde_json::json!(false) {
                            return answer(
                                200,
                                serde_json::json!({ "choices": [{ "message": { "content": "SUMMARY: read big.txt several times." } }] })
                                    .to_string(),
                            );
                        }
                        let (status, body) = queue.lock_recover().pop_front().unwrap_or_default();
                        answer(status, body)
                    }
                });
                let _ = hyper::server::conn::http1::Builder::new()
                    .serve_connection(TokioIo::new(stream), service)
                    .await;
            });
        }
    });
    (format!("http://{addr}"), captured)
}

fn streamed(captured: &std::sync::Mutex<Vec<Value>>) -> Vec<Value> {
    captured
        .lock_recover()
        .iter()
        .filter(|body| body["stream"] == serde_json::json!(true))
        .cloned()
        .collect()
}

async fn run_turn_on(model: &str, ws: &TempWorkspace, text: &str) -> Vec<SessionEvent> {
    let hub = spawn_hub(4).await;
    let session_id = create_session_ws(hub, model, ws.as_str()).await;
    let (status, _) = request(
        hub,
        Method::POST,
        &format!("/session/{session_id}/message"),
        Some(TOKEN),
        Some(serde_json::json!({ "text": text })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    read_events_until_done(hub, &session_id).await
}

#[tokio::test]
async fn the_answer_reserve_comes_from_the_model_context_window() {
    let ws = TempWorkspace::new();
    let (model, captured) =
        spawn_windowed_model(Some(131_072), vec![(200, text_stream("Hi."))]).await;

    run_turn_on(&model, &ws, "hello").await;

    assert_eq!(streamed(&captured)[0]["max_tokens"], 16_384);
}

#[tokio::test]
async fn a_model_that_names_no_window_is_budgeted_as_a_small_one() {
    let ws = TempWorkspace::new();
    let (model, captured) = spawn_windowed_model(None, vec![(200, text_stream("Hi."))]).await;

    run_turn_on(&model, &ws, "hello").await;

    assert_eq!(streamed(&captured)[0]["max_tokens"], 4_096);
}

fn prefix_of(body: &Value) -> String {
    let mut body = body.clone();
    let fields = body.as_object_mut().unwrap();
    for turn_only in ["stream", "stream_options", "max_tokens"] {
        fields.remove(turn_only);
    }
    let system = fields["messages"][0].clone();
    fields.insert("messages".into(), json!([system]));
    body.to_string()
}

#[tokio::test]
async fn the_warm_up_sends_the_first_requests_prefix_byte_for_byte() {
    let ws = TempWorkspace::new();
    ws.write("CLAUDE.md", "# Rules\nRun the tests before you commit.\n");
    let invoke = json!({ "name": "read_file", "arguments": { "path": "CLAUDE.md" } });
    let (model, captured) = spawn_windowed_model(
        Some(262_144),
        vec![
            (
                200,
                tool_call_stream("c1", "invoke_tool", &invoke.to_string()),
            ),
            (200, text_stream("Hi.")),
        ],
    )
    .await;

    run_turn_on(&model, &ws, "hello").await;

    let sent = captured.lock_recover().clone();
    let warm_up = sent
        .iter()
        .position(|body| body["max_tokens"] == 1)
        .expect("a warm-up request");
    let rounds: Vec<&Value> = sent
        .iter()
        .filter(|body| body["stream"] == json!(true))
        .collect();
    let first = sent
        .iter()
        .position(|body| body["stream"] == json!(true))
        .expect("a turn request");
    assert!(warm_up < first, "the warm-up reached the model first");
    assert_eq!(sent[warm_up]["stream"], json!(false));
    assert!(sent[first]["messages"][0]["content"]
        .as_str()
        .unwrap()
        .contains("Run the tests before you commit."));
    assert!(!sent[first]["tools"].as_array().unwrap().is_empty());
    assert_eq!(rounds.len(), 2, "the tool round asked the model again");
    for round in rounds {
        assert_eq!(prefix_of(&sent[warm_up]), prefix_of(round));
    }
}

#[tokio::test]
async fn an_invoked_tool_shows_on_the_card_by_its_real_name() {
    let ws = TempWorkspace::new();
    ws.write("notes.txt", "the invoked file\n");
    let invoke = json!({ "name": "read_file", "arguments": { "path": "notes.txt" } });
    let (model, captured) = spawn_windowed_model(
        Some(32_768),
        vec![
            (
                200,
                tool_call_stream("c1", "invoke_tool", &invoke.to_string()),
            ),
            (200, text_stream("Read.")),
        ],
    )
    .await;

    let events = run_turn_on(&model, &ws, "read the notes").await;

    let starts: Vec<&whelk_core::event::ToolCallStart> = events
        .iter()
        .filter_map(|event| match event {
            SessionEvent::ToolCallStart(start) => Some(start),
            _ => None,
        })
        .collect();
    assert_eq!(starts.len(), 1);
    assert_eq!(starts[0].name, "read_file");
    let shown: String = events
        .iter()
        .filter_map(|event| match event {
            SessionEvent::ToolCallUpdate(update) => Some(update.arguments_fragment.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(
        serde_json::from_str::<Value>(&shown).unwrap(),
        json!({ "path": "notes.txt" })
    );
    let second = &streamed(&captured)[1];
    let asked = second["messages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|message| message["tool_calls"].is_array())
        .expect("the model's own call is in its transcript");
    assert_eq!(asked["tool_calls"][0]["function"]["name"], "invoke_tool");
    assert!(second.to_string().contains("the invoked file"));
}

async fn warm_ups_through_the_proxy(exposure: whelk_server::upstream::Exposure) -> usize {
    let ws = TempWorkspace::new();
    let (model, captured) =
        spawn_windowed_model(Some(32_768), vec![(200, text_stream("Hi."))]).await;
    let hub = spawn_hub_proxy_exposed(
        vec![("box", &format!("{model}/v1"), exposure)],
        whelk_server::route_table::RouteTable::default(),
    )
    .await;
    let (status, body) = request(
        hub,
        Method::POST,
        "/session",
        Some(TOKEN),
        Some(json!({ "workspace": ws.as_str(), "model": "box/test-model" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let session_id = body["session_id"].as_str().unwrap().to_string();
    let (status, _) = request(
        hub,
        Method::POST,
        &format!("/session/{session_id}/message"),
        Some(TOKEN),
        Some(json!({ "text": "hello" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    read_events_until_done(hub, &session_id).await;
    let sent = captured.lock_recover().clone();
    assert!(sent.iter().any(|body| body["stream"] == json!(true)));
    sent.iter().filter(|body| body["max_tokens"] == 1).count()
}

#[tokio::test]
async fn a_local_upstream_behind_the_proxy_is_warmed() {
    assert_eq!(
        warm_ups_through_the_proxy(whelk_server::upstream::Exposure::Local).await,
        1
    );
}

#[tokio::test]
async fn a_cloud_upstream_is_never_warmed() {
    assert_eq!(
        warm_ups_through_the_proxy(whelk_server::upstream::Exposure::Cloud).await,
        0
    );
}

#[tokio::test]
async fn a_probed_window_holds_for_the_session_after_the_probe_stops_answering() {
    let ws = TempWorkspace::new();
    let (model, captured) =
        spawn_model_naming_its_window(Some(262_144), 1, vec![(200, text_stream("Hi."))]).await;

    run_turn_on(&model, &ws, "hello").await;

    assert_eq!(streamed(&captured)[0]["max_tokens"], 16_384);
}

#[tokio::test]
async fn an_over_budget_transcript_is_compacted_rather_than_failed() {
    let ws = TempWorkspace::new();
    ws.write("big.txt", &"line of a large file\n".repeat(1_500));
    let mut script: Vec<(u16, String)> = (0..6)
        .map(|round| {
            (
                200,
                tool_call_stream(
                    &format!("call_{round}"),
                    "read_file",
                    r#"{"path":"big.txt"}"#,
                ),
            )
        })
        .collect();
    script.push((200, text_stream("All read.")));
    let (model, captured) = spawn_windowed_model(Some(32_768), script).await;

    let events = run_turn_on(&model, &ws, "read big.txt six times").await;

    assert!(events
        .iter()
        .all(|event| !matches!(event, SessionEvent::Error(_))));
    let requests = streamed(&captured);
    assert_eq!(requests.len(), 7);
    let last = requests.last().unwrap().to_string();
    assert!(
        last.contains("[cut to fit the context window") || last.contains("SUMMARY: read big.txt"),
        "the last request was compacted"
    );
    for request in &requests {
        assert!(
            request.to_string().len() / 3 <= 32_768 - 4_096,
            "a request of {} bytes overflows the window",
            request.to_string().len()
        );
        assert_eq!(
            prefix_of(request),
            prefix_of(&requests[0]),
            "the system message and the tool list stay the same through the compaction"
        );
    }
}

#[tokio::test]
async fn a_context_overflow_is_compacted_and_retried_once() {
    let ws = TempWorkspace::new();
    ws.write("big.txt", &"line of a large file\n".repeat(1_500));
    let overflow = serde_json::json!({ "error": "the request exceeds the available context size, n_ctx 32768" });
    let (model, captured) = spawn_windowed_model(
        Some(32_768),
        vec![
            (
                200,
                tool_call_stream("call_1", "read_file", r#"{"path":"big.txt"}"#),
            ),
            (400, overflow.to_string()),
            (200, text_stream("Fits now.")),
        ],
    )
    .await;

    let events = run_turn_on(&model, &ws, "read big.txt").await;

    let requests = streamed(&captured);
    assert_eq!(requests.len(), 3);
    assert!(
        requests[2].to_string().len() < requests[1].to_string().len() / 2,
        "the retry was compacted: {} bytes after {}",
        requests[2].to_string().len(),
        requests[1].to_string().len()
    );
    assert!(events
        .iter()
        .all(|event| !matches!(event, SessionEvent::Error(_))));
}

#[tokio::test]
async fn an_upstream_error_keeps_the_upstream_sentence() {
    let ws = TempWorkspace::new();
    let refusal = serde_json::json!({ "error": { "message": "model test-model is not loaded" } });
    let (model, _) = spawn_windowed_model(None, vec![(404, refusal.to_string())]).await;

    let events = run_turn_on(&model, &ws, "hello").await;

    let error = events
        .iter()
        .find_map(|event| match event {
            SessionEvent::Error(error) => Some(error.clone()),
            _ => None,
        })
        .expect("an error");
    assert!(
        error.message.contains("model test-model is not loaded"),
        "{}",
        error.message
    );
}

#[tokio::test]
async fn a_tool_call_cut_off_at_the_length_limit_does_not_run() {
    let ws = TempWorkspace::new();
    let start = serde_json::json!({"choices":[{"index":0,"delta":{"role":"assistant","tool_calls":[{"index":0,"id":"call_1","type":"function","function":{"name":"write_file","arguments":""}}]}}]});
    let args = serde_json::json!({"choices":[{"index":0,"delta":{"tool_calls":[{"index":0,"function":{"arguments":"{\"path\":\"out.txt\",\"content\":\"half"}}]}}]});
    let finish = serde_json::json!({"choices":[{"index":0,"delta":{},"finish_reason":"length"}]});
    let cut = format!("data: {start}\n\ndata: {args}\n\ndata: {finish}\n\ndata: [DONE]\n\n");
    let (model, captured) =
        spawn_windowed_model(None, vec![(200, cut), (200, text_stream("Stopped."))]).await;

    run_turn_on(&model, &ws, "write out.txt").await;

    assert!(!ws.path.join("out.txt").exists());
    let second = streamed(&captured)[1].to_string();
    assert!(second.contains("token answer limit, so it did not run"));
    assert!(!second.contains("\\\"content\\\":\\\"half"));
}

#[tokio::test]
async fn malformed_tool_arguments_are_refused_and_kept_out_of_the_transcript() {
    let ws = TempWorkspace::new();
    let (model, captured) = spawn_windowed_model(
        None,
        vec![
            (
                200,
                tool_call_stream("call_1", "read_file", "{\"path\": a.txt"),
            ),
            (200, text_stream("Sorry.")),
        ],
    )
    .await;

    run_turn_on(&model, &ws, "read a.txt").await;

    let second = &streamed(&captured)[1];
    let messages = second["messages"].as_array().unwrap();
    let call = messages
        .iter()
        .find(|message| message["tool_calls"].is_array())
        .expect("the call is in the transcript");
    assert_eq!(call["tool_calls"][0]["function"]["arguments"], "{}");
    assert!(second.to_string().contains("were not a valid JSON object"));
}

#[tokio::test]
async fn a_tool_call_with_no_name_is_refused_and_runs_nothing() {
    let ws = TempWorkspace::new();
    let (model, captured) = spawn_windowed_model(
        None,
        vec![
            (
                200,
                tool_call_stream("call_1", "", r#"{"path":"out.txt","content":"x"}"#),
            ),
            (200, text_stream("Sorry.")),
        ],
    )
    .await;

    let events = run_turn_on(&model, &ws, "write out.txt").await;

    assert!(!ws.path.join("out.txt").exists());
    let end = events
        .iter()
        .find_map(|event| match event {
            SessionEvent::ToolCallEnd(end) if end.tool_call_id.0 == "call_1" => Some(end.clone()),
            _ => None,
        })
        .expect("the nameless call ends");
    assert_eq!(end.status, whelk_core::event::ToolCallStatus::Failed);
    assert!(
        end.result
            .as_deref()
            .is_some_and(|note| note.contains("had no tool name, so it did not run")),
        "{:?}",
        end.result
    );
    assert!(!events
        .iter()
        .any(|event| matches!(event, SessionEvent::PermissionRequest(_))));
    assert!(streamed(&captured)[1]
        .to_string()
        .contains("had no tool name, so it did not run"));
}

async fn spawn_get_routes(routes: Vec<(&'static str, Value)>) -> String {
    let routes = Arc::new(routes);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                break;
            };
            let routes = routes.clone();
            tokio::spawn(async move {
                let service = service_fn(move |req: Request<Incoming>| {
                    let found = routes
                        .iter()
                        .find(|(path, _)| *path == req.uri().path())
                        .map(|(_, body)| body.to_string());
                    async move {
                        Ok::<_, Infallible>(
                            Response::builder()
                                .status(if found.is_some() { 200 } else { 404 })
                                .body(Full::new(Bytes::from(found.unwrap_or_default())))
                                .unwrap(),
                        )
                    }
                });
                let _ = hyper::server::conn::http1::Builder::new()
                    .serve_connection(TokioIo::new(stream), service)
                    .await;
            });
        }
    });
    format!("http://{addr}")
}

#[tokio::test]
async fn the_server_answers_a_routed_model_context_window() {
    let upstream = spawn_get_routes(vec![
        ("/v1/models", serde_json::json!({ "object": "list", "data": [{ "id": "qwen3" }] })),
        (
            "/api/v0/models/qwen3",
            serde_json::json!({ "id": "qwen3", "max_context_length": 262_144, "loaded_context_length": 65_536 }),
        ),
    ])
    .await;
    let hub = spawn_hub_routed(
        vec![("lmstudio", &format!("{upstream}/v1"))],
        vec![(whelk_core::routing::RouterTask::Code, "lmstudio", "qwen3")],
    )
    .await;

    let (_, routed) = request(hub, Method::GET, "/v1/models/whelk/code", Some(TOKEN), None).await;
    let (_, direct) = request(
        hub,
        Method::GET,
        "/v1/models/lmstudio/qwen3",
        Some(TOKEN),
        None,
    )
    .await;
    let (_, unknown) = request(
        hub,
        Method::GET,
        "/v1/models/lmstudio/other",
        Some(TOKEN),
        None,
    )
    .await;

    assert_eq!(routed["id"], "whelk/code");
    assert_eq!(routed["context_length"], 65_536);
    assert_eq!(direct["context_length"], 65_536);
    assert!(unknown.get("context_length").is_none());
}

fn git_in(dir: &std::path::Path, args: &[&str]) {
    let status = std::process::Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@t"])
        .args(args)
        .current_dir(dir)
        .status()
        .unwrap();
    assert!(status.success(), "git {args:?}");
}

#[tokio::test]
async fn a_git_session_is_cloned_on_its_branch_and_removed_with_the_session() {
    let root = std::env::temp_dir().join(format!("whelk-git-session-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let seed = root.join("seed");
    std::fs::create_dir_all(&seed).unwrap();
    git_in(&seed, &["init", "-q", "-b", "main"]);
    std::fs::write(seed.join("a.txt"), "a\n").unwrap();
    git_in(&seed, &["add", "a.txt"]);
    git_in(&seed, &["commit", "-q", "-m", "a"]);
    git_in(&root, &["clone", "-q", "--bare", "seed", "origin.git"]);
    let remote = format!("file://{}", root.join("origin.git").display());
    let (hub, state) = spawn_hub_with_sessions(SessionStore::new()).await;
    let git = serde_json::json!({ "remote": remote, "base": "main", "branch": "feature/x" });

    let (both, _) = request(
        hub,
        Method::POST,
        "/session",
        Some(TOKEN),
        Some(serde_json::json!({ "workspace": root.display().to_string(), "git": git, "model": "m", "model_endpoint": "http://127.0.0.1:9/v1" })),
    )
    .await;
    assert_eq!(both, StatusCode::BAD_REQUEST);

    let (status, body) = request(
        hub,
        Method::POST,
        "/session",
        Some(TOKEN),
        Some(serde_json::json!({ "git": git, "model": "m", "model_endpoint": "http://127.0.0.1:9/v1" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["branch"], "feature/x");
    let workspace = std::path::PathBuf::from(body["workspace"].as_str().unwrap());
    assert!(workspace.starts_with(&state.work_root), "{workspace:?}");
    assert_eq!(
        std::fs::read_to_string(workspace.join("a.txt")).unwrap(),
        "a\n"
    );
    let head = std::process::Command::new("git")
        .arg("-C")
        .arg(&workspace)
        .args(["rev-parse", "--abbrev-ref", "HEAD"])
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&head.stdout).trim(), "feature/x");

    let id = body["session_id"].as_str().unwrap().to_string();
    let (deleted, _) = request(
        hub,
        Method::DELETE,
        &format!("/session/{id}"),
        Some(TOKEN),
        None,
    )
    .await;
    assert!(deleted.is_success(), "{deleted}");
    assert!(!workspace.exists(), "the clone outlived its session");
    let _ = std::fs::remove_dir_all(&root);
    let _ = std::fs::remove_dir_all(&state.work_root);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn every_oversized_body_gets_the_413_under_load() {
    let hub = spawn_hub(4).await;
    let big = "x".repeat(1024 * 1024 + 4096);
    let sends = (0..16).map(|_| {
        let big = big.clone();
        tokio::spawn(async move {
            request(
                hub,
                Method::POST,
                "/session",
                Some(TOKEN),
                Some(serde_json::json!({ "model_endpoint": "http://x", "model": "m", "workspace": big })),
            )
            .await
            .0
        })
    });
    for send in sends {
        assert_eq!(send.await.unwrap(), StatusCode::PAYLOAD_TOO_LARGE);
    }
}

async fn spawn_named_host(name: &'static str, model: &'static str) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                break;
            };
            tokio::spawn(async move {
                let service = service_fn(move |req: Request<Incoming>| async move {
                    let body = if req.method() == Method::GET {
                        json!({ "object": "list", "data": [{ "id": model }] }).to_string()
                    } else {
                        let sent = req.into_body().collect().await.unwrap().to_bytes();
                        let sent: Value = serde_json::from_slice(&sent).unwrap_or(Value::Null);
                        json!({ "answered_by": name, "model": sent["model"] }).to_string()
                    };
                    Ok::<_, Infallible>(
                        Response::builder()
                            .status(200)
                            .header("content-type", "application/json")
                            .body(Full::new(Bytes::from(body)))
                            .unwrap(),
                    )
                });
                let _ = hyper::server::conn::http1::Builder::new()
                    .serve_connection(TokioIo::new(stream), service)
                    .await;
            });
        }
    });
    port
}

async fn closed_port() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    listener.local_addr().unwrap().port()
}

fn builtin_host(port: Option<u16>) -> whelk_server::config::ModelHostConfig {
    whelk_server::config::ModelHostConfig {
        enabled: port.is_some(),
        name: "builtin".to_string(),
        command: vec!["mlx_lm.server".to_string()],
        port: port.unwrap_or(8091),
        model: Some("lmstudio-community/Qwen3.8-27B-MLX-4bit".to_string()),
        revision: "main".to_string(),
        quant: None,
        local_gguf: None,
        refused: None,
        engines: Vec::new(),
        bundled: whelk_server::engine::Bundled::Unknown,
        embedding: false,
    }
}

async fn spawn_hub_hosting(
    external: Option<u16>,
    builtin: Option<u16>,
    routes: &[(&str, &str)],
) -> SocketAddr {
    let mut registry = whelk_server::upstream::UpstreamRegistry::of(
        external
            .map(|port| whelk_server::upstream::Upstream {
                name: "lmstudio".to_string(),
                base_url: format!("http://127.0.0.1:{port}/v1"),
                exposure: whelk_server::upstream::Exposure::Local,
                api_key: None,
            })
            .into_iter()
            .collect(),
    );
    let registered = whelk_server::model_host::register(&builtin_host(builtin), &mut registry);
    assert_eq!(registered, builtin.is_some());
    let table = whelk_server::route_table::RouteTable::from_lookup(&registry, None, |key| {
        routes
            .iter()
            .find(|(name, _)| *name == key)
            .map(|(_, value)| value.to_string())
    });
    spawn_hub_registry(registry, table).await
}

async fn model_ids(hub: SocketAddr) -> Vec<String> {
    let (status, body, _) = request_text(hub, Method::GET, "/v1/models", None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let body: Value = serde_json::from_str(&body).unwrap();
    body["data"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["id"].as_str().unwrap().to_string())
        .collect()
}

async fn answered_by(hub: SocketAddr, model: &str) -> (StatusCode, Value) {
    let (status, body, _) = request_text(
        hub,
        Method::POST,
        "/v1/chat/completions",
        Some(json!({ "model": model, "messages": [] })),
    )
    .await;
    (status, serde_json::from_str(&body).unwrap_or(Value::Null))
}

#[tokio::test]
async fn an_external_host_alone_serves_with_no_builtin_host() {
    let lmstudio = spawn_named_host("lmstudio", "qwen3-coder").await;
    let hub = spawn_hub_hosting(Some(lmstudio), None, &[]).await;

    assert_eq!(model_ids(hub).await, vec!["lmstudio/qwen3-coder"]);
    let (status, body) = answered_by(hub, "lmstudio/qwen3-coder").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["answered_by"], "lmstudio");
    let (status, body) = answered_by(hub, "qwen3-coder").await;
    assert_eq!(
        status,
        StatusCode::OK,
        "a bare model resolves through discovery"
    );
    assert_eq!(body["answered_by"], "lmstudio");
}

#[tokio::test]
async fn the_builtin_host_alone_serves_with_no_external_host() {
    let builtin = spawn_named_host("builtin", "qwen3.8-27b").await;
    let hub = spawn_hub_hosting(
        None,
        Some(builtin),
        &[("WHELK_ROUTE_CODE", "builtin/qwen3.8-27b")],
    )
    .await;

    let ids = model_ids(hub).await;
    assert!(ids.contains(&"builtin/qwen3.8-27b".to_string()), "{ids:?}");
    let (_, body) = answered_by(hub, "qwen3.8-27b").await;
    assert_eq!(body["answered_by"], "builtin");
    let (_, body) = answered_by(hub, "whelk/code").await;
    assert_eq!(
        body["answered_by"], "builtin",
        "a route may name the built-in host"
    );
}

#[tokio::test]
async fn both_hosts_serve_side_by_side_and_each_is_reached_by_its_name() {
    let lmstudio = spawn_named_host("lmstudio", "qwen3-coder").await;
    let builtin = spawn_named_host("builtin", "qwen3.8-27b").await;
    let hub = spawn_hub_hosting(Some(lmstudio), Some(builtin), &[]).await;

    let ids = model_ids(hub).await;
    assert_eq!(
        ids,
        vec!["lmstudio/qwen3-coder", "builtin/qwen3.8-27b"],
        "the operator's upstream is listed first"
    );
    let (_, body) = answered_by(hub, "builtin/qwen3.8-27b").await;
    assert_eq!(body["answered_by"], "builtin");
    assert_eq!(body["model"], "qwen3.8-27b");
    let (_, body) = answered_by(hub, "lmstudio/qwen3-coder").await;
    assert_eq!(body["answered_by"], "lmstudio");
}

#[tokio::test]
async fn a_route_over_both_hosts_fails_over_in_either_direction() {
    let lmstudio = spawn_named_host("lmstudio", "qwen3-coder").await;
    let builtin = spawn_named_host("builtin", "qwen3.8-27b").await;
    let chain = [(
        "WHELK_ROUTE_CODE",
        "builtin/qwen3.8-27b,lmstudio/qwen3-coder",
    )];
    let builtin_down = spawn_hub_hosting(Some(lmstudio), Some(closed_port().await), &chain).await;
    let (status, body) = answered_by(builtin_down, "whelk/code").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body["answered_by"], "lmstudio",
        "a stopped engine falls through to the external host"
    );

    let reverse = [(
        "WHELK_ROUTE_CODE",
        "lmstudio/qwen3-coder,builtin/qwen3.8-27b",
    )];
    let lmstudio_down = spawn_hub_hosting(Some(closed_port().await), Some(builtin), &reverse).await;
    let (status, body) = answered_by(lmstudio_down, "whelk/code").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body["answered_by"], "builtin",
        "a stopped external host falls through to the built-in host"
    );
}

fn first_user_text(body: &Value) -> String {
    body["messages"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|m| m["role"] == "user")
        .and_then(|m| m["content"].as_str())
        .unwrap_or_default()
        .to_string()
}

fn tool_results(body: &Value) -> Vec<String> {
    body["messages"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|m| m["role"] == "tool")
        .filter_map(|m| m["content"].as_str().map(str::to_string))
        .collect()
}

fn offered_names(body: &Value) -> Vec<String> {
    body["tools"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|t| t["function"]["name"].as_str().map(str::to_string))
        .collect()
}

const AUDITS: [&str; 3] = ["A", "B", "C"];

fn delegate_call() -> String {
    let children: Vec<Value> = AUDITS
        .iter()
        .map(|letter| json!({ "prompt": format!("AUDIT-{letter}: read {letter}.txt and report"), "tools": ["read_file"], "max_rounds": 3 }))
        .collect();
    tool_call_stream(
        "call-delegate",
        "delegate",
        &json!({ "children": children }).to_string(),
    )
}

async fn delegating_reply(
    body: &Value,
    barrier: &tokio::sync::Barrier,
    hold_children: bool,
) -> String {
    let user = first_user_text(body);
    let results = tool_results(body);
    let Some(letter) = AUDITS
        .iter()
        .find(|l| user.starts_with(&format!("AUDIT-{l}:")))
    else {
        return match results.first() {
            None => delegate_call(),
            Some(merged) => text_stream(&format!("Merged report.\n{merged}")),
        };
    };
    if hold_children {
        std::future::pending::<()>().await;
    }
    if let Some(read) = results.first() {
        return text_stream(&format!("{letter} audit: {}", read.trim()));
    }
    let together = tokio::time::timeout(Duration::from_secs(5), barrier.wait())
        .await
        .is_ok();
    if !together {
        return text_stream("SERIAL: the children did not run together");
    }
    tool_call_stream(
        &format!("read-{letter}"),
        "read_file",
        &json!({ "path": format!("{letter}.txt") }).to_string(),
    )
}

async fn spawn_delegating_model(
    hold_children: bool,
) -> (String, Arc<std::sync::Mutex<Vec<Value>>>) {
    let captured = Arc::new(std::sync::Mutex::new(Vec::new()));
    let barrier = Arc::new(tokio::sync::Barrier::new(AUDITS.len()));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let cap = captured.clone();
    tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                break;
            };
            let io = TokioIo::new(stream);
            let cap = cap.clone();
            let barrier = barrier.clone();
            tokio::spawn(async move {
                let service = service_fn(move |req: Request<Incoming>| {
                    let cap = cap.clone();
                    let barrier = barrier.clone();
                    async move {
                        if req.method() == Method::GET {
                            let props = req.uri().path().ends_with("/props");
                            let body = if props { r#"{"total_slots":3}"# } else { "" };
                            return Ok::<_, Infallible>(
                                Response::builder()
                                    .status(if props { 200 } else { 404 })
                                    .body(Full::new(Bytes::from(body)))
                                    .unwrap(),
                            );
                        }
                        let bytes = req.into_body().collect().await.unwrap().to_bytes();
                        let body: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
                        cap.lock_recover().push(body.clone());
                        let reply = delegating_reply(&body, &barrier, hold_children).await;
                        Ok::<_, Infallible>(
                            Response::builder()
                                .status(200)
                                .header("content-type", "text/event-stream")
                                .body(Full::new(Bytes::from(reply)))
                                .unwrap(),
                        )
                    }
                });
                let _ = hyper::server::conn::http1::Builder::new()
                    .serve_connection(io, service)
                    .await;
            });
        }
    });
    (format!("http://{addr}"), captured)
}

async fn send_message(hub: SocketAddr, session_id: &str, text: &str) {
    let (status, _) = request(
        hub,
        Method::POST,
        &format!("/session/{session_id}/message"),
        Some(TOKEN),
        Some(json!({ "text": text })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn a_work_session_runs_three_read_only_audits_as_parallel_children_and_merges_them() {
    let ws = TempWorkspace::new();
    for letter in AUDITS {
        ws.write(&format!("{letter}.txt"), &format!("finding {letter}\n"));
    }
    let (model, captured) = spawn_delegating_model(false).await;
    let hub = spawn_hub(4).await;
    let parent = create_session_ws(hub, &model, ws.as_str()).await;
    send_message(hub, &parent, "Run three audits in parallel").await;
    let events = read_events_until_done(hub, &parent).await;

    let starts: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            SessionEvent::ChildSessionStart(s) => Some(s.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(starts.len(), 3, "{events:?}");
    assert!(starts
        .iter()
        .all(|s| s.tool_call_id.0 == "call-delegate" && s.tools == ["read_file"]));
    let ends: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            SessionEvent::ChildSessionEnd(end) => Some(end.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(ends.len(), 3);
    for letter in AUDITS {
        let said = format!("{letter} audit: 1\tfinding {letter}");
        assert!(
            ends.iter().any(
                |end| end.status == whelk_core::event::ToolCallStatus::Completed
                    && end.answer.as_deref().unwrap_or("").starts_with(&said)
            ),
            "child {letter} must answer from its own read: {ends:?}"
        );
    }

    let merged = events
        .iter()
        .find_map(|e| match e {
            SessionEvent::ToolCallEnd(end) if end.tool_call_id.0 == "call-delegate" => {
                end.result.clone()
            }
            _ => None,
        })
        .expect("the delegate call ends with the merged answers");
    for letter in AUDITS {
        assert!(
            merged.contains(&format!("{letter} audit: 1\tfinding {letter}")),
            "{merged}"
        );
    }
    assert!(merged.contains("at most 3 running"), "{merged}");
    let text: String = events
        .iter()
        .filter_map(|e| match e {
            SessionEvent::MessageDelta(d) => Some(d.text.as_str()),
            _ => None,
        })
        .collect();
    assert!(text.contains("Merged report."), "{text}");

    let state = whelk_core::projection::reduce(&events);
    let children: Vec<_> = state
        .messages
        .iter()
        .flat_map(|m| &m.segments)
        .filter_map(|s| match s {
            whelk_core::projection::Segment::ToolCall(call) => Some(call.children.clone()),
            _ => None,
        })
        .flatten()
        .collect();
    assert_eq!(children.len(), 3);
    assert!(children.iter().all(|c| c.answer.is_some()));

    let child = &starts[0].session_id;
    let child_events = read_events_until_done(hub, child).await;
    assert!(child_events.iter().any(|e| matches!(
        e,
        SessionEvent::ToolCallEnd(end) if end.result.as_deref().unwrap_or("").contains("finding")
    )));
    let (status, digest) = request(hub, Method::GET, "/digest", Some(TOKEN), None).await;
    assert_eq!(status, StatusCode::OK, "{digest}");
    let row = digest["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["session_id"] == child.as_str())
        .cloned()
        .expect("the child is a real session on the server");
    assert_eq!(row["parent_id"], parent.as_str());

    let reqs = captured.lock_recover();
    assert!(offered_names(&reqs[0]).contains(&"delegate".to_string()));
    for body in reqs
        .iter()
        .filter(|b| first_user_text(b).starts_with("AUDIT-"))
    {
        assert_eq!(
            offered_names(body),
            ["read_file"],
            "a child sees only its allowlist"
        );
    }
}

fn fleet_call() -> String {
    tool_call_stream(
        "call-fleet",
        "fleet",
        &json!({
            "units": [
                { "prompt": "UNIT-1: produce the first result", "tools": [] },
                { "prompt": "UNIT-2: produce the second result", "tools": [] }
            ],
            "verify": { "prompt": "Check the unit result.", "tools": [] }
        })
        .to_string(),
    )
}

fn fleet_reply(body: &Value) -> String {
    let user = first_user_text(body);
    let results = tool_results(body);
    // A verifier runs on a fresh context whose only user turn is the built
    // verify prompt, which carries the worker's result.
    if user.contains("The result the worker returned:") {
        if user.contains("UNIT-1:") {
            return text_stream("I read the first result.\nVERDICT: PASS");
        }
        if user.contains("good result the second time") {
            return text_stream("The correction holds.\nVERDICT: PASS");
        }
        return text_stream("The second result is wrong.\nVERDICT: FAIL: it is wrong");
    }
    if user.starts_with("UNIT-1:") {
        return text_stream("unit one result");
    }
    if user.starts_with("UNIT-2:") {
        if user.contains("A previous attempt did not pass") {
            return text_stream("good result the second time");
        }
        return text_stream("bad result");
    }
    match results.first() {
        None => fleet_call(),
        Some(_) => text_stream("Done."),
    }
}

async fn spawn_fleet_model() -> (String, Arc<std::sync::Mutex<Vec<Value>>>) {
    let captured = Arc::new(std::sync::Mutex::new(Vec::new()));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let cap = captured.clone();
    tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                break;
            };
            let io = TokioIo::new(stream);
            let cap = cap.clone();
            tokio::spawn(async move {
                let service = service_fn(move |req: Request<Incoming>| {
                    let cap = cap.clone();
                    async move {
                        if req.method() == Method::GET {
                            let props = req.uri().path().ends_with("/props");
                            let body = if props { r#"{"total_slots":3}"# } else { "" };
                            return Ok::<_, Infallible>(
                                Response::builder()
                                    .status(if props { 200 } else { 404 })
                                    .body(Full::new(Bytes::from(body)))
                                    .unwrap(),
                            );
                        }
                        let bytes = req.into_body().collect().await.unwrap().to_bytes();
                        let body: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
                        cap.lock_recover().push(body.clone());
                        let reply = fleet_reply(&body);
                        Ok::<_, Infallible>(
                            Response::builder()
                                .status(200)
                                .header("content-type", "text/event-stream")
                                .body(Full::new(Bytes::from(reply)))
                                .unwrap(),
                        )
                    }
                });
                let _ = hyper::server::conn::http1::Builder::new()
                    .serve_connection(io, service)
                    .await;
            });
        }
    });
    (format!("http://{addr}"), captured)
}

#[tokio::test]
async fn a_fleet_verifies_each_unit_on_fresh_context_and_corrects_the_one_that_fails() {
    std::env::set_var("WHELK_FLEET", "1");
    let ws = TempWorkspace::new();
    let (model, captured) = spawn_fleet_model().await;
    let hub = spawn_hub(4).await;
    let parent = create_session_ws(hub, &model, ws.as_str()).await;
    send_message(hub, &parent, "Run the work as a fleet").await;
    let events = read_events_until_done(hub, &parent).await;

    let result = events
        .iter()
        .find_map(|e| match e {
            SessionEvent::ToolCallEnd(end) if end.tool_call_id.0 == "call-fleet" => {
                end.result.clone()
            }
            _ => None,
        })
        .expect("the fleet call ends with a synthesized result");
    assert!(
        result.contains("2 verified"),
        "both units pass in the end: {result}"
    );
    assert!(result.contains("unit one result"), "{result}");
    assert!(
        result.contains("good result the second time"),
        "the corrected answer is synthesized: {result}"
    );
    assert!(
        !result.contains("bad result"),
        "the failed first attempt is not in the verified result: {result}"
    );

    let reqs = captured.lock_recover();
    assert!(
        offered_names(&reqs[0]).contains(&"fleet".to_string()),
        "the fleet tool is offered when the flag is on"
    );
    assert!(
        reqs.iter()
            .any(|b| first_user_text(b).contains("The result the worker returned:")),
        "a verifier ran on a fresh context carrying the worker's result"
    );
    assert!(
        reqs.iter()
            .any(|b| first_user_text(b).contains("A previous attempt did not pass")),
        "the unit that failed its check was retried with the reason"
    );
    drop(reqs);
    std::env::remove_var("WHELK_FLEET");
}

#[tokio::test]
async fn aborting_the_parent_cancels_every_child() {
    let (model, _) = spawn_delegating_model(true).await;
    let hub = spawn_hub(4).await;
    let ws = TempWorkspace::new();
    let parent = create_session_ws(hub, &model, ws.as_str()).await;
    send_message(hub, &parent, "Run three audits in parallel").await;
    tokio::time::sleep(Duration::from_millis(400)).await;
    let (status, _) = request(
        hub,
        Method::POST,
        &format!("/session/{parent}/abort"),
        Some(TOKEN),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let events = read_events_until_done(hub, &parent).await;
    let ends: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            SessionEvent::ChildSessionEnd(end) => Some(end.status),
            _ => None,
        })
        .collect();
    assert_eq!(
        ends,
        [whelk_core::event::ToolCallStatus::Cancelled; 3],
        "{events:?}"
    );
}

fn make_git_origin(name: &str) -> (std::path::PathBuf, String) {
    fn git_in(dir: &std::path::Path, args: &[&str]) {
        let ok = std::process::Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@t"])
            .args(args)
            .current_dir(dir)
            .status()
            .unwrap()
            .success();
        assert!(ok, "git {args:?}");
    }
    let root = std::env::temp_dir().join(format!("whelk-run-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let seed = root.join("seed");
    std::fs::create_dir_all(&seed).unwrap();
    git_in(&seed, &["init", "-q", "-b", "main"]);
    std::fs::write(seed.join("a.txt"), "a\n").unwrap();
    git_in(&seed, &["add", "a.txt"]);
    git_in(&seed, &["commit", "-q", "-m", "a"]);
    git_in(&root, &["clone", "-q", "--bare", "seed", "origin.git"]);
    let remote = format!("file://{}", root.join("origin.git").display());
    (root, remote)
}

#[tokio::test]
async fn a_remote_coding_run_clones_edits_and_returns_a_diff() {
    let (origin, remote) = make_git_origin("diff");
    // Every model turn edits the tracked file and carries usage. Identical
    // responses keep the run deterministic whatever order the model's calls
    // pop the queue in.
    let edit = {
        let start = json!({"choices":[{"index":0,"delta":{"role":"assistant","tool_calls":[{"index":0,"id":"call_w","type":"function","function":{"name":"write_file","arguments":""}}]}}]});
        let args = json!({"choices":[{"index":0,"delta":{"tool_calls":[{"index":0,"function":{"arguments":"{\"path\":\"a.txt\",\"content\":\"edited\\n\"}"}}]}}]});
        let finish = json!({"choices":[{"index":0,"delta":{},"finish_reason":"tool_calls"}]});
        let usage = json!({"choices":[],"usage":{"prompt_tokens":11,"completion_tokens":4,"total_tokens":15}});
        format!(
            "data: {start}\n\ndata: {args}\n\ndata: {finish}\n\ndata: {usage}\n\ndata: [DONE]\n\n"
        )
    };
    let hub = spawn_hub(4).await;

    // The run clones, edits and diffs. Retry the whole flow a few times, so a
    // git clone or a turn starved under heavy parallel test load does not flake.
    let mut last = String::new();
    for _ in 0..5 {
        let (model, _cap) =
            spawn_capturing_model(vec![edit.clone(), edit.clone(), edit.clone()]).await;
        let (status, body) = request(
            hub,
            Method::POST,
            "/session",
            Some(TOKEN),
            Some(json!({
                "git": { "remote": remote, "base": "main", "branch": "feature/run" },
                "egress_allowlist": [],
                "model_endpoint": model,
                "model": "test-model",
                "policy": "network_only",
            })),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let session_id = body["session_id"].as_str().unwrap().to_string();
        let workspace = body["workspace"].as_str().unwrap().to_string();

        let (status, _) = request(
            hub,
            Method::POST,
            &format!("/session/{session_id}/loop"),
            Some(TOKEN),
            Some(json!({ "prompt": "edit the file", "max_iterations": 1, "max_tokens": 100000 })),
        )
        .await;
        assert_eq!(status, StatusCode::OK);

        let loop_body = wait_until_loop_inactive(hub, &session_id).await;
        let (_, diff_body) = request(
            hub,
            Method::GET,
            &format!("/session/{session_id}/diff"),
            Some(TOKEN),
            None,
        )
        .await;
        let diff = diff_body["diff"].as_str().unwrap_or_default().to_string();

        let (status, _) = request(
            hub,
            Method::DELETE,
            &format!("/session/{session_id}"),
            Some(TOKEN),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);

        if diff.contains("a.txt") && diff.contains("edited") {
            // The edit landed: the metering is populated, the stop reason is a
            // run reason, and teardown swept the clone.
            assert!(
                loop_body["iterations"].as_u64().unwrap() >= 1,
                "{loop_body}"
            );
            assert!(
                loop_body["prompt_tokens"].as_u64().unwrap() >= 11
                    && loop_body["completion_tokens"].as_u64().unwrap() >= 4,
                "the prompt and completion tokens are metered: {loop_body}"
            );
            assert!(
                loop_body["tokens_used"].as_u64().unwrap() >= 15,
                "metering is populated: {loop_body}"
            );
            assert_eq!(
                loop_body["last_exit"],
                json!("budget_exhausted"),
                "{loop_body}"
            );
            assert!(
                !std::path::Path::new(&workspace).exists(),
                "the clone workspace is gone after teardown"
            );
            let _ = std::fs::remove_dir_all(&origin);
            return;
        }
        last = diff;
    }
    let _ = std::fs::remove_dir_all(&origin);
    panic!("the run never produced a diff with the edit; last was {last:?}");
}

#[tokio::test]
async fn a_clone_token_never_appears_in_the_error_the_server_returns() {
    let model = spawn_fake_model(text_stream("x")).await;
    let hub = spawn_hub(4).await;

    // An unreachable https remote with a run token: the clone fails, and the
    // token must not reach the error the server returns, because it is carried
    // in the clone's environment, never the remote or the command line.
    let (status, body) = request(
        hub,
        Method::POST,
        "/session",
        Some(TOKEN),
        Some(json!({
            "git": { "remote": "https://127.0.0.1:1/owner/repo.git", "base": "main", "branch": "feature/x" },
            "clone": { "token": "clone_s3cret_token", "expires_in_secs": 120 },
            "egress_allowlist": [],
            "model_endpoint": model,
            "model": "test-model",
        })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_GATEWAY, "{body}");
    assert!(
        !body.to_string().contains("clone_s3cret_token"),
        "the clone token leaked into the error: {body}"
    );
}
