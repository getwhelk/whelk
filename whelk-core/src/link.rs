pub const MAX_LINK_TEXT: usize = 4000;
const MAX_CONVERSATION_ID: usize = 128;

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum LinkSettingsSection {
    Server,
    Appearance,
    Sync,
    Privacy,
}

impl LinkSettingsSection {
    pub const ALL: [Self; 4] = [Self::Server, Self::Appearance, Self::Sync, Self::Privacy];

    pub fn name(self) -> &'static str {
        match self {
            Self::Server => "server",
            Self::Appearance => "appearance",
            Self::Sync => "sync",
            Self::Privacy => "privacy",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum WhelkLink {
    NewChat {
        text: Option<String>,
    },
    Conversation {
        id: String,
    },
    Settings {
        section: Option<LinkSettingsSection>,
    },
}

#[uniffi::export]
pub fn parse_whelk_link(url: String) -> Option<WhelkLink> {
    let rest = strip_scheme(url.trim())?;
    let rest = rest.split('#').next().unwrap_or_default();
    let (location, query) = rest.split_once('?').unwrap_or((rest, ""));
    let mut segments = location.split('/').filter(|segment| !segment.is_empty());
    let host = segments.next()?.to_ascii_lowercase();
    let path: Vec<&str> = segments.collect();
    match (host.as_str(), path.as_slice()) {
        ("new", []) => Some(WhelkLink::NewChat {
            text: new_chat_text(query)?,
        }),
        ("conversation", [id]) if is_conversation_id(id) => Some(WhelkLink::Conversation {
            id: (*id).to_string(),
        }),
        ("settings", []) => Some(WhelkLink::Settings { section: None }),
        ("settings", [name]) => LinkSettingsSection::ALL
            .into_iter()
            .find(|section| section.name().eq_ignore_ascii_case(name))
            .map(|section| WhelkLink::Settings {
                section: Some(section),
            }),
        _ => None,
    }
}

#[uniffi::export]
pub fn link_settings_section_name(section: LinkSettingsSection) -> String {
    section.name().to_string()
}

fn strip_scheme(url: &str) -> Option<&str> {
    let prefix = url.get(..8)?;
    prefix.eq_ignore_ascii_case("whelk://").then(|| &url[8..])
}

fn new_chat_text(query: &str) -> Option<Option<String>> {
    let Some(raw) = query.split('&').find_map(|pair| pair.strip_prefix("text=")) else {
        return Some(None);
    };
    let text = percent_decode(raw)?;
    if text.chars().count() > MAX_LINK_TEXT {
        return None;
    }
    Some(Some(text).filter(|text| !text.trim().is_empty()))
}

fn is_conversation_id(id: &str) -> bool {
    id.len() <= MAX_CONVERSATION_ID
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
}

fn percent_decode(raw: &str) -> Option<String> {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'%' => {
                let hex = raw.get(index + 1..index + 3)?;
                out.push(u8::from_str_radix(hex, 16).ok()?);
                index += 3;
            }
            b'+' => {
                out.push(b' ');
                index += 1;
            }
            byte => {
                out.push(byte);
                index += 1;
            }
        }
    }
    String::from_utf8(out).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(url: &str) -> Option<WhelkLink> {
        parse_whelk_link(url.to_string())
    }

    #[test]
    fn text_over_the_limit_opens_nothing() {
        let long = "a".repeat(MAX_LINK_TEXT + 1);
        assert_eq!(parse(&format!("whelk://new?text={long}")), None);
        let full = "a".repeat(MAX_LINK_TEXT);
        assert!(parse(&format!("whelk://new?text={full}")).is_some());
    }

    #[test]
    fn the_text_limit_counts_characters_not_bytes() {
        let full = "%C3%A9".repeat(MAX_LINK_TEXT);
        assert!(parse(&format!("whelk://new?text={full}")).is_some());
        let over = "%C3%A9".repeat(MAX_LINK_TEXT + 1);
        assert_eq!(parse(&format!("whelk://new?text={over}")), None);
    }

    #[test]
    fn a_broken_escape_opens_nothing() {
        assert_eq!(parse("whelk://new?text=%zz"), None);
        assert_eq!(parse("whelk://new?text=%e2%82"), None);
        assert_eq!(parse("whelk://new?text=%4"), None);
    }

    #[test]
    fn every_section_name_parses_back_to_its_section() {
        for section in LinkSettingsSection::ALL {
            let url = format!("whelk://settings/{}", link_settings_section_name(section));
            assert_eq!(
                parse(&url),
                Some(WhelkLink::Settings {
                    section: Some(section)
                })
            );
        }
    }
}
