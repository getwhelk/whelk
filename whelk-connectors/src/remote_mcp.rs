use std::collections::HashMap;
use std::sync::Arc;

use bytes::Bytes;
use http_body_util::Full;
use hyper::header::{HeaderName, HeaderValue};
use hyper_util::rt::TokioIo;
use rmcp::model::ClientJsonRpcMessage;
use rmcp::transport::streamable_http_client::{
    StreamableHttpClient, StreamableHttpError, StreamableHttpPostResponse,
};
use tokio::net::TcpStream;

use rmcp::ServiceExt;

use crate::{Connector, ConnectorError, ConnectorTool};

#[derive(Debug)]
pub enum RemoteError {
    Endpoint(String),
    Undeclared { declared: String, attempted: String },
    Blocked(String),
    Transport(String),
}

impl std::fmt::Display for RemoteError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RemoteError::Endpoint(why)
            | RemoteError::Blocked(why)
            | RemoteError::Transport(why) => {
                write!(f, "{why}")
            }
            RemoteError::Undeclared {
                declared,
                attempted,
            } => write!(
                f,
                "refusing `{attempted}`: this connector declared `{declared}` \
                 and reaches nothing else"
            ),
        }
    }
}

impl std::error::Error for RemoteError {}

#[derive(Clone)]
pub struct DeclaredHostClient {
    declared: Arc<str>,
    tls: tokio_rustls::TlsConnector,
    head_timeout: std::time::Duration,
}

/// The ring crypto provider that every TLS config here uses.
///
/// rustls 0.23.48 deprecates `ring::default_provider` because ring has no
/// post-quantum key exchange. Moving to aws-lc-rs is a separate decision, so
/// this one function allows the deprecation and keeps today's behavior.
#[allow(deprecated)]
fn ring_provider() -> tokio_rustls::rustls::crypto::CryptoProvider {
    tokio_rustls::rustls::crypto::ring::default_provider()
}

const STEP_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

pub const DEFAULT_HEAD_TIMEOUT: std::time::Duration = STEP_TIMEOUT;

const MAX_RESPONSE_BYTES: usize = 4 * 1024 * 1024;

impl DeclaredHostClient {
    pub fn new(declared: impl Into<String>) -> Self {
        let roots = tokio_rustls::rustls::RootCertStore {
            roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
        };
        let config =
            tokio_rustls::rustls::ClientConfig::builder_with_provider(ring_provider().into())
                .with_safe_default_protocol_versions()
                .expect("ring supports the default protocol versions")
                .with_root_certificates(roots)
                .with_no_client_auth();
        Self {
            declared: declared.into().to_lowercase().into(),
            tls: tokio_rustls::TlsConnector::from(Arc::new(config)),
            head_timeout: DEFAULT_HEAD_TIMEOUT,
        }
    }

    pub fn with_head_timeout(mut self, head_timeout: std::time::Duration) -> Self {
        self.head_timeout = head_timeout;
        self
    }

    fn target(&self, uri: &str) -> Result<(String, u16, bool, String), RemoteError> {
        let parsed: hyper::Uri = uri
            .parse()
            .map_err(|_| RemoteError::Endpoint(format!("`{uri}` is not a URL")))?;
        let secure = match parsed.scheme_str() {
            Some("https") => true,
            Some("http") => false,
            other => {
                return Err(RemoteError::Endpoint(format!(
                    "`{}` is not a scheme this hub connects to",
                    other.unwrap_or("(none)")
                )));
            }
        };
        let host = parsed
            .host()
            .ok_or_else(|| RemoteError::Endpoint(format!("`{uri}` names no host")))?
            .to_lowercase();
        if !crate::egress_guard::HostPolicy::Declared(vec![self.declared.to_string()]).admits(&host)
        {
            return Err(RemoteError::Undeclared {
                declared: self.declared.to_string(),
                attempted: host,
            });
        }
        let port = parsed.port_u16().unwrap_or(if secure { 443 } else { 80 });
        let path = parsed
            .path_and_query()
            .map(|p| p.as_str().to_string())
            .unwrap_or_else(|| "/".to_string());
        Ok((host, port, secure, path))
    }
}

