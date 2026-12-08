use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

pub fn is_cgnat(ip: Ipv4Addr) -> bool {
    let octets = ip.octets();
    octets[0] == 100 && (64..=127).contains(&octets[1])
}

pub fn is_unique_local(ip: Ipv6Addr) -> bool {
    (ip.segments()[0] & 0xfe00) == 0xfc00
}

pub fn is_link_local(ip: Ipv6Addr) -> bool {
    (ip.segments()[0] & 0xffc0) == 0xfe80
}

pub fn is_metadata(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            v4 == Ipv4Addr::new(169, 254, 169, 254)
                || v4 == Ipv4Addr::new(100, 100, 100, 200)
                || v4 == Ipv4Addr::new(192, 0, 0, 192)
        }
        IpAddr::V6(v6) => {
            v6 == Ipv6Addr::new(0xfd00, 0x0ec2, 0, 0, 0, 0, 0, 0x0254)
                || v6 == Ipv6Addr::new(0xfd20, 0x00ce, 0, 0, 0, 0, 0, 0x0254)
                || v6
                    .to_ipv4_mapped()
                    .is_some_and(|v4| is_metadata(IpAddr::V4(v4)))
        }
    }
}

pub fn embedded_ipv4(ip: &Ipv6Addr) -> Option<Ipv4Addr> {
    let segments = ip.segments();
    let octets = ip.octets();
    if segments[0] == 0x0064
        && segments[1] == 0xff9b
        && segments[2] == 0
        && segments[3] == 0
        && segments[4] == 0
        && segments[5] == 0
    {
        return Some(Ipv4Addr::new(
            octets[12], octets[13], octets[14], octets[15],
        ));
    }
    if segments[0] == 0x2002 {
        return Some(Ipv4Addr::new(octets[2], octets[3], octets[4], octets[5]));
    }
    if segments[5] == 0x5efe && (segments[4] == 0x0000 || segments[4] == 0x0200) {
        return Some(Ipv4Addr::new(
            octets[12], octets[13], octets[14], octets[15],
        ));
    }
    ip.to_ipv4()
}

pub fn is_operator_perimeter(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_loopback() || v4.is_private() || is_cgnat(v4),
        IpAddr::V6(v6) => v6.is_loopback() || is_unique_local(v6),
    }
}

pub fn is_off_limits_target(ip: IpAddr) -> bool {
    if is_metadata(ip) {
        return true;
    }
    match ip {
        IpAddr::V4(v4) => {
            v4.is_private()
                || v4.is_loopback()
                || v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_broadcast()
                || v4.is_documentation()
                || v4.is_multicast()
                || v4.octets()[0] == 0
                || is_cgnat(v4)
        }
        IpAddr::V6(v6) => {
            if embedded_ipv4(&v6).is_some_and(|v4| is_off_limits_target(IpAddr::V4(v4))) {
                return true;
            }
            v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || is_unique_local(v6)
                || is_link_local(v6)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v4(text: &str) -> IpAddr {
        text.parse().unwrap()
    }

    #[test]
    fn the_cgnat_range_is_one_hundred_sixty_four_through_one_hundred_twenty_seven() {
        assert!(is_cgnat("100.64.0.1".parse().unwrap()));
        assert!(is_cgnat("100.100.100.200".parse().unwrap()));
        assert!(is_cgnat("100.127.255.255".parse().unwrap()));
        assert!(!is_cgnat("100.63.0.1".parse().unwrap()));
        assert!(!is_cgnat("100.128.0.1".parse().unwrap()));
        assert!(!is_cgnat("101.0.0.1".parse().unwrap()));
    }

    #[test]
    fn the_operator_perimeter_holds_loopback_lan_and_the_tailnet() {
        for host in [
            "127.0.0.1",
            "10.0.0.5",
            "192.168.1.9",
            "172.16.0.1",
            "100.64.0.1",
            "::1",
        ] {
            assert!(is_operator_perimeter(v4(host)), "{host}");
        }
        assert!(is_operator_perimeter("fd00::1".parse().unwrap()));
        for host in ["1.1.1.1", "93.184.216.34", "2606:4700::1"] {
            assert!(!is_operator_perimeter(v4(host)), "{host}");
        }
    }

    #[test]
    fn an_off_limits_target_covers_every_non_public_range() {
        for host in [
            "127.0.0.1",
            "10.0.0.5",
            "192.168.1.9",
            "169.254.1.1",
            "100.64.0.1",
            "0.0.0.0",
            "224.0.0.1",
            "255.255.255.255",
            "203.0.113.9",
        ] {
            assert!(is_off_limits_target(v4(host)), "{host}");
        }
        for host in ["1.1.1.1", "93.184.216.34", "8.8.8.8"] {
            assert!(!is_off_limits_target(v4(host)), "{host}");
        }
    }

    #[test]
    fn the_metadata_addresses_are_off_limits_on_the_public_path() {
        for host in [
            "169.254.169.254",
            "100.100.100.200",
            "192.0.0.192",
            "::ffff:169.254.169.254",
        ] {
            assert!(is_off_limits_target(v4(host)), "{host}");
        }
        assert!(is_off_limits_target("fd00:ec2::254".parse().unwrap()));
        assert!(is_off_limits_target("fd20:ce::254".parse().unwrap()));
    }

    #[test]
    fn a_v6_target_that_embeds_a_blocked_v4_is_off_limits() {
        assert!(is_off_limits_target("::ffff:192.168.1.5".parse().unwrap()));
        assert!(is_off_limits_target("2002:c0a8:0105::1".parse().unwrap()));
        assert!(!is_off_limits_target("2002:5db8:d822::1".parse().unwrap()));
    }

    #[test]
    fn the_metadata_addresses_are_named_once() {
        for host in [
            "169.254.169.254",
            "100.100.100.200",
            "192.0.0.192",
            "::ffff:169.254.169.254",
        ] {
            assert!(is_metadata(v4(host)), "{host}");
        }
        assert!(is_metadata("fd00:ec2::254".parse().unwrap()));
        assert!(is_metadata("fd20:ce::254".parse().unwrap()));
        assert!(!is_metadata(v4("93.184.216.34")));
    }
}
