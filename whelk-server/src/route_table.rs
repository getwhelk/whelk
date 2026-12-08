use whelk_core::routing::{
    difficulty_by_length, select_chain, select_rung, server_route_model, server_route_task,
    Difficulty, LadderRung, PinnedRule, RouterTask, RoutingCandidate, RoutingServer,
    SERVER_ROUTE_PREFIX,
};

use crate::certified::{Certified, Hardware, Job, KEYWORD};
use crate::config::ModelHostConfig;
use crate::upstream::UpstreamRegistry;
use std::collections::BTreeMap;

pub const VIRTUAL_PREFIX: &str = SERVER_ROUTE_PREFIX;

#[derive(Debug, Clone, Default)]
pub struct RouteTable {
    rules: Vec<PinnedRule>,
}

#[derive(Debug, Clone)]
pub struct HostPick {
    pub upstream: String,
    pub entry: &'static Certified,
}

impl HostPick {
    pub fn from_env(host: &ModelHostConfig, registered: bool) -> Option<HostPick> {
        Self::of(
            host,
            registered,
            std::env::var("WHELK_MODEL_HOST_MODEL").ok().as_deref(),
            crate::certified::detected,
        )
    }

    pub fn of(
        host: &ModelHostConfig,
        registered: bool,
        raw: Option<&str>,
        hardware: impl FnOnce() -> Option<Hardware>,
    ) -> Option<HostPick> {
        if !registered || !host.command.is_empty() {
            return None;
        }
        crate::certified::chosen(raw, hardware).map(|entry| HostPick {
            upstream: host.name.clone(),
            entry,
        })
    }

    fn rule(&self, task: RouterTask) -> Result<PinnedRule, Job> {
        let job = Job::for_task(task);
        if !self.entry.meets(job) {
            return Err(job);
        }
        Ok(PinnedRule {
            task,
            server_id: self.upstream.clone(),
            model: self.entry.repo.to_string(),
        })
    }
}

impl RouteTable {
    pub fn from_env(registry: &UpstreamRegistry, host: Option<&HostPick>) -> Self {
        Self::from_lookup(registry, host, |key| std::env::var(key).ok())
    }

    pub fn from_lookup(
        registry: &UpstreamRegistry,
        host: Option<&HostPick>,
        lookup: impl Fn(&str) -> Option<String>,
    ) -> Self {
        let mut rules = Vec::new();
        for task in RouterTask::ALL {
            let var = format!("WHELK_ROUTE_{}", task.wire().to_ascii_uppercase());
            let Some(raw) = lookup(&var) else {
                if let Some(rule) = host.and_then(|host| host.rule(task).ok()) {
                    crate::log_info!(
                        "{var} is not set, so {} goes to the certified model {}/{}, which meets the {} bar of the eval.",
                        virtual_model_id(task),
                        rule.server_id,
                        rule.model,
                        Job::for_task(task).wire()
                    );
                    rules.push(rule);
                }
                continue;
            };
            for entry in raw.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                if entry.eq_ignore_ascii_case(KEYWORD) {
                    match host.map(|host| host.rule(task)) {
                        Some(Ok(rule)) => rules.push(rule),
                        Some(Err(job)) => crate::log_warn!(
                            "{var} names {KEYWORD}, but the certified model {} has not met the {} bar of the eval, so that step is skipped. Name a model as <upstream>/<model> for this task.",
                            host.map(|host| host.entry.repo).unwrap_or_default(),
                            job.wire()
                        ),
                        None => crate::log_warn!(
                            "{var} names {KEYWORD}, but the model host serves no certified model, so that step is skipped. Set WHELK_MODEL_HOST_MODEL=certified, leave WHELK_MODEL_HOST_COMMAND empty, then restart Whelk Server."
                        ),
                    }
                    continue;
                }
                let Some((upstream, model)) = entry.split_once('/') else {
                    crate::log_warn!(
                        "{var} entry {entry:?} is not a qualified model id. Write it as <upstream>/<model>, such as lmstudio/qwen3."
                    );
                    continue;
                };
                if registry.by_name(upstream).is_none() {
                    crate::log_warn!(
                        "{var} names upstream {upstream:?}, which is not in WHELK_UPSTREAMS, so that step is skipped."
                    );
                    continue;
                }
                if model.is_empty() {
                    crate::log_warn!("{var} entry {entry:?} names no model, so it is skipped.");
                    continue;
                }
                rules.push(PinnedRule {
                    task,
                    server_id: upstream.to_string(),
                    model: model.to_string(),
                });
            }
        }
        RouteTable { rules }
    }

    pub fn of(rules: Vec<PinnedRule>) -> Self {
        RouteTable { rules }
    }

    pub fn is_empty(&self) -> bool {
        self.rules.is_empty()
    }

    pub fn configured_tasks(&self) -> Vec<RouterTask> {
        let mut tasks = Vec::new();
        for rule in &self.rules {
            if !tasks.contains(&rule.task) {
                tasks.push(rule.task);
            }
        }
        tasks
    }

    pub fn chain(
        &self,
        task: RouterTask,
        registry: &UpstreamRegistry,
        catalog: &BTreeMap<String, Vec<String>>,
    ) -> Vec<RoutingCandidate> {
        let servers: Vec<RoutingServer> = registry
            .iter()
            .map(|upstream| RoutingServer {
                id: upstream.name.clone(),
                on_device: false,
                model_ids: catalog.get(&upstream.name).cloned().unwrap_or_default(),
                default_model: None,
            })
            .collect();

        select_chain(task, self.rules.clone(), servers)
    }
}

