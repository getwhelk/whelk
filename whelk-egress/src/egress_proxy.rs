#[cfg(test)]
use std::io::Read;
use std::io::{self, BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use crate::egress_guard;

const UPSTREAM_CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

pub type ConnectPolicy = Arc<dyn Fn(&str, u16) -> Result<SocketAddr, String> + Send + Sync>;

pub fn default_policy() -> ConnectPolicy {
    Arc::new(egress_guard::validated_addr)
}

pub fn declared_policy(policy: egress_guard::HostPolicy) -> ConnectPolicy {
    Arc::new(move |host: &str, port: u16| {
        if !policy.admits(host) {
            return Err(policy.refusal(host));
        }
        egress_guard::validated_addr(host, port)
    })
}

pub struct ProxyHandle {
    addr: SocketAddr,
    stop: Arc<AtomicBool>,
}

impl ProxyHandle {
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }
}

impl Drop for ProxyHandle {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

pub fn start(policy: ConnectPolicy) -> io::Result<ProxyHandle> {
    start_on(SocketAddr::from(([127, 0, 0, 1], 0)), policy)
}

pub fn start_on(bind: SocketAddr, policy: ConnectPolicy) -> io::Result<ProxyHandle> {
    let listener = TcpListener::bind(bind)?;
    let addr = listener.local_addr()?;
    listener.set_nonblocking(true)?;
    let stop = Arc::new(AtomicBool::new(false));
    let stop_loop = stop.clone();
    thread::spawn(move || {
        while !stop_loop.load(Ordering::SeqCst) {
            match listener.accept() {
                Ok((stream, _)) => {
                    let _ = stream.set_nonblocking(false);
                    let policy = policy.clone();
                    thread::spawn(move || {
                        let _ = handle_conn(stream, &policy);
                    });
                }
                Err(ref e) if e.kind() == io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(10));
                }
                Err(_) => thread::sleep(Duration::from_millis(10)),
            }
        }
    });
    Ok(ProxyHandle { addr, stop })
}

fn handle_conn(client: TcpStream, policy: &ConnectPolicy) -> io::Result<()> {
    client.set_nodelay(true).ok();
    let mut reader = BufReader::new(client.try_clone()?);
    let mut request_line = String::new();
    if reader.read_line(&mut request_line)? == 0 {
        return Ok(());
    }
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let target = parts.next().unwrap_or("");

    if method.eq_ignore_ascii_case("CONNECT") {
        handle_connect(client, reader, target, policy)
    } else {
        handle_http(client, reader, method, target, policy)
    }
}

fn handle_connect(
    mut client: TcpStream,
    mut reader: BufReader<TcpStream>,
    authority: &str,
    policy: &ConnectPolicy,
) -> io::Result<()> {
    consume_headers(&mut reader)?;

    let addr = match resolve(authority, policy) {
        Ok(addr) => addr,
        Err(reason) => return refuse(&mut client, &reason),
    };
    let mut upstream = match TcpStream::connect_timeout(&addr, UPSTREAM_CONNECT_TIMEOUT) {
        Ok(s) => s,
        Err(e) => return refuse(&mut client, &format!("upstream connect failed: {e}")),
    };
    client.write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")?;
    let pending = reader.buffer().to_vec();
    if !pending.is_empty() {
        upstream.write_all(&pending)?;
    }
    splice(reader.into_inner(), upstream)
}

