use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};

pub const SERVERS_SETTING: &str = "MCP_SERVERS";
pub const HEAD_TIMEOUT_SETTING: &str = "MCP_HEAD_TIMEOUT_SECS";
pub const DEFAULT_HEAD_TIMEOUT_SECS: u64 = 60;
pub const MAX_HEAD_TIMEOUT_SECS: u64 = 600;
pub const SEATS_MARK: &str = "seats";

#[derive(Debug, PartialEq, Eq)]
pub enum Refusal {
    BadRequest(String),
    Forbidden(String),
}

#[derive(Clone)]
pub struct NamedMcpServer {
    pub name: String,
    pub url: String,
    pub seats: bool,
    bearer_env: Option<String>,
    bearer: Option<String>,
}

impl std::fmt::Debug for NamedMcpServer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NamedMcpServer")
            .field("name", &self.name)
            .field("url", &self.url)
            .field("seats", &self.seats)
            .field("bearer_env", &self.bearer_env)
            .field("bearer", &self.bearer.as_ref().map(|_| "<redacted>"))
            .finish()
    }
}

impl NamedMcpServer {
    pub fn problem(&self) -> Option<String> {
        match (&self.bearer_env, &self.bearer) {
            (Some(variable), None) => Some(format!(
                "the bearer variable {variable} is not set on the server, so this server \
                 cannot connect to `{}`. Set {variable} and restart the server.",
                self.name
            )),
            _ => None,
        }
    }

    pub fn healthy(&self) -> bool {
        self.problem().is_none()
    }

    pub fn bearer(&self) -> Option<&str> {
        self.bearer.as_deref()
    }
}

#[derive(Debug)]
pub struct NamedMcpServers {
    servers: Vec<NamedMcpServer>,
    head_timeout: Duration,
    named_variables: Vec<String>,
}

impl Default for NamedMcpServers {
    fn default() -> Self {
        Self {
            servers: Vec::new(),
            head_timeout: Duration::from_secs(DEFAULT_HEAD_TIMEOUT_SECS),
            named_variables: Vec::new(),
        }
    }
}

impl NamedMcpServers {
    pub fn from_env() -> Self {
        let raw = crate::config::setting(SERVERS_SETTING).unwrap_or_default();
        Self {
            head_timeout: head_timeout(crate::config::setting(HEAD_TIMEOUT_SETTING).as_deref()),
            ..Self::taken_from_env(&raw)
        }
    }

    pub(crate) fn taken_from_env(raw: &str) -> Self {
        let parsed = Self::from_raw(raw, |name| std::env::var(name).ok());
        for name in &parsed.named_variables {
            std::env::remove_var(name);
        }
        parsed
    }

    pub fn from_raw(raw: &str, read_env: impl Fn(&str) -> Option<String>) -> Self {
        let (servers, warnings) = parse(raw, read_env);
        let (named_variables, protected) = named_variables(raw);
        for warning in warnings.iter().chain(&protected) {
            crate::log_warn!("{warning}");
        }
        Self {
            servers,
            head_timeout: Duration::from_secs(DEFAULT_HEAD_TIMEOUT_SECS),
            named_variables,
        }
    }

    pub fn of(servers: Vec<NamedMcpServer>, head_timeout: Duration) -> Self {
        let named_variables = servers
            .iter()
            .filter_map(|server| server.bearer_env.clone())
            .collect();
        Self {
            servers,
            head_timeout,
            named_variables,
        }
    }

    pub fn names(&self) -> Vec<String> {
        self.servers
            .iter()
            .map(|server| server.name.clone())
            .collect()
    }

    pub fn head_timeout(&self) -> Duration {
        self.head_timeout
    }

    pub fn bearer_env_names(&self) -> Vec<String> {
        self.named_variables.clone()
    }

    pub fn admin_listing(&self) -> Value {
        let servers: Vec<Value> = self
            .servers
            .iter()
            .map(|server| {
                json!({
                    "id": server.name,
                    "url": server.url,
                    "seats": server.seats,
                    "has_bearer": server.bearer_env.is_some(),
                    "healthy": server.healthy(),
                    "problem": server.problem(),
                })
            })
            .collect();
        json!({ "servers": servers })
    }

