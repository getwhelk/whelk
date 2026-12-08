pub const OVERLAY_PREFIX_LENGTH: u8 = 10;
pub const OVERLAY_BASE: u32 = 0x6440_0000;
pub const OVERLAY_HOST_BITS: u32 = 32 - OVERLAY_PREFIX_LENGTH as u32;
pub const OVERLAY_KEEPALIVE_SECONDS: u16 = 25;
pub const OVERLAY_LISTEN_PORT: u16 = 51820;

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct OverlayPeer {
    pub device_id: String,
    pub public_key: String,
    pub address: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum OverlayError {
    MalformedPublicKey,
}

impl std::fmt::Display for OverlayError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            OverlayError::MalformedPublicKey => write!(
                f,
                "that is not a WireGuard public key: it must be 44 characters of base64"
            ),
        }
    }
}

impl std::error::Error for OverlayError {}

#[uniffi::export]
pub fn overlay_prefix() -> String {
    format!("{}/{}", address_of(0), OVERLAY_PREFIX_LENGTH)
}

#[uniffi::export]
pub fn overlay_server_address() -> String {
    address_of(1)
}

#[uniffi::export]
pub fn overlay_address_for_index(index: u32) -> Option<String> {
    let last = (1u32 << OVERLAY_HOST_BITS) - 1;
    if index < 2 || index >= last {
        return None;
    }
    Some(address_of(index))
}

#[uniffi::export]
pub fn overlay_next_index(taken: Vec<u32>) -> Option<u32> {
    let mut sorted: Vec<u32> = taken.into_iter().filter(|index| *index >= 2).collect();
    sorted.sort_unstable();
    sorted.dedup();
    let mut candidate = 2u32;
    for used in sorted {
        if used > candidate {
            break;
        }
        candidate = used + 1;
    }
    overlay_address_for_index(candidate).map(|_| candidate)
}

#[uniffi::export]
pub fn overlay_public_key_is_wellformed(key: String) -> bool {
    let shaped = key.len() == 44
        && key.ends_with('=')
        && !key[..43].contains('=')
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'/' || b == b'=');
    shaped && decode_key(&key).map(encode_key).as_deref() == Some(key.as_str())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum OverlayReach {
    Solo,
    Family,
    Team,
}

#[uniffi::export]
pub fn overlay_reach_from_wire(name: String) -> OverlayReach {
    match name.trim() {
        "family" => OverlayReach::Family,
        "team" => OverlayReach::Team,
        _ => OverlayReach::Solo,
    }
}

#[uniffi::export]
pub fn overlay_reach_wire(reach: OverlayReach) -> String {
    match reach {
        OverlayReach::Solo => "solo",
        OverlayReach::Family => "family",
        OverlayReach::Team => "team",
    }
    .to_string()
}

#[uniffi::export]
pub fn overlay_allowed_ips(reach: OverlayReach) -> String {
    match reach {
        OverlayReach::Solo | OverlayReach::Team => overlay_prefix(),
        OverlayReach::Family => format!("{}/32", overlay_server_address()),
    }
}

#[uniffi::export]
pub fn overlay_peer_allowed_ips(address: String) -> String {
    format!("{address}/32")
}

#[uniffi::export]
pub fn overlay_reach_sentence(reach: OverlayReach) -> String {
    match reach {
        OverlayReach::Solo => {
            "Every device you enroll reaches every other one through the server.".to_string()
        }
        OverlayReach::Family => {
            "Each device reaches the server and nothing else on the network.".to_string()
        }
        OverlayReach::Team => {
            "Every device reaches the server and the endpoints it shares.".to_string()
        }
    }
}

#[uniffi::export]
pub fn overlay_client_config(
    address: String,
    server_public_key: String,
    server_endpoint: String,
) -> String {
    overlay_client_config_for(
        address,
        server_public_key,
        server_endpoint,
        OverlayReach::Solo,
    )
}

