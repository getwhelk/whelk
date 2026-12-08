use std::collections::BTreeMap;
use std::path::PathBuf;

pub struct Setting {
    pub name: &'static str,
    pub secret: bool,
    pub about: &'static str,
}

pub const EDITABLE: &[Setting] = &[
    Setting {
        name: "WHELK_SERVER_HOST",
        secret: false,
        about: "The address to listen on. Loopback cannot be reached from another device.",
    },
    Setting {
        name: "WHELK_SERVER_PORT",
        secret: false,
        about: "The port to listen on. 41235 when unset.",
    },
    Setting {
        name: "WHELK_SERVER_TOKEN",
        secret: true,
        about: "The bearer token every client sends. Generate one with openssl rand -hex 32.",
    },
    Setting {
        name: "WHELK_SERVER_LOG",
        secret: false,
        about: "How much this server says: error, warn, info or debug.",
    },
    Setting {
        name: "WHELK_SERVER_MAX_TURNS",
        secret: false,
        about: "How many sessions may stream from a model at once.",
    },
    Setting {
        name: "WHELK_SERVER_MODEL_CONNECT_TIMEOUT_SECS",
        secret: false,
        about: "How long a session waits to connect to its model server, in seconds, from 1 to 120. 10 when unset.",
    },
    Setting {
        name: "WHELK_SERVER_MODEL_RESPONSE_TIMEOUT_SECS",
        secret: false,
        about: "How long a session waits for the model to start its answer, in seconds, from 10 to 7200. A long prompt on a local model needs more. 600 when unset.",
    },
    Setting {
        name: "WHELK_SERVER_MODEL_IDLE_TIMEOUT_SECS",
        secret: false,
        about: "How long an answer may stop with no data before the session ends it, in seconds, from 10 to 7200. 600 when unset.",
    },
    Setting {
        name: "WHELK_SERVER_TOOL_ROUND_THINKING",
        secret: false,
        about: "Set on to ask the model to keep its thinking in each round that follows a tool result. The first round of a turn keeps its thinking either way. Off when unset, so a tool round skips thinking and runs faster.",
    },
    Setting {
        name: "WHELK_SERVER_REDACT_PERSONAL",
        secret: false,
        about: "The personal data to remove from each tool result before the model reads it: email, phone, card or iban, with commas between them. Credentials are always removed. None when unset.",
    },
    Setting {
        name: "WHELK_SERVER_REDACT_PATTERNS",
        secret: false,
        about: "More text to remove from each tool result before the model reads it, as name=pattern entries with a space between them. A pattern is a regular expression and cannot hold a space: write \\s.",
    },
    Setting {
        name: "WHELK_SERVER_SESSIONS_DIR",
        secret: false,
        about: "Where hosted sessions keep their logs. ~/.whelk/sessions when unset.",
    },
    Setting {
        name: "WHELK_SERVER_PERSIST_PERSONAL_SESSIONS",
        secret: false,
        about: "Set true to keep the transcript of each personal session on this server's disk until the session ends, so a restart does not lose its context. Off when unset: the server writes nothing of a personal session to disk.",
    },
    Setting {
        name: "WHELK_SERVER_SESSION_RETENTION",
        secret: false,
        about: "Set pulled or forever. pulled keeps a log until its owner reads all of it, then caps the logs by age and size. forever keeps every log.",
    },
    Setting {
        name: "WHELK_SERVER_SESSION_KEEP_DAYS",
        secret: false,
        about: "How many days a pulled log is kept. 30 when unset.",
    },
    Setting {
        name: "WHELK_SERVER_SESSION_KEEP_MB",
        secret: false,
        about: "How much disk the pulled logs may hold before the oldest go. 512 when unset.",
    },
    Setting {
        name: "WHELK_SERVER_ACCESS_LABELS",
        secret: false,
        about: "The access labels, lowest first, as open,team,finance. Everything is open when unset.",
    },
    Setting {
        name: "WHELK_SERVER_ACCESS_SOURCES",
        secret: false,
        about: "A label for each connector, as github:team,notion:finance. workspace labels the workspace. A source with no label takes the highest.",
    },
    Setting {
        name: "WHELK_SERVER_ACCESS_SEATS",
        secret: false,
        about: "The clearance of each roster seat, as sub:label. A seat holds its label and every lower one. A seat with none holds only the lowest.",
    },
    Setting {
        name: "WHELK_SERVER_BRAIN_URL",
        secret: false,
        about: "The MCP address of an org brain the operator runs. Unset uses the brain product on this server, and with neither the brain is off.",
    },
    Setting {
        name: "WHELK_SERVER_BRAIN_TOKEN",
        secret: true,
        about: "The bearer token for WHELK_SERVER_BRAIN_URL.",
    },
    Setting {
        name: "WHELK_SERVER_BRAIN_SOURCES",
        secret: false,
        about: "What the org brain reads, as github:owner/name, files:/absolute/path, google:gmail or google:calendar, with commas between them. A connector source takes an optional @<seconds> interval, for example google:gmail@900. WHELK_SERVER_ACCESS_SOURCES labels each source.",
    },
    Setting {
        name: "WHELK_SERVER_BRAIN_INGEST_SECS",
        secret: false,
        about: "The seconds between two ingest passes, 60 or more. 3600 when unset.",
    },
    Setting {
        name: "WHELK_SERVER_BRAIN_RECALL_THRESHOLD",
        secret: false,
        about: "The lowest confidence a recalled fact must clear. Recall abstains when no fact clears it. 0.0 when unset, which keeps every fact.",
    },
    Setting {
        name: "WHELK_SERVER_STYLE_PROFILE",
        secret: false,
        about: "Build a writing-style profile from your sent mail and give it to an agent when it drafts a message. Needs a connected Google Workspace. The operator rebuilds the profile from the connector page. 1, true, yes or on turns it on. Off when unset.",
    },
    Setting {
        name: "WHELK_SERVER_STYLE_PROFILE_SAMPLE",
        secret: false,
        about: "How many recent sent messages the writing-style profile reads, 1 to 50. 40 when unset.",
    },
    Setting {
        name: "WHELK_SERVER_STACK_DIR",
        secret: false,
        about: "The directory of agent stack files: models, harnesses, skills, connectors, rules and the rung table. A stack file wins over this file. ~/.config/whelk/stack when unset.",
    },
    Setting {
        name: "WHELK_UPSTREAMS",
        secret: false,
        about: "The serving stacks this server routes inference to, in resolution order.",
    },
    Setting {
        name: "WHELK_MODEL_HOST_MODEL",
        secret: false,
        about: "The model this server pulls and checks. The llama-server that this server carries serves a GGUF model as one more upstream, and an engine that you set wins. Set owner/name, or certified for the model the coding eval certified for the memory of this machine. Empty turns the model host off.",
    },
    Setting {
        name: "WHELK_MODEL_HOST_COMMAND",
        secret: false,
        about: "Your own engine, which this server starts and supervises in place of the llama-server that it carries, when no engine below serves the model.",
    },
    Setting {
        name: "WHELK_SERVER_ENGINE_MLX",
        secret: false,
        about: "The path of mlx_lm.server, which serves an MLX model. You install it.",
    },
    Setting {
        name: "WHELK_SERVER_ENGINE_DS4",
        secret: false,
        about: "The path of ds4-server, which serves the GGUF files made for it. You install it.",
    },
    Setting {
        name: "WHELK_GATEWAY_ENABLED",
        secret: false,
        about: "Turns on the gateway. The gateway lets an agent on another machine use the tools of this server.",
    },
    Setting {
        name: "WHELK_GATEWAY_WORK",
        secret: false,
        about: "Lets an agent on another machine start a Work session on this server through the gateway. The session runs in the gateway workspace. Every approval goes to your own devices, never to the caller. A cloud chat app that calls it sends its prompts to its provider. Off unless you set it.",
    },
    Setting {
        name: "WHELK_GATEWAY_CONNECTORS",
        secret: false,
        about: "The connectors the gateway offers. Empty offers every enabled one.",
    },
    Setting {
        name: "WHELK_GATEWAY_TOOLS",
        secret: false,
        about: "An allowlist of tool names on the gateway. Empty allows every one.",
    },
    Setting {
        name: "WHELK_GATEWAY_WORKSPACE",
        secret: false,
        about: "The directory a gateway tool may read and write.",
    },
    Setting {
        name: "WHELK_MCP_SERVERS",
        secret: true,
        about: "MCP servers you bring at an address, as id=endpoint pairs.",
    },
    Setting {
        name: "WHELK_SERVER_MCP_SERVERS",
        secret: false,
        about: "MCP servers a person may add to a Work session by name, as name=URL|BEARER_VARIABLE entries. Add |seats to share one with seat holders.",
    },
    Setting {
        name: "WHELK_SERVER_MCP_HEAD_TIMEOUT_SECS",
        secret: false,
        about: "How long a session's MCP server may take to answer, in seconds. 60 when unset.",
    },
    Setting {
        name: "WHELK_MCP_STDIO_SERVERS",
        secret: true,
        about: "MCP servers you bring that run as a program here, as id=command pairs.",
    },
    Setting {
        name: "WHELK_MCP_STDIO_NETWORK",
        secret: false,
        about:
            "Which brought stdio servers may reach the network, by id. Everything else is denied.",
    },
    Setting {
        name: "WHELK_ACP_DSH_COMMAND",
        secret: false,
        about:
            "The dsh harness to run as a Work backend: a command and its arguments, split on whitespace, so no single argument may contain a space.",
    },
    Setting {
        name: "WHELK_ACP_DSH_NETWORK",
        secret: false,
        about:
            "Whether the dsh harness may reach the network. Denied unless set; on or off, never a host list.",
    },
    Setting {
        name: "WHELK_ACP_DSH_ENV",
        secret: true,
        about:
            "Environment the sandboxed dsh harness inherits, as NAME=VALUE pairs separated by commas, so no name or value may contain a comma. The sandbox clears everything else.",
    },
    Setting {
        name: "WHELK_SERVER_DEV_TRACES",
        secret: false,
        about: "Whether the developer trace and metrics routes serve. GET /session/<id>/trace gives one session's turns, tool calls, route decision, token usage and errors; GET /metrics aggregates these across the seat's sessions. Off unless set. They read only the session log on this server, so nothing leaves the machine.",
    },
    Setting {
        name: "WHELK_SERVER_WORK_EGRESS",
        secret: false,
        about: "The hosts a Work session's build may reach, added to each session's own egress_allowlist. Name hosts, or the aliases cargo, npm and pip for the package registries, with a space or a comma between them. The per-session proxy still admits only these hosts. Egress stays denied when unset.",
    },
    Setting {
        name: "WHELK_SERVER_WORK_PREPARE",
        secret: false,
        about: "Set it on to keep a prepared base per repository. The server clones the repository once, installs its dependencies, and each new Work session copies the base, so the session starts with the dependencies in place. It stays off, and each session clones fresh, when unset.",
    },
    Setting {
        name: "WHELK_SERVER_WORK_SETUP",
        secret: false,
        about: "The command that installs a repository's dependencies into the prepared base, for a repository with no .whelk/setup script. The server runs it once per base and again when a lockfile changes. The command runs on the server with the network, at the same trust as the clone, not inside the session sandbox.",
    },
    Setting {
        name: "WHELK_SERVER_WORK_BASE_ROOT",
        secret: false,
        about: "The folder that holds the prepared bases. It defaults to a .bases folder inside WHELK_SERVER_WORK_ROOT. Put it on the same filesystem as the work root, so a session copies the base by copy-on-write.",
    },
    Setting {
        name: "WHELK_SEARXNG_URL",
        secret: false,
        about: "A SearXNG instance, which is what turns web search on.",
    },
    Setting {
        name: "WHELK_WEB_SEARCH_PROVIDER",
        secret: false,
        about: "Which provider answers web search: searxng (the local default) or cloudflare (a cloud exit). searxng when unset.",
    },
    Setting {
        name: "WHELK_CLOUDFLARE_WEBSEARCH_ACCOUNT",
        secret: false,
        about: "Your Cloudflare account id, for the Cloudflare web-search provider.",
    },
    Setting {
        name: "WHELK_CLOUDFLARE_WEBSEARCH_TOKEN",
        secret: true,
        about: "A Cloudflare API token with Workers AI read and AI Gateway read, for the Cloudflare web-search provider. It stays on this server.",
    },
    Setting {
        name: "WHELK_CLOUDFLARE_WEBSEARCH_GATEWAY",
        secret: false,
        about: "The Cloudflare AI Gateway id that web search routes through. default when unset.",
    },
    Setting {
        name: "WHELK_CLOUDFLARE_WEBSEARCH_BACKEND",
        secret: false,
        about: "The search engine behind Cloudflare: ceramic, exa or linkup. ceramic when unset.",
    },
    Setting {
        name: "WHELK_BROWSER_BIN",
        secret: false,
        about: "The Chromium or Chrome the headless browser connector drives. The server finds a common path when unset.",
    },
    Setting {
        name: "WHELK_OAUTH_NOTION_CLIENT_ID",
        secret: false,
        about: "The client id of your own Notion OAuth integration, for the Notion connector.",
    },
    Setting {
        name: "WHELK_OAUTH_NOTION_CLIENT_SECRET",
        secret: true,
        about: "The client secret of your own Notion OAuth integration. It stays on this server.",
    },
    Setting {
        name: "WHELK_OAUTH_GOOGLE_DRIVE_CLIENT_ID",
        secret: false,
        about: "The client id of your own Google OAuth client, for the Google Drive connector.",
    },
    Setting {
        name: "WHELK_OAUTH_GOOGLE_DRIVE_CLIENT_SECRET",
        secret: true,
        about: "The client secret of your own Google OAuth client. It stays on this server.",
    },
    Setting {
        name: "WHELK_GOOGLE_PICKER_API_KEY",
        secret: true,
        about: "The Google Picker API key the Google Drive connector needs. It stays on this server.",
    },
    Setting {
        name: "WHELK_GOOGLE_DRIVE_APP_ID",
        secret: false,
        about: "The Google app id the Google Drive connector needs, usually your project number.",
    },
    Setting {
        name: "WHELK_EMBED_URL",
        secret: false,
        about: "An embeddings endpoint, which document search needs.",
    },
    Setting {
        name: "WHELK_EMBED_MODEL",
        secret: false,
        about: "The embedding model to ask that endpoint for.",
    },
    Setting {
        name: "WHELK_MEMORY_PATH",
        secret: false,
        about: "Where the memory connector keeps its store.",
    },
    Setting {
        name: "WHELK_NOTEBOOKS_PATH",
        secret: false,
        about: "The directory the notebooks connector reads.",
    },
    Setting {
        name: "WHELK_FEEDS",
        secret: false,
        about: "The feeds the news connector reads, and it reaches no others.",
    },
    Setting {
        name: "WHELK_RULES_PATH",
        secret: false,
        about: "A JSON file of your own agent behavior rules.",
    },
    Setting {
        name: "WHELK_HOOKS_PATH",
        secret: false,
        about: "A JSON file describing your own checks around a tool call.",
    },
    Setting {
        name: "WHELK_ACCOUNT_URL",
        secret: false,
        about: "The account server that this server pulls a renewed license from.",
    },
    Setting {
        name: "WHELK_PUSH_RELAY_URL",
        secret: false,
        about: "The wake relay to ask for a push when a turn stops on a question.",
    },
    Setting {
        name: "WHELK_PUSH_RELAY_TOKEN",
        secret: true,
        about: "The token that relay requires.",
    },
    Setting {
        name: "WHELK_SERVER_CONTAINER_RUNTIME",
        secret: false,
        about: "The container runtime that runs products: podman on Linux, Apple container on macOS. Set the path when the service PATH does not reach it.",
    },
    Setting {
        name: "WHELK_PRODUCTS_ROOT",
        secret: false,
        about: "Where product manifests and service logs are kept. ~/.whelk/products when unset.",
    },
    Setting {
        name: "WHELK_SERVER_ACME_CHALLENGE",
        secret: false,
        about: "How Let's Encrypt checks a product's name: http-01 when port 80 of this server is public, dns-01 through the Cloudflare API otherwise. Unset turns HTTPS ingress off.",
    },
    Setting {
        name: "WHELK_SERVER_ACME_EMAIL",
        secret: false,
        about: "The address Let's Encrypt writes to about a certificate that will expire.",
    },
    Setting {
        name: "WHELK_SERVER_ACME_DIRECTORY",
        secret: false,
        about: "production, staging, or the https:// address of another ACME directory. production when unset.",
    },
    Setting {
        name: "WHELK_SERVER_CLOUDFLARE_TOKEN",
        secret: true,
        about: "A Cloudflare API token that may edit DNS in the zone of each name, for dns-01.",
    },
    Setting {
        name: "WHELK_SERVER_INGRESS_PORT",
        secret: false,
        about: "The port HTTPS ingress listens on. 8443 when unset.",
    },
    Setting {
        name: "WHELK_SERVER_INGRESS_HTTP_PORT",
        secret: false,
        about: "The port that answers HTTP-01 challenges. Port 80 of each name must reach it. 80 when unset.",
    },
    Setting {
        name: "WHELK_SERVER_MAIL_HOST",
        secret: false,
        about: "The SMTP server that the mail relay sends product mail through. Unset turns the mail relay off.",
    },
    Setting {
        name: "WHELK_SERVER_MAIL_PORT",
        secret: false,
        about: "The port of that SMTP server. 587 when unset, or 465 with tls.",
    },
    Setting {
        name: "WHELK_SERVER_MAIL_SECURITY",
        secret: false,
        about: "starttls (the default), tls, or none for an SMTP server on this host only.",
    },
    Setting {
        name: "WHELK_SERVER_MAIL_USER",
        secret: false,
        about: "The user name for that SMTP server.",
    },
    Setting {
        name: "WHELK_SERVER_MAIL_PASSWORD",
        secret: true,
        about: "The password for that SMTP server.",
    },
    Setting {
        name: "WHELK_SERVER_MAIL_RELAY_PORT",
        secret: false,
        about: "The port that the mail relay listens on for products. 2525 when unset.",
    },
    Setting {
        name: "WHELK_PUSH_RELAY_URL",
        secret: false,
        about: "The wake relay that sends a content-free push when a session needs the person or a background job finishes. The relay holds the push key, sends an empty push and stores nothing. Set the token too, or wake pushes stay off.",
    },
    Setting {
        name: "WHELK_PUSH_RELAY_TOKEN",
        secret: true,
        about: "The bearer token for WHELK_PUSH_RELAY_URL. The relay refuses an unauthenticated wake, so set this to turn wake pushes on.",
    },
    Setting {
        name: "WHELK_MODEL_DISK_BUDGET_GB",
        secret: false,
        about: "The most disk the model store may use, in gigabytes. A pull that would go over it is refused. Unset means no budget. Restart the server to apply a change.",
    },
];