    pub fn listing(&self, for_seat: bool) -> Value {
        let servers: Vec<Value> = self
            .servers
            .iter()
            .filter(|server| !for_seat || server.seats)
            .map(|server| {
                let mut row = json!({ "name": server.name, "healthy": server.healthy() });
                if let Some(problem) = server.problem() {
                    row["problem"] = json!(problem);
                }
                row
            })
            .collect();
        json!({ "servers": servers })
    }

    pub fn resolve(
        &self,
        names: &[String],
        for_seat: bool,
    ) -> Result<Vec<&NamedMcpServer>, Refusal> {
        let unknown: Vec<String> = names
            .iter()
            .filter(|name| !self.servers.iter().any(|server| &server.name == *name))
            .map(|name| format!("`{name}`"))
            .collect();
        if !unknown.is_empty() {
            let configured: Vec<String> = self
                .servers
                .iter()
                .map(|server| format!("`{}`", server.name))
                .collect();
            return Err(Refusal::BadRequest(format!(
                "`mcp_servers` names {}, which this server does not configure. It configures {}. \
                 Read GET /mcp/servers for the names, or ask the operator to add the server to \
                 WHELK_SERVER_MCP_SERVERS.",
                unknown.join(", "),
                if configured.is_empty() {
                    "none".to_string()
                } else {
                    configured.join(", ")
                }
            )));
        }
        let chosen: Vec<&NamedMcpServer> = names
            .iter()
            .filter_map(|name| self.servers.iter().find(|server| &server.name == name))
            .collect();
        let owner_only: Vec<String> = chosen
            .iter()
            .filter(|server| for_seat && !server.seats)
            .map(|server| format!("`{}`", server.name))
            .collect();
        if !owner_only.is_empty() {
            return Err(Refusal::Forbidden(format!(
                "`mcp_servers` names {}, which this server keeps for its owner. A seat may add \
                 only a server the operator marks `|seats` in WHELK_SERVER_MCP_SERVERS.",
                owner_only.join(", ")
            )));
        }
        if let Some(problem) = chosen.iter().find_map(|server| server.problem()) {
            return Err(Refusal::BadRequest(format!("`mcp_servers`: {problem}")));
        }
        Ok(chosen)
    }
}

pub async fn connect(
    server: &NamedMcpServer,
    head_timeout: Duration,
    review: &Arc<crate::tool_review::ToolReview>,
) -> Result<crate::session_limits::SessionMcp, String> {
    let connector = whelk_connectors::remote_mcp::RemoteMcpConnector::connect_waiting(
        server.name.clone(),
        &server.url,
        server.bearer(),
        head_timeout,
    )
    .await
    .map_err(|err| {
        let said = err.to_string();
        let said = match server.bearer() {
            Some(secret) if !secret.is_empty() => said.replace(secret, "<redacted>"),
            _ => said,
        };
        crate::log_warn!(
            "the session MCP server `{}` at {} did not connect: {said}",
            server.name,
            server.url
        );
        refusal_for(&server.name, &said)
    })?;
    Ok(crate::session_limits::SessionMcp::lasting(
        server.name.clone(),
        review.wrap(crate::tool_review::KIND_MCP, Arc::new(connector)),
    ))
}

pub fn refusal_for(name: &str, said: &str) -> String {
    let lower = said.to_ascii_lowercase();
    let (class, fix) = if lower.contains("timed out")
        || lower.contains("in time")
        || lower.contains("no response head")
    {
        (
            "it did not answer in time",
            "Check that it is up, or raise WHELK_SERVER_MCP_HEAD_TIMEOUT_SECS",
        )
    } else if lower.contains("tls") {
        (
            "the TLS handshake failed",
            "Check its certificate and the scheme in its URL",
        )
    } else if lower.contains("resolve") {
        (
            "its host name did not resolve",
            "Check the host in WHELK_SERVER_MCP_SERVERS",
        )
    } else if let Some(status) = http_status(&lower) {
        return format!(
            "the MCP server `{name}` did not connect: it answered HTTP {status}. Check that its \
             bearer is live and its URL is the MCP endpoint, then create the session again."
        );
    } else if lower.contains("refused") || lower.contains("reach") {
        (
            "the connection was refused",
            "Check that it is up and listens on the port in its URL",
        )
    } else {
        (
            "the MCP handshake failed",
            "Check that its URL is a streamable HTTP MCP endpoint",
        )
    };
    format!(
        "the MCP server `{name}` did not connect: {class}. {fix}, then create the session again. \
         The server log has the detail."
    )
}

