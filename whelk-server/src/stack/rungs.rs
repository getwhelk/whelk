use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

use super::{StackError, VERSION};
use crate::approval::{ApprovalPolicy, CallFacts, PolicyExt, LADDER};

pub const FILE: &str = "rungs.json";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Fact {
    EveryCall,
    SideEffecting,
    ThirdParty,
    Shell,
    LeavesWorkspace,
}

pub const FACTS: [Fact; 5] = [
    Fact::EveryCall,
    Fact::SideEffecting,
    Fact::ThirdParty,
    Fact::Shell,
    Fact::LeavesWorkspace,
];

impl Fact {
    pub fn wire(self) -> &'static str {
        match self {
            Fact::EveryCall => "every_call",
            Fact::SideEffecting => "side_effecting",
            Fact::ThirdParty => "third_party",
            Fact::Shell => "shell",
            Fact::LeavesWorkspace => "leaves_workspace",
        }
    }

    pub fn parse(wire: &str) -> Option<Fact> {
        FACTS.into_iter().find(|fact| fact.wire() == wire.trim())
    }

    fn holds(self, call: &CallFacts) -> bool {
        match self {
            Fact::EveryCall => true,
            Fact::SideEffecting => call.side_effecting,
            Fact::ThirdParty => call.reaches_third_party,
            Fact::Shell => call.is_shell,
            Fact::LeavesWorkspace => call.leaves_workspace,
        }
    }

    fn names() -> String {
        FACTS.map(Fact::wire).join(", ")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RungTable {
    pub version: u64,
    pub default: ApprovalPolicy,
    parks: [BTreeSet<Fact>; 4],
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BuiltinFile {
    version: u64,
    default: String,
    rungs: BTreeMap<String, BuiltinRung>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BuiltinRung {
    parks: Vec<String>,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RungsFile {
    pub version: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rungs: Option<BTreeMap<String, OperatorRung>>,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct OperatorRung {
    pub also_parks: Vec<String>,
}

fn position(policy: ApprovalPolicy) -> usize {
    LADDER
        .iter()
        .position(|rung| *rung == policy)
        .expect("every policy is on the ladder")
}

impl RungTable {
    pub fn builtin() -> &'static RungTable {
        static BUILTIN: OnceLock<RungTable> = OnceLock::new();
        BUILTIN.get_or_init(|| {
            Self::from_builtin(include_str!("builtin-rungs.json"))
                .expect("the built-in rung table in builtin-rungs.json is valid")
        })
    }

    fn from_builtin(raw: &str) -> Result<RungTable, String> {
        let file: BuiltinFile = serde_json::from_str(raw).map_err(|e| e.to_string())?;
        let default = ApprovalPolicy::parse(&file.default)
            .ok_or_else(|| format!("the default {:?} is not a rung", file.default))?;
        let mut parks: [BTreeSet<Fact>; 4] = Default::default();
        for policy in LADDER {
            let rung = file
                .rungs
                .get(policy.wire())
                .ok_or_else(|| format!("the rung {} is missing", policy.wire()))?;
            for wire in &rung.parks {
                let fact = Fact::parse(wire).ok_or_else(|| format!("{wire:?} is not a fact"))?;
                parks[position(policy)].insert(fact);
            }
        }
        if file.rungs.len() != LADDER.len() {
            return Err("the table names a rung that is not on the ladder".to_string());
        }
        Ok(RungTable {
            version: file.version,
            default,
            parks,
        })
    }

    pub fn parks(&self, policy: ApprovalPolicy, call: &CallFacts) -> bool {
        self.facts(policy).iter().any(|fact| fact.holds(call))
    }

    pub fn facts(&self, policy: ApprovalPolicy) -> &BTreeSet<Fact> {
        &self.parks[position(policy)]
    }

    pub fn with(&self, file: &RungsFile) -> Result<RungTable, Vec<StackError>> {
        let mut problems = Vec::new();
        let mut table = self.clone();
        if file.version != VERSION {
            problems.push(StackError::version(FILE, file.version));
        }
        if let Some(wire) = &file.default {
            match ApprovalPolicy::parse(wire) {
                Some(policy) => table.default = policy,
                None => problems.push(StackError::new(
                    FILE,
                    "default",
                    format!("{wire:?} is not a rung"),
                    format!("Write one of {}.", ApprovalPolicy::names()),
                )),
            }
        }
        for (name, rung) in file.rungs.iter().flatten() {
            let Some(policy) = ApprovalPolicy::parse(name) else {
                problems.push(StackError::new(
                    FILE,
                    &format!("rungs.{name}"),
                    format!("{name:?} is not a rung"),
                    format!("Name one of {}.", ApprovalPolicy::names()),
                ));
                continue;
            };
            for wire in &rung.also_parks {
                match Fact::parse(wire) {
                    Some(fact) => {
                        table.parks[position(policy)].insert(fact);
                    }
                    None => problems.push(StackError::new(
                        FILE,
                        &format!("rungs.{name}.also_parks"),
                        format!("{wire:?} is not a fact that a call can have"),
                        format!("Write one of {}.", Fact::names()),
                    )),
                }
            }
        }
        if problems.is_empty() {
            Ok(table)
        } else {
            Err(problems)
        }
    }

    pub fn rung_facts(&self) -> Vec<(ApprovalPolicy, Vec<&'static str>)> {
        LADDER
            .into_iter()
            .map(|policy| {
                (
                    policy,
                    self.facts(policy).iter().map(|fact| fact.wire()).collect(),
                )
            })
            .collect()
    }
}

static INSTALLED: OnceLock<RungTable> = OnceLock::new();

pub fn install(table: RungTable) {
    let _ = INSTALLED.set(table);
}

pub fn installed() -> &'static RungTable {
    INSTALLED.get().unwrap_or_else(RungTable::builtin)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn operator(raw: &str) -> RungsFile {
        serde_json::from_str(raw).expect("the test file parses")
    }

    #[test]
    fn every_builtin_rung_parks_a_call_that_reaches_a_third_party() {
        let third_party = CallFacts {
            side_effecting: false,
            reaches_third_party: true,
            is_shell: false,
            leaves_workspace: false,
        };
        for policy in LADDER {
            assert!(
                RungTable::builtin().parks(policy, &third_party),
                "{policy:?}"
            );
        }
    }

    #[test]
    fn an_operator_file_moves_the_default_and_adds_a_fact_to_a_rung() {
        let table = RungTable::builtin()
            .with(&operator(
                r#"{"version":1,"default":"writes","rungs":{"network_only":{"also_parks":["shell"]}}}"#,
            ))
            .unwrap();
        assert_eq!(table.default, ApprovalPolicy::Writes);
        let shell = CallFacts {
            side_effecting: true,
            reaches_third_party: false,
            is_shell: true,
            leaves_workspace: false,
        };
        assert!(table.parks(ApprovalPolicy::NetworkOnly, &shell));
        assert!(!RungTable::builtin().parks(ApprovalPolicy::NetworkOnly, &shell));
        assert_eq!(
            table.facts(ApprovalPolicy::Writes),
            RungTable::builtin().facts(ApprovalPolicy::Writes)
        );
    }

    #[test]
    fn an_operator_file_cannot_take_a_fact_away_from_a_rung() {
        let parsed = serde_json::from_str::<RungsFile>(
            r#"{"version":1,"rungs":{"writes":{"parks":["third_party"]}}}"#,
        );
        let why = parsed
            .expect_err("a rung takes also_parks only")
            .to_string();
        assert!(why.contains("unknown field `parks`"), "{why}");
    }

    #[test]
    fn each_bad_value_in_a_rungs_file_is_named_with_its_fix() {
        let problems = RungTable::builtin()
            .with(&operator(
                r#"{"version":2,"default":"ask_me","rungs":{"careful":{"also_parks":[]},"writes":{"also_parks":["reads"]}}}"#,
            ))
            .unwrap_err();
        let lines: Vec<String> = problems.iter().map(ToString::to_string).collect();
        assert_eq!(lines.len(), 4, "{lines:#?}");
        assert!(lines[0].starts_with("rungs.json: version:"), "{}", lines[0]);
        assert!(
            lines[1].contains("default: \"ask_me\" is not a rung")
                && lines[1].contains("every_action, writes, leaves_workspace, network_only"),
            "{}",
            lines[1]
        );
        assert!(
            lines[2].contains("rungs.careful: \"careful\" is not a rung"),
            "{}",
            lines[2]
        );
        assert!(
            lines[3].contains("rungs.writes.also_parks: \"reads\" is not a fact")
                && lines[3].contains("every_call, side_effecting"),
            "{}",
            lines[3]
        );
    }
}
