use std::time::Duration;

const PATIENCE: Duration = Duration::from_secs(10);

const PATIENCE_FOR_A_SUBPROCESS: Duration = Duration::from_secs(40);

pub struct Hub {
    pub base: String,
    pub token: Option<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum HubError {
    Unreachable(String),
    Refused { status: u16, body: String },
    Unreadable(String),
}

impl std::fmt::Display for HubError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unreachable(why) => write!(
                f,
                "Whelk Server did not answer ({why}). Check the address, and that it is running."
            ),
            Self::Refused { status: 401, .. } => f.write_str(
                "Whelk Server refused this call as unauthenticated. Set WHELK_TOKEN to a token it accepts.",
            ),
            Self::Refused { status, body } if body.is_empty() => {
                write!(f, "Whelk Server answered {status} and said nothing more.")
            }
            Self::Refused { status, body } => write!(f, "Whelk Server answered {status}: {body}"),
            Self::Unreadable(what) => write!(
                f,
                "Whelk Server answered with something this build cannot read ({what}). It may be newer than this binary."
            ),
        }
    }
}

impl Hub {
    fn agent() -> ureq::Agent {
        Self::agent_waiting(PATIENCE)
    }

    fn agent_waiting(patience: Duration) -> ureq::Agent {
        ureq::Agent::config_builder()
            .timeout_connect(Some(PATIENCE))
            .timeout_global(Some(patience))
            .http_status_as_error(false)
            .build()
            .into()
    }

    pub fn probe_unauthenticated(url: &str) -> Option<u16> {
        Self::agent()
            .post(url)
            .send_json(serde_json::json!({}))
            .ok()
            .map(|response| response.status().as_u16())
    }

    pub fn get(&self, path: &str) -> Result<serde_json::Value, HubError> {
        let mut request = Self::agent().get(&format!("{}{path}", self.base.trim_end_matches('/')));
        if let Some(token) = self.token.as_deref().filter(|token| !token.is_empty()) {
            request = request.header("Authorization", &format!("Bearer {token}"));
        }
        Self::read(request.call())
    }

    pub fn get_text(&self, path: &str) -> Result<String, HubError> {
        let mut request = Self::agent().get(&format!("{}{path}", self.base.trim_end_matches('/')));
        if let Some(token) = self.token.as_deref().filter(|token| !token.is_empty()) {
            request = request.header("Authorization", &format!("Bearer {token}"));
        }
        let mut response = match request.call() {
            Ok(response) => response,
            Err(error) => return Err(HubError::Unreachable(error.to_string())),
        };
        let status = response.status().as_u16();
        let body = response
            .body_mut()
            .read_to_string()
            .map_err(|error| HubError::Unreadable(error.to_string()))?;
        if !(200..300).contains(&status) {
            return Err(HubError::Refused { status, body });
        }
        Ok(body)
    }

    pub fn post(&self, path: &str, body: serde_json::Value) -> Result<serde_json::Value, HubError> {
        self.post_waiting(path, body, PATIENCE)
    }

    pub fn post_slowly(
        &self,
        path: &str,
        body: serde_json::Value,
    ) -> Result<serde_json::Value, HubError> {
        self.post_waiting(path, body, PATIENCE_FOR_A_SUBPROCESS)
    }

    fn post_waiting(
        &self,
        path: &str,
        body: serde_json::Value,
        patience: Duration,
    ) -> Result<serde_json::Value, HubError> {
        let mut request = Self::agent_waiting(patience)
            .post(&format!("{}{path}", self.base.trim_end_matches('/')));
        if let Some(token) = self.token.as_deref().filter(|token| !token.is_empty()) {
            request = request.header("Authorization", &format!("Bearer {token}"));
        }
        Self::read(request.send_json(body))
    }

    pub fn delete(&self, path: &str) -> Result<serde_json::Value, HubError> {
        let mut request =
            Self::agent().delete(&format!("{}{path}", self.base.trim_end_matches('/')));
        if let Some(token) = self.token.as_deref().filter(|token| !token.is_empty()) {
            request = request.header("Authorization", &format!("Bearer {token}"));
        }
        Self::read(request.call())
    }

