use whelk_core::pairing::*;

fn encode(json: &str) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let bytes = json.as_bytes();
    let mut out = String::new();
    let (mut acc, mut bits) = (0u32, 0u32);
    for b in bytes {
        acc = (acc << 8) | u32::from(*b);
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

fn decode(json: &str) -> PairingDecode {
    decode_pairing_code(encode(json))
}

#[test]
fn a_version_one_code_still_pairs_as_one_server() {
    let out =
        decode(r#"{"version":1,"name":"Studio","urls":["http://mac.local:4096"],"token":"t"}"#);
    let code = out.code.expect("a v1 code decodes");
    assert_eq!(code.servers.len(), 1);
    assert_eq!(code.servers[0].name.as_deref(), Some("Studio"));
    assert_eq!(code.servers[0].token.as_deref(), Some("t"));
    assert_eq!(code.servers[0].kind.as_deref(), Some("opencode"));
}

#[test]
fn the_device_key_is_additive_so_an_old_code_still_decodes() {
    let without = decode(
        r#"{"version":2,"servers":[{"urls":["http://box.local:41235"],"token":"t","kind":"whelk_daemon"}]}"#,
    );
    let code = without
        .code
        .expect("a code with no device key still decodes");
    assert_eq!(
        code.servers[0].device_key, None,
        "an old pairing code that names no device key decodes with none"
    );

    let with = decode(
        r#"{"version":2,"servers":[{"urls":["http://box.local:41235"],"token":"t","kind":"whelk_daemon","device_key":"ab12"}]}"#,
    );
    let code = with.code.expect("a code with a device key decodes");
    assert_eq!(
        code.servers[0].device_key.as_deref(),
        Some("ab12"),
        "a client reads the server device key to verify a free roster seat"
    );
}

#[test]
fn a_roster_code_carries_every_server_in_order() {
    let out = decode(
        r#"{"version":2,"label":"Acme","servers":[
            {"name":"Studio","urls":["http://mac.local:1234"]},
            {"name":"Hub","urls":["http://hub.local:41235"],"kind":"whelk_daemon","token":"t"}
        ]}"#,
    );
    let code = out.code.expect("a roster decodes");
    assert_eq!(code.label.as_deref(), Some("Acme"));
    assert_eq!(code.servers.len(), 2);
    assert_eq!(code.servers[0].name.as_deref(), Some("Studio"));
    assert_eq!(code.servers[0].kind.as_deref(), Some("openai_compat"));
    assert_eq!(code.servers[1].kind.as_deref(), Some("whelk_daemon"));
}

#[test]
fn a_cloud_key_in_a_code_is_refused_rather_than_stripped() {
    let out = decode(
        r#"{"version":2,"servers":[{"urls":["https://api.example.com"],"kind":"anthropic","token":"sk-secret"}]}"#,
    );
    assert_eq!(
        out.problem,
        Some(PairingProblem::CloudKeyInCode {
            kind: "anthropic".to_string()
        })
    );
    assert!(out.code.is_none());
}