pub const DEFAULT_ROUTINE_MAX_TOKENS: u32 = 4000;

#[derive(Debug, Clone)]
pub struct Ladder {
    rungs: Vec<(RouterTask, LadderRung)>,
    forced: Vec<(RouterTask, Difficulty)>,
    lan_only_paths: Vec<String>,
    routine_max_tokens: u32,
}

impl Default for Ladder {
    fn default() -> Self {
        Ladder {
            rungs: Vec::new(),
            forced: Vec::new(),
            lan_only_paths: Vec::new(),
            routine_max_tokens: DEFAULT_ROUTINE_MAX_TOKENS,
        }
    }
}

enum ParsedRule {
    Force(RouterTask, Difficulty),
    LanOnly(String),
}

fn parse_rule(rule: &str) -> Option<ParsedRule> {
    let words: Vec<&str> = rule.split_whitespace().collect();
    match words.as_slice() {
        [task, "always", band] => Some(ParsedRule::Force(
            RouterTask::from_wire(task)?,
            Difficulty::from_wire(band)?,
        )),
        ["keep", path, "on", "the", "lan"] => Some(ParsedRule::LanOnly((*path).to_string())),
        [path, "never", "leaves", "the", "lan"] => Some(ParsedRule::LanOnly((*path).to_string())),
        _ => None,
    }
}

impl Ladder {
    pub fn from_env(registry: &UpstreamRegistry) -> Self {
        Self::from_lookup(registry, |key| std::env::var(key).ok())
    }

