use std::collections::{BTreeMap, HashMap};
use std::future::Future;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use bytes::Bytes;
use http_body_util::combinators::BoxBody;
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::service::service_fn;
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::rt::{TokioIo, TokioTimer};
use instant_acme::{
    Account, AccountCredentials, AuthorizationStatus, BodyWrapper, BytesResponse, ChallengeType,
    HttpClient, Identifier, LetsEncrypt, NewAccount, NewOrder, OrderStatus, RetryPolicy,
};
use serde::{Deserialize, Serialize};
use tokio::net::{TcpListener, TcpStream};
use tokio_rustls::rustls;

use crate::lock::{LockRecover, RwLockRecover};
use crate::products::{ProductError, Products};

const ROUTES_FILE: &str = "routes.json";
const ACCOUNT_FILE: &str = "account.json";
const CERTS_DIR: &str = "certs";
const CHALLENGE_PATH: &str = "/.well-known/acme-challenge/";
const CLOUDFLARE_API: &str = "https://api.cloudflare.com/client/v4";
const RENEW_AFTER_SECS: u64 = 30 * 24 * 60 * 60;
const CHECK_EVERY: Duration = Duration::from_secs(60 * 60);
const DNS_SETTLE: Duration = Duration::from_secs(20);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const HEADER_READ_TIMEOUT: Duration = Duration::from_secs(30);
const HOP_HEADERS: [&str; 7] = [
    "connection",
    "keep-alive",
    "proxy-connection",
    "te",
    "trailer",
    "transfer-encoding",
    "upgrade",
];

type Body = BoxBody<Bytes, hyper::Error>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Challenge {
    #[serde(rename = "http-01")]
    Http01,
    #[serde(rename = "dns-01")]
    Dns01,
}

#[derive(Clone, Default)]
pub struct Config {
    pub challenge: Option<Challenge>,
    pub https_port: u16,
    pub http_port: u16,
    pub directory: String,
    pub email: Option<String>,
    pub cloudflare_token: Option<String>,
    pub cloudflare_api: String,
    pub dns_settle: Duration,
    pub dir: Option<PathBuf>,
    pub problem: Option<String>,
}

fn port(lookup: &impl Fn(&str) -> Option<String>, name: &str, default: u16) -> Result<u16, String> {
    match lookup(name).filter(|v| !v.trim().is_empty()) {
        None => Ok(default),
        Some(value) => value
            .trim()
            .parse::<u16>()
            .ok()
            .filter(|p| *p > 0)
            .ok_or_else(|| {
                format!("WHELK_SERVER_{name} is {value:?}. Write a port number from 1 to 65535.")
            }),
    }
}

impl Config {
    pub fn from_env() -> Config {
        let dir = crate::products::default_root().join(".ingress");
        Config::parse(crate::config::setting, dir)
    }

    pub fn parse(lookup: impl Fn(&str) -> Option<String>, dir: PathBuf) -> Config {
        let off = |problem: String| Config {
            dir: Some(dir.clone()),
            problem: Some(problem),
            ..Config::default()
        };
        let read = |name: &str| {
            lookup(name)
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty())
        };
        let challenge = match read("ACME_CHALLENGE").as_deref() {
            None => None,
            Some("http-01") => Some(Challenge::Http01),
            Some("dns-01") => Some(Challenge::Dns01),
            Some(other) => {
                return off(format!(
                    "WHELK_SERVER_ACME_CHALLENGE is {other:?}. Write http-01 when this server has a public port 80, or dns-01 to prove the name through the Cloudflare API."
                ))
            }
        };
        let directory = match read("ACME_DIRECTORY").as_deref() {
            None | Some("production") => LetsEncrypt::Production.url().to_string(),
            Some("staging") => LetsEncrypt::Staging.url().to_string(),
            Some(url) if url.starts_with("https://") => url.to_string(),
            Some(other) => {
                return off(format!(
                    "WHELK_SERVER_ACME_DIRECTORY is {other:?}. Write production, staging, or the https:// address of an ACME directory."
                ))
            }
        };
        let cloudflare_token = read("CLOUDFLARE_TOKEN");
        if challenge == Some(Challenge::Dns01) && cloudflare_token.is_none() {
            return off("dns-01 needs a Cloudflare API token. Set WHELK_SERVER_CLOUDFLARE_TOKEN to a token that may edit the DNS of the zone.".to_string());
        }
        let ports = port(&lookup, "INGRESS_PORT", 8443)
            .and_then(|https| port(&lookup, "INGRESS_HTTP_PORT", 80).map(|http| (https, http)));
        let (https_port, http_port) = match ports {
            Ok(ports) => ports,
            Err(why) => return off(why),
        };
        Config {
            challenge,
            https_port,
            http_port,
            directory,
            email: read("ACME_EMAIL"),
            cloudflare_token,
            cloudflare_api: CLOUDFLARE_API.to_string(),
            dns_settle: DNS_SETTLE,
            dir: Some(dir),
            problem: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Route {
    pub product: String,
    pub port: String,
}

#[derive(Serialize, Deserialize)]
struct Stored {
    directory: String,
    issued_at: u64,
    chain: String,
    key: String,
}

#[derive(Serialize, Deserialize)]
struct SavedAccount {
    directory: String,
    credentials: AccountCredentials,
}

#[derive(Debug, Default)]
struct Certs(RwLock<HashMap<String, (u64, Arc<rustls::sign::CertifiedKey>)>>);

impl rustls::server::ResolvesServerCert for Certs {
    fn resolve(
        &self,
        hello: rustls::server::ClientHello<'_>,
    ) -> Option<Arc<rustls::sign::CertifiedKey>> {
        let name = hello.server_name()?.to_ascii_lowercase();
        self.0.read_recover().get(&name).map(|(_, key)| key.clone())
    }
}

#[derive(Default)]
pub struct Ingress {
    config: Config,
    routes: Mutex<BTreeMap<String, Route>>,
    certs: Arc<Certs>,
    tokens: Mutex<HashMap<String, String>>,
    failures: Mutex<BTreeMap<String, String>>,
    wake: tokio::sync::Notify,
}

pub fn is_host(host: &str) -> bool {
    host.contains('.')
        && !host.ends_with('.')
        && host.len() <= 253
        && host
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '-' | '.'))
        && rustls::pki_types::DnsName::try_from(host).is_ok()
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn certified(stored: &Stored) -> Result<rustls::sign::CertifiedKey, String> {
    use rustls::pki_types::pem::PemObject;
    use rustls::pki_types::{CertificateDer, PrivateKeyDer};
    let chain = CertificateDer::pem_slice_iter(stored.chain.as_bytes())
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("the certificate chain is not PEM: {e}"))?;
    let key = PrivateKeyDer::from_pem_slice(stored.key.as_bytes())
        .map_err(|e| format!("the private key is not PEM: {e}"))?;
    rustls::sign::CertifiedKey::from_der(chain, key, &ring_provider())
        .map_err(|e| format!("the certificate does not match its key: {e}"))
}