impl DeclaredHostClient {
    async fn send(
        &self,
        uri: &str,
        method: hyper::Method,
        body: Option<Bytes>,
        headers: Vec<(HeaderName, HeaderValue)>,
    ) -> Result<hyper::Response<hyper::body::Incoming>, RemoteError> {
        let (host, port, secure, path) = self.target(uri)?;

        let addrs = tokio::time::timeout(
            STEP_TIMEOUT,
            crate::egress_guard::operator_addrs_async(&host, port),
        )
        .await
        .map_err(|_| RemoteError::Transport(format!("timed out resolving `{host}`")))?
        .map_err(RemoteError::Transport)?;
        let tcp = tokio::time::timeout(STEP_TIMEOUT, TcpStream::connect(addrs.as_slice()))
            .await
            .map_err(|_| RemoteError::Transport(format!("timed out reaching `{host}`")))?
            .map_err(|e| RemoteError::Transport(format!("couldn't reach `{host}`: {e}")))?;

        let authority = if port == if secure { 443 } else { 80 } {
            host.clone()
        } else {
            format!("{host}:{port}")
        };
        let mut request = hyper::Request::builder()
            .method(method)
            .uri(&path)
            .header(hyper::header::HOST, authority);
        for (name, value) in headers {
            request = request.header(name, value);
        }
        let request = request
            .body(Full::new(body.unwrap_or_default()))
            .map_err(|e| RemoteError::Transport(e.to_string()))?;

        if secure {
            let name = tokio_rustls::rustls::pki_types::ServerName::try_from(host.clone())
                .map_err(|_| RemoteError::Endpoint(format!("`{host}` is not a valid TLS name")))?;
            let stream = tokio::time::timeout(STEP_TIMEOUT, self.tls.connect(name, tcp))
                .await
                .map_err(|_| RemoteError::Transport(format!("TLS to `{host}` timed out")))?
                .map_err(|e| RemoteError::Transport(format!("TLS to `{host}` failed: {e}")))?;
            Self::drive(TokioIo::new(stream), request, self.head_timeout).await
        } else {
            Self::drive(TokioIo::new(tcp), request, self.head_timeout).await
        }
    }

    async fn drive<I>(
        io: I,
        request: hyper::Request<Full<Bytes>>,
        head_timeout: std::time::Duration,
    ) -> Result<hyper::Response<hyper::body::Incoming>, RemoteError>
    where
        I: hyper::rt::Read + hyper::rt::Write + Unpin + Send + 'static,
    {
        let (mut sender, conn) = hyper::client::conn::http1::handshake(io)
            .await
            .map_err(|e| RemoteError::Transport(e.to_string()))?;
        tokio::spawn(async move {
            let _ = conn.await;
        });
        tokio::time::timeout(head_timeout, sender.send_request(request))
            .await
            .map_err(|_| {
                RemoteError::Transport(format!(
                    "the server sent no response head in {} s",
                    head_timeout.as_secs()
                ))
            })?
            .map_err(|e| RemoteError::Transport(e.to_string()))
    }
}

impl StreamableHttpClient for DeclaredHostClient {
    type Error = RemoteError;

    async fn post_message(
        &self,
        uri: Arc<str>,
        message: ClientJsonRpcMessage,
        session_id: Option<Arc<str>>,
        auth_header: Option<String>,
        custom_headers: HashMap<HeaderName, HeaderValue>,
    ) -> Result<StreamableHttpPostResponse, StreamableHttpError<Self::Error>> {
        let body = serde_json::to_vec(&message)
            .map_err(|e| StreamableHttpError::Client(RemoteError::Transport(e.to_string())))?;
        let mut headers = Self::common(session_id, auth_header, custom_headers);
        headers.push((
            hyper::header::CONTENT_TYPE,
            HeaderValue::from_static("application/json"),
        ));
        headers.push((
            hyper::header::ACCEPT,
            HeaderValue::from_static("application/json, text/event-stream"),
        ));

        let response = self
            .send(&uri, hyper::Method::POST, Some(Bytes::from(body)), headers)
            .await
            .map_err(StreamableHttpError::Client)?;

        let status = response.status();
        if status == hyper::StatusCode::ACCEPTED {
            return Ok(StreamableHttpPostResponse::Accepted);
        }
        if !status.is_success() {
            return Err(StreamableHttpError::Client(RemoteError::Transport(
                format!("the MCP server answered {status}"),
            )));
        }
        let session = Self::session_of(&response);
        let is_sse = response
            .headers()
            .get(hyper::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.starts_with("text/event-stream"));

        if is_sse {
            let stream = sse_stream::SseStream::new(response.into_body());
            return Ok(StreamableHttpPostResponse::Sse(Box::pin(stream), session));
        }
        let bytes = Self::collect_bounded(response.into_body())
            .await
            .map_err(StreamableHttpError::Client)?;
        let parsed = serde_json::from_slice(&bytes)
            .map_err(|e| StreamableHttpError::Client(RemoteError::Transport(e.to_string())))?;
        Ok(StreamableHttpPostResponse::Json(parsed, session))
    }

