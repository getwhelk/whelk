use std::net::{Ipv4Addr, Ipv6Addr};

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum ServerExposure {
    Loopback,
    PrivateNetwork,
    Encrypted,
    Exposed,
    AmbiguousHost,
    Tunneled,
}

const TUNNEL_SUFFIXES: [&str; 7] = [
    "trycloudflare.com",
    "ngrok.io",
    "ngrok-free.app",
    "ngrok.app",
    "localhost.run",
    "loca.lt",
    "serveo.net",
];

const PRIVATE_SUFFIXES: [&str; 5] = [".local", ".lan", ".home", ".internal", ".ts.net"];

impl ServerExposure {
    pub fn of(url: &str) -> ServerExposure {
        let raw = url.trim();
        let (scheme, rest) = raw.split_once("://").unwrap_or(("", raw));
        let host = host_of(rest).map(|host| host.to_lowercase());
        if scheme.eq_ignore_ascii_case("https") {
            return match host {
                Some(host) if is_public_tunnel(&host) => ServerExposure::Tunneled,
                _ => ServerExposure::Encrypted,
            };
        }
        match host.filter(|host| !host.is_empty()) {
            Some(host) => locality(&host),
            None => ServerExposure::PrivateNetwork,
        }
    }

    pub fn is_risky(self) -> bool {
        matches!(
            self,
            ServerExposure::Exposed | ServerExposure::AmbiguousHost
        )
    }

    pub fn warning(self) -> Option<&'static str> {
        match self {
            ServerExposure::Exposed => Some(
                "Whelk won't send to this server. It is reached over plain HTTP on a public \
                 address, so everything sent (prompts, tool output, any API key) would travel \
                 unencrypted, on a link that also runs code on that host. Use HTTPS, or reach \
                 it over a VPN, Tailscale or your LAN instead.",
            ),
            ServerExposure::AmbiguousHost => Some(
                "Whelk won't send to this server. The address writes the host as a number, so \
                 Whelk can't tell whether it stays on your network. Write the host in full, \
                 like 192.168.1.50 or mac-studio.local, or use HTTPS.",
            ),
            ServerExposure::Tunneled => Some(
                "This server is reached through a public tunnel service, which decrypts \
                 everything on its way through. Prompts, tool output and any API key are \
                 readable by that service. Tailscale or a VPN reaches the same machine without \
                 a third party in the path.",
            ),
            ServerExposure::Loopback
            | ServerExposure::PrivateNetwork
            | ServerExposure::Encrypted => None,
        }
    }
}

#[uniffi::export]
pub fn server_exposure(url: String) -> ServerExposure {
    ServerExposure::of(&url)
}

pub fn warning_for(url: &str) -> Option<&'static str> {
    ServerExposure::of(url).warning()
}

pub fn host_is_operator_network(url: &str) -> bool {
    let raw = url.trim();
    let (_, rest) = raw.split_once("://").unwrap_or(("", raw));
    match host_of(rest)
        .map(|host| host.to_lowercase())
        .filter(|host| !host.is_empty())
    {
        Some(host) if is_public_tunnel(&host) => false,
        Some(host) => matches!(
            locality(&host),
            ServerExposure::Loopback | ServerExposure::PrivateNetwork
        ),
        None => false,
    }
}

#[uniffi::export]
pub fn endpoint_is_cloud(url: String) -> bool {
    !host_is_operator_network(&url)
}

fn host_of(after_scheme: &str) -> Option<String> {
    let authority = after_scheme
        .split(['/', '?', '#'])
        .next()
        .unwrap_or_default()
        .rsplit('@')
        .next()
        .unwrap_or_default();
    if let Some(bracketed) = authority.strip_prefix('[') {
        return bracketed.split(']').next().map(str::to_string);
    }
    let host = authority.split(':').next().unwrap_or_default();
    (!host.is_empty()).then(|| host.to_string())
}

fn is_public_tunnel(host: &str) -> bool {
    let host = host.trim_matches(['[', ']', '.']);
    TUNNEL_SUFFIXES
        .iter()
        .any(|suffix| host == *suffix || host.ends_with(&format!(".{suffix}")))
}

fn locality(host: &str) -> ServerExposure {
    if host == "localhost" || host == "::1" || host.starts_with("127.") {
        return ServerExposure::Loopback;
    }
    if is_numeric_literal(host) {
        return ServerExposure::AmbiguousHost;
    }
    if is_private_hostname(host) || is_private_ipv4(host) || is_private_ipv6(host) {
        return ServerExposure::PrivateNetwork;
    }
    ServerExposure::Exposed
}

fn is_numeric_literal(host: &str) -> bool {
    if host.contains(':') || host.parse::<Ipv4Addr>().is_ok() {
        return false;
    }
    host.split('.').all(|label| match label.strip_prefix("0x") {
        Some(digits) => !digits.is_empty() && digits.chars().all(|c| c.is_ascii_hexdigit()),
        None => !label.is_empty() && label.chars().all(|c| c.is_ascii_digit()),
    })
}