pub fn describes(name: &str) -> Option<&'static Setting> {
    EDITABLE.iter().find(|it| it.name == name)
}

const SECRETS_THE_PAGE_DOES_NOT_EDIT: &[&str] = &[
    "WHELK_DAEMON_TOKEN",
    "WHELK_GOOGLE_PICKER_API_KEY",
    "WHELK_GOOGLE_PICKER_APP_ID",
    "WHELK_MCP_MANIFESTS",
    "WHELK_SERVER_MCP_SERVERS",
];

const SECRET_PREFIXES: &[&str] = &["WHELK_UPSTREAM_", "WHELK_OAUTH_"];

pub fn withheld_from_children(name: &str) -> bool {
    EDITABLE.iter().any(|it| it.secret && it.name == name)
        || SECRETS_THE_PAGE_DOES_NOT_EDIT.contains(&name)
        || SECRET_PREFIXES
            .iter()
            .any(|prefix| name.starts_with(prefix))
}

/// The two per-upstream settings the page may change. `WHELK_UPSTREAMS` names
/// the upstreams; each one's address and exposure live under its own name, so
/// they cannot be a fixed list. The key is refused, as it is for every secret.
pub fn upstream_setting(name: &str) -> Option<&'static str> {
    let rest = name.strip_prefix("WHELK_UPSTREAM_")?;
    if rest.len() > "_URL".len() && rest.ends_with("_URL") {
        Some("The OpenAI-compatible base this upstream answers on, /v1 included.")
    } else if rest.len() > "_EXPOSURE".len() && rest.ends_with("_EXPOSURE") {
        Some("Where this upstream lives: local, or cloud so its answers are badged.")
    } else {
        None
    }
}

