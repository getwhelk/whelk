use std::net::{IpAddr, Ipv4Addr, SocketAddr, ToSocketAddrs, UdpSocket};
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reachability {
    Mapped { external: String, how: String },
    Refused { sentence: String },
}

pub trait Gateway: Send + Sync {
    fn nat_pmp(&self, request: &[u8]) -> Option<Vec<u8>>;
    fn discover(&self) -> Option<String>;
    fn describe(&self, location: &str) -> Option<String>;
    fn soap(&self, control: &str, action: &str, body: &str) -> Option<u16>;
    fn local_address(&self) -> Option<Ipv4Addr>;
}

pub struct RealGateway {
    pub address: Ipv4Addr,
}

impl Gateway for RealGateway {
    fn nat_pmp(&self, request: &[u8]) -> Option<Vec<u8>> {
        let gateway = SocketAddr::new(IpAddr::V4(self.address), 5351);
        let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
        socket
            .set_read_timeout(Some(Duration::from_millis(750)))
            .ok()?;
        socket.connect(gateway).ok()?;
        socket.send(request).ok()?;
        let mut answer = [0u8; 16];
        let (read, from) = socket.recv_from(&mut answer).ok()?;
        (from == gateway).then(|| answer[..read].to_vec())
    }

    fn discover(&self) -> Option<String> {
        let gateway = SocketAddr::new(IpAddr::V4(self.address), 1900);
        let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
        socket
            .set_read_timeout(Some(Duration::from_millis(1500)))
            .ok()?;
        socket.connect(gateway).ok()?;
        socket.send(ssdp_search(gateway).as_bytes()).ok()?;
        let mut answer = [0u8; 2048];
        let (read, from) = socket.recv_from(&mut answer).ok()?;
        if from.ip() != gateway.ip() {
            return None;
        }
        location_in(&String::from_utf8_lossy(&answer[..read]))
    }

    fn describe(&self, location: &str) -> Option<String> {
        let (status, body) = http_once("GET", location, &[], "")?;
        (200..300).contains(&status).then_some(body)
    }

    fn soap(&self, control: &str, action: &str, body: &str) -> Option<u16> {
        let headers = [
            ("Content-Type", "text/xml; charset=\"utf-8\""),
            ("SOAPAction", &format!("\"{action}\"")[..]),
        ];
        http_once("POST", control, &headers, body).map(|(status, _)| status)
    }

    fn local_address(&self) -> Option<Ipv4Addr> {
        let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
        socket
            .connect(SocketAddr::new(IpAddr::V4(self.address), 5351))
            .ok()?;
        match socket.local_addr().ok()?.ip() {
            IpAddr::V4(v4) => Some(v4),
            IpAddr::V6(_) => None,
        }
    }
}

pub fn gateway_in(route_output: &str) -> Option<Ipv4Addr> {
    for line in route_output.lines() {
        let words: Vec<&str> = line.split_whitespace().collect();
        let Some(at) = words.iter().position(|w| *w == "gateway:" || *w == "via") else {
            continue;
        };
        if let Some(found) = words.get(at + 1).and_then(|w| w.parse().ok()) {
            return Some(found);
        }
    }
    None
}

pub fn default_gateway() -> Option<Ipv4Addr> {
    if let Ok(named) = std::env::var("WHELK_OVERLAY_GATEWAY") {
        if let Ok(parsed) = named.parse() {
            return Some(parsed);
        }
    }
    let asked = if cfg!(target_os = "macos") {
        std::process::Command::new("route")
            .args(["-n", "get", "default"])
            .output()
    } else {
        std::process::Command::new("ip")
            .args(["route", "show", "default"])
            .output()
    };
    gateway_in(&String::from_utf8_lossy(&asked.ok()?.stdout))
}

pub fn is_on_this_network(addr: &SocketAddr) -> bool {
    match addr.ip() {
        IpAddr::V4(v4) => {
            (v4.is_private() || v4.is_link_local()) && v4 != Ipv4Addr::new(169, 254, 169, 254)
        }
        IpAddr::V6(_) => false,
    }
}

