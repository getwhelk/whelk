//! Apply a roster pairing code (`whelk://pair`) to this device.
//!
//! The terminal client could receive a code and never read one. This closes
//! that gap (tenet 5): the shared `whelk_core::pairing` decoder names the
//! servers, and this applier writes the rows, mirroring the Linux client's
//! `pairing_view::apply`. The effects are closures, so the probe and the store
//! stay out of the pure apply step and the tests drive it with a recorder.

use std::collections::HashSet;

use whelk_core::pairing::{PairingCode, PairingProblem};
use whelk_core::server_kind::{
    KIND_ACP_DSH, KIND_ANTHROPIC, KIND_ON_DEVICE, KIND_OPENAI_COMPAT, KIND_OPENCODE, KIND_WHELK_HUB,
};

#[derive(Debug, Default, PartialEq, Eq)]
pub struct PairOutcome {
    pub added: u32,
    pub unreachable: Vec<String>,
    pub unsupported: Vec<String>,
    pub presets_installed: u32,
    pub presets_refused: u32,
}

/// The side effects the apply step needs, each a closure so the pure step
/// never touches the store or the network. The names match the Linux client's
/// `Effects`, so the two clients read the same way.
pub struct Effects<'a> {
    pub reachable: &'a dyn Fn(&str) -> bool,
    pub add_server: &'a dyn Fn(whelk_record::store::Server) -> bool,
    pub store_key: &'a dyn Fn(&str, &str) -> bool,
    pub add_preset: &'a dyn Fn(whelk_record::store::Preset) -> bool,
    pub existing: Vec<(String, String)>,
    pub mint_id: &'a dyn Fn(&str) -> String,
    pub now: i64,
}

fn runs_kind(kind: &str) -> bool {
    [
        KIND_OPENAI_COMPAT,
        KIND_ANTHROPIC,
        KIND_ON_DEVICE,
        KIND_OPENCODE,
        KIND_WHELK_HUB,
        KIND_ACP_DSH,
    ]
    .contains(&kind)
}

pub fn apply(code: &PairingCode, effects: &Effects<'_>) -> PairOutcome {
    let mut outcome = PairOutcome {
        presets_refused: code.presets_refused,
        ..PairOutcome::default()
    };

    let mut known = effects.existing.clone();

    for entry in &code.servers {
        let label = entry
            .name
            .as_deref()
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .or_else(|| entry.urls.first().map(String::as_str))
            .unwrap_or("")
            .to_string();
        let Some(url) = entry.urls.iter().find(|url| (effects.reachable)(url)) else {
            if !entry.urls.is_empty() {
                outcome.unreachable.push(label);
            }
            continue;
        };
        let kind = entry.kind.as_deref().unwrap_or(KIND_OPENAI_COMPAT);
        if !runs_kind(kind) {
            outcome.unsupported.push(label);
            continue;
        }
        let held = known
            .iter()
            .find(|(address, _)| address == url)
            .map(|(_, id)| id.clone());
        let id = held.clone().unwrap_or_else(|| (effects.mint_id)("srv"));
        let server = whelk_record::store::Server {
            id: id.clone(),
            name: if label.is_empty() {
                url.clone()
            } else {
                label.clone()
            },
            base_url: url.clone(),
            kind: kind.to_string(),
            dialect: "generic".to_string(),
            default_model: None,
            has_api_key: entry
                .token
                .as_deref()
                .map(str::trim)
                .is_some_and(|token| !token.is_empty() && (effects.store_key)(&id, token)),
            workspace: entry.workspace.clone(),
            cached_models_json: None,
            shared_from: None,
            created_at: effects.now,
        };
        if (effects.add_server)(server) {
            if held.is_none() {
                known.push((url.clone(), id));
            }
            outcome.added += 1;
        }
    }

    for shared in &code.presets {
        let id = (effects.mint_id)("pre");
        let preset = imported_preset(shared.clone(), &id, effects.now);
        if (effects.add_preset)(preset) {
            outcome.presets_installed += 1;
        }
    }

    outcome
}

fn imported_preset(
    shared: whelk_core::preset::SharedPreset,
    id: &str,
    now: i64,
) -> whelk_record::store::Preset {
    let arriving = whelk_core::preset::repair_preset_stamp(shared.clone()).unwrap_or(shared);
    whelk_record::store::Preset {
        id: id.to_string(),
        name: arriving.name,
        system_prompt: arriving.system_prompt,
        server_id: None,
        model_id: arriving.model_id,
        connector_ids: arriving.connector_ids,
        author: arriving.author,
        created_at: now,
        origin: Some(whelk_core::preset::preset_origin_wire(
            whelk_core::preset::PresetOrigin::Team,
        )),
        fingerprint: arriving.fingerprint.clone(),
        signed_by: arriving.signed_by,
        signature: arriving.signature,
        exported_at: arriving
            .fingerprint
            .is_some()
            .then_some(arriving.exported_at),
    }
}