/// The environment key an upstream's settings hang off, the way upstream.rs
/// derives it.
pub fn upstream_key(name: &str) -> String {
    name.trim().to_ascii_uppercase().replace('-', "_")
}

#[derive(Debug)]
pub enum SettingsError {
    Unknown(String),
    Value(String),
    Io(String),
    NoFile,
}

impl std::fmt::Display for SettingsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SettingsError::Unknown(name) => write!(
                f,
                "{name} is not a setting this page can change. Add it to server.env by hand."
            ),
            SettingsError::Value(why) => write!(f, "{why}"),
            SettingsError::Io(why) => write!(f, "the configuration file could not be written: {why}"),
            SettingsError::NoFile => write!(
                f,
                "this server has no configuration file to write. Set WHELK_SERVER_ENV_FILE, or install it with the packaging script, which creates ~/.config/whelk/server.env."
            ),
        }
    }
}

pub fn env_file() -> Option<PathBuf> {
    if let Ok(explicit) = std::env::var("WHELK_SERVER_ENV_FILE") {
        let trimmed = explicit.trim();
        if !trimmed.is_empty() {
            return Some(PathBuf::from(trimmed));
        }
    }
    std::env::var("HOME")
        .ok()
        .map(|home| PathBuf::from(home).join(".config/whelk/server.env"))
        .filter(|path| path.exists())
}

