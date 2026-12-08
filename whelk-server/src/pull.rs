use std::time::Duration;

use bytes::Bytes;
use http_body_util::{BodyExt, Full, Limited};
use hyper::body::Incoming;
use hyper::{Method, Request, Response, StatusCode, Uri};
use hyper_util::rt::TokioIo;
use tokio::net::TcpStream;
use tokio_rustls::rustls;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const HEAD_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_BODY_BYTES: usize = 64 * 1024;

pub async fn fetch_license(account_url: &str, pull_token: &str) -> Option<String> {
    let url = format!("{}/license", account_url.trim_end_matches('/'));
    let response = match get(&url, pull_token).await {
        Ok(response) => response,
        Err(why) => {
            crate::log_warn!("a license pull did not reach the account server: {why}");
            return None;
        }
    };
    if response.status() != StatusCode::OK {
        crate::log_warn!(
            "the account server answered {} to a license pull",
            response.status().as_u16()
        );
        return None;
    }
    let bytes = Limited::new(response.into_body(), MAX_BODY_BYTES)
        .collect()
        .await
        .ok()?
        .to_bytes();
    let parsed: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    parsed
        .get("license")
        .and_then(|v| v.as_str())
        .map(str::to_string)
}

async fn get(url: &str, bearer: &str) -> Result<Response<Incoming>, String> {
    let uri: Uri = url.parse().map_err(|e| format!("unusable address: {e}"))?;
    let host = uri
        .host()
        .ok_or_else(|| "no host in the address".to_string())?
        .to_string();
    let tls = uri.scheme_str() == Some("https");
    let port = uri.port_u16().unwrap_or(if tls { 443 } else { 80 });
    let authority = uri
        .authority()
        .map(|a| a.as_str().to_string())
        .ok_or_else(|| "no host in the address".to_string())?;
    let path_and_query = uri
        .path_and_query()
        .map(|p| p.as_str().to_string())
        .unwrap_or_else(|| "/".to_string());

    let request = Request::builder()
        .method(Method::GET)
        .uri(path_and_query)
        .header("host", authority)
        .header("authorization", format!("Bearer {bearer}"))
        .header("accept", "application/json")
        .body(Full::new(Bytes::new()))
        .map_err(|e| e.to_string())?;

    let tcp = tokio::time::timeout(CONNECT_TIMEOUT, TcpStream::connect((host.as_str(), port)))
        .await
        .map_err(|_| "timed out connecting".to_string())?
        .map_err(|e| e.to_string())?;

    if !tls {
        return send_over(TokioIo::new(tcp), request).await;
    }

    let server_name = rustls::pki_types::ServerName::try_from(host.clone())
        .map_err(|_| format!("{host:?} is not a valid DNS name for TLS"))?
        .to_owned();
    let connector = tokio_rustls::TlsConnector::from(crate::proxy::tls_config());
    let stream = tokio::time::timeout(CONNECT_TIMEOUT, connector.connect(server_name, tcp))
        .await
        .map_err(|_| "timed out in the TLS handshake".to_string())?
        .map_err(|e| format!("TLS handshake failed: {e}"))?;
    send_over(TokioIo::new(stream), request).await
}

async fn send_over<I>(io: I, request: Request<Full<Bytes>>) -> Result<Response<Incoming>, String>
where
    I: hyper::rt::Read + hyper::rt::Write + Unpin + Send + 'static,
{
    let (mut sender, conn) = hyper::client::conn::http1::handshake(io)
        .await
        .map_err(|e| e.to_string())?;
    tokio::spawn(async move {
        let _ = conn.await;
    });
    tokio::time::timeout(HEAD_TIMEOUT, sender.send_request(request))
        .await
        .map_err(|_| format!("no response head within {}s", HEAD_TIMEOUT.as_secs()))?
        .map_err(|e| e.to_string())
}