fn handle_http(
    mut client: TcpStream,
    mut reader: BufReader<TcpStream>,
    method: &str,
    url: &str,
    policy: &ConnectPolicy,
) -> io::Result<()> {
    let target = match egress_guard::parse_http_url(url) {
        Ok(t) => t,
        Err(reason) => return refuse(&mut client, &reason),
    };
    let addr = match policy(&target.host, target.port) {
        Ok(addr) => addr,
        Err(reason) => return refuse(&mut client, &reason),
    };
    let path = url
        .split_once("://")
        .map(|(_, rest)| rest)
        .and_then(|rest| rest.find(['/', '?', '#']).map(|i| &rest[i..]))
        .map(|p| {
            if p.starts_with('/') {
                p.to_string()
            } else {
                format!("/{p}")
            }
        })
        .unwrap_or_else(|| "/".to_string());

    let mut upstream = match TcpStream::connect_timeout(&addr, UPSTREAM_CONNECT_TIMEOUT) {
        Ok(s) => s,
        Err(e) => return refuse(&mut client, &format!("upstream connect failed: {e}")),
    };
    write!(upstream, "{method} {path} HTTP/1.1\r\n")?;
    let mut host_sent = false;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 {
            break;
        }
        if line == "\r\n" || line == "\n" {
            break;
        }
        let lower = line.to_ascii_lowercase();
        if lower.starts_with("proxy-connection:") || lower.starts_with("connection:") {
            continue;
        }
        if lower.starts_with("host:") {
            host_sent = true;
        }
        upstream.write_all(line.as_bytes())?;
    }
    if !host_sent {
        write!(upstream, "Host: {}\r\n", target.host)?;
    }
    upstream.write_all(b"Connection: close\r\n\r\n")?;
    let buffered = reader.buffer().to_vec();
    if !buffered.is_empty() {
        upstream.write_all(&buffered)?;
    }
    splice(reader.into_inner(), upstream)
}

fn resolve(authority: &str, policy: &ConnectPolicy) -> Result<SocketAddr, String> {
    let target = egress_guard::parse_authority(authority)?;
    policy(&target.host, target.port)
}

fn consume_headers(reader: &mut BufReader<TcpStream>) -> io::Result<()> {
    loop {
        let mut line = String::new();
        let n = reader.read_line(&mut line)?;
        if n == 0 || line == "\r\n" || line == "\n" {
            return Ok(());
        }
    }
}

fn refuse(client: &mut TcpStream, reason: &str) -> io::Result<()> {
    let body = format!("Blocked by Whelk egress proxy: {reason}");
    write!(
        client,
        "HTTP/1.1 403 Forbidden\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        body.len(),
        body
    )
}

fn splice(client: TcpStream, upstream: TcpStream) -> io::Result<()> {
    let (mut c_read, mut c_write) = (client.try_clone()?, client);
    let (mut u_read, mut u_write) = (upstream.try_clone()?, upstream);
    let up = thread::spawn(move || {
        let _ = io::copy(&mut c_read, &mut u_write);
        let _ = u_write.shutdown(std::net::Shutdown::Write);
    });
    let _ = io::copy(&mut u_read, &mut c_write);
    let _ = c_write.shutdown(std::net::Shutdown::Write);
    let _ = up.join();
    Ok(())
}