pub fn quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

pub fn unquote(value: &str) -> String {
    let value = value.trim();
    if value.len() >= 2 && value.starts_with('\'') && value.ends_with('\'') {
        return value[1..value.len() - 1].replace("'\\''", "'");
    }
    value.to_string()
}

pub fn read(text: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some((name, value)) = line.split_once('=') {
            out.insert(name.trim().to_string(), unquote(value));
        }
    }
    out
}

pub fn check(name: &str, value: &str) -> Result<(), SettingsError> {
    if describes(name).is_none() && upstream_setting(name).is_none() {
        return Err(SettingsError::Unknown(name.to_string()));
    }
    if let Some((file, key, dir)) = crate::stack::owner_of(name) {
        return Err(SettingsError::Value(format!(
            "{name} comes from {key} in the stack file {}, and a stack file wins over server.env. Change {key} in that file.",
            dir.join(file).display()
        )));
    }
    if value.contains('\n') || value.contains('\r') {
        return Err(SettingsError::Value(format!(
            "{name} cannot hold a line break: the configuration file is one setting per line."
        )));
    }
    if name == crate::session_log::PERSIST_PERSONAL_SETTING {
        return crate::session_log::persist_personal(Some(value))
            .map(|_| ())
            .map_err(SettingsError::Value);
    }
    if let Some(suffix) = name.strip_prefix("WHELK_SERVER_").filter(|s| {
        [
            crate::redact::PERSONAL_SETTING,
            crate::redact::PATTERNS_SETTING,
        ]
        .contains(s)
    }) {
        return crate::redact::Redactor::read(|asked| (asked == suffix).then(|| value.to_string()))
            .map(|_| ())
            .map_err(SettingsError::Value);
    }
    if let Some(bound) = crate::model_timeouts::bound_named(name) {
        return bound
            .seconds(Some(value))
            .map(|_| ())
            .map_err(SettingsError::Value);
    }
    match name {
        "WHELK_SERVER_PORT" => value
            .trim()
            .is_empty()
            .then_some(())
            .or_else(|| value.trim().parse::<u16>().ok().map(|_| ()))
            .ok_or_else(|| {
                SettingsError::Value("WHELK_SERVER_PORT has to be a port number.".to_string())
            }),
        "WHELK_SERVER_MAX_TURNS" => value
            .trim()
            .is_empty()
            .then_some(())
            .or_else(|| {
                value
                    .trim()
                    .parse::<usize>()
                    .ok()
                    .filter(|n| *n >= 1)
                    .map(|_| ())
            })
            .ok_or_else(|| {
                SettingsError::Value(
                    "WHELK_SERVER_MAX_TURNS has to be a whole number of 1 or more.".to_string(),
                )
            }),
        "WHELK_SERVER_STYLE_PROFILE_SAMPLE" => value
            .trim()
            .is_empty()
            .then_some(())
            .or_else(|| {
                value
                    .trim()
                    .parse::<u64>()
                    .ok()
                    .filter(|n| (1..=50).contains(n))
                    .map(|_| ())
            })
            .ok_or_else(|| {
                SettingsError::Value(
                    "WHELK_SERVER_STYLE_PROFILE_SAMPLE has to be a whole number from 1 to 50."
                        .to_string(),
                )
            }),
        "WHELK_SERVER_LOG" => matches!(
            value.trim().to_ascii_lowercase().as_str(),
            "" | "error" | "warn" | "info" | "debug"
        )
        .then_some(())
        .ok_or_else(|| {
            SettingsError::Value("WHELK_SERVER_LOG is error, warn, info or debug.".to_string())
        }),
        name if name.ends_with("_EXPOSURE") && upstream_setting(name).is_some() => matches!(
            value.trim().to_ascii_lowercase().as_str(),
            "" | "local" | "cloud"
        )
        .then_some(())
        .ok_or_else(|| SettingsError::Value(format!("{name} is local or cloud."))),
        name if name.ends_with("_URL") && upstream_setting(name).is_some() => {
            let v = value.trim();
            (v.is_empty() || v.starts_with("http://") || v.starts_with("https://"))
                .then_some(())
                .ok_or_else(|| {
                    SettingsError::Value(format!(
                        "{name} is a URL starting with http:// or https://."
                    ))
                })
        }
        _ => Ok(()),
    }
}

