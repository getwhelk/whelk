use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use super::report::Source;
use super::*;
use crate::approval::ApprovalPolicy;

fn fixture() -> Location {
    Location {
        dir: Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/stack"),
        named_by: Some("WHELK_SERVER_STACK_DIR".to_string()),
    }
}

struct Scratch(PathBuf);

impl Scratch {
    fn new(files: &[(&str, &str)]) -> Scratch {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "whelk-stack-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for (name, text) in files {
            std::fs::write(dir.join(name), text).unwrap();
        }
        Scratch(dir)
    }

    fn location(&self) -> Location {
        Location::at(&self.0)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn env_of(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
    let map: BTreeMap<String, String> = pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    move |name| map.get(name).cloned()
}

fn setting<'a>(settings: &'a [Setting], env: &str) -> Option<&'a Setting> {
    settings.iter().find(|setting| setting.env == env)
}

fn value(settings: &[Setting], env: &str) -> Option<String> {
    setting(settings, env)
        .unwrap_or_else(|| panic!("the stack does not own {env}"))
        .value
        .clone()
}

fn problems(files: &[(&str, &str)]) -> Vec<String> {
    let scratch = Scratch::new(files);
    load(&scratch.location())
        .expect_err("the stack is refused")
        .iter()
        .map(ToString::to_string)
        .collect()
}

fn refused(files: &[(&str, &str)], expected: &[&str]) {
    let lines = problems(files);
    let joined = lines.join("\n");
    for part in expected {
        assert!(joined.contains(part), "{part:?} is not in:\n{joined}");
    }
}

#[test]
fn the_fixture_stack_sets_each_section_in_the_words_the_server_reads() {
    let stack = load(&fixture()).expect("the fixture stack is valid");
    let settings = stack.files.settings();
    let expect = [
        ("WHELK_UPSTREAMS", Some("lmstudio,cloud")),
        (
            "WHELK_UPSTREAM_LMSTUDIO_URL",
            Some("http://127.0.0.1:1234/v1"),
        ),
        ("WHELK_UPSTREAM_LMSTUDIO_EXPOSURE", Some("local")),
        ("WHELK_UPSTREAM_LMSTUDIO_CONTEXT", None),
        ("WHELK_UPSTREAM_CLOUD_CONTEXT", Some("128000")),
        ("WHELK_ROUTE_GENERAL", Some("lmstudio/qwen3")),
        ("WHELK_ROUTE_CODE", Some("lmstudio/qwen3-coder,cloud/large")),
        ("WHELK_ROUTE_RESEARCH", None),
        ("WHELK_ACP_DSH_COMMAND", Some("dsh acp")),
        ("WHELK_ACP_DSH_NETWORK", Some("off")),
        ("WHELK_PLAYBOOKS", Some("/srv/whelk/playbooks")),
        (
            "WHELK_SERVER_MCP_SERVERS",
            Some("scriptorium=https://scriptorium.example/mcp|SCRIPTORIUM_TOKEN"),
        ),
        ("WHELK_MCP_STDIO_NETWORK", Some("notes")),
        ("WHELK_SEARXNG_URL", Some("http://127.0.0.1:8888")),
        ("WHELK_FEEDS", Some("https://news.example/feed.xml")),
        ("WHELK_GATEWAY_ENABLED", Some("on")),
        ("WHELK_GATEWAY_CONNECTORS", Some("notion")),
        ("WHELK_GATEWAY_TOOLS", None),
    ];
    for (env, expected) in expect {
        assert_eq!(value(&settings, env).as_deref(), expected, "{env}");
    }
    assert!(value(&settings, "WHELK_RULES_PATH")
        .unwrap()
        .ends_with("tests/fixtures/stack/rules.json"));
    assert!(setting(&settings, "WHELK_PLAYBOOK_ROOTS").is_none());
    assert!(setting(&settings, "WHELK_MODEL_HOST_COMMAND").is_none());
    assert!(setting(&settings, "WHELK_HOOKS_PATH").is_none());

    let table = stack.table.expect("the fixture has a rung table");
    assert_eq!(table.default, ApprovalPolicy::Writes);
    assert!(table
        .facts(ApprovalPolicy::NetworkOnly)
        .contains(&rungs::Fact::Shell));
}