    pub fn from_lookup(
        registry: &UpstreamRegistry,
        lookup: impl Fn(&str) -> Option<String>,
    ) -> Self {
        let routine_max_tokens = lookup("WHELK_LADDER_ROUTINE_MAX_TOKENS")
            .and_then(|value| value.trim().parse::<u32>().ok())
            .filter(|&tokens| tokens > 0)
            .unwrap_or(DEFAULT_ROUTINE_MAX_TOKENS);

        let mut rungs = Vec::new();
        for task in RouterTask::ALL {
            let var = format!("WHELK_LADDER_{}", task.wire().to_ascii_uppercase());
            let Some(raw) = lookup(&var) else {
                continue;
            };
            for entry in raw.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                let Some((band, qualified)) = entry.split_once(':') else {
                    crate::log_warn!(
                        "{var} entry {entry:?} is not band:<upstream>/<model>. The band is routine or hard."
                    );
                    continue;
                };
                let Some(difficulty) = Difficulty::from_wire(band.trim()) else {
                    crate::log_warn!(
                        "{var} entry {entry:?} names band {band:?}, which is not routine or hard."
                    );
                    continue;
                };
                let Some((upstream, model)) = qualified.trim().split_once('/') else {
                    crate::log_warn!(
                        "{var} entry {entry:?} is not a qualified model id. Write it as band:<upstream>/<model>, such as routine:lmstudio/qwen3."
                    );
                    continue;
                };
                if registry.by_name(upstream).is_none() {
                    crate::log_warn!(
                        "{var} names upstream {upstream:?}, which is not in WHELK_UPSTREAMS, so that rung is skipped."
                    );
                    continue;
                }
                if model.is_empty() {
                    crate::log_warn!("{var} entry {entry:?} names no model, so it is skipped.");
                    continue;
                }
                rungs.push((
                    task,
                    LadderRung {
                        difficulty,
                        server_id: upstream.to_string(),
                        model: model.to_string(),
                    },
                ));
            }
        }
        let mut forced = Vec::new();
        let mut lan_only_paths = Vec::new();
        if let Some(raw) = lookup("WHELK_LADDER_RULES") {
            for rule in raw
                .split([';', '\n'])
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                match parse_rule(&rule.to_ascii_lowercase()) {
                    Some(ParsedRule::Force(task, band)) => forced.push((task, band)),
                    Some(ParsedRule::LanOnly(path)) => lan_only_paths.push(path),
                    None => crate::log_warn!(
                        "WHELK_LADDER_RULES rule {rule:?} is not understood. Write \"<task> always <band>\" (such as \"research always hard\"), or \"<path> never leaves the lan\". The task is general, code or research, and the band is routine or hard."
                    ),
                }
            }
        }

        Ladder {
            rungs,
            forced,
            lan_only_paths,
            routine_max_tokens,
        }
    }

    pub fn lan_only(&self, workspace: &str) -> bool {
        let workspace = workspace.to_ascii_lowercase();
        self.lan_only_paths.iter().any(|path| {
            workspace == *path
                || workspace.starts_with(&format!("{path}/"))
                || workspace.split('/').any(|segment| segment == path)
        })
    }

    pub fn is_empty(&self) -> bool {
        self.rungs.is_empty()
    }

    pub fn has(&self, task: RouterTask) -> bool {
        self.rungs.iter().any(|(rung_task, _)| *rung_task == task)
    }

    pub fn rung_for(&self, task: RouterTask, prompt_tokens: u32) -> Option<RoutingCandidate> {
        let rungs: Vec<LadderRung> = self
            .rungs
            .iter()
            .filter(|(rung_task, _)| *rung_task == task)
            .map(|(_, rung)| rung.clone())
            .collect();
        if rungs.is_empty() {
            return None;
        }
        let difficulty = self
            .forced
            .iter()
            .find(|(rule_task, _)| *rule_task == task)
            .map(|(_, band)| *band)
            .unwrap_or_else(|| difficulty_by_length(prompt_tokens, self.routine_max_tokens));
        select_rung(difficulty, rungs).map(|rung| RoutingCandidate {
            server_id: rung.server_id,
            model: rung.model,
            on_device: false,
        })
    }
}

pub fn virtual_task(model: &str) -> Option<RouterTask> {
    server_route_task(model)
}