fn http_once(
    method: &str,
    url: &str,
    headers: &[(&str, &str)],
    body: &str,
) -> Option<(u16, String)> {
    use std::io::{Read, Write};

    let rest = url.strip_prefix("http://")?;
    let (host_port, path) = match rest.split_once('/') {
        Some((host, path)) => (host, format!("/{path}")),
        None => (rest, "/".to_string()),
    };
    let with_port = match host_port.contains(':') {
        true => host_port.to_string(),
        false => format!("{host_port}:80"),
    };
    let resolved = with_port.to_socket_addrs().ok()?.next()?;
    if !is_on_this_network(&resolved) {
        return None;
    }
    let mut stream =
        std::net::TcpStream::connect_timeout(&resolved, Duration::from_secs(3)).ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(3))).ok()?;

    let mut request = format!(
        "{method} {path} HTTP/1.1\r\nHost: {host_port}\r\nConnection: close\r\nContent-Length: {}\r\n",
        body.len()
    );
    for (name, value) in headers {
        request.push_str(&format!("{name}: {value}\r\n"));
    }
    request.push_str("\r\n");
    request.push_str(body);
    stream.write_all(request.as_bytes()).ok()?;

    let mut answer = Vec::new();
    stream
        .take(MAX_ANSWER_BYTES)
        .read_to_end(&mut answer)
        .ok()?;
    let text = String::from_utf8_lossy(&answer);
    let status = text
        .split_whitespace()
        .nth(1)
        .and_then(|it| it.parse::<u16>().ok())?;
    let payload = text.split_once("\r\n\r\n").map(|(_, it)| it).unwrap_or("");
    Some((status, payload.to_string()))
}

const MAX_ANSWER_BYTES: u64 = 256 * 1024;

pub fn map_port(gateway: &dyn Gateway, port: u16, lifetime_seconds: u32) -> Reachability {
    let over_nat_pmp = map_port_nat_pmp(gateway, port, lifetime_seconds);
    if matches!(over_nat_pmp, Reachability::Mapped { .. }) {
        return over_nat_pmp;
    }
    let over_upnp = map_port_upnp(gateway, port, lifetime_seconds);
    if matches!(over_upnp, Reachability::Mapped { .. }) {
        return over_upnp;
    }
    match &over_nat_pmp {
        Reachability::Refused { sentence } if sentence != NO_ANSWER => over_nat_pmp,
        _ => over_upnp,
    }
}

pub fn map_port_nat_pmp(gateway: &dyn Gateway, port: u16, lifetime_seconds: u32) -> Reachability {
    match gateway.nat_pmp(&map_request(port, lifetime_seconds)) {
        Some(answer) => read_map_answer(&answer, port),
        None => Reachability::Refused {
            sentence: NO_ANSWER.to_string(),
        },
    }
}

pub fn map_port_upnp(gateway: &dyn Gateway, port: u16, lifetime_seconds: u32) -> Reachability {
    let Some(location) = gateway.discover() else {
        return Reachability::Refused {
            sentence: NO_ANSWER.to_string(),
        };
    };
    let Some(description) = gateway.describe(&location) else {
        return Reachability::Refused {
            sentence: NO_DESCRIPTION.to_string(),
        };
    };
    let Some(control) = control_url(&description, &location) else {
        return Reachability::Refused {
            sentence: NO_CONTROL.to_string(),
        };
    };
    let Some(internal) = gateway.local_address() else {
        return Reachability::Refused {
            sentence: NO_LOCAL_ADDRESS.to_string(),
        };
    };
    match gateway.soap(
        &control,
        ADD_PORT_MAPPING,
        &add_port_body(port, lifetime_seconds, internal),
    ) {
        Some(status) if (200..300).contains(&status) => Reachability::Mapped {
            external: port.to_string(),
            how: "UPnP".to_string(),
        },
        Some(status) => Reachability::Refused {
            sentence: format!(
                "the router refused the UPnP mapping with HTTP {status}. Forward {port} by hand, or use Tailscale if this network cannot forward."
            ),
        },
        None => Reachability::Refused {
            sentence: NO_ANSWER.to_string(),
        },
    }
}

pub fn ssdp_search(gateway: SocketAddr) -> String {
    format!(
        "M-SEARCH * HTTP/1.1\r\nHOST: {gateway}\r\nMAN: \"ssdp:discover\"\r\nST: urn:schemas-upnp-org:device:InternetGatewayDevice:1\r\n\r\n"
    )
}

const ADD_PORT_MAPPING: &str = "urn:schemas-upnp-org:service:WANIPConnection:1#AddPortMapping";

pub fn location_in(answer: &str) -> Option<String> {
    answer
        .lines()
        .find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.trim()
                .eq_ignore_ascii_case("location")
                .then(|| value.trim().to_string())
        })
        .filter(|it| !it.is_empty())
}

