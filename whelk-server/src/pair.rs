use std::collections::HashMap;
use std::net::{Ipv4Addr, SocketAddr};

const DEFAULT_PORT: u16 = 41235;

pub fn pairing_url(
    addr: SocketAddr,
    token: Option<&str>,
    workspace: Option<String>,
    device_key: Option<String>,
) -> Result<String, String> {
    if addr.ip().is_loopback() || addr.ip().is_unspecified() {
        return Err(
            "Whelk Server listens on loopback, which a phone cannot reach, so there is no pairing code yet. Run `whelk server install --host <address>` with the address a phone reaches this machine on, such as its Tailscale address."
                .to_string(),
        );
    }
    let token = token
        .map(str::trim)
        .filter(|t| !t.is_empty() && *t != "dev-token")
        .ok_or(
            "server.env holds no WHELK_SERVER_TOKEN, so a phone could not authenticate. Set one with `openssl rand -hex 32`, then restart Whelk Server.",
        )?;
    let made = whelk_core::pairing::encode_pairing_code(
        vec![whelk_core::pairing::RosterEntry {
            name: Some("Whelk Server".to_string()),
            urls: vec![format!("http://{addr}")],
            token: Some(token.to_string()),
            kind: Some(whelk_core::server_kind::KIND_WHELK_HUB.to_string()),
            workspace,
            device_key,
        }],
        None,
        None,
        Vec::new(),
        None,
    );
    made.url.ok_or_else(|| {
        format!(
            "the server's address and token could not be written as a pairing code: {:?}",
            made.problem
        )
    })
}

/// Build a `whelk://seat` link server-side from the server's configured
/// reachable host, so a seat code never carries the loopback address a browser
/// on the server machine would use. An override url must pass the same
/// loopback check. The host rule is whelk-core's, shared with the pair path.
pub fn seat_link(
    code: &str,
    label: Option<String>,
    override_url: Option<&str>,
) -> Result<String, String> {
    let base = match override_url.map(str::trim).filter(|u| !u.is_empty()) {
        Some(url) => url.to_string(),
        None => {
            let file = load_env_file();
            let host = resolve_host(value(&file, "WHELK_SERVER_HOST").as_deref());
            let port = value(&file, "WHELK_SERVER_PORT")
                .and_then(|s| s.trim().parse::<u16>().ok())
                .unwrap_or(DEFAULT_PORT);
            format!("http://{}", SocketAddr::from((host, port)))
        }
    };
    if let Some(problem) = whelk_core::seat_invite::reachable_host_problem(&base) {
        return Err(problem);
    }
    Ok(whelk_core::seat_invite::encode_seat_invite(
        whelk_core::seat_invite::SeatInvite {
            url: base,
            code: code.to_string(),
            label,
        },
    ))
}

pub fn unicode_qr(data: &str) -> Option<String> {
    use qrcode::render::unicode;
    let code = qrcode::QrCode::new(data).ok()?;
    Some(code.render::<unicode::Dense1x2>().quiet_zone(true).build())
}

fn unquote(value: &str) -> String {
    let value = value.trim();
    let bytes = value.as_bytes();
    if bytes.len() >= 2
        && (bytes[0] == b'\'' || bytes[0] == b'"')
        && bytes[bytes.len() - 1] == bytes[0]
    {
        return value[1..value.len() - 1].to_string();
    }
    value.to_string()
}

fn load_env_file() -> HashMap<String, String> {
    let mut map = HashMap::new();
    let Some(path) = crate::settings::env_file() else {
        return map;
    };
    let Ok(text) = std::fs::read_to_string(&path) else {
        return map;
    };
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some((key, value)) = line.split_once('=') {
            map.insert(key.trim().to_string(), unquote(value));
        }
    }
    map
}

fn value(file: &HashMap<String, String>, key: &str) -> Option<String> {
    std::env::var(key)
        .ok()
        .filter(|v| !v.trim().is_empty())
        .or_else(|| file.get(key).cloned())
}

fn resolve_host(raw: Option<&str>) -> Ipv4Addr {
    raw.and_then(|s| s.trim().parse::<Ipv4Addr>().ok())
        .unwrap_or(Ipv4Addr::LOCALHOST)
}

