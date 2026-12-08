//! The person's approval policy for a session: a small named ladder the
//! permission gate reads before deciding whether to park a call.
//!
//! The rules engine and hooks are the operator's policy; this is the
//! person's. Before it existed the gate had one setting, the one `Writes`
//! names, and a client that asked "what needs your approval" on first run
//! had nowhere to send the answer. The built-in rules, a scoped "always"
//! answer and the spend cap are read after the ladder, never instead of it:
//! the ladder decides what asks; the rest can only add a card or refuse.

use serde_json::Value;

use crate::permission_scope;

/// The approval ladder is one enum, in whelk-core, so the server and every
/// client name the same four rungs. This server reads it as ApprovalPolicy:
/// the rung is the person's policy that the gate reads.
pub use whelk_core::approvals::ApprovalRung as ApprovalPolicy;

pub const LADDER: [ApprovalPolicy; 4] = ApprovalPolicy::LADDER;

/// What the gate knows about one call, gathered by the caller so this
/// module reads facts rather than the registry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CallFacts {
    /// The tool changes something: `requires_permission` in the registry.
    pub side_effecting: bool,
    /// The tool reaches a third party: a URL, a search engine, an API, an
    /// MCP server.
    pub reaches_third_party: bool,
    /// A shell or an interpreter, which can reach anything the sandbox
    /// allows.
    pub is_shell: bool,
    /// A path tool naming a path outside the session's workspace.
    pub leaves_workspace: bool,
}

/// The server-side gate behavior on the shared rung: parsing a wire name,
/// the four names for a refusal, the standing default, and whether a rung
/// parks a call. The rung vocabulary and its wire strings live in whelk-core;
/// this trait is what only the server knows. The `wire()` method comes from
/// the core rung.
pub trait PolicyExt: Sized + Copy {
    fn parse(wire: &str) -> Option<Self>;
    fn names() -> String;
    fn refusal(wire: &str) -> String;
    fn standing() -> Self;
    fn parks(self, call: &CallFacts) -> bool;
}

impl PolicyExt for ApprovalPolicy {
    fn parse(wire: &str) -> Option<Self> {
        ApprovalPolicy::from_wire(wire)
    }

    fn names() -> String {
        LADDER
            .iter()
            .map(|policy| policy.wire())
            .collect::<Vec<_>>()
            .join(", ")
    }

    fn refusal(wire: &str) -> String {
        format!(
            "policy {wire:?} is not one this server knows. Send one of {}, or omit it for {}.",
            Self::names(),
            Self::standing().wire()
        )
    }

    fn standing() -> Self {
        crate::stack::rungs::installed().default
    }

    fn parks(self, call: &CallFacts) -> bool {
        crate::stack::rungs::installed().parks(self, call)
    }
}

impl CallFacts {
    /// The facts for one call, from what the registry said and what the
    /// arguments name.
    pub fn of(
        tool: &str,
        args: &Value,
        workspace: &str,
        side_effecting: bool,
        reaches_third_party: bool,
    ) -> Self {
        CallFacts {
            side_effecting,
            reaches_third_party,
            is_shell: permission_scope::is_shell(tool),
            leaves_workspace: permission_scope::leaves_workspace(tool, args, workspace),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stack::rungs::RungTable;

    fn facts(side_effecting: bool, third_party: bool, shell: bool, leaves: bool) -> CallFacts {
        CallFacts {
            side_effecting,
            reaches_third_party: third_party,
            is_shell: shell,
            leaves_workspace: leaves,
        }
    }

    #[test]
    fn every_name_on_the_ladder_round_trips_and_a_stranger_is_refused() {
        for policy in LADDER {
            assert_eq!(ApprovalPolicy::parse(policy.wire()), Some(policy));
        }
        assert_eq!(
            ApprovalPolicy::parse(" writes "),
            Some(ApprovalPolicy::Writes)
        );
        assert_eq!(ApprovalPolicy::parse("ask_me"), None);
        assert_eq!(
            RungTable::builtin().default,
            ApprovalPolicy::LeavesWorkspace
        );
        let refusal = ApprovalPolicy::refusal("ask_me");
        assert!(
            refusal.contains("every_action") && refusal.contains("network_only"),
            "{refusal}"
        );
    }

    #[test]
    fn the_ladder_matches_the_shared_fixture() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../WhelkKit/Tests/WhelkKitTests/Fixtures/wire/approval-rungs.json");
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|_| panic!("shared fixture unreadable at {}", path.display()));
        let fixture: Value = serde_json::from_str(&text).expect("the fixture is JSON");
        let wires: Vec<&str> = LADDER.iter().map(|policy| policy.wire()).collect();
        assert_eq!(serde_json::json!(wires), fixture["rungs"]);
        assert_eq!(fixture["default"], RungTable::builtin().default.wire());
        assert_eq!(
            ApprovalPolicy::parse(fixture["unknown"].as_str().unwrap()),
            None
        );
    }

    #[test]
    fn the_default_rung_runs_a_coding_task_in_the_workspace_without_a_card() {
        let free = [
            ("read_file", serde_json::json!({ "path": "src/main.rs" })),
            (
                "grep",
                serde_json::json!({ "pattern": "fn main", "path": "src" }),
            ),
            (
                "write_file",
                serde_json::json!({ "path": "src/new.rs", "content": "" }),
            ),
            (
                "edit_file",
                serde_json::json!({ "path": "src/main.rs", "old": "a", "new": "b" }),
            ),
            ("run_build", serde_json::json!({})),
            (
                "run_tests",
                serde_json::json!({ "args": ["-p", "whelk-server"] }),
            ),
        ];
        let asks = [
            ("bash", serde_json::json!({ "command": "git push" })),
            ("read_file", serde_json::json!({ "path": "/etc/passwd" })),
        ];
        let parks = |(tool, args): &(&str, Value)| {
            let table = RungTable::builtin();
            table.parks(
                table.default,
                &CallFacts::of(
                    tool,
                    args,
                    "/srv/work",
                    whelk_tools::requires_permission(tool),
                    false,
                ),
            )
        };
        for call in &free {
            assert!(!parks(call), "{} asked on the default rung", call.0);
        }
        for call in &asks {
            assert!(parks(call), "{} ran on the default rung", call.0);
        }
    }

    #[test]
    fn the_ladder_decides_what_parks() {
        let read_inside = facts(false, false, false, false);
        let write_inside = facts(true, false, false, false);
        let read_outside = facts(false, false, false, true);
        let shell = facts(true, false, true, false);
        let third_party = facts(false, true, false, false);

        use ApprovalPolicy::*;
        for (policy, expected) in [
            (EveryAction, [true, true, true, true, true]),
            (Writes, [false, true, false, true, true]),
            (LeavesWorkspace, [false, false, true, true, true]),
            (NetworkOnly, [false, false, false, false, true]),
        ] {
            let got = [
                RungTable::builtin().parks(policy, &read_inside),
                RungTable::builtin().parks(policy, &write_inside),
                RungTable::builtin().parks(policy, &read_outside),
                RungTable::builtin().parks(policy, &shell),
                RungTable::builtin().parks(policy, &third_party),
            ];
            assert_eq!(
                got, expected,
                "{policy:?}: [read inside, write inside, read outside, shell, third party]"
            );
        }
    }
}