fn http_status(lower: &str) -> Option<String> {
    let (_, after) = lower.split_once("answered ")?;
    let code: String = after.chars().take_while(char::is_ascii_digit).collect();
    (code.len() == 3).then_some(code)
}

const ESSENTIAL_VARIABLES: [&str; 9] = [
    "PATH", "HOME", "USER", "LOGNAME", "SHELL", "TMPDIR", "LANG", "TZ", "PWD",
];

pub fn is_protected_variable(name: &str) -> bool {
    ESSENTIAL_VARIABLES.contains(&name)
        || ["LC_", "WHELK_", "DYLD_", "LD_"]
            .iter()
            .any(|prefix| name.starts_with(prefix))
}

fn named_variables(raw: &str) -> (Vec<String>, Vec<String>) {
    let mut names: Vec<String> = Vec::new();
    let mut warnings = Vec::new();
    for entry in raw.split(',') {
        for segment in entry.split('|').skip(1).map(str::trim) {
            if segment.is_empty() || segment == SEATS_MARK || names.iter().any(|n| n == segment) {
                continue;
            }
            if is_protected_variable(segment) {
                warnings.push(format!(
                    "WHELK_SERVER_{SERVERS_SETTING} entry {:?} names {segment} as a bearer variable. \
                     The server keeps {segment}, because a process needs it or the server owns \
                     it, and refuses the entry. Put the bearer in its own variable, such as \
                     SCRIPTORIUM_TOKEN, and name that one.",
                    entry.trim()
                ));
                continue;
            }
            names.push(segment.to_string());
        }
    }
    (names, warnings)
}

pub fn bearer_var_for(id: &str) -> String {
    format!("MCP_BEARER_{}", id.trim().to_ascii_uppercase())
}

fn is_bearer_variable(name: &str) -> bool {
    let Some(tail) = name.strip_prefix("MCP_BEARER_") else {
        return false;
    };
    !tail.is_empty()
        && tail
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
}

fn entry_id(entry: &str) -> Option<&str> {
    entry.split_once('=').map(|(name, _)| name.trim())
}

/// Build the WHELK_SERVER_MCP_SERVERS value with one entry added or replaced,
/// and the bearer variable the entry names when the server holds a bearer.
/// The id and URL are validated exactly as parse_entry validates a live entry,
/// so a bad value is refused by name before anything is written.
pub fn with_entry(
    current: &str,
    id: &str,
    url: &str,
    seats: bool,
    with_bearer: bool,
) -> Result<(String, Option<String>), String> {
    let id = id.trim();
    let url = url.trim();
    let bearer_var = with_bearer.then(|| bearer_var_for(id));
    if let Some(variable) = &bearer_var {
        if !is_bearer_variable(variable) {
            return Err(format!(
                "the id {id:?} produced the invalid bearer variable name {variable:?}. Use an id \
                 of lowercase letters, digits and `_` that starts with a letter."
            ));
        }
    }
    let mut entry = format!("{id}={url}");
    if let Some(variable) = &bearer_var {
        entry.push('|');
        entry.push_str(variable);
    }
    if seats {
        entry.push('|');
        entry.push_str(SEATS_MARK);
    }
    parse_entry(&entry, &[])?;
    let mut entries: Vec<String> = current
        .split(',')
        .map(str::trim)
        .filter(|existing| !existing.is_empty() && entry_id(existing) != Some(id))
        .map(str::to_string)
        .collect();
    entries.push(entry);
    Ok((entries.join(","), bearer_var))
}

/// Build the value with one entry removed, and the bearer variable the removed
/// entry named, so the caller clears it too.
pub fn without_entry(current: &str, id: &str) -> (String, Option<String>) {
    let id = id.trim();
    let mut bearer: Option<String> = None;
    let entries: Vec<String> = current
        .split(',')
        .map(str::trim)
        .filter(|existing| !existing.is_empty())
        .filter(|existing| {
            if entry_id(existing) == Some(id) {
                bearer = existing
                    .split('|')
                    .map(str::trim)
                    .skip(1)
                    .find(|segment| !segment.is_empty() && *segment != SEATS_MARK)
                    .map(str::to_string);
                false
            } else {
                true
            }
        })
        .map(str::to_string)
        .collect();
    (entries.join(","), bearer)
}

