use std::path::PathBuf;

use serde_json::{json, Value};

/// How an operator turns a connector on. The admin page and every client read
/// this one description, so the setup steps live on the server and never drift
/// between clients.

#[derive(Clone, Copy)]
enum Flow {
    Settings,
    GithubToken,
    Oauth,
    Browser,
}

impl Flow {
    fn wire(self) -> &'static str {
        match self {
            Flow::Settings => "settings",
            Flow::GithubToken => "github_token",
            Flow::Oauth => "oauth",
            Flow::Browser => "browser",
        }
    }
}

struct Field {
    setting: &'static str,
    label: &'static str,
    secret: bool,
    placeholder: &'static str,
    choices: &'static [&'static str],
}

const fn field(setting: &'static str, label: &'static str, placeholder: &'static str) -> Field {
    Field {
        setting,
        label,
        secret: false,
        placeholder,
        choices: &[],
    }
}

struct Spec {
    id: &'static str,
    flow: Flow,
    checkable: bool,
    fields: &'static [Field],
    guide: &'static [&'static str],
}

fn specs() -> Vec<Spec> {
    const WEB_SEARCH_FIELDS: &[Field] = &[
        Field {
            setting: "WHELK_WEB_SEARCH_PROVIDER",
            label: "Provider",
            secret: false,
            placeholder: "searxng",
            choices: &["searxng", "cloudflare"],
        },
        field("WHELK_SEARXNG_URL", "SearXNG URL", "http://127.0.0.1:8888"),
        field(
            "WHELK_CLOUDFLARE_WEBSEARCH_ACCOUNT",
            "Cloudflare account id",
            "",
        ),
        Field {
            setting: "WHELK_CLOUDFLARE_WEBSEARCH_TOKEN",
            label: "Cloudflare API token",
            secret: true,
            placeholder: "",
            choices: &[],
        },
        field(
            "WHELK_CLOUDFLARE_WEBSEARCH_GATEWAY",
            "Cloudflare AI Gateway id",
            "default",
        ),
        Field {
            setting: "WHELK_CLOUDFLARE_WEBSEARCH_BACKEND",
            label: "Cloudflare search engine",
            secret: false,
            placeholder: "ceramic",
            choices: &["ceramic", "exa", "linkup"],
        },
    ];
    const WEB_SEARCH_GUIDE: &[&str] = &[
        "SearXNG is the local default. Run your own SearXNG and turn on the json format under search.formats in its settings.yml. A public instance answers html or 429, and the connector refuses it.",
        "Cloudflare is a cloud exit. The agent badges it and asks before each search.",
        "For Cloudflare, open the Cloudflare dashboard. Copy your account id.",
        "Create an API token with Workers AI read and AI Gateway read. Paste the token here. The token stays on this server.",
        "Set the provider to cloudflare. The token never reaches a client.",
    ];
    const GITHUB_GUIDE: &[&str] = &[
        "A headless server cannot run an interactive gh login. Connect with a fine-grained token instead.",
        "Open github.com. Go to Settings, then Developer settings, then Fine-grained tokens.",
        "Make a token for the repositories the agent works. Give it the Contents and Pull requests permissions.",
        "Paste the token here. The server runs gh auth login with it. The token stays on this server.",
    ];
    const NOTION_FIELDS: &[Field] = &[
        field("WHELK_OAUTH_NOTION_CLIENT_ID", "Notion OAuth client id", ""),
        Field {
            setting: "WHELK_OAUTH_NOTION_CLIENT_SECRET",
            label: "Notion OAuth client secret",
            secret: true,
            placeholder: "",
            choices: &[],
        },
    ];
    const NOTION_GUIDE: &[&str] = &[
        "Whelk hosts no OAuth app, so you register your own. Open notion.so/my-integrations.",
        "Make a public OAuth integration. Set the redirect URL the client shows you.",
        "Copy the client id and the client secret. Paste them here. The secret stays on this server.",
        "The connector runs in the server and needs no Node. It reaches api.notion.com, and the transcript badges each call.",
        "Share each page and database with the integration in Notion, or the connector cannot read it.",
    ];
    const SLACK_FIELDS: &[Field] = &[
        field("WHELK_OAUTH_SLACK_CLIENT_ID", "Slack OAuth client id", ""),
        Field {
            setting: "WHELK_OAUTH_SLACK_CLIENT_SECRET",
            label: "Slack OAuth client secret",
            secret: true,
            placeholder: "",
            choices: &[],
        },
    ];
    const SLACK_GUIDE: &[&str] = &[
        "Whelk hosts no OAuth app, so you register your own. Open api.slack.com/apps.",
        "Create an app. Add the bot scopes channels:read, groups:read, channels:history, groups:history and chat:write.",
        "Set the redirect URL the client shows you. Copy the client id and the client secret. Paste them here. The secret stays on this server.",
        "The connector runs in the server and needs no Node. It reaches slack.com, and the transcript badges each call.",
        "Add the app to each channel the agent must read or post in, or the connector cannot reach it.",
    ];
    const TEAMS_FIELDS: &[Field] = &[
        field("WHELK_OAUTH_TEAMS_CLIENT_ID", "Microsoft app client id", ""),
        Field {
            setting: "WHELK_OAUTH_TEAMS_CLIENT_SECRET",
            label: "Microsoft app client secret",
            secret: true,
            placeholder: "",
            choices: &[],
        },
    ];
    const TEAMS_GUIDE: &[&str] = &[
        "Whelk hosts no OAuth app, so you register your own. Open the Azure portal, App registrations.",
        "Register an app for a web platform. Set the redirect URL the client shows you.",
        "Add the Microsoft Graph delegated permissions Team.ReadBasic.All, Channel.ReadBasic.All, ChannelMessage.Read.All, ChannelMessage.Send and Chat.ReadWrite.",
        "Copy the application (client) id and a client secret. Paste them here. The secret stays on this server.",
        "The connector runs in the server and needs no Node. It reaches graph.microsoft.com, and the transcript badges each call.",
    ];
    const OUTLOOK_FIELDS: &[Field] = &[
        field(
            "WHELK_OAUTH_OUTLOOK_CLIENT_ID",
            "Microsoft app client id",
            "",
        ),
        Field {
            setting: "WHELK_OAUTH_OUTLOOK_CLIENT_SECRET",
            label: "Microsoft app client secret",
            secret: true,
            placeholder: "",
            choices: &[],
        },
    ];
    const OUTLOOK_GUIDE: &[&str] = &[
        "Whelk hosts no OAuth app, so you register your own. Open the Azure portal, App registrations.",
        "Register an app for a web platform. Set the redirect URL the client shows you.",
        "Add the Microsoft Graph delegated permissions Mail.Read, Mail.Send and Calendars.ReadWrite.",
        "Copy the application (client) id and a client secret. Paste them here. The secret stays on this server.",
        "The connector runs in the server and needs no Node. It reaches graph.microsoft.com, and the transcript badges each call.",
    ];
    const SHAREPOINT_FIELDS: &[Field] = &[
        field(
            "WHELK_OAUTH_SHAREPOINT_CLIENT_ID",
            "Microsoft app client id",
            "",
        ),
        Field {
            setting: "WHELK_OAUTH_SHAREPOINT_CLIENT_SECRET",
            label: "Microsoft app client secret",
            secret: true,
            placeholder: "",
            choices: &[],
        },
    ];
    const SHAREPOINT_GUIDE: &[&str] = &[
        "Whelk hosts no OAuth app, so you register your own. Open the Azure portal, App registrations.",
        "Register an app for a web platform. Set the redirect URL the client shows you.",
        "Add the Microsoft Graph delegated permissions Sites.Read.All and Files.Read.All.",
        "Copy the application (client) id and a client secret. Paste them here. The secret stays on this server.",
        "The connector runs in the server and needs no Node. It reaches graph.microsoft.com, and the transcript badges each call.",
    ];
    const DRIVE_FIELDS: &[Field] = &[
        field(
            "WHELK_OAUTH_GOOGLE_DRIVE_CLIENT_ID",
            "Google OAuth client id",
            "",
        ),
        Field {
            setting: "WHELK_OAUTH_GOOGLE_DRIVE_CLIENT_SECRET",
            label: "Google OAuth client secret",
            secret: true,
            placeholder: "",
            choices: &[],
        },
        Field {
            setting: "WHELK_GOOGLE_PICKER_API_KEY",
            label: "Google Picker API key",
            secret: true,
            placeholder: "",
            choices: &[],
        },
        field("WHELK_GOOGLE_DRIVE_APP_ID", "Google app id", ""),
    ];
    const DRIVE_GUIDE: &[&str] = &[
        "Whelk hosts no OAuth app, so you register your own. Open the Google Cloud console.",
        "Make an OAuth client id for a web app. Set the redirect URL the client shows you.",
        "Turn on the Drive API and the Picker API. Copy the client id, the client secret, the Picker API key and the app id.",
        "Paste them here. The secrets stay on this server. The connector needs Node.",
    ];
    const GOOGLE_WORKSPACE_FIELDS: &[Field] = &[
        field(
            "WHELK_OAUTH_GOOGLE_WORKSPACE_CLIENT_ID",
            "Google OAuth client id",
            "",
        ),
        Field {
            setting: "WHELK_OAUTH_GOOGLE_WORKSPACE_CLIENT_SECRET",
            label: "Google OAuth client secret",
            secret: true,
            placeholder: "",
            choices: &[],
        },
    ];
    const GOOGLE_WORKSPACE_GUIDE: &[&str] = &[
        "Whelk hosts no OAuth app, so you register your own. Open the Google Cloud console.",
        "Make an OAuth client id for a web app. Set the redirect URL the client shows you.",
        "Turn on the Gmail API, the Calendar API and the Docs API. Copy the client id and the client secret.",
        "Paste them here. The secrets stay on this server. The connector runs in the server and needs no Node.",
    ];
    const BROWSER_FIELDS: &[Field] = &[field(
        "WHELK_BROWSER_BIN",
        "Browser path",
        "/usr/bin/chromium",
    )];
    const BROWSER_GUIDE: &[&str] = &[
        "The headless browser connector needs Chromium or Chrome. The server found the path below, or you set it.",
        "The Chrome DevTools driver and the Safari driver need Node, and Safari needs Allow remote automation on, in Safari, Settings, Developer.",
    ];
    vec![
        Spec {
            id: "web_search",
            flow: Flow::Settings,
            checkable: true,
            fields: WEB_SEARCH_FIELDS,
            guide: WEB_SEARCH_GUIDE,
        },
        Spec {
            id: "github",
            flow: Flow::GithubToken,
            checkable: false,
            fields: &[],
            guide: GITHUB_GUIDE,
        },
        Spec {
            id: "notion",
            flow: Flow::Oauth,
            checkable: true,
            fields: NOTION_FIELDS,
            guide: NOTION_GUIDE,
        },
        Spec {
            id: "slack",
            flow: Flow::Oauth,
            checkable: true,
            fields: SLACK_FIELDS,
            guide: SLACK_GUIDE,
        },
        Spec {
            id: "teams",
            flow: Flow::Oauth,
            checkable: true,
            fields: TEAMS_FIELDS,
            guide: TEAMS_GUIDE,
        },
        Spec {
            id: "outlook",
            flow: Flow::Oauth,
            checkable: true,
            fields: OUTLOOK_FIELDS,
            guide: OUTLOOK_GUIDE,
        },
        Spec {
            id: "sharepoint",
            flow: Flow::Oauth,
            checkable: true,
            fields: SHAREPOINT_FIELDS,
            guide: SHAREPOINT_GUIDE,
        },
        Spec {
            id: "google_drive",
            flow: Flow::Oauth,
            checkable: true,
            fields: DRIVE_FIELDS,
            guide: DRIVE_GUIDE,
        },
        Spec {
            id: "google_workspace",
            flow: Flow::Oauth,
            checkable: true,
            fields: GOOGLE_WORKSPACE_FIELDS,
            guide: GOOGLE_WORKSPACE_GUIDE,
        },
        Spec {
            id: "browser",
            flow: Flow::Browser,
            checkable: false,
            fields: BROWSER_FIELDS,
            guide: BROWSER_GUIDE,
        },
    ]
}