/// The ring crypto provider that every TLS config in whelk-server uses.
///
/// rustls 0.23.48 deprecates `ring::default_provider` because ring has no
/// post-quantum key exchange. Moving to aws-lc-rs is a separate decision, so
/// this one function allows the deprecation and keeps today's behavior.
#[allow(deprecated)]
pub fn ring_provider() -> rustls::crypto::CryptoProvider {
    rustls::crypto::ring::default_provider()
}

fn write_private_dir(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

fn save(dir: &Path, file: &str, value: &impl Serialize) -> Result<(), String> {
    let text = serde_json::to_string_pretty(value).map_err(|e| e.to_string())?;
    write_private_dir(dir)
        .map_err(|e| format!("{} could not be made: {e}", dir.display()))
        .and_then(|_| whelk_core::secret_file::write_private_file(&dir.join(file), &text))
        .map_err(|why| format!("{why}. Check that this server's user can write there."))
}

impl Ingress {
    pub fn open(config: Config) -> Ingress {
        let ingress = Ingress {
            config,
            ..Ingress::default()
        };
        let Some(dir) = ingress.config.dir.clone() else {
            return ingress;
        };
        if let Ok(text) = std::fs::read_to_string(dir.join(ROUTES_FILE)) {
            match serde_json::from_str(&text) {
                Ok(routes) => *ingress.routes.lock_recover() = routes,
                Err(e) => crate::log_warn!(
                    "ingress: {} is not valid ({e}). No product is served over HTTPS until it is fixed or removed.",
                    dir.join(ROUTES_FILE).display()
                ),
            }
        }
        for host in ingress.routes.lock_recover().keys() {
            let path = dir.join(CERTS_DIR).join(format!("{host}.json"));
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            let loaded = serde_json::from_str::<Stored>(&text)
                .map_err(|e| e.to_string())
                .and_then(
                    |stored| match stored.directory == ingress.config.directory {
                        true => certified(&stored).map(|key| (stored.issued_at, key)),
                        false => Err(format!("it came from {}", stored.directory)),
                    },
                );
            match loaded {
                Ok((issued_at, key)) => {
                    ingress
                        .certs
                        .0
                        .write_recover()
                        .insert(host.clone(), (issued_at, Arc::new(key)));
                }
                Err(why) => crate::log_warn!(
                    "ingress: the certificate in {} was not loaded: {why}. The server asks for a new one.",
                    path.display()
                ),
            }
        }
        ingress
    }

    fn dir(&self) -> Result<&Path, ProductError> {
        self.config.dir.as_deref().ok_or_else(|| {
            ProductError::Unavailable("this server has no products directory configured.".into())
        })
    }

    pub fn route(&self, host: &str) -> Option<Route> {
        self.routes.lock_recover().get(host).cloned()
    }

    pub fn url(&self, host: &str) -> String {
        match self.config.https_port {
            443 => format!("https://{host}"),
            port => format!("https://{host}:{port}"),
        }
    }

    pub fn report(&self) -> serde_json::Value {
        let certs = self.certs.0.read_recover();
        let failures = self.failures.lock_recover();
        let routes: Vec<serde_json::Value> = self
            .routes
            .lock_recover()
            .iter()
            .map(|(host, route)| {
                serde_json::json!({
                    "host": host,
                    "product": route.product,
                    "port": route.port,
                    "url": self.url(host),
                    "issued_at": certs.get(host).map(|(at, _)| *at),
                    "problem": failures.get(host),
                })
            })
            .collect();
        serde_json::json!({
            "enabled": self.config.challenge.is_some(),
            "challenge": self.config.challenge,
            "https_port": self.config.https_port,
            "http_port": self.config.http_port,
            "directory": self.config.directory,
            "problem": self.config.problem,
            "routes": routes,
        })
    }

    pub fn add(&self, host: &str, route: Route, products: &Products) -> Result<(), ProductError> {
        if self.config.challenge.is_none() {
            return Err(ProductError::Unavailable(self.config.problem.clone().unwrap_or_else(|| {
                "HTTPS ingress is off. Set WHELK_SERVER_ACME_CHALLENGE to http-01 or dns-01, and restart the server.".into()
            })));
        }
        if !is_host(host) {
            return Err(ProductError::Invalid(format!(
                "{host:?} is not a usable name. Write a full lowercase DNS name that you control, such as scriptorium.example.com."
            )));
        }
        if products.endpoint(&route.product, &route.port).is_none() {
            return Err(ProductError::NotFound(format!(
                "no product {:?} with a port {:?} is on this server. List them with `whelk server product`.",
                route.product, route.port
            )));
        }
        let dir = self.dir()?;
        let mut routes = self.routes.lock_recover();
        let mut next = routes.clone();
        next.insert(host.to_string(), route);
        save(dir, ROUTES_FILE, &next).map_err(ProductError::Fault)?;
        *routes = next;
        drop(routes);
        self.wake.notify_one();
        Ok(())
    }

    pub fn remove(&self, host: &str) -> Result<(), ProductError> {
        let dir = self.dir()?;
        let mut routes = self.routes.lock_recover();
        if !routes.contains_key(host) {
            return Err(ProductError::NotFound(format!(
                "no product is served at {host:?}. List the names with `whelk server ingress`."
            )));
        }
        let mut next = routes.clone();
        next.remove(host);
        save(dir, ROUTES_FILE, &next).map_err(ProductError::Fault)?;
        *routes = next;
        drop(routes);
        self.certs.0.write_recover().remove(host);
        let _ = std::fs::remove_file(dir.join(CERTS_DIR).join(format!("{host}.json")));
        Ok(())
    }

    pub fn due(&self, now: u64) -> Vec<String> {
        let certs = self.certs.0.read_recover();
        self.routes
            .lock_recover()
            .keys()
            .filter(|host| {
                certs
                    .get(*host)
                    .is_none_or(|(at, _)| now.saturating_sub(*at) >= RENEW_AFTER_SECS)
            })
            .cloned()
            .collect()
    }

    pub async fn renew_due(
        &self,
        now: u64,
        client: &(dyn Fn() -> Box<dyn HttpClient> + Sync),
    ) -> Vec<(String, Result<(), String>)> {
        let mut outcomes = Vec::new();
        for host in self.due(now) {
            let outcome = self.issue(&host, now, client()).await;
            match &outcome {
                Ok(()) => {
                    crate::log_info!("ingress: a certificate for {host} is issued");
                    self.failures.lock_recover().remove(&host);
                }
                Err(why) => {
                    crate::log_warn!("ingress: no certificate for {host}: {why}");
                    self.failures
                        .lock_recover()
                        .insert(host.clone(), why.clone());
                }
            }
            outcomes.push((host, outcome));
        }
        outcomes
    }

    async fn account(&self, http: Box<dyn HttpClient>) -> Result<Account, String> {
        let dir = self.dir().map_err(|e| e.to_string())?;
        let saved = std::fs::read_to_string(dir.join(ACCOUNT_FILE))
            .ok()
            .and_then(|text| serde_json::from_str::<SavedAccount>(&text).ok())
            .filter(|saved| saved.directory == self.config.directory);
        if let Some(saved) = saved {
            return Account::builder_with_http(http)
                .from_credentials(saved.credentials)
                .await
                .map_err(|e| format!("the ACME account did not load: {e}"));
        }
        let contact: Vec<String> = self
            .config
            .email
            .iter()
            .map(|e| format!("mailto:{e}"))
            .collect();
        let contact: Vec<&str> = contact.iter().map(String::as_str).collect();
        let (account, credentials) = Account::builder_with_http(http)
            .create(
                &NewAccount {
                    contact: &contact,
                    terms_of_service_agreed: true,
                    only_return_existing: false,
                },
                self.config.directory.clone(),
                None,
            )
            .await
            .map_err(|e| {
                format!(
                    "{} refused a new ACME account: {e}. Check WHELK_SERVER_ACME_DIRECTORY and WHELK_SERVER_ACME_EMAIL.",
                    self.config.directory
                )
            })?;
        let saved = SavedAccount {
            directory: self.config.directory.clone(),
            credentials,
        };
        save(dir, ACCOUNT_FILE, &saved)?;
        Ok(account)
    }

    async fn issue(&self, host: &str, now: u64, http: Box<dyn HttpClient>) -> Result<(), String> {
        let challenge = self
            .config
            .challenge
            .ok_or_else(|| "HTTPS ingress is off.".to_string())?;
        let account = self.account(http).await?;
        let identifiers = [Identifier::Dns(host.to_string())];
        let mut order = account
            .new_order(&NewOrder::new(&identifiers))
            .await
            .map_err(|e| format!("the CA refused an order for {host}: {e}"))?;
        let mut tokens = Vec::new();
        let mut records = Vec::new();
        let proved = self
            .prove(&mut order, challenge, &mut tokens, &mut records)
            .await;
        for token in tokens {
            self.tokens.lock_recover().remove(&token);
        }
        for (zone, id) in records {
            if let Err(why) = self.cloudflare().remove(&zone, &id).await {
                crate::log_warn!("ingress: the TXT record for {host} was not removed: {why}. Remove it in Cloudflare.");
            }
        }
        proved?;
        let key = order
            .finalize()
            .await
            .map_err(|e| format!("the CA refused to finalize the order for {host}: {e}"))?;
        let chain = order
            .poll_certificate(&RetryPolicy::new().timeout(Duration::from_secs(120)))
            .await
            .map_err(|e| format!("the CA did not return a certificate for {host}: {e}"))?;
        let stored = Stored {
            directory: self.config.directory.clone(),
            issued_at: now,
            chain,
            key,
        };
        let certified = certified(&stored)?;
        save(
            &self.dir().map_err(|e| e.to_string())?.join(CERTS_DIR),
            &format!("{host}.json"),
            &stored,
        )?;
        self.certs
            .0
            .write_recover()
            .insert(host.to_string(), (now, Arc::new(certified)));
        Ok(())
    }

    async fn prove(
        &self,
        order: &mut instant_acme::Order,
        challenge: Challenge,
        tokens: &mut Vec<String>,
        records: &mut Vec<(String, String)>,
    ) -> Result<(), String> {
        let (kind, label) = match challenge {
            Challenge::Http01 => (ChallengeType::Http01, "http-01"),
            Challenge::Dns01 => (ChallengeType::Dns01, "dns-01"),
        };
        let mut authorizations = order.authorizations();
        while let Some(next) = authorizations.next().await {
            let mut authorization = next.map_err(|e| format!("the CA did not answer: {e}"))?;
            match authorization.status {
                AuthorizationStatus::Valid => continue,
                AuthorizationStatus::Pending => {}
                other => return Err(format!("the CA holds the name as {other:?}.")),
            }
            let name = authorization.identifier().to_string();
            let mut handle = authorization
                .challenge(kind.clone())
                .ok_or_else(|| format!("the CA offers no {label} challenge for {name}."))?;
            let proof = handle.key_authorization();
            match challenge {
                Challenge::Http01 => {
                    self.tokens
                        .lock_recover()
                        .insert(handle.token.clone(), proof.as_str().to_string());
                    tokens.push(handle.token.clone());
                }
                Challenge::Dns01 => {
                    records.push(self.cloudflare().add_txt(&name, &proof.dns_value()).await?);
                    tokio::time::sleep(self.config.dns_settle).await;
                }
            }
            handle
                .set_ready()
                .await
                .map_err(|e| format!("the CA refused the challenge for {name}: {e}"))?;
        }
        match order
            .poll_ready(&RetryPolicy::new().timeout(Duration::from_secs(120)))
            .await
        {
            Ok(OrderStatus::Ready) => Ok(()),
            Ok(status) => Err(format!(
                "the CA did not accept the proof ({status:?}). {}",
                match challenge {
                    Challenge::Http01 => format!(
                        "Check that port 80 of this name reaches WHELK_SERVER_INGRESS_HTTP_PORT ({}).",
                        self.config.http_port
                    ),
                    Challenge::Dns01 =>
                        "Check that the Cloudflare token may edit DNS in the zone of this name."
                            .to_string(),
                }
            )),
            Err(e) => Err(format!("the CA did not accept the proof: {e}")),
        }
    }

    fn cloudflare(&self) -> Cloudflare<'_> {
        Cloudflare {
            api: &self.config.cloudflare_api,
            token: self.config.cloudflare_token.as_deref().unwrap_or(""),
        }
    }

    pub async fn start(self: Arc<Self>, products: Products) {
        let Some(challenge) = self.config.challenge else {
            if let Some(problem) = &self.config.problem {
                crate::log_error!("ingress is off: {problem}");
            }
            return;
        };
        let https = format!("0.0.0.0:{}", self.config.https_port);
        match TcpListener::bind(&https).await {
            Ok(listener) => {
                tokio::spawn(self.clone().serve_https(listener, products));
            }
            Err(e) => crate::log_error!(
                "ingress: could not listen on {https}: {e}. Set WHELK_SERVER_INGRESS_PORT to a free port."
            ),
        }
        if challenge == Challenge::Http01 {
            let http = format!("0.0.0.0:{}", self.config.http_port);
            match TcpListener::bind(&http).await {
                Ok(listener) => {
                    tokio::spawn(self.clone().serve_http(listener));
                }
                Err(e) => crate::log_error!(
                    "ingress: could not listen on {http}: {e}. HTTP-01 needs port 80 to reach this server. Allow the bind, or forward port 80 to WHELK_SERVER_INGRESS_HTTP_PORT."
                ),
            }
        }
        tokio::spawn(async move {
            loop {
                self.renew_due(now(), &|| Box::new(Web) as Box<dyn HttpClient>)
                    .await;
                tokio::select! {
                    _ = tokio::time::sleep(CHECK_EVERY) => {}
                    _ = self.wake.notified() => {}
                }
            }
        });
    }

    pub async fn serve_https(self: Arc<Self>, listener: TcpListener, products: Products) {
        let mut config = rustls::ServerConfig::builder_with_provider(Arc::new(ring_provider()))
            .with_safe_default_protocol_versions()
            .expect("ring supports the default protocol versions")
            .with_no_client_auth()
            .with_cert_resolver(self.certs.clone());
        config.alpn_protocols = vec![b"http/1.1".to_vec()];
        let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(config));
        loop {
            let Ok((stream, peer)) = listener.accept().await else {
                tokio::time::sleep(Duration::from_millis(100)).await;
                continue;
            };
            let (acceptor, ingress, products) = (acceptor.clone(), self.clone(), products.clone());
            tokio::spawn(async move {
                let Ok(Ok(tls)) =
                    tokio::time::timeout(HEADER_READ_TIMEOUT, acceptor.accept(stream)).await
                else {
                    return;
                };
                let host = tls
                    .get_ref()
                    .1
                    .server_name()
                    .unwrap_or("")
                    .to_ascii_lowercase();
                let service = service_fn(move |req| {
                    let route = ingress.route(&host);
                    let (products, host) = (products.clone(), host.clone());
                    async move {
                        Ok::<_, hyper::Error>(forward(&products, route, &host, peer, req).await)
                    }
                });
                let _ = hyper::server::conn::http1::Builder::new()
                    .timer(TokioTimer::new())
                    .header_read_timeout(HEADER_READ_TIMEOUT)
                    .serve_connection(TokioIo::new(tls), service)
                    .await;
            });
        }
    }

    pub async fn serve_http(self: Arc<Self>, listener: TcpListener) {
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                tokio::time::sleep(Duration::from_millis(100)).await;
                continue;
            };
            let ingress = self.clone();
            tokio::spawn(async move {
                let service = service_fn(move |req| {
                    let answer = ingress.answer_http(&req);
                    async move { Ok::<_, hyper::Error>(answer) }
                });
                let _ = hyper::server::conn::http1::Builder::new()
                    .timer(TokioTimer::new())
                    .header_read_timeout(HEADER_READ_TIMEOUT)
                    .serve_connection(TokioIo::new(stream), service)
                    .await;
            });
        }
    }

    fn answer_http(&self, req: &Request<Incoming>) -> Response<Body> {
        let path = req.uri().path();
        if let Some(token) = path.strip_prefix(CHALLENGE_PATH) {
            return match self.tokens.lock_recover().get(token) {
                Some(proof) => text(StatusCode::OK, proof.clone()),
                None => text(StatusCode::NOT_FOUND, "no such challenge".into()),
            };
        }
        let host = req
            .headers()
            .get(hyper::header::HOST)
            .and_then(|h| h.to_str().ok())
            .map(|h| h.split(':').next().unwrap_or("").to_ascii_lowercase())
            .unwrap_or_default();
        if self.route(&host).is_none() {
            return text(
                StatusCode::NOT_FOUND,
                "no product is served at this name".into(),
            );
        }
        let query = req
            .uri()
            .query()
            .map(|q| format!("?{q}"))
            .unwrap_or_default();
        let mut response = text(StatusCode::PERMANENT_REDIRECT, String::new());
        if let Ok(location) = format!("{}{path}{query}", self.url(&host)).parse() {
            response
                .headers_mut()
                .insert(hyper::header::LOCATION, location);
        }
        response
    }
}