fn head_timeout(raw: Option<&str>) -> Duration {
    let Some(raw) = raw.map(str::trim).filter(|raw| !raw.is_empty()) else {
        return Duration::from_secs(DEFAULT_HEAD_TIMEOUT_SECS);
    };
    match raw.parse::<u64>() {
        Ok(secs) if (1..=MAX_HEAD_TIMEOUT_SECS).contains(&secs) => Duration::from_secs(secs),
        _ => {
            crate::log_warn!(
                "WHELK_SERVER_{HEAD_TIMEOUT_SETTING}={raw:?} is not a whole number of seconds from 1 to {MAX_HEAD_TIMEOUT_SECS}, so session MCP servers wait {DEFAULT_HEAD_TIMEOUT_SECS} s for an answer."
            );
            Duration::from_secs(DEFAULT_HEAD_TIMEOUT_SECS)
        }
    }
}

pub fn parse(
    raw: &str,
    read_env: impl Fn(&str) -> Option<String>,
) -> (Vec<NamedMcpServer>, Vec<String>) {
    let mut servers: Vec<NamedMcpServer> = Vec::new();
    let mut warnings = Vec::new();
    for entry in raw.split(',').map(str::trim).filter(|e| !e.is_empty()) {
        let taken: Vec<String> = servers.iter().map(|server| server.name.clone()).collect();
        match parse_entry(entry, &taken) {
            Ok((name, url, bearer_env, seats)) => {
                let bearer = bearer_env
                    .as_deref()
                    .and_then(&read_env)
                    .map(|value| value.trim().to_string())
                    .filter(|value| !value.is_empty());
                servers.push(NamedMcpServer {
                    name,
                    url,
                    seats,
                    bearer_env,
                    bearer,
                });
            }
            Err(why) => warnings.push(format!(
                "WHELK_SERVER_{SERVERS_SETTING} entry {entry:?} is skipped: {why}. Write each entry \
                 as name=https://host/mcp|BEARER_VARIABLE, and add |seats to share it with seats."
            )),
        }
    }
    (servers, warnings)
}

pub(crate) type Entry = (String, String, Option<String>, bool);

pub(crate) fn parse_entry(entry: &str, taken: &[String]) -> Result<Entry, String> {
    let (name, rest) = entry
        .split_once('=')
        .ok_or_else(|| "it has no `=` between the name and the URL".to_string())?;
    let name = name.trim().to_string();
    if !crate::session_limits::is_connector_name(&name) {
        return Err(format!(
            "the name {name:?} is not 1 to 32 lowercase letters, digits and `_` that start with \
             a letter"
        ));
    }
    if crate::connectors::catalog()
        .iter()
        .any(|entry| entry.id == name)
    {
        return Err(format!("the name `{name}` is a built-in connector"));
    }
    if taken.contains(&name) {
        return Err(format!("the name `{name}` is already configured"));
    }
    let mut segments = rest.split('|').map(str::trim);
    let url = segments.next().unwrap_or_default();
    let mut seats = false;
    let mut bearer_env: Option<&str> = None;
    for segment in segments {
        if segment == SEATS_MARK && !seats {
            seats = true;
        } else if bearer_env.is_none() && !seats {
            bearer_env = Some(segment);
        } else {
            return Err(format!(
                "`{segment}` is not a part this server reads: after the URL, name one bearer \
                 variable and then `{SEATS_MARK}`"
            ));
        }
    }
    let parsed: hyper::Uri = url.parse().map_err(|_| format!("`{url}` is not a URL"))?;
    if !matches!(parsed.scheme_str(), Some("http" | "https")) || parsed.host().is_none() {
        return Err("the URL is not http or https with a host".to_string());
    }
    if parsed.authority().is_some_and(|a| a.as_str().contains('@')) {
        return Err(
            "the URL carries credentials, so name a bearer variable after `|` instead".to_string(),
        );
    }
    let bearer_env = match bearer_env {
        None => None,
        Some(variable) if is_env_name(variable) && !is_protected_variable(variable) => {
            Some(variable.to_string())
        }
        Some(variable) => {
            return Err(format!(
                "{variable:?} is not a variable name this server reads a bearer from: use \
                 uppercase letters, digits and `_`, and not a name a process needs, such as PATH, or a \
                 WHELK_, DYLD_ or LD_ name"
            ))
        }
    };
    Ok((name, url.to_string(), bearer_env, seats))
}