/// The full connector-setup list for the operator: each connector's fields,
/// steps, live state and whether a credential check is offered.
pub fn descriptors(
    settings: &Value,
    github_connected: bool,
    oauth: &crate::oauth::provider::OAuthConfig,
    token_store: &crate::oauth::store::TokenStore,
    node_present: bool,
) -> Value {
    let values = settings_map(settings);
    let rows: Vec<Value> = specs()
        .into_iter()
        .filter_map(|spec| {
            row(
                &spec,
                &values,
                github_connected,
                oauth,
                token_store,
                node_present,
            )
        })
        .collect();
    json!({ "connectors": rows, "node_present": node_present })
}

fn row(
    spec: &Spec,
    values: &std::collections::BTreeMap<String, Value>,
    github_connected: bool,
    oauth: &crate::oauth::provider::OAuthConfig,
    token_store: &crate::oauth::store::TokenStore,
    node_present: bool,
) -> Option<Value> {
    let entry = crate::connectors::catalog()
        .iter()
        .find(|entry| entry.id == spec.id)?;
    let fields: Vec<Value> = spec
        .fields
        .iter()
        .map(|field| {
            json!({
                "setting": field.setting,
                "label": field.label,
                "secret": field.secret,
                "placeholder": field.placeholder,
                "choices": field.choices,
                "set": field_is_set(field, values),
                "value": field_value(field, values),
            })
        })
        .collect();
    let (state, reason) = state_of(
        spec,
        values,
        github_connected,
        oauth,
        token_store,
        node_present,
    );
    Some(json!({
        "id": spec.id,
        "display_name": entry.display_name,
        "badged": entry.badged,
        "flow": spec.flow.wire(),
        "checkable": spec.checkable,
        "fields": fields,
        "guide": spec.guide,
        "state": state,
        "reason": reason,
        "needs_node": matches!(spec.flow, Flow::Oauth)
            && crate::connectors::mcp_spec(spec.id).is_some(),
    }))
}

