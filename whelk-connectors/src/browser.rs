use std::process::Command;
use std::time::Duration;

use crate::egress_guard;
use crate::egress_proxy;
use crate::{Connector, ConnectorError, ConnectorTool};

const MAX_TEXT_CHARS: usize = 40_000;
const MAX_DOM_BYTES: u64 = 8 * 1024 * 1024;
const MAX_STDERR_BYTES: u64 = 256 * 1024;
const RENDER_TIMEOUT: Duration = Duration::from_secs(30);
const VIRTUAL_TIME_MS: u32 = 8_000;

const KNOWN_BINARIES: &[&str] = &[
    "chromium",
    "chromium-browser",
    "google-chrome",
    "google-chrome-stable",
    "chrome",
    "brave-browser",
];

pub struct BrowserConnector {
    binary: Option<String>,
}

impl BrowserConnector {
    pub fn new() -> Self {
        BrowserConnector { binary: None }
    }

    #[cfg(test)]
    fn with_binary(binary: impl Into<String>) -> Self {
        BrowserConnector {
            binary: Some(binary.into()),
        }
    }

    fn resolve_binary(&self) -> Result<String, ConnectorError> {
        if let Some(b) = &self.binary {
            return Ok(b.clone());
        }
        if let Ok(b) = std::env::var("WHELK_BROWSER_BIN") {
            if !b.trim().is_empty() {
                return Ok(b);
            }
        }
        for name in KNOWN_BINARIES {
            if binary_on_path(name) {
                return Ok((*name).to_string());
            }
        }
        Err(ConnectorError::Failed(
            "no headless browser found on the hub. Install Chromium or Chrome, or set \
             WHELK_BROWSER_BIN to its path."
                .into(),
        ))
    }

    fn browse(&self, args: &serde_json::Value) -> Result<String, ConnectorError> {
        let url = args
            .get("url")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        if url.is_empty() {
            return Err(ConnectorError::Failed("`url` is required.".into()));
        }
        egress_guard::parse_http_url(&url).map_err(ConnectorError::Failed)?;

        let binary = self.resolve_binary()?;

        let proxy = egress_proxy::start(egress_proxy::declared_policy(self.egress()))
            .map_err(|e| ConnectorError::Failed(format!("couldn't start egress proxy: {e}")))?;
        let proxy_arg = format!("--proxy-server=http://{}", proxy.addr());

        let output = run_with_timeout(
            crate::child_env::command(&binary).args([
                "--headless=new",
                "--disable-gpu",
                "--no-first-run",
                "--no-default-browser-check",
                "--disable-background-networking",
                "--disable-component-update",
                "--disable-sync",
                "--disable-domain-reliability",
                "--no-pings",
                &proxy_arg,
                "--proxy-bypass-list=<-loopback>",
                "--disable-quic",
                "--force-webrtc-ip-handling-policy=disable_non_proxied_udp",
                &format!("--virtual-time-budget={VIRTUAL_TIME_MS}"),
                "--dump-dom",
                &url,
            ]),
            RENDER_TIMEOUT,
        )?;
        drop(proxy);

        if !output.success && output.stdout.is_empty() {
            let err = String::from_utf8_lossy(&output.stderr);
            let tail = err.lines().last().unwrap_or("").trim();
            return Err(ConnectorError::Failed(format!(
                "the headless browser failed to render `{url}`{}",
                if tail.is_empty() {
                    String::new()
                } else {
                    format!(": {tail}")
                }
            )));
        }
        let html = String::from_utf8_lossy(&output.stdout);
        let text = html_to_text(&html);
        if text.trim().is_empty() {
            return Ok(format!("(rendered `{url}` but it had no readable text)"));
        }
        Ok(truncate(&text, MAX_TEXT_CHARS))
    }
}

impl Default for BrowserConnector {
    fn default() -> Self {
        Self::new()
    }
}

impl Connector for BrowserConnector {
    fn egress(&self) -> crate::egress_guard::HostPolicy {
        crate::egress_guard::HostPolicy::CallerNamed
    }

    fn id(&self) -> &str {
        "browser"
    }

    fn badged(&self) -> bool {
        true
    }

    fn tools(&self) -> Vec<ConnectorTool> {
        vec![ConnectorTool {
            name: "browse".to_string(),
            description: "Open a URL in a headless browser and return the page's rendered text \
                          (runs page JavaScript, so it reads client-rendered pages that a plain \
                          fetch can't). All egress is SSRF-filtered."
                .to_string(),
            parameters_schema: serde_json::json!({
                "type": "object",
                "properties": {
                    "url": { "type": "string", "description": "the http(s) URL to open" }
                },
                "required": ["url"]
            }),
            requires_permission: false,
            reaches_third_party: true,
            cost_micros: None,
        }]
    }

    fn call(&self, tool: &str, args: &serde_json::Value) -> Result<String, ConnectorError> {
        match tool {
            "browse" => self.browse(args),
            other => Err(ConnectorError::UnknownTool(other.to_string())),
        }
    }
}

fn binary_on_path(name: &str) -> bool {
    let Ok(path) = std::env::var("PATH") else {
        return false;
    };
    std::env::split_paths(&path).any(|dir| {
        let candidate = dir.join(name);
        candidate.is_file()
    })
}