#[test]
fn no_stack_directory_is_an_empty_stack_unless_a_setting_names_it() {
    let missing = std::env::temp_dir().join("whelk-stack-not-here");
    let unnamed = Location {
        dir: missing.clone(),
        named_by: None,
    };
    assert_eq!(load(&unnamed).unwrap(), Stack::default());
    let named = Location {
        dir: missing,
        named_by: Some("WHELK_SERVER_STACK_DIR".to_string()),
    };
    let why = load(&named).unwrap_err()[0].to_string();
    assert!(
        why.contains("WHELK_SERVER_STACK_DIR: the directory does not exist")
            && why.contains("whelk server stack export"),
        "{why}"
    );
}

#[test]
fn each_problem_in_the_models_file_names_the_key_and_the_fix() {
    refused(
        &[(
            "models.json",
            r#"{"version":1,
                "upstreams":[
                    {"name":"bad name","url":"http://a:1/v1"},
                    {"name":"whelk","url":"http://a:1/v1"},
                    {"name":"lm-studio","url":"http://a:1/v1?key=secret"},
                    {"name":"LM_STUDIO","url":"ftp://a/v1","exposure":"nearby","context":0}
                ],
                "routes":{"general":["qwen3"],"code":["elsewhere/qwen3"]},
                "model_host":{"command":["llama-server","--model path"]}}"#,
        )],
        &[
            "models.json: upstreams[0].name: \"bad name\" is not an upstream name. Use 1 to 32 letters",
            "models.json: upstreams[1].name: \"whelk\" is the prefix of the per-task models",
            "models.json: upstreams[2].url: the URL carries a user, a password or a query string",
            "WHELK_UPSTREAM_LM_STUDIO_KEY",
            "models.json: upstreams[3].name: \"LM_STUDIO\" is the same name as an earlier upstream",
            "models.json: upstreams[3].url: \"ftp://a/v1\" is not an http:// or https:// URL",
            "models.json: upstreams[3].exposure: \"nearby\" is not an exposure. Write local or cloud",
            "models.json: upstreams[3].context: the context window is 0 tokens",
            "models.json: routes.general[0]: \"qwen3\" is not a qualified model id. Write <upstream>/<model>",
            "models.json: routes.code[0]: \"elsewhere/qwen3\" names the upstream \"elsewhere\", and upstreams does not declare it",
            "models.json: model_host.command: \"--model path\" holds a space",
        ],
    );
}

#[test]
fn each_problem_in_the_harness_and_skills_files_names_the_key_and_the_fix() {
    refused(
        &[
            (
                "harnesses.json",
                r#"{"version":1,"harnesses":{"dsh":{"command":[]},"Bad Name":{"command":["x"]}}}"#,
            ),
            (
                "skills.json",
                r#"{"version":1,"playbooks":["/a:/b"],"playbook_roots":["not base64!"]}"#,
            ),
        ],
        &[
            "harnesses.json: harnesses.Bad Name: \"Bad Name\" has a character that is not a lowercase letter, a digit or a hyphen",
            "harnesses.json: harnesses.dsh.command: the command is empty",
            "harnesses.dsh.env",
            "skills.json: playbooks[0]: \"/a:/b\" holds ':', which the server reads as a separator",
            "skills.json: playbook_roots[0]: \"not base64!\" holds a space",
        ],
    );
}