fn field_value(field: &Field, values: &std::collections::BTreeMap<String, Value>) -> String {
    if field.secret {
        return String::new();
    }
    values
        .get(field.setting)
        .and_then(|value| value.get("value"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

fn field_is_set(field: &Field, values: &std::collections::BTreeMap<String, Value>) -> bool {
    if field.secret {
        return values
            .get(field.setting)
            .and_then(|value| value.get("set"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
    }
    values
        .get(field.setting)
        .and_then(|value| value.get("value"))
        .and_then(Value::as_str)
        .map(|value| !value.trim().is_empty())
        .unwrap_or(false)
}

fn state_of(
    spec: &Spec,
    values: &std::collections::BTreeMap<String, Value>,
    github_connected: bool,
    oauth: &crate::oauth::provider::OAuthConfig,
    token_store: &crate::oauth::store::TokenStore,
    node_present: bool,
) -> (&'static str, Option<String>) {
    match spec.flow {
        Flow::GithubToken => {
            if github_connected {
                ("ready", None)
            } else {
                ("needs_setup", None)
            }
        }
        Flow::Oauth => {
            let broken = crate::connectors::mcp_spec(spec.id).and_then(|spec| spec.broken);
            if let Some(reason) = broken {
                return ("broken", Some(reason.to_string()));
            }
            if oauth.provider(spec.id).is_none() {
                return ("needs_setup", None);
            }
            let needs_node = crate::connectors::mcp_spec(spec.id).is_some();
            if needs_node && !node_present {
                return (
                    "needs_setup",
                    Some("Node is not on this server. The connector runs its MCP server with npx, so install Node.".to_string()),
                );
            }
            match token_store.get(spec.id) {
                Ok(Some(_)) => ("ready", None),
                _ => ("needs_auth", None),
            }
        }
        Flow::Browser => {
            let found = values
                .get("WHELK_BROWSER_BIN")
                .and_then(|value| value.get("value"))
                .and_then(Value::as_str)
                .map(|value| !value.trim().is_empty())
                .unwrap_or(false)
                || detect_browser().is_some();
            if found {
                ("ready", None)
            } else {
                ("needs_setup", None)
            }
        }
        Flow::Settings => {
            let provider = values
                .get("WHELK_WEB_SEARCH_PROVIDER")
                .and_then(|value| value.get("value"))
                .and_then(Value::as_str)
                .map(|value| value.trim().to_ascii_lowercase())
                .unwrap_or_default();
            let configured = if provider == "cloudflare" {
                field_set(values, "WHELK_CLOUDFLARE_WEBSEARCH_ACCOUNT", false)
                    && field_set(values, "WHELK_CLOUDFLARE_WEBSEARCH_TOKEN", true)
            } else {
                field_set(values, "WHELK_SEARXNG_URL", false)
            };
            if configured {
                ("ready", None)
            } else {
                ("needs_setup", None)
            }
        }
    }
}

fn field_set(values: &std::collections::BTreeMap<String, Value>, name: &str, secret: bool) -> bool {
    if secret {
        values
            .get(name)
            .and_then(|value| value.get("set"))
            .and_then(Value::as_bool)
            .unwrap_or(false)
    } else {
        values
            .get(name)
            .and_then(|value| value.get("value"))
            .and_then(Value::as_str)
            .map(|value| !value.trim().is_empty())
            .unwrap_or(false)
    }
}

fn settings_map(settings: &Value) -> std::collections::BTreeMap<String, Value> {
    settings
        .as_array()
        .map(|rows| {
            rows.iter()
                .filter_map(|row| {
                    let name = row.get("name")?.as_str()?.to_string();
                    Some((name, row.clone()))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// A browser the server can drive, if one is installed at a known path.
pub fn detect_browser() -> Option<PathBuf> {
    if let Some(bin) = std::env::var_os("WHELK_BROWSER_BIN") {
        let path = PathBuf::from(bin);
        if path.is_file() {
            return Some(path);
        }
    }
    const CANDIDATES: &[&str] = &[
        "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
        "/Applications/Chromium.app/Contents/MacOS/Chromium",
        "/usr/bin/chromium",
        "/usr/bin/chromium-browser",
        "/usr/bin/google-chrome",
        "/usr/bin/google-chrome-stable",
        "/snap/bin/chromium",
    ];
    CANDIDATES
        .iter()
        .map(PathBuf::from)
        .find(|path| path.is_file())
}

/// Whether Node is on this server, which the npx connectors need.
pub fn node_present() -> bool {
    which("node").is_some()
}

fn which(program: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join(program))
        .find(|candidate| candidate.is_file())
}

/// What the server found for the browser connectors: the browser path, Node,
/// and whether safaridriver is present on this machine.
pub fn browser_report() -> Value {
    json!({
        "browser": detect_browser().map(|path| path.display().to_string()),
        "node": node_present(),
        "safaridriver": PathBuf::from("/usr/bin/safaridriver").is_file(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_descriptor_is_built_for_each_setup_connector() {
        let oauth = crate::oauth::provider::OAuthConfig::default();
        let store = crate::oauth::store::TokenStore::new();
        let value = descriptors(&json!([]), false, &oauth, &store, false);
        let ids: Vec<&str> = value["connectors"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row["id"].as_str().unwrap())
            .collect();
        assert!(ids.contains(&"web_search"));
        assert!(ids.contains(&"github"));
        assert!(ids.contains(&"notion"));
        assert!(ids.contains(&"browser"));
    }

    #[test]
    fn web_search_is_ready_once_searxng_has_a_url() {
        let settings = json!([
            { "name": "WHELK_WEB_SEARCH_PROVIDER", "value": "searxng" },
            { "name": "WHELK_SEARXNG_URL", "value": "http://127.0.0.1:8888" },
        ]);
        let oauth = crate::oauth::provider::OAuthConfig::default();
        let store = crate::oauth::store::TokenStore::new();
        let value = descriptors(&settings, false, &oauth, &store, false);
        let web = value["connectors"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == "web_search")
            .unwrap();
        assert_eq!(web["state"], "ready");
    }

    #[test]
    fn cloudflare_needs_the_account_and_the_token() {
        let settings = json!([
            { "name": "WHELK_WEB_SEARCH_PROVIDER", "value": "cloudflare" },
            { "name": "WHELK_CLOUDFLARE_WEBSEARCH_ACCOUNT", "value": "acct" },
            { "name": "WHELK_CLOUDFLARE_WEBSEARCH_TOKEN", "set": false },
        ]);
        let oauth = crate::oauth::provider::OAuthConfig::default();
        let store = crate::oauth::store::TokenStore::new();
        let value = descriptors(&settings, false, &oauth, &store, false);
        let web = value["connectors"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == "web_search")
            .unwrap();
        assert_eq!(web["state"], "needs_setup");
    }

    #[test]
    fn the_provider_setting_selects_which_web_search_fields_make_it_ready() {
        let oauth = crate::oauth::provider::OAuthConfig::default();
        let store = crate::oauth::store::TokenStore::new();
        let web_state = |settings: &Value| -> String {
            descriptors(settings, false, &oauth, &store, false)["connectors"]
                .as_array()
                .unwrap()
                .iter()
                .find(|row| row["id"] == "web_search")
                .unwrap()["state"]
                .as_str()
                .unwrap()
                .to_string()
        };

        let cloudflare_ready = json!([
            { "name": "WHELK_WEB_SEARCH_PROVIDER", "value": "cloudflare" },
            { "name": "WHELK_CLOUDFLARE_WEBSEARCH_ACCOUNT", "value": "acct" },
            { "name": "WHELK_CLOUDFLARE_WEBSEARCH_TOKEN", "set": true },
        ]);
        assert_eq!(web_state(&cloudflare_ready), "ready");

        let cloudflare_but_only_searxng = json!([
            { "name": "WHELK_WEB_SEARCH_PROVIDER", "value": "cloudflare" },
            { "name": "WHELK_SEARXNG_URL", "value": "http://127.0.0.1:8888" },
        ]);
        assert_eq!(web_state(&cloudflare_but_only_searxng), "needs_setup");

        let searxng_but_only_cloudflare = json!([
            { "name": "WHELK_WEB_SEARCH_PROVIDER", "value": "searxng" },
            { "name": "WHELK_CLOUDFLARE_WEBSEARCH_ACCOUNT", "value": "acct" },
            { "name": "WHELK_CLOUDFLARE_WEBSEARCH_TOKEN", "set": true },
        ]);
        assert_eq!(web_state(&searxng_but_only_cloudflare), "needs_setup");
    }
}