fn assignment_on(line: &str) -> Option<(&str, bool)> {
    let trimmed = line.trim_start();
    let commented = trimmed.starts_with('#');
    let bare = trimmed.trim_start_matches('#').trim_start();
    let (name, _) = bare.split_once('=')?;
    let name = name.trim();
    if name.is_empty() || name.contains(char::is_whitespace) {
        return None;
    }
    Some((name, commented))
}

pub fn apply(text: &str, changes: &BTreeMap<String, String>) -> String {
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let mut written: BTreeMap<&str, bool> = changes.keys().map(|k| (k.as_str(), false)).collect();

    for key in changes.keys() {
        let live = lines
            .iter()
            .enumerate()
            .rfind(|(_, line)| assignment_on(line) == Some((key.as_str(), false)))
            .map(|(index, _)| index);
        let commented = lines
            .iter()
            .position(|line| assignment_on(line) == Some((key.as_str(), true)));
        let Some(index) = live.or(commented) else {
            continue;
        };
        lines[index] = format!("{key}={}", quote(&changes[key]));
        written.insert(key.as_str(), true);
    }

    let missing: Vec<&str> = written
        .iter()
        .filter(|(_, done)| !**done)
        .map(|(name, _)| *name)
        .collect();
    if !missing.is_empty() {
        if lines.last().map(|it| it.trim().is_empty()) == Some(false) {
            lines.push(String::new());
        }
        for name in missing {
            lines.push(format!("{name}={}", quote(&changes[name])));
        }
    }

    let mut out = lines.join("\n");
    if !out.ends_with('\n') {
        out.push('\n');
    }
    out
}