pub fn virtual_model_id(task: RouterTask) -> String {
    server_route_model(task)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::upstream::{Exposure, Upstream};

    fn registry() -> UpstreamRegistry {
        UpstreamRegistry::of(
            ["lmstudio", "workstation"]
                .iter()
                .map(|name| Upstream {
                    name: name.to_string(),
                    base_url: format!("http://{name}:1234/v1"),
                    exposure: Exposure::Local,
                    api_key: None,
                })
                .collect(),
        )
    }

    fn rule(task: RouterTask, server: &str, model: &str) -> PinnedRule {
        PinnedRule {
            task,
            server_id: server.to_string(),
            model: model.to_string(),
        }
    }

    #[test]
    fn a_virtual_id_reads_as_its_task() {
        assert_eq!(virtual_task("whelk/code"), Some(RouterTask::Code));
        assert_eq!(virtual_task("whelk/general"), Some(RouterTask::General));
        assert_eq!(virtual_task("whelk/research"), Some(RouterTask::Research));
    }

    #[test]
    fn an_upstream_qualified_id_is_not_a_virtual_one() {
        assert_eq!(virtual_task("lmstudio/code"), None);
        assert_eq!(virtual_task("meta-llama/Llama-3-8B"), None);
        assert_eq!(virtual_task("qwen3"), None);
        assert_eq!(virtual_task("whelk/nonsense"), None);
    }

    #[test]
    fn the_advertised_id_round_trips_to_its_task() {
        for task in [RouterTask::General, RouterTask::Code, RouterTask::Research] {
            assert_eq!(virtual_task(&virtual_model_id(task)), Some(task));
        }
    }

    #[test]
    fn a_chain_resolves_in_the_configured_order() {
        let table = RouteTable::of(vec![
            rule(RouterTask::Code, "workstation", "qwen3-coder"),
            rule(RouterTask::Code, "lmstudio", "qwen3"),
        ]);
        let chain = table.chain(RouterTask::Code, &registry(), &BTreeMap::new());

        assert_eq!(chain.len(), 2);
        assert_eq!(chain[0].server_id, "workstation");
        assert_eq!(chain[1].server_id, "lmstudio");
    }

    #[test]
    fn only_configured_tasks_are_advertised() {
        let table = RouteTable::of(vec![rule(RouterTask::Code, "lmstudio", "qwen3")]);
        assert_eq!(table.configured_tasks(), vec![RouterTask::Code]);

        assert!(table
            .chain(RouterTask::Research, &registry(), &BTreeMap::new())
            .is_empty());
    }

    static CODING: Certified = Certified {
        tier: crate::certified::Tier {
            memory: crate::certified::Memory::Unified,
            gb: 64,
        },
        repo: "org/Coder-GGUF",
        revision: "0123456789abcdef0123456789abcdef01234567",
        quant: None,
        license: "apache-2.0",
        engine: "llama",
        provenance: crate::certified::Provenance::Evaluated(crate::certified::EvalRun {
            task: "WHK-1241",
            date: "2026-10-04",
            suite: "eval/replacement.ts",
            harness: "whelk",
            served_as: "builtin/org/Coder-GGUF",
            hardware: "test",
            result: "test",
        }),
        meets: &[Job::Coding],
    };

    fn pick() -> HostPick {
        HostPick {
            upstream: "builtin".to_string(),
            entry: &CODING,
        }
    }

    fn host(command: &[&str]) -> ModelHostConfig {
        ModelHostConfig {
            enabled: true,
            name: "builtin".to_string(),
            command: command.iter().map(|s| s.to_string()).collect(),
            port: 8091,
            model: None,
            revision: "main".to_string(),
            quant: None,
            local_gguf: None,
            refused: None,
            engines: Vec::new(),
            bundled: crate::engine::Bundled::Unknown,
            embedding: false,
        }
    }

    fn table(host: Option<&HostPick>, routes: &[(&str, &str)]) -> RouteTable {
        RouteTable::from_lookup(&registry(), host, |key| {
            routes
                .iter()
                .find(|(name, _)| *name == key)
                .map(|(_, value)| value.to_string())
        })
    }

    #[test]
    fn a_certified_model_that_meets_a_job_bar_is_the_default_route_for_that_job_only() {
        let table = table(Some(&pick()), &[]);
        assert_eq!(table.configured_tasks(), vec![RouterTask::Code]);
        let mut registry = registry();
        registry.push(Upstream {
            name: "builtin".to_string(),
            base_url: "http://127.0.0.1:8091/v1".to_string(),
            exposure: Exposure::Local,
            api_key: None,
        });
        let chain = table.chain(RouterTask::Code, &registry, &BTreeMap::new());
        assert_eq!(chain.len(), 1);
        assert_eq!(chain[0].server_id, "builtin");
        assert_eq!(chain[0].model, "org/Coder-GGUF");
    }

    #[test]
    fn a_route_the_operator_set_wins_over_the_certified_default() {
        let table = table(Some(&pick()), &[("WHELK_ROUTE_CODE", "lmstudio/qwen3")]);
        assert_eq!(
            table.rules,
            vec![rule(RouterTask::Code, "lmstudio", "qwen3")]
        );
    }

    #[test]
    fn the_keyword_in_a_chain_resolves_only_for_a_job_the_model_meets() {
        let table = table(
            Some(&pick()),
            &[
                ("WHELK_ROUTE_CODE", "certified,lmstudio/qwen3"),
                ("WHELK_ROUTE_GENERAL", "certified,workstation/llama"),
            ],
        );
        assert_eq!(
            table.rules,
            vec![
                rule(RouterTask::General, "workstation", "llama"),
                rule(RouterTask::Code, "builtin", "org/Coder-GGUF"),
                rule(RouterTask::Code, "lmstudio", "qwen3"),
            ]
        );
    }

    #[test]
    fn with_no_certified_host_the_keyword_is_skipped_and_nothing_is_added() {
        assert!(table(None, &[("WHELK_ROUTE_CODE", "certified")]).is_empty());
        assert!(table(None, &[]).is_empty());
    }

    #[test]
    fn only_a_registered_host_on_the_keyword_with_no_command_is_a_pick() {
        let mac = || {
            Some(crate::certified::Hardware {
                memory: crate::certified::Memory::Unified,
                gb: 128,
            })
        };
        let found = HostPick::of(&host(&[]), true, Some("certified"), mac).expect("a pick");
        assert_eq!(found.upstream, "builtin");
        assert_eq!(found.entry.repo, crate::certified::CATALOG[0].repo);
        assert!(HostPick::of(&host(&[]), false, Some("certified"), mac).is_none());
        assert!(HostPick::of(&host(&["my-engine"]), true, Some("certified"), mac).is_none());
        assert!(HostPick::of(&host(&[]), true, Some("org/model"), mac).is_none());
    }

    #[test]
    fn no_catalog_entry_routes_a_job_it_has_not_met() {
        for entry in crate::certified::CATALOG {
            let pick = HostPick {
                upstream: "builtin".to_string(),
                entry,
            };
            for task in [RouterTask::General, RouterTask::Code, RouterTask::Research] {
                assert_eq!(
                    pick.rule(task).is_ok(),
                    entry.meets(Job::for_task(task)),
                    "{}",
                    entry.repo
                );
            }
        }
    }

    #[test]
    fn an_empty_table_advertises_nothing() {
        assert!(RouteTable::default().is_empty());
        assert!(RouteTable::default().configured_tasks().is_empty());
    }

    #[test]
    fn a_ladder_parses_bands_and_routes_by_length() {
        let ladder = Ladder::from_lookup(&registry(), |key| match key {
            "WHELK_LADDER_CODE" => Some("routine:lmstudio/qwen3,hard:workstation/big".to_string()),
            "WHELK_LADDER_ROUTINE_MAX_TOKENS" => Some("50".to_string()),
            _ => None,
        });
        assert!(ladder.has(RouterTask::Code));
        assert!(!ladder.has(RouterTask::General));

        let routine = ladder.rung_for(RouterTask::Code, 10).expect("a rung");
        assert_eq!(routine.server_id, "lmstudio");
        assert_eq!(routine.model, "qwen3");

        let hard = ladder.rung_for(RouterTask::Code, 500).expect("a rung");
        assert_eq!(hard.server_id, "workstation");
        assert_eq!(hard.model, "big");
    }

    #[test]
    fn a_ladder_skips_an_unknown_upstream_and_a_bad_entry() {
        let ladder = Ladder::from_lookup(&registry(), |key| match key {
            "WHELK_LADDER_CODE" => {
                Some("routine:ghost/model,hard:workstation/big,nonsense".to_string())
            }
            _ => None,
        });
        let routine = ladder.rung_for(RouterTask::Code, 10).expect("a rung");
        assert_eq!(
            routine.server_id, "workstation",
            "a routine turn with only a surviving hard rung still routes"
        );
        assert_eq!(ladder.rung_for(RouterTask::General, 10), None);
    }

    #[test]
    fn no_ladder_env_is_empty_and_routes_nothing() {
        let ladder = Ladder::from_lookup(&registry(), |_| None);
        assert!(ladder.is_empty());
        assert_eq!(ladder.rung_for(RouterTask::Code, 10), None);
    }

    #[test]
    fn a_plain_english_rule_overrides_the_length_classifier() {
        let ladder = Ladder::from_lookup(&registry(), |key| match key {
            "WHELK_LADDER_CODE" => Some("routine:lmstudio/qwen3,hard:workstation/big".to_string()),
            "WHELK_LADDER_RULES" => Some("code always hard".to_string()),
            _ => None,
        });
        let short = ladder.rung_for(RouterTask::Code, 1).expect("a rung");
        assert_eq!(
            short.server_id, "workstation",
            "the rule forces a short code turn to the hard rung"
        );
    }

    #[test]
    fn a_path_rule_marks_a_workspace_lan_only() {
        let ladder = Ladder::from_lookup(&registry(), |key| match key {
            "WHELK_LADDER_RULES" => {
                Some("secrets never leaves the lan; keep /srv/vault on the lan".to_string())
            }
            _ => None,
        });
        assert!(ladder.lan_only("/users/dg/secrets"));
        assert!(ladder.lan_only("/srv/vault/notes"));
        assert!(ladder.lan_only("/srv/vault"));
        assert!(!ladder.lan_only("/users/dg/public"));
    }

    #[test]
    fn an_unknown_rule_is_skipped() {
        let ladder = Ladder::from_lookup(&registry(), |key| match key {
            "WHELK_LADDER_CODE" => Some("routine:lmstudio/qwen3,hard:workstation/big".to_string()),
            "WHELK_LADDER_RULES" => Some("send everything to the moon".to_string()),
            _ => None,
        });
        let short = ladder.rung_for(RouterTask::Code, 1).expect("a rung");
        assert_eq!(
            short.server_id, "lmstudio",
            "an unparsed rule changes nothing, so the length classifier still decides"
        );
    }
}
