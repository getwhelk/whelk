//! The approval line's reversibility taxonomy (ADR-0079). The server reads one
//! class for each parked action, by cost-to-undo and never by model
//! confidence, so a client renders the same class on every device and the gate
//! keeps a human on the least-reversible step.
//!
//! The class is a floor, not the person's autonomy ladder. The ladder in
//! `approval.rs` can loosen rung 0 to rung 2, but a rung-3 action always asks
//! and a never action never runs. The person cannot auto-approve what is hard
//! to reverse; that is the safety spine.

use agent_client_protocol::schema::v1::ToolKind;
use whelk_core::ActionReversibility;

use crate::approval::CallFacts;

/// Verbs that name a destructive action in a tool name. The native model loop
/// has no ACP kind, so the name is the signal there; the ACP path has both.
const DESTRUCTIVE_VERBS: [&str; 7] = [
    "delete", "remove", "destroy", "drop", "purge", "erase", "rmdir",
];

/// A tool whose name, after the last dot, names a destructive verb.
pub fn names_a_destructive_verb(name: &str) -> bool {
    let leaf = name.rsplit('.').next().unwrap_or(name).to_ascii_lowercase();
    DESTRUCTIVE_VERBS
        .iter()
        .any(|verb| leaf == *verb || leaf.starts_with(&format!("{verb}_")) || leaf.contains(verb))
}

/// Classify one call. A delete or a move, by ACP kind or by the tool name, is
/// hard to reverse. A shell reaches anywhere the sandbox allows, so it is
/// wide. A side effect that reaches a third party or leaves the workspace is
/// wide; a side effect contained to the workspace is contained. Everything
/// else reads.
pub fn classify(kind: Option<ToolKind>, name: &str, facts: &CallFacts) -> ActionReversibility {
    if matches!(kind, Some(ToolKind::Delete | ToolKind::Move)) || names_a_destructive_verb(name) {
        return ActionReversibility::HardToReverse;
    }
    if facts.is_shell {
        return ActionReversibility::ReversibleWide;
    }
    if facts.reaches_third_party {
        return if facts.side_effecting {
            ActionReversibility::ReversibleWide
        } else {
            ActionReversibility::Read
        };
    }
    if facts.side_effecting {
        return if facts.leaves_workspace {
            ActionReversibility::ReversibleWide
        } else {
            ActionReversibility::ReversibleContained
        };
    }
    ActionReversibility::Read
}

/// A rung-3 action always asks, whatever the person set on the ladder.
pub fn always_asks(class: ActionReversibility) -> bool {
    matches!(class, ActionReversibility::HardToReverse)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts(side_effecting: bool, third_party: bool, shell: bool, leaves: bool) -> CallFacts {
        CallFacts {
            side_effecting,
            reaches_third_party: third_party,
            is_shell: shell,
            leaves_workspace: leaves,
        }
    }

    #[test]
    fn a_read_in_the_workspace_is_rung_zero() {
        assert_eq!(
            classify(
                Some(ToolKind::Read),
                "tool",
                &facts(false, false, false, false)
            ),
            ActionReversibility::Read
        );
    }

    #[test]
    fn a_local_write_is_reversible_and_contained() {
        assert_eq!(
            classify(
                Some(ToolKind::Edit),
                "tool",
                &facts(true, false, false, false)
            ),
            ActionReversibility::ReversibleContained
        );
    }

    #[test]
    fn a_send_to_a_third_party_is_reversible_but_wide() {
        assert_eq!(
            classify(None, "tool", &facts(true, true, false, false)),
            ActionReversibility::ReversibleWide
        );
    }

    #[test]
    fn a_fetch_that_only_reads_is_rung_zero() {
        assert_eq!(
            classify(
                Some(ToolKind::Fetch),
                "tool",
                &facts(false, true, false, false)
            ),
            ActionReversibility::Read
        );
    }

    #[test]
    fn a_shell_is_wide_because_it_reaches_anywhere() {
        assert_eq!(
            classify(
                Some(ToolKind::Execute),
                "tool",
                &facts(true, false, true, false)
            ),
            ActionReversibility::ReversibleWide
        );
    }

    #[test]
    fn a_write_outside_the_workspace_is_wide() {
        assert_eq!(
            classify(
                Some(ToolKind::Edit),
                "tool",
                &facts(true, false, false, true)
            ),
            ActionReversibility::ReversibleWide
        );
    }

    #[test]
    fn a_delete_or_a_move_is_hard_to_reverse_and_always_asks() {
        for kind in [ToolKind::Delete, ToolKind::Move] {
            let class = classify(Some(kind), "tool", &facts(true, false, false, false));
            assert_eq!(class, ActionReversibility::HardToReverse);
            assert!(always_asks(class));
        }
        assert!(!always_asks(ActionReversibility::ReversibleWide));
    }
}
