use serde::{Deserialize, Serialize};

const SCHEME: &str = "whelk://watch?blob=";
const SHARE_PREFIX: &str = "shr_";
const MAX_SHARE: usize = 128;
const MAX_TITLE: usize = 200;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct WatchLink {
    pub url: String,
    pub share: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
}

pub fn is_share_token(share: &str) -> bool {
    share.len() > SHARE_PREFIX.len()
        && share.len() <= MAX_SHARE
        && share.starts_with(SHARE_PREFIX)
        && share
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
}

#[uniffi::export]
pub fn encode_watch_link(link: WatchLink) -> String {
    let json = serde_json::to_vec(&link).unwrap_or_default();
    format!("{SCHEME}{}", crate::signature::encode_base64_url(&json))
}

#[uniffi::export]
pub fn decode_watch_link(text: String) -> Option<WatchLink> {
    let trimmed = text.trim();
    let blob = blob_of(trimmed).unwrap_or(trimmed);
    let bytes = crate::signature::decode_base64_url(blob)?;
    let link: WatchLink = serde_json::from_slice(&bytes).ok()?;
    let scheme_ok = ["http://", "https://"].iter().any(|scheme| {
        link.url
            .get(..scheme.len())
            .is_some_and(|head| head.eq_ignore_ascii_case(scheme))
    });
    if !scheme_ok || !is_share_token(&link.share) {
        return None;
    }
    let title = link
        .title
        .map(|title| title.trim().chars().take(MAX_TITLE).collect::<String>())
        .filter(|title| !title.is_empty());
    Some(WatchLink { title, ..link })
}

#[uniffi::export]
pub fn watch_servers(link_url: String, servers: Vec<String>) -> Vec<String> {
    let wanted = crate::seat_invite::host_of(&link_url).map(|host| host.to_ascii_lowercase());
    let same_host = |server: &String| {
        crate::seat_invite::host_of(server).map(|host| host.to_ascii_lowercase()) == wanted
    };
    let mut ordered: Vec<String> = Vec::new();
    for server in servers
        .iter()
        .filter(|server| same_host(server))
        .chain(servers.iter().filter(|server| !same_host(server)))
    {
        if !ordered.contains(server) {
            ordered.push(server.clone());
        }
    }
    ordered
}

fn blob_of(input: &str) -> Option<&str> {
    if !input.to_ascii_lowercase().starts_with("whelk://watch?") {
        return None;
    }
    let query = input.split_once('?')?.1;
    query
        .split('&')
        .find_map(|pair| pair.strip_prefix("blob="))
        .filter(|value| !value.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link() -> WatchLink {
        WatchLink {
            url: "http://mac-mini.local:41235".into(),
            share: "shr_GwBdDBbsDJuyVJ8PQEOZgSR_e5h-t2iS".into(),
            title: Some("Fix the flaky test".into()),
        }
    }

    fn encoded(json: &str) -> String {
        format!(
            "{SCHEME}{}",
            crate::signature::encode_base64_url(json.as_bytes())
        )
    }

    #[test]
    fn a_watch_link_round_trips() {
        let text = encode_watch_link(link());
        assert!(text.starts_with(SCHEME));
        assert_eq!(decode_watch_link(text), Some(link()));
    }

    #[test]
    fn a_bare_blob_and_a_noisy_link_decode() {
        let text = encode_watch_link(link());
        let blob = text.strip_prefix(SCHEME).unwrap().to_string();
        assert_eq!(decode_watch_link(blob), Some(link()));
        assert_eq!(decode_watch_link(format!("{text}&utm=x")), Some(link()));
    }

    #[test]
    fn a_share_token_with_path_characters_is_refused() {
        for share in [
            "shr_../../session/x/message",
            "shr_a b",
            "shr_",
            "abc",
            "shr_a?b",
        ] {
            let json = format!(r#"{{"url":"http://h:1","share":"{share}"}}"#);
            assert_eq!(decode_watch_link(encoded(&json)), None, "{share}");
        }
    }

    #[test]
    fn a_url_that_is_not_http_is_refused() {
        let json = r#"{"url":"file:///etc/passwd","share":"shr_abc"}"#;
        assert_eq!(decode_watch_link(encoded(json)), None);
    }

    #[test]
    fn the_title_is_trimmed_and_capped() {
        let long = "a".repeat(MAX_TITLE + 50);
        let json = format!(r#"{{"url":"http://h:1","share":"shr_abc","title":"  {long}  "}}"#);
        let decoded = decode_watch_link(encoded(&json)).unwrap();
        assert_eq!(decoded.title.map(|t| t.chars().count()), Some(MAX_TITLE));
        let blank = r#"{"url":"http://h:1","share":"shr_abc","title":"   "}"#;
        assert_eq!(decode_watch_link(encoded(blank)).unwrap().title, None);
    }

    #[test]
    fn other_hosts_and_junk_are_refused() {
        assert_eq!(decode_watch_link("not a link".into()), None);
        assert_eq!(decode_watch_link("whelk://watch?blob=".into()), None);
        assert_eq!(decode_watch_link("whelk://seat?blob=abc".into()), None);
    }

    #[test]
    fn the_server_on_the_link_host_is_tried_first() {
        let servers = vec![
            "http://100.64.0.1:41235".to_string(),
            "http://Mac-Mini.local:41235/".to_string(),
            "http://100.64.0.1:41235".to_string(),
        ];
        assert_eq!(
            watch_servers("http://mac-mini.local:41235".into(), servers),
            vec![
                "http://Mac-Mini.local:41235/".to_string(),
                "http://100.64.0.1:41235".to_string(),
            ]
        );
        assert!(watch_servers("http://h:1".into(), Vec::new()).is_empty());
    }
}