#[cfg(test)]
fn read_to_end(mut stream: TcpStream) -> io::Result<Vec<u8>> {
    let mut buf = Vec::new();
    stream.read_to_end(&mut buf)?;
    Ok(buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round_trip(proxy: SocketAddr, request_line: &str) -> String {
        let mut s = TcpStream::connect(proxy).unwrap();
        write!(s, "{request_line}\r\n\r\n").unwrap();
        let bytes = read_to_end(s).unwrap();
        String::from_utf8_lossy(&bytes).into_owned()
    }

    #[test]
    fn an_undeclared_host_is_refused_by_the_proxy_itself() {
        let policy = egress_guard::HostPolicy::Declared(vec!["api.github.com".into()]);
        let handle = start(declared_policy(policy)).unwrap();

        let refused = round_trip(handle.addr(), "CONNECT evil.example:443 HTTP/1.1");
        assert!(refused.starts_with("HTTP/1.1 403"), "{refused}");
        assert!(
            refused.contains("asked it for `evil.example`"),
            "the refusal must come from the declaration, not from resolution: {refused}"
        );

        let local = start(declared_policy(egress_guard::HostPolicy::Declared(vec![
            "localhost".into(),
        ])))
        .unwrap();
        let shaped = round_trip(local.addr(), "CONNECT localhost:443 HTTP/1.1");
        assert!(shaped.starts_with("HTTP/1.1 403"), "{shaped}");
        assert!(
            !shaped.contains("asked it for `localhost`"),
            "a declared host must reach the shape guard, not be refused on identity: {shaped}"
        );
        assert!(
            shaped.contains("it resolves to a private/loopback/link-local address"),
            "the refusal must be the shape guard's, naming what it resolved to: {shaped}"
        );
    }

    #[test]
    fn declared_policy_admits_a_declared_host_and_refuses_an_undeclared_or_private_one() {
        let policy = declared_policy(egress_guard::HostPolicy::Declared(vec![
            "api.github.com".into()
        ]));
        assert!(
            policy("evil.example", 443).is_err(),
            "an undeclared host is refused by the declaration"
        );
        assert!(
            policy("127.0.0.1", 443).is_err(),
            "a loopback literal is refused before it reaches the host check"
        );
        assert!(
            policy("169.254.169.254", 80).is_err(),
            "the metadata address is refused"
        );
        let none = declared_policy(egress_guard::HostPolicy::NoHost);
        assert!(
            none("api.github.com", 443).is_err(),
            "a NoHost policy opens no connection"
        );
    }

    #[test]
    fn a_connector_that_declares_nothing_reaches_nothing() {
        let handle = start(declared_policy(egress_guard::HostPolicy::NoHost)).unwrap();
        let refused = round_trip(handle.addr(), "CONNECT api.github.com:443 HTTP/1.1");
        assert!(refused.starts_with("HTTP/1.1 403"), "{refused}");
    }

    #[test]
    fn a_caller_that_pauses_before_writing_still_gets_an_answer() {
        let handle = start(default_policy()).unwrap();
        let mut s = TcpStream::connect(handle.addr()).unwrap();
        thread::sleep(Duration::from_millis(150));
        write!(s, "CONNECT 127.0.0.1:9 HTTP/1.1\r\n\r\n").unwrap();
        let bytes = read_to_end(s).unwrap();
        let reply = String::from_utf8_lossy(&bytes);
        assert!(
            reply.starts_with("HTTP/1.1 403"),
            "the proxy dropped a slow caller instead of refusing it, got: {reply:?}"
        );
    }

    #[test]
    fn connect_to_loopback_is_refused_by_default_policy() {
        let handle = start(default_policy()).unwrap();
        let reply = round_trip(handle.addr(), "CONNECT 127.0.0.1:9 HTTP/1.1");
        assert!(reply.starts_with("HTTP/1.1 403"), "got: {reply}");
        assert!(reply.contains("private/loopback") || reply.contains("Blocked"));
    }

    #[test]
    fn connect_to_private_literal_is_refused() {
        let handle = start(default_policy()).unwrap();
        let reply = round_trip(handle.addr(), "CONNECT 169.254.169.254:80 HTTP/1.1");
        assert!(reply.starts_with("HTTP/1.1 403"), "got: {reply}");
    }

    #[test]
    fn http_absolute_form_to_private_is_refused() {
        let handle = start(default_policy()).unwrap();
        let reply = round_trip(handle.addr(), "GET http://10.0.0.1/admin HTTP/1.1");
        assert!(reply.starts_with("HTTP/1.1 403"), "got: {reply}");
    }

    #[test]
    fn connect_tunnel_reaches_an_allowed_upstream() {
        let upstream = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let up_addr = upstream.local_addr().unwrap();
        thread::spawn(move || {
            if let Ok((mut s, _)) = upstream.accept() {
                let mut buf = [0u8; 16];
                let _ = s.read(&mut buf);
                let _ = s.write_all(b"PONG");
            }
        });
        let policy: ConnectPolicy = Arc::new(move |_host, _port| Ok(up_addr));
        let handle = start(policy).unwrap();

        let mut s = TcpStream::connect(handle.addr()).unwrap();
        write!(s, "CONNECT example.com:443 HTTP/1.1\r\n\r\n").unwrap();
        let mut reader = BufReader::new(s.try_clone().unwrap());
        let mut status = String::new();
        reader.read_line(&mut status).unwrap();
        assert!(status.starts_with("HTTP/1.1 200"), "got: {status}");
        consume_headers(&mut reader).unwrap();
        s.write_all(b"PING").unwrap();
        let mut reply = [0u8; 4];
        reader.read_exact(&mut reply).unwrap();
        assert_eq!(&reply, b"PONG");
    }
}