#[test]
fn a_kind_no_client_runs_is_refused() {
    let out =
        decode(r#"{"version":2,"servers":[{"urls":["https://api.example.com"],"kind":"openai"}]}"#);
    assert_eq!(
        out.problem,
        Some(PairingProblem::UnsupportedKind {
            kind: "openai".to_string()
        })
    );
    assert!(out.code.is_none());
}

#[test]
fn a_cloud_server_with_no_key_is_allowed() {
    let out = decode(
        r#"{"version":2,"servers":[{"urls":["https://api.anthropic.com"],"kind":"anthropic"}]}"#,
    );
    assert!(out.code.is_some(), "{:?}", out.problem);
}

#[test]
fn only_http_and_https_survive() {
    let out = decode(
        r#"{"version":2,"servers":[{"urls":["file:///etc/passwd","ftp://x","http://ok.local:1234"]}]}"#,
    );
    let code = out.code.expect("the usable address survives");
    assert_eq!(code.servers[0].urls, vec!["http://ok.local:1234"]);
}

#[test]
fn a_scheme_less_address_is_taken_as_http() {
    let out = decode(r#"{"version":2,"servers":[{"urls":["mac.local:1234"]}]}"#);
    assert_eq!(
        out.code.expect("decodes").servers[0].urls,
        vec!["http://mac.local:1234"]
    );
}

#[test]
fn an_entry_with_no_usable_address_is_refused() {
    let out = decode(r#"{"version":2,"servers":[{"urls":["file:///x","ftp://y"]}]}"#);
    assert_eq!(out.problem, Some(PairingProblem::NoUsableUrl));
}

#[test]
fn a_code_may_not_ask_the_app_to_sweep_a_network() {
    let many: Vec<String> = (0..MAX_CANDIDATES + 1)
        .map(|i| format!("\"http://10.0.0.{i}:1234\""))
        .collect();
    let out = decode(&format!(
        r#"{{"version":2,"servers":[{{"urls":[{}]}}]}}"#,
        many.join(",")
    ));
    assert_eq!(out.problem, Some(PairingProblem::TooManyEntries));

    let servers: Vec<String> = (0..MAX_SERVERS + 1)
        .map(|i| format!(r#"{{"urls":["http://10.0.0.{i}:1234"]}}"#))
        .collect();
    let out = decode(&format!(
        r#"{{"version":2,"servers":[{}]}}"#,
        servers.join(",")
    ));
    assert_eq!(out.problem, Some(PairingProblem::TooManyEntries));
}

#[test]
fn exactly_the_bound_is_allowed() {
    let many: Vec<String> = (0..MAX_CANDIDATES)
        .map(|i| format!("\"http://10.0.0.{i}:1234\""))
        .collect();
    let out = decode(&format!(
        r#"{{"version":2,"servers":[{{"urls":[{}]}}]}}"#,
        many.join(",")
    ));
    assert!(out.code.is_some(), "{:?}", out.problem);
}

#[test]
fn an_unknown_kind_is_named_rather_than_defaulted() {
    let out =
        decode(r#"{"version":2,"servers":[{"urls":["http://x:1"],"kind":"tomorrows_thing"}]}"#);
    assert_eq!(
        out.problem,
        Some(PairingProblem::UnsupportedKind {
            kind: "tomorrows_thing".to_string()
        })
    );
}

#[test]
fn a_newer_code_asks_for_an_update() {
    let out = decode(r#"{"version":99,"servers":[]}"#);
    assert_eq!(
        out.problem,
        Some(PairingProblem::UnsupportedVersion { version: 99 })
    );
}

#[test]
fn junk_is_malformed_rather_than_a_panic() {
    for raw in [
        "",
        "   ",
        "not base64!!",
        "whelk://pair",
        "whelk://pair?blob=",
        "whelk://other?blob=aGk",
    ] {
        let out = decode_pairing_code(raw.to_string());
        assert!(out.code.is_none(), "{raw:?} decoded as a code");
        assert!(out.problem.is_some());
    }
}

#[test]
fn a_whelk_pair_url_carries_the_payload() {
    let payload = encode(r#"{"version":2,"servers":[{"urls":["http://x:1"]}]}"#);
    for raw in [
        format!("whelk://pair?blob={payload}"),
        format!("WHELK://PAIR?blob={payload}"),
        format!("whelk://pair?other=1&blob={payload}"),
    ] {
        assert!(
            decode_pairing_code(raw.clone()).code.is_some(),
            "{raw} did not decode"
        );
    }
}

#[test]
fn surrounding_whitespace_is_forgiven() {
    let payload = encode(r#"{"version":2,"servers":[{"urls":["http://x:1"]}]}"#);
    assert!(decode_pairing_code(format!("  {payload}\n")).code.is_some());
}

#[test]
fn every_shared_code_decodes_here() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../WhelkKit/Tests/WhelkKitTests/Fixtures/pairing/codes.tsv"
    );
    let text = std::fs::read_to_string(path).expect("the shared pairing fixture is readable");
    let mut seen = 0;
    for line in text.lines() {
        if line.starts_with('#') || line.trim().is_empty() {
            continue;
        }
        let (description, code) = line.split_once('\t').expect("one tab per case");
        let out = decode_pairing_code(code.to_string());
        let decoded = out
            .code
            .unwrap_or_else(|| panic!("{description}: refused with {:?}", out.problem));
        assert!(
            !decoded.servers.is_empty(),
            "{description}: decoded to no servers"
        );
        for server in &decoded.servers {
            assert!(
                !server.urls.is_empty(),
                "{description}: a server with no address"
            );
            assert!(
                server.kind.is_some(),
                "{description}: a server with no kind"
            );
        }
        seen += 1;
    }
    assert_eq!(
        seen, 6,
        "the shared pairing fixture changed; update both suites"
    );
}

fn entry(name: &str, url: &str, kind: Option<&str>, token: Option<&str>) -> RosterEntry {
    RosterEntry {
        name: Some(name.to_string()),
        urls: vec![url.to_string()],
        token: token.map(str::to_string),
        kind: kind.map(str::to_string),
        workspace: None,
        device_key: None,
    }
}

#[test]
fn a_whelk_server_row_carries_its_workspace_through_a_code() {
    let mut hub = entry(
        "Hub",
        "http://hub.local:41235",
        Some("whelk_daemon"),
        Some("t"),
    );
    hub.workspace = Some("  /home/dg/src/whelk ".to_string());
    let url = encode_pairing_code(vec![hub], None, None, Vec::new(), None)
        .url
        .expect("encodes");

    let back = decode_pairing_code(url).code.expect("decodes");
    assert_eq!(
        back.servers[0].workspace.as_deref(),
        Some("/home/dg/src/whelk"),
        "trimmed, so the server's own directory check sees the path and not the whitespace"
    );
}

#[test]
fn a_blank_workspace_is_the_same_as_none() {
    let mut hub = entry("Hub", "http://hub.local:41235", Some("whelk_daemon"), None);
    hub.workspace = Some("   ".to_string());
    let with_blank = encode_pairing_code(vec![hub], None, None, Vec::new(), None)
        .url
        .expect("encodes");
    let plain = encode_pairing_code(
        vec![entry(
            "Hub",
            "http://hub.local:41235",
            Some("whelk_daemon"),
            None,
        )],
        None,
        None,
        Vec::new(),
        None,
    )
    .url
    .expect("encodes");
    assert_eq!(
        with_blank, plain,
        "a code that names no workspace is the code it was before the field existed"
    );
    assert_eq!(
        decode_pairing_code(with_blank)
            .code
            .expect("decodes")
            .servers[0]
            .workspace,
        None
    );
}

#[test]
fn a_version_one_code_may_carry_a_workspace() {
    let out = decode(
        r#"{"version":1,"name":"Hub","urls":["http://hub.local:41235"],"kind":"whelk_daemon","workspace":"/srv/work"}"#,
    );
    let code = out.code.expect("a v1 code decodes");
    assert_eq!(code.servers[0].workspace.as_deref(), Some("/srv/work"));
}

#[test]
fn a_roster_round_trips_through_a_code() {
    let out = encode_pairing_code(
        vec![
            entry("Studio", "http://mac.local:1234", None, None),
            entry(
                "Hub",
                "http://hub.local:41235",
                Some("whelk_daemon"),
                Some("t"),
            ),
        ],
        Some("Acme".to_string()),
        None,
        Vec::new(),
        None,
    );
    let url = out.url.expect("encodes");
    assert!(url.starts_with("whelk://pair?blob="));

    let back = decode_pairing_code(url).code.expect("decodes");
    assert_eq!(back.version, VERSION_ROSTER);
    assert_eq!(back.label.as_deref(), Some("Acme"));
    assert_eq!(back.servers.len(), 2);
    assert_eq!(back.servers[1].token.as_deref(), Some("t"));
    assert_eq!(back.servers[1].kind.as_deref(), Some("whelk_daemon"));
}

#[test]
fn a_cloud_key_cannot_be_encoded_into_a_code() {
    let out = encode_pairing_code(
        vec![entry(
            "Claude",
            "https://api.anthropic.com",
            Some("anthropic"),
            Some("sk-x"),
        )],
        None,
        None,
        Vec::new(),
        None,
    );
    assert_eq!(
        out.problem,
        Some(PairingProblem::CloudKeyInCode {
            kind: "anthropic".to_string()
        })
    );
    assert!(out.url.is_none(), "a code was built carrying a cloud key");
}

#[test]
fn encoding_refuses_what_decoding_would_refuse() {
    assert_eq!(
        encode_pairing_code(vec![], None, None, Vec::new(), None).problem,
        Some(PairingProblem::NoUsableUrl)
    );
    assert_eq!(
        encode_pairing_code(
            vec![entry("x", "http://x:1", Some("nope"), None)],
            None,
            None,
            Vec::new(),
            None,
        )
        .problem,
        Some(PairingProblem::UnsupportedKind {
            kind: "nope".to_string()
        })
    );
    assert_eq!(
        encode_pairing_code(
            vec![entry("x", "file:///etc/passwd", None, None)],
            None,
            None,
            Vec::new(),
            None,
        )
        .problem,
        Some(PairingProblem::NoUsableUrl)
    );
    let many: Vec<RosterEntry> = (0..MAX_SERVERS + 1)
        .map(|i| entry("x", &format!("http://10.0.0.{i}:1"), None, None))
        .collect();
    assert_eq!(
        encode_pairing_code(many, None, None, Vec::new(), None).problem,
        Some(PairingProblem::TooManyEntries)
    );
}

#[test]
fn a_code_carries_the_team_policy() {
    use whelk_core::policy::*;

    let policy = TeamPolicy {
        set_by: Some("Acme".into()),
        lock_servers: true,
        allow_cloud: false,
        connector_allowlist: Some(vec!["github".into()]),
        ..TeamPolicy::default()
    };
    let out = encode_pairing_code(
        vec![entry("Studio", "http://mac.local:1234", None, None)],
        None,
        Some(policy.clone()),
        Vec::new(),
        None,
    );
    let back = decode_pairing_code(out.url.expect("encodes"))
        .code
        .expect("decodes");
    assert_eq!(back.policy, Some(policy));
}

#[test]
fn a_code_without_a_policy_carries_none() {
    let out = encode_pairing_code(
        vec![entry("Studio", "http://mac.local:1234", None, None)],
        None,
        None,
        Vec::new(),
        None,
    );
    let back = decode_pairing_code(out.url.expect("encodes"))
        .code
        .expect("decodes");
    assert_eq!(back.policy, None);
}

#[test]
fn a_version_one_code_never_carries_a_policy() {
    let out = decode(r#"{"version":1,"urls":["http://x:1"],"policy":{"lock_servers":true}}"#);
    let code = out.code.expect("decodes");
    assert_eq!(code.policy, None, "a v1 code must not carry a policy");
}

fn shared_preset(name: &str) -> whelk_core::preset::SharedPreset {
    whelk_core::preset::stamp_preset(
        whelk_core::preset::SharedPreset {
            version: 1,
            name: name.to_string(),
            system_prompt: "Review code. Be terse.".to_string(),
            model_id: None,
            connector_ids: vec![],
            author: Some("Acme".to_string()),
            exported_at: 1_700_000_000,
            origin: None,
            fingerprint: None,
            signed_by: None,
            signature: None,
        },
        whelk_core::preset::PresetOrigin::HandMade,
    )
}

fn one_server() -> Vec<RosterEntry> {
    vec![RosterEntry {
        name: Some("Mac".to_string()),
        urls: vec!["http://mac.local:1234".to_string()],
        token: None,
        kind: Some("openai_compat".to_string()),
        workspace: None,
        device_key: None,
    }]
}

#[test]
fn a_code_carries_presets_and_gives_them_back() {
    let out = encode_pairing_code(
        one_server(),
        Some("Acme".to_string()),
        None,
        vec![shared_preset("Reviewer"), shared_preset("Explainer")],
        None,
    );
    let url = out.url.expect("the code should have been written");

    let decoded = decode_pairing_code(url).code.expect("refused its own code");
    assert_eq!(decoded.presets.len(), 2);
    assert_eq!(decoded.presets[0].name, "Reviewer");
    assert_eq!(
        decoded.presets[0].fingerprint,
        shared_preset("Reviewer").fingerprint
    );
}

#[test]
fn a_code_with_no_presets_is_what_every_older_code_means() {
    let out = encode_pairing_code(one_server(), None, None, vec![], None);
    let url = out.url.expect("the code should have been written");
    assert!(
        !url.contains("presets"),
        "an empty library must not be written into the code"
    );
    assert!(decode_pairing_code(url).code.unwrap().presets.is_empty());
}

#[test]
fn a_version_1_code_carries_no_library() {
    let blob = whelk_core::signature::encode_base64_url(
        br#"{"version":1,"urls":["http://mac.local:4096"],"presets":[{"version":1,"name":"X","system_prompt":"y"}]}"#,
    );
    let decoded = decode_pairing_code(format!("whelk://pair?blob={blob}"))
        .code
        .expect("a version-1 code with a stray field still pairs");
    assert!(decoded.presets.is_empty());
}

#[test]
fn too_many_presets_is_refused_rather_than_truncated() {
    let many: Vec<_> = (0..whelk_core::pairing::MAX_PRESETS + 1)
        .map(|i| shared_preset(&format!("p{i}")))
        .collect();
    let out = encode_pairing_code(one_server(), None, None, many.clone(), None);
    assert_eq!(out.problem, Some(PairingProblem::TooManyEntries));
    assert!(out.url.is_none());

    let code = PairingCode {
        version: 2,
        servers: one_server(),
        label: None,
        policy: None,
        overlay: None,
        presets: many,
        presets_refused: 0,
    };
    let blob = whelk_core::signature::encode_base64_url(&serde_json::to_vec(&code).unwrap());
    let decoded = decode_pairing_code(format!("whelk://pair?blob={blob}"));
    assert_eq!(decoded.problem, Some(PairingProblem::TooManyEntries));
}

#[test]
fn a_code_too_large_to_scan_is_refused_rather_than_written() {
    let mut big = shared_preset("Verbose");
    big.system_prompt = "x".repeat(4096);
    let out = encode_pairing_code(one_server(), None, None, vec![big], None);
    assert_eq!(out.problem, Some(PairingProblem::TooManyEntries));
    assert!(out.url.is_none(), "an unscannable code must not be written");

    let ok = encode_pairing_code(
        one_server(),
        Some("Acme".to_string()),
        None,
        vec![shared_preset("Reviewer")],
        None,
    );
    let url = ok.url.expect("an ordinary code must still be written");
    assert!(url.len() <= whelk_core::pairing::MAX_CODE_BYTES);
}

#[test]
fn a_preset_from_a_newer_build_is_dropped_and_counted() {
    let mut newer = shared_preset("FromTheFuture");
    newer.version = whelk_core::preset::CURRENT_VERSION + 1;

    let code = PairingCode {
        version: 2,
        servers: one_server(),
        label: None,
        policy: None,
        overlay: None,
        presets: vec![shared_preset("Readable"), newer],
        presets_refused: 0,
    };
    let blob = whelk_core::signature::encode_base64_url(&serde_json::to_vec(&code).unwrap());
    let decoded = decode_pairing_code(format!("whelk://pair?blob={blob}"))
        .code
        .expect("the servers are why somebody scanned this, so the code still pairs");

    assert_eq!(decoded.presets.len(), 1, "the newer preset was stored");
    assert_eq!(decoded.presets[0].name, "Readable");
    assert_eq!(decoded.presets_refused, 1, "the drop must be reported");
    assert_eq!(decoded.servers.len(), 1, "the servers must survive it");
}

#[test]
fn a_code_whose_presets_all_read_reports_none_refused() {
    let out = encode_pairing_code(
        one_server(),
        None,
        None,
        vec![shared_preset("Reviewer")],
        None,
    );
    let back = decode_pairing_code(out.url.expect("encodes")).code.unwrap();
    assert_eq!(back.presets_refused, 0);
}

#[test]
fn a_version_one_code_names_a_work_backend_only() {
    for kind in ["openai_compat", "on_device", "pi", "anthropic"] {
        let out = decode(&format!(
            r#"{{"version":1,"urls":["http://mac.local:1234"],"kind":"{kind}"}}"#
        ));
        assert!(
            out.code.is_none(),
            "a v1 code naming {kind} decoded, and WhelkKit refuses it"
        );
        assert!(
            matches!(out.problem, Some(PairingProblem::UnsupportedKind { .. })),
            "{kind}: refused with {:?}, expected UnsupportedKind",
            out.problem
        );
    }
    for kind in ["opencode", "whelk_daemon", "acp_dsh"] {
        let out = decode(&format!(
            r#"{{"version":1,"urls":["http://mac.local:1234"],"kind":"{kind}"}}"#
        ));
        let code = out.code.unwrap_or_else(|| panic!("{kind} must still pair"));
        assert_eq!(code.servers[0].kind.as_deref(), Some(kind));
    }
}

#[test]
fn a_version_two_roster_still_carries_a_chat_server() {
    let out = decode(
        r#"{"version":2,"servers":[{"urls":["https://chat.local:1234"],"name":"Studio","kind":"openai_compat"}]}"#,
    );
    let code = out.code.expect("a v2 roster with a chat server decodes");
    assert_eq!(code.servers.len(), 1);
    assert_eq!(code.servers[0].kind.as_deref(), Some("openai_compat"));
}

#[test]
fn a_roster_carries_the_dsh_harness_and_a_v1_code_pairs_it() {
    let roster = decode(
        r#"{"version":2,"servers":[{"urls":["http://hub.local:41235"],"name":"Harness","kind":"acp_dsh"}]}"#,
    );
    let code = roster.code.expect("a v2 roster carrying acp_dsh decodes");
    assert_eq!(code.servers[0].kind.as_deref(), Some("acp_dsh"));

    let single = decode(r#"{"version":1,"urls":["http://hub.local:41235"],"kind":"acp_dsh"}"#);
    let code = single.code.expect("a v1 code naming acp_dsh pairs");
    assert_eq!(code.servers[0].kind.as_deref(), Some("acp_dsh"));
}

#[test]
fn a_code_can_carry_the_private_network_so_one_scan_joins_it() {
    let invite = OverlayInvite {
        endpoint: "server.example:51820".to_string(),
        public_key: "xTIBA5rboUvnH4htodjb6e697QjLERt1NAB4mZqp8Dg=".to_string(),
        reach: "family".to_string(),
    };
    let out = encode_pairing_code(one_server(), None, None, Vec::new(), Some(invite.clone()));
    let back = decode_pairing_code(out.url.expect("encodes"))
        .code
        .expect("decodes");
    assert_eq!(back.overlay, Some(invite));
}

#[test]
fn a_code_without_a_private_network_decodes_to_none_rather_than_failing() {
    let out = encode_pairing_code(one_server(), None, None, Vec::new(), None);
    let back = decode_pairing_code(out.url.expect("encodes"))
        .code
        .expect("decodes");
    assert_eq!(
        back.overlay, None,
        "a code written before the private network existed still reads"
    );
}
