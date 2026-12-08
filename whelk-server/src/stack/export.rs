use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use super::files::{
    self, Connectors, Embed, Files, Gateway, Harness, Harnesses, McpServer, ModelHost, Models,
    Routes, Skills, Upstream, CONNECTORS, DSH, HARNESSES, HOOKS, MODELS, RULES, SKILLS,
};
use super::{StackError, VERSION};
use crate::settings::upstream_key;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Export {
    pub files: BTreeMap<&'static str, String>,
    pub covered: Vec<String>,
    pub notes: Vec<String>,
}

fn list(raw: &str, separators: &[char]) -> Vec<String> {
    raw.split(separators)
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
        .map(str::to_string)
        .collect()
}

struct Reader<F: Fn(&str) -> Option<String>> {
    env: F,
    notes: Vec<String>,
}

impl<F: Fn(&str) -> Option<String>> Reader<F> {
    fn get(&self, name: &str) -> Option<String> {
        (self.env)(name)
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
    }

    fn list(&self, name: &str, separators: &[char]) -> Option<Vec<String>> {
        self.get(name).map(|raw| list(&raw, separators))
    }

    fn upstreams(&mut self) -> Option<Vec<Upstream>> {
        let names = self.list("WHELK_UPSTREAMS", &[','])?;
        let mut upstreams = Vec::new();
        for name in names {
            let key = upstream_key(&name);
            let env = |suffix: &str| format!("WHELK_UPSTREAM_{key}_{suffix}");
            let Some(url) = self.get(&env("URL")) else {
                self.notes.push(format!(
                    "The upstream {name} has no {}, so the export leaves it out. The server skips it too.",
                    env("URL")
                ));
                continue;
            };
            upstreams.push(Upstream {
                url: url.trim_end_matches('/').to_string(),
                exposure: self
                    .get(&env("EXPOSURE"))
                    .map(|raw| crate::upstream::Exposure::parse(&raw).wire().to_string()),
                context: self.get(&env("CONTEXT")).and_then(|raw| raw.parse().ok()),
                name,
            });
        }
        Some(upstreams)
    }

    fn models(&mut self) -> Option<Models> {
        let routes = Routes {
            general: self.list(&files::route_env("general"), &[',']),
            code: self.list(&files::route_env("code"), &[',']),
            research: self.list(&files::route_env("research"), &[',']),
        };
        let host = ModelHost {
            name: self.get("WHELK_MODEL_HOST_NAME"),
            model: self.get("WHELK_MODEL_HOST_MODEL"),
            command: self.list("WHELK_MODEL_HOST_COMMAND", &[' ', '\t']),
        };
        let models = Models {
            version: VERSION,
            upstreams: self.upstreams(),
            routes: (routes != Routes::default()).then_some(routes),
            model_host: (host != ModelHost::default()).then_some(host),
        };
        (models
            != Models {
                version: VERSION,
                ..Default::default()
            })
        .then_some(models)
    }

    fn harnesses(&mut self) -> Option<Harnesses> {
        let Some(command) = self.list(crate::acp::COMMAND_ENV, &[' ', '\t']) else {
            if self.get(crate::acp::NETWORK_ENV).is_some() {
                self.notes.push(format!(
                    "{} is set with no {}, so there is no harness to write.",
                    crate::acp::NETWORK_ENV,
                    crate::acp::COMMAND_ENV
                ));
            }
            return None;
        };
        let network = crate::config::flag_is_on(self.get(crate::acp::NETWORK_ENV).as_deref());
        Some(Harnesses {
            version: VERSION,
            harnesses: BTreeMap::from([(
                DSH.to_string(),
                Harness {
                    command,
                    network,
                    env: std::collections::BTreeMap::new(),
                },
            )]),
        })
    }

    fn skills(&self) -> Option<Skills> {
        let skills = Skills {
            version: VERSION,
            playbooks: self.list("WHELK_PLAYBOOKS", &[',', ':', '\n']),
            playbook_roots: self.list("WHELK_PLAYBOOK_ROOTS", &[',', ':']),
        };
        (skills.playbooks.is_some() || skills.playbook_roots.is_some()).then_some(skills)
    }

    fn mcp_servers(&mut self) -> Option<Vec<McpServer>> {
        let raw = self.get("WHELK_SERVER_MCP_SERVERS")?;
        let mut servers: Vec<McpServer> = Vec::new();
        for entry in list(&raw, &[',']) {
            let taken: Vec<String> = servers.iter().map(|s| s.name.clone()).collect();
            match crate::named_mcp::parse_entry(&entry, &taken) {
                Ok((name, url, bearer_env, seats)) => servers.push(McpServer {
                    name,
                    url,
                    bearer_env,
                    seats,
                }),
                Err(why) => self.notes.push(format!(
                    "A WHELK_SERVER_MCP_SERVERS entry is left out: {why}. The server skips it too."
                )),
            }
        }
        Some(servers)
    }

    fn connectors(&mut self) -> Option<Connectors> {
        let embed = self.get("WHELK_EMBED_URL").map(|url| Embed {
            url,
            model: self.get("WHELK_EMBED_MODEL"),
        });
        let gateway = Gateway {
            enabled: crate::config::flag_is_on(self.get("WHELK_GATEWAY_ENABLED").as_deref()),
            connectors: self.list("WHELK_GATEWAY_CONNECTORS", &[',']),
            tools: self.list("WHELK_GATEWAY_TOOLS", &[',']),
        };
        let connectors = Connectors {
            version: VERSION,
            mcp_servers: self.mcp_servers(),
            stdio_network: self.list("WHELK_MCP_STDIO_NETWORK", &[',']),
            searxng_url: self.get("WHELK_SEARXNG_URL"),
            feeds: self.list("WHELK_FEEDS", &[',']),
            embed,
            gateway: (gateway != Gateway::default()).then_some(gateway),
        };
        (connectors
            != Connectors {
                version: VERSION,
                ..Default::default()
            })
        .then_some(connectors)
    }

