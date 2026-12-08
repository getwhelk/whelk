use std::collections::BTreeMap;

use serde_json::{json, Value};

use crate::{
    delete, delete_reading_refusals, get, post_reading_refusals, probe_agent, HubStreamEnd,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetupField {
    pub setting: String,
    pub label: String,
    pub secret: bool,
    pub placeholder: String,
    pub choices: Vec<String>,
    pub set: bool,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectorSetup {
    pub id: String,
    pub display_name: String,
    pub badged: bool,
    pub flow: String,
    pub checkable: bool,
    pub fields: Vec<SetupField>,
    pub guide: Vec<String>,
    pub state: String,
    pub reason: Option<String>,
    pub needs_node: bool,
}

impl ConnectorSetup {
    pub fn state_line(&self) -> String {
        let label = match self.state.as_str() {
            "ready" => "Ready.",
            "needs_setup" => "Needs setup.",
            "needs_auth" => "Needs sign in.",
            "broken" => "Not available.",
            other => other,
        };
        match &self.reason {
            Some(reason) => format!("{label} {reason}"),
            None => label.to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectorList {
    pub connectors: Vec<ConnectorSetup>,
    pub node_present: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpServer {
    pub id: String,
    pub url: String,
    pub seats: bool,
    pub has_bearer: bool,
    pub healthy: bool,
    pub problem: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BroughtPlugin {
    pub id: String,
    pub transport: String,
    pub served: bool,
    pub boundary: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrowserReport {
    pub browser: Option<String>,
    pub node: bool,
    pub safaridriver: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckResult {
    pub ok: bool,
    pub detail: String,
}

fn string(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

pub fn parse_connectors(body: &str) -> Option<ConnectorList> {
    let value: Value = serde_json::from_str(body).ok()?;
    let connectors = value
        .get("connectors")?
        .as_array()?
        .iter()
        .map(parse_connector)
        .collect();
    Some(ConnectorList {
        connectors,
        node_present: value
            .get("node_present")
            .and_then(Value::as_bool)
            .unwrap_or(false),
    })
}

fn parse_connector(value: &Value) -> ConnectorSetup {
    let fields = value
        .get("fields")
        .and_then(Value::as_array)
        .map(|fields| fields.iter().map(parse_field).collect())
        .unwrap_or_default();
    let guide = value
        .get("guide")
        .and_then(Value::as_array)
        .map(|guide| {
            guide
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    ConnectorSetup {
        id: string(value, "id"),
        display_name: string(value, "display_name"),
        badged: value
            .get("badged")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        flow: string(value, "flow"),
        checkable: value
            .get("checkable")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        fields,
        guide,
        state: string(value, "state"),
        reason: value
            .get("reason")
            .and_then(Value::as_str)
            .map(str::to_string),
        needs_node: value
            .get("needs_node")
            .and_then(Value::as_bool)
            .unwrap_or(false),
    }
}

fn parse_field(value: &Value) -> SetupField {
    SetupField {
        setting: string(value, "setting"),
        label: string(value, "label"),
        secret: value
            .get("secret")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        placeholder: string(value, "placeholder"),
        choices: value
            .get("choices")
            .and_then(Value::as_array)
            .map(|choices| {
                choices
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default(),
        set: value.get("set").and_then(Value::as_bool).unwrap_or(false),
        value: string(value, "value"),
    }
}

/// The connector-setup list. `Ok(None)` means this token is not the operator,
/// so the caller falls back to the member catalog. `Err` is a real load or
/// network error the caller must surface, not a silent empty state.
pub fn operator_connectors(
    base_url: &str,
    token: Option<&str>,
) -> Result<Option<ConnectorList>, HubStreamEnd> {
    match get(&probe_agent(), base_url, token, "admin/connectors") {
        Ok(body) => parse_connectors(&body)
            .map(Some)
            .ok_or(HubStreamEnd::ServerAnswerUnreadable),
        Err(HubStreamEnd::TokenRefused { .. } | HubStreamEnd::Refused { .. }) => Ok(None),
        Err(other) => Err(other),
    }
}

pub fn check_connector(
    base_url: &str,
    token: Option<&str>,
    id: &str,
    fields: &BTreeMap<String, String>,
) -> Result<CheckResult, HubStreamEnd> {
    let body = Value::Object(
        fields
            .iter()
            .map(|(name, value)| (name.clone(), Value::String(value.clone())))
            .collect(),
    );
    let answer = post_reading_refusals(
        base_url,
        token,
        &format!("admin/connectors/{id}/check"),
        &body,
    )?;
    Ok(CheckResult {
        ok: answer.get("ok").and_then(Value::as_bool).unwrap_or(false),
        detail: string(&answer, "detail"),
    })
}

pub fn connect_github(
    base_url: &str,
    token: Option<&str>,
    github_token: &str,
) -> Result<(), HubStreamEnd> {
    post_reading_refusals(
        base_url,
        token,
        "admin/connectors/github/token",
        &json!({ "token": github_token }),
    )
    .map(|_| ())
}

pub fn browser_detect(base_url: &str, token: Option<&str>) -> Option<BrowserReport> {
    let body = get(
        &probe_agent(),
        base_url,
        token,
        "admin/connectors/browser/detect",
    )
    .ok()?;
    let value: Value = serde_json::from_str(&body).ok()?;
    Some(BrowserReport {
        browser: value
            .get("browser")
            .and_then(Value::as_str)
            .map(str::to_string),
        node: value.get("node").and_then(Value::as_bool).unwrap_or(false),
        safaridriver: value
            .get("safaridriver")
            .and_then(Value::as_bool)
            .unwrap_or(false),
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemoryEntry {
    pub id: u64,
    pub text: String,
    pub tags: Vec<String>,
    pub parent_id: Option<u64>,
    pub created_at: i64,
}

pub fn parse_memory_entries(body: &str) -> Vec<MemoryEntry> {
    serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|value| value.get("entries").cloned())
        .and_then(|entries| entries.as_array().cloned())
        .unwrap_or_default()
        .iter()
        .filter_map(|entry| {
            Some(MemoryEntry {
                id: entry.get("id").and_then(Value::as_u64)?,
                text: string(entry, "text"),
                tags: entry
                    .get("tags")
                    .and_then(Value::as_array)
                    .map(|tags| {
                        tags.iter()
                            .filter_map(Value::as_str)
                            .map(str::to_string)
                            .collect()
                    })
                    .unwrap_or_default(),
                parent_id: entry.get("parent_id").and_then(Value::as_u64),
                created_at: entry.get("created_at").and_then(Value::as_i64).unwrap_or(0),
            })
        })
        .collect()
}

pub fn memory_entries(base_url: &str, token: Option<&str>) -> Option<Vec<MemoryEntry>> {
    let body = get(
        &probe_agent(),
        base_url,
        token,
        "admin/connectors/memory/entries",
    )
    .ok()?;
    Some(parse_memory_entries(&body))
}

pub fn forget_memory(
    base_url: &str,
    token: Option<&str>,
    id: u64,
) -> Result<Vec<u64>, HubStreamEnd> {
    let answer = delete_reading_refusals(
        base_url,
        token,
        &format!("admin/connectors/memory/entries/{id}"),
    )?;
    Ok(answer
        .get("removed")
        .and_then(Value::as_array)
        .map(|ids| ids.iter().filter_map(Value::as_u64).collect())
        .unwrap_or_default())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrainEpisode {
    pub uuid: String,
    pub text: String,
    pub label: String,
}

pub fn parse_brain_episodes(body: &str) -> Vec<BrainEpisode> {
    serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|value| value.get("episodes").cloned())
        .and_then(|episodes| episodes.as_array().cloned())
        .unwrap_or_default()
        .iter()
        .filter_map(|episode| {
            Some(BrainEpisode {
                uuid: episode.get("uuid").and_then(Value::as_str)?.to_string(),
                text: string(episode, "text"),
                label: string(episode, "label"),
            })
        })
        .collect()
}

pub fn brain_episodes(base_url: &str, token: Option<&str>) -> Option<Vec<BrainEpisode>> {
    let body = get(
        &probe_agent(),
        base_url,
        token,
        "admin/connectors/brain/episodes",
    )
    .ok()?;
    Some(parse_brain_episodes(&body))
}

pub fn forget_brain_episode(
    base_url: &str,
    token: Option<&str>,
    uuid: &str,
) -> Result<String, HubStreamEnd> {
    let answer = delete_reading_refusals(
        base_url,
        token,
        &format!("admin/connectors/brain/episodes/{uuid}"),
    )?;
    Ok(answer
        .get("message")
        .and_then(Value::as_str)
        .unwrap_or("Forgot the memory from the org brain.")
        .to_string())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StyleProfileView {
    pub enabled: bool,
    pub profile: Option<String>,
    pub built_at: Option<String>,
    pub sample_size: u64,
    pub edited: bool,
}

pub fn parse_style_profile(body: &str) -> StyleProfileView {
    let value: Value = serde_json::from_str(body).unwrap_or_default();
    StyleProfileView {
        enabled: value
            .get("enabled")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        profile: value
            .get("profile")
            .and_then(Value::as_str)
            .map(str::to_string),
        built_at: value
            .get("built_at")
            .and_then(Value::as_str)
            .map(str::to_string),
        sample_size: value
            .get("sample_size")
            .and_then(Value::as_u64)
            .unwrap_or(0),
        edited: value
            .get("edited")
            .and_then(Value::as_bool)
            .unwrap_or(false),
    }
}

pub fn style_profile(base_url: &str, token: Option<&str>) -> Option<StyleProfileView> {
    let body = get(
        &probe_agent(),
        base_url,
        token,
        "admin/connectors/style-profile",
    )
    .ok()?;
    Some(parse_style_profile(&body))
}

pub fn write_style_profile(
    base_url: &str,
    token: Option<&str>,
    profile: &str,
) -> Result<(), HubStreamEnd> {
    post_reading_refusals(
        base_url,
        token,
        "admin/connectors/style-profile",
        &json!({ "profile": profile }),
    )
    .map(|_| ())
}

pub fn rebuild_style_profile(base_url: &str, token: Option<&str>) -> Result<u64, HubStreamEnd> {
    let answer = post_reading_refusals(
        base_url,
        token,
        "admin/connectors/style-profile/rebuild",
        &json!({}),
    )?;
    Ok(answer.get("built").and_then(Value::as_u64).unwrap_or(0))
}

pub fn delete_style_profile(base_url: &str, token: Option<&str>) -> Result<(), HubStreamEnd> {
    delete_reading_refusals(base_url, token, "admin/connectors/style-profile").map(|_| ())
}

pub fn save_settings(
    base_url: &str,
    token: Option<&str>,
    changes: &BTreeMap<String, String>,
) -> Result<(), HubStreamEnd> {
    let body = Value::Object(
        changes
            .iter()
            .map(|(name, value)| (name.clone(), Value::String(value.clone())))
            .collect(),
    );
    post_reading_refusals(base_url, token, "admin/settings", &body).map(|_| ())
}

pub fn boundary_badge(boundary: Option<&str>) -> Option<&'static str> {
    match boundary {
        Some("local") | Some("your_network") => Some("Private by Whelk"),
        Some("cloud") => Some("cloud"),
        _ => None,
    }
}

pub fn parse_brought_plugins(body: &str) -> Vec<BroughtPlugin> {
    serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|value| value.get("brought").cloned())
        .and_then(|rows| rows.as_array().cloned())
        .unwrap_or_default()
        .iter()
        .map(|row| BroughtPlugin {
            id: string(row, "id"),
            transport: string(row, "transport"),
            served: row.get("served").and_then(Value::as_bool).unwrap_or(false),
            boundary: row
                .get("boundary")
                .and_then(Value::as_str)
                .map(str::to_string),
        })
        .collect()
}

pub fn brought_plugins(
    base_url: &str,
    token: Option<&str>,
) -> Result<Vec<BroughtPlugin>, HubStreamEnd> {
    let body = get(&probe_agent(), base_url, token, "connectors/brought")?;
    Ok(parse_brought_plugins(&body))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogPlugin {
    pub id: String,
    pub name: String,
    pub summary: String,
    pub publisher: String,
    pub boundary: Option<String>,
    pub tier: String,
    pub license: String,
    pub paid: bool,
    pub installed: bool,
    pub enabled: bool,
    pub reaches: Vec<String>,
}

pub fn parse_catalog(body: &str) -> Vec<CatalogPlugin> {
    serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|value| value.get("plugins").cloned())
        .and_then(|rows| rows.as_array().cloned())
        .unwrap_or_default()
        .iter()
        .map(|row| CatalogPlugin {
            id: string(row, "id"),
            name: string(row, "name"),
            summary: string(row, "summary"),
            publisher: string(row, "publisher"),
            boundary: row
                .get("boundary")
                .and_then(Value::as_str)
                .map(str::to_string),
            tier: string(row, "tier"),
            license: string(row, "license"),
            paid: row.get("paid").and_then(Value::as_bool).unwrap_or(false),
            installed: row
                .get("installed")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            enabled: row.get("enabled").and_then(Value::as_bool).unwrap_or(false),
            reaches: row
                .get("reaches")
                .and_then(Value::as_array)
                .map(|hosts| {
                    hosts
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default(),
        })
        .collect()
}

pub fn plugin_catalog(
    base_url: &str,
    token: Option<&str>,
) -> Result<Vec<CatalogPlugin>, HubStreamEnd> {
    let body = get(&probe_agent(), base_url, token, "plugins/catalog")?;
    Ok(parse_catalog(&body))
}

pub fn install_plugin(
    base_url: &str,
    token: Option<&str>,
    id: &str,
) -> Result<Vec<CatalogPlugin>, HubStreamEnd> {
    let value = post_reading_refusals(base_url, token, "plugins/install", &json!({ "id": id }))?;
    Ok(parse_catalog(&value.to_string()))
}

pub fn uninstall_plugin(
    base_url: &str,
    token: Option<&str>,
    id: &str,
) -> Result<Vec<CatalogPlugin>, HubStreamEnd> {
    let value = post_reading_refusals(base_url, token, "plugins/uninstall", &json!({ "id": id }))?;
    Ok(parse_catalog(&value.to_string()))
}

pub fn parse_mcp_servers(body: &str) -> Vec<McpServer> {
    serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|value| value.get("servers").cloned())
        .and_then(|servers| servers.as_array().cloned())
        .unwrap_or_default()
        .iter()
        .map(|server| McpServer {
            id: string(server, "id"),
            url: string(server, "url"),
            seats: server
                .get("seats")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            has_bearer: server
                .get("has_bearer")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            healthy: server
                .get("healthy")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            problem: server
                .get("problem")
                .and_then(Value::as_str)
                .map(str::to_string),
        })
        .collect()
}

pub fn mcp_servers(base_url: &str, token: Option<&str>) -> Option<Vec<McpServer>> {
    let body = get(&probe_agent(), base_url, token, "admin/mcp/servers").ok()?;
    Some(parse_mcp_servers(&body))
}

pub fn add_mcp_server(
    base_url: &str,
    token: Option<&str>,
    id: &str,
    url: &str,
    bearer: Option<&str>,
    seats: bool,
) -> Result<(), HubStreamEnd> {
    let mut body = json!({ "id": id, "url": url, "seats": seats });
    if let Some(bearer) = bearer.filter(|value| !value.trim().is_empty()) {
        body["bearer"] = Value::String(bearer.to_string());
    }
    post_reading_refusals(base_url, token, "admin/mcp/servers", &body).map(|_| ())
}

pub fn remove_mcp_server(
    base_url: &str,
    token: Option<&str>,
    id: &str,
) -> Result<(), HubStreamEnd> {
    delete(base_url, token, &format!("admin/mcp/servers/{id}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_connectors_reads_fields_and_state() {
        let body = r#"{
            "node_present": true,
            "connectors": [
                {
                    "id": "web_search",
                    "display_name": "Web search",
                    "badged": true,
                    "flow": "settings",
                    "checkable": true,
                    "state": "needs_setup",
                    "reason": null,
                    "needs_node": false,
                    "guide": ["Run your own SearXNG."],
                    "fields": [
                        { "setting": "WHELK_WEB_SEARCH_PROVIDER", "label": "Provider", "secret": false, "placeholder": "searxng", "choices": ["searxng","cloudflare"], "set": true }
                    ]
                }
            ]
        }"#;
        let list = parse_connectors(body).unwrap();
        assert!(list.node_present);
        assert_eq!(list.connectors.len(), 1);
        let web = &list.connectors[0];
        assert_eq!(web.id, "web_search");
        assert!(web.badged);
        assert_eq!(web.state_line(), "Needs setup.");
        assert_eq!(web.fields[0].choices, vec!["searxng", "cloudflare"]);
        assert!(web.fields[0].set);
    }

    #[test]
    fn parse_memory_entries_reads_lineage_and_time() {
        let body = r#"{"entries":[
            {"id":2,"text":"child","tags":[],"parent_id":1,"created_at":1760000100},
            {"id":1,"text":"root","tags":["note"],"created_at":1760000000}
        ]}"#;
        let entries = parse_memory_entries(body);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].id, 2);
        assert_eq!(entries[0].parent_id, Some(1));
        assert_eq!(entries[1].tags, vec!["note".to_string()]);
        assert_eq!(entries[1].parent_id, None);
        assert_eq!(entries[0].created_at, 1_760_000_100);
    }

    #[test]
    fn parse_brain_episodes_reads_uuid_text_and_label() {
        let body = r#"{"episodes":[
            {"uuid":"11111111-0000-4000-8000-000000000000","text":"the release train cuts on the first","label":"open"},
            {"uuid":"22222222-0000-4000-8000-000000000000","text":"payroll is frozen","label":"team"}
        ]}"#;
        let episodes = parse_brain_episodes(body);
        assert_eq!(episodes.len(), 2);
        assert_eq!(episodes[0].uuid, "11111111-0000-4000-8000-000000000000");
        assert_eq!(episodes[0].label, "open");
        assert_eq!(episodes[1].text, "payroll is frozen");
    }

    #[test]
    fn parse_style_profile_reads_the_fields() {
        let body = r#"{"enabled":true,"profile":"Warm and brief.","built_at":"2026-11-04T00:00:00Z","sample_size":40,"edited":false}"#;
        let view = parse_style_profile(body);
        assert!(view.enabled);
        assert_eq!(view.profile.as_deref(), Some("Warm and brief."));
        assert_eq!(view.built_at.as_deref(), Some("2026-11-04T00:00:00Z"));
        assert_eq!(view.sample_size, 40);
        assert!(!view.edited);
    }

    #[test]
    fn parse_style_profile_reads_an_off_server_with_no_profile() {
        let view = parse_style_profile(r#"{"enabled":false}"#);
        assert!(!view.enabled);
        assert_eq!(view.profile, None);
        assert_eq!(view.sample_size, 0);
    }

    #[test]
    fn style_profile_read_edit_rebuild_and_delete_go_through_the_admin_routes() {
        use crate::fake::{FakeHub, OPERATOR_TOKEN};
        let hub = FakeHub::whelk_server(&[], Vec::new());
        let view = style_profile(hub.base_url(), Some(OPERATOR_TOKEN)).expect("a profile");
        assert!(view.enabled);
        assert_eq!(view.sample_size, 40);
        write_style_profile(hub.base_url(), Some(OPERATOR_TOKEN), "Edited guidance.")
            .expect("the edit writes");
        let built = rebuild_style_profile(hub.base_url(), Some(OPERATOR_TOKEN)).expect("a rebuild");
        assert_eq!(built, 40);
        delete_style_profile(hub.base_url(), Some(OPERATOR_TOKEN)).expect("the delete");
    }

    #[test]
    fn memory_entries_and_forget_go_through_the_admin_routes() {
        use crate::fake::{FakeHub, OPERATOR_TOKEN};
        let hub = FakeHub::whelk_server(&[], Vec::new());
        let entries = memory_entries(hub.base_url(), Some(OPERATOR_TOKEN)).expect("a list");
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].parent_id, Some(1));

        let removed = forget_memory(hub.base_url(), Some(OPERATOR_TOKEN), 1).expect("a forget");
        assert_eq!(
            removed,
            vec![1, 2],
            "forgetting the root takes the derived child"
        );

        assert!(
            memory_entries(hub.base_url(), Some("member")).is_none(),
            "a non-operator token gets no list"
        );
    }

    #[test]
    fn a_boundary_maps_to_the_badge_text_and_an_unknown_one_shows_none() {
        assert_eq!(boundary_badge(Some("local")), Some("Private by Whelk"));
        assert_eq!(
            boundary_badge(Some("your_network")),
            Some("Private by Whelk")
        );
        assert_eq!(boundary_badge(Some("cloud")), Some("cloud"));
        assert_eq!(boundary_badge(None), None);
        assert_eq!(boundary_badge(Some("martian")), None);
    }

    #[test]
    fn parse_brought_plugins_reads_each_row_and_keeps_the_boundary() {
        let body = r#"{"gateway_enabled":false,"brought":[
            {"id":"acme","transport":"remote","served":true,"boundary":"cloud"},
            {"id":"notes","transport":"stdio","served":true,"boundary":"local"},
            {"id":"box","transport":"remote","served":false,"boundary":"your_network"}
        ]}"#;
        let plugins = parse_brought_plugins(body);
        assert_eq!(plugins.len(), 3);
        assert_eq!(plugins[0].id, "acme");
        assert_eq!(plugins[0].boundary.as_deref(), Some("cloud"));
        assert_eq!(
            boundary_badge(plugins[0].boundary.as_deref()),
            Some("cloud")
        );
        assert_eq!(plugins[1].boundary.as_deref(), Some("local"));
        assert_eq!(
            boundary_badge(plugins[1].boundary.as_deref()),
            Some("Private by Whelk")
        );
        assert!(!plugins[2].served);
    }

    #[test]
    fn an_older_server_omits_the_boundary_and_the_row_shows_no_badge() {
        let body = r#"{"brought":[{"id":"acme","transport":"remote","served":true}]}"#;
        let plugins = parse_brought_plugins(body);
        assert_eq!(plugins.len(), 1);
        assert_eq!(plugins[0].boundary, None);
        assert_eq!(boundary_badge(plugins[0].boundary.as_deref()), None);
    }

    #[test]
    fn parse_catalog_reads_the_listing_fields_and_state() {
        let body = r#"{"plugins":[
            {"id":"searxng","name":"SearXNG","summary":"Private web search","publisher":"Whelk",
             "boundary":"local","tier":"verified","license":"apache","paid":false,
             "installed":true,"enabled":true,"reaches":["duckduckgo.com"]}
        ]}"#;
        let plugins = parse_catalog(body);
        assert_eq!(plugins.len(), 1);
        let plugin = &plugins[0];
        assert_eq!(plugin.id, "searxng");
        assert_eq!(plugin.name, "SearXNG");
        assert_eq!(plugin.boundary.as_deref(), Some("local"));
        assert_eq!(
            boundary_badge(plugin.boundary.as_deref()),
            Some("Private by Whelk")
        );
        assert_eq!(plugin.tier, "verified");
        assert!(plugin.installed);
        assert!(!plugin.paid);
        assert_eq!(plugin.reaches, vec!["duckduckgo.com".to_string()]);
    }

    #[test]
    fn parse_mcp_servers_reads_each_row_without_a_bearer_value() {
        let body = r#"{"servers":[{"id":"scriptorium","url":"https://scr/mcp","seats":true,"has_bearer":true,"healthy":true,"problem":null}]}"#;
        let servers = parse_mcp_servers(body);
        assert_eq!(servers.len(), 1);
        assert_eq!(servers[0].id, "scriptorium");
        assert!(servers[0].seats);
        assert!(servers[0].has_bearer);
        assert!(!body.contains("bearer\":\""));
    }

    #[test]
    fn operator_connectors_returns_the_list_for_the_operator() {
        use crate::fake::{FakeHub, OPERATOR_TOKEN};
        let hub = FakeHub::whelk_server(&[], Vec::new());
        let list = operator_connectors(hub.base_url(), Some(OPERATOR_TOKEN)).expect("no error");
        assert!(list.is_some(), "the operator sees the connector list");
    }

    #[test]
    fn operator_connectors_falls_back_to_none_for_a_non_operator() {
        use crate::fake::FakeHub;
        let hub = FakeHub::whelk_server(&[], Vec::new());
        let list = operator_connectors(hub.base_url(), Some("member-token")).expect("no error");
        assert!(
            list.is_none(),
            "a non-operator token falls back to the member catalog"
        );
    }

    #[test]
    fn brought_and_catalog_load_for_the_operator() {
        use crate::fake::{FakeHub, OPERATOR_TOKEN};
        let hub = FakeHub::whelk_server(&[], Vec::new());
        assert!(brought_plugins(hub.base_url(), Some(OPERATOR_TOKEN)).is_ok());
        assert!(plugin_catalog(hub.base_url(), Some(OPERATOR_TOKEN)).is_ok());
    }

    #[test]
    fn a_failed_list_load_surfaces_an_error_not_an_empty_state() {
        // Nothing listens on this port, so each load must return Err, never a
        // silent empty list that reads as "nothing here".
        let dead = "http://127.0.0.1:1";
        assert!(operator_connectors(dead, None).is_err());
        assert!(brought_plugins(dead, None).is_err());
        assert!(plugin_catalog(dead, None).is_err());
    }
}
