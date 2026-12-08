use std::net::{IpAddr, ToSocketAddrs};

pub type Resolve<'a> = Box<dyn Fn(&str) -> Result<Vec<String>, ()> + 'a>;

pub fn dns_resolve() -> Resolve<'static> {
    Box::new(|host: &str| {
        (host, 0u16)
            .to_socket_addrs()
            .map(|addrs| addrs.map(|a| a.ip().to_string()).collect())
            .map_err(|_| ())
    })
}

fn strip_brackets(address: &str) -> &str {
    address.trim_start_matches('[').trim_end_matches(']')
}

fn v4_octets(address: &str) -> Option<[u16; 4]> {
    let parts: Vec<&str> = address.split('.').collect();
    if parts.len() != 4 {
        return None;
    }
    let mut out = [0u16; 4];
    for (i, part) in parts.iter().enumerate() {
        let n: i64 = part.parse().ok()?;
        if !(0..=255).contains(&n) {
            return None;
        }
        out[i] = n as u16;
    }
    Some(out)
}

pub fn is_local_address(address: &str) -> bool {
    let bare = strip_brackets(address).to_lowercase();
    let mapped = bare
        .strip_prefix("::ffff:")
        .filter(|rest| v4_octets(rest).is_some());
    let four = v4_octets(mapped.unwrap_or(&bare));
    if let Some([a, b, _, _]) = four {
        return a == 127
            || a == 10
            || (a == 172 && (16..=31).contains(&b))
            || (a == 192 && b == 168)
            || (a == 100 && (64..=127).contains(&b));
    }
    if !matches!(bare.parse::<IpAddr>(), Ok(IpAddr::V6(_))) {
        return false;
    }
    if bare == "::1" {
        return true;
    }
    let bytes: Vec<char> = bare.chars().collect();
    // fc00::/7 (unique local): f c|d XX:
    let unique_local = bytes.len() >= 5
        && bytes[0] == 'f'
        && matches!(bytes[1], 'c' | 'd')
        && bytes[2].is_ascii_hexdigit()
        && bytes[3].is_ascii_hexdigit()
        && bytes[4] == ':';
    // fe80::/10 (link-local): f e 8|9|a|b X:
    let link_local = bytes.len() >= 4
        && bytes[0] == 'f'
        && bytes[1] == 'e'
        && matches!(bytes[2], '8' | '9' | 'a' | 'b')
        && bytes[3].is_ascii_hexdigit()
        && bytes.get(4) == Some(&':');
    unique_local || link_local
}

pub fn is_local_name(host: &str) -> bool {
    let name = host.to_lowercase();
    let name = name.trim_end_matches('.');
    name == "localhost" || name.ends_with(".localhost") || name.ends_with(".local")
}

pub fn is_cloud_host(url: &str, resolve: &Resolve) -> bool {
    let host = match url::Url::parse(url) {
        Ok(parsed) => match parsed.host_str() {
            Some(h) => h.to_string(),
            None => return true,
        },
        Err(_) => return true,
    };
    if is_local_name(&host) {
        return false;
    }
    let bare = strip_brackets(&host);
    if bare.parse::<IpAddr>().is_ok() {
        return !is_local_address(&host);
    }
    match resolve(&host) {
        Ok(addresses) => addresses.is_empty() || !addresses.iter().all(|a| is_local_address(a)),
        Err(_) => true,
    }
}

pub struct Endpoint<'a> {
    pub flag: &'a str,
    pub url: Option<String>,
}

pub fn refuse_cloud(
    endpoints: &[Endpoint],
    allow_cloud: bool,
    resolve: &Resolve,
) -> Option<String> {
    if allow_cloud {
        return None;
    }
    for endpoint in endpoints {
        if let Some(url) = &endpoint.url {
            if is_cloud_host(url, resolve) {
                return Some(format!(
                    "{} {url} is not on loopback, a private range, a .local name or 100.64.0.0/10, so a corpus item would leave this network. Point it at a local endpoint, or pass --allow-cloud to start a cloud comparison by hand.",
                    endpoint.flag
                ));
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixed(addrs: &'static [&'static str]) -> Resolve<'static> {
        Box::new(move |_| Ok(addrs.iter().map(|s| s.to_string()).collect()))
    }

    #[test]
    fn loopback_and_private_are_local() {
        assert!(is_local_address("127.0.0.1"));
        assert!(is_local_address("10.1.2.3"));
        assert!(is_local_address("172.16.0.1"));
        assert!(is_local_address("192.168.1.1"));
        assert!(is_local_address("100.64.0.1"));
        assert!(is_local_address("::1"));
        assert!(!is_local_address("8.8.8.8"));
        assert!(!is_local_address("172.15.0.1"));
    }

    #[test]
    fn local_names_are_not_cloud() {
        let r = fixed(&[]);
        assert!(!is_cloud_host("http://localhost:1234", &r));
        assert!(!is_cloud_host("http://mac-studio.local:1234", &r));
        assert!(!is_cloud_host("http://127.0.0.1:1234", &r));
    }

    #[test]
    fn a_name_that_resolves_off_network_is_cloud() {
        let r = fixed(&["8.8.8.8"]);
        assert!(is_cloud_host("http://api.example.com", &r));
        let local = fixed(&["127.0.0.1"]);
        assert!(!is_cloud_host("http://hub.tailnet", &local));
    }

    #[test]
    fn refuse_cloud_names_the_flag() {
        let r = fixed(&["8.8.8.8"]);
        let out = refuse_cloud(
            &[Endpoint {
                flag: "--base",
                url: Some("http://api.example.com".to_string()),
            }],
            false,
            &r,
        );
        assert!(out.unwrap().contains("--base"));
    }
}