fn text(status: StatusCode, body: String) -> Response<Body> {
    let mut response = Response::new(
        Full::new(Bytes::from(body))
            .map_err(|never| match never {})
            .boxed(),
    );
    *response.status_mut() = status;
    response
}

async fn forward(
    products: &Products,
    route: Option<Route>,
    host: &str,
    peer: SocketAddr,
    mut req: Request<Incoming>,
) -> Response<Body> {
    let Some(route) = route else {
        return text(
            StatusCode::NOT_FOUND,
            format!("no product is served at {host}."),
        );
    };
    let Some((port, _)) = products.endpoint(&route.product, &route.port) else {
        return text(
            StatusCode::BAD_GATEWAY,
            format!(
                "the product {} has no port {} on this server.",
                route.product, route.port
            ),
        );
    };
    for name in HOP_HEADERS {
        req.headers_mut().remove(name);
    }
    let headers = req.headers_mut();
    for (name, value) in [
        ("x-forwarded-for", peer.ip().to_string()),
        ("x-forwarded-proto", "https".to_string()),
        ("x-forwarded-host", host.to_string()),
    ] {
        if let Ok(value) = value.parse() {
            headers.insert(name, value);
        }
    }
    let unanswered = || {
        text(
            StatusCode::BAD_GATEWAY,
            format!(
                "the product {} does not answer on its port. Check `whelk server product log {}`.",
                route.product, route.product
            ),
        )
    };
    let Ok(Ok(stream)) =
        tokio::time::timeout(CONNECT_TIMEOUT, TcpStream::connect(("127.0.0.1", port))).await
    else {
        return unanswered();
    };
    let Ok((mut sender, connection)) =
        hyper::client::conn::http1::handshake(TokioIo::new(stream)).await
    else {
        return unanswered();
    };
    tokio::spawn(connection);
    match sender.send_request(req).await {
        Ok(response) => response.map(BodyExt::boxed),
        Err(_) => unanswered(),
    }
}

