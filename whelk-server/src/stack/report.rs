use std::path::PathBuf;

use serde_json::{json, Value};

use super::files::{route_env, Setting, CONNECTORS, HARNESSES, HOOKS, MODELS, RULES, SKILLS};
use super::rungs::{RungTable, FILE as RUNGS};
use super::{Location, Stack};
use crate::settings::upstream_key;

pub const PRECEDENCE: &str = "A stack file wins over the environment, and the environment wins over the default. A file owns each top-level key that it declares, with every value under that key. Secrets, ports and paths stay in the environment.";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Text,
    List(&'static [char]),
    Words,
    Flag,
    Entries,
    Secret,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Stack,
    Environment,
    Default,
}

impl Source {
    pub fn wire(self) -> &'static str {
        match self {
            Source::Stack => "stack",
            Source::Environment => "environment",
            Source::Default => "default",
        }
    }
}

struct Item {
    file: &'static str,
    key: String,
    env: String,
    kind: Kind,
    default: &'static str,
}

fn item(file: &'static str, key: &str, env: &str, kind: Kind, default: &'static str) -> Item {
    Item {
        file,
        key: key.to_string(),
        env: env.to_string(),
        kind,
        default,
    }
}

const COMMA: &[char] = &[','];

fn catalog(upstreams: &[String]) -> Vec<Item> {
    let mut items = vec![item(
        MODELS,
        "upstreams",
        "WHELK_UPSTREAMS",
        Kind::List(COMMA),
        "none",
    )];
    for name in upstreams {
        let env = |suffix: &str| format!("WHELK_UPSTREAM_{}_{suffix}", upstream_key(name));
        let key = |field: &str| format!("upstreams.{name}.{field}");
        items.push(item(
            MODELS,
            &key("url"),
            &env("URL"),
            Kind::Text,
            "none: the server skips this upstream",
        ));
        items.push(item(
            MODELS,
            &key("exposure"),
            &env("EXPOSURE"),
            Kind::Text,
            "local for a private address, cloud for any other",
        ));
        items.push(item(
            MODELS,
            &key("context"),
            &env("CONTEXT"),
            Kind::Text,
            "the window that the model reports",
        ));
        items.push(item(MODELS, &key("key"), &env("KEY"), Kind::Secret, "none"));
    }
    for task in ["general", "code", "research"] {
        items.push(item(
            MODELS,
            &format!("routes.{task}"),
            &route_env(task),
            Kind::List(COMMA),
            "the certified model, when the model host serves one",
        ));
    }
    items.extend([
        item(
            MODELS,
            "model_host.name",
            "WHELK_MODEL_HOST_NAME",
            Kind::Text,
            "builtin",
        ),
        item(
            MODELS,
            "model_host.model",
            "WHELK_MODEL_HOST_MODEL",
            Kind::Text,
            "none: the model host is off",
        ),
        item(
            MODELS,
            "model_host.command",
            "WHELK_MODEL_HOST_COMMAND",
            Kind::Words,
            "the llama-server that this server carries",
        ),
        item(
            HARNESSES,
            "harnesses.dsh.command",
            crate::acp::COMMAND_ENV,
            Kind::Words,
            "none: no harness",
        ),
        item(
            HARNESSES,
            "harnesses.dsh.network",
            crate::acp::NETWORK_ENV,
            Kind::Flag,
            "off",
        ),
        item(
            SKILLS,
            "playbooks",
            "WHELK_PLAYBOOKS",
            Kind::List(&[',', ':', '\n']),
            "none",
        ),
        item(
            SKILLS,
            "playbook_roots",
            "WHELK_PLAYBOOK_ROOTS",
            Kind::List(&[',', ':']),
            "none: a playbook with any valid signature runs",
        ),
        item(
            CONNECTORS,
            "mcp_servers",
            "WHELK_SERVER_MCP_SERVERS",
            Kind::Entries,
            "none",
        ),
        item(
            CONNECTORS,
            "stdio_network",
            "WHELK_MCP_STDIO_NETWORK",
            Kind::List(COMMA),
            "none: no brought program reaches the network",
        ),
        item(
            CONNECTORS,
            "searxng_url",
            "WHELK_SEARXNG_URL",
            Kind::Text,
            "none: web search is off",
        ),
        item(
            CONNECTORS,
            "feeds",
            "WHELK_FEEDS",
            Kind::List(COMMA),
            "none",
        ),
        item(
            CONNECTORS,
            "embed.url",
            "WHELK_EMBED_URL",
            Kind::Text,
            "none: document search is off",
        ),
        item(
            CONNECTORS,
            "embed.model",
            "WHELK_EMBED_MODEL",
            Kind::Text,
            "nomic-embed-text",
        ),
        item(
            CONNECTORS,
            "gateway.enabled",
            "WHELK_GATEWAY_ENABLED",
            Kind::Flag,
            "off",
        ),
        item(
            CONNECTORS,
            "gateway.connectors",
            "WHELK_GATEWAY_CONNECTORS",
            Kind::List(COMMA),
            "every enabled connector",
        ),
        item(
            CONNECTORS,
            "gateway.tools",
            "WHELK_GATEWAY_TOOLS",
            Kind::List(COMMA),
            "every tool",
        ),
        item(
            RULES,
            "rules",
            "WHELK_RULES_PATH",
            Kind::Text,
            "the built-in rules only",
        ),
        item(HOOKS, "hooks", "WHELK_HOOKS_PATH", Kind::Text, "no hooks"),
    ]);
    items
}