pub fn write(changes: &BTreeMap<String, String>) -> Result<PathBuf, SettingsError> {
    write_allowing(changes, |_| false)
}

/// Write settings, where `allow` names a value that is not on the editable
/// list but is validated by its caller, such as the bearer variable that an
/// MCP server entry references. An allowed value still may not hold a line
/// break, because the file is one setting per line.
pub fn write_allowing(
    changes: &BTreeMap<String, String>,
    allow: impl Fn(&str) -> bool,
) -> Result<PathBuf, SettingsError> {
    for (name, value) in changes {
        if allow(name) {
            if value.contains('\n') || value.contains('\r') {
                return Err(SettingsError::Value(format!(
                    "{name} cannot hold a line break: the configuration file is one setting per line."
                )));
            }
        } else {
            check(name, value)?;
        }
    }
    let path = env_file().ok_or(SettingsError::NoFile)?;
    let existing = std::fs::read_to_string(&path).unwrap_or_default();
    let updated = apply(&existing, changes);
    let staged = path.with_extension("whelk-staged");
    write_private(&staged, &updated).map_err(|e| SettingsError::Io(e.to_string()))?;
    std::fs::rename(&staged, &path).map_err(|e| {
        let _ = std::fs::remove_file(&staged);
        SettingsError::Io(e.to_string())
    })?;
    Ok(path)
}

#[cfg(unix)]
fn write_private(path: &std::path::Path, text: &str) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()
}