pub fn command() -> i32 {
    let file = load_env_file();
    let host = resolve_host(value(&file, "WHELK_SERVER_HOST").as_deref());
    let port = value(&file, "WHELK_SERVER_PORT")
        .and_then(|s| s.trim().parse::<u16>().ok())
        .unwrap_or(DEFAULT_PORT);
    let token = value(&file, "WHELK_SERVER_TOKEN");
    let workspace = value(&file, "WHELK_SERVER_WORKSPACE");
    let device_key = crate::licensing::Licensing::open(crate::licensing::state_path())
        .ensure_device_public_key();
    match pairing_url(
        SocketAddr::from((host, port)),
        token.as_deref(),
        workspace,
        device_key,
    ) {
        Ok(url) => {
            println!("{url}");
            if let Some(qr) = unicode_qr(&url) {
                println!("{qr}");
            }
            0
        }
        Err(why) => {
            eprintln!("{why}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn addr(s: &str) -> SocketAddr {
        SocketAddr::from((s.parse::<Ipv4Addr>().unwrap(), DEFAULT_PORT))
    }

    #[test]
    fn a_loopback_bind_has_no_code_and_names_the_fix() {
        let why = pairing_url(addr("127.0.0.1"), Some("t"), None, None).unwrap_err();
        assert!(why.contains("loopback") && why.contains("--host"));
    }

    #[test]
    fn a_missing_token_names_the_fix() {
        let why = pairing_url(addr("100.64.0.2"), None, None, None).unwrap_err();
        assert!(why.contains("WHELK_SERVER_TOKEN"));
        let why = pairing_url(addr("100.64.0.2"), Some("dev-token"), None, None).unwrap_err();
        assert!(why.contains("WHELK_SERVER_TOKEN"));
    }

    #[test]
    fn a_reachable_server_with_a_token_makes_a_whelk_code() {
        let url = pairing_url(
            addr("100.64.0.2"),
            Some("abc"),
            Some("/srv/work".to_string()),
            None,
        )
        .unwrap();
        assert!(url.starts_with("whelk://"));
        assert!(unicode_qr(&url).is_some());
    }

    #[test]
    fn the_code_carries_the_token_the_workspace_and_the_device_key() {
        let url = pairing_url(
            addr("100.64.0.2"),
            Some("secret-token"),
            Some("/srv/work".to_string()),
            Some("abcdef0123".to_string()),
        )
        .unwrap();
        let decoded = whelk_core::pairing::decode_pairing_code(url);
        let code = decoded.code.expect("the code decodes");
        let entry = code.servers.first().expect("one roster entry");
        assert_eq!(entry.token.as_deref(), Some("secret-token"));
        assert_eq!(entry.workspace.as_deref(), Some("/srv/work"));
        assert_eq!(
            entry.device_key.as_deref(),
            Some("abcdef0123"),
            "the pairing code carries the server device key so a client can verify a free seat"
        );
        assert!(entry.urls.iter().any(|u| u.contains("100.64.0.2")));
    }

    #[test]
    fn a_seat_link_from_an_override_host_carries_the_reachable_address() {
        let link = seat_link("invite-1", None, Some("http://100.64.0.2:41235")).unwrap();
        let invite = whelk_core::seat_invite::decode_seat_invite(link).expect("a seat link");
        assert_eq!(invite.code, "invite-1");
        assert_eq!(invite.url, "http://100.64.0.2:41235");
    }

    #[test]
    fn a_seat_link_refuses_a_loopback_override_with_the_fix() {
        let why = seat_link("invite-1", None, Some("http://127.0.0.1:41235")).unwrap_err();
        assert!(why.contains("install --host"), "{why}");
    }

    #[test]
    fn a_non_ipv4_host_falls_back_to_loopback_and_names_the_fix() {
        assert_eq!(resolve_host(Some("example.com")), Ipv4Addr::LOCALHOST);
        assert_eq!(resolve_host(None), Ipv4Addr::LOCALHOST);
        let host = resolve_host(Some("not-an-address"));
        let why = pairing_url(
            SocketAddr::from((host, DEFAULT_PORT)),
            Some("t"),
            None,
            None,
        )
        .unwrap_err();
        assert!(
            why.contains("loopback") && why.contains("--host"),
            "a host that is not IPv4 falls back to loopback and states the fix: {why}"
        );
    }
}