fn is_private_hostname(host: &str) -> bool {
    if host.parse::<Ipv4Addr>().is_ok() || host.contains(':') {
        return false;
    }
    !host.contains('.') || PRIVATE_SUFFIXES.iter().any(|suffix| host.ends_with(suffix))
}

fn is_private_ipv4(host: &str) -> bool {
    let Ok(address) = host.parse::<Ipv4Addr>() else {
        return false;
    };
    address.is_private() || address.is_link_local() || whelk_perimeter::is_cgnat(address)
}

fn is_private_ipv6(host: &str) -> bool {
    let Ok(address) = host.parse::<Ipv6Addr>() else {
        return false;
    };
    whelk_perimeter::is_unique_local(address) || whelk_perimeter::is_link_local(address)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_http_to_a_public_host_warns_and_says_what_to_do() {
        let warning = warning_for("http://203.0.113.9:7777").expect("a public address warns");
        assert!(warning.contains("plain HTTP"));
        assert!(warning.contains("VPN"));
        assert!(ServerExposure::of("http://example.com").is_risky());
    }

    #[test]
    fn loopback_lan_and_tailnet_show_no_warning() {
        for url in [
            "http://localhost:7777",
            "http://127.0.0.1:7777",
            "http://[::1]:7777",
            "http://192.168.1.50:7777",
            "http://10.0.0.4:7777",
            "http://172.20.0.2:7777",
            "http://100.101.102.103:7777",
            "http://mac-studio:7777",
            "http://mac-studio.local:7777",
            "http://box.tail1234.ts.net:7777",
            "http://[fd00::1]:7777",
        ] {
            assert_eq!(warning_for(url), None, "{url}");
        }
    }

    #[test]
    fn https_shows_no_warning_unless_a_public_tunnel_carries_it() {
        assert_eq!(warning_for("https://hub.example.com"), None);
        assert_eq!(
            ServerExposure::of("https://a.trycloudflare.com"),
            ServerExposure::Tunneled
        );
        assert!(warning_for("https://a.ngrok.io").is_some());
    }

    #[test]
    fn a_host_written_as_a_number_is_ambiguous() {
        assert_eq!(
            ServerExposure::of("http://2130706433"),
            ServerExposure::AmbiguousHost
        );
        assert_eq!(
            ServerExposure::of("http://0x7f.1"),
            ServerExposure::AmbiguousHost
        );
        assert!(ServerExposure::of("http://0x7f.1").is_risky());
    }

    #[test]
    fn a_userinfo_trick_does_not_hide_the_real_host() {
        assert_eq!(
            ServerExposure::of("http://192.168.1.1@203.0.113.9/"),
            ServerExposure::Exposed
        );
    }

    #[test]
    fn a_blank_address_warns_of_nothing() {
        assert_eq!(warning_for(""), None);
    }

    #[test]
    fn the_operator_network_covers_loopback_the_lan_and_the_tailnet_over_any_scheme() {
        for url in [
            "http://localhost:7777",
            "http://127.0.0.1:7777",
            "http://192.168.1.50:7777",
            "http://10.0.0.4:7777",
            "http://100.101.102.103:7777",
            "http://mac-studio.local:7777",
            "https://box.tail1234.ts.net",
            "https://mac-studio.local",
            "box.tail1234.ts.net",
        ] {
            assert!(host_is_operator_network(url), "{url}");
        }
    }

    #[test]
    fn a_third_party_host_a_tunnel_and_a_number_are_not_the_operator_network() {
        for url in [
            "https://mcp.acme.example",
            "http://203.0.113.9:7777",
            "https://a.trycloudflare.com",
            "http://2130706433",
            "",
        ] {
            assert!(!host_is_operator_network(url), "{url}");
        }
    }

    #[test]
    fn a_cloud_host_is_cloud() {
        for url in [
            "https://api.openai.com/v1",
            "https://api.anthropic.com/v1",
            "http://100.200.0.1:1234/v1",
            "https://a.trycloudflare.com/v1",
        ] {
            assert!(endpoint_is_cloud(url.into()), "{url}");
        }
    }

    #[test]
    fn a_lan_host_is_not_cloud() {
        for url in [
            "http://192.168.1.50:1234/v1",
            "http://10.0.0.4:8000/v1",
            "http://172.16.0.1:8000/v1",
            "http://studio.local:1234/v1",
            "http://lmstudio.lan:1234/v1",
        ] {
            assert!(!endpoint_is_cloud(url.into()), "{url}");
        }
    }

    #[test]
    fn localhost_is_not_cloud() {
        for url in [
            "http://localhost:1234/v1",
            "http://127.0.0.1:1234/v1",
            "http://[::1]:1234/v1",
        ] {
            assert!(!endpoint_is_cloud(url.into()), "{url}");
        }
    }

    #[test]
    fn a_tailnet_host_is_not_cloud() {
        for url in [
            "http://100.101.102.103:1234/v1",
            "https://studio.tail1234.ts.net/v1",
        ] {
            assert!(!endpoint_is_cloud(url.into()), "{url}");
        }
    }
}
