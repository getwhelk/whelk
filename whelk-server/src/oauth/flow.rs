use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::process::Stdio;
use std::time::{SystemTime, UNIX_EPOCH};

use super::percent_encode;
use super::provider::ProviderConfig;
use super::store::StoredToken;

pub fn authorize_url(
    config: &ProviderConfig,
    redirect_uri: &str,
    code_challenge: &str,
    state: &str,
) -> String {
    let scope = config.scopes.join(&config.scope_delimiter);
    let params = [
        ("response_type", "code"),
        ("client_id", config.client_id.as_str()),
        ("redirect_uri", redirect_uri),
        ("scope", scope.as_str()),
        ("state", state),
        ("code_challenge", code_challenge),
        ("code_challenge_method", "S256"),
    ];
    let mut pairs: Vec<(String, String)> = params
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    for (k, v) in &config.extra_authorize_params {
        pairs.push((k.clone(), v.clone()));
    }
    let query = pairs
        .iter()
        .map(|(k, v)| format!("{k}={}", percent_encode(v)))
        .collect::<Vec<_>>()
        .join("&");
    format!("{}?{query}", config.authorize_url)
}

pub fn wait_for_callback(
    listener: &TcpListener,
    expected_state: &str,
    timeout: std::time::Duration,
) -> Result<String, FlowError> {
    listener.set_nonblocking(true).ok();
    let deadline = std::time::Instant::now() + timeout;
    let timed_out = || FlowError("timed out waiting for the authorization callback".into());

    loop {
        let mut stream = match listener.accept() {
            Ok((stream, _)) => stream,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                if std::time::Instant::now() >= deadline {
                    return Err(timed_out());
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
                continue;
            }
            Err(e) => return Err(FlowError(format!("callback accept: {e}"))),
        };

        let remaining = deadline.saturating_duration_since(std::time::Instant::now());
        if remaining.is_zero() {
            return Err(timed_out());
        }
        stream.set_nonblocking(false).ok();
        stream
            .set_read_timeout(Some(remaining.min(std::time::Duration::from_secs(2))))
            .ok();

        let request_line = {
            let mut reader = BufReader::new(&stream);
            let mut line = String::new();
            match reader.read_line(&mut line) {
                Ok(0) | Err(_) => continue,
                Ok(_) => line,
            }
        };

        let query = request_line
            .split_whitespace()
            .nth(1)
            .and_then(|target| target.split_once('?').map(|(_, q)| q.to_string()))
            .unwrap_or_default();
        let mut code = None;
        let mut state = None;
        let mut error = None;
        for (k, v) in parse_query(&query) {
            match k.as_str() {
                "code" => code = Some(v),
                "state" => state = Some(v),
                "error" => error = Some(v),
                _ => {}
            }
        }

        if code.is_none() && state.is_none() && error.is_none() {
            let _ = stream.write_all(
                b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            );
            continue;
        }

        let result = if let Some(err) = error {
            Err(FlowError(format!("authorization denied: {err}")))
        } else if state.as_deref() != Some(expected_state) {
            Err(FlowError("the state in the callback does not match the request, so the flow stopped. Start the connection again.".into()))
        } else {
            code.ok_or_else(|| FlowError("no authorization code in callback".into()))
        };

        let page = match &result {
            Ok(_) => "Whelk received your authorization. You can close this window.",
            Err(_) => "Whelk: authorization failed. You can close this window.",
        };
        let _ = write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{page}",
            page.len()
        );
        return result;
    }
}

pub fn exchange_code(
    config: &ProviderConfig,
    redirect_uri: &str,
    code: &str,
    code_verifier: &str,
) -> Result<StoredToken, FlowError> {
    let mut body = format!(
        "grant_type=authorization_code&code={}&redirect_uri={}&client_id={}&code_verifier={}",
        percent_encode(code),
        percent_encode(redirect_uri),
        percent_encode(&config.client_id),
        percent_encode(code_verifier),
    );
    if let Some(secret) = &config.client_secret {
        body.push_str(&format!("&client_secret={}", percent_encode(secret)));
    }

    let out = post_to_token_endpoint(&config.token_url, &body)?;
    parse_token_response(&out)
}

pub fn refresh(config: &ProviderConfig, refresh_token: &str) -> Result<StoredToken, FlowError> {
    let mut body = format!(
        "grant_type=refresh_token&refresh_token={}&client_id={}",
        percent_encode(refresh_token),
        percent_encode(&config.client_id),
    );
    if let Some(secret) = &config.client_secret {
        body.push_str(&format!("&client_secret={}", percent_encode(secret)));
    }
    let out = post_to_token_endpoint(&config.token_url, &body)?;
    let mut token = parse_token_response(&out)?;
    if token.refresh_token.is_none() {
        token.refresh_token = Some(refresh_token.to_string());
    }
    Ok(token)
}

