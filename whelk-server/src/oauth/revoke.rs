use std::io::{Read, Write};
use std::process::Stdio;

use crate::oauth::percent_encode;
use crate::oauth::provider::{ProviderConfig, RevocationStyle};
use crate::oauth::store::StoredToken;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Revoked,
    Unsupported,
    Failed(String),
}

impl Outcome {
    pub fn tag(&self) -> &'static str {
        match self {
            Outcome::Revoked => "revoked",
            Outcome::Unsupported => "unsupported",
            Outcome::Failed(_) => "failed",
        }
    }

    pub fn detail(&self) -> Option<&str> {
        match self {
            Outcome::Failed(message) => Some(message),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub url: String,
    pub method: &'static str,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

pub fn request_for(config: &ProviderConfig, token: &StoredToken) -> Option<Request> {
    let revocation = config.revocation.as_ref()?;
    let grant_token = token
        .refresh_token
        .as_deref()
        .unwrap_or(&token.access_token);

    Some(match revocation.style {
        RevocationStyle::Rfc7009 => {
            let mut body = format!(
                "token={}&token_type_hint={}&client_id={}",
                percent_encode(grant_token),
                if token.refresh_token.is_some() {
                    "refresh_token"
                } else {
                    "access_token"
                },
                percent_encode(&config.client_id),
            );
            if let Some(secret) = &config.client_secret {
                body.push_str(&format!("&client_secret={}", percent_encode(secret)));
            }
            Request {
                url: revocation.url.clone(),
                method: "POST",
                headers: vec![(
                    "Content-Type".into(),
                    "application/x-www-form-urlencoded".into(),
                )],
                body,
            }
        }
        RevocationStyle::JsonBasicAuth => Request {
            url: revocation.url.clone(),
            method: "POST",
            headers: vec![
                ("Content-Type".into(), "application/json".into()),
                ("Authorization".into(), basic_auth(config)),
            ],
            body: serde_json::json!({ "token": grant_token }).to_string(),
        },
    })
}

pub fn revoke(config: &ProviderConfig, token: &StoredToken) -> Outcome {
    match request_for(config, token) {
        None => Outcome::Unsupported,
        Some(request) => match send(&request) {
            Ok(()) => Outcome::Revoked,
            Err(message) => Outcome::Failed(message),
        },
    }
}

fn send(request: &Request) -> Result<(), String> {
    let mut child = whelk_connectors::child_env::command("curl")
        .args(["--config", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("couldn't run curl to revoke the token: {e}"))?;

    child
        .stdin
        .take()
        .ok_or_else(|| "curl stdin".to_string())?
        .write_all(curl_config(request).as_bytes())
        .map_err(|e| format!("write curl stdin: {e}"))?;

    let mut out = String::new();
    child
        .stdout
        .take()
        .ok_or_else(|| "curl stdout".to_string())?
        .read_to_string(&mut out)
        .map_err(|e| format!("read curl stdout: {e}"))?;
    let status = child.wait().map_err(|e| format!("curl: {e}"))?;
    if !status.success() {
        return Err(format!("the revocation request failed ({status})"));
    }

    let http_status: u16 = out
        .lines()
        .next_back()
        .and_then(|line| line.trim().parse().ok())
        .ok_or_else(|| "no HTTP status from the revocation request".to_string())?;
    if (200..300).contains(&http_status) {
        return Ok(());
    }
    let body = out
        .lines()
        .rev()
        .skip(1)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect::<Vec<_>>()
        .join("\n");
    let detail = body.trim();
    if detail.is_empty() {
        Err(format!(
            "the provider rejected the revocation (HTTP {http_status})"
        ))
    } else {
        Err(format!(
            "the provider rejected the revocation (HTTP {http_status}): {detail}"
        ))
    }
}

fn curl_config(request: &Request) -> String {
    let mut lines = vec![
        "silent".to_string(),
        format!("url = \"{}\"", curl_quote(&request.url)),
        format!("request = \"{}\"", request.method),
        "write-out = \"\\n%{http_code}\"".to_string(),
    ];
    for (name, value) in &request.headers {
        lines.push(format!(
            "header = \"{}: {}\"",
            curl_quote(name),
            curl_quote(value)
        ));
    }
    lines.push(format!("data = \"{}\"", curl_quote(&request.body)));
    lines.push(String::new());
    lines.join("\n")
}

pub(crate) fn curl_quote(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
}

fn basic_auth(config: &ProviderConfig) -> String {
    let raw = format!(
        "{}:{}",
        config.client_id,
        config.client_secret.as_deref().unwrap_or("")
    );
    format!("Basic {}", base64(raw.as_bytes()))
}

fn base64(input: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
        out.push(ALPHABET[(n >> 18) as usize & 63] as char);
        out.push(ALPHABET[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            ALPHABET[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            ALPHABET[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::oauth::provider::ProviderConfig;

    fn config(connector_id: &str) -> ProviderConfig {
        ProviderConfig::from_parts(connector_id, Some("cid".into()), Some("sec".into()))
            .expect("a configured provider")
    }

    fn token() -> StoredToken {
        StoredToken {
            access_token: "at-123".into(),
            refresh_token: Some("rt-456".into()),
            expires_at: None,
        }
    }

    #[test]
    fn google_revokes_the_refresh_token_per_rfc_7009() {
        let request = request_for(&config("google_drive"), &token()).expect("has a revoke url");
        assert_eq!(request.method, "POST");
        assert_eq!(request.url, "https://oauth2.googleapis.com/revoke");
        assert!(request.body.contains("token=rt-456"));
        assert!(request.body.contains("token_type_hint=refresh_token"));
        assert!(request.body.contains("client_secret=sec"));
    }

    #[test]
    fn rfc_7009_falls_back_to_the_access_token_when_there_is_no_refresh() {
        let bare = StoredToken {
            access_token: "at-only".into(),
            refresh_token: None,
            expires_at: None,
        };
        let request = request_for(&config("google_drive"), &bare).unwrap();
        assert!(request.body.contains("token=at-only"));
        assert!(request.body.contains("token_type_hint=access_token"));
    }

    #[test]
    fn notion_posts_json_under_basic_auth() {
        let request = request_for(&config("notion"), &token()).expect("has a revoke url");
        assert_eq!(request.method, "POST");
        assert_eq!(request.url, "https://api.notion.com/v1/oauth/revoke");
        assert_eq!(request.body, r#"{"token":"rt-456"}"#);
        assert!(request
            .headers
            .contains(&("Authorization".into(), "Basic Y2lkOnNlYw==".into())));
    }

    #[test]
    fn a_provider_without_a_revocation_endpoint_is_unsupported() {
        let mut cfg = config("notion");
        cfg.revocation = None;
        assert!(request_for(&cfg, &token()).is_none());
        assert_eq!(revoke(&cfg, &token()), Outcome::Unsupported);
    }

    #[test]
    fn the_curl_config_keeps_every_secret_off_the_command_line() {
        let request = request_for(&config("notion"), &token()).unwrap();
        let rendered = curl_config(&request);
        assert!(rendered.contains("rt-456"));
        assert!(rendered.contains("Basic Y2lkOnNlYw=="));
        assert!(rendered.contains("url = \"https://api.notion.com/v1/oauth/revoke\""));
        assert!(rendered.contains("request = \"POST\""));
    }

    #[test]
    fn curl_config_escapes_quotes_and_backslashes() {
        let request = Request {
            url: "https://example.test/revoke".into(),
            method: "POST",
            headers: vec![("X-Test".into(), "a\"b\\c".into())],
            body: "{\"token\":\"a\\\"b\"}".into(),
        };
        let rendered = curl_config(&request);
        assert!(rendered.contains(r#"header = "X-Test: a\"b\\c""#));
        assert!(!rendered.contains("\n\n"));
    }

    #[test]
    fn base64_matches_known_vectors() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foob"), "Zm9vYg==");
        assert_eq!(base64(b"fooba"), "Zm9vYmE=");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn outcome_tags_and_details_are_stable() {
        assert_eq!(Outcome::Revoked.tag(), "revoked");
        assert_eq!(Outcome::Unsupported.tag(), "unsupported");
        let failed = Outcome::Failed("nope".into());
        assert_eq!(failed.tag(), "failed");
        assert_eq!(failed.detail(), Some("nope"));
        assert_eq!(Outcome::Revoked.detail(), None);
    }
}