#[uniffi::export]
pub fn overlay_client_config_for(
    address: String,
    server_public_key: String,
    server_endpoint: String,
    reach: OverlayReach,
) -> String {
    format!(
        "[Interface]\nAddress = {address}/{OVERLAY_PREFIX_LENGTH}\n\n[Peer]\nPublicKey = {server_public_key}\nEndpoint = {server_endpoint}\nAllowedIPs = {}\nPersistentKeepalive = {OVERLAY_KEEPALIVE_SECONDS}\n",
        overlay_allowed_ips(reach)
    )
}

#[uniffi::export]
pub fn overlay_server_config(private_key: String, listen_port: u16) -> String {
    format!(
        "[Interface]\nPrivateKey = {private_key}\nAddress = {}/{OVERLAY_PREFIX_LENGTH}\nListenPort = {listen_port}\nPostUp = {FORWARDING_ON}\nPostDown = {FORWARDING_OFF}\n",
        overlay_server_address()
    )
}

const FORWARDING_ON: &str =
    "sysctl -w net.inet.ip.forwarding=1 2>/dev/null || sysctl -w net.ipv4.ip_forward=1";
const FORWARDING_OFF: &str = "true";

#[uniffi::export]
pub fn overlay_address_is_wellformed(address: String) -> bool {
    let Some(value) = ipv4_value(&address) else {
        return false;
    };
    let last = (1u32 << OVERLAY_HOST_BITS) - 1;
    let index = value.wrapping_sub(OVERLAY_BASE);
    value >= OVERLAY_BASE && index >= 2 && index < last
}

#[uniffi::export]
pub fn overlay_endpoint_is_wellformed(endpoint: String) -> bool {
    let Some((host, port)) = endpoint.rsplit_once(':') else {
        return false;
    };
    if let Some(inside) = host.strip_prefix('[').and_then(|it| it.strip_suffix(']')) {
        return port_is_wellformed(port)
            && !inside.is_empty()
            && inside
                .bytes()
                .all(|b| b.is_ascii_hexdigit() || b == b':' || b == b'.');
    }
    let port_is_one = port_is_wellformed(port);
    let host_is_one = !host.is_empty()
        && host.len() <= 253
        && host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
        && !host.starts_with('-')
        && !host.starts_with('.')
        && !host.ends_with('-');
    host_is_one && port_is_one
}

fn port_is_wellformed(port: &str) -> bool {
    port.parse::<u16>()
        .map(|it| it > 0 && port == it.to_string())
        .unwrap_or(false)
}

fn ipv4_value(text: &str) -> Option<u32> {
    let mut parts = text.split('.');
    let mut value = 0u32;
    for _ in 0..4 {
        let part = parts.next()?;
        if part.is_empty() || part.len() > 3 || !part.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        if part.len() > 1 && part.starts_with('0') {
            return None;
        }
        value = (value << 8) | u32::from(part.parse::<u8>().ok()?);
    }
    parts.next().is_none().then_some(value)
}