fn post_to_token_endpoint(token_url: &str, body: &str) -> Result<String, FlowError> {
    let mut child = whelk_connectors::child_env::command("curl")
        .args([
            "-s",
            "-X",
            "POST",
            token_url,
            "-H",
            "Accept: application/json",
            "-H",
            "Content-Type: application/x-www-form-urlencoded",
            "--data",
            "@-",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| FlowError(format!("couldn't run curl for the token exchange: {e}")))?;
    child
        .stdin
        .take()
        .ok_or_else(|| FlowError("curl stdin".into()))?
        .write_all(body.as_bytes())
        .map_err(|e| FlowError(format!("write curl stdin: {e}")))?;
    let mut out = String::new();
    child
        .stdout
        .take()
        .ok_or_else(|| FlowError("curl stdout".into()))?
        .read_to_string(&mut out)
        .map_err(|e| FlowError(format!("read curl stdout: {e}")))?;
    let status = child.wait().map_err(|e| FlowError(format!("curl: {e}")))?;
    if !status.success() {
        return Err(FlowError(format!(
            "token endpoint request failed ({status})"
        )));
    }
    Ok(out)
}

fn parse_token_response(json: &str) -> Result<StoredToken, FlowError> {
    let value: serde_json::Value = serde_json::from_str(json)
        .map_err(|e| FlowError(format!("token response not JSON: {e}")))?;
    let access_token = match value.get("access_token").and_then(|v| v.as_str()) {
        Some(t) => t.to_string(),
        None => {
            let err = value
                .get("error_description")
                .or_else(|| value.get("error"))
                .and_then(|v| v.as_str())
                .unwrap_or("no access_token in token response");
            return Err(FlowError(err.to_string()));
        }
    };
    let refresh_token = value
        .get("refresh_token")
        .and_then(|v| v.as_str())
        .map(str::to_string);
    let expires_at = value
        .get("expires_in")
        .and_then(|v| v.as_i64())
        .map(|secs| now_unix() + secs);
    Ok(StoredToken {
        access_token,
        refresh_token,
        expires_at,
    })
}

fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn parse_query(query: &str) -> Vec<(String, String)> {
    query
        .split('&')
        .filter(|p| !p.is_empty())
        .map(|pair| {
            let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
            (percent_decode(k), percent_decode(v))
        })
        .collect()
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' if i + 2 < bytes.len() => {
                let hi = (bytes[i + 1] as char).to_digit(16);
                let lo = (bytes[i + 2] as char).to_digit(16);
                if let (Some(hi), Some(lo)) = (hi, lo) {
                    out.push((hi * 16 + lo) as u8);
                    i += 3;
                    continue;
                }
                out.push(b'%');
                i += 1;
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[derive(Debug)]
pub struct FlowError(pub String);

impl std::fmt::Display for FlowError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "oauth: {}", self.0)
    }
}

