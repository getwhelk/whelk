use serde::{Deserialize, Serialize};
use std::net::IpAddr;

/// The host a seat invite points at, pulled from a URL string. Returns a reason
/// when the host cannot reach a phone, so a seat code never carries a dead or
/// loopback address. The pair path refuses the same hosts (whelk-server
/// pair.rs), so both front doors share one rule (tenet 5).
pub fn reachable_host_problem(url: &str) -> Option<String> {
    let host = match host_of(url) {
        Some(host) if !host.is_empty() => host,
        _ => {
            return Some(
                "The server has no reachable address to put in a seat code. Set one with `whelk server install --host <address>`, such as its Tailscale address."
                    .to_string(),
            );
        }
    };
    let bad = host.eq_ignore_ascii_case("localhost")
        || host
            .parse::<IpAddr>()
            .map(|ip| ip.is_loopback() || ip.is_unspecified())
            .unwrap_or(false);
    if bad {
        return Some(format!(
            "{host} is loopback, which a phone cannot reach, so there is no seat code yet. Run `whelk server install --host <address>` with the address a phone reaches this machine on, such as its Tailscale address."
        ));
    }
    None
}

pub(crate) fn host_of(url: &str) -> Option<String> {
    let after_scheme = url
        .trim()
        .split_once("://")
        .map_or(url.trim(), |(_, rest)| rest);
    let authority = after_scheme
        .split(['/', '?', '#'])
        .next()
        .unwrap_or_default();
    let authority = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    if let Some(rest) = authority.strip_prefix('[') {
        return rest.split_once(']').map(|(host, _)| host.to_string());
    }
    Some(
        authority
            .rsplit_once(':')
            .map_or(authority, |(host, _)| host)
            .to_string(),
    )
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct SeatInvite {
    pub url: String,
    pub code: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

const SCHEME: &str = "whelk://seat?blob=";

#[uniffi::export]
pub fn encode_seat_invite(invite: SeatInvite) -> String {
    let json = serde_json::to_vec(&invite).unwrap_or_default();
    format!("{SCHEME}{}", crate::signature::encode_base64_url(&json))
}

#[uniffi::export]
pub fn decode_seat_invite(text: String) -> Option<SeatInvite> {
    let trimmed = text.trim();
    let blob = match blob_of(trimmed) {
        Some(blob) => blob,
        None => trimmed,
    };
    let bytes = crate::signature::decode_base64_url(blob)?;
    serde_json::from_slice(&bytes).ok()
}

fn blob_of(input: &str) -> Option<&str> {
    if !input.to_ascii_lowercase().starts_with("whelk://seat?") {
        return None;
    }
    let query = input.split_once('?')?.1;
    for pair in query.split('&') {
        if let Some(value) = pair.strip_prefix("blob=") {
            if !value.is_empty() {
                return Some(value);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn invite() -> SeatInvite {
        SeatInvite {
            url: "https://mac-mini.local:41235".into(),
            code: "invite-123".into(),
            label: Some("Acme".into()),
        }
    }

    #[test]
    fn an_old_blob_that_still_carries_a_token_decodes_and_drops_it() {
        let blob = crate::signature::encode_base64_url(
            br#"{"url":"https://mac-mini.local:41235","token":"bearer-abc","code":"invite-123","label":"Acme"}"#,
        );
        let link = format!("whelk://seat?blob={blob}");
        assert_eq!(decode_seat_invite(link), Some(invite()));
    }

    #[test]
    fn a_seat_invite_round_trips_through_a_link() {
        let link = encode_seat_invite(invite());
        assert!(link.starts_with("whelk://seat?blob="));
        assert_eq!(decode_seat_invite(link), Some(invite()));
    }

    #[test]
    fn a_bare_blob_decodes_too() {
        let link = encode_seat_invite(invite());
        let blob = link.strip_prefix(SCHEME).unwrap();
        assert_eq!(decode_seat_invite(blob.to_string()), Some(invite()));
    }

    #[test]
    fn a_link_with_trailing_query_reads_only_the_blob() {
        let link = encode_seat_invite(invite());
        let noisy = format!("{link}&utm=share");
        assert_eq!(decode_seat_invite(noisy), Some(invite()));
    }

    #[test]
    fn junk_is_refused_rather_than_guessed() {
        assert_eq!(decode_seat_invite("not a link".into()), None);
        assert_eq!(decode_seat_invite("whelk://seat?blob=".into()), None);
        assert_eq!(decode_seat_invite("whelk://pair?blob=abc".into()), None);
    }

    #[test]
    fn a_reachable_host_passes_the_check() {
        assert_eq!(reachable_host_problem("http://100.64.0.2:41235"), None);
        assert_eq!(
            reachable_host_problem("https://mac-mini.tailnet.ts.net"),
            None
        );
        assert_eq!(reachable_host_problem("http://192.168.1.10:41235/"), None);
        assert_eq!(reachable_host_problem("http://[2001:db8::1]:41235"), None);
    }

    #[test]
    fn a_loopback_or_unspecified_host_is_refused_with_the_fix() {
        for url in [
            "http://127.0.0.1:41235",
            "http://localhost:41235",
            "http://LOCALHOST",
            "http://0.0.0.0:41235",
            "http://[::1]:41235",
            "https://[::]:41235",
        ] {
            let why =
                reachable_host_problem(url).unwrap_or_else(|| panic!("{url} must be refused"));
            assert!(why.contains("install --host"), "{url}: {why}");
        }
    }

    #[test]
    fn an_empty_or_unparseable_url_names_the_fix() {
        assert!(reachable_host_problem("").is_some());
        assert!(reachable_host_problem("http://").is_some());
    }
}
