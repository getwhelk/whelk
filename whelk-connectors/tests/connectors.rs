use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use whelk_connectors::{ConnectorError, ConnectorRegistry, LocalFiles, ToolCuration};

static N: AtomicU64 = AtomicU64::new(0);

struct TempRoot {
    path: PathBuf,
}

impl TempRoot {
    fn with_file(rel: &str, contents: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "whelk-connectors-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        std::fs::create_dir_all(&path).unwrap();
        std::fs::write(path.join(rel), contents).unwrap();
        TempRoot { path }
    }
}

impl Drop for TempRoot {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

fn registry_with_local_files(root: &TempRoot) -> ConnectorRegistry {
    let mut registry = ConnectorRegistry::new();
    registry
        .register(Arc::new(LocalFiles::new(root.path.clone())))
        .expect("one id");
    registry
}

#[test]
fn advertises_prefixed_tools() {
    let root = TempRoot::with_file("a.txt", "hi");
    let registry = registry_with_local_files(&root);
    let names: Vec<_> = registry
        .advertised_tools()
        .into_iter()
        .map(|t| t.name)
        .collect();
    assert!(
        names.contains(&"local_files.read_file".to_string()),
        "{names:?}"
    );
    assert!(
        names.contains(&"local_files.list_dir".to_string()),
        "{names:?}"
    );
    assert!(names.contains(&"local_files.grep".to_string()), "{names:?}");
    assert!(
        names.iter().all(|n| n.starts_with("local_files.")),
        "{names:?}"
    );
}

#[test]
fn dispatches_a_call_to_its_connector() {
    let root = TempRoot::with_file("note.txt", "from the folder\n");
    let registry = registry_with_local_files(&root);
    let out = registry
        .dispatch(
            "local_files.read_file",
            &serde_json::json!({ "path": "note.txt" }),
            std::path::Path::new("."),
        )
        .unwrap();
    assert!(out.starts_with("     1\tfrom the folder\n"), "{out}");
}

#[test]
fn attributes_the_source_unbadged_for_local_files() {
    let root = TempRoot::with_file("a.txt", "x");
    let registry = registry_with_local_files(&root);
    let source = registry
        .source_for("local_files.read_file")
        .expect("a source");
    assert_eq!(source.connector_id, "local_files");
    assert!(
        !source.badged,
        "local files is the in-perimeter, unbadged connector"
    );
    assert!(registry.source_for("github.list_prs").is_none());
    assert!(registry.owns("local_files.read_file"));
    assert!(!registry.owns("github.list_prs"));
}

#[test]
fn read_tools_are_not_permission_gated() {
    let root = TempRoot::with_file("a.txt", "x");
    let registry = registry_with_local_files(&root);
    assert!(!registry.requires_permission("local_files.read_file"));
}

#[test]
fn permission_gate_fails_closed_for_unresolvable_names() {
    let root = TempRoot::with_file("a.txt", "x");
    let registry = registry_with_local_files(&root);
    assert!(registry.requires_permission("read_file"));
    assert!(registry.requires_permission("notion.search"));
    assert!(registry.requires_permission("local_files.write_file"));
}

#[test]
fn the_third_party_flag_answers_for_every_tool_a_connector_offers() {
    let root = TempRoot::with_file("a.txt", "x");
    let registry = registry_with_local_files(&root);
    assert!(!registry.reaches_third_party("local_files.read_file"));
}

#[test]
fn the_third_party_gate_fails_closed_for_unresolvable_names() {
    let root = TempRoot::with_file("a.txt", "x");
    let registry = registry_with_local_files(&root);
    assert!(registry.reaches_third_party("read_file"));
    assert!(registry.reaches_third_party("notion.search"));
    assert!(registry.reaches_third_party("local_files.write_file"));
}

#[test]
fn every_tool_that_leaves_the_machine_says_so() {
    use whelk_connectors::Connector;
    let outward: Vec<(&str, Vec<whelk_connectors::ConnectorTool>)> = vec![
        (
            "web_fetch",
            whelk_connectors::WebFetchConnector::new().tools(),
        ),
        (
            "searxng",
            whelk_connectors::SearxngConnector::new(None).tools(),
        ),
        (
            "deep_research",
            whelk_connectors::DeepResearchConnector::from_env().tools(),
        ),
        ("browser", whelk_connectors::BrowserConnector::new().tools()),
        ("github", whelk_connectors::GhConnector::new().tools()),
    ];
    for (id, tools) in outward {
        assert!(!tools.is_empty(), "{id} advertises no tools");
        for tool in tools {
            assert!(
                tool.reaches_third_party,
                "{id}.{} reaches a third party and must say so",
                tool.name
            );
        }
    }
}

#[test]
fn error_paths() {
    let root = TempRoot::with_file("a.txt", "x");
    let registry = registry_with_local_files(&root);
    assert!(matches!(
        registry.dispatch(
            "read_file",
            &serde_json::json!({}),
            std::path::Path::new(".")
        ),
        Err(ConnectorError::Unprefixed(_))
    ));
    assert!(matches!(
        registry.dispatch(
            "notion.search",
            &serde_json::json!({}),
            std::path::Path::new(".")
        ),
        Err(ConnectorError::UnknownConnector(_))
    ));
    assert!(matches!(
        registry.dispatch(
            "local_files.write_file",
            &serde_json::json!({}),
            std::path::Path::new(".")
        ),
        Err(ConnectorError::UnknownTool(_))
    ));
}

#[test]
fn the_connector_is_jailed_to_its_root() {
    let root = TempRoot::with_file("inside.txt", "ok");
    let registry = registry_with_local_files(&root);
    let err = registry
        .dispatch(
            "local_files.read_file",
            &serde_json::json!({ "path": "../escape" }),
            std::path::Path::new("."),
        )
        .unwrap_err();
    assert!(
        matches!(err, ConnectorError::Failed(_)),
        "escape must fail: {err:?}"
    );
}

fn curated_local_files(root: &TempRoot, curation: ToolCuration) -> ConnectorRegistry {
    let mut registry = ConnectorRegistry::new();
    registry
        .register_curated(Arc::new(LocalFiles::new(root.path.clone())), curation)
        .expect("one id");
    registry
}

#[test]
fn curation_hides_a_tool_from_advertisement_and_dispatch() {
    let root = TempRoot::with_file("a.txt", "x");
    let registry = curated_local_files(&root, ToolCuration::new().hide("grep"));

    let names: Vec<_> = registry
        .advertised_tools()
        .into_iter()
        .map(|t| t.name)
        .collect();
    assert!(
        names.contains(&"local_files.read_file".to_string()),
        "{names:?}"
    );
    assert!(
        !names.iter().any(|n| n == "local_files.grep"),
        "hidden: {names:?}"
    );

    assert!(matches!(
        registry.dispatch(
            "local_files.grep",
            &serde_json::json!({ "query": "x" }),
            std::path::Path::new(".")
        ),
        Err(ConnectorError::UnknownTool(_))
    ));
}

#[test]
fn curation_renames_a_tool_and_dispatch_maps_it_back() {
    let root = TempRoot::with_file("note.txt", "hello\n");
    let registry = curated_local_files(&root, ToolCuration::new().rename("read_file", "cat"));

    let names: Vec<_> = registry
        .advertised_tools()
        .into_iter()
        .map(|t| t.name)
        .collect();
    assert!(
        names.contains(&"local_files.cat".to_string()),
        "exposed as cat: {names:?}"
    );
    assert!(
        !names.iter().any(|n| n == "local_files.read_file"),
        "{names:?}"
    );

    let out = registry
        .dispatch(
            "local_files.cat",
            &serde_json::json!({ "path": "note.txt" }),
            std::path::Path::new("."),
        )
        .unwrap();
    assert!(out.starts_with("     1\thello\n"), "{out}");

    assert!(!registry.requires_permission("local_files.cat"));

    assert!(matches!(
        registry.dispatch(
            "local_files.read_file",
            &serde_json::json!({ "path": "note.txt" }),
            std::path::Path::new(".")
        ),
        Err(ConnectorError::UnknownTool(_))
    ));
    assert!(registry.requires_permission("local_files.read_file"));
}

#[test]
fn curation_overrides_a_tool_description() {
    let root = TempRoot::with_file("a.txt", "x");
    let registry = curated_local_files(
        &root,
        ToolCuration::new().describe("read_file", "Read a file from the exposed folder."),
    );
    let read = registry
        .advertised_tools()
        .into_iter()
        .find(|t| t.name == "local_files.read_file")
        .expect("read_file advertised");
    assert_eq!(read.description, "Read a file from the exposed folder.");
}

#[test]
fn an_uncurated_connector_is_passthrough() {
    let root = TempRoot::with_file("a.txt", "x");
    let registry = registry_with_local_files(&root);
    let names: Vec<_> = registry
        .advertised_tools()
        .into_iter()
        .map(|t| t.name)
        .collect();
    assert!(
        names.contains(&"local_files.read_file".to_string()),
        "{names:?}"
    );
    assert!(names.contains(&"local_files.grep".to_string()), "{names:?}");
}

struct Notes;

impl whelk_connectors::Connector for Notes {
    fn id(&self) -> &str {
        "notes"
    }
    fn badged(&self) -> bool {
        true
    }
    fn tools(&self) -> Vec<whelk_connectors::ConnectorTool> {
        [("read", false), ("write", true)]
            .into_iter()
            .map(|(name, writes)| whelk_connectors::ConnectorTool {
                name: name.to_string(),
                description: format!("{name} a note"),
                parameters_schema: serde_json::json!({ "type": "object" }),
                requires_permission: writes,
                reaches_third_party: true,
                cost_micros: None,
            })
            .collect()
    }
    fn call(&self, tool: &str, _: &serde_json::Value) -> Result<String, ConnectorError> {
        Ok(format!("ran {tool}"))
    }
    fn egress(&self) -> whelk_connectors::egress_guard::HostPolicy {
        whelk_connectors::egress_guard::HostPolicy::NoHost
    }
}

fn notes(read_only: bool) -> ConnectorRegistry {
    let mut registry = ConnectorRegistry::new();
    registry.register(Arc::new(Notes)).expect("one id");
    if read_only {
        registry.grant_read_only("notes");
    }
    registry
}

fn offered(registry: &ConnectorRegistry) -> Vec<String> {
    registry
        .advertised_tools()
        .into_iter()
        .map(|t| t.name)
        .collect()
}

#[test]
fn a_read_only_grant_hides_the_write_tools_and_refuses_a_direct_write() {
    let registry = notes(true);
    assert_eq!(offered(&registry), ["notes.read"]);
    let here = std::path::Path::new(".");
    let empty = serde_json::json!({});
    assert_eq!(
        registry.dispatch("notes.read", &empty, here).unwrap(),
        "ran read"
    );
    let refused = registry.dispatch("notes.write", &empty, here).unwrap_err();
    assert!(refused.to_string().contains("read-only grant"), "{refused}");
}

#[test]
fn a_write_grant_offers_and_runs_the_write_tools() {
    let registry = notes(false);
    assert_eq!(offered(&registry), ["notes.read", "notes.write"]);
    let ran = registry
        .dispatch(
            "notes.write",
            &serde_json::json!({}),
            std::path::Path::new("."),
        )
        .unwrap();
    assert_eq!(ran, "ran write");
}