pub fn problem_sentence(problem: &PairingProblem) -> String {
    match problem {
        PairingProblem::Malformed => "That doesn't look like a Whelk pairing code. Copy it again, \
                                      including the part that starts whelk."
            .to_string(),
        PairingProblem::UnsupportedVersion { .. } => {
            "That pairing code is for a newer version of Whelk. Update the app to use it."
                .to_string()
        }
        PairingProblem::NoUsableUrl => "That pairing code has no usable server address. \
                                        Regenerate it on the device that made it."
            .to_string(),
        PairingProblem::UnsupportedKind { kind } => format!(
            "That pairing code names a kind of server this version of Whelk doesn't run ({kind}). \
             Update the app, or pair a server it knows."
        ),
        PairingProblem::CloudKeyInCode { .. } => {
            "That pairing code carries a cloud API key, which Whelk refuses to accept: a key in a \
             code is billed to whoever made it. Ask for a code without one, and add your own key \
             here."
                .to_string()
        }
        PairingProblem::TooManyEntries => "That pairing code names more servers or addresses than \
                                           Whelk will accept from one code."
            .to_string(),
    }
}

pub fn sentences(outcome: &PairOutcome) -> Vec<String> {
    let mut lines = Vec::new();
    match outcome.added {
        0 => {}
        1 => lines.push("Added the server.".to_string()),
        n => lines.push(format!("Added {n} servers.")),
    }
    match outcome.presets_installed {
        0 => {}
        1 => lines.push("One preset was added.".to_string()),
        n => lines.push(format!("{n} presets were added.")),
    }
    for name in &outcome.unreachable {
        lines.push(format!("{name} did not answer, so it was not added."));
    }
    for name in &outcome.unsupported {
        lines.push(format!(
            "{name} is a kind of server this version of Whelk doesn't run, so it was not added. \
             Update the app to add it."
        ));
    }
    if outcome.presets_refused > 0 {
        lines.push(
            if outcome.presets_installed == 0 {
                "This code's presets need a newer version of Whelk. The servers were added. \
                 Update the app and paste it again."
            } else {
                "Some of this code's presets need a newer version of Whelk, so they were not \
                 added. The servers and the rest were. Update the app and paste it again."
            }
            .to_string(),
        );
    }
    if lines.is_empty() {
        lines.push("That code named no server this device could reach.".to_string());
    }
    lines
}

/// Every address the code names, so a caller can probe each one on a thread
/// before the pure apply step runs on the main loop.
pub fn candidate_urls(code: &PairingCode) -> Vec<String> {
    code.servers
        .iter()
        .flat_map(|entry| entry.urls.iter().cloned())
        .collect()
}

/// A plain HTTP reach test, the same shape the Linux client probes with: a
/// server that answers anything over HTTP is reachable, even a 404 at its root.
pub fn http_reachable(url: &str) -> bool {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_connect(Some(std::time::Duration::from_millis(1500)))
        .timeout_global(Some(std::time::Duration::from_millis(1500)))
        .build()
        .into();
    agent.get(url).call().is_ok()
}