fn run_with_timeout(cmd: &mut Command, timeout: Duration) -> Result<Rendered, ConnectorError> {
    use std::io::Read;
    use std::process::Stdio;
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    let mut child = cmd
        .spawn()
        .map_err(|e| ConnectorError::Failed(format!("couldn't launch the browser: {e}")))?;

    let mut out_pipe = child
        .stdout
        .take()
        .ok_or_else(|| ConnectorError::Failed("browser stdout".into()))?;
    let mut err_pipe = child
        .stderr
        .take()
        .ok_or_else(|| ConnectorError::Failed("browser stderr".into()))?;
    let out_reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = (&mut out_pipe).take(MAX_DOM_BYTES).read_to_end(&mut buf);
        let _ = std::io::copy(&mut out_pipe, &mut std::io::sink());
        buf
    });
    let err_reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = (&mut err_pipe).take(MAX_STDERR_BYTES).read_to_end(&mut buf);
        let _ = std::io::copy(&mut err_pipe, &mut std::io::sink());
        buf
    });

    let start = std::time::Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let stdout = out_reader.join().unwrap_or_default();
                let stderr = err_reader.join().unwrap_or_default();
                return Ok(Rendered {
                    success: status.success(),
                    stdout,
                    stderr,
                });
            }
            Ok(None) => {
                if start.elapsed() >= timeout {
                    kill_process_group(child.id());
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = out_reader.join();
                    let _ = err_reader.join();
                    return Err(ConnectorError::Failed(format!(
                        "the browser didn't finish rendering within {}s.",
                        timeout.as_secs()
                    )));
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(e) => {
                kill_process_group(child.id());
                let _ = child.kill();
                let _ = child.wait();
                let _ = out_reader.join();
                let _ = err_reader.join();
                return Err(ConnectorError::Failed(format!("browser poll: {e}")));
            }
        }
    }
}

#[cfg(unix)]
fn kill_process_group(pid: u32) {
    let _ = std::process::Command::new("kill")
        .arg("-KILL")
        .arg(format!("-{pid}"))
        .status();
}

#[cfg(not(unix))]
fn kill_process_group(_pid: u32) {}

struct Rendered {
    success: bool,
    stdout: Vec<u8>,
    stderr: Vec<u8>,
}

fn html_to_text(html: &str) -> String {
    let without_blocks = strip_blocks(html, "script");
    let without_blocks = strip_blocks(&without_blocks, "style");
    let mut text = String::with_capacity(without_blocks.len());
    let mut in_tag = false;
    for ch in without_blocks.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => text.push(ch),
            _ => {}
        }
    }
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn strip_blocks(html: &str, tag: &str) -> String {
    let lower = html.to_ascii_lowercase();
    let open = format!("<{tag}");
    let close = format!("</{tag}>");
    let mut out = String::with_capacity(html.len());
    let mut i = 0;
    while let Some(rel) = lower[i..].find(&open) {
        let start = i + rel;
        out.push_str(&html[i..start]);
        match lower[start..].find(&close) {
            Some(end_rel) => i = start + end_rel + close.len(),
            None => {
                i = html.len();
                break;
            }
        }
    }
    out.push_str(&html[i..]);
    out
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let cut: String = s.chars().take(max).collect();
    format!("{cut}…")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_non_http_url() {
        let c = BrowserConnector::new();
        assert!(c
            .call(
                "browse",
                &serde_json::json!({ "url": "file:///etc/passwd" })
            )
            .is_err());
        assert!(c.call("browse", &serde_json::json!({ "url": "" })).is_err());
    }

    #[test]
    fn missing_binary_is_actionable() {
        let c = BrowserConnector::with_binary("/nonexistent/whelk-no-browser");
        let err = c.call(
            "browse",
            &serde_json::json!({ "url": "https://example.com" }),
        );
        assert!(err.is_err());
    }

    #[cfg(unix)]
    #[test]
    fn launches_browser_through_the_egress_proxy() {
        let out = crate::stub_process::with_stub(
            "br-stub",
            "echo \"$@\" 1>&2\nprintf '<html><body><p>Hello</p><script>x()</script></body></html>'\n",
            |stub| {
                BrowserConnector::with_binary(stub.to_str().unwrap()).call(
                    "browse",
                    &serde_json::json!({ "url": "https://example.com/page" }),
                )
            },
        )
        .unwrap();
        assert_eq!(out.trim(), "Hello");
    }

    #[test]
    fn html_to_text_strips_scripts_and_tags() {
        let html = "<html><head><style>a{}</style></head><body><h1>Title</h1>\
                    <p>Body text</p><script>evil()</script></body></html>";
        let text = html_to_text(html);
        assert!(text.contains("Title"));
        assert!(text.contains("Body text"));
        assert!(!text.contains("evil"));
        assert!(!text.contains("a{}"));
    }

    #[test]
    fn unknown_tool_is_rejected() {
        assert!(matches!(
            BrowserConnector::new().call("screenshot", &serde_json::json!({})),
            Err(ConnectorError::UnknownTool(_))
        ));
    }
}
