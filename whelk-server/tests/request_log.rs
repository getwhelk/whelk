use std::io::{Read, Write};
use std::net::TcpStream;
use std::process::{Command, Stdio};
use std::time::Duration;

const TOKEN: &str = "an-operator-token-for-the-log-test";

fn get(port: u16, path: &str, token: &str) -> String {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    write!(
        stream,
        "GET {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer {token}\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    let mut answer = String::new();
    let _ = stream.read_to_string(&mut answer);
    answer
}

fn server_log(format: &str) -> String {
    let home =
        std::env::temp_dir().join(format!("whelk-request-log-{format}-{}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let log = home.join("stderr.log");
    let mut child = Command::new(env!("CARGO_BIN_EXE_whelk-server"))
        .env_clear()
        .env("HOME", &home)
        .env("PATH", "/usr/bin:/bin")
        .env("WHELK_SERVER_TOKEN", TOKEN)
        .env("WHELK_SERVER_PORT", port.to_string())
        .env("WHELK_SERVER_LOG_FORMAT", format)
        .stdout(Stdio::null())
        .stderr(std::fs::File::create(&log).unwrap())
        .spawn()
        .unwrap();
    for _ in 0..200 {
        if TcpStream::connect(("127.0.0.1", port)).is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(get(port, "/app", TOKEN).starts_with("HTTP/1.1 200"));
    assert!(get(port, "/app", "not-the-token").starts_with("HTTP/1.1 401"));
    std::thread::sleep(Duration::from_millis(300));
    child.kill().unwrap();
    child.wait().unwrap();
    std::fs::read_to_string(log).unwrap()
}

#[test]
fn each_request_is_one_timed_line_with_its_caller_and_result() {
    let log = server_log("text");
    let ok = log
        .lines()
        .find(|line| line.contains("operator GET /app 200"))
        .unwrap_or_else(|| panic!("{log}"));
    assert!(
        whelk_core::server_log::parse_time(ok.split(' ').next().unwrap()).is_some(),
        "{ok}"
    );
    assert!(ok.contains(" info  operator GET /app 200 "), "{ok}");
    let refused = log
        .lines()
        .find(|line| line.contains("anonymous GET /app 401"))
        .unwrap_or_else(|| panic!("{log}"));
    assert!(refused.contains(" warn  "), "{refused}");
    assert!(
        refused.contains(": the bearer token this request carried"),
        "{refused}"
    );
    assert!(!log.contains(TOKEN), "{log}");
}

#[test]
fn the_json_format_writes_one_object_per_line() {
    let log = server_log("json");
    let request = log
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .find(|line| line["kind"] == "request" && line["status"] == 200)
        .unwrap_or_else(|| panic!("{log}"));
    assert_eq!(request["caller"], "operator");
    assert_eq!(request["route"], "/app");
    assert!(request["time"].as_str().unwrap().ends_with('Z'));
    assert!(request["duration_ms"].is_u64());
    assert!(!log.contains(TOKEN), "{log}");
}