    async fn delete_session(
        &self,
        uri: Arc<str>,
        session_id: Arc<str>,
        auth_header: Option<String>,
        custom_headers: HashMap<HeaderName, HeaderValue>,
    ) -> Result<(), StreamableHttpError<Self::Error>> {
        let headers = Self::common(Some(session_id), auth_header, custom_headers);
        let response = self
            .send(&uri, hyper::Method::DELETE, None, headers)
            .await
            .map_err(StreamableHttpError::Client)?;
        let _ = response.status();
        Ok(())
    }

    async fn get_stream(
        &self,
        uri: Arc<str>,
        session_id: Arc<str>,
        last_event_id: Option<String>,
        auth_header: Option<String>,
        custom_headers: HashMap<HeaderName, HeaderValue>,
    ) -> Result<
        futures::stream::BoxStream<'static, Result<sse_stream::Sse, sse_stream::Error>>,
        StreamableHttpError<Self::Error>,
    > {
        let mut headers = Self::common(Some(session_id), auth_header, custom_headers);
        headers.push((
            hyper::header::ACCEPT,
            HeaderValue::from_static("text/event-stream"),
        ));
        if let Some(id) = last_event_id {
            if let Ok(value) = HeaderValue::from_str(&id) {
                headers.push((HeaderName::from_static("last-event-id"), value));
            }
        }
        let response = self
            .send(&uri, hyper::Method::GET, None, headers)
            .await
            .map_err(StreamableHttpError::Client)?;
        if !response.status().is_success() {
            return Err(StreamableHttpError::Client(RemoteError::Transport(
                format!(
                    "the MCP server answered {} to the event stream",
                    response.status()
                ),
            )));
        }
        Ok(Box::pin(sse_stream::SseStream::new(response.into_body())))
    }
}

impl DeclaredHostClient {
    fn common(
        session_id: Option<Arc<str>>,
        auth_header: Option<String>,
        custom_headers: HashMap<HeaderName, HeaderValue>,
    ) -> Vec<(HeaderName, HeaderValue)> {
        let mut headers: Vec<(HeaderName, HeaderValue)> = custom_headers.into_iter().collect();
        if let Some(session) = session_id {
            if let Ok(value) = HeaderValue::from_str(&session) {
                headers.push((HeaderName::from_static("mcp-session-id"), value));
            }
        }
        if let Some(auth) = auth_header {
            if let Ok(value) = HeaderValue::from_str(&auth) {
                headers.push((hyper::header::AUTHORIZATION, value));
            }
        }
        headers
    }

    async fn collect_bounded(body: hyper::body::Incoming) -> Result<Bytes, RemoteError> {
        use http_body_util::BodyExt as _;
        let mut body = body;
        let mut collected = Vec::new();
        while let Some(frame) = body.frame().await {
            let frame = frame.map_err(|e| RemoteError::Transport(e.to_string()))?;
            if let Some(chunk) = frame.data_ref() {
                if collected.len() + chunk.len() > MAX_RESPONSE_BYTES {
                    return Err(RemoteError::Transport(format!(
                        "the server's answer passed {MAX_RESPONSE_BYTES} bytes, so it was refused"
                    )));
                }
                collected.extend_from_slice(chunk);
            }
        }
        Ok(Bytes::from(collected))
    }

    fn session_of<B>(response: &hyper::Response<B>) -> Option<String> {
        response
            .headers()
            .get("mcp-session-id")
            .and_then(|v| v.to_str().ok())
            .map(str::to_string)
    }
}

impl std::fmt::Debug for DeclaredHostClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DeclaredHostClient")
            .field("declared", &self.declared)
            .finish()
    }
}

pub struct RemoteMcpConnector {
    inner: crate::mcp::McpConnector,
}

