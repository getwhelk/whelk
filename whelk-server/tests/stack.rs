use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const TOKEN: &str = "a-stack-test-token-that-is-long-enough";

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/stack")
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("whelk-stack-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn server(home: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_whelk-server"));
    command
        .env_clear()
        .env("HOME", home)
        .env("PATH", "/usr/bin:/bin");
    command
}

#[test]
fn an_invalid_stack_file_stops_the_server_and_names_the_file_the_key_and_the_fix() {
    let home = scratch("refuse");
    let stack = home.join("stack");
    std::fs::create_dir_all(&stack).unwrap();
    std::fs::write(
        stack.join("models.json"),
        r#"{"version":1,"upstreams":[{"name":"lmstudio","url":"http://127.0.0.1:1234/v1","exposure":"nearby"}]}"#,
    )
    .unwrap();
    let output = server(&home)
        .env("WHELK_SERVER_STACK_DIR", &stack)
        .env("WHELK_SERVER_PORT", "1")
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert!(
        stderr.contains("refusing to start: the agent stack in"),
        "{stderr}"
    );
    assert!(
        stderr.contains("models.json: upstreams[0].exposure: \"nearby\" is not an exposure. Write local or cloud"),
        "{stderr}"
    );
    assert!(
        !stderr.contains("insecure bearer token"),
        "the stack refusal comes before the server reads its token: {stderr}"
    );
}

#[test]
fn stack_check_prints_the_effective_stack_and_refuses_a_bad_one() {
    let home = scratch("check");
    let output = server(&home)
        .args(["stack", "check"])
        .arg(fixture())
        .env("WHELK_EMBED_URL", "http://127.0.0.1:11434/v1")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["rungs"]["default"], "writes");
    let items = report["items"].as_array().unwrap();
    let source = |key: &str| {
        items
            .iter()
            .find(|item| item["key"] == key)
            .map(|item| item["source"].as_str().unwrap().to_string())
    };
    assert_eq!(source("upstreams").as_deref(), Some("stack"));
    assert_eq!(source("embed.url").as_deref(), Some("environment"));
    assert_eq!(source("hooks").as_deref(), Some("default"));

    let bad = scratch("check-bad");
    std::fs::write(
        bad.join("rungs.json"),
        r#"{"version":1,"default":"ask_me"}"#,
    )
    .unwrap();
    let output = server(&home)
        .args(["stack", "check"])
        .arg(&bad)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert!(
        stderr.contains("rungs.json: default: \"ask_me\" is not a rung."),
        "{stderr}"
    );
}

#[test]
fn stack_export_writes_the_environment_as_stack_files_and_keeps_the_secrets_out() {
    let home = scratch("export");
    let out = home.join("stack");
    let output = server(&home)
        .args(["stack", "export"])
        .arg(&out)
        .env("WHELK_UPSTREAMS", "lmstudio")
        .env("WHELK_UPSTREAM_LMSTUDIO_URL", "http://127.0.0.1:1234/v1")
        .env("WHELK_UPSTREAM_LMSTUDIO_KEY", "sk-never-in-a-file")
        .env("WHELK_ACP_DSH_COMMAND", "dsh acp")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(stdout.contains("models.json"), "{stdout}");
    assert!(
        stdout.contains("WHELK_UPSTREAMS, WHELK_UPSTREAM_LMSTUDIO_URL, WHELK_ACP_DSH_COMMAND"),
        "{stdout}"
    );
    let models = std::fs::read_to_string(out.join("models.json")).unwrap();
    assert!(
        models.contains("\"url\": \"http://127.0.0.1:1234/v1\""),
        "{models}"
    );
    assert!(!models.contains("sk-never"), "{models}");
    assert!(out.join("harnesses.json").exists());
}

fn get(port: u16, path: &str) -> Option<serde_json::Value> {
    let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).ok()?;
    write!(
        stream,
        "GET {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer {TOKEN}\r\nConnection: close\r\n\r\n"
    )
    .ok()?;
    let mut answer = String::new();
    stream.read_to_string(&mut answer).ok()?;
    let (head, body) = answer.split_once("\r\n\r\n")?;
    if !head.starts_with("HTTP/1.1 200") {
        return None;
    }
    serde_json::from_str(body).ok()
}

struct Running(std::process::Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn a_running_server_reports_its_stack_on_the_route_and_runs_on_it() {
    let home = scratch("route");
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let _running = Running(
        server(&home)
            .env("WHELK_SERVER_STACK_DIR", fixture())
            .env("WHELK_SERVER_TOKEN", TOKEN)
            .env("WHELK_SERVER_PORT", port.to_string())
            .env("WHELK_GATEWAY_ENABLED", "off")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let deadline = Instant::now() + Duration::from_secs(30);
    let stack = loop {
        if let Some(stack) = get(port, "/stack") {
            break stack;
        }
        assert!(
            Instant::now() < deadline,
            "the server did not answer /stack"
        );
        std::thread::sleep(Duration::from_millis(100));
    };
    assert_eq!(stack["dir_named_by"], "WHELK_SERVER_STACK_DIR");
    assert_eq!(stack["rungs"]["default"], "writes");
    assert!(stack["shadowed"][0]
        .as_str()
        .unwrap()
        .starts_with("WHELK_GATEWAY_ENABLED is set in the environment"));

    let config = get(port, "/config").expect("the server answers /config");
    assert_eq!(
        config["gateway"]["enabled"], true,
        "connectors.json turns the gateway on over the environment: {config}"
    );
    assert_eq!(
        config["gateway"]["connectors"],
        serde_json::json!(["notion"])
    );
}
