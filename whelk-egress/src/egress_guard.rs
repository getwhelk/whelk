use std::net::{IpAddr, SocketAddr, ToSocketAddrs};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostPolicy {
    NoHost,
    Declared(Vec<String>),
    Configured,
    CallerNamed,
    Unknown,
}

impl HostPolicy {
    pub fn admits(&self, host: &str) -> bool {
        match self {
            HostPolicy::NoHost | HostPolicy::Unknown => false,
            HostPolicy::Configured | HostPolicy::CallerNamed => true,
            HostPolicy::Declared(hosts) => {
                let host = host.trim_end_matches('.').to_ascii_lowercase();
                hosts.iter().any(|declared| {
                    let declared = declared.trim_end_matches('.').to_ascii_lowercase();
                    match declared.strip_prefix("*.") {
                        Some(suffix) => {
                            host.len() > suffix.len() + 1 && host.ends_with(&format!(".{suffix}"))
                        }
                        None => host == declared,
                    }
                })
            }
        }
    }

    pub fn refusal(&self, host: &str) -> String {
        match self {
            HostPolicy::NoHost => {
                format!("this connector reaches no host, and something asked it for `{host}`.")
            }
            HostPolicy::Unknown => {
                format!("this connector did not declare where it may reach, and something asked it for `{host}`.")
            }
            HostPolicy::Declared(hosts) => format!(
                "this connector may reach {}, and something asked it for `{host}`.",
                hosts.join(", ")
            ),
            HostPolicy::Configured | HostPolicy::CallerNamed => {
                format!("`{host}` was refused.")
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub host: String,
    pub port: u16,
}

pub fn parse_http_url(url: &str) -> Result<Target, String> {
    let reject = |why: &str| format!("won't connect to `{url}`: {why}");
    let (scheme, rest) = url
        .split_once("://")
        .ok_or_else(|| reject("not an http(s) URL"))?;
    let default_port = match scheme.to_ascii_lowercase().as_str() {
        "http" => 80,
        "https" => 443,
        _ => return Err(reject("only http and https are allowed")),
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.contains('@') {
        return Err(reject("embedded credentials aren't allowed"));
    }
    if authority.is_empty() {
        return Err(reject("missing host"));
    }
    let (host, port) = if let Some(after) = authority.strip_prefix('[') {
        let (h, tail) = after
            .split_once(']')
            .ok_or_else(|| reject("malformed IPv6 host"))?;
        let port = match tail.strip_prefix(':') {
            Some(p) => p.parse().map_err(|_| reject("bad port"))?,
            None if tail.is_empty() => default_port,
            None => return Err(reject("malformed IPv6 authority")),
        };
        (h.to_string(), port)
    } else {
        match authority.rsplit_once(':') {
            Some((h, p)) => (h.to_string(), p.parse().map_err(|_| reject("bad port"))?),
            None => (authority.to_string(), default_port),
        }
    };
    if host.is_empty() {
        return Err(reject("missing host"));
    }
    Ok(Target { host, port })
}

pub fn parse_authority(authority: &str) -> Result<Target, String> {
    let reject = |why: &str| format!("won't connect to `{authority}`: {why}");
    if authority.contains('@') {
        return Err(reject("embedded credentials aren't allowed"));
    }
    let (host, port) = if let Some(after) = authority.strip_prefix('[') {
        let (h, tail) = after
            .split_once(']')
            .ok_or_else(|| reject("malformed IPv6 host"))?;
        let p = tail
            .strip_prefix(':')
            .ok_or_else(|| reject("missing port"))?;
        (h.to_string(), p.parse().map_err(|_| reject("bad port"))?)
    } else {
        let (h, p) = authority
            .rsplit_once(':')
            .ok_or_else(|| reject("missing port"))?;
        (h.to_string(), p.parse().map_err(|_| reject("bad port"))?)
    };
    if host.is_empty() {
        return Err(reject("missing host"));
    }
    Ok(Target { host, port })
}

pub fn validated_addr(host: &str, port: u16) -> Result<SocketAddr, String> {
    let addrs: Vec<SocketAddr> = (host, port)
        .to_socket_addrs()
        .map_err(|e| format!("couldn't resolve `{host}`: {e}"))?
        .collect();
    if addrs.is_empty() {
        return Err(format!("`{host}` didn't resolve to any address"));
    }
    for sa in &addrs {
        if ip_is_blocked(sa.ip()) {
            return Err(format!(
                "refusing `{host}`: it resolves to a private/loopback/link-local \
                 address ({}) — the hub only reaches public hosts.",
                sa.ip()
            ));
        }
    }
    Ok(addrs[0])
}

pub fn url_is_off_perimeter(url: &str) -> bool {
    let normalized = if url.contains("://") {
        url.to_string()
    } else {
        format!("http://{url}")
    };
    let Ok(target) = parse_http_url(&normalized) else {
        return true;
    };
    let host = target.host.trim_matches(['[', ']']).to_ascii_lowercase();
    if let Ok(ip) = host.parse::<IpAddr>() {
        return !ip_is_blocked(ip);
    }
    if host == "localhost" {
        return false;
    }
    !(host.ends_with(".local")
        || host.ends_with(".internal")
        || host.ends_with(".localhost")
        || host.ends_with(".ts.net")
        || !host.contains('.'))
}

pub fn operator_addrs(host: &str, port: u16) -> Result<Vec<SocketAddr>, String> {
    let bare = host.trim_matches(['[', ']']);
    if let Some(literal) = operator_literal(host, bare, port) {
        return literal;
    }
    let addrs: Vec<SocketAddr> = (bare, port)
        .to_socket_addrs()
        .map_err(|e| operator_unresolved(host, e))?
        .collect();
    operator_pin(host, &addrs)
}

#[cfg(feature = "async-resolve")]
pub async fn operator_addrs_async(host: &str, port: u16) -> Result<Vec<SocketAddr>, String> {
    let bare = host.trim_matches(['[', ']']);
    if let Some(literal) = operator_literal(host, bare, port) {
        return literal;
    }
    let addrs: Vec<SocketAddr> = tokio::net::lookup_host((bare, port))
        .await
        .map_err(|e| operator_unresolved(host, e))?
        .collect();
    operator_pin(host, &addrs)
}

fn operator_literal(host: &str, bare: &str, port: u16) -> Option<Result<Vec<SocketAddr>, String>> {
    let ip = bare.parse::<IpAddr>().ok()?;
    Some(match operator_refuses_ip(ip) {
        true => Err(operator_refusal(host, ip)),
        false => Ok(vec![SocketAddr::new(ip, port)]),
    })
}

fn operator_unresolved(host: &str, e: std::io::Error) -> String {
    format!(
        "couldn't resolve operator endpoint `{host}`: {e}. Check the hostname in the \
         connector's configuration."
    )
}

fn operator_pin(host: &str, addrs: &[SocketAddr]) -> Result<Vec<SocketAddr>, String> {
    if let Some(refused) = addrs.iter().find(|sa| operator_refuses_ip(sa.ip())) {
        return Err(operator_refusal(host, refused.ip()));
    }
    if addrs.is_empty() {
        return Err(format!(
            "operator endpoint `{host}` didn't resolve to any address. Check the hostname in \
             the connector's configuration."
        ));
    }
    Ok(addrs.to_vec())
}

fn operator_refusal(host: &str, ip: IpAddr) -> String {
    format!(
        "refusing operator endpoint `{host}`: it reaches {ip}, a cloud-metadata or unroutable \
         address, not a host an operator serves on. Use a loopback, LAN, or tailnet address."
    )
}

pub fn curl_guard_args(url: &str) -> Result<Vec<String>, String> {
    let target = parse_http_url(url)?;
    let addrs = operator_addrs(&target.host, target.port)?;
    let mut args = vec!["-q".to_string(), "--noproxy".to_string(), "*".to_string()];
    if target.host.parse::<IpAddr>().is_err() {
        let pinned: Vec<String> = addrs
            .iter()
            .map(|sa| match sa.ip() {
                IpAddr::V4(v4) => v4.to_string(),
                IpAddr::V6(v6) => format!("[{v6}]"),
            })
            .collect();
        args.push("--resolve".to_string());
        args.push(format!(
            "{}:{}:{}",
            target.host,
            target.port,
            pinned.join(",")
        ));
    }
    Ok(args)
}

fn operator_refuses_ip(ip: IpAddr) -> bool {
    if is_metadata(ip) {
        return true;
    }
    if operator_allows_ip(ip) {
        return false;
    }
    if let IpAddr::V6(v6) = ip {
        if let Some(v4) = v6.to_ipv4_mapped() {
            return operator_refuses_ip(IpAddr::V4(v4));
        }
    }
    ip_is_blocked(ip)
}

fn operator_allows_ip(ip: IpAddr) -> bool {
    whelk_perimeter::is_operator_perimeter(ip)
}

pub fn is_operator_local(ip: IpAddr) -> bool {
    if operator_allows_ip(ip) {
        return true;
    }
    if let IpAddr::V6(v6) = ip {
        if let Some(v4) = v6.to_ipv4_mapped() {
            return operator_allows_ip(IpAddr::V4(v4));
        }
    }
    false
}

fn is_metadata(ip: IpAddr) -> bool {
    whelk_perimeter::is_metadata(ip)
}

pub fn ip_is_blocked(ip: IpAddr) -> bool {
    whelk_perimeter::is_off_limits_target(ip)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{Ipv4Addr, Ipv6Addr};

    #[test]
    fn parses_http_url_host_and_port() {
        assert_eq!(
            parse_http_url("https://example.com/a?q=1").unwrap(),
            Target {
                host: "example.com".into(),
                port: 443
            }
        );
        assert_eq!(
            parse_http_url("http://example.com:8080/").unwrap(),
            Target {
                host: "example.com".into(),
                port: 8080
            }
        );
        assert_eq!(
            parse_http_url("http://[::1]:9000/").unwrap(),
            Target {
                host: "::1".into(),
                port: 9000
            }
        );
    }

    #[test]
    fn rejects_non_http_and_credentials() {
        assert!(parse_http_url("file:///etc/passwd").is_err());
        assert!(parse_http_url("gopher://x/").is_err());
        assert!(parse_http_url("https://user:pw@example.com/").is_err());
        assert!(parse_http_url("no-scheme").is_err());
    }

    #[test]
    fn parses_connect_authority() {
        assert_eq!(
            parse_authority("example.com:443").unwrap(),
            Target {
                host: "example.com".into(),
                port: 443
            }
        );
        assert_eq!(
            parse_authority("[2606:4700::1]:443").unwrap(),
            Target {
                host: "2606:4700::1".into(),
                port: 443
            }
        );
        assert!(parse_authority("example.com").is_err());
    }

    #[test]
    fn blocks_private_and_special_v4() {
        for ip in [
            Ipv4Addr::new(127, 0, 0, 1),
            Ipv4Addr::new(10, 0, 0, 5),
            Ipv4Addr::new(192, 168, 1, 1),
            Ipv4Addr::new(172, 16, 0, 1),
            Ipv4Addr::new(169, 254, 169, 254),
            Ipv4Addr::new(100, 64, 0, 1),
            Ipv4Addr::new(0, 0, 0, 0),
        ] {
            assert!(ip_is_blocked(IpAddr::V4(ip)), "{ip} should be blocked");
        }
    }

    #[test]
    fn blocks_private_v6_allows_public() {
        assert!(ip_is_blocked(IpAddr::V6(Ipv6Addr::LOCALHOST)));
        assert!(ip_is_blocked(IpAddr::V6("fd00::1".parse().unwrap())));
        assert!(ip_is_blocked(IpAddr::V6("fe80::1".parse().unwrap())));
        assert!(ip_is_blocked(IpAddr::V6(
            "::ffff:127.0.0.1".parse().unwrap()
        )));
        assert!(ip_is_blocked(IpAddr::V6("::127.0.0.1".parse().unwrap())));
        assert!(ip_is_blocked(IpAddr::V6("::a9fe:a9fe".parse().unwrap())));
        assert!(ip_is_blocked(IpAddr::V6(
            "64:ff9b::7f00:1".parse().unwrap()
        )));
        assert!(ip_is_blocked(IpAddr::V6("64:ff9b::a00:5".parse().unwrap())));
        assert!(ip_is_blocked(IpAddr::V6("2002:7f00:1::".parse().unwrap())));
        assert!(ip_is_blocked(IpAddr::V6("2002:a00:5::1".parse().unwrap())));
        assert!(ip_is_blocked(IpAddr::V6(
            "fe80::5efe:a9fe:a9fe".parse().unwrap()
        )));
        assert!(ip_is_blocked(IpAddr::V6("::5efe:7f00:1".parse().unwrap())));
        assert!(ip_is_blocked(IpAddr::V6(
            "fe80::5efe:5db8:d822".parse().unwrap()
        )));
        assert!(!ip_is_blocked(IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34))));
        assert!(!ip_is_blocked(IpAddr::V6("2606:4700::1".parse().unwrap())));
        assert!(!ip_is_blocked(IpAddr::V6(
            "2002:5db8:d822::1".parse().unwrap()
        )));
    }

    #[test]
    fn validated_addr_refuses_loopback() {
        assert!(validated_addr("127.0.0.1", 8080).is_err());
        assert!(validated_addr("localhost", 80).is_err());
    }

    #[test]
    fn operator_addrs_allow_loopback_lan_and_tailnet_literals() {
        for host in [
            "127.0.0.1",
            "192.168.1.9",
            "10.0.0.4",
            "172.16.0.1",
            "100.100.100.100",
            "::1",
            "[::1]",
            "fd00::1",
            "::ffff:192.168.1.5",
            "93.184.216.34",
        ] {
            let addrs = operator_addrs(host, 8080).unwrap();
            assert_eq!(addrs.len(), 1, "{host}");
            assert_eq!(addrs[0].port(), 8080, "{host}");
        }
    }

    #[test]
    fn operator_addrs_refuse_every_metadata_and_linklocal_literal() {
        for host in [
            "169.254.169.254",
            "100.100.100.200",
            "192.0.0.192",
            "fd00:ec2::254",
            "fd20:ce::254",
            "::ffff:169.254.169.254",
            "fe80::1",
            "0.0.0.0",
            "::",
        ] {
            assert!(operator_addrs(host, 80).is_err(), "{host} must be refused");
        }
    }

    #[test]
    fn is_operator_local_marks_loopback_lan_and_tailnet_but_not_a_public_host() {
        for local in ["127.0.0.1", "10.0.0.5", "192.168.1.9", "100.64.0.1", "::1"] {
            assert!(
                is_operator_local(local.parse().unwrap()),
                "{local} is operator-local"
            );
        }
        for public in ["1.1.1.1", "93.184.216.34", "2606:4700::1"] {
            assert!(
                !is_operator_local(public.parse().unwrap()),
                "{public} is a third party, not operator-local"
            );
        }
    }

    #[test]
    fn operator_addrs_pin_every_address_localhost_resolves_to() {
        let addrs = operator_addrs("localhost", 8080).unwrap();
        assert!(!addrs.is_empty());
        assert!(addrs
            .iter()
            .all(|sa| sa.ip().is_loopback() && sa.port() == 8080));
    }

    #[test]
    fn operator_pin_refuses_a_perimeter_name_that_resolves_to_metadata() {
        let metadata: SocketAddr = "169.254.169.254:80".parse().unwrap();
        assert!(
            operator_pin("metadata.google.internal", &[metadata]).is_err(),
            "a trusted-looking suffix does not make the metadata address reachable"
        );
    }

    #[test]
    fn operator_pin_refuses_when_any_answer_is_metadata() {
        let answers: Vec<SocketAddr> = vec![
            "93.184.216.34:443".parse().unwrap(),
            "169.254.169.254:443".parse().unwrap(),
        ];
        assert!(operator_pin("mixed.example.com", &answers).is_err());
    }

    #[test]
    fn operator_pin_refuses_an_empty_answer() {
        assert!(operator_pin("nothing.example.com", &[]).is_err());
    }

    #[test]
    fn operator_pin_keeps_every_lan_and_tailnet_answer() {
        let answers: Vec<SocketAddr> = vec![
            "[::1]:11434".parse().unwrap(),
            "127.0.0.1:11434".parse().unwrap(),
            "100.101.2.3:11434".parse().unwrap(),
            "192.168.1.20:11434".parse().unwrap(),
        ];
        assert_eq!(operator_pin("mixed.local", &answers).unwrap(), answers);
    }

    #[test]
    fn curl_guard_args_pin_every_address_and_ignore_curlrc_and_proxies() {
        let args = curl_guard_args("http://localhost:8080/embeddings").unwrap();
        assert_eq!(&args[..3], ["-q", "--noproxy", "*"]);
        assert_eq!(args[3], "--resolve");
        assert!(args[4].starts_with("localhost:8080:"), "{}", args[4]);
        assert!(
            args[4].contains("127.0.0.1"),
            "an IPv4-only local server stays reachable: {}",
            args[4]
        );
        assert!(curl_guard_args("http://169.254.169.254/latest/").is_err());
        assert_eq!(
            curl_guard_args("http://192.168.1.9:11434/").unwrap(),
            ["-q", "--noproxy", "*"]
        );
    }

    #[test]
    fn nothing_is_admitted_by_an_empty_declaration() {
        let policy = HostPolicy::Declared(vec![]);
        assert!(!policy.admits("api.github.com"));
        assert!(!policy.admits("localhost"));
    }

    #[test]
    fn a_declared_host_is_admitted_and_nothing_else_is() {
        let policy = HostPolicy::Declared(vec!["api.github.com".into()]);
        assert!(policy.admits("api.github.com"));
        assert!(
            policy.admits("API.GitHub.com"),
            "a host name is case-insensitive"
        );
        assert!(
            policy.admits("api.github.com."),
            "a trailing dot is the same host"
        );
        assert!(!policy.admits("evil.example"));
        assert!(!policy.admits("api.github.com.evil.example"));
        assert!(!policy.admits("notapi.github.com"));
        assert!(
            !policy.admits("github.com"),
            "a parent is not the declared host"
        );
    }

    #[test]
    fn a_wildcard_covers_subdomains_only() {
        let policy = HostPolicy::Declared(vec!["*.githubusercontent.com".into()]);
        assert!(policy.admits("objects.githubusercontent.com"));
        assert!(policy.admits("raw.deep.githubusercontent.com"));
        assert!(!policy.admits("githubusercontent.com"));
        assert!(!policy.admits("evilgithubusercontent.com"));
        assert!(!policy.admits("githubusercontent.com.evil.example"));
    }

    #[test]
    fn no_host_and_unknown_admit_nothing_and_the_open_policies_admit_anything() {
        assert!(!HostPolicy::NoHost.admits("api.github.com"));
        assert!(!HostPolicy::Unknown.admits("api.github.com"));
        assert!(HostPolicy::Configured.admits("embeddings.example"));
        assert!(HostPolicy::CallerNamed.admits("anything.example"));
    }

    #[test]
    fn an_unknown_policy_refuses_every_host() {
        let refusal = HostPolicy::Unknown.refusal("evil.example");
        assert!(!HostPolicy::Unknown.admits("evil.example"));
        assert!(refusal.contains("evil.example"), "{refusal}");
    }

    #[test]
    fn a_refusal_names_the_host_and_the_declaration() {
        let policy = HostPolicy::Declared(vec!["api.github.com".into()]);
        let refusal = policy.refusal("evil.example");
        assert!(refusal.contains("evil.example"), "{refusal}");
        assert!(refusal.contains("api.github.com"), "{refusal}");
    }
}