impl std::error::Error for FlowError {}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpStream;

    fn cfg() -> ProviderConfig {
        ProviderConfig {
            connector_id: "notion".into(),
            authorize_url: "https://example.com/auth".into(),
            token_url: "http://127.0.0.1:0/token".into(),
            client_id: "cid".into(),
            client_secret: Some("sec".into()),
            scopes: vec!["read_content".into(), "read metadata".into()],
            scope_delimiter: " ".into(),
            revocation: None,
            extra_authorize_params: vec![],
        }
    }

    #[test]
    fn a_comma_delimiter_provider_joins_its_scopes_with_commas() {
        let slack = crate::oauth::provider::ProviderConfig::from_parts(
            "slack",
            Some("cid".into()),
            Some("sec".into()),
        )
        .expect("slack is a known provider");
        assert_eq!(slack.scope_delimiter, ",");
        let url = authorize_url(&slack, "http://127.0.0.1:5555/callback", "CHAL", "STATE");
        assert!(
            url.contains("scope=channels%3Aread%2Cgroups%3Aread%2Cchannels%3Ahistory"),
            "{url}"
        );
        assert!(
            !url.contains("channels%3Aread%20groups"),
            "a space must not join Slack scopes: {url}"
        );
    }

    fn google_cfg(token_url: &str) -> ProviderConfig {
        ProviderConfig {
            connector_id: "google_workspace".into(),
            authorize_url: "https://accounts.google.com/o/oauth2/v2/auth".into(),
            token_url: token_url.into(),
            client_id: "cid".into(),
            client_secret: Some("sec".into()),
            scopes: vec!["https://www.googleapis.com/auth/gmail.readonly".into()],
            scope_delimiter: " ".into(),
            revocation: None,
            extra_authorize_params: vec![
                ("access_type".into(), "offline".into()),
                ("prompt".into(), "consent".into()),
            ],
        }
    }

    #[test]
    fn google_authorize_url_asks_for_offline_access_and_a_consent_prompt() {
        let url = authorize_url(
            &google_cfg("x"),
            "http://127.0.0.1:5555/callback",
            "CHAL",
            "STATE",
        );
        assert!(url.contains("access_type=offline"), "{url}");
        assert!(url.contains("prompt=consent"), "{url}");
    }

    #[test]
    fn refresh_sends_the_grant_type_and_carries_a_missing_refresh_token_forward() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(std::time::Duration::from_millis(800)))
                .ok();
            let mut buf = Vec::new();
            let mut tmp = [0u8; 1024];
            loop {
                match stream.read(&mut tmp) {
                    Ok(0) => break,
                    Ok(n) => buf.extend_from_slice(&tmp[..n]),
                    Err(_) => break,
                }
            }
            let resp = r#"{"access_token":"new-at","expires_in":3600}"#;
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{resp}",
                resp.len()
            );
            String::from_utf8_lossy(&buf).to_string()
        });

        let token = refresh(&google_cfg(&format!("http://{addr}/token")), "old-rt").unwrap();
        let request = server.join().unwrap();
        assert!(request.contains("grant_type=refresh_token"), "{request}");
        assert!(request.contains("refresh_token=old-rt"), "{request}");
        assert_eq!(token.access_token, "new-at");
        assert_eq!(
            token.refresh_token.as_deref(),
            Some("old-rt"),
            "a response with no refresh_token must carry the old one forward"
        );
    }

    #[test]
    fn authorize_url_carries_pkce_state_and_encoded_params() {
        let url = authorize_url(&cfg(), "http://127.0.0.1:5555/callback", "CHAL", "STATE");
        assert!(url.starts_with("https://example.com/auth?"));
        assert!(url.contains("response_type=code"));
        assert!(url.contains("code_challenge=CHAL"));
        assert!(url.contains("code_challenge_method=S256"));
        assert!(url.contains("state=STATE"));
        assert!(
            url.contains("redirect_uri=http%3A%2F%2F127.0.0.1%3A5555%2Fcallback"),
            "{url}"
        );
        assert!(
            url.contains("scope=read_content%20read%20metadata"),
            "{url}"
        );
    }

    #[test]
    fn token_response_parses_tokens_and_stamps_expiry() {
        let token =
            parse_token_response(r#"{"access_token":"at","refresh_token":"rt","expires_in":3600}"#)
                .unwrap();
        assert_eq!(token.access_token, "at");
        assert_eq!(token.refresh_token.as_deref(), Some("rt"));
        assert!(token.expires_at.unwrap() > now_unix());
    }

    #[test]
    fn token_response_surfaces_provider_error() {
        let err =
            parse_token_response(r#"{"error":"invalid_grant","error_description":"bad code"}"#)
                .unwrap_err();
        assert!(err.0.contains("bad code"), "{err}");
    }

    #[test]
    fn callback_returns_code_when_state_matches() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = std::thread::spawn(move || {
            wait_for_callback(&listener, "xyz", std::time::Duration::from_secs(5))
        });
        let mut s = TcpStream::connect(addr).unwrap();
        s.write_all(b"GET /callback?code=abc123&state=xyz HTTP/1.1\r\nHost: x\r\n\r\n")
            .unwrap();
        assert_eq!(handle.join().unwrap().unwrap(), "abc123");
    }

    #[test]
    fn callback_rejects_a_state_mismatch() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = std::thread::spawn(move || {
            wait_for_callback(&listener, "expected", std::time::Duration::from_secs(5))
        });
        let mut s = TcpStream::connect(addr).unwrap();
        s.write_all(b"GET /callback?code=abc&state=forged HTTP/1.1\r\n\r\n")
            .unwrap();
        assert!(handle.join().unwrap().is_err());
    }

    #[test]
    fn callback_skips_a_stray_connection_and_takes_the_real_one() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = std::thread::spawn(move || {
            wait_for_callback(&listener, "xyz", std::time::Duration::from_secs(5))
        });

        let mut stray = TcpStream::connect(addr).unwrap();
        stray
            .write_all(b"GET /favicon.ico HTTP/1.1\r\nHost: x\r\n\r\n")
            .unwrap();
        let mut sink = Vec::new();
        let _ = stray.read_to_end(&mut sink);
        assert!(String::from_utf8_lossy(&sink).contains("404"));

        let mut real = TcpStream::connect(addr).unwrap();
        real.write_all(b"GET /callback?code=real123&state=xyz HTTP/1.1\r\nHost: x\r\n\r\n")
            .unwrap();
        assert_eq!(handle.join().unwrap().unwrap(), "real123");
    }
}
