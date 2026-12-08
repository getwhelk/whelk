use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use lettre::address::{Address, Envelope};
use lettre::transport::smtp::authentication::Credentials;
use lettre::transport::smtp::client::{CertificateStore, Tls, TlsParameters};
use lettre::{AsyncSmtpTransport, AsyncTransport, Tokio1Executor};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;

use crate::products::Products;
use whelk_core::codec::{base64_decode, Alphabet};

pub const DEFAULT_LISTEN_PORT: u16 = 2525;
pub const SECRET_SETTINGS: [&str; 1] = ["MAIL_PASSWORD"];
const LINE_CAP: u64 = 64 * 1024;
const MAX_RECIPIENTS: usize = 100;
const IDLE: Duration = Duration::from_secs(300);
const UPSTREAM_TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Security {
    Tls,
    StartTls,
    Plain,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Upstream {
    pub host: String,
    pub port: u16,
    pub security: Security,
    pub credentials: Option<(String, String)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Relay {
    pub upstream: Upstream,
    pub listen_port: u16,
}

fn setting(suffix: &str) -> Option<String> {
    crate::config::setting(suffix)
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

impl Relay {
    pub fn from_env() -> Result<Option<Relay>, String> {
        Relay::from_settings(setting)
    }

    pub fn from_settings(read: impl Fn(&str) -> Option<String>) -> Result<Option<Relay>, String> {
        let Some(host) = read("MAIL_HOST") else {
            return Ok(None);
        };
        let security = match read("MAIL_SECURITY").as_deref() {
            None | Some("starttls") => Security::StartTls,
            Some("tls") => Security::Tls,
            Some("none") => Security::Plain,
            Some(other) => {
                return Err(format!(
                    "WHELK_SERVER_MAIL_SECURITY is {other:?}. Write starttls, tls or none."
                ))
            }
        };
        if security == Security::Plain
            && !matches!(host.as_str(), "127.0.0.1" | "::1" | "localhost")
        {
            return Err(format!(
                "WHELK_SERVER_MAIL_SECURITY is none, and the mail server {host} is not on this host. Mail and the password would cross the network in cleartext. Use starttls or tls."
            ));
        }
        let default_port = match security {
            Security::Tls => 465,
            Security::StartTls | Security::Plain => 587,
        };
        let port = port_setting(&read, "MAIL_PORT", default_port)?;
        let listen_port = port_setting(&read, "MAIL_RELAY_PORT", DEFAULT_LISTEN_PORT)?;
        let credentials = match (read("MAIL_USER"), read("MAIL_PASSWORD")) {
            (Some(user), Some(password)) => Some((user, password)),
            (None, None) => None,
            _ => {
                return Err(
                    "set WHELK_SERVER_MAIL_USER and WHELK_SERVER_MAIL_PASSWORD together, or neither of them."
                        .to_string(),
                )
            }
        };
        Ok(Some(Relay {
            upstream: Upstream {
                host,
                port,
                security,
                credentials,
            },
            listen_port,
        }))
    }
}

fn port_setting(
    read: &impl Fn(&str) -> Option<String>,
    suffix: &str,
    default: u16,
) -> Result<u16, String> {
    match read(suffix) {
        None => Ok(default),
        Some(raw) => raw.parse::<u16>().ok().filter(|p| *p > 0).ok_or_else(|| {
            format!("WHELK_SERVER_{suffix} is {raw:?}. Write a port from 1 to 65535.")
        }),
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Refusal {
    Transient(String),
    Permanent(String),
}

impl Upstream {
    pub async fn send(
        &self,
        from: Option<&str>,
        to: &[String],
        body: &[u8],
    ) -> Result<(), Refusal> {
        let address = |text: &str| {
            text.parse::<Address>()
                .map_err(|e| Refusal::Permanent(format!("the address {text:?} is not usable: {e}")))
        };
        let reverse = from.map(address).transpose()?;
        let forward = to
            .iter()
            .map(|t| address(t))
            .collect::<Result<Vec<_>, _>>()?;
        let envelope =
            Envelope::new(reverse, forward).map_err(|e| Refusal::Permanent(e.to_string()))?;
        let addrs = whelk_connectors::egress_guard::operator_addrs_async(&self.host, self.port)
            .await
            .map_err(Refusal::Transient)?;
        let transport = self.transport(addrs[0]).map_err(Refusal::Transient)?;
        transport
            .send_raw(&envelope, body)
            .await
            .map(|_| ())
            .map_err(|e| {
                let why = format!(
                    "the mail server {} did not take the message: {e}",
                    self.host
                );
                match e.is_permanent() {
                    true => Refusal::Permanent(why),
                    false => Refusal::Transient(why),
                }
            })
    }

    fn transport(&self, addr: SocketAddr) -> Result<AsyncSmtpTransport<Tokio1Executor>, String> {
        let parameters = || {
            TlsParameters::builder(self.host.clone())
                .certificate_store(CertificateStore::WebpkiRoots)
                .build_rustls()
                .map_err(|e| format!("could not set up TLS for {}: {e}", self.host))
        };
        let tls = match self.security {
            Security::Tls => Tls::Wrapper(parameters()?),
            Security::StartTls => Tls::Required(parameters()?),
            Security::Plain => Tls::None,
        };
        let mut builder =
            AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(addr.ip().to_string())
                .port(addr.port())
                .tls(tls)
                .timeout(Some(UPSTREAM_TIMEOUT));
        if let Some((user, password)) = &self.credentials {
            builder = builder.credentials(Credentials::new(user.clone(), password.clone()));
        }
        Ok(builder.build())
    }
}

pub async fn serve(listener: TcpListener, products: Products, upstream: Arc<Upstream>) {
    loop {
        let Ok((stream, _)) = listener.accept().await else {
            tokio::time::sleep(Duration::from_millis(100)).await;
            continue;
        };
        let (products, upstream) = (products.clone(), upstream.clone());
        tokio::spawn(async move {
            let (read, mut write) = stream.into_split();
            let _ = session(BufReader::new(read), &mut write, &products, &upstream).await;
        });
    }
}

struct Sender {
    product: String,
    max_bytes: usize,
}

async fn read_line<R: AsyncRead + Unpin>(reader: &mut BufReader<R>) -> Option<Vec<u8>> {
    let mut line = Vec::new();
    let mut capped = (&mut *reader).take(LINE_CAP);
    match tokio::time::timeout(IDLE, capped.read_until(b'\n', &mut line)).await {
        Ok(Ok(n)) if n > 0 => Some(line),
        _ => None,
    }
}

fn text(line: &[u8]) -> String {
    String::from_utf8_lossy(line)
        .trim_end_matches(['\r', '\n'])
        .to_string()
}

async fn reply<W: AsyncWriteExt + Unpin>(write: &mut W, text: &str) -> std::io::Result<()> {
    write.write_all(format!("{text}\r\n").as_bytes()).await
}

fn path(arg: &str, prefix: &str) -> Option<String> {
    let head = arg.get(..prefix.len())?;
    if !head.eq_ignore_ascii_case(prefix) {
        return None;
    }
    let rest = arg[prefix.len()..].trim_start();
    let inner = rest.strip_prefix('<')?.split_once('>')?.0;
    Some(inner.to_string())
}

async fn session<R, W>(
    mut read: BufReader<R>,
    write: &mut W,
    products: &Products,
    upstream: &Upstream,
) -> std::io::Result<()>
where
    R: AsyncRead + Unpin,
    W: AsyncWriteExt + Unpin,
{
    reply(write, "220 whelk-server ESMTP mail relay").await?;
    let mut sender: Option<Sender> = None;
    let mut from: Option<Option<String>> = None;
    let mut to: Vec<String> = Vec::new();
    while let Some(line) = read_line(&mut read).await {
        let line = text(&line);
        let (verb, arg) = line.split_once(' ').unwrap_or((line.as_str(), ""));
        let answer = match (verb.to_ascii_uppercase().as_str(), &sender) {
            ("EHLO", _) => "250-whelk-server\r\n250-AUTH PLAIN LOGIN\r\n250 8BITMIME".to_string(),
            ("HELO", _) => "250 whelk-server".to_string(),
            ("NOOP", _) => "250 2.0.0 OK".to_string(),
            ("QUIT", _) => return reply(write, "221 2.0.0 Bye").await,
            ("RSET", _) => {
                (from, to) = (None, Vec::new());
                "250 2.0.0 OK".to_string()
            }
            ("AUTH", None) => match authenticate(arg, &mut read, write, products).await? {
                Some(admitted) => {
                    sender = Some(admitted);
                    "235 2.7.0 Authentication succeeded".to_string()
                }
                None => "535 5.7.8 The product name or the product token is wrong. Send the product name as the user and WHELK_SERVER_TOKEN as the password.".to_string(),
            },
            ("AUTH", Some(_)) => "503 5.5.1 Already authenticated".to_string(),
            (_, None) => "530 5.7.0 Authenticate first, with the product name and WHELK_SERVER_TOKEN.".to_string(),
            ("MAIL", Some(_)) => match path(arg, "FROM:") {
                Some(address) => {
                    from = Some(Some(address).filter(|a| !a.is_empty()));
                    to.clear();
                    "250 2.1.0 OK".to_string()
                }
                None => "501 5.5.4 Write MAIL FROM:<address>".to_string(),
            },
            ("RCPT", Some(_)) if from.is_none() => "503 5.5.1 Send MAIL FROM first".to_string(),
            ("RCPT", Some(_)) if to.len() >= MAX_RECIPIENTS => {
                format!("452 4.5.3 Send {MAX_RECIPIENTS} recipients or fewer in one message")
            }
            ("RCPT", Some(_)) => match path(arg, "TO:").filter(|a| !a.is_empty()) {
                Some(address) => {
                    to.push(address);
                    "250 2.1.5 OK".to_string()
                }
                None => "501 5.5.4 Write RCPT TO:<address>".to_string(),
            },
            ("DATA", Some(_)) if to.is_empty() => "503 5.5.1 Send RCPT TO first".to_string(),
            ("DATA", Some(admitted)) => {
                reply(write, "354 End the message with <CRLF>.<CRLF>").await?;
                let Some(body) = message(&mut read, admitted.max_bytes).await else {
                    return Ok(());
                };
                let answer = deliver(upstream, admitted, from.take().flatten(), &to, body).await;
                to.clear();
                answer
            }
            _ => "502 5.5.2 This relay does not know that command".to_string(),
        };
        reply(write, &answer).await?;
    }
    Ok(())
}

async fn deliver(
    upstream: &Upstream,
    sender: &Sender,
    from: Option<String>,
    to: &[String],
    body: Result<Vec<u8>, usize>,
) -> String {
    let body = match body {
        Ok(body) => body,
        Err(cap) => {
            return format!(
                "552 5.3.4 The message is over the cap of {cap} bytes in mail.max_message_kb"
            )
        }
    };
    let sent = upstream.send(from.as_deref(), to, &body).await;
    match sent.map_err(|refusal| match refusal {
        Refusal::Transient(why) => Refusal::Transient(why.replace(['\r', '\n'], " ")),
        Refusal::Permanent(why) => Refusal::Permanent(why.replace(['\r', '\n'], " ")),
    }) {
        Ok(()) => {
            crate::log_info!(
                "product {} sent mail to {} recipient(s) through {}",
                sender.product,
                to.len(),
                upstream.host
            );
            "250 2.0.0 Forwarded".to_string()
        }
        Err(Refusal::Transient(why)) => {
            crate::log_warn!("product {}: {why}", sender.product);
            format!("451 4.4.1 {why}. Send the message again later.")
        }
        Err(Refusal::Permanent(why)) => {
            crate::log_warn!("product {}: {why}", sender.product);
            format!("554 5.0.0 {why}")
        }
    }
}

async fn message<R: AsyncRead + Unpin>(
    read: &mut BufReader<R>,
    max_bytes: usize,
) -> Option<Result<Vec<u8>, usize>> {
    let mut body = Vec::new();
    let mut over = false;
    let mut at_start = true;
    loop {
        let line = read_line(read).await?;
        if at_start && (line == b".\r\n" || line == b".\n") {
            let kept = body.strip_suffix(b"\n").unwrap_or(&body);
            let kept = kept.strip_suffix(b"\r").unwrap_or(kept).len();
            body.truncate(kept);
            return Some(if over { Err(max_bytes) } else { Ok(body) });
        }
        let chunk = match at_start && line.starts_with(b".") {
            true => &line[1..],
            false => &line[..],
        };
        at_start = line.ends_with(b"\n");
        over |= body.len() + chunk.len() > max_bytes;
        if !over {
            body.extend_from_slice(chunk);
        }
    }
}

async fn authenticate<R, W>(
    arg: &str,
    read: &mut BufReader<R>,
    write: &mut W,
    products: &Products,
) -> std::io::Result<Option<Sender>>
where
    R: AsyncRead + Unpin,
    W: AsyncWriteExt + Unpin,
{
    let (mechanism, initial) = arg.split_once(' ').unwrap_or((arg, ""));
    let mut ask = async |prompt: &str| -> std::io::Result<String> {
        reply(write, &format!("334 {prompt}")).await?;
        Ok(read_line(read).await.map(|l| text(&l)).unwrap_or_default())
    };
    let decode = |text: &str| {
        base64_decode(text.trim(), Alphabet::Standard)
            .and_then(|bytes| String::from_utf8(bytes).ok())
            .unwrap_or_default()
    };
    let (user, password) = match mechanism.to_ascii_uppercase().as_str() {
        "PLAIN" => {
            let response = match initial.is_empty() {
                true => ask("").await?,
                false => initial.to_string(),
            };
            let decoded = decode(&response);
            let mut parts = decoded.splitn(3, '\0').skip(1);
            match (parts.next(), parts.next()) {
                (Some(user), Some(password)) => (user.to_string(), password.to_string()),
                _ => return Ok(None),
            }
        }
        "LOGIN" => {
            let user = match initial.is_empty() {
                true => decode(&ask("VXNlcm5hbWU6").await?),
                false => decode(initial),
            };
            let password = decode(&ask("UGFzc3dvcmQ6").await?);
            (user, password)
        }
        _ => return Ok(None),
    };
    Ok(products
        .mail_admits(&user, &password)
        .map(|max_bytes| Sender {
            product: user,
            max_bytes,
        }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::AsyncWriteExt;

    fn settings(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let pairs: Vec<(String, String)> = pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        move |key| pairs.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone())
    }

    #[test]
    fn the_relay_is_off_until_a_mail_host_is_set() {
        assert_eq!(Relay::from_settings(settings(&[])), Ok(None));
    }

    #[test]
    fn starttls_on_587_is_the_default_and_tls_moves_to_465() {
        let relay = Relay::from_settings(settings(&[("MAIL_HOST", "smtp.example.com")]))
            .unwrap()
            .unwrap();
        assert_eq!(
            (relay.upstream.security, relay.upstream.port),
            (Security::StartTls, 587)
        );
        assert_eq!(relay.listen_port, DEFAULT_LISTEN_PORT);
        let relay = Relay::from_settings(settings(&[
            ("MAIL_HOST", "smtp.example.com"),
            ("MAIL_SECURITY", "tls"),
        ]))
        .unwrap()
        .unwrap();
        assert_eq!(
            (relay.upstream.security, relay.upstream.port),
            (Security::Tls, 465)
        );
    }

    #[test]
    fn cleartext_is_refused_for_a_mail_server_on_another_host() {
        let refused = Relay::from_settings(settings(&[
            ("MAIL_HOST", "smtp.example.com"),
            ("MAIL_SECURITY", "none"),
        ]));
        assert!(refused.unwrap_err().contains("cleartext"));
    }

    #[test]
    fn a_user_without_a_password_is_refused() {
        let refused = Relay::from_settings(settings(&[
            ("MAIL_HOST", "smtp.example.com"),
            ("MAIL_USER", "relay@example.com"),
        ]));
        assert!(refused.unwrap_err().contains("together"));
    }

    #[derive(Default, Debug)]
    struct Received {
        auth: String,
        commands: Vec<String>,
        body: Vec<u8>,
    }

    async fn upstream_on_loopback() -> (u16, tokio::task::JoinHandle<Received>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let task = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let (read, mut write) = stream.into_split();
            let mut read = BufReader::new(read);
            let mut received = Received::default();
            reply(&mut write, "220 upstream").await.unwrap();
            while let Some(line) = read_line(&mut read).await {
                let line = text(&line);
                let upper = line.to_ascii_uppercase();
                let answer = if upper.starts_with("EHLO") {
                    "250-upstream\r\n250 AUTH PLAIN"
                } else if upper.starts_with("AUTH") {
                    received.auth = line.clone();
                    "235 ok"
                } else if upper.starts_with("DATA") {
                    reply(&mut write, "354 go").await.unwrap();
                    received.body = message(&mut read, 1 << 20).await.unwrap().unwrap();
                    "250 queued"
                } else if upper.starts_with("QUIT") {
                    reply(&mut write, "221 bye").await.unwrap();
                    break;
                } else {
                    received.commands.push(line.clone());
                    "250 ok"
                };
                reply(&mut write, answer).await.unwrap();
            }
            received
        });
        (port, task)
    }

    struct Product {
        root: std::path::PathBuf,
        token: String,
    }

    impl Drop for Product {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    fn product_with_mail() -> (Products, Product) {
        let root = std::env::temp_dir()
            .join(format!("whelk-mail-{}", std::process::id()))
            .join(format!("{:?}", std::time::Instant::now()).replace(['.', ' '], ""));
        let dir = root.join("app");
        std::fs::create_dir_all(&dir).unwrap();
        let manifest = serde_json::json!({
            "name": "app",
            "service": { "image": format!("example/app@sha256:{}", "0".repeat(64)) },
            "mail": { "max_message_kb": 1 },
        });
        std::fs::write(dir.join("product.json"), manifest.to_string()).unwrap();
        let token = "ab".repeat(32);
        std::fs::write(dir.join("server.token"), &token).unwrap();
        let products = Products::new(
            Some(root.clone()),
            crate::products::Availability::Unavailable("test".into()),
            crate::products::Backoff::default(),
        );
        (products, Product { root, token })
    }

    async fn relay_for(products: Products, upstream_port: u16) -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let upstream = Upstream {
            host: "127.0.0.1".into(),
            port: upstream_port,
            security: Security::Plain,
            credentials: Some(("relay-user".into(), "relay-pass".into())),
        };
        tokio::spawn(serve(listener, products, Arc::new(upstream)));
        port
    }

    fn client(port: u16, user: &str, token: &str) -> AsyncSmtpTransport<Tokio1Executor> {
        AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous("127.0.0.1")
            .port(port)
            .tls(Tls::None)
            .credentials(Credentials::new(user.into(), token.into()))
            .build()
    }

    #[tokio::test]
    async fn a_product_sends_mail_through_the_upstream_with_no_smtp_settings_of_its_own() {
        let (upstream_port, upstream) = upstream_on_loopback().await;
        let (products, product) = product_with_mail();
        let relay_port = relay_for(products, upstream_port).await;
        let envelope = Envelope::new(
            Some("codes@example.com".parse().unwrap()),
            vec!["person@example.com".parse().unwrap()],
        )
        .unwrap();
        let body = b"Subject: Your code\r\n\r\n.leading dot\r\n123456\r\n";
        client(relay_port, "app", &product.token)
            .send_raw(&envelope, body)
            .await
            .unwrap();
        let received = upstream.await.unwrap();
        assert_eq!(received.body, body);
        let expected = base64_encode(b"\0relay-user\0relay-pass");
        assert_eq!(received.auth, format!("AUTH PLAIN {expected}"));
        assert!(received
            .commands
            .iter()
            .any(|c| c.contains("<codes@example.com>")));
        assert!(received
            .commands
            .iter()
            .any(|c| c.contains("<person@example.com>")));
    }

    fn base64_encode(bytes: &[u8]) -> String {
        whelk_core::codec::base64_encode(bytes, Alphabet::Standard)
    }

    #[tokio::test]
    async fn a_wrong_token_or_a_product_without_mail_is_refused() {
        let (products, product) = product_with_mail();
        let relay_port = relay_for(products, 9).await;
        let envelope = Envelope::new(None, vec!["person@example.com".parse().unwrap()]).unwrap();
        let wrong = client(relay_port, "app", &"cd".repeat(32))
            .send_raw(&envelope, b"x")
            .await
            .unwrap_err();
        assert!(wrong.is_permanent(), "{wrong}");
        let other = client(relay_port, "other", &product.token)
            .send_raw(&envelope, b"x")
            .await
            .unwrap_err();
        assert!(other.is_permanent(), "{other}");
    }

    #[tokio::test]
    async fn a_message_over_the_cap_is_refused_and_not_forwarded() {
        let (products, product) = product_with_mail();
        let relay_port = relay_for(products, 9).await;
        let envelope = Envelope::new(None, vec!["person@example.com".parse().unwrap()]).unwrap();
        let refused = client(relay_port, "app", &product.token)
            .send_raw(&envelope, &vec![b'a'; 2048])
            .await
            .unwrap_err();
        assert!(refused.to_string().contains("cap"), "{refused}");
    }

    #[tokio::test]
    async fn mail_before_authentication_is_refused() {
        let (products, _product) = product_with_mail();
        let relay_port = relay_for(products, 9).await;
        let stream = tokio::net::TcpStream::connect(("127.0.0.1", relay_port))
            .await
            .unwrap();
        let (read, mut write) = stream.into_split();
        let mut read = BufReader::new(read);
        read_line(&mut read).await.unwrap();
        write
            .write_all(b"MAIL FROM:<a@example.com>\r\n")
            .await
            .unwrap();
        assert!(text(&read_line(&mut read).await.unwrap()).starts_with("530"));
    }
}