    fn read(
        answer: Result<ureq::http::Response<ureq::Body>, ureq::Error>,
    ) -> Result<serde_json::Value, HubError> {
        let mut response = match answer {
            Ok(response) => response,
            Err(error) => return Err(HubError::Unreachable(error.to_string())),
        };
        let status = response.status().as_u16();
        let body = response
            .body_mut()
            .read_to_string()
            .map_err(|error| HubError::Unreadable(error.to_string()))?;
        if !(200..300).contains(&status) {
            return Err(HubError::Refused { status, body });
        }
        if body.trim().is_empty() {
            return Ok(serde_json::Value::Null);
        }
        serde_json::from_str(&body).map_err(|error| HubError::Unreadable(error.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unauthenticated_refusal_names_the_token() {
        let sentence = HubError::Refused {
            status: 401,
            body: "nope".to_string(),
        }
        .to_string();
        assert!(sentence.contains("WHELK_TOKEN"), "{sentence}");
    }

    #[test]
    fn a_silent_refusal_reads_as_a_sentence() {
        let sentence = HubError::Refused {
            status: 500,
            body: String::new(),
        }
        .to_string();
        assert!(!sentence.ends_with(": "), "{sentence}");
        assert!(sentence.contains("500"));
    }

    #[test]
    fn an_unreachable_hub_says_what_to_check() {
        let sentence = HubError::Unreachable("connection refused".to_string()).to_string();
        assert!(sentence.contains("address"), "{sentence}");
        assert!(sentence.contains("running"), "{sentence}");
    }

    #[test]
    fn an_unreadable_answer_blames_the_version_rather_than_the_person() {
        let sentence = HubError::Unreadable("expected value".to_string()).to_string();
        assert!(sentence.contains("newer than this binary"), "{sentence}");
    }

    fn hub_answering(status: &'static str, body: &'static str) -> String {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a port");
        let base = format!("http://{}", listener.local_addr().expect("an address"));
        std::thread::spawn(move || {
            let Ok((mut socket, _)) = listener.accept() else {
                return;
            };
            let mut scratch = [0u8; 1024];
            use std::io::{Read, Write};
            let _ = socket.read(&mut scratch);
            let _ = socket.write_all(
                format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .as_bytes(),
            );
        });
        base
    }

    #[test]
    fn a_refusal_carries_what_the_hub_objected_to() {
        let base = hub_answering(
            "409 Conflict",
            r#"{"error":"a loop is already active on this session"}"#,
        );
        let hub = Hub { base, token: None };
        let error = hub.get("/session/x/loop/stop").expect_err("a refusal");
        let HubError::Refused { status, body } = &error else {
            panic!("expected a refusal, got {error:?}");
        };
        assert_eq!(*status, 409);
        assert!(body.contains("already active"), "{body}");
        assert!(
            error.to_string().contains("already active"),
            "{}",
            error.to_string()
        );
    }

    fn hub_recording() -> (String, std::sync::mpsc::Receiver<String>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a port");
        let base = format!("http://{}", listener.local_addr().expect("an address"));
        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let Ok((mut socket, _)) = listener.accept() else {
                return;
            };
            use std::io::{Read, Write};
            let _ = socket.set_read_timeout(Some(std::time::Duration::from_secs(5)));
            let mut request = Vec::new();
            let mut scratch = [0u8; 512];
            let mut wanted: Option<usize> = None;
            loop {
                let read = socket.read(&mut scratch).unwrap_or(0);
                if read == 0 {
                    break;
                }
                request.extend_from_slice(&scratch[..read]);
                let text = String::from_utf8_lossy(&request);
                let Some(head_end) = text.find("\r\n\r\n") else {
                    continue;
                };
                if wanted.is_none() {
                    wanted = Some(
                        text[..head_end]
                            .lines()
                            .find_map(|line| {
                                let (name, value) = line.split_once(':')?;
                                name.eq_ignore_ascii_case("content-length")
                                    .then(|| value.trim().parse().ok())?
                            })
                            .unwrap_or(0),
                    );
                }
                if request.len() >= head_end + 4 + wanted.unwrap_or(0) {
                    break;
                }
            }
            let _ = sender.send(String::from_utf8_lossy(&request).to_string());
            let _ = socket.write_all(
                b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 18\r\nConnection: close\r\n\r\n{\"cancelled\":true}",
            );
        });
        (base, receiver)
    }

    #[test]
    fn a_delete_is_sent_as_a_delete() {
        let (base, heard) = hub_recording();
        let hub = Hub { base, token: None };
        hub.delete("/session/s1/schedule").expect("an answer");
        let request = heard.recv().expect("the request");
        assert!(
            request.starts_with("DELETE /session/s1/schedule "),
            "{}",
            request.lines().next().unwrap_or_default()
        );
    }

    #[test]
    fn a_post_carries_its_token_and_its_body() {
        let (base, heard) = hub_recording();
        let hub = Hub {
            base,
            token: Some("s3cret".to_string()),
        };
        hub.post(
            "/session/s1/loop",
            serde_json::json!({ "max_iterations": 20 }),
        )
        .expect("an answer");
        let request = heard.recv().expect("the request");
        assert!(request.starts_with("POST /session/s1/loop "), "{request}");
        assert!(
            request.contains("authorization: Bearer s3cret"),
            "{request}"
        );
        assert!(request.contains("max_iterations"), "{request}");
        assert!(request.contains("20"), "{request}");
    }

    #[test]
    fn a_partner_grant_posts_the_scopes() {
        let (base, heard) = hub_recording();
        let hub = Hub { base, token: None };
        hub.post(
            "/partner/grant",
            serde_json::json!({
                "partner": "Klik",
                "allowed_models": ["qwen"],
                "rate_per_min": 60,
                "expires_seconds": 86_400
            }),
        )
        .expect("an answer");
        let request = heard.recv().expect("the request");
        assert!(request.starts_with("POST /partner/grant "), "{request}");
        assert!(request.contains("\"partner\""), "{request}");
        assert!(request.contains("Klik"), "{request}");
        assert!(request.contains("allowed_models"), "{request}");
        assert!(request.contains("qwen"), "{request}");
    }

    #[test]
    fn an_answer_is_still_an_answer() {
        let base = hub_answering("200 OK", r#"{"stopped":true}"#);
        let hub = Hub { base, token: None };
        let answer = hub.post("/session/x/loop/stop", serde_json::json!({}));
        assert_eq!(answer.expect("an answer")["stopped"], true);
    }

    #[test]
    fn the_probe_reports_a_refusal_as_a_status() {
        let base = hub_answering("401 Unauthorized", r#"{"error":"unauthorized"}"#);
        assert_eq!(
            Hub::probe_unauthenticated(&format!("{base}/wake")),
            Some(401)
        );
    }

    #[test]
    fn the_probe_reports_nothing_answering_as_none() {
        let base = {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a port");
            format!("http://{}", listener.local_addr().expect("an address"))
        };
        assert_eq!(Hub::probe_unauthenticated(&format!("{base}/wake")), None);
    }

    #[test]
    fn the_probe_asks_for_the_path_it_was_given() {
        let (base, seen) = hub_recording();
        let _ = Hub::probe_unauthenticated(&format!("{base}/wake"));
        let request = seen
            .recv_timeout(std::time::Duration::from_secs(5))
            .expect("a request");
        let line = request.lines().next().unwrap_or_default();
        assert!(
            line.starts_with("POST /wake "),
            "the probe must ask for exactly the configured path, got: {line}"
        );
    }

    #[test]
    fn the_probe_carries_no_credential() {
        let (base, seen) = hub_recording();
        let _ = Hub::probe_unauthenticated(&format!("{base}/wake"));
        let request = seen
            .recv_timeout(std::time::Duration::from_secs(5))
            .expect("a request");
        assert!(
            !request.to_lowercase().contains("authorization"),
            "the probe must send no Authorization header, got: {request}"
        );
    }
}