fn render(kind: Kind, raw: &str) -> Value {
    let split = |separators: &[char]| -> Value {
        json!(raw
            .split(separators)
            .map(str::trim)
            .filter(|entry| !entry.is_empty())
            .collect::<Vec<_>>())
    };
    match kind {
        Kind::Text => json!(raw.trim()),
        Kind::List(separators) => split(separators),
        Kind::Words => json!(raw.split_whitespace().collect::<Vec<_>>()),
        Kind::Flag => json!(crate::config::flag_is_on(Some(raw))),
        Kind::Entries if raw.contains('@') || raw.contains('?') => Value::Null,
        Kind::Entries => split(COMMA),
        Kind::Secret => Value::Null,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub file: &'static str,
    pub key: String,
    pub env: String,
    pub source: Source,
    pub value: Value,
    pub default: &'static str,
    pub withheld: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Resolved {
    pub dir: PathBuf,
    pub named_by: Option<String>,
    pub files: Vec<&'static str>,
    pub settings: Vec<Setting>,
    pub shadowed: Vec<String>,
    pub table: RungTable,
    default_from_stack: bool,
    rungs_from_stack: Vec<String>,
    pub rows: Vec<Row>,
}

impl Resolved {
    pub fn new(location: &Location, stack: &Stack, env: impl Fn(&str) -> Option<String>) -> Self {
        let settings = stack.files.settings();
        let set_by_stack = |name: &str| settings.iter().find(|setting| setting.env == name);
        let effective = |name: &str| match set_by_stack(name) {
            Some(setting) => setting.value.clone(),
            None => env(name),
        };
        let upstreams: Vec<String> = effective("WHELK_UPSTREAMS")
            .unwrap_or_default()
            .split(',')
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .map(str::to_string)
            .collect();
        let rows = catalog(&upstreams)
            .into_iter()
            .map(|item| {
                let from_env = env(&item.env).filter(|value| !value.trim().is_empty());
                let (source, raw) = match set_by_stack(&item.env) {
                    Some(setting) => (Source::Stack, setting.value.clone()),
                    None if from_env.is_some() => (Source::Environment, from_env),
                    None => (Source::Default, None),
                };
                let value = raw
                    .as_deref()
                    .map_or(Value::Null, |raw| render(item.kind, raw));
                let withheld = raw.is_some() && value.is_null();
                Row {
                    file: item.file,
                    key: item.key,
                    env: item.env,
                    source,
                    value,
                    default: item.default,
                    withheld,
                }
            })
            .collect();
        let shadowed = settings
            .iter()
            .filter_map(|setting| {
                let old = env(&setting.env).filter(|value| !value.trim().is_empty())?;
                (Some(&old) != setting.value.as_ref()).then(|| shadow_line(setting))
            })
            .collect();
        let file = stack.files.rungs.as_ref();
        Resolved {
            dir: location.dir.clone(),
            named_by: location.named_by.clone(),
            files: stack.files.present(),
            settings,
            shadowed,
            table: stack
                .table
                .clone()
                .unwrap_or_else(|| RungTable::builtin().clone()),
            default_from_stack: file.is_some_and(|f| f.default.is_some()),
            rungs_from_stack: file
                .and_then(|f| f.rungs.as_ref())
                .map(|rungs| {
                    rungs
                        .iter()
                        .filter(|(_, rung)| !rung.also_parks.is_empty())
                        .map(|(name, _)| name.clone())
                        .collect()
                })
                .unwrap_or_default(),
            rows,
        }
    }

    pub fn report(&self) -> Value {
        let source = |from_stack: bool| {
            if from_stack {
                Source::Stack
            } else {
                Source::Default
            }
            .wire()
        };
        let rungs: Vec<Value> = self
            .table
            .rung_facts()
            .into_iter()
            .map(|(policy, facts)| {
                json!({
                    "rung": policy.wire(),
                    "parks": facts,
                    "source": source(self.rungs_from_stack.iter().any(|name| name == policy.wire())),
                })
            })
            .collect();
        let items: Vec<Value> = self
            .rows
            .iter()
            .map(|row| {
                let mut entry = json!({
                    "file": row.file,
                    "key": row.key,
                    "env": row.env,
                    "source": row.source.wire(),
                    "value": row.value,
                    "default": row.default,
                });
                if row.withheld {
                    entry["withheld"] = json!(true);
                }
                entry
            })
            .collect();
        json!({
            "dir": self.dir.display().to_string(),
            "dir_named_by": self.named_by,
            "files": self.files,
            "precedence": PRECEDENCE,
            "items": items,
            "rungs": {
                "file": RUNGS,
                "version": self.table.version,
                "default": self.table.default.wire(),
                "default_source": source(self.default_from_stack),
                "table": rungs,
            },
            "shadowed": self.shadowed,
        })
    }
}

impl Resolved {
    pub fn summary(&self) -> String {
        if self.files.is_empty() {
            return format!(
                "agent stack: no stack file in {}, so each stack item comes from the environment or its default",
                self.dir.display()
            );
        }
        format!(
            "agent stack: read {} from {}",
            self.files.join(", "),
            self.dir.display()
        )
    }
}

fn shadow_line(setting: &Setting) -> String {
    let file = setting.file;
    let key = &setting.key;
    let env = &setting.env;
    match setting.value {
        Some(_) => format!(
            "{env} is set in the environment, and {key} in the stack file {file} sets it too, so the stack file wins. Remove {env} from server.env when you have checked {file}."
        ),
        None => format!(
            "{env} is set in the environment, and the stack file {file} declares {} without it, so the server does not read it. Remove {env} from server.env, or set {key} in {file}.",
            key.split('.').next().unwrap_or(key)
        ),
    }
}