pub struct Web;

impl HttpClient for Web {
    fn request(
        &self,
        req: Request<BodyWrapper<Bytes>>,
    ) -> Pin<Box<dyn Future<Output = Result<BytesResponse, instant_acme::Error>> + Send>> {
        Box::pin(async move {
            send(req)
                .await
                .map(BytesResponse::from)
                .map_err(|why| instant_acme::Error::Other(why.into()))
        })
    }
}

async fn send<B>(mut req: Request<B>) -> Result<Response<Incoming>, String>
where
    B: hyper::body::Body + Send + 'static,
    B::Data: Send,
    B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
{
    let uri = req.uri().clone();
    let host = uri.host().ok_or("the address has no host")?.to_string();
    let tls = uri.scheme_str() == Some("https");
    let port = uri.port_u16().unwrap_or(if tls { 443 } else { 80 });
    let authority = uri
        .authority()
        .map(|a| a.to_string())
        .unwrap_or_else(|| host.clone());
    *req.uri_mut() = uri
        .path_and_query()
        .map(|p| p.as_str())
        .unwrap_or("/")
        .parse()
        .map_err(|e| format!("unusable address: {e}"))?;
    if let (false, Ok(value)) = (
        req.headers().contains_key(hyper::header::HOST),
        authority.parse(),
    ) {
        req.headers_mut().insert(hyper::header::HOST, value);
    }
    let tcp = tokio::time::timeout(CONNECT_TIMEOUT, TcpStream::connect((host.as_str(), port)))
        .await
        .map_err(|_| format!("{host} did not answer in time"))?
        .map_err(|e| format!("{host} did not answer: {e}"))?;
    if !tls {
        return over(TokioIo::new(tcp), req).await;
    }
    let name = rustls::pki_types::ServerName::try_from(host.clone())
        .map_err(|_| format!("{host:?} is not a DNS name for TLS"))?;
    let stream = tokio_rustls::TlsConnector::from(crate::proxy::tls_config())
        .connect(name, tcp)
        .await
        .map_err(|e| format!("the TLS handshake with {host} failed: {e}"))?;
    over(TokioIo::new(stream), req).await
}

