use crate::policy::TeamPolicy;
use crate::server_kind::{
    KIND_ACP_DSH, KIND_ANTHROPIC, KIND_ON_DEVICE, KIND_OPENAI_COMPAT, KIND_OPENCODE, KIND_PI,
    KIND_WHELK_HUB,
};
use serde::{Deserialize, Serialize};

pub const VERSION_SINGLE: u32 = 1;
pub const VERSION_ROSTER: u32 = 2;

pub const MAX_CANDIDATES: usize = 8;

pub const MAX_SERVERS: usize = 12;

pub const MAX_PRESETS: usize = 12;

pub const MAX_CODE_BYTES: usize = 1273;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct RosterEntry {
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub name: Option<String>,
    pub urls: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub token: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub kind: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub workspace: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub device_key: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, uniffi::Record)]
pub struct OverlayInvite {
    pub endpoint: String,
    pub public_key: String,
    #[serde(default = "solo")]
    pub reach: String,
}

fn solo() -> String {
    "solo".to_string()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct PairingCode {
    pub version: u32,
    pub servers: Vec<RosterEntry>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub policy: Option<TeamPolicy>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub overlay: Option<OverlayInvite>,
    #[serde(skip_serializing_if = "Vec::is_empty", default)]
    pub presets: Vec<crate::preset::SharedPreset>,
    #[serde(skip, default)]
    pub presets_refused: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Enum)]
pub enum PairingProblem {
    Malformed,
    UnsupportedVersion { version: u32 },
    NoUsableUrl,
    UnsupportedKind { kind: String },
    CloudKeyInCode { kind: String },
    TooManyEntries,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PairingDecode {
    pub code: Option<PairingCode>,
    pub problem: Option<PairingProblem>,
}

#[derive(Deserialize)]
struct Wire {
    version: u32,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    urls: Option<Vec<String>>,
    #[serde(default)]
    token: Option<String>,
    #[serde(default)]
    kind: Option<String>,
    #[serde(default)]
    workspace: Option<String>,
    #[serde(default)]
    device_key: Option<String>,
    #[serde(default)]
    servers: Option<Vec<RosterEntry>>,
    #[serde(default)]
    label: Option<String>,
    #[serde(default)]
    policy: Option<TeamPolicy>,
    #[serde(default)]
    overlay: Option<OverlayInvite>,
    #[serde(default)]
    presets: Option<Vec<crate::preset::SharedPreset>>,
}

fn cloud_kind(kind: &str) -> Option<bool> {
    match kind {
        KIND_OPENAI_COMPAT | KIND_ON_DEVICE => Some(false),
        KIND_OPENCODE | KIND_WHELK_HUB | KIND_PI | KIND_ACP_DSH => Some(false),
        KIND_ANTHROPIC => Some(true),
        _ => None,
    }
}

fn pairable_in_a_version_one_code(kind: &str) -> bool {
    matches!(kind, KIND_OPENCODE | KIND_WHELK_HUB | KIND_ACP_DSH)
}

fn carried_workspace(workspace: Option<String>) -> Option<String> {
    workspace
        .map(|path| path.trim().to_string())
        .filter(|path| !path.is_empty())
}

#[uniffi::export]
pub fn decode_pairing_code(raw: String) -> PairingDecode {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return refused(PairingProblem::Malformed);
    }
    let Some(encoded) = encoded_payload(trimmed) else {
        return refused(PairingProblem::Malformed);
    };
    let Some(bytes) = decode_base64_url(&encoded) else {
        return refused(PairingProblem::Malformed);
    };
    let Ok(wire) = serde_json::from_slice::<Wire>(&bytes) else {
        return refused(PairingProblem::Malformed);
    };
    if wire.version != VERSION_SINGLE && wire.version != VERSION_ROSTER {
        return refused(PairingProblem::UnsupportedVersion {
            version: wire.version,
        });
    }

    let entries = match wire.version {
        VERSION_SINGLE => {
            let kind = wire.kind.unwrap_or_else(|| KIND_OPENCODE.to_string());
            if !pairable_in_a_version_one_code(&kind) {
                return refused(PairingProblem::UnsupportedKind { kind });
            }
            vec![RosterEntry {
                name: wire.name,
                urls: wire.urls.unwrap_or_default(),
                token: wire.token,
                kind: Some(kind),
                workspace: carried_workspace(wire.workspace),
                device_key: wire.device_key,
            }]
        }
        _ => wire.servers.unwrap_or_default(),
    };

    if entries.is_empty() {
        return refused(PairingProblem::NoUsableUrl);
    }
    if entries.len() > MAX_SERVERS {
        return refused(PairingProblem::TooManyEntries);
    }

    let presets = wire.presets.unwrap_or_default();
    if presets.len() > MAX_PRESETS {
        return refused(PairingProblem::TooManyEntries);
    }
    let carried = presets.len();
    let readable_presets: Vec<_> = presets
        .into_iter()
        .filter(|p| p.version <= crate::preset::CURRENT_VERSION)
        .collect();
    let refused_presets = (carried - readable_presets.len()) as u32;