pub fn control_url(description: &str, location: &str) -> Option<String> {
    let wanted = ["WANIPConnection", "WANPPPConnection"];
    let mut rest = description;
    while let Some(open) = rest.find("<service>") {
        let close = rest[open..].find("</service>")? + open;
        let service = &rest[open..close];
        if wanted.iter().any(|it| service.contains(it)) {
            if let Some(path) = between(service, "<controlURL>", "</controlURL>") {
                return Some(absolute(&path, location));
            }
        }
        rest = &rest[close + "</service>".len()..];
    }
    None
}

fn between(text: &str, open: &str, close: &str) -> Option<String> {
    let start = text.find(open)? + open.len();
    let end = text[start..].find(close)? + start;
    Some(text[start..end].trim().to_string())
}

fn absolute(path: &str, location: &str) -> String {
    if path.starts_with("http://") || path.starts_with("https://") {
        return path.to_string();
    }
    let root = location
        .split_once("://")
        .and_then(|(scheme, rest)| {
            rest.split_once('/')
                .map(|(host, _)| format!("{scheme}://{host}"))
        })
        .unwrap_or_else(|| location.trim_end_matches('/').to_string());
    format!(
        "{}/{}",
        root.trim_end_matches('/'),
        path.trim_start_matches('/')
    )
}

pub fn add_port_body(port: u16, lifetime_seconds: u32, internal_client: Ipv4Addr) -> String {
    format!(
        "<?xml version=\"1.0\"?><s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\" s:encodingStyle=\"http://schemas.xmlsoap.org/soap/encoding/\"><s:Body><u:AddPortMapping xmlns:u=\"urn:schemas-upnp-org:service:WANIPConnection:1\"><NewRemoteHost></NewRemoteHost><NewExternalPort>{port}</NewExternalPort><NewProtocol>UDP</NewProtocol><NewInternalPort>{port}</NewInternalPort><NewInternalClient>{internal_client}</NewInternalClient><NewEnabled>1</NewEnabled><NewPortMappingDescription>Whelk private network</NewPortMappingDescription><NewLeaseDuration>{lifetime_seconds}</NewLeaseDuration></u:AddPortMapping></s:Body></s:Envelope>"
    )
}

const NO_DESCRIPTION: &str =
    "the router answered UPnP discovery and then would not describe itself, so nothing was opened.";
const NO_CONTROL: &str =
    "the router describes no port-mapping service, so it cannot open one. Forward the port by hand.";
const NO_LOCAL_ADDRESS: &str =
    "this machine has no address on the router's network, so there is nothing to point a mapping at.";

pub fn map_request(port: u16, lifetime_seconds: u32) -> Vec<u8> {
    let mut request = vec![0u8, 1, 0, 0];
    request.extend_from_slice(&port.to_be_bytes());
    request.extend_from_slice(&port.to_be_bytes());
    request.extend_from_slice(&lifetime_seconds.to_be_bytes());
    request
}

pub fn read_map_answer(answer: &[u8], asked_for: u16) -> Reachability {
    if answer.len() < 16 {
        return Reachability::Refused {
            sentence: TRUNCATED.to_string(),
        };
    }
    if answer[0] != 0 || answer[1] != 129 {
        return Reachability::Refused {
            sentence: NOT_NAT_PMP.to_string(),
        };
    }
    let code = u16::from_be_bytes([answer[2], answer[3]]);
    if code != 0 {
        return Reachability::Refused {
            sentence: refusal_sentence(code),
        };
    }
    let external = u16::from_be_bytes([answer[10], answer[11]]);
    if external != asked_for {
        return Reachability::Refused {
            sentence: format!(
                "the router opened {external} rather than {asked_for}, so clients would reach nothing at the address they are given. Forward {asked_for} by hand."
            ),
        };
    }
    Reachability::Mapped {
        external: external.to_string(),
        how: "NAT-PMP".to_string(),
    }
}

fn refusal_sentence(code: u16) -> String {
    match code {
        1 => "the router speaks a version of NAT-PMP this does not.",
        2 => "the router refused: it is set not to map ports. Turn on NAT-PMP or UPnP, or forward the port by hand.",
        3 => "the router says its network is down.",
        4 => "the router is out of resources and mapped nothing.",
        5 => "the router does not map UDP.",
        _ => "the router refused and gave a reason this does not know.",
    }
    .to_string()
}