#[test]
fn each_problem_in_the_connectors_file_names_the_key_and_the_fix() {
    refused(
        &[(
            "connectors.json",
            r#"{"version":1,
                "mcp_servers":[
                    {"name":"notes","url":"https://user:pw@notes.example/mcp"},
                    {"name":"web_fetch","url":"https://h.example/mcp"},
                    {"name":"tickets","url":"https://h.example/mcp","bearer_env":"PATH"}
                ],
                "feeds":["not a url"],
                "embed":{"url":"http://127.0.0.1:11434/v1","model":"nomic embed"},
                "gateway":{"enabled":true,"connectors":["chrome_devtools"]}}"#,
        )],
        &[
            "connectors.json: mcp_servers[0]: the URL carries a user, a password or a query string",
            "name it in bearer_env",
            "connectors.json: mcp_servers[1]: the name `web_fetch` is a built-in connector",
            "connectors.json: mcp_servers[2]: \"PATH\" is not a variable name this server reads a bearer from",
            "connectors.json: feeds[0]: \"not a url\" is not a URL",
            "connectors.json: embed.model: \"nomic embed\" holds a space",
            "connectors.json: gateway.connectors[0]: the gateway does not serve chrome_devtools",
        ],
    );
}

#[test]
fn a_file_the_stack_does_not_know_a_key_it_does_not_know_and_a_new_version_are_refused() {
    refused(
        &[
            ("model.json", "{}"),
            ("models.json", r#"{"version":1,"upstream":[]}"#),
            ("skills.json", r#"{"version":2}"#),
            ("connectors.json", "{\"version\":1,"),
            (
                "rules.json",
                r#"{"rules":[{"id":"X","tool":"bash","verdict":"deny","why":"no"}]}"#,
            ),
            ("hooks.json", r#"{"hooks":"no"}"#),
            ("README.md", "a note beside the files is fine"),
        ],
        &[
            "model.json: the file name: this is not a stack file",
            "Rename it to one of models.json, harnesses.json, skills.json, connectors.json, rungs.json, rules.json, hooks.json",
            "models.json: line 1, column 23: unknown field `upstream`, expected one of `version`, `upstreams`, `routes`, `model_host`",
            "skills.json: version: version 2 is not one this server reads. Write \"version\": 1, or update Whelk Server",
            "connectors.json: line 1, column 13: EOF while parsing a value",
            "rules.json: rules: rule X has verdict \"deny\"",
            "hooks.json: hooks: invalid type",
        ],
    );
}

#[cfg(unix)]
#[test]
fn a_stack_file_that_any_user_can_write_is_refused() {
    use std::os::unix::fs::PermissionsExt;
    let scratch = Scratch::new(&[("skills.json", r#"{"version":1}"#)]);
    let file = scratch.0.join("skills.json");
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o666)).unwrap();
    let why = load(&scratch.location()).unwrap_err()[0].to_string();
    assert!(
        why.starts_with("skills.json: the file: any user on this machine can write it")
            && why.contains("chmod o-w"),
        "{why}"
    );
}

#[test]
fn a_stack_file_that_is_a_symlink_is_refused() {
    let scratch = Scratch::new(&[]);
    // The target sits outside the stack directory, so the only stack entry is
    // the link itself.
    let outside =
        std::env::temp_dir().join(format!("whelk-stack-target-{}.json", std::process::id()));
    std::fs::write(&outside, r#"{"version":1}"#).unwrap();
    std::os::unix::fs::symlink(&outside, scratch.0.join("skills.json")).unwrap();
    let why = load(&scratch.location()).unwrap_err()[0].to_string();
    let _ = std::fs::remove_file(&outside);
    assert!(
        why.starts_with("skills.json: the file: it is a symbolic link")
            && why.contains("Replace the link"),
        "{why}"
    );
}

#[test]
fn a_stack_file_the_directory_owner_owns_is_not_refused_for_ownership() {
    // The common case: the directory and its files share an owner, so the
    // ownership guard does not fire. Refusing a file another user owns needs a
    // second user, which a unit test cannot make without root.
    let scratch = Scratch::new(&[("skills.json", r#"{"version":1}"#)]);
    assert!(!super::files::owned_by_another(
        &scratch.0.join("skills.json"),
        &scratch.0
    ));
}

#[test]
fn the_refusal_to_start_names_the_directory_each_line_and_the_check_command() {
    let refusal = refusal(
        Path::new("/srv/stack"),
        &[StackError::new("models.json", "upstreams[0].url", "p", "f")],
    );
    assert!(refusal.starts_with("refusing to start: the agent stack in /srv/stack is not valid"));
    assert!(refusal.contains("`whelk server stack check`"));
    assert!(refusal.ends_with("\n  models.json: upstreams[0].url: p. f."));
}

fn row<'a>(resolved: &'a Resolved, key: &str) -> &'a report::Row {
    resolved
        .rows
        .iter()
        .find(|row| row.key == key)
        .unwrap_or_else(|| panic!("no row {key}"))
}

#[test]
fn a_stack_file_wins_over_the_environment_and_the_environment_over_the_default() {
    let env = env_of(&[
        ("WHELK_UPSTREAMS", "old"),
        ("WHELK_UPSTREAM_LMSTUDIO_KEY", "sk-not-shown"),
        ("WHELK_ROUTE_RESEARCH", "old/model"),
        ("WHELK_EMBED_URL", "http://127.0.0.1:11434/v1"),
    ]);
    let stack = load(&fixture()).unwrap();
    let resolved = Resolved::new(&fixture(), &stack, env);

    let upstreams = row(&resolved, "upstreams");
    assert_eq!(upstreams.source, Source::Stack);
    assert_eq!(upstreams.value, serde_json::json!(["lmstudio", "cloud"]));

    let embed = row(&resolved, "embed.url");
    assert_eq!(embed.source, Source::Environment);
    assert_eq!(embed.value, "http://127.0.0.1:11434/v1");

    let hooks = row(&resolved, "hooks");
    assert_eq!(hooks.source, Source::Default);
    assert_eq!(hooks.value, serde_json::Value::Null);
    assert_eq!(hooks.default, "no hooks");

    let research = row(&resolved, "routes.research");
    assert_eq!(
        research.source,
        Source::Stack,
        "models.json declares routes, so it owns each task"
    );
    assert_eq!(research.value, serde_json::Value::Null);

    let key = row(&resolved, "upstreams.lmstudio.key");
    assert_eq!(key.source, Source::Environment);
    assert!(key.withheld);
    assert!(!resolved.report().to_string().contains("sk-not-shown"));

    assert_eq!(resolved.shadowed.len(), 2, "{:#?}", resolved.shadowed);
    assert!(resolved.shadowed[0].starts_with(
        "WHELK_UPSTREAMS is set in the environment, and upstreams in the stack file models.json sets it too, so the stack file wins."
    ));
    assert!(resolved.shadowed[1].starts_with(
        "WHELK_ROUTE_RESEARCH is set in the environment, and the stack file models.json declares routes without it, so the server does not read it."
    ));

    let report = resolved.report();
    assert_eq!(report["precedence"], report::PRECEDENCE);
    assert_eq!(report["rungs"]["default"], "writes");
    assert_eq!(report["rungs"]["default_source"], "stack");
    assert_eq!(
        report["rungs"]["table"][3]["parks"],
        serde_json::json!(["third_party", "shell"])
    );
    assert_eq!(report["rungs"]["table"][3]["source"], "stack");
    assert_eq!(report["rungs"]["table"][0]["source"], "default");
}

#[test]
fn an_environment_value_that_can_carry_a_credential_is_withheld_from_the_report() {
    let env = env_of(&[(
        "WHELK_SERVER_MCP_SERVERS",
        "notes=https://notes.example/mcp?token=abc|seats",
    )]);
    let resolved = Resolved::new(&fixture(), &Stack::default(), env);
    let servers = row(&resolved, "mcp_servers");
    assert_eq!(servers.source, Source::Environment);
    assert!(servers.withheld);
    assert!(!resolved.report().to_string().contains("token=abc"));
}

const SERVER_ENV: &[(&str, &str)] = &[
    ("WHELK_UPSTREAMS", "lmstudio,cloud"),
    ("WHELK_UPSTREAM_LMSTUDIO_URL", "http://127.0.0.1:1234/v1"),
    ("WHELK_UPSTREAM_CLOUD_URL", "https://api.example.com/v1"),
    ("WHELK_UPSTREAM_CLOUD_EXPOSURE", "cloud"),
    ("WHELK_UPSTREAM_CLOUD_CONTEXT", "128000"),
    ("WHELK_UPSTREAM_CLOUD_KEY", "sk-stays-in-the-environment"),
    ("WHELK_ROUTE_CODE", "lmstudio/qwen3-coder,cloud/large"),
    ("WHELK_MODEL_HOST_MODEL", "certified"),
    ("WHELK_ACP_DSH_COMMAND", "dsh acp --quiet"),
    ("WHELK_ACP_DSH_NETWORK", "1"),
    ("WHELK_ACP_DSH_ENV", "API_KEY=harness-secret"),
    ("WHELK_PLAYBOOKS", "/srv/playbooks"),
    (
        "WHELK_SERVER_MCP_SERVERS",
        "scriptorium=https://scriptorium.example/mcp|SCRIPTORIUM_TOKEN|seats",
    ),
    ("WHELK_MCP_STDIO_NETWORK", "notes"),
    ("WHELK_MCP_STDIO_SERVERS", "notes=notes-mcp --token secret"),
    ("WHELK_SEARXNG_URL", "http://127.0.0.1:8888"),
    ("WHELK_FEEDS", "https://news.example/feed.xml"),
    ("WHELK_GATEWAY_ENABLED", "true"),
    ("WHELK_GATEWAY_TOOLS", "local_files.read_file"),
    ("WHELK_SERVER_TOKEN", "the-bearer"),
];

#[test]
fn an_export_of_the_environment_reads_back_as_the_same_effective_stack() {
    let env = env_of(SERVER_ENV);
    let export = export(&env);
    let scratch = Scratch::new(&[]);
    let written = export.write(&scratch.0).expect("the export writes");
    assert_eq!(written.len(), 4, "{written:?}");

    for text in export.files.values() {
        for secret in ["sk-stays", "harness-secret", "the-bearer", "--token"] {
            assert!(
                !text.contains(secret),
                "{secret} reached a stack file:\n{text}"
            );
        }
    }

    let from_env = Resolved::new(&scratch.location(), &Stack::default(), &env);
    let stack = load(&scratch.location()).expect("the export is a valid stack");
    let from_files = Resolved::new(&scratch.location(), &stack, env_of(&[]));
    for before in &from_env.rows {
        if before.withheld || before.source == Source::Default {
            continue;
        }
        let after = row(&from_files, &before.key);
        assert_eq!(after.source, Source::Stack, "{}", before.key);
        assert_eq!(after.value, before.value, "{}", before.key);
    }
    assert!(export.covered.contains(&"WHELK_UPSTREAMS".to_string()));
    assert!(export
        .covered
        .contains(&"WHELK_ACP_DSH_NETWORK".to_string()));
    assert!(!export.covered.iter().any(|name| name.ends_with("_KEY")));
    assert!(!export.covered.contains(&"WHELK_ACP_DSH_ENV".to_string()));
    assert!(!export
        .covered
        .contains(&"WHELK_MCP_STDIO_SERVERS".to_string()));

    let again = export.write(&scratch.0).unwrap_err();
    assert!(
        again.contains("an export never replaces a stack file"),
        "{again}"
    );
}

#[test]
fn an_export_leaves_an_item_that_a_stack_file_cannot_hold_in_the_environment() {
    let export = export(env_of(&[
        (
            "WHELK_SERVER_MCP_SERVERS",
            "notes=https://notes.example/mcp?token=abc",
        ),
        ("WHELK_SEARXNG_URL", "http://127.0.0.1:8888"),
    ]));
    let connectors = &export.files["connectors.json"];
    assert!(!connectors.contains("token=abc"), "{connectors}");
    assert!(connectors.contains("\"searxng_url\""), "{connectors}");
    assert_eq!(export.covered, vec!["WHELK_SEARXNG_URL".to_string()]);
    assert!(
        export.notes[0].starts_with("mcp_servers in connectors.json stays in the environment"),
        "{:?}",
        export.notes
    );
}

#[test]
fn an_empty_environment_exports_nothing_and_says_so() {
    let export = export(env_of(&[]));
    let why = export.write(Path::new("/nonexistent")).unwrap_err();
    assert!(why.contains("nothing to export"), "{why}");
}