fn is_env_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c.is_ascii_uppercase())
        && chars.all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn with_entry_adds_a_server_and_names_a_non_whelk_bearer() {
        let (raw, bearer) =
            with_entry("", "scriptorium", "https://scr.tail.ts.net/mcp", true, true).unwrap();
        assert_eq!(bearer.as_deref(), Some("MCP_BEARER_SCRIPTORIUM"));
        assert_eq!(
            raw,
            "scriptorium=https://scr.tail.ts.net/mcp|MCP_BEARER_SCRIPTORIUM|seats"
        );
        assert!(!is_protected_variable("MCP_BEARER_SCRIPTORIUM"));
    }

    #[test]
    fn with_entry_replaces_the_same_id_and_keeps_the_others() {
        let current = "notes=http://10.0.0.5:8080/mcp|MCP_BEARER_NOTES,scriptorium=http://old/mcp";
        let (raw, _) = with_entry(
            current,
            "scriptorium",
            "http://127.0.0.1:9000/mcp",
            false,
            false,
        )
        .unwrap();
        assert_eq!(
            raw,
            "notes=http://10.0.0.5:8080/mcp|MCP_BEARER_NOTES,scriptorium=http://127.0.0.1:9000/mcp"
        );
    }

    #[test]
    fn with_entry_refuses_a_bad_id_and_a_bad_url() {
        assert!(with_entry("", "Bad Id", "https://x/mcp", false, false).is_err());
        assert!(with_entry("", "ok", "not a url", false, false).is_err());
    }

    #[test]
    fn is_bearer_variable_guards_the_derived_name() {
        assert!(!is_bearer_variable("MCP_BEARER_"));
        assert!(!is_bearer_variable("MCP_BEARER_a-b"));
        assert!(!is_bearer_variable("MCP_BEARER_a b"));
        assert!(!is_bearer_variable("SOMETHING_ELSE"));
        assert!(is_bearer_variable("MCP_BEARER_SCRIPTORIUM"));
        assert!(is_bearer_variable(&bearer_var_for("notes2")));
    }

    #[test]
    fn without_entry_drops_the_id_and_reports_its_bearer() {
        let current = "notes=http://10.0.0.5:8080/mcp|MCP_BEARER_NOTES,scriptorium=http://scr/mcp|MCP_BEARER_SCRIPTORIUM|seats";
        let (raw, bearer) = without_entry(current, "scriptorium");
        assert_eq!(raw, "notes=http://10.0.0.5:8080/mcp|MCP_BEARER_NOTES");
        assert_eq!(bearer.as_deref(), Some("MCP_BEARER_SCRIPTORIUM"));
    }

    fn env(name: &str) -> Option<String> {
        match name {
            "SCR_TOKEN" => Some("scr_secret".to_string()),
            "BLANK_TOKEN" => Some("  ".to_string()),
            _ => None,
        }
    }

    #[test]
    fn the_listing_is_the_shared_fixture() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../WhelkKit/Tests/WhelkKitTests/Fixtures/wire/mcp-servers.json");
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|_| panic!("shared fixture unreadable at {}", path.display()));
        let fixture: Value = serde_json::from_str(&text).expect("the fixture is JSON");
        let (servers, warnings) = parse(fixture["entries"].as_str().unwrap(), |name| {
            (name == "SCRIPTORIUM_TOKEN").then(|| "scr_secret".to_string())
        });
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(
            NamedMcpServers::of(servers, Duration::from_secs(60)).listing(false),
            fixture["listing"]
        );
    }

    #[test]
    fn entries_name_a_url_and_the_variable_that_holds_the_bearer() {
        let (servers, warnings) = parse(
            " scriptorium=https://scr.example/mcp|SCR_TOKEN , open=http://10.0.0.2:9000/mcp ",
            env,
        );
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(servers.len(), 2);
        assert_eq!(servers[0].name, "scriptorium");
        assert_eq!(servers[0].url, "https://scr.example/mcp");
        assert_eq!(servers[0].bearer(), Some("scr_secret"));
        assert_eq!(servers[1].bearer(), None);
        assert!(servers[1].healthy());
        assert!(!format!("{servers:?}").contains("scr_secret"));
    }

    #[test]
    fn an_entry_that_cannot_be_held_is_skipped_with_a_reason() {
        for (entry, why) in [
            ("noequals", "no `=`"),
            ("Bad=https://h/mcp", "lowercase"),
            ("local_files=https://h/mcp", "built-in"),
            ("a=ftp://h/mcp", "http or https"),
            ("a=https://user:pw@h/mcp", "credentials"),
            ("a=https://h/mcp|lower", "variable name"),
            ("a=https://h/mcp|WHELK_SERVER_TOKEN", "WHELK_"),
        ] {
            let (servers, warnings) = parse(entry, env);
            assert!(servers.is_empty(), "{entry}");
            assert!(warnings[0].contains(why), "{entry}: {warnings:?}");
        }
        let (servers, warnings) = parse("a=https://h/mcp,a=https://g/mcp", env);
        assert_eq!(servers.len(), 1);
        assert!(warnings[0].contains("already configured"), "{warnings:?}");
    }

    #[test]
    fn a_missing_bearer_marks_the_server_unhealthy_and_names_the_variable() {
        let (servers, _) = parse(
            "a=https://h/mcp|MISSING_TOKEN,b=https://h/mcp|BLANK_TOKEN",
            env,
        );
        let set = NamedMcpServers::of(servers, Duration::from_secs(60));
        let listing = set.listing(false);
        assert_eq!(listing["servers"][0]["name"], "a");
        assert_eq!(listing["servers"][0]["healthy"], false);
        assert!(listing["servers"][0]["problem"]
            .as_str()
            .unwrap()
            .contains("MISSING_TOKEN"));
        assert_eq!(listing["servers"][1]["healthy"], false);
        let Err(Refusal::BadRequest(why)) = set.resolve(&["a".to_string()], false) else {
            panic!("an unready server is a bad request");
        };
        assert!(why.contains("MISSING_TOKEN"), "{why}");
    }

    #[test]
    fn the_listing_shows_no_url_and_no_bearer() {
        let (servers, _) = parse("scriptorium=https://scr.example/mcp|SCR_TOKEN", env);
        let listing = NamedMcpServers::of(servers, Duration::from_secs(60))
            .listing(false)
            .to_string();
        assert!(!listing.contains("scr.example"), "{listing}");
        assert!(!listing.contains("scr_secret"), "{listing}");
        assert!(!listing.contains("SCR_TOKEN"), "{listing}");
    }

    #[test]
    fn an_unknown_name_is_refused_and_every_unknown_name_is_named() {
        let (servers, _) = parse("scriptorium=https://scr.example/mcp|SCR_TOKEN", env);
        let set = NamedMcpServers::of(servers, Duration::from_secs(60));
        let Err(Refusal::BadRequest(why)) = set.resolve(
            &[
                "ghost".to_string(),
                "scriptorium".to_string(),
                "spook".to_string(),
            ],
            false,
        ) else {
            panic!("an unknown name is a bad request");
        };
        assert!(why.contains("`ghost`") && why.contains("`spook`"), "{why}");
        assert!(why.contains("`scriptorium`"), "{why}");
        assert_eq!(
            set.resolve(&["scriptorium".to_string()], false).unwrap()[0].name,
            "scriptorium"
        );
    }

    #[test]
    fn every_variable_named_after_a_bar_is_scrubbed_even_from_a_skipped_entry() {
        let set = NamedMcpServers::from_raw(
            "Bad=https://h/mcp|BAD_NAME_TOKEN,a=ftp://h/mcp|BAD_URL_TOKEN,\
             ok=https://h/mcp|OK_TOKEN|seats,ok=https://g/mcp|DUPLICATE_TOKEN,open=https://h/mcp|seats",
            |_| Some("secret".to_string()),
        );
        assert_eq!(set.servers.len(), 2, "{:?}", set.servers);
        assert_eq!(
            set.bearer_env_names(),
            vec![
                "BAD_NAME_TOKEN",
                "BAD_URL_TOKEN",
                "OK_TOKEN",
                "DUPLICATE_TOKEN"
            ]
        );
    }

    #[test]
    fn a_process_essential_is_refused_as_a_bearer_and_never_scrubbed() {
        let raw = "a=https://h/mcp|PATH,b=https://h/mcp|HOME|seats,c=https://h/mcp|LC_ALL,\
                   d=https://h/mcp|DYLD_INSERT_LIBRARIES,e=https://h/mcp|WHELK_SERVER_TOKEN,\
                   ok=https://h/mcp|OK_TOKEN";
        let set = NamedMcpServers::from_raw(raw, |_| Some("secret".to_string()));
        assert_eq!(set.bearer_env_names(), vec!["OK_TOKEN"]);
        assert_eq!(set.servers.len(), 1, "{:?}", set.servers);
        assert_eq!(set.servers[0].name, "ok");
        let (_, warnings) = named_variables("a=https://h/mcp|PATH");
        assert!(
            warnings[0].contains("PATH") && warnings[0].contains("\"a=https://h/mcp|PATH\""),
            "{warnings:?}"
        );
        for kept in [
            "PATH",
            "HOME",
            "USER",
            "LOGNAME",
            "SHELL",
            "TMPDIR",
            "LANG",
            "LC_CTYPE",
            "TZ",
            "PWD",
            "LD_PRELOAD",
        ] {
            assert!(is_protected_variable(kept), "{kept}");
        }
        assert!(!is_protected_variable("SCRIPTORIUM_TOKEN"));
    }

    #[test]
    fn a_seat_sees_and_adds_only_the_servers_marked_for_seats() {
        let set = NamedMcpServers::from_raw(
            "owner=https://h/mcp|SCR_TOKEN,shared=https://h/mcp|SCR_TOKEN|seats,open=https://h/mcp|seats",
            env,
        );
        assert!(set.servers[1].seats && set.servers[2].seats && !set.servers[0].seats);
        assert_eq!(set.servers[2].bearer(), None);
        let names = |listing: Value| -> Vec<String> {
            listing["servers"]
                .as_array()
                .unwrap()
                .iter()
                .map(|row| row["name"].as_str().unwrap().to_string())
                .collect()
        };
        assert_eq!(names(set.listing(false)), vec!["owner", "shared", "open"]);
        assert_eq!(names(set.listing(true)), vec!["shared", "open"]);
        let Err(Refusal::Forbidden(why)) =
            set.resolve(&["shared".to_string(), "owner".to_string()], true)
        else {
            panic!("a seat naming an owner-only server is forbidden");
        };
        assert!(
            why.contains("`owner`") && !why.contains("`shared`"),
            "{why}"
        );
        assert!(set.resolve(&["owner".to_string()], false).is_ok());
        assert!(set.resolve(&["shared".to_string()], true).is_ok());
        let (servers, warnings) = parse("a=https://h/mcp|seats|SCR_TOKEN", env);
        assert!(
            servers.is_empty() && warnings[0].contains("SCR_TOKEN"),
            "{warnings:?}"
        );
    }

    #[test]
    fn a_refusal_names_the_class_and_never_the_host() {
        for (said, class) in [
            (
                "couldn't reach `10.9.8.7`: Connection refused (os error 61)",
                "refused",
            ),
            ("the server sent no response head in 60 s", "in time"),
            ("timed out reaching `scr.internal`", "in time"),
            (
                "TLS to `scr.internal` failed: invalid peer certificate",
                "TLS",
            ),
            (
                "couldn't resolve operator endpoint `scr.internal`: nodename",
                "resolve",
            ),
            (
                "MCP handshake failed: the MCP server answered 401 Unauthorized",
                "HTTP 401",
            ),
            (
                "MCP handshake failed: something odd at scr.internal",
                "handshake failed",
            ),
        ] {
            let told = refusal_for("scr", said);
            assert!(told.contains(class), "{said}: {told}");
            assert!(told.contains("`scr`"), "{told}");
            assert!(
                !told.contains("10.9.8.7") && !told.contains("scr.internal"),
                "{told}"
            );
        }
    }

    #[test]
    fn the_head_timeout_defaults_to_a_minute_and_refuses_what_it_cannot_hold() {
        assert_eq!(head_timeout(None), Duration::from_secs(60));
        assert_eq!(head_timeout(Some("120")), Duration::from_secs(120));
        assert_eq!(head_timeout(Some("0")), Duration::from_secs(60));
        assert_eq!(head_timeout(Some("9999")), Duration::from_secs(60));
        assert_eq!(head_timeout(Some("soon")), Duration::from_secs(60));
    }
}