#[cfg(not(unix))]
fn write_private(path: &std::path::Path, text: &str) -> std::io::Result<()> {
    std::fs::write(path, text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn changes(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn a_setting_this_page_does_not_own_is_refused_by_name() {
        let why = check("WHELK_UPSTREAM_ANTHROPIC_KEY", "sk-x").expect_err("refused");
        assert!(matches!(why, SettingsError::Unknown(_)));
        assert!(why.to_string().contains("WHELK_UPSTREAM_ANTHROPIC_KEY"));
    }

    #[test]
    fn every_editable_setting_is_named_in_the_packaged_example() {
        let example = include_str!("../packaging/server.env.example");
        for setting in EDITABLE {
            assert!(
                example.contains(setting.name),
                "{} is editable here and undocumented in server.env.example, which is a second source of truth",
                setting.name
            );
        }
    }

    #[test]
    fn a_value_carrying_a_line_break_is_refused() {
        assert!(check("WHELK_FEEDS", "a\nWHELK_SERVER_TOKEN=stolen").is_err());
        assert!(check("WHELK_FEEDS", "a\rb").is_err());
    }

    #[test]
    fn write_allowing_writes_an_allowed_bearer_and_refuses_an_injection_or_unknown_name() {
        let file =
            std::env::temp_dir().join(format!("whelk-write-allowing-{}.env", std::process::id()));
        std::fs::write(&file, "").unwrap();
        std::env::set_var("WHELK_SERVER_ENV_FILE", &file);

        let allow = |name: &str| name == "MCP_BEARER_SCR";

        let path = write_allowing(&changes(&[("MCP_BEARER_SCR", "scr_secret")]), allow)
            .expect("an allowed bearer variable is written");
        let written = std::fs::read_to_string(&path).unwrap();
        assert!(written.contains("MCP_BEARER_SCR="), "{written}");
        assert!(written.contains("scr_secret"), "{written}");

        let injected = write_allowing(
            &changes(&[("MCP_BEARER_SCR", "scr_secret\nWHELK_SERVER_TOKEN=stolen")]),
            allow,
        )
        .expect_err("a value with a line break is refused");
        assert!(matches!(injected, SettingsError::Value(_)));

        let unknown = write_allowing(&changes(&[("MCP_BEARER_SCR", "scr_secret")]), |_| false)
            .expect_err("a name that is neither editable nor allowed is refused");
        assert!(matches!(unknown, SettingsError::Unknown(_)));

        std::env::remove_var("WHELK_SERVER_ENV_FILE");
        let _ = std::fs::remove_file(&file);
    }

    #[test]
    fn the_settings_with_a_shape_are_checked_for_it() {
        assert!(check("WHELK_SERVER_PORT", "41235").is_ok());
        assert!(check("WHELK_SERVER_PORT", "").is_ok());
        assert!(check("WHELK_SERVER_PORT", "not-a-port").is_err());
        assert!(check("WHELK_SERVER_MAX_TURNS", "0").is_err());
        assert!(check("WHELK_SERVER_MAX_TURNS", "4").is_ok());
        assert!(check("WHELK_SERVER_STYLE_PROFILE_SAMPLE", "").is_ok());
        assert!(check("WHELK_SERVER_STYLE_PROFILE_SAMPLE", "40").is_ok());
        assert!(check("WHELK_SERVER_STYLE_PROFILE_SAMPLE", "0").is_err());
        assert!(check("WHELK_SERVER_STYLE_PROFILE_SAMPLE", "51").is_err());
        assert!(check("WHELK_SERVER_STYLE_PROFILE_SAMPLE", "lots").is_err());
        assert!(check("WHELK_SERVER_LOG", "debug").is_ok());
        assert!(check("WHELK_SERVER_LOG", "chatty").is_err());
        assert!(check("WHELK_SERVER_MODEL_RESPONSE_TIMEOUT_SECS", "1800").is_ok());
        assert!(check("WHELK_SERVER_MODEL_RESPONSE_TIMEOUT_SECS", "").is_ok());
        assert!(check("WHELK_SERVER_MODEL_RESPONSE_TIMEOUT_SECS", "5").is_err());
        assert!(check("WHELK_SERVER_MODEL_CONNECT_TIMEOUT_SECS", "121").is_err());
        assert!(check("WHELK_SERVER_MODEL_IDLE_TIMEOUT_SECS", "soon").is_err());
        assert!(check("WHELK_SERVER_PERSIST_PERSONAL_SESSIONS", "true").is_ok());
        assert!(check("WHELK_SERVER_PERSIST_PERSONAL_SESSIONS", "").is_ok());
        assert!(check("WHELK_SERVER_PERSIST_PERSONAL_SESSIONS", "yes").is_err());
        assert!(check("WHELK_SERVER_REDACT_PERSONAL", "email,card").is_ok());
        assert!(check("WHELK_SERVER_REDACT_PERSONAL", "postcode").is_err());
        assert!(check("WHELK_SERVER_REDACT_PATTERNS", r"acct=ACCT-\d{8}").is_ok());
        assert!(check("WHELK_SERVER_REDACT_PATTERNS", "acct=(").is_err());
    }

    #[test]
    fn reading_skips_comments_and_blank_lines() {
        let parsed = read("# a comment\n\nWHELK_SERVER_PORT=41235\n# WHELK_SERVER_LOG=debug\n");
        assert_eq!(
            parsed.get("WHELK_SERVER_PORT").map(String::as_str),
            Some("41235")
        );
        assert!(
            !parsed.contains_key("WHELK_SERVER_LOG"),
            "a commented line is not a value"
        );
    }

    #[test]
    fn setting_a_value_rewrites_the_line_that_was_already_there() {
        let before = "# The port\nWHELK_SERVER_PORT=41235\nWHELK_SERVER_LOG=info\n";
        let after = apply(before, &changes(&[("WHELK_SERVER_PORT", "9000")]));
        assert!(after.contains("WHELK_SERVER_PORT='9000'"));
        assert!(!after.contains("41235"));
        assert!(
            after.contains("# The port"),
            "the comments explaining a setting survive"
        );
        assert!(
            after.contains("WHELK_SERVER_LOG=info"),
            "an untouched setting is untouched"
        );
    }

    #[test]
    fn setting_a_value_uncomments_the_line_the_example_shipped() {
        let before = "# How much it says.\n# WHELK_SERVER_LOG=info\n";
        let after = apply(before, &changes(&[("WHELK_SERVER_LOG", "debug")]));
        assert!(after.contains("WHELK_SERVER_LOG='debug'"));
        assert!(!after.contains("# WHELK_SERVER_LOG=info"));
        assert!(after.contains("# How much it says."));
    }

    #[test]
    fn a_setting_the_file_never_mentioned_is_appended() {
        let after = apply(
            "WHELK_SERVER_PORT=41235\n",
            &changes(&[("WHELK_FEEDS", "https://a/f.xml")]),
        );
        assert!(after.contains("WHELK_SERVER_PORT=41235"));
        assert!(after.trim_end().ends_with("WHELK_FEEDS='https://a/f.xml'"));
    }

    #[test]
    fn a_setting_written_twice_is_changed_on_the_line_every_consumer_reads() {
        let after = apply(
            "WHELK_SERVER_LOG=info\nWHELK_SERVER_LOG=warn\n",
            &changes(&[("WHELK_SERVER_LOG", "debug")]),
        );
        assert_eq!(after.matches("WHELK_SERVER_LOG='debug'").count(), 1);
        assert!(
            after.contains("WHELK_SERVER_LOG=info"),
            "the earlier line stays, because a shell sourcing the file and systemd's \
             EnvironmentFile both take the last assignment, so the last one is the one to change"
        );
        assert!(
            !after.contains("WHELK_SERVER_LOG=warn"),
            "and the last one is gone: {after}"
        );
    }

    #[test]
    fn a_live_assignment_wins_over_a_commented_example() {
        let after = apply(
            "# WHELK_SERVER_LOG=info\nWHELK_SERVER_LOG=warn\n",
            &changes(&[("WHELK_SERVER_LOG", "debug")]),
        );
        assert!(after.contains("# WHELK_SERVER_LOG=info"), "{after}");
        assert!(after.contains("WHELK_SERVER_LOG='debug'"));
    }

    #[test]
    fn a_value_a_shell_would_read_as_code_is_stored_as_text() {
        let hostile = "notes=npx -y @acme/x,evil=$(id) `whoami` #no";
        let after = apply("", &changes(&[("WHELK_MCP_STDIO_SERVERS", hostile)]));
        assert!(
            after.contains(&format!("WHELK_MCP_STDIO_SERVERS='{hostile}'")),
            "the LaunchAgent sources this file with /bin/sh, so a space, a substitution or a \
             comment character has to survive as text: {after}"
        );
        assert_eq!(
            read(&after)
                .get("WHELK_MCP_STDIO_SERVERS")
                .map(String::as_str),
            Some(hostile),
            "and it reads back as what was typed"
        );
    }

    #[test]
    fn a_quote_inside_a_value_round_trips() {
        let value = "it's fine";
        let after = apply("", &changes(&[("WHELK_FEEDS", value)]));
        assert_eq!(
            read(&after).get("WHELK_FEEDS").map(String::as_str),
            Some(value),
            "{after}"
        );
    }

    #[test]
    fn a_value_written_before_quoting_still_reads_back() {
        assert_eq!(
            read("WHELK_SERVER_LOG=info\n")
                .get("WHELK_SERVER_LOG")
                .map(String::as_str),
            Some("info"),
            "a file an operator wrote by hand is not rejected for lacking quotes"
        );
    }

    #[test]
    fn the_shipped_examples_survive_a_save_that_changed_one_setting() {
        let example = include_str!("../packaging/server.env.example");
        let after = apply(example, &changes(&[("WHELK_SERVER_LOG", "debug")]));
        for line in [
            "# WHELK_UPSTREAMS=lmstudio,workstation",
            "# WHELK_FEEDS=https://example.com/feed.xml,https://another.example/atom.xml",
        ] {
            assert!(
                after.contains(line),
                "a save must not blank the examples: {line}"
            );
        }
    }

    #[test]
    fn an_empty_file_gains_the_setting_and_a_trailing_newline() {
        let after = apply("", &changes(&[("WHELK_SERVER_LOG", "debug")]));
        assert_eq!(
            after, "WHELK_SERVER_LOG='debug'\n",
            "no leading blank line on an empty file"
        );
    }
}

#[cfg(test)]
mod upstream_setting_tests {
    use super::*;

    #[test]
    fn an_upstreams_address_and_exposure_are_editable_and_its_key_is_not() {
        assert!(check("WHELK_UPSTREAM_LMSTUDIO_URL", "http://127.0.0.1:1234/v1").is_ok());
        assert!(check("WHELK_UPSTREAM_LMSTUDIO_EXPOSURE", "cloud").is_ok());
        assert!(matches!(
            check("WHELK_UPSTREAM_LMSTUDIO_EXPOSURE", "public"),
            Err(SettingsError::Value(_))
        ));
        assert!(matches!(
            check("WHELK_UPSTREAM_LMSTUDIO_URL", "127.0.0.1:1234"),
            Err(SettingsError::Value(_))
        ));
        assert!(matches!(
            check("WHELK_UPSTREAM_LMSTUDIO_KEY", "sk-x"),
            Err(SettingsError::Unknown(_))
        ));
        assert!(upstream_setting("WHELK_UPSTREAM__URL").is_none());
        assert_eq!(upstream_key("dark-saber"), "DARK_SABER");
    }
}