const NO_ANSWER: &str =
    "the router did not answer NAT-PMP, so nothing was opened. Forward the port by hand, or use Tailscale if this network cannot forward.";
const TRUNCATED: &str = "the router answered NAT-PMP with too few bytes to read.";
const NOT_NAT_PMP: &str = "something answered on the NAT-PMP port and it was not NAT-PMP.";

#[cfg(test)]
mod tests {
    #[test]
    fn a_unicast_search_names_the_gateway_and_carries_no_mx() {
        let search = super::ssdp_search(std::net::SocketAddr::new(
            std::net::IpAddr::V4(std::net::Ipv4Addr::new(10, 0, 0, 1)),
            1900,
        ));
        assert!(search.starts_with("M-SEARCH * HTTP/1.1\r\n"));
        assert!(search.contains("HOST: 10.0.0.1:1900\r\n"));
        assert!(!search.contains("MX:"));
        assert!(search.ends_with("\r\n\r\n"));
    }

    #[test]
    fn the_gateway_is_read_from_the_routing_table() {
        assert_eq!(
            gateway_in("   route to: default\n    gateway: 192.168.4.1\n  interface: en0\n"),
            Some(Ipv4Addr::new(192, 168, 4, 1))
        );
        assert_eq!(
            gateway_in("default via 192.168.1.254 dev eth0 proto dhcp metric 100 \n"),
            Some(Ipv4Addr::new(192, 168, 1, 254))
        );
        assert_eq!(
            gateway_in("default via 10.0.0.1 dev wlan0 \n10.0.0.0/24 dev wlan0 scope link \n"),
            Some(Ipv4Addr::new(10, 0, 0, 1))
        );
    }

    #[test]
    fn a_route_with_no_gateway_of_its_own_is_not_an_answer() {
        assert_eq!(gateway_in(""), None);
        assert_eq!(
            gateway_in("destination: default\n  interface: utun4\n"),
            None
        );
        assert_eq!(gateway_in("default via fe80::1 dev eth0 proto ra \n"), None);
    }

    #[test]
    fn a_router_url_off_this_network_is_refused() {
        let at = |ip: Ipv4Addr| SocketAddr::new(IpAddr::V4(ip), 80);
        assert!(is_on_this_network(&at(Ipv4Addr::new(192, 168, 4, 1))));
        assert!(is_on_this_network(&at(Ipv4Addr::new(10, 0, 0, 1))));
        assert!(is_on_this_network(&at(Ipv4Addr::new(172, 16, 0, 1))));
        assert!(is_on_this_network(&at(Ipv4Addr::new(169, 254, 1, 1))));

        assert!(!is_on_this_network(&at(Ipv4Addr::new(93, 184, 216, 34))));
        assert!(!is_on_this_network(&at(Ipv4Addr::new(172, 32, 0, 1))));
        assert!(!is_on_this_network(&at(Ipv4Addr::new(127, 0, 0, 1))));
        assert!(!is_on_this_network(&at(Ipv4Addr::new(169, 254, 169, 254))));
        assert!(!is_on_this_network(&SocketAddr::new(
            IpAddr::V6(std::net::Ipv6Addr::LOCALHOST),
            80
        )));
    }
    pub(super) use super::*;

    struct Canned(Option<Vec<u8>>);

    impl Gateway for Canned {
        fn nat_pmp(&self, _request: &[u8]) -> Option<Vec<u8>> {
            self.0.clone()
        }
        fn discover(&self) -> Option<String> {
            None
        }
        fn describe(&self, _location: &str) -> Option<String> {
            None
        }
        fn soap(&self, _control: &str, _action: &str, _body: &str) -> Option<u16> {
            None
        }
        fn local_address(&self) -> Option<Ipv4Addr> {
            Some(Ipv4Addr::new(192, 168, 1, 40))
        }
    }

    pub(super) struct Upnp {
        pub(super) location: Option<String>,
        pub(super) description: Option<String>,
        pub(super) status: Option<u16>,
        pub(super) asked: std::sync::Mutex<Vec<String>>,
        pub(super) bodies: std::sync::Mutex<Vec<String>>,
        pub(super) local: Option<Ipv4Addr>,
    }

    impl Upnp {
        pub(super) fn working() -> Self {
            Upnp {
                location: Some("http://192.168.1.1:5000/desc.xml".into()),
                description: Some(DESCRIPTION.into()),
                status: Some(200),
                asked: std::sync::Mutex::new(Vec::new()),
                bodies: std::sync::Mutex::new(Vec::new()),
                local: Some(Ipv4Addr::new(192, 168, 1, 40)),
            }
        }
    }