    let mut servers = Vec::with_capacity(entries.len());
    for entry in entries {
        let kind = entry
            .kind
            .clone()
            .unwrap_or_else(|| KIND_OPENAI_COMPAT.to_string());
        let Some(is_cloud) = cloud_kind(&kind) else {
            return refused(PairingProblem::UnsupportedKind { kind });
        };
        if is_cloud && entry.token.is_some() {
            return refused(PairingProblem::CloudKeyInCode { kind });
        }
        if entry.urls.len() > MAX_CANDIDATES {
            return refused(PairingProblem::TooManyEntries);
        }
        let usable = usable_urls(&entry.urls);
        if usable.is_empty() {
            return refused(PairingProblem::NoUsableUrl);
        }
        servers.push(RosterEntry {
            name: entry.name,
            urls: usable,
            token: entry.token,
            kind: Some(kind),
            workspace: carried_workspace(entry.workspace),
            device_key: entry.device_key,
        });
    }

    PairingDecode {
        code: Some(PairingCode {
            version: wire.version,
            servers,
            label: wire.label,
            policy: if wire.version == VERSION_ROSTER {
                wire.policy
            } else {
                None
            },
            overlay: if wire.version == VERSION_ROSTER {
                wire.overlay
            } else {
                None
            },
            presets: if wire.version == VERSION_ROSTER {
                readable_presets
            } else {
                Vec::new()
            },
            presets_refused: if wire.version == VERSION_ROSTER {
                refused_presets
            } else {
                0
            },
        }),
        problem: None,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum ConnectionCode {
    Seat {
        invite: crate::seat_invite::SeatInvite,
    },
    Pairing {
        code: PairingCode,
    },
    Unrecognized {
        problem: PairingProblem,
    },
}

/// Decode one scanned or pasted code, whatever its shape. This is the single
/// front door that folds the seat invite and the pairing code, so each client
/// reads one input and never shows two add-a-server paths. A seat invite wins
/// first: it carries url and code, which a pairing code never does, and a
/// pairing code carries a version, which a seat invite never does, so the two
/// shapes do not collide.
#[uniffi::export]
pub fn decode_connection_code(raw: String) -> ConnectionCode {
    if let Some(invite) = crate::seat_invite::decode_seat_invite(raw.clone()) {
        return ConnectionCode::Seat { invite };
    }
    let decode = decode_pairing_code(raw);
    if let Some(code) = decode.code {
        return ConnectionCode::Pairing { code };
    }
    ConnectionCode::Unrecognized {
        problem: decode.problem.unwrap_or(PairingProblem::Malformed),
    }
}

fn usable_urls(urls: &[String]) -> Vec<String> {
    urls.iter()
        .filter_map(|raw| {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return None;
            }
            match trimmed.split_once("://") {
                Some((scheme, rest)) => {
                    let scheme = scheme.to_ascii_lowercase();
                    if (scheme == "http" || scheme == "https") && !rest.is_empty() {
                        Some(format!("{scheme}://{rest}"))
                    } else {
                        None
                    }
                }
                None => Some(format!("http://{trimmed}")),
            }
        })
        .take(MAX_CANDIDATES)
        .collect()
}

fn encoded_payload(input: &str) -> Option<String> {
    if !input.to_ascii_lowercase().starts_with("whelk://") {
        return Some(input.to_string());
    }
    let rest = &input[8..];
    let (host, query) = rest.split_once('?')?;
    if !host.eq_ignore_ascii_case("pair") {
        return None;
    }
    for pair in query.split('&') {
        if let Some(value) = pair.strip_prefix("blob=") {
            if !value.is_empty() {
                return Some(value.to_string());
            }
        }
    }
    None
}

fn refused(problem: PairingProblem) -> PairingDecode {
    PairingDecode {
        code: None,
        problem: Some(problem),
    }
}

const URL_ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

fn decode_base64_url(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let mut accumulator: u32 = 0;
    let mut bits: u32 = 0;
    for byte in text.bytes() {
        if byte == b'=' {
            break;
        }
        let value = URL_ALPHABET.iter().position(|c| *c == byte)? as u32;
        accumulator = (accumulator << 6) | value;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((accumulator >> bits) as u8);
        }
    }
    if bits >= 6 || (accumulator & ((1 << bits) - 1)) != 0 {
        return None;
    }
    Some(out)
}

const OVERLAY_INVITE_KEY: &str = "whelk.overlay.invite";

#[uniffi::export]
pub fn overlay_invite_storage_key() -> String {
    OVERLAY_INVITE_KEY.to_string()
}

#[uniffi::export]
pub fn overlay_invite_encode(invite: OverlayInvite) -> String {
    serde_json::to_string(&invite).unwrap_or_default()
}