pub fn reachable_set(code: &PairingCode) -> HashSet<String> {
    candidate_urls(code)
        .into_iter()
        .filter(|url| http_reachable(url))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use whelk_core::pairing::decode_pairing_code;

    fn blob(json: &str) -> String {
        const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
        let (mut acc, mut bits) = (0u32, 0u32);
        let mut out = String::new();
        for byte in json.as_bytes() {
            acc = (acc << 8) | u32::from(*byte);
            bits += 8;
            while bits >= 6 {
                bits -= 6;
                out.push(A[((acc >> bits) & 0x3F) as usize] as char);
            }
        }
        if bits > 0 {
            out.push(A[((acc << (6 - bits)) & 0x3F) as usize] as char);
        }
        out
    }

    fn encode(json: &str) -> String {
        format!("whelk://pair?blob={}", blob(json))
    }

    fn one_server() -> PairingCode {
        decode_pairing_code(encode(
            r#"{"version":2,"servers":[{"urls":["https://chat.local:1234"],"name":"Studio"}]}"#,
        ))
        .code
        .expect("a v2 roster decodes")
    }

    struct Recorder {
        servers: RefCell<Vec<whelk_record::store::Server>>,
        keys: RefCell<Vec<(String, String)>>,
    }

    impl Recorder {
        fn new() -> Self {
            Self {
                servers: RefCell::new(Vec::new()),
                keys: RefCell::new(Vec::new()),
            }
        }
    }

    macro_rules! effects {
        ($recorder:expr, $reachable:expr) => {
            Effects {
                reachable: &$reachable,
                add_server: &|server: whelk_record::store::Server| {
                    $recorder.servers.borrow_mut().push(server);
                    true
                },
                store_key: &|id: &str, token: &str| {
                    $recorder
                        .keys
                        .borrow_mut()
                        .push((id.to_string(), token.to_string()));
                    true
                },
                add_preset: &|_preset: whelk_record::store::Preset| true,
                existing: Vec::new(),
                mint_id: &|prefix: &str| format!("{prefix}-1"),
                now: 1_800_000_000,
            }
        };
    }

    #[test]
    fn a_whelk_pair_code_applies_a_reachable_server() {
        let recorder = Recorder::new();
        let out = apply(&one_server(), &effects!(recorder, |_: &str| true));
        assert_eq!(out.added, 1);
        assert_eq!(
            recorder.servers.borrow()[0].base_url,
            "https://chat.local:1234"
        );
        assert_eq!(recorder.servers.borrow()[0].name, "Studio");
        assert!(!recorder.servers.borrow()[0].has_api_key);
        assert_eq!(sentences(&out), vec!["Added the server.".to_string()]);
    }

    #[test]
    fn a_whelk_server_roster_row_is_a_kind_this_client_runs() {
        let code = decode_pairing_code(encode(
            r#"{"version":2,"servers":[{"urls":["http://hub.local:41235"],"name":"Hub","kind":"whelk_daemon","workspace":"/srv/whelk"}]}"#,
        ))
        .code
        .expect("a whelk_daemon roster decodes");
        let recorder = Recorder::new();
        let out = apply(&code, &effects!(recorder, |_: &str| true));
        assert_eq!(out.added, 1);
        assert!(out.unsupported.is_empty());
        assert_eq!(recorder.servers.borrow()[0].kind, KIND_WHELK_HUB);
        assert_eq!(
            recorder.servers.borrow()[0].workspace.as_deref(),
            Some("/srv/whelk"),
            "a paired Whelk Server keeps its workspace, so a new conversation arms"
        );
    }

    #[test]
    fn an_unreachable_server_is_named_and_not_added() {
        let recorder = Recorder::new();
        let out = apply(&one_server(), &effects!(recorder, |_: &str| false));
        assert_eq!(out.added, 0);
        assert!(recorder.servers.borrow().is_empty());
        assert_eq!(out.unreachable, vec!["Studio".to_string()]);
        assert_eq!(
            sentences(&out)[0],
            "Studio did not answer, so it was not added."
        );
    }

    #[test]
    fn a_bearer_token_in_a_code_reaches_the_keyring_and_the_flag() {
        let code = decode_pairing_code(encode(concat!(
            r#"{"version":2,"servers":[{"urls":["https://chat.local:1234"],"#,
            r#""name":"Studio","token":"bearer-abc"}]}"#
        )))
        .code
        .expect("a tokened roster decodes");
        let recorder = Recorder::new();
        let out = apply(&code, &effects!(recorder, |_: &str| true));
        assert_eq!(out.added, 1);
        assert_eq!(recorder.keys.borrow().len(), 1);
        assert_eq!(recorder.keys.borrow()[0].1, "bearer-abc");
        assert!(recorder.servers.borrow()[0].has_api_key);
    }

    #[test]
    fn an_address_already_on_the_roster_keeps_its_id() {
        let recorder = Recorder::new();
        let mut effects = effects!(recorder, |_: &str| true);
        effects.existing = vec![(
            "https://chat.local:1234".to_string(),
            "already-here".to_string(),
        )];
        let out = apply(&one_server(), &effects);
        assert_eq!(out.added, 1);
        assert_eq!(recorder.servers.borrow().len(), 1);
        assert_eq!(recorder.servers.borrow()[0].id, "already-here");
    }

    #[test]
    fn the_first_address_that_answers_is_the_one_stored() {
        let code = decode_pairing_code(encode(
            r#"{"version":2,"servers":[{"urls":["https://away.local:1234","https://here.local:1234"],"name":"Studio"}]}"#,
        ))
        .code
        .expect("two addresses decode");
        let recorder = Recorder::new();
        let out = apply(&code, &effects!(recorder, |url: &str| url.contains("here")));
        assert_eq!(out.added, 1);
        assert_eq!(
            recorder.servers.borrow()[0].base_url,
            "https://here.local:1234"
        );
    }

    #[test]
    fn a_malformed_code_reads_the_same_sentence_as_the_other_clients() {
        let decoded = decode_pairing_code("not a code".to_string());
        let problem = decoded.problem.expect("a malformed code names a problem");
        assert_eq!(
            problem_sentence(&problem),
            "That doesn't look like a Whelk pairing code. Copy it again, including the part that \
             starts whelk."
        );
    }
}