async fn over<I, B>(io: I, req: Request<B>) -> Result<Response<Incoming>, String>
where
    I: hyper::rt::Read + hyper::rt::Write + Unpin + Send + 'static,
    B: hyper::body::Body + Send + 'static,
    B::Data: Send,
    B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
{
    let (mut sender, connection) = hyper::client::conn::http1::handshake(io)
        .await
        .map_err(|e| e.to_string())?;
    tokio::spawn(connection);
    sender.send_request(req).await.map_err(|e| e.to_string())
}

struct Cloudflare<'a> {
    api: &'a str,
    token: &'a str,
}

impl Cloudflare<'_> {
    async fn call(
        &self,
        method: Method,
        path: &str,
        body: Option<serde_json::Value>,
    ) -> Result<serde_json::Value, String> {
        let request = Request::builder()
            .method(method)
            .uri(format!("{}{path}", self.api))
            .header("authorization", format!("Bearer {}", self.token))
            .header("content-type", "application/json")
            .body(Full::new(Bytes::from(
                body.map(|b| b.to_string()).unwrap_or_default(),
            )))
            .map_err(|e| e.to_string())?;
        let response = send(request).await?;
        let status = response.status();
        let bytes = response
            .into_body()
            .collect()
            .await
            .map_err(|e| format!("the Cloudflare API answer was cut: {e}"))?
            .to_bytes();
        let answer: serde_json::Value = serde_json::from_slice(&bytes).unwrap_or_default();
        if answer["success"] == true {
            return Ok(answer);
        }
        let messages: Vec<&str> = answer["errors"]
            .as_array()
            .map(|all| all.iter().filter_map(|e| e["message"].as_str()).collect())
            .unwrap_or_default();
        Err(format!(
            "the Cloudflare API answered {status}: {}. Check that WHELK_SERVER_CLOUDFLARE_TOKEN may edit DNS in this zone.",
            messages.join("; ")
        ))
    }

    async fn zone(&self, name: &str) -> Result<String, String> {
        let labels: Vec<&str> = name.split('.').collect();
        for start in 0..labels.len().saturating_sub(1) {
            let candidate = labels[start..].join(".");
            let answer = self
                .call(Method::GET, &format!("/zones?name={candidate}"), None)
                .await?;
            if let Some(id) = answer["result"][0]["id"].as_str() {
                return Ok(id.to_string());
            }
        }
        Err(format!(
            "no Cloudflare zone that the token can see holds {name}. Give the token access to the zone."
        ))
    }

    async fn add_txt(&self, name: &str, value: &str) -> Result<(String, String), String> {
        let zone = self.zone(name).await?;
        let answer = self
            .call(
                Method::POST,
                &format!("/zones/{zone}/dns_records"),
                Some(serde_json::json!({
                    "type": "TXT",
                    "name": format!("_acme-challenge.{name}"),
                    "content": format!("\"{value}\""),
                    "ttl": 60,
                })),
            )
            .await?;
        let id = answer["result"]["id"]
            .as_str()
            .ok_or("the Cloudflare API made a record and gave no id")?;
        Ok((zone, id.to_string()))
    }

    async fn remove(&self, zone: &str, id: &str) -> Result<(), String> {
        self.call(
            Method::DELETE,
            &format!("/zones/{zone}/dns_records/{id}"),
            None,
        )
        .await
        .map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::products::{Availability, Backoff};
    use std::sync::atomic::{AtomicUsize, Ordering};

    const HOST: &str = "app.example.test";
    const CF_TOKEN: &str = "cf-secret-token";
    const ACME: &str = "https://ca.test";

    struct Ca {
        issuer: rcgen::Issuer<'static, rcgen::KeyPair>,
        root: rustls::pki_types::CertificateDer<'static>,
        root_pem: String,
        http_port: u16,
        records: Records,
        host: Mutex<String>,
        valid: Mutex<bool>,
        chain: Mutex<Option<String>>,
        orders: AtomicUsize,
    }

    type Records = Arc<Mutex<Vec<(String, String, String)>>>;

    fn ca(http_port: u16, records: Records) -> Arc<Ca> {
        let key = rcgen::KeyPair::generate().unwrap();
        let mut params = rcgen::CertificateParams::new(Vec::<String>::new()).unwrap();
        params.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
        params
            .distinguished_name
            .push(rcgen::DnType::CommonName, "fake acme ca");
        let root = params.self_signed(&key).unwrap();
        Arc::new(Ca {
            root: root.der().clone(),
            root_pem: root.pem(),
            issuer: rcgen::Issuer::new(params, key),
            http_port,
            records,
            host: Mutex::new(String::new()),
            valid: Mutex::new(false),
            chain: Mutex::new(None),
            orders: AtomicUsize::new(0),
        })
    }

    impl Ca {
        fn order(&self) -> serde_json::Value {
            let chain = self.chain.lock_recover().is_some();
            let status = match (chain, *self.valid.lock_recover()) {
                (true, _) => "valid",
                (false, true) => "ready",
                _ => "pending",
            };
            serde_json::json!({
                "status": status,
                "identifiers": [{"type": "dns", "value": *self.host.lock_recover()}],
                "authorizations": [format!("{ACME}/authz")],
                "finalize": format!("{ACME}/finalize"),
                "certificate": chain.then(|| format!("{ACME}/cert")),
            })
        }

        fn challenge(&self, kind: &str) -> serde_json::Value {
            let status = if *self.valid.lock_recover() {
                "valid"
            } else {
                "pending"
            };
            serde_json::json!({"type": kind, "url": format!("{ACME}/challenge"), "token": "tok123", "status": status})
        }

        async fn validate(&self) -> bool {
            let host = self.host.lock_recover().clone();
            if self.http_port == 0 {
                return self
                    .records
                    .lock_recover()
                    .iter()
                    .any(|(_, name, content)| {
                        *name == format!("_acme-challenge.{host}") && content.len() > 2
                    });
            }
            let request = Request::get(format!(
                "http://127.0.0.1:{}{CHALLENGE_PATH}tok123",
                self.http_port
            ))
            .body(Full::new(Bytes::new()))
            .unwrap();
            let Ok(response) = send(request).await else {
                return false;
            };
            let body = response.into_body().collect().await.unwrap().to_bytes();
            String::from_utf8_lossy(&body).starts_with("tok123.")
        }

        async fn answer(&self, req: Request<BodyWrapper<Bytes>>) -> (StatusCode, String) {
            let path = req.uri().path().to_string();
            if path == "/dir" {
                let urls = serde_json::json!({"newNonce": format!("{ACME}/nonce"), "newAccount": format!("{ACME}/account"), "newOrder": format!("{ACME}/order")});
                return (StatusCode::OK, urls.to_string());
            }
            if req.method() == Method::HEAD {
                return (StatusCode::OK, String::new());
            }
            let body = req.into_body().collect().await.unwrap().to_bytes();
            let jws: serde_json::Value = serde_json::from_slice(&body).unwrap();
            let payload: serde_json::Value =
                whelk_core::signature::decode_base64_url(jws["payload"].as_str().unwrap_or(""))
                    .and_then(|bytes| serde_json::from_slice(&bytes).ok())
                    .unwrap_or_default();
            let created = StatusCode::CREATED;
            match path.as_str() {
                "/account" => (created, serde_json::json!({"status": "valid"}).to_string()),
                "/order" => {
                    *self.host.lock_recover() = payload["identifiers"][0]["value"]
                        .as_str()
                        .unwrap()
                        .to_string();
                    *self.valid.lock_recover() = false;
                    *self.chain.lock_recover() = None;
                    self.orders.fetch_add(1, Ordering::SeqCst);
                    (created, self.order().to_string())
                }
                "/authz" => {
                    let status = if *self.valid.lock_recover() {
                        "valid"
                    } else {
                        "pending"
                    };
                    let authz = serde_json::json!({
                        "identifier": {"type": "dns", "value": *self.host.lock_recover()},
                        "status": status,
                        "challenges": [self.challenge("http-01"), self.challenge("dns-01")],
                    });
                    (StatusCode::OK, authz.to_string())
                }
                "/challenge" => {
                    let valid = self.validate().await;
                    *self.valid.lock_recover() = valid;
                    let kind = if self.http_port == 0 {
                        "dns-01"
                    } else {
                        "http-01"
                    };
                    (StatusCode::OK, self.challenge(kind).to_string())
                }
                "/finalize" => {
                    let csr =
                        whelk_core::signature::decode_base64_url(payload["csr"].as_str().unwrap())
                            .unwrap();
                    let params =
                        rcgen::CertificateSigningRequestParams::from_der(&csr.into()).unwrap();
                    let leaf = params.signed_by(&self.issuer).unwrap();
                    *self.chain.lock_recover() = Some(format!("{}{}", leaf.pem(), self.root_pem));
                    (StatusCode::OK, self.order().to_string())
                }
                "/cert" => (
                    StatusCode::OK,
                    self.chain.lock_recover().clone().unwrap_or_default(),
                ),
                _ => (StatusCode::OK, self.order().to_string()),
            }
        }
    }

    struct Client(Arc<Ca>);

    impl HttpClient for Client {
        fn request(
            &self,
            req: Request<BodyWrapper<Bytes>>,
        ) -> Pin<Box<dyn Future<Output = Result<BytesResponse, instant_acme::Error>> + Send>>
        {
            let ca = self.0.clone();
            Box::pin(async move {
                let location = format!(
                    "{ACME}{}",
                    if req.uri().path() == "/order" {
                        "/order/1"
                    } else {
                        "/account/1"
                    }
                );
                let (status, body) = ca.answer(req).await;
                let response = Response::builder()
                    .status(status)
                    .header("replay-nonce", "nonce")
                    .header("location", location)
                    .body(Full::new(Bytes::from(body)))
                    .unwrap();
                Ok(BytesResponse::from(response))
            })
        }
    }

    async fn listen() -> (TcpListener, u16) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        (listener, port)
    }

    async fn serve<F, Fut>(listener: TcpListener, answer: F)
    where
        F: Fn(Request<Incoming>) -> Fut + Clone + Send + Sync + 'static,
        Fut: Future<Output = Response<Body>> + Send,
    {
        loop {
            let (stream, _) = listener.accept().await.unwrap();
            let answer = answer.clone();
            tokio::spawn(async move {
                let service = service_fn(move |req| {
                    let answer = answer.clone();
                    async move { Ok::<_, hyper::Error>(answer(req).await) }
                });
                let _ = hyper::server::conn::http1::Builder::new()
                    .serve_connection(TokioIo::new(stream), service)
                    .await;
            });
        }
    }

    async fn cloudflare(records: Records) -> u16 {
        let (listener, port) = listen().await;
        tokio::spawn(serve(listener, move |req: Request<Incoming>| {
            let records = records.clone();
            async move {
                let bearer = req
                    .headers()
                    .get("authorization")
                    .and_then(|v| v.to_str().ok())
                    == Some(&format!("Bearer {CF_TOKEN}"));
                let (method, path) = (req.method().clone(), req.uri().to_string());
                let body = req.into_body().collect().await.unwrap().to_bytes();
                let answer = match (method, path.as_str()) {
                    _ if !bearer => {
                        serde_json::json!({"success": false, "errors": [{"message": "Invalid API Token"}]})
                    }
                    (Method::GET, "/zones?name=example.test") => {
                        serde_json::json!({"success": true, "result": [{"id": "zone1"}]})
                    }
                    (Method::GET, _) => serde_json::json!({"success": true, "result": []}),
                    (Method::POST, "/zones/zone1/dns_records") => {
                        let record: serde_json::Value = serde_json::from_slice(&body).unwrap();
                        let mut all = records.lock_recover();
                        let id = format!("rec{}", all.len());
                        all.push((
                            id.clone(),
                            record["name"].as_str().unwrap().into(),
                            record["content"].as_str().unwrap().into(),
                        ));
                        serde_json::json!({"success": true, "result": {"id": id}})
                    }
                    (Method::DELETE, path) => {
                        records
                            .lock_recover()
                            .retain(|(id, _, _)| !path.ends_with(&format!("/{id}")));
                        serde_json::json!({"success": true, "result": {}})
                    }
                    _ => serde_json::json!({"success": false, "errors": []}),
                };
                text(StatusCode::OK, answer.to_string())
            }
        }));
        port
    }

    fn scratch() -> PathBuf {
        static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "whelk-ingress-{}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
            COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    async fn product(root: &Path) -> Products {
        let (listener, port) = listen().await;
        tokio::spawn(serve(listener, |req: Request<Incoming>| async move {
            let proto = req
                .headers()
                .get("x-forwarded-proto")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("")
                .to_string();
            text(
                StatusCode::OK,
                format!("{} from app over {proto}", req.uri().path()),
            )
        }));
        let digest = "0".repeat(64);
        let manifest = format!(
            r#"{{"name":"app","service":{{"image":"ghcr.io/example/app@sha256:{digest}","ports":[{{"name":"web","container":7420,"host":{port}}}]}}}}"#
        );
        std::fs::create_dir_all(root.join("app")).unwrap();
        std::fs::write(root.join("app/product.json"), manifest).unwrap();
        Products::new(
            Some(root.to_path_buf()),
            Availability::Unavailable("test".into()),
            Backoff::default(),
        )
    }

    fn config(dir: &Path, challenge: Challenge, cloudflare_api: String) -> Config {
        Config {
            challenge: Some(challenge),
            https_port: 8443,
            http_port: 80,
            directory: format!("{ACME}/dir"),
            email: Some("ops@example.test".into()),
            cloudflare_token: Some(CF_TOKEN.into()),
            cloudflare_api,
            dns_settle: Duration::ZERO,
            dir: Some(dir.join(".ingress")),
            problem: None,
        }
    }

    async fn fetch(
        port: u16,
        root: &rustls::pki_types::CertificateDer<'static>,
        path: &str,
    ) -> String {
        let mut roots = rustls::RootCertStore::empty();
        roots.add(root.clone()).unwrap();
        let config = rustls::ClientConfig::builder_with_provider(Arc::new(ring_provider()))
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_root_certificates(roots)
            .with_no_client_auth();
        let tcp = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        let name = rustls::pki_types::ServerName::try_from(HOST).unwrap();
        let tls = tokio_rustls::TlsConnector::from(Arc::new(config))
            .connect(name, tcp)
            .await
            .unwrap();
        let request = Request::get(path)
            .header("host", HOST)
            .body(Full::new(Bytes::new()))
            .unwrap();
        let response = over(TokioIo::new(tls), request).await.unwrap();
        let body = response.into_body().collect().await.unwrap().to_bytes();
        String::from_utf8_lossy(&body).into_owned()
    }

    #[test]
    fn ingress_is_off_until_the_operator_picks_a_challenge() {
        let dir = PathBuf::from("/x");
        let from = |pairs: &'static [(&'static str, &'static str)]| {
            Config::parse(
                move |name| {
                    pairs
                        .iter()
                        .find(|(n, _)| *n == name)
                        .map(|(_, v)| v.to_string())
                },
                dir.clone(),
            )
        };
        let off = from(&[]);
        assert!(off.challenge.is_none() && off.problem.is_none());
        let staging = from(&[("ACME_CHALLENGE", "http-01"), ("ACME_DIRECTORY", "staging")]);
        assert_eq!(staging.challenge, Some(Challenge::Http01));
        assert_eq!(staging.directory, LetsEncrypt::Staging.url());
        assert_eq!((staging.https_port, staging.http_port), (8443, 80));
        assert!(from(&[("ACME_CHALLENGE", "dns-01")])
            .problem
            .unwrap()
            .contains("WHELK_SERVER_CLOUDFLARE_TOKEN"));
        assert!(from(&[("ACME_CHALLENGE", "tls-alpn-01")])
            .problem
            .unwrap()
            .contains("http-01"));
        assert!(from(&[
            ("ACME_CHALLENGE", "http-01"),
            ("ACME_DIRECTORY", "http://ca")
        ])
        .problem
        .is_some());
        assert!(
            from(&[("ACME_CHALLENGE", "http-01"), ("INGRESS_PORT", "0")])
                .problem
                .unwrap()
                .contains("INGRESS_PORT")
        );
    }

    #[test]
    fn a_name_must_be_a_full_lowercase_dns_name() {
        assert!(is_host("scriptorium.example.com"));
        for bad in [
            "localhost",
            "Scriptorium.example.com",
            "*.example.com",
            "a..b",
            "a.b.",
            "-a.b",
            "a b.c",
        ] {
            assert!(!is_host(bad), "{bad}");
        }
    }

    #[tokio::test]
    async fn http_01_issues_a_certificate_and_serves_the_product_over_https() {
        let dir = scratch();
        let products = product(&dir).await;
        let ingress = Arc::new(Ingress::open(config(
            &dir,
            Challenge::Http01,
            String::new(),
        )));
        let refused = ingress.add(
            HOST,
            Route {
                product: "app".into(),
                port: "mcp".into(),
            },
            &products,
        );
        assert!(matches!(refused, Err(ProductError::NotFound(_))));
        ingress
            .add(
                HOST,
                Route {
                    product: "app".into(),
                    port: "web".into(),
                },
                &products,
            )
            .unwrap();

        let (http, http_port) = listen().await;
        tokio::spawn(ingress.clone().serve_http(http));
        let ca = ca(http_port, Records::default());
        let client = ca.clone();
        let outcome = ingress
            .renew_due(1_000, &move || Box::new(Client(client.clone())))
            .await;
        assert_eq!(outcome, [(HOST.to_string(), Ok(()))]);
        assert!(
            ingress.tokens.lock_recover().is_empty(),
            "a used challenge token is forgotten"
        );

        let (https, https_port) = listen().await;
        tokio::spawn(ingress.clone().serve_https(https, products.clone()));
        assert_eq!(
            fetch(https_port, &ca.root, "/mcp").await,
            "/mcp from app over https"
        );

        let stored = dir.join(".ingress/certs").join(format!("{HOST}.json"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for file in [&stored, &dir.join(".ingress/account.json")] {
                assert_eq!(
                    std::fs::metadata(file).unwrap().permissions().mode() & 0o777,
                    0o600
                );
            }
        }
        let report = ingress.report();
        assert_eq!(report["challenge"], "http-01");
        let report = report.to_string();
        assert!(
            report.contains(&format!("https://{HOST}:8443")) && !report.contains("PRIVATE KEY")
        );

        let again = Ingress::open(config(&dir, Challenge::Http01, String::new()));
        assert!(
            again.due(1_000 + 60).is_empty(),
            "a stored certificate loads with the server"
        );
        assert_eq!(again.due(1_000 + RENEW_AFTER_SECS), [HOST.to_string()]);
        let mut production = config(&dir, Challenge::Http01, String::new());
        production.directory = "https://other-ca.test/dir".into();
        assert_eq!(
            Ingress::open(production).due(1_000 + 60),
            [HOST.to_string()],
            "a certificate from another directory is asked for again"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn dns_01_proves_the_name_through_cloudflare_and_renews_before_expiry() {
        let dir = scratch();
        let products = product(&dir).await;
        let records = Records::default();
        let api = format!("http://127.0.0.1:{}", cloudflare(records.clone()).await);
        let ingress = Ingress::open(config(&dir, Challenge::Dns01, api.clone()));
        ingress
            .add(
                HOST,
                Route {
                    product: "app".into(),
                    port: "web".into(),
                },
                &products,
            )
            .unwrap();
        let ca = ca(0, records.clone());
        let client = ca.clone();
        let factory = move || Box::new(Client(client.clone())) as Box<dyn HttpClient>;

        assert_eq!(
            ingress.renew_due(1_000, &factory).await,
            [(HOST.to_string(), Ok(()))]
        );
        assert!(
            records.lock_recover().is_empty(),
            "the TXT record is removed after the proof"
        );
        assert!(ingress.renew_due(1_000 + 86_400, &factory).await.is_empty());
        assert_eq!(ca.orders.load(Ordering::SeqCst), 1);
        assert_eq!(
            ingress
                .renew_due(1_000 + RENEW_AFTER_SECS, &factory)
                .await
                .len(),
            1
        );
        assert_eq!(
            ca.orders.load(Ordering::SeqCst),
            2,
            "a certificate 30 days old is renewed"
        );

        let mut wrong = config(&dir, Challenge::Dns01, api);
        wrong.cloudflare_token = Some("not-the-token".into());
        let refused = Ingress::open(wrong)
            .renew_due(1_000 + 2 * RENEW_AFTER_SECS, &factory)
            .await;
        let why = refused[0].1.clone().unwrap_err();
        assert!(
            why.contains("Invalid API Token") && !why.contains("not-the-token"),
            "{why}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn port_80_answers_a_challenge_and_sends_everything_else_to_https() {
        let dir = scratch();
        let products = product(&dir).await;
        let ingress = Arc::new(Ingress::open(config(
            &dir,
            Challenge::Http01,
            String::new(),
        )));
        ingress
            .add(
                HOST,
                Route {
                    product: "app".into(),
                    port: "web".into(),
                },
                &products,
            )
            .unwrap();
        ingress
            .tokens
            .lock_recover()
            .insert("t1".into(), "t1.thumb".into());
        let (http, port) = listen().await;
        tokio::spawn(ingress.clone().serve_http(http));
        let get = |path: &str, host: &str| {
            Request::get(format!("http://127.0.0.1:{port}{path}"))
                .header("host", host)
                .body(Full::new(Bytes::new()))
                .unwrap()
        };
        let proof = send(get("/.well-known/acme-challenge/t1", HOST))
            .await
            .unwrap();
        assert_eq!(
            proof.into_body().collect().await.unwrap().to_bytes(),
            "t1.thumb"
        );
        let moved = send(get("/a?b=1", HOST)).await.unwrap();
        assert_eq!(moved.status(), StatusCode::PERMANENT_REDIRECT);
        assert_eq!(
            moved.headers()["location"],
            format!("https://{HOST}:8443/a?b=1")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