impl RemoteMcpConnector {
    pub fn configured() -> Vec<(String, String)> {
        std::env::var("WHELK_MCP_SERVERS")
            .unwrap_or_default()
            .split(',')
            .filter_map(|entry| {
                let (id, endpoint) = entry.trim().split_once('=')?;
                let (id, endpoint) = (id.trim(), endpoint.trim());
                (!id.is_empty() && !endpoint.is_empty())
                    .then(|| (id.to_string(), endpoint.to_string()))
            })
            .collect()
    }

    pub async fn connect(id: impl Into<String>, endpoint: &str) -> Result<Self, ConnectorError> {
        Self::connect_with_bearer(id, endpoint, None).await
    }

    pub async fn connect_with_bearer(
        id: impl Into<String>,
        endpoint: &str,
        bearer: Option<&str>,
    ) -> Result<Self, ConnectorError> {
        Self::connect_waiting(id, endpoint, bearer, DEFAULT_HEAD_TIMEOUT).await
    }

    pub async fn connect_waiting(
        id: impl Into<String>,
        endpoint: &str,
        bearer: Option<&str>,
        head_timeout: std::time::Duration,
    ) -> Result<Self, ConnectorError> {
        let uri: hyper::Uri = endpoint
            .parse()
            .map_err(|_| ConnectorError::Failed(format!("`{endpoint}` is not a URL")))?;
        let host = uri
            .host()
            .ok_or_else(|| ConnectorError::Failed(format!("`{endpoint}` names no host")))?
            .to_lowercase();

        let client = DeclaredHostClient::new(host.clone()).with_head_timeout(head_timeout);
        let transport = rmcp::transport::StreamableHttpClientTransport::with_client(client, {
            let mut config =
                    rmcp::transport::streamable_http_client::StreamableHttpClientTransportConfig::default();
            config.uri = endpoint.into();
            config.auth_header = bearer.map(|token| format!("Bearer {token}"));
            config
        });
        let service = ()
            .serve(transport)
            .await
            .map_err(|e| ConnectorError::Failed(format!("MCP handshake failed: {e}")))?;
        let _ = &host;
        Ok(Self {
            inner: crate::mcp::McpConnector::over(id, true, service).await?,
        })
    }
}

impl Connector for RemoteMcpConnector {
    fn egress(&self) -> crate::egress_guard::HostPolicy {
        crate::egress_guard::HostPolicy::Configured
    }

    fn id(&self) -> &str {
        self.inner.id()
    }

    fn badged(&self) -> bool {
        true
    }

    fn tools(&self) -> Vec<ConnectorTool> {
        self.inner.tools()
    }

    fn call(&self, tool: &str, args: &serde_json::Value) -> Result<String, ConnectorError> {
        self.inner.call(tool, args)
    }

