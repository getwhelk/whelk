use std::process::{Child, Command, Stdio};
use std::time::Duration;

use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::{Method, Request, StatusCode};
use hyper_util::rt::TokioIo;
use serde_json::Value;
use tokio::net::TcpStream;

const OPERATOR: &str = "operator-token-for-the-update-test-0123456789";

struct Server {
    child: Child,
    port: u16,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

async fn start() -> Server {
    let home = std::env::temp_dir().join(format!("whelk-update-check-{}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let child = Command::new(env!("CARGO_BIN_EXE_whelk-server"))
        .env_clear()
        .env("HOME", &home)
        .env("PATH", &home)
        .env("WHELK_SERVER_TOKEN", OPERATOR)
        .env("WHELK_SERVER_PORT", port.to_string())
        .env("WHELK_ADMIN_ENABLED", "1")
        .env("WHELK_PRODUCTS_ROOT", home.join("products"))
        .env("WHELK_SERVER_CONTAINER_RUNTIME", home.join("no-runtime"))
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let server = Server { child, port };
    for _ in 0..200 {
        if TcpStream::connect(("127.0.0.1", port)).await.is_ok() {
            return server;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the server did not listen");
}

async fn get(port: u16, token: Option<&str>) -> (StatusCode, Value) {
    let stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    let (mut sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
        .await
        .unwrap();
    tokio::spawn(connection);
    let mut builder = Request::builder()
        .method(Method::GET)
        .uri("/admin/update")
        .header("host", format!("127.0.0.1:{port}"));
    if let Some(token) = token {
        builder = builder.header("authorization", format!("Bearer {token}"));
    }
    let response = sender
        .send_request(builder.body(Full::new(Bytes::new())).unwrap())
        .await
        .unwrap();
    let (parts, body) = response.into_parts();
    let bytes = body.collect().await.unwrap().to_bytes();
    (
        parts.status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

#[tokio::test]
async fn only_the_operator_reads_the_update_report_and_a_missing_cli_is_not_an_error() {
    let server = start().await;

    let (status, _) = get(server.port, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = get(server.port, Some("wrong-token")).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (status, first) = get(server.port, Some(OPERATOR)).await;
    assert_eq!(status, StatusCode::OK, "{first}");
    assert!(first["available"].is_boolean(), "{first}");
    assert_eq!(first["current"], env!("CARGO_PKG_VERSION"));
    assert!(first["auto_update"].is_boolean());

    let (status, second) = get(server.port, Some(OPERATOR)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(second, first);
}