    impl Gateway for Upnp {
        fn nat_pmp(&self, _request: &[u8]) -> Option<Vec<u8>> {
            None
        }
        fn discover(&self) -> Option<String> {
            self.location.clone()
        }
        fn describe(&self, _location: &str) -> Option<String> {
            self.description.clone()
        }
        fn soap(&self, control: &str, _action: &str, body: &str) -> Option<u16> {
            crate::lock::LockRecover::lock_recover(&self.asked).push(control.to_string());
            crate::lock::LockRecover::lock_recover(&self.bodies).push(body.to_string());
            self.status
        }
        fn local_address(&self) -> Option<Ipv4Addr> {
            self.local
        }
    }

    const DESCRIPTION: &str = "<root><device><serviceList><service><serviceType>urn:schemas-upnp-org:service:WANIPConnection:1</serviceType><controlURL>/ctl/IPConn</controlURL></service></serviceList></device></root>";

    fn answer(code: u16, external: u16) -> Vec<u8> {
        let mut out = vec![0u8, 129];
        out.extend_from_slice(&code.to_be_bytes());
        out.extend_from_slice(&0u32.to_be_bytes());
        out.extend_from_slice(&51820u16.to_be_bytes());
        out.extend_from_slice(&external.to_be_bytes());
        out.extend_from_slice(&7200u32.to_be_bytes());
        out
    }

    #[test]
    fn a_request_asks_for_the_same_port_outside_as_inside() {
        let request = map_request(51820, 7200);
        assert_eq!(request[0], 0, "version 0");
        assert_eq!(request[1], 1, "UDP");
        assert_eq!(&request[4..6], &51820u16.to_be_bytes());
        assert_eq!(&request[6..8], &51820u16.to_be_bytes());
    }

    #[test]
    fn a_router_that_opened_the_port_says_so() {
        assert_eq!(
            map_port(&Canned(Some(answer(0, 51820))), 51820, 7200),
            Reachability::Mapped {
                external: "51820".to_string(),
                how: "NAT-PMP".to_string()
            }
        );
    }

    #[test]
    fn a_router_that_opened_a_different_port_is_a_refusal_rather_than_a_success() {
        let outcome = map_port(&Canned(Some(answer(0, 41999))), 51820, 7200);
        match outcome {
            Reachability::Refused { sentence } => {
                assert!(sentence.contains("41999"), "{sentence}");
                assert!(sentence.contains("by hand"), "{sentence}");
            }
            other => panic!("a different port is not a mapping: {other:?}"),
        }
    }

