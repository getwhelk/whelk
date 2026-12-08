#![allow(dead_code)]

use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use serde_json::Value;
use ureq::Agent;

pub struct Mock {
    child: Child,
    pub base: String,
    agent: Agent,
}

impl Drop for Mock {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub struct Answer {
    pub status: u16,
    pub body: Value,
}

impl Mock {
    pub fn start(mode: &str, args: &[&str]) -> Mock {
        let mut child = Command::new(env!("CARGO_BIN_EXE_whelk-mock"))
            .arg(mode)
            .args(["--port", "0"])
            .args(args)
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .expect("the mock binary starts");
        let mut banner = String::new();
        BufReader::new(child.stdout.take().expect("stdout is piped"))
            .read_line(&mut banner)
            .expect("the mock prints its banner");
        let port: String = banner
            .split("127.0.0.1:")
            .nth(1)
            .expect("the banner names the address")
            .chars()
            .take_while(char::is_ascii_digit)
            .collect();
        let agent: Agent = Agent::config_builder()
            .http_status_as_error(false)
            .build()
            .into();
        Mock {
            child,
            base: format!("http://127.0.0.1:{port}"),
            agent,
        }
    }

    pub fn request(
        &self,
        method: &str,
        path: &str,
        token: Option<&str>,
        body: Option<Value>,
    ) -> Answer {
        let url = format!("{}{path}", self.base);
        let auth = token.map(|it| format!("Bearer {it}"));
        let mut response = match (method, body) {
            ("GET", _) => with_auth(self.agent.get(&url), auth.as_deref()).call(),
            ("DELETE", _) => with_auth(self.agent.delete(&url), auth.as_deref()).call(),
            ("POST", Some(body)) => {
                with_auth(self.agent.post(&url), auth.as_deref()).send_json(body)
            }
            ("POST", None) => with_auth(self.agent.post(&url), auth.as_deref()).send_empty(),
            ("PUT", Some(body)) => with_auth(self.agent.put(&url), auth.as_deref()).send_json(body),
            _ => panic!("the tests send no {method} without a body"),
        }
        .expect("the mock answers");
        let status = response.status().as_u16();
        let text = response.body_mut().read_to_string().unwrap_or_default();
        Answer {
            status,
            body: serde_json::from_str(&text).unwrap_or(Value::Null),
        }
    }

    pub fn raw(
        &self,
        path: &str,
        headers: &[(&str, &str)],
        body: Value,
    ) -> ureq::http::Response<ureq::Body> {
        let mut request = self.agent.post(format!("{}{path}", self.base));
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        request.send_json(body).expect("the mock answers")
    }

    pub fn get_raw(&self, path: &str) -> ureq::http::Response<ureq::Body> {
        self.agent
            .get(format!("{}{path}", self.base))
            .call()
            .expect("the mock answers")
    }

    pub fn stream_lines(&self, path: &str, token: Option<&str>) -> mpsc::Receiver<String> {
        let auth = token.map(|it| format!("Bearer {it}"));
        let response = with_auth(
            self.agent.get(format!("{}{path}", self.base)),
            auth.as_deref(),
        )
        .call()
        .expect("the mock answers");
        let (sender, lines) = mpsc::channel();
        thread::spawn(move || {
            for line in BufReader::new(response.into_body().into_reader()).lines() {
                let Ok(line) = line else { return };
                if sender.send(line).is_err() {
                    return;
                }
            }
        });
        lines
    }
}

fn with_auth<B>(request: ureq::RequestBuilder<B>, auth: Option<&str>) -> ureq::RequestBuilder<B> {
    match auth {
        Some(auth) => request.header("Authorization", auth),
        None => request,
    }
}

pub fn events_until(lines: &mpsc::Receiver<String>, timeout: Duration, dones: usize) -> Vec<Value> {
    let deadline = Instant::now() + timeout;
    let mut collected = Vec::new();
    let mut remaining = dones;
    while let Some(left) = deadline.checked_duration_since(Instant::now()) {
        let Ok(line) = lines.recv_timeout(left) else {
            break;
        };
        let Some(data) = line.strip_prefix("data: ") else {
            continue;
        };
        let event: Value = serde_json::from_str(data).expect("each frame is JSON");
        let done = event["type"] == "done";
        collected.push(event);
        if done {
            remaining -= 1;
            if remaining == 0 {
                break;
            }
        }
    }
    collected
}