pub fn overlay_enroller_fingerprint(token: Option<&str>) -> String {
    use sha2::Digest;
    let mut hasher = sha2::Sha256::new();
    hasher.update(b"whelk-overlay-enroller-v1");
    hasher.update(token.unwrap_or_default().as_bytes());
    hasher
        .finalize()
        .iter()
        .take(16)
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[uniffi::export]
pub fn overlay_kernel_interface(name: String) -> String {
    std::fs::read_to_string(format!("/var/run/wireguard/{name}.name"))
        .map(|it| it.trim().to_string())
        .ok()
        .filter(|it| !it.is_empty())
        .unwrap_or(name)
}

#[uniffi::export]
pub fn overlay_default_listen_port() -> u16 {
    OVERLAY_LISTEN_PORT
}

fn address_of(index: u32) -> String {
    let value = OVERLAY_BASE + index;
    format!(
        "{}.{}.{}.{}",
        value >> 24,
        (value >> 16) & 0xff,
        (value >> 8) & 0xff,
        value & 0xff
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_overlay_sits_in_the_carrier_grade_nat_range() {
        assert_eq!(overlay_prefix(), "100.64.0.0/10");
        assert_eq!(overlay_server_address(), "100.64.0.1");
    }

    #[test]
    fn the_first_two_addresses_belong_to_the_network_and_the_server() {
        assert_eq!(overlay_address_for_index(0), None);
        assert_eq!(overlay_address_for_index(1), None);
        assert_eq!(overlay_address_for_index(2), Some("100.64.0.2".to_string()));
    }

    #[test]
    fn addresses_carry_across_an_octet_boundary() {
        assert_eq!(
            overlay_address_for_index(256),
            Some("100.64.1.0".to_string())
        );
        assert_eq!(
            overlay_address_for_index(65_536),
            Some("100.65.0.0".to_string())
        );
    }

    #[test]
    fn the_space_ends_before_the_broadcast_address() {
        let last = (1u32 << OVERLAY_HOST_BITS) - 1;
        assert_eq!(overlay_address_for_index(last), None);
        assert!(overlay_address_for_index(last - 1).is_some());
    }

    #[test]
    fn the_first_device_takes_the_first_free_address() {
        assert_eq!(overlay_next_index(vec![]), Some(2));
    }

    #[test]
    fn a_new_device_fills_a_gap_a_removed_one_left() {
        assert_eq!(overlay_next_index(vec![2, 4, 5]), Some(3));
    }

    #[test]
    fn a_run_with_no_gap_extends_it() {
        assert_eq!(overlay_next_index(vec![2, 3, 4]), Some(5));
    }

    #[test]
    fn a_repeated_or_out_of_range_entry_does_not_shift_the_answer() {
        assert_eq!(overlay_next_index(vec![2, 2, 3, 0, 1]), Some(4));
    }

    #[test]
    fn a_key_is_checked_for_shape_and_nothing_more() {
        assert!(overlay_public_key_is_wellformed(
            "xTIBA5rboUvnH4htodjb6e697QjLERt1NAB4mZqp8Dg=".into()
        ));
        assert!(!overlay_public_key_is_wellformed("too short".into()));
        assert!(!overlay_public_key_is_wellformed(
            "xTIBA5rboUvnH4htodjb6e697QjLERt1NAB4mZqp8D!=".into()
        ));
    }

    #[test]
    fn an_address_carrying_a_newline_is_not_an_address() {
        assert!(overlay_address_is_wellformed("100.64.0.2".into()));
        for hostile in [
            "100.64.0.2/10\nPostUp = touch /tmp/whelk-pwned #",
            "100.64.0.2\nPostUp = id",
            "100.64.0.2 ",
            "100.64.0.1",
            "010.64.0.2",
            "192.168.1.5",
            "100.64.0",
            "",
        ] {
            assert!(
                !overlay_address_is_wellformed(hostile.into()),
                "`{hostile}` reaches a wg-quick config that runs PostUp as root"
            );
        }
    }

    #[test]
    fn an_endpoint_carrying_a_newline_is_not_an_endpoint() {
        assert!(overlay_endpoint_is_wellformed(
            "server.example:51820".into()
        ));
        assert!(overlay_endpoint_is_wellformed("192.168.1.10:51820".into()));
        assert!(
            overlay_endpoint_is_wellformed("[fd00::1]:51820".into()),
            "a bracketed IPv6 endpoint is an endpoint, and refusing one reports an address the \
             server did send"
        );
        assert!(overlay_endpoint_is_wellformed("[::1]:51820".into()));
        for hostile in [
            "server.example:51820\nPostUp = id",
            "server.example",
            "server.example:0",
            "server.example:99999",
            ":51820",
            "-bad.example:51820",
            "server.example:51820 ",
            "[fd00::1]:0",
            "[]:51820",
            "[fd00::1]",
        ] {
            assert!(
                !overlay_endpoint_is_wellformed(hostile.into()),
                "`{hostile}` is written into the config as an Endpoint"
            );
        }
    }

    #[test]
    fn only_the_canonical_spelling_of_a_key_is_a_key() {
        let canonical = "xTIBA5rboUvnH4htodjb6e697QjLERt1NAB4mZqp8Dg=";
        assert!(overlay_public_key_is_wellformed(canonical.into()));

        let bytes = decode_key(canonical).expect("the canonical spelling decodes");
        // 32 bytes is 256 bits and 43 base64 characters carry 258, so the two
        // slack bits in the last character make three of every four last
        // characters a second spelling of a key a fourth already names. The
        // shared codec refuses those outright (RD-851): the roster compares
        // keys as strings, and one key must not take two rows; the sixteen with
        // clear slack bits are sixteen different keys.
        let mut refused = 0;
        for last in BASE64.iter() {
            let spelled = format!("{}{}=", &canonical[..42], *last as char);
            if spelled == canonical {
                continue;
            }
            match decode_key(&spelled) {
                Some(other) => assert_ne!(other, bytes, "`{spelled}` is a second spelling"),
                None => {
                    assert!(!overlay_public_key_is_wellformed(spelled.clone()));
                    refused += 1;
                }
            }
        }
        assert_eq!(
            refused, 48,
            "every spelling with slack bits set was refused"
        );
    }

    #[test]
    fn a_pad_in_the_middle_is_not_a_key() {
        assert!(!overlay_public_key_is_wellformed(
            "xTIBA5rboUvnH4htodjb6e697QjLERt1NAB4mZqp=Dg=".into()
        ));
    }

    #[test]
    fn a_client_config_names_the_server_as_its_only_peer() {
        let config = overlay_client_config(
            "100.64.0.2".into(),
            "xTIBA5rboUvnH4htodjb6e697QjLERt1NAB4mZqp8Dg=".into(),
            "server.example:51820".into(),
        );
        assert!(config.contains("Address = 100.64.0.2/10"));
        assert!(config.contains("AllowedIPs = 100.64.0.0/10"));
        assert!(config.contains("PersistentKeepalive = 25"));
        assert_eq!(
            config.matches("[Peer]").count(),
            1,
            "hub-spoke means one peer, so a client never learns another client"
        );
    }
}

#[uniffi::export]
pub fn overlay_public_key_for(private_key: String) -> Result<String, OverlayError> {
    let bytes = decode_key(&private_key).ok_or(OverlayError::MalformedPublicKey)?;
    let secret = x25519_dalek::StaticSecret::from(bytes);
    Ok(encode_key(
        x25519_dalek::PublicKey::from(&secret).to_bytes(),
    ))
}

#[uniffi::export]
pub fn overlay_encode_key(raw: Vec<u8>) -> Result<String, OverlayError> {
    let bytes: [u8; 32] = raw
        .try_into()
        .map_err(|_| OverlayError::MalformedPublicKey)?;
    Ok(encode_key(bytes))
}

#[cfg(test)]
const BASE64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn encode_key(bytes: [u8; 32]) -> String {
    crate::codec::base64_encode(&bytes, crate::codec::Alphabet::Standard)
}

/// Exactly the 44 characters a padded 32-byte key takes, decoded by the
/// shared codec, which refuses a non-canonical tail: two strings never name
/// one key.
fn decode_key(text: &str) -> Option<[u8; 32]> {
    if text.len() != 44 || !text.ends_with('=') {
        return None;
    }
    crate::codec::base64_decode(text, crate::codec::Alphabet::Standard)?
        .try_into()
        .ok()
}

#[cfg(test)]
mod key_tests {
    use super::*;

    #[test]
    fn a_private_key_derives_the_public_key_wireguard_would() {
        let private = "yAnz5TF+lXXJte14tji3zlMNq+hd2rYUIgJBgB3fBmk=";
        let public = overlay_public_key_for(private.into()).expect("derived");
        assert_eq!(public, "HIgo9xNzJMWLKASShiTqIybxZ0U3wGLiUeJ1PKf8ykw=");
    }

    #[test]
    fn a_derived_key_is_the_shape_the_enrollment_route_accepts() {
        let public = overlay_public_key_for("yAnz5TF+lXXJte14tji3zlMNq+hd2rYUIgJBgB3fBmk=".into())
            .expect("derived");
        assert!(overlay_public_key_is_wellformed(public));
    }

    #[test]
    fn something_that_is_not_a_key_derives_nothing() {
        assert_eq!(
            overlay_public_key_for("nonsense".into()),
            Err(OverlayError::MalformedPublicKey)
        );
    }

    #[test]
    fn thirty_two_bytes_round_trip_through_the_encoding() {
        let raw: Vec<u8> = (0u8..32).collect();
        let text = overlay_encode_key(raw.clone()).expect("encoded");
        assert_eq!(text.len(), 44);
        assert_eq!(decode_key(&text).map(|b| b.to_vec()), Some(raw));
    }

    #[test]
    fn a_key_of_the_wrong_length_is_refused_rather_than_padded() {
        assert_eq!(
            overlay_encode_key(vec![0u8; 31]),
            Err(OverlayError::MalformedPublicKey)
        );
    }
}

#[cfg(test)]
mod reach_tests {
    use super::*;

    const SERVER_KEY: &str = "xTIBA5rboUvnH4htodjb6e697QjLERt1NAB4mZqp8Dg=";

    #[test]
    fn family_lets_a_device_reach_the_server_and_nothing_else() {
        assert_eq!(overlay_allowed_ips(OverlayReach::Family), "100.64.0.1/32");
    }

    #[test]
    fn solo_and_team_let_a_device_reach_the_whole_overlay() {
        assert_eq!(overlay_allowed_ips(OverlayReach::Solo), "100.64.0.0/10");
        assert_eq!(overlay_allowed_ips(OverlayReach::Team), "100.64.0.0/10");
    }

    #[test]
    fn the_server_binds_every_peer_to_its_own_address() {
        assert_eq!(
            overlay_peer_allowed_ips("100.64.0.7".into()),
            "100.64.0.7/32",
            "a template widens what a client may reach, never what it may claim to be"
        );
    }

    #[test]
    fn a_family_config_carries_the_narrower_route() {
        let config = overlay_client_config_for(
            "100.64.0.2".into(),
            SERVER_KEY.into(),
            "server.example:51820".into(),
            OverlayReach::Family,
        );
        assert!(config.contains("AllowedIPs = 100.64.0.1/32"));
        assert!(!config.contains("AllowedIPs = 100.64.0.0/10"));
    }

    #[test]
    fn the_default_is_solo_so_an_unset_template_does_not_narrow_anything() {
        assert_eq!(overlay_reach_from_wire("".into()), OverlayReach::Solo);
        assert_eq!(
            overlay_reach_from_wire("nonsense".into()),
            OverlayReach::Solo
        );
        assert_eq!(
            overlay_client_config("100.64.0.2".into(), SERVER_KEY.into(), "s:1".into()),
            overlay_client_config_for(
                "100.64.0.2".into(),
                SERVER_KEY.into(),
                "s:1".into(),
                OverlayReach::Solo
            )
        );
    }

    #[test]
    fn every_template_round_trips_through_its_wire_name() {
        for reach in [OverlayReach::Solo, OverlayReach::Family, OverlayReach::Team] {
            assert_eq!(overlay_reach_from_wire(overlay_reach_wire(reach)), reach);
            assert!(!overlay_reach_sentence(reach).is_empty());
        }
    }
}

#[cfg(test)]
mod rfc7748_tests {
    use super::*;

    #[test]
    fn the_derivation_matches_rfc_7748_section_6_1() {
        let alice_private =
            hex_to_key("77076d0a7318a57d3c16c17251b26645df4c2f87ebc0992ab177fba51db92c2a");
        let alice_public = "hSDwCYkwp1R0i33ctD73Wg2/Og0mOBr066SpjqqbTmo=";
        assert_eq!(
            overlay_public_key_for(alice_private).expect("derives"),
            alice_public,
            "the vector is RFC 7748 section 6.1's, so this is checked against the standard rather than against itself"
        );

        let bob_private =
            hex_to_key("5dab087e624a8a4b79e17f8b83800ee66f3bb1292618b6fd1c2f8b27ff88e0eb");
        let bob_public = "3p7bfXt9wbTTW2HC7OQ1Nz+DQ8hbeGdNrfx+FG+IK08=";
        assert_eq!(
            overlay_public_key_for(bob_private).expect("derives"),
            bob_public
        );
    }

    fn hex_to_key(hex: &str) -> String {
        let bytes: Vec<u8> = (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).expect("hex"))
            .collect();
        overlay_encode_key(bytes).expect("thirty-two bytes")
    }
}