#[uniffi::export]
pub fn overlay_invite_decode(raw: String) -> Option<OverlayInvite> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let invite: OverlayInvite = serde_json::from_str(trimmed).ok()?;
    (!invite.endpoint.trim().is_empty() && !invite.public_key.trim().is_empty()).then_some(invite)
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PairingEncode {
    pub url: Option<String>,
    pub problem: Option<PairingProblem>,
}

#[uniffi::export]
pub fn encode_pairing_code(
    servers: Vec<RosterEntry>,
    label: Option<String>,
    policy: Option<TeamPolicy>,
    presets: Vec<crate::preset::SharedPreset>,
    overlay: Option<OverlayInvite>,
) -> PairingEncode {
    if servers.is_empty() {
        return PairingEncode {
            url: None,
            problem: Some(PairingProblem::NoUsableUrl),
        };
    }
    if servers.len() > MAX_SERVERS {
        return PairingEncode {
            url: None,
            problem: Some(PairingProblem::TooManyEntries),
        };
    }
    if presets.len() > MAX_PRESETS {
        return PairingEncode {
            url: None,
            problem: Some(PairingProblem::TooManyEntries),
        };
    }

    let mut entries = Vec::with_capacity(servers.len());
    for server in servers {
        let kind = server
            .kind
            .clone()
            .unwrap_or_else(|| KIND_OPENAI_COMPAT.to_string());
        let Some(is_cloud) = cloud_kind(&kind) else {
            return PairingEncode {
                url: None,
                problem: Some(PairingProblem::UnsupportedKind { kind }),
            };
        };
        if is_cloud && server.token.is_some() {
            return PairingEncode {
                url: None,
                problem: Some(PairingProblem::CloudKeyInCode { kind }),
            };
        }
        let usable = usable_urls(&server.urls);
        if usable.is_empty() {
            return PairingEncode {
                url: None,
                problem: Some(PairingProblem::NoUsableUrl),
            };
        }
        entries.push(RosterEntry {
            name: server.name,
            urls: usable,
            token: server.token,
            kind: Some(kind),
            workspace: carried_workspace(server.workspace),
            device_key: server.device_key,
        });
    }

    let code = PairingCode {
        version: VERSION_ROSTER,
        servers: entries,
        label,
        policy,
        overlay,
        presets,
        presets_refused: 0,
    };
    let Ok(json) = serde_json::to_vec(&code) else {
        return PairingEncode {
            url: None,
            problem: Some(PairingProblem::Malformed),
        };
    };
    let url = format!("whelk://pair?blob={}", encode_base64_url(&json));
    if url.len() > MAX_CODE_BYTES {
        return PairingEncode {
            url: None,
            problem: Some(PairingProblem::TooManyEntries),
        };
    }
    PairingEncode {
        url: Some(url),
        problem: None,
    }
}

fn encode_base64_url(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    let (mut acc, mut bits) = (0u32, 0u32);
    for byte in bytes {
        acc = (acc << 8) | u32::from(*byte);
        bits += 8;
        while bits >= 6 {
            bits -= 6;
            out.push(URL_ALPHABET[((acc >> bits) & 0x3F) as usize] as char);
        }
    }
    if bits > 0 {
        out.push(URL_ALPHABET[((acc << (6 - bits)) & 0x3F) as usize] as char);
    }
    out
}

#[cfg(test)]
mod connection_code_tests {
    use super::*;

    #[test]
    fn a_seat_invite_decodes_as_a_seat() {
        let link = crate::seat_invite::encode_seat_invite(crate::seat_invite::SeatInvite {
            url: "https://mac-mini.local:41235".into(),
            code: "invite-123".into(),
            label: Some("Acme".into()),
        });
        match decode_connection_code(link) {
            ConnectionCode::Seat { invite } => {
                assert_eq!(invite.code, "invite-123");
                assert_eq!(invite.url, "https://mac-mini.local:41235");
            }
            other => panic!("expected a seat invite, got {other:?}"),
        }
    }

    #[test]
    fn a_pairing_code_decodes_as_a_pairing() {
        let encoded = encode_pairing_code(
            vec![RosterEntry {
                name: Some("Studio".into()),
                urls: vec!["http://studio.local:41235".into()],
                token: None,
                kind: Some(KIND_WHELK_HUB.to_string()),
                workspace: None,
                device_key: None,
            }],
            None,
            None,
            Vec::new(),
            None,
        );
        let url = encoded.url.expect("a valid roster encodes to a url");
        match decode_connection_code(url) {
            ConnectionCode::Pairing { code } => {
                assert_eq!(code.servers.len(), 1);
                assert_eq!(code.servers[0].kind.as_deref(), Some(KIND_WHELK_HUB));
            }
            other => panic!("expected a pairing code, got {other:?}"),
        }
    }

    #[test]
    fn noise_decodes_as_unrecognized_rather_than_failing_in_silence() {
        match decode_connection_code("not a code".into()) {
            ConnectionCode::Unrecognized { problem } => {
                assert_eq!(problem, PairingProblem::Malformed);
            }
            other => panic!("expected an unrecognized code, got {other:?}"),
        }
    }
}
