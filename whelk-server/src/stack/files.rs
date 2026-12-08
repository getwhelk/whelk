use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use super::rungs::{RungsFile, FILE as RUNGS};
use super::{StackError, VERSION};
use crate::settings::upstream_key;

pub const MODELS: &str = "models.json";
pub const HARNESSES: &str = "harnesses.json";
pub const SKILLS: &str = "skills.json";
pub const CONNECTORS: &str = "connectors.json";
pub const RULES: &str = "rules.json";
pub const HOOKS: &str = "hooks.json";
pub const KNOWN: [&str; 7] = [MODELS, HARNESSES, SKILLS, CONNECTORS, RUNGS, RULES, HOOKS];

pub const DSH: &str = "dsh";
pub const CERTIFIED: &str = crate::certified::KEYWORD;

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Models {
    pub version: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub upstreams: Option<Vec<Upstream>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub routes: Option<Routes>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model_host: Option<ModelHost>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Upstream {
    pub name: String,
    pub url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exposure: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context: Option<u64>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Routes {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub general: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub research: Option<Vec<String>>,
}

impl Routes {
    pub fn tasks(&self) -> [(&'static str, &Option<Vec<String>>); 3] {
        [
            ("general", &self.general),
            ("code", &self.code),
            ("research", &self.research),
        ]
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ModelHost {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub command: Option<Vec<String>>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Harnesses {
    pub version: u64,
    #[serde(default)]
    pub harnesses: BTreeMap<String, Harness>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Harness {
    pub command: Vec<String>,
    #[serde(default)]
    pub network: bool,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Skills {
    pub version: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub playbooks: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub playbook_roots: Option<Vec<String>>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Connectors {
    pub version: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mcp_servers: Option<Vec<McpServer>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stdio_network: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub searxng_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub feeds: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub embed: Option<Embed>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gateway: Option<Gateway>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct McpServer {
    pub name: String,
    pub url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bearer_env: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub seats: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Embed {
    pub url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Gateway {
    #[serde(default)]
    pub enabled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub connectors: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tools: Option<Vec<String>>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Files {
    pub models: Option<Models>,
    pub harnesses: Option<Harnesses>,
    pub skills: Option<Skills>,
    pub connectors: Option<Connectors>,
    pub rungs: Option<RungsFile>,
    pub rules: Option<PathBuf>,
    pub hooks: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Setting {
    pub env: String,
    pub value: Option<String>,
    pub file: &'static str,
    pub key: String,
}

const URL_FIX: &str = "Write the address alone, such as https://host/path";
const NAME_FIX: &str = "Use 1 to 32 letters, digits, - and _, and start with a letter or a digit";
const COMMAND_FIX: &str =
    "Write the program and each argument as its own string, with no space inside one";

impl Files {
    pub fn present(&self) -> Vec<&'static str> {
        [
            (MODELS, self.models.is_some()),
            (HARNESSES, self.harnesses.is_some()),
            (SKILLS, self.skills.is_some()),
            (CONNECTORS, self.connectors.is_some()),
            (RUNGS, self.rungs.is_some()),
            (RULES, self.rules.is_some()),
            (HOOKS, self.hooks.is_some()),
        ]
        .into_iter()
        .filter_map(|(name, present)| present.then_some(name))
        .collect()
    }

    pub fn read(dir: &Path) -> (Files, Vec<StackError>) {
        let mut problems = Vec::new();
        let mut files = Files::default();
        let names = match std::fs::read_dir(dir) {
            Ok(entries) => {
                let mut names: Vec<String> = entries
                    .filter_map(Result::ok)
                    .map(|entry| entry.file_name().to_string_lossy().into_owned())
                    .filter(|name| name.ends_with(".json"))
                    .collect();
                names.sort();
                names
            }
            Err(why) => {
                problems.push(StackError::new(
                    &dir.display().to_string(),
                    "the stack directory",
                    format!("it cannot be read: {why}"),
                    "Give the user that runs Whelk Server read access to it",
                ));
                return (files, problems);
            }
        };
        for name in names {
            let Some(known) = KNOWN.into_iter().find(|known| *known == name) else {
                problems.push(StackError::new(
                    &name,
                    "the file name",
                    "this is not a stack file, and the server would not read it",
                    format!(
                        "Rename it to one of {}, or move it out of the stack directory",
                        KNOWN.join(", ")
                    ),
                ));
                continue;
            };
            let path = dir.join(known);
            if is_symlink(&path) {
                problems.push(StackError::new(
                    known,
                    "the file",
                    "it is a symbolic link, and the server will not follow a link out of the stack directory",
                    format!("Replace the link at {} with the real stack file", path.display()),
                ));
                continue;
            }
            if owned_by_another(&path, dir) {
                problems.push(StackError::new(
                    known,
                    "the file",
                    "another user owns it, not the user that owns the stack directory, and the stack names the programs that the server runs",
                    format!("Make the user that owns the stack directory the owner of {}, or remove it", path.display()),
                ));
                continue;
            }
            if anyone_can_write(&path) {
                problems.push(StackError::new(
                    known,
                    "the file",
                    "any user on this machine can write it, and the stack names the programs that the server runs",
                    format!("Run chmod o-w {}", path.display()),
                ));
                continue;
            }
            let raw = match std::fs::read_to_string(&path) {
                Ok(raw) => raw,
                Err(why) => {
                    problems.push(StackError::new(
                        known,
                        "the file",
                        format!("it cannot be read: {why}"),
                        "Give the user that runs Whelk Server read access to it",
                    ));
                    continue;
                }
            };
            files.take(known, &path, &raw, &mut problems);
        }
        problems.extend(files.problems());
        (files, problems)
    }

    fn take(
        &mut self,
        known: &'static str,
        path: &Path,
        raw: &str,
        problems: &mut Vec<StackError>,
    ) {
        match known {
            MODELS => self.models = parse(known, raw, problems),
            HARNESSES => self.harnesses = parse(known, raw, problems),
            SKILLS => self.skills = parse(known, raw, problems),
            CONNECTORS => self.connectors = parse(known, raw, problems),
            RUNGS => self.rungs = parse(known, raw, problems),
            RULES => match rules_problem(raw) {
                None => self.rules = Some(path.to_path_buf()),
                Some(why) => problems.push(StackError::new(
                    known,
                    "rules",
                    why,
                    "Fix the rule. The file has the format that WHELK_RULES_PATH reads",
                )),
            },
            _ => match hooks_problem(raw) {
                None => self.hooks = Some(path.to_path_buf()),
                Some(why) => problems.push(StackError::new(
                    known,
                    "hooks",
                    why,
                    "Fix the hook. The file has the format that WHELK_HOOKS_PATH reads",
                )),
            },
        }
    }

    pub fn problems(&self) -> Vec<StackError> {
        let mut problems = Vec::new();
        if let Some(models) = &self.models {
            models.check(&mut problems);
        }
        if let Some(harnesses) = &self.harnesses {
            harnesses.check(&mut problems);
        }
        if let Some(skills) = &self.skills {
            skills.check(&mut problems);
        }
        if let Some(connectors) = &self.connectors {
            connectors.check(&mut problems);
        }
        problems
    }

    pub fn settings(&self) -> Vec<Setting> {
        let mut all = Vec::new();
        if let Some(models) = &self.models {
            models.settings(&mut Out(MODELS, &mut all));
        }
        if let Some(harnesses) = &self.harnesses {
            let dsh = harnesses.harnesses.get(DSH);
            let mut out = Out(HARNESSES, &mut all);
            let command = dsh.map(|h| h.command.join(" "));
            out.set("harnesses.dsh.command", crate::acp::COMMAND_ENV, command);
            let network = dsh.map(|h| flag(h.network));
            out.set("harnesses.dsh.network", crate::acp::NETWORK_ENV, network);
        }
        if let Some(skills) = &self.skills {
            let mut out = Out(SKILLS, &mut all);
            out.list("playbooks", "WHELK_PLAYBOOKS", &skills.playbooks);
            out.list(
                "playbook_roots",
                "WHELK_PLAYBOOK_ROOTS",
                &skills.playbook_roots,
            );
        }
        if let Some(connectors) = &self.connectors {
            connectors.settings(&mut Out(CONNECTORS, &mut all));
        }
        let path = |path: &PathBuf| Some(path.display().to_string());
        if let Some(rules) = &self.rules {
            Out(RULES, &mut all).set("rules", "WHELK_RULES_PATH", path(rules));
        }
        if let Some(hooks) = &self.hooks {
            Out(HOOKS, &mut all).set("hooks", "WHELK_HOOKS_PATH", path(hooks));
        }
        all
    }
}

struct Out<'a>(&'static str, &'a mut Vec<Setting>);

impl Out<'_> {
    fn set(&mut self, key: &str, env: &str, value: Option<String>) {
        self.1.push(Setting {
            env: env.to_string(),
            value,
            file: self.0,
            key: key.to_string(),
        });
    }

    fn list(&mut self, key: &str, env: &str, entries: &Option<Vec<String>>) {
        if let Some(entries) = entries {
            self.set(key, env, Some(entries.join(",")));
        }
    }

    fn text(&mut self, key: &str, env: &str, value: &Option<String>) {
        if value.is_some() {
            self.set(key, env, value.clone());
        }
    }
}

pub fn anyone_can_write(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(path).is_ok_and(|meta| meta.permissions().mode() & 0o002 != 0)
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        false
    }
}

// A symbolic link could point at a file outside the stack directory, so the
// server refuses it rather than follow it (WHK-1589).
pub fn is_symlink(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_symlink())
}

// True when the file's owner is not the owner of the stack directory, which
// means another user placed it (WHK-1589). The server reads the directory of the
// user that runs it, so a file another user owns is not part of the stack.
pub fn owned_by_another(path: &Path, dir: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let owner = |at: &Path| std::fs::symlink_metadata(at).ok().map(|meta| meta.uid());
        match (owner(path), owner(dir)) {
            (Some(file), Some(directory)) => file != directory,
            _ => false,
        }
    }
    #[cfg(not(unix))]
    {
        let _ = (path, dir);
        false
    }
}

pub fn flag(on: bool) -> String {
    if on { "on" } else { "off" }.to_string()
}

fn parse<T: DeserializeOwned + HasVersion>(
    file: &'static str,
    raw: &str,
    problems: &mut Vec<StackError>,
) -> Option<T> {
    match serde_json::from_str::<T>(raw) {
        Ok(parsed) => {
            if parsed.version() != VERSION {
                problems.push(StackError::version(file, parsed.version()));
            }
            Some(parsed)
        }
        Err(why) => {
            let text = why.to_string();
            let problem = text.split(" at line ").next().unwrap_or(&text).to_string();
            problems.push(StackError::new(
                file,
                &format!("line {}, column {}", why.line(), why.column()),
                problem,
                "Fix the JSON there. docs/agent-stack.md lists each key of this file and its type",
            ));
            None
        }
    }
}

trait HasVersion {
    fn version(&self) -> u64;
}

macro_rules! has_version {
    ($($kind:ty),*) => {
        $(impl HasVersion for $kind {
            fn version(&self) -> u64 {
                self.version
            }
        })*
    };
}

has_version!(Models, Harnesses, Skills, Connectors, RungsFile);

pub fn rules_problem(raw: &str) -> Option<String> {
    match crate::rules::Ruleset::from_json(raw) {
        Err(why) => Some(why.to_string()),
        Ok(rules) => rules.check_verdicts().err(),
    }
}

pub fn hooks_problem(raw: &str) -> Option<String> {
    match crate::hooks::HookSet::from_json(raw) {
        Err(why) => Some(why.to_string()),
        Ok(hooks) => hooks.faults().into_iter().next(),
    }
}

pub fn url_problem(url: &str) -> Option<String> {
    let Ok(uri) = url.parse::<hyper::Uri>() else {
        return Some(format!("{url:?} is not a URL"));
    };
    if !matches!(uri.scheme_str(), Some("http" | "https")) || uri.host().is_none() {
        return Some(format!(
            "{url:?} is not an http:// or https:// URL with a host"
        ));
    }
    if uri.authority().is_some_and(|a| a.as_str().contains('@')) || uri.query().is_some() {
        return Some(
            "the URL carries a user, a password or a query string, where a credential goes, and a stack file never holds a credential"
                .to_string(),
        );
    }
    separator_problem(url, &[',', '|'])
}

fn separator_problem(entry: &str, separators: &[char]) -> Option<String> {
    if entry.trim().is_empty() {
        return Some("the entry is empty".to_string());
    }
    if entry.chars().any(char::is_whitespace) {
        return Some(format!("{entry:?} holds a space"));
    }
    separators
        .iter()
        .find(|separator| entry.contains(**separator))
        .map(|separator| {
            format!("{entry:?} holds {separator:?}, which the server reads as a separator")
        })
}

fn command_problem(command: &[String]) -> Option<String> {
    if command.is_empty() {
        return Some("the command is empty".to_string());
    }
    command
        .iter()
        .find_map(|word| separator_problem(word, &[]))
        .map(|why| format!("{why}, and the server splits a command on spaces"))
}

fn upstream_name_problem(name: &str) -> Option<String> {
    let mut chars = name.chars();
    let shaped = name.len() <= 32
        && chars.next().is_some_and(|c| c.is_ascii_alphanumeric())
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    if !shaped {
        return Some(format!("{name:?} is not an upstream name"));
    }
    name.eq_ignore_ascii_case(crate::route_table::VIRTUAL_PREFIX)
        .then(|| {
            format!("{name:?} is the prefix of the per-task models, so no upstream can take it")
        })
}

impl Models {
    fn check(&self, problems: &mut Vec<StackError>) {
        let mut keys = BTreeSet::new();
        for (index, upstream) in self.upstreams.iter().flatten().enumerate() {
            let at = |field: &str| format!("upstreams[{index}].{field}");
            if let Some(why) = upstream_name_problem(&upstream.name) {
                problems.push(StackError::new(MODELS, &at("name"), why, NAME_FIX));
            } else if !keys.insert(upstream_key(&upstream.name)) {
                problems.push(StackError::new(
                    MODELS,
                    &at("name"),
                    format!("{:?} is the same name as an earlier upstream", upstream.name),
                    "Give each upstream its own name. Case, - and _ do not make two names different",
                ));
            }
            if let Some(why) = url_problem(&upstream.url) {
                problems.push(StackError::new(
                    MODELS,
                    &at("url"),
                    why,
                    format!(
                        "{URL_FIX}/v1. The API key stays in the environment as WHELK_UPSTREAM_{}_KEY",
                        upstream_key(&upstream.name)
                    ),
                ));
            }
            if let Some(exposure) = &upstream.exposure {
                if !matches!(exposure.as_str(), "local" | "cloud") {
                    problems.push(StackError::new(
                        MODELS,
                        &at("exposure"),
                        format!("{exposure:?} is not an exposure"),
                        "Write local or cloud, or leave the key out to decide by the address",
                    ));
                }
            }
            if upstream.context == Some(0) {
                problems.push(StackError::new(
                    MODELS,
                    &at("context"),
                    "the context window is 0 tokens",
                    "Write the context window of the model in tokens, or leave the key out",
                ));
            }
        }
        let host = self
            .model_host
            .as_ref()
            .and_then(|host| host.name.clone())
            .unwrap_or_else(|| "builtin".to_string());
        for (task, entries) in self.routes.iter().flat_map(Routes::tasks) {
            for (index, entry) in entries.iter().flatten().enumerate() {
                let key = format!("routes.{task}[{index}]");
                if let Some(why) = self.route_problem(entry, &host) {
                    problems.push(StackError::new(
                        MODELS,
                        &key,
                        why,
                        format!("Write <upstream>/<model>, such as lmstudio/qwen3, or {CERTIFIED}"),
                    ));
                }
            }
        }
        if let Some(host) = &self.model_host {
            if let Some(why) = host.name.as_deref().and_then(upstream_name_problem) {
                problems.push(StackError::new(MODELS, "model_host.name", why, NAME_FIX));
            }
            if let Some(why) = host
                .model
                .as_deref()
                .and_then(|m| separator_problem(m, &[',']))
            {
                problems.push(StackError::new(
                    MODELS,
                    "model_host.model",
                    why,
                    format!("Write owner/name, or {CERTIFIED}, or leave the key out to turn the model host off"),
                ));
            }
            if let Some(why) = host.command.as_deref().and_then(command_problem) {
                problems.push(StackError::new(
                    MODELS,
                    "model_host.command",
                    why,
                    COMMAND_FIX,
                ));
            }
        }
    }

    fn route_problem(&self, entry: &str, host: &str) -> Option<String> {
        if entry == CERTIFIED {
            return None;
        }
        if let Some(why) = separator_problem(entry, &[',']) {
            return Some(why);
        }
        let Some((upstream, _)) = entry
            .split_once('/')
            .filter(|(upstream, model)| !upstream.is_empty() && !model.is_empty())
        else {
            return Some(format!("{entry:?} is not a qualified model id"));
        };
        let declared = self.upstreams.as_ref()?;
        (upstream != host && !declared.iter().any(|u| u.name == upstream)).then(|| {
            format!("{entry:?} names the upstream {upstream:?}, and upstreams does not declare it")
        })
    }

    fn settings(&self, out: &mut Out) {
        if let Some(upstreams) = &self.upstreams {
            let names: Vec<&str> = upstreams.iter().map(|u| u.name.as_str()).collect();
            out.set("upstreams", "WHELK_UPSTREAMS", Some(names.join(",")));
            for upstream in upstreams {
                let name = &upstream.name;
                let env = |suffix: &str| format!("WHELK_UPSTREAM_{}_{suffix}", upstream_key(name));
                let key = |field: &str| format!("upstreams.{name}.{field}");
                out.set(&key("url"), &env("URL"), Some(upstream.url.clone()));
                out.set(
                    &key("exposure"),
                    &env("EXPOSURE"),
                    upstream.exposure.clone(),
                );
                let context = upstream.context.map(|c| c.to_string());
                out.set(&key("context"), &env("CONTEXT"), context);
            }
        }
        for (task, entries) in self.routes.iter().flat_map(Routes::tasks) {
            let value = entries.as_ref().map(|e| e.join(","));
            out.set(&format!("routes.{task}"), &route_env(task), value);
        }
        if let Some(host) = &self.model_host {
            out.set(
                "model_host.name",
                "WHELK_MODEL_HOST_NAME",
                host.name.clone(),
            );
            out.set(
                "model_host.model",
                "WHELK_MODEL_HOST_MODEL",
                host.model.clone(),
            );
            let command = host.command.as_ref().map(|c| c.join(" "));
            out.set("model_host.command", "WHELK_MODEL_HOST_COMMAND", command);
        }
    }
}

pub fn route_env(task: &str) -> String {
    format!("WHELK_ROUTE_{}", task.to_ascii_uppercase())
}

impl Harnesses {
    fn check(&self, problems: &mut Vec<StackError>) {
        for (name, harness) in &self.harnesses {
            if let Some(why) = harness_name_problem(name) {
                problems.push(StackError::new(
                    HARNESSES,
                    &format!("harnesses.{name}"),
                    why,
                    "A harness name is one to 32 lowercase letters, digits or hyphens, such as `dsh` or `claude-code`".to_string(),
                ));
                continue;
            }
            if let Some(why) = command_problem(&harness.command) {
                problems.push(StackError::new(
                    HARNESSES,
                    &format!("harnesses.{name}.command"),
                    why,
                    format!("{COMMAND_FIX}. The environment of the harness goes in harnesses.{name}.env"),
                ));
            }
            for env_name in harness.env.keys() {
                if env_name.trim().is_empty() {
                    problems.push(StackError::new(
                        HARNESSES,
                        &format!("harnesses.{name}.env"),
                        "an environment variable has an empty name".to_string(),
                        "Each entry is NAME: VALUE with a non-empty name".to_string(),
                    ));
                }
            }
        }
    }
}

fn harness_name_problem(name: &str) -> Option<String> {
    if name.is_empty() || name.len() > 32 {
        return Some(format!(
            "{name:?} is not a harness name of one to 32 characters"
        ));
    }
    if !name
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
    {
        return Some(format!(
            "{name:?} has a character that is not a lowercase letter, a digit or a hyphen"
        ));
    }
    None
}

impl Skills {
    fn check(&self, problems: &mut Vec<StackError>) {
        for (index, path) in self.playbooks.iter().flatten().enumerate() {
            if let Some(why) = separator_problem(path, &[',', ':']) {
                problems.push(StackError::new(
                    SKILLS,
                    &format!("playbooks[{index}]"),
                    why,
                    "Write the path of one playbook file or directory in each entry",
                ));
            }
        }
        for (index, key) in self.playbook_roots.iter().flatten().enumerate() {
            let why = separator_problem(key, &[',', ':']).or_else(|| {
                whelk_core::signature::decode_base64_url(key)
                    .is_none()
                    .then(|| format!("{key:?} is not base64url"))
            });
            if let Some(why) = why {
                problems.push(StackError::new(
                    SKILLS,
                    &format!("playbook_roots[{index}]"),
                    why,
                    "Write the base64url public key that `whelk plugin sign` prints for the signing key",
                ));
            }
        }
    }
}

impl Connectors {
    fn check(&self, problems: &mut Vec<StackError>) {
        let mut taken: Vec<String> = Vec::new();
        for (index, server) in self.mcp_servers.iter().flatten().enumerate() {
            let checked = url_problem(&server.url)
                .or_else(|| {
                    server
                        .bearer_env
                        .as_deref()
                        .and_then(|bearer| separator_problem(bearer, &[',', '|']))
                })
                .map_or_else(
                    || crate::named_mcp::parse_entry(&server.entry(), &taken),
                    Err,
                );
            match checked {
                Ok((name, ..)) => taken.push(name),
                Err(why) => problems.push(StackError::new(
                    CONNECTORS,
                    &format!("mcp_servers[{index}]"),
                    why,
                    "Write the address alone in url. Put the token in an environment variable, and name it in bearer_env",
                )),
            }
        }
        let lists = [
            ("stdio_network", &self.stdio_network),
            (
                "gateway.connectors",
                &self.gateway.as_ref().and_then(|g| g.connectors.clone()),
            ),
            (
                "gateway.tools",
                &self.gateway.as_ref().and_then(|g| g.tools.clone()),
            ),
        ];
        for (name, entries) in lists {
            for (index, entry) in entries.iter().flatten().enumerate() {
                if let Some(why) = separator_problem(entry, &[',']) {
                    problems.push(StackError::new(
                        CONNECTORS,
                        &format!("{name}[{index}]"),
                        why,
                        "Write one id in each entry",
                    ));
                }
            }
        }
        for (index, id) in self
            .gateway
            .iter()
            .flat_map(|g| g.connectors.iter().flatten())
            .enumerate()
        {
            if id == crate::tool_review::CATALOG_ID || crate::connectors::drives_a_browser(id) {
                problems.push(StackError::new(
                    CONNECTORS,
                    &format!("gateway.connectors[{index}]"),
                    format!("the gateway does not serve {id}, because nobody can answer its permission card there"),
                    "Remove it, and enable it in a session instead",
                ));
            }
        }
        let urls = self
            .searxng_url
            .iter()
            .map(|url| ("searxng_url".to_string(), url))
            .chain(
                self.feeds
                    .iter()
                    .flatten()
                    .enumerate()
                    .map(|(index, url)| (format!("feeds[{index}]"), url)),
            )
            .chain(
                self.embed
                    .iter()
                    .map(|embed| ("embed.url".to_string(), &embed.url)),
            );
        for (key, url) in urls {
            if let Some(why) = url_problem(url) {
                problems.push(StackError::new(CONNECTORS, &key, why, URL_FIX));
            }
        }
        if let Some(why) = self
            .embed
            .as_ref()
            .and_then(|embed| embed.model.as_deref())
            .and_then(|model| separator_problem(model, &[]))
        {
            problems.push(StackError::new(
                CONNECTORS,
                "embed.model",
                why,
                "Write the model id, or leave the key out for nomic-embed-text",
            ));
        }
    }

    fn settings(&self, out: &mut Out) {
        let servers = self.mcp_servers.as_ref();
        let entries = servers.map(|s| s.iter().map(McpServer::entry).collect());
        out.list("mcp_servers", "WHELK_SERVER_MCP_SERVERS", &entries);
        out.list(
            "stdio_network",
            "WHELK_MCP_STDIO_NETWORK",
            &self.stdio_network,
        );
        out.text("searxng_url", "WHELK_SEARXNG_URL", &self.searxng_url);
        out.list("feeds", "WHELK_FEEDS", &self.feeds);
        if let Some(embed) = &self.embed {
            out.set("embed.url", "WHELK_EMBED_URL", Some(embed.url.clone()));
            out.set("embed.model", "WHELK_EMBED_MODEL", embed.model.clone());
        }
        if let Some(gateway) = &self.gateway {
            let enabled = Some(flag(gateway.enabled));
            out.set("gateway.enabled", "WHELK_GATEWAY_ENABLED", enabled);
            let connectors = gateway.connectors.as_ref().map(|c| c.join(","));
            out.set("gateway.connectors", "WHELK_GATEWAY_CONNECTORS", connectors);
            let tools = gateway.tools.as_ref().map(|t| t.join(","));
            out.set("gateway.tools", "WHELK_GATEWAY_TOOLS", tools);
        }
    }
}

impl McpServer {
    pub fn entry(&self) -> String {
        let mut entry = format!("{}={}", self.name, self.url);
        if let Some(bearer) = &self.bearer_env {
            entry.push('|');
            entry.push_str(bearer);
        }
        if self.seats {
            entry.push_str("|seats");
        }
        entry
    }
}