    fn copied(&mut self, env: &str, problem: fn(&str) -> Option<String>) -> Option<String> {
        let path = self.get(env)?;
        let why = match std::fs::read_to_string(&path) {
            Ok(text) => match problem(&text) {
                None => return Some(text),
                Some(why) => why,
            },
            Err(why) => why.to_string(),
        };
        self.notes.push(format!(
            "{env} names {path}, and the server cannot use it ({why}), so it stays in the environment."
        ));
        None
    }
}

pub fn export(env: impl Fn(&str) -> Option<String>) -> Export {
    let mut reader = Reader {
        env,
        notes: Vec::new(),
    };
    let rules = reader.copied("WHELK_RULES_PATH", files::rules_problem);
    let hooks = reader.copied("WHELK_HOOKS_PATH", files::hooks_problem);
    let mut files = Files {
        models: reader.models(),
        harnesses: reader.harnesses(),
        skills: reader.skills(),
        connectors: reader.connectors(),
        rungs: None,
        rules: rules.as_ref().map(|_| PathBuf::from(RULES)),
        hooks: hooks.as_ref().map(|_| PathBuf::from(HOOKS)),
    };
    for problem in files.problems() {
        reader.notes.push(format!(
            "{} stays in the environment, because a stack file cannot hold it: {problem}",
            leave_out(&mut files, &problem)
        ));
    }
    let mut out = BTreeMap::new();
    let mut put = |name: &'static str, value: Option<String>| {
        if let Some(value) = value {
            out.insert(name, value);
        }
    };
    put(MODELS, files.models.as_ref().map(pretty));
    put(HARNESSES, files.harnesses.as_ref().map(pretty));
    put(SKILLS, files.skills.as_ref().map(pretty));
    put(CONNECTORS, files.connectors.as_ref().map(pretty));
    put(RULES, rules.filter(|_| files.rules.is_some()));
    put(HOOKS, hooks.filter(|_| files.hooks.is_some()));
    let covered = files
        .settings()
        .into_iter()
        .filter(|setting| reader.get(&setting.env).is_some())
        .map(|setting| setting.env)
        .collect();
    Export {
        files: out,
        covered,
        notes: reader.notes,
    }
}

fn pretty<T: serde::Serialize>(value: &T) -> String {
    let mut text = serde_json::to_string_pretty(value).expect("a stack file serializes");
    text.push('\n');
    text
}

fn leave_out(files: &mut Files, problem: &StackError) -> String {
    let top = problem.key.split(['.', '[']).next().unwrap_or_default();
    match (problem.file.as_str(), top) {
        (MODELS, "upstreams") => clear(&mut files.models, |m| m.upstreams = None),
        (MODELS, "routes") => clear(&mut files.models, |m| m.routes = None),
        (MODELS, _) => clear(&mut files.models, |m| m.model_host = None),
        (HARNESSES, _) => files.harnesses = None,
        (SKILLS, "playbooks") => clear(&mut files.skills, |s| s.playbooks = None),
        (SKILLS, _) => clear(&mut files.skills, |s| s.playbook_roots = None),
        (CONNECTORS, "mcp_servers") => clear(&mut files.connectors, |c| c.mcp_servers = None),
        (CONNECTORS, "stdio_network") => clear(&mut files.connectors, |c| c.stdio_network = None),
        (CONNECTORS, "searxng_url") => clear(&mut files.connectors, |c| c.searxng_url = None),
        (CONNECTORS, "feeds") => clear(&mut files.connectors, |c| c.feeds = None),
        (CONNECTORS, "embed") => clear(&mut files.connectors, |c| c.embed = None),
        (CONNECTORS, _) => clear(&mut files.connectors, |c| c.gateway = None),
        (RULES, _) => files.rules = None,
        _ => files.hooks = None,
    }
    format!("{} in {}", top, problem.file)
}

fn clear<T>(file: &mut Option<T>, change: impl FnOnce(&mut T)) {
    if let Some(file) = file {
        change(file);
    }
}

impl Export {
    pub fn write(&self, dir: &Path) -> Result<Vec<PathBuf>, String> {
        if self.files.is_empty() {
            return Err(
                "The environment sets no stack item, so there is nothing to export. Write the stack files by hand: docs/agent-stack.md describes each one."
                    .to_string(),
            );
        }
        let taken: Vec<String> = self
            .files
            .keys()
            .filter(|name| dir.join(name).exists())
            .map(|name| dir.join(name).display().to_string())
            .collect();
        if !taken.is_empty() {
            return Err(format!(
                "{} already exist, and an export never replaces a stack file. Export to an empty directory, then compare the two.",
                taken.join(", ")
            ));
        }
        std::fs::create_dir_all(dir)
            .map_err(|why| format!("Could not create {}: {why}", dir.display()))?;
        let mut written = Vec::new();
        for (name, text) in &self.files {
            let path = dir.join(name);
            std::fs::write(&path, text)
                .map_err(|why| format!("Could not write {}: {why}", path.display()))?;
            written.push(path);
        }
        Ok(written)
    }
}