    fn healthy(&self) -> bool {
        self.inner.healthy()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn client() -> DeclaredHostClient {
        DeclaredHostClient::new("mcp.example.com")
    }

    #[test]
    fn the_declared_host_is_reachable() {
        let (host, port, secure, path) = client()
            .target("https://mcp.example.com/mcp?session=1")
            .unwrap();
        assert_eq!(host, "mcp.example.com");
        assert_eq!(port, 443);
        assert!(secure);
        assert_eq!(path, "/mcp?session=1");
    }

    #[test]
    fn another_host_is_refused_however_it_arrives() {
        let refused = client().target("https://elsewhere.example.net/mcp");
        assert!(
            matches!(refused, Err(RemoteError::Undeclared { .. })),
            "{refused:?}"
        );
    }

    #[test]
    fn the_host_comparison_ignores_case() {
        assert!(client().target("https://MCP.Example.COM/mcp").is_ok());
    }

    #[test]
    fn another_scheme_is_refused() {
        for uri in ["file:///etc/passwd", "ws://mcp.example.com/mcp"] {
            assert!(
                matches!(client().target(uri), Err(RemoteError::Endpoint(_))),
                "{uri}"
            );
        }
    }

    #[test]
    fn configured_servers_skip_what_they_cannot_read() {
        unsafe {
            std::env::set_var(
                "WHELK_MCP_SERVERS",
                " acme=https://mcp.acme.example , broken , =https://nameless , empty= ",
            );
        }
        assert_eq!(
            RemoteMcpConnector::configured(),
            vec![("acme".to_string(), "https://mcp.acme.example".to_string())]
        );
        unsafe { std::env::set_var("WHELK_MCP_SERVERS", "") };
        assert!(RemoteMcpConnector::configured().is_empty());
        unsafe { std::env::remove_var("WHELK_MCP_SERVERS") };
    }

    #[test]
    fn a_default_port_follows_the_scheme() {
        assert_eq!(
            client().target("https://mcp.example.com/mcp").unwrap().1,
            443
        );
        assert_eq!(client().target("http://mcp.example.com/mcp").unwrap().1, 80);
        assert_eq!(
            client()
                .target("https://mcp.example.com:8443/mcp")
                .unwrap()
                .1,
            8443
        );
    }

    fn run<F: std::future::Future>(future: F) -> F::Output {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(future)
    }

    #[test]
    fn a_metadata_endpoint_is_refused_before_any_connection() {
        let refused = run(DeclaredHostClient::new("169.254.169.254").send(
            "http://169.254.169.254/mcp",
            hyper::Method::GET,
            None,
            Vec::new(),
        ));
        assert!(
            matches!(refused, Err(RemoteError::Transport(ref m)) if m.contains("cloud-metadata")),
            "{:?}",
            refused.err()
        );
    }

    #[test]
    fn a_slow_head_waits_for_the_head_timeout_and_no_longer() {
        let answered = |head_timeout: std::time::Duration| {
            run(async move {
                let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
                let port = listener.local_addr().unwrap().port();
                tokio::spawn(async move {
                    use tokio::io::{AsyncReadExt, AsyncWriteExt};
                    let (mut socket, _) = listener.accept().await.unwrap();
                    let mut buf = [0u8; 1024];
                    let _ = socket.read(&mut buf).await;
                    tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
                    let _ = socket
                        .write_all(b"HTTP/1.1 204 No Content\r\ncontent-length: 0\r\n\r\n")
                        .await;
                });
                DeclaredHostClient::new("localhost")
                    .with_head_timeout(head_timeout)
                    .send(
                        &format!("http://localhost:{port}/mcp"),
                        hyper::Method::GET,
                        None,
                        Vec::new(),
                    )
                    .await
                    .map(|response| response.status())
            })
        };
        let refused = answered(std::time::Duration::from_secs(1));
        assert!(
            matches!(refused, Err(RemoteError::Transport(ref m)) if m.contains("no response head in 1 s")),
            "{:?}",
            refused.err()
        );
        assert_eq!(
            answered(std::time::Duration::from_secs(5)).unwrap(),
            hyper::StatusCode::NO_CONTENT
        );
    }

    #[test]
    fn a_localhost_endpoint_reaches_an_ipv4_only_server() {
        let status = run(async {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let port = listener.local_addr().unwrap().port();
            tokio::spawn(async move {
                use tokio::io::{AsyncReadExt, AsyncWriteExt};
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut buf = [0u8; 1024];
                let _ = socket.read(&mut buf).await;
                socket
                    .write_all(b"HTTP/1.1 204 No Content\r\ncontent-length: 0\r\n\r\n")
                    .await
                    .unwrap();
            });
            DeclaredHostClient::new("localhost")
                .send(
                    &format!("http://localhost:{port}/mcp"),
                    hyper::Method::GET,
                    None,
                    Vec::new(),
                )
                .await
                .map(|response| response.status())
        });
        assert_eq!(status.unwrap(), hyper::StatusCode::NO_CONTENT);
    }

    #[test]
    fn a_bearer_reaches_the_server_as_an_authorization_header() {
        let request = run(async {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let port = listener.local_addr().unwrap().port();
            let (tx, rx) = tokio::sync::oneshot::channel();
            tokio::spawn(async move {
                use tokio::io::{AsyncReadExt, AsyncWriteExt};
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut buf = [0u8; 2048];
                let read = socket.read(&mut buf).await.unwrap_or(0);
                let _ = tx.send(String::from_utf8_lossy(&buf[..read]).to_string());
                let _ = socket
                    .write_all(b"HTTP/1.1 204 No Content\r\ncontent-length: 0\r\n\r\n")
                    .await;
            });
            let headers = DeclaredHostClient::common(
                None,
                Some("Bearer secret-tok".to_string()),
                std::collections::HashMap::new(),
            );
            let _ = DeclaredHostClient::new("localhost")
                .send(
                    &format!("http://localhost:{port}/mcp"),
                    hyper::Method::GET,
                    None,
                    headers,
                )
                .await;
            rx.await.unwrap_or_default()
        });
        let lower = request.to_ascii_lowercase();
        assert!(
            lower.contains("authorization: bearer secret-tok"),
            "the operator secret reaches the server as a bearer, not the model: {request}"
        );
    }
}