    #[test]
    fn a_router_set_not_to_map_says_what_to_do_instead() {
        let outcome = map_port(&Canned(Some(answer(2, 0))), 51820, 7200);
        match outcome {
            Reachability::Refused { sentence } => {
                assert!(sentence.contains("by hand"), "{sentence}")
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_router_that_says_nothing_names_the_fallback() {
        let outcome = map_port(&Canned(None), 51820, 7200);
        match outcome {
            Reachability::Refused { sentence } => {
                assert!(sentence.contains("Tailscale"), "{sentence}")
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn something_that_is_not_nat_pmp_is_not_read_as_a_mapping() {
        assert_eq!(
            map_port(&Canned(Some(vec![9u8; 16])), 51820, 7200),
            Reachability::Refused {
                sentence: NOT_NAT_PMP.to_string()
            }
        );
    }

    #[test]
    fn a_truncated_answer_is_refused_rather_than_read_past_its_end() {
        assert_eq!(
            map_port(&Canned(Some(vec![0u8, 129, 0, 0])), 51820, 7200),
            Reachability::Refused {
                sentence: TRUNCATED.to_string()
            }
        );
    }
}

#[cfg(test)]
mod upnp_tests {
    use super::tests::*;

    #[test]
    fn a_location_is_read_out_of_an_ssdp_answer_whatever_its_case() {
        let answer = "HTTP/1.1 200 OK\r\nCACHE-CONTROL: max-age=120\r\nlocation: http://192.168.1.1:5000/desc.xml\r\n\r\n";
        assert_eq!(
            location_in(answer),
            Some("http://192.168.1.1:5000/desc.xml".to_string())
        );
    }

    #[test]
    fn an_answer_with_no_location_is_not_a_router_to_ask() {
        assert_eq!(location_in("HTTP/1.1 200 OK\r\n\r\n"), None);
    }

    #[test]
    fn a_relative_control_url_is_resolved_against_the_router() {
        let description = "<service><serviceType>urn:schemas-upnp-org:service:WANIPConnection:1</serviceType><controlURL>/ctl/IPConn</controlURL></service>";
        assert_eq!(
            control_url(description, "http://192.168.1.1:5000/desc.xml"),
            Some("http://192.168.1.1:5000/ctl/IPConn".to_string())
        );
    }

    #[test]
    fn an_absolute_control_url_is_left_alone() {
        let description = "<service><serviceType>WANPPPConnection</serviceType><controlURL>http://10.0.0.1/ctl</controlURL></service>";
        assert_eq!(
            control_url(description, "http://192.168.1.1:5000/desc.xml"),
            Some("http://10.0.0.1/ctl".to_string())
        );
    }

    #[test]
    fn a_router_describing_no_mapping_service_offers_no_control_url() {
        let description = "<service><serviceType>urn:schemas-upnp-org:service:Layer3Forwarding:1</serviceType><controlURL>/ctl/L3F</controlURL></service>";
        assert_eq!(control_url(description, "http://192.168.1.1/d.xml"), None);
    }

    #[test]
    fn the_body_asks_for_udp_on_the_same_port_inside_and_out() {
        let body = add_port_body(51820, 7200, Ipv4Addr::new(192, 168, 1, 40));
        assert!(body.contains("<NewExternalPort>51820</NewExternalPort>"));
        assert!(body.contains("<NewInternalPort>51820</NewInternalPort>"));
        assert!(body.contains("<NewProtocol>UDP</NewProtocol>"));
        assert!(body.contains("<NewLeaseDuration>7200</NewLeaseDuration>"));
        assert!(body.contains("<NewInternalClient>192.168.1.40</NewInternalClient>"));
    }

    #[test]
    fn the_mapping_points_at_this_machine_rather_than_at_nothing() {
        let gateway = Upnp::working();
        let _ = map_port(&gateway, 51820, 7200);
        let sent = crate::lock::LockRecover::lock_recover(&gateway.bodies);
        assert_eq!(sent.len(), 1);
        assert!(
            sent[0].contains("<NewInternalClient>192.168.1.40</NewInternalClient>"),
            "{}",
            sent[0]
        );
    }

    #[test]
    fn a_machine_with_no_address_on_that_network_asks_for_nothing() {
        let mut gateway = Upnp::working();
        gateway.local = None;
        match map_port(&gateway, 51820, 7200) {
            Reachability::Refused { sentence } => {
                assert!(
                    sentence.contains("nothing to point a mapping at"),
                    "{sentence}"
                )
            }
            other => panic!("{other:?}"),
        }
        assert!(crate::lock::LockRecover::lock_recover(&gateway.bodies).is_empty());
    }

    #[test]
    fn upnp_is_tried_when_nat_pmp_says_nothing() {
        let gateway = Upnp::working();
        assert_eq!(
            map_port(&gateway, 51820, 7200),
            Reachability::Mapped {
                external: "51820".to_string(),
                how: "UPnP".to_string()
            }
        );
        assert_eq!(
            crate::lock::LockRecover::lock_recover(&gateway.asked).as_slice(),
            ["http://192.168.1.1:5000/ctl/IPConn"]
        );
    }

    #[test]
    fn a_router_that_refuses_the_upnp_mapping_says_what_to_do_instead() {
        let mut gateway = Upnp::working();
        gateway.status = Some(500);
        match map_port(&gateway, 51820, 7200) {
            Reachability::Refused { sentence } => {
                assert!(sentence.contains("500"), "{sentence}");
                assert!(sentence.contains("by hand"), "{sentence}");
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_router_answering_neither_protocol_names_the_fallback() {
        let gateway = Upnp {
            location: None,
            description: None,
            status: None,
            asked: std::sync::Mutex::new(Vec::new()),
            bodies: std::sync::Mutex::new(Vec::new()),
            local: Some(Ipv4Addr::new(192, 168, 1, 40)),
        };
        match map_port(&gateway, 51820, 7200) {
            Reachability::Refused { sentence } => {
                assert!(sentence.contains("Tailscale"), "{sentence}")
            }
            other => panic!("{other:?}"),
        }
    }
}
